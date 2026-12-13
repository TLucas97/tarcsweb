import { spawn, type ChildProcess } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { access, mkdir, readFile, writeFile } from 'node:fs/promises';
import { request } from 'node:http';
import { homedir } from 'node:os';
import { dirname, isAbsolute, join } from 'node:path';
import { createSdkMcpServer, tool } from '@anthropic-ai/claude-agent-sdk';
import { z } from 'zod';
import { MEDIA, manifestPages } from './files.ts';
import { modDir } from './mcp.ts';
import { say } from './modelText.ts';
import type { PageThemeName } from './protocol.ts';
import { PROTO_ROWS_MAX, THEME_LINE, VISUAL_ROWS_MAX } from './tools.ts';

// The mod tools (progress, render_ui, replay open) for Codex tabs, which have no Claude Code plugin runtime.
// The web page draws them from the call's input; render_ui and replay also render in the visual mod's helper, so the model gets its PNGs and problems.

const CELL = { width: 9, height: 19 };
const FIT_WIDTH = 840;
const REPLAY_CANVAS = { width: 880, height: 800 };
const REPLAY_SCALE = 1.5;
const LOAD = { alwaysLoad: true };
const RENDER_MS = 120_000;
// Per replay page: a page may carry a long animation and a layout check.
const PAGE_MS = 180_000;

const clamp = (v: unknown, min: number, max: number, fallback: number) => {
  const n = typeof v === 'number' && Number.isFinite(v) ? Math.round(v) : fallback;
  return Math.min(max, Math.max(min, n));
};
const said = (text: string) => ({ content: [{ type: 'text' as const, text }] });
const failed = (text: string) => ({ content: [{ type: 'text' as const, text }], isError: true });
const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

let helper: Promise<string> | null = null;
let child: ChildProcess | null = null;

// One shared helper process (headless Chromium behind a Unix socket), started on first use.
function startHelper() {
  helper ??= (async () => {
    const script = join(modDir('visual'), 'helper', 'server.mjs');
    await access(script).catch(() => {
      throw new Error(say(`the visual mod's helper is missing (${script})`, `falta o auxiliar do mod visual (${script})`));
    });
    return new Promise<string>((resolve, reject) => {
      const c = spawn(process.execPath, [script], { stdio: ['ignore', 'pipe', 'pipe'] });
      child = c;
      let buf = '';
      c.stdout!.setEncoding('utf8').on('data', (s: string) => {
        buf += s;
        for (let i = buf.indexOf('\n'); i >= 0; i = buf.indexOf('\n')) {
          const line = buf.slice(0, i);
          buf = buf.slice(i + 1);
          try {
            const e = JSON.parse(line) as { ev?: string; socket?: string };
            if (e.ev === 'ready' && e.socket) {
              clearTimeout(late);
              resolve(e.socket);
            }
          } catch {}
        }
      });
      c.stderr!.resume();
      const late = setTimeout(() => {
        reject(new Error(say('the visual helper did not start within 60 s', 'o auxiliar visual não iniciou em 60 s')));
        c.kill('SIGTERM');
      }, 60_000);
      const gone = (e?: Error) => {
        clearTimeout(late);
        if (child === c) child = null;
        helper = null;
        reject(e ?? new Error(say('the visual helper exited', 'o auxiliar visual encerrou')));
      };
      c.once('error', gone);
      c.once('exit', () => gone());
    });
  })();
  helper.catch(() => (helper = null));
  return helper;
}

export function stopHelper() {
  child?.kill('SIGTERM');
}

// A hung render must not hold the turn for the tool's 24 h timeout; the helper restarts on the next call.
function post(socket: string, path: string, body: unknown, ms: number) {
  return new Promise<Record<string, unknown>>((resolve, reject) => {
    const req = request({ socketPath: socket, path, method: 'POST', headers: { 'content-type': 'application/json' }, timeout: ms }, (res) => {
      let text = '';
      res.setEncoding('utf8').on('data', (s: string) => (text += s));
      res.on('end', () => {
        try {
          const r = JSON.parse(text) as Record<string, unknown>;
          if (r.ok !== true) reject(new Error(String(r.error ?? `HTTP ${res.statusCode}`)));
          else resolve(r);
        } catch (e) {
          reject(e);
        }
      });
    });
    req.on('error', reject);
    req.on('timeout', () => {
      req.destroy(new Error(say(`the visual helper did not answer within ${ms / 1000} s`, `o auxiliar visual não respondeu em ${ms / 1000} s`)));
      stopHelper();
    });
    req.end(JSON.stringify(body));
  });
}

// The theme the clients last reported; the file lets the visual mod draw Claude tabs' PNGs in it too.
const PAGE_THEME_FILE = join(homedir(), '.cache', 'visual', 'page-theme');
let pageTheme: PageThemeName | null = null;
const shownTheme = () => pageTheme ?? 'dark';
export function setPageTheme(t: PageThemeName) {
  if (t === pageTheme) return;
  pageTheme = t;
  void mkdir(dirname(PAGE_THEME_FILE), { recursive: true }).then(() => writeFile(PAGE_THEME_FILE, t)).catch((e) => console.error(`page theme not saved: ${errText(e)}`));
}

const problemsOf = (done: Record<string, unknown>) => (Array.isArray(done.problems) ? done.problems.map(String) : []);

// light: a page that keeps the light base (a prototype on its project's stylesheets); every other one follows the app's theme.
export type RenderArgs = { html?: string; width?: number; rows?: number; duration_ms?: number; title?: string; interactive?: boolean; check?: boolean; from_check?: string; light?: boolean; fit?: 'content' };
type Render = { id: string; columns: number; rows: number; width: number; height: number; contentHeight: number; fit: boolean; durationMs: number; title?: string; png: string; html: string; problems: string[]; themed: boolean };
// A session's render_ui checks by check_id, for a later from_check; the session owns the map, which keeps the newest CHECKS_MAX.
export type VisualChecks = Map<string, { args: RenderArgs; render: Render }>;
const CHECKS_MAX = 30;

// Same report as the visual mod, so ToolLog reads the "key: value" lines back; those stay English.
function report(r: Render, head: string, check: boolean, own: boolean, rowsMax: number) {
  return said([
    head,
    // A check has no frame to replace; only render_ui's own checks get an id to show them by.
    ...(!check ? [`id: ${r.id}`] : own ? [`check_id: ${r.id}`] : []),
    `cells: ${r.columns}x${r.rows}`, `px: ${r.width}x${r.height}`, `duration_ms: ${r.durationMs}`,
    // Right after duration_ms, before the page's own title: tools.ts reads the marker only from this spot.
    ...(r.themed ? [`${THEME_LINE} (${say(`follows the app's theme; this PNG shows ${shownTheme()}`, `segue o tema do app; este PNG mostra ${shownTheme()}`)})`] : []),
    ...(r.title ? [`title: ${r.title}`] : []),
    `png: ${r.png}`, `html: ${r.html}`,
    `content: ${r.contentHeight}px -> rows: ${clamp(Math.ceil(r.contentHeight / CELL.height), 4, rowsMax, 4)}`,
    ...(r.problems.length ? [`${say('Problems', 'Problemas')} (${r.problems.length}):`, ...r.problems.slice(0, 20).map((p) => `- ${p.slice(0, 300)}`)]
      : [say('No console errors, page errors or failed requests.', 'Nenhum erro de console, erro de página ou requisição que falhou.')]),
  ].join('\n'));
}

// ask_prototype's check renders here too (tool names it in the errors) and keeps its own checks, so it passes no map.
export async function renderUi(asked: RenderArgs, tool = 'render_ui', checks?: VisualChecks) {
  const own = !!checks;
  const from = checks && asked.from_check !== undefined ? checks.get(asked.from_check) : undefined;
  if (own && asked.from_check !== undefined && !from) return failed(say(`No check with check_id ${asked.from_check}; call again with html.`, `Nenhuma verificação com check_id ${asked.from_check}; chame de novo com html.`));
  // The checked call's params, overridden by the ones given here; check never carries over.
  const a: RenderArgs = from ? { ...from.args, ...asked, check: asked.check } : asked;
  const html = a.html ?? '';
  if (!html.trim()) return failed(say(`${tool} needs a non-empty \`html\` string${own ? ', or from_check' : ''}.`, `${tool} precisa de uma string \`html\` não vazia${own ? ', ou de from_check' : ''}.`));
  const columns = Math.ceil(clamp(a.width, 320, 1800, 960) / CELL.width);
  const rowsMax = tool === 'ask_prototype' ? PROTO_ROWS_MAX : VISUAL_ROWS_MAX;
  const rows = clamp(a.rows, 4, rowsMax, 20);
  const fit = a.fit === 'content';
  const width = fit ? FIT_WIDTH : columns * CELL.width;
  const height = rows * CELL.height;
  const durationMs = clamp(a.duration_ms, 0, 20000, 0);
  const title = a.title?.trim() ? a.title.trim().slice(0, 80) : undefined;
  const id = `${Date.now().toString(36)}-${randomUUID().slice(0, 8)}`;
  // Same page and canvas as the check: show its render as is, under a fresh id so a later replace finds this frame.
  if (from && !a.check && from.args.html === html && from.render.columns === columns && from.render.rows === rows && from.render.durationMs === durationMs
    && !!from.args.interactive === !!a.interactive && from.render.fit === fit) {
    return report({ ...from.render, id, title }, say('Shown to the person under this call, from the checked render.', 'Mostrado à pessoa embaixo desta chamada, a partir do render verificado.'), false, own, rowsMax);
  }
  let done: Record<string, unknown>;
  const themed = a.light !== true;
  try {
    const body = {
      id, html, title, width, height, durationMs, fit, checkLayout: { bottom: a.interactive !== true && !fit }, ...(themed ? { theme: shownTheme() } : {}),
    };
    done = await post(await startHelper(), '/render', body, RENDER_MS);
  } catch (e) {
    // An error result makes the web frame show this text instead of the picture, as a denied render does on Claude tabs.
    return failed(say(`${tool} failed: no preview was rendered (${errText(e)}), so there is no PNG to check.`, `${tool} falhou: nenhuma prévia foi renderizada (${errText(e)}), então não há PNG para conferir.`));
  }
  const r: Render = {
    id, columns, rows, width, height: fit ? Number(done.height) || height : height, contentHeight: Number(done.contentHeight) || 0, fit,
    durationMs, title, png: String(done.png), html: String(done.html), problems: [...problemsOf(done), ...(await webProblems(html))], themed,
  };
  const ms = Number(done.ms);
  if (!a.check) return report(r, say(`Rendered in ${ms} ms and shown to the person under this call.`, `Renderizado em ${ms} ms e mostrado à pessoa embaixo desta chamada.`), false, own, rowsMax);
  if (!checks) return report(r, say(`Checked in ${ms} ms; nothing was shown to the person.`, `Verificado em ${ms} ms; nada foi mostrado à pessoa.`), true, own, rowsMax);
  checks.set(id, { args: { ...a, html }, render: r });
  if (checks.size > CHECKS_MAX) checks.delete(checks.keys().next().value!);
  return report(r, say(`Checked in ${ms} ms; nothing was shown to the person. Read the PNG, fix and check again, or show it with one call without check and without html, passing from_check: "${id}".`,
    `Verificado em ${ms} ms; nada foi mostrado à pessoa. Leia o PNG, corrija e verifique de novo, ou mostre-o com uma chamada sem check e sem html, passando from_check: "${id}".`), true, own, rowsMax);
}

const FILE_URL = /file:\/\/(\/[^"'`()<>\n]+)/g;

// The check renders with full disk access, so file:// links the web viewer cannot load are flagged here, as the replay mod does.
async function webProblems(source: string): Promise<string[]> {
  const problems = new Set<string>();
  const scan = async (text: string, depth: number) => {
    for (const match of text.matchAll(FILE_URL)) {
      const path = (match[1] ?? '').trimEnd();
      const name = path.slice(path.lastIndexOf('/') + 1);
      const ext = name.includes('.') ? name.slice(name.lastIndexOf('.')).toLowerCase() : '';
      if (!MEDIA.has(ext)) {
        problems.add(ext === ''
          ? say(`web: file://${path} looks built at runtime; the web viewer rewrites only full literal file:// paths`, `web: file://${path} parece montado em tempo de execução; o visualizador web só reescreve caminhos file:// literais e completos`)
          : say(`web: file://${path} is a ${ext} file, which the web viewer does not serve; inline it`, `web: file://${path} é um arquivo ${ext}, que o visualizador web não serve; coloque-o inline`));
      } else if (depth === 0 && (ext === '.css' || ext === '.js' || ext === '.mjs' || ext === '.html' || ext === '.htm')) {
        await scan(await readFile(path, 'utf8').catch(() => ''), 1);
      }
    }
  };
  await scan(source, 0);
  return [...problems];
}

function withZoom(source: string, zoom: number) {
  const style = `<style>:root{--replay-zoom:${zoom}}</style>`;
  return /<head[\s>]/i.test(source) ? source.replace(/<head(\s[^>]*)?>/i, (m) => `${m}${style}`) : `${style}${source}`;
}

// The page viewer reads the manifest itself; this renders every page for the model's report, like the replay mod.
async function openReplay(a: { path: string; page?: number; check?: boolean }) {
  const path = a.path.trim();
  if (!isAbsolute(path)) return failed(say('replay needs `path`, the absolute path of a replay.json manifest.', 'replay precisa de `path`, o caminho absoluto de um manifesto replay.json.'));
  const m = await manifestPages(path);
  if (typeof m === 'string') return failed(`${say('replay failed', 'replay falhou')}: ${m}`);
  // An opted-in replay follows the app's theme, and its PNGs show the theme the app shows now.
  const size = say(`Canvas ${REPLAY_CANVAS.width}x${REPLAY_CANVAS.height} CSS px, PNGs at ${REPLAY_SCALE}x${m.themed ? `, in the ${shownTheme()} theme` : ''}.`,
    `Tela de ${REPLAY_CANVAS.width}x${REPLAY_CANVAS.height} px CSS, PNGs em ${REPLAY_SCALE}x${m.themed ? `, no tema ${shownTheme()}` : ''}.`);
  const report: string[] = [];
  try {
    const socket = await startHelper();
    const stamp = Date.now().toString(36);
    for (const [i, p] of m.pages.entries()) {
      const source = await readFile(p.full, 'utf8');
      const html = withZoom(source, REPLAY_SCALE);
      const width = Math.round(p.width * REPLAY_SCALE);
      const height = Math.round(p.height * REPLAY_SCALE);
      const body = { id: `replay-${stamp}-${i + 1}`, html, title: p.title, width, height, durationMs: p.durationMs, checkLayout: { bottom: !p.fixed }, ...(m.themed ? { theme: shownTheme() } : {}) };
      const done = await post(socket, '/render', body, PAGE_MS);
      const problems = [...problemsOf(done), ...(await webProblems(source))];
      report.push(`${p.id} ${p.title}: png ${String(done.png)}${problems.length ? `\n  ${problems.slice(0, 10).join('\n  ')}` : ''}`);
    }
  } catch (e) {
    if (a.check) return failed(`${say('replay failed', 'replay falhou')}: ${errText(e)}`);
    report.push(say(`No page was rendered for checking (${errText(e)}).`, `Nenhuma página foi renderizada para conferência (${errText(e)}).`));
  }
  const n = m.pages.length;
  if (a.check) {
    const next = say('Not shown. Fix the problems and the PNGs that look wrong, check again, then call once without check to show it.', 'Não mostrado. Corrija os problemas e os PNGs que parecem errados, verifique de novo e então chame uma vez sem check para mostrá-lo.');
    return said([`${say(`Checked ${n} pages.`, `${n} páginas verificadas.`)} ${size} ${next}`, ...report].join('\n'));
  }
  return said([`${say(`Rendered ${n} pages.`, `${n} páginas renderizadas.`)} ${size} ${say('The replay is open in the chat.', 'O replay está aberto no chat.')}`, ...report].join('\n'));
}

const visualDescription = () => say(`Render HTML as a picture inline in the conversation; in this web UI it runs live in the page.

It is the default way to think with the user in pictures, and it never blocks the conversation, so use it whenever an idea is easier to judge seen than described. A picture is one of two kinds:
- A **mockup**: a component in its states, a screen, a strip of flow screens side by side, 2-3 design directions next to each other, a clickable flow (\`interactive: true\`), UI rebuilt from a reference image. Show one, ask whether it fits, and build the next from the answer; reach for \`mcp__app__ask_prototype\` only when you need values back (sliders, a pick, pinned comments).
- An **explanation**: a custom illustration, a figure or an animation that makes a mechanism click.
Use \`ui\` blocks (\`chart\`, \`donut\`, \`heatmap\`) for standard or multi-series charts and \`render_ui\` for custom figures with one accent color.
Never use it for what a \`\`\`ui block covers (stats, tables, comparisons, pros and cons, steps, checklists, timelines, facts, progress, diagrams, trees, file lists): write the block in your reply instead. Do not use it for short or yes/no answers, or when plain text, a table or a code block is enough.

Effort follows intent. A mockup is a fidelity job: real content and density, real type sizes, the real screen size, the piece among its neighbours, as many screens, states and motions as the design needs. When the session has a technique search or design skills, look up the pattern the mockup shows and build with what fits. An explanation is a focus job: cover it fully without ornaments, draw a figure only when the idea is spatial, changes over time, or is a structure text cannot show, at most one figure and one animated sequence per picture. Never simplify a request just to finish sooner. Build the asked page count, variants, states and rows; never add unrequested ones. Write the HTML once and fix it with small edits. Load only the skills this tool or the request names. Fix what a reader would notice.

Canvas: \`width\` px (fit it to the content) by rows x 19 px (20 rows = 380 px, ${VISUAL_ROWS_MAX} rows fit a 390x844 phone at real size); nothing scrolls. A base style comes first and your CSS overrides it: 16px body padding, 18px Atkinson Hyperlegible, and the page colors as CSS variables that follow the app's theme (light, dark or carbon): \`--bg\` (background), \`--ink\` (text, main strokes), \`--muted\`, \`--faint\`, \`--line\`, \`--tint\`, \`--accent\`, \`--bad\`, \`--ok\` and \`--warn\`. An explanation, and a mockup with no look of its own, paints everything with them and never redefines them or hardcodes a color (hex, rgb, white, black): text, borders, SVG fills and strokes (\`fill: var(--ink)\`), chart options and \`<canvas>\` drawing (read them with getComputedStyle, again on the window's \`themechange\` event, and redraw). Text on an \`--ink\` or \`--accent\` fill uses \`--bg\`. A mockup of a product with its own look wears that look instead: link its built CSS by file:// URL or write its colors, fonts and radii, and paint its own surface so it reads the same in every theme. A raster image keeps its own colors, so frame it with a 1px \`--line\` border instead of setting it on a white panel. An explanation keeps every text 16px or larger; a mockup uses the real sizes of its design. Inline <style>/<script>, CDN scripts and styles (GSAP, Motion, Tailwind, Chart.js...), <canvas>, and local images, videos, fonts, CSS, JS and HTML pages by absolute file:// URL all work.

With duration_ms > 0 the picture is an animation: start it on load and finish it by duration_ms.

With \`fit: "content"\`, the page reflows to the chat width and grows to its content height. Use it for explanations.

The result lists console errors, page errors, failed requests and \`layout:\` lines for content past the canvas edge, the picture's id and the PNG path of a headless render, drawn in the theme the app shows now. The \`content: Npx -> rows: M\` line gives the natural height and the suggested row count.

Size the work to the ask; the person waits for every round.
- A simple picture (one component in its states, one infographic or diagram, a short explanation on one screen) goes out in one call, without \`check\`. Write it once. An explanation uses \`fit: "content"\` so its height is never guessed. Do not open the PNG. Fix only when the result reports a problem (an error or a \`layout:\` line), once, with \`replace\` set to its id.
- An ambitious picture (a whole screen or page, several screens or design directions, an animation, fidelity to an existing product) is checked first. Call with \`check: true\`: it renders in the background, returns the PNG, the problems and a \`check_id\`, and shows nothing. Open the PNG and fix, at most 2 rounds, stopping as soon as one is clean. Then show it with one call that passes only \`from_check\` set to that \`check_id\`.
Otherwise use \`replace\` only for a change the person asks for after seeing the picture: the new frame takes the old one's place.`,
`Renderiza HTML como uma imagem dentro da conversa; nesta interface web, ele roda ao vivo na página.

É o jeito padrão de pensar junto com o usuário em imagens, e nunca bloqueia a conversa, então use sempre que for mais fácil julgar uma ideia vendo do que lendo a descrição dela. Uma imagem é de um destes dois tipos:
- Um **mockup**: um componente nos seus estados, uma tela, uma tira de telas de um fluxo lado a lado, 2 a 3 direções de design uma ao lado da outra, um fluxo clicável (\`interactive: true\`), uma interface refeita a partir de uma imagem de referência. Mostre um, pergunte se serve e construa o próximo a partir da resposta; recorra a \`mcp__app__ask_prototype\` só quando precisar de valores de volta (sliders, uma escolha, comentários fixados).
- Uma **explicação**: uma ilustração própria, uma figura ou uma animação que faz um mecanismo ficar claro.
Use blocos \`ui\` (\`chart\`, \`donut\`, \`heatmap\`) para gráficos padrão ou com várias séries e \`render_ui\` para figuras próprias com uma cor de destaque.
Nunca use para o que um bloco \`\`\`ui cobre (estatísticas, tabelas, comparações, prós e contras, passos, checklists, linhas do tempo, fatos, progresso, diagramas, árvores, listas de arquivos): escreva o bloco na sua resposta. Não use para respostas curtas ou de sim ou não, nem quando texto simples, uma tabela ou um bloco de código bastam.

O esforço segue a intenção. Um mockup é um trabalho de fidelidade: conteúdo e densidade reais, tamanhos reais de letra, o tamanho real da tela, a peça entre os vizinhos, quantas telas, estados e movimentos o design precisar, e quantas rodadas de verificação forem necessárias. Quando a sessão tiver uma busca de técnicas ou skills de design, procure o padrão que o mockup mostra e construa com o que servir. Uma explicação é um trabalho de foco: cubra-a por completo, sem enfeites, desenhe uma figura só quando a ideia for espacial, mudar com o tempo ou for uma estrutura que o texto não consegue mostrar, no máximo uma figura e uma sequência animada por imagem, e no máximo 2 rodadas de verificação. Nunca simplifique um pedido só para terminar antes. Construa o número de páginas, as variantes, os estados e as linhas pedidos; nunca acrescente outros. Escreva o HTML uma vez e corrija com edições pequenas. Carregue só as skills que esta ferramenta ou o pedido nomear. Corrija o que um leitor notaria.

Tela: \`width\` px (ajuste ao conteúdo) por rows x 19 px (20 linhas = 380 px, ${VISUAL_ROWS_MAX} linhas comportam um celular de 390x844 em tamanho real); nada rola. Um estilo base vem primeiro e o seu CSS o substitui: 16px de padding no body, Atkinson Hyperlegible 18px e as cores da página como variáveis CSS que seguem o tema do app (claro, escuro ou carbon): \`--bg\` (fundo), \`--ink\` (texto, traços principais), \`--muted\`, \`--faint\`, \`--line\`, \`--tint\`, \`--accent\`, \`--bad\`, \`--ok\` e \`--warn\`. Uma explicação, e um mockup sem visual próprio, pinta tudo com elas e nunca as redefine nem fixa uma cor (hex, rgb, white, black): texto, bordas, fills e strokes de SVG (\`fill: var(--ink)\`), opções de gráficos e desenho em \`<canvas>\` (leia-as com getComputedStyle, de novo no evento \`themechange\` da window, e redesenhe). Texto sobre um preenchimento \`--ink\` ou \`--accent\` usa \`--bg\`. Um mockup de um produto com visual próprio veste esse visual: ligue o CSS compilado dele por URL file:// ou escreva as cores, fontes e raios dele, e pinte a própria superfície, para ser lido igual em todo tema. Uma imagem raster mantém as próprias cores, então ponha nela uma borda \`--line\` de 1px em vez de colocá-la em um painel branco. Uma explicação mantém todo texto em 16px ou mais; um mockup usa os tamanhos reais do design. <style>/<script> inline, scripts e estilos de CDN (GSAP, Motion, Tailwind, Chart.js...), <canvas> e imagens, vídeos, fontes, CSS, JS e páginas HTML locais por URL file:// absoluta funcionam.

Com duration_ms > 0, a imagem é uma animação: comece-a ao carregar e termine-a até duration_ms.

Com \`fit: "content"\`, a página se ajusta à largura do chat e cresce com o conteúdo. Use em explicações.

O resultado lista erros de console, erros de página, requisições que falharam e linhas \`layout:\` para conteúdo além da borda da tela, o id da imagem e o caminho do PNG de um render sem janela, desenhado no tema que o app mostra agora. A linha \`content: Npx -> rows: M\` mostra a altura natural e a quantidade de linhas sugerida.

Ajuste o trabalho ao pedido; a pessoa espera cada rodada.
- Uma imagem simples (um componente em seus estados, um infográfico ou diagrama, uma explicação curta em uma tela) sai em uma chamada, sem \`check\`. Escreva uma vez. Uma explicação usa \`fit: "content"\`, para a altura nunca ser chutada. Não abra o PNG. Corrija só quando o resultado relatar um problema (um erro ou uma linha \`layout:\`), uma vez, com \`replace\` igual ao id dela.
- Uma imagem ambiciosa (uma tela ou página inteira, várias telas ou direções de design, uma animação, fidelidade a um produto existente) é verificada antes. Chame com \`check: true\`: isso renderiza em segundo plano, devolve o PNG, os problemas e um \`check_id\`, e não mostra nada. Abra o PNG e corrija, no máximo 2 rodadas, parando assim que uma sair limpa. Depois mostre com uma chamada que passa só \`from_check\` com esse \`check_id\`.
Fora isso, use \`replace\` só para uma mudança que a pessoa pedir depois de ver a imagem: o quadro novo toma o lugar do antigo.`);

const replayDescription = () => say(`Open a visual replay of a change: a paged viewer in the conversation.

\`path\` is the absolute path of a replay.json manifest: { "title": string, "theme"?: "auto", "pages": [{ "id": "P1", "title": string, "file": "p1.html", "duration_ms"?: number }] }. Page files are relative to the manifest. Every page is laid out on a fixed 880x800 CSS px canvas (manifest \`width\`/\`height\` override it per page), so design for that canvas. With \`"theme": "auto"\` the pages follow the app's theme and the PNGs show the theme the app shows now, so paint every page, SVG and figure with the stylesheet's CSS variables, never a hardcoded color; without it they stay light. The result lists each page's PNG path and problems: console errors, failed requests, and \`layout:\` lines for content that overflows the page or a clipping box.

\`check: true\` renders and reports without showing the replay; use it to validate (open the PNGs you doubt, fix, check again), then call once without \`check\` to show it. Every call without \`check\` shows the replay again, so make that call once per replay.

\`page\` (1-based) opens at that page.`,
`Abre um replay visual de uma mudança: um visualizador paginado na conversa.

\`path\` é o caminho absoluto de um manifesto replay.json: { "title": string, "theme"?: "auto", "pages": [{ "id": "P1", "title": string, "file": "p1.html", "duration_ms"?: number }] }. Os arquivos das páginas são relativos ao manifesto. Toda página é disposta em uma tela fixa de 880x800 px CSS (\`width\`/\`height\` no manifesto a substituem por página), então desenhe para essa tela. Com \`"theme": "auto"\`, as páginas seguem o tema do app e os PNGs mostram o tema que o app mostra agora, então pinte toda página, SVG e figura com as variáveis CSS da folha de estilos, nunca com uma cor fixa; sem isso, elas ficam claras. O resultado lista o caminho do PNG e os problemas de cada página: erros de console, requisições que falharam e linhas \`layout:\` para conteúdo que passa da página ou de uma caixa que corta.

\`check: true\` renderiza e relata sem mostrar o replay; use para validar (abra os PNGs de que duvida, corrija, verifique de novo) e então chame uma vez sem \`check\` para mostrá-lo. Toda chamada sem \`check\` mostra o replay de novo, então faça essa chamada uma vez por replay.

\`page\` (a partir de 1) abre naquela página.`);

function visualServer(checks: VisualChecks) {
  return createSdkMcpServer({
    name: 'visual', version: '1.0.0', alwaysLoad: true,
    // No zod defaults: renderUi applies them, so a from_check call can tell a param it was given from one it left out.
    tools: [tool('render_ui', visualDescription(), {
      html: z.string().optional().describe(say('A full document or a fragment: free HTML, CSS and JS. Leave it out with from_check.', 'Um documento inteiro ou um fragmento: HTML, CSS e JS livres. Omita com from_check.')),
      from_check: z.string().optional().describe(say('The check_id of an earlier check: true call: shows that page without sending its HTML again. Params given here override the checked ones.',
        'O check_id de uma chamada anterior com check: true: mostra aquela página sem enviar o HTML dela de novo. Parâmetros dados aqui substituem os verificados.')),
      width: z.number().int().min(320).max(1800).optional().describe(say('Canvas width in px, fit to the content. Default 960.', 'Largura da tela em px, ajustada ao conteúdo. Padrão 960.')),
      rows: z.number().int().min(4).max(VISUAL_ROWS_MAX).optional().describe(say(`Height in rows (19 px each), up to ${VISUAL_ROWS_MAX}. Default 20.`, `Altura em linhas (19 px cada), até ${VISUAL_ROWS_MAX}. Padrão 20.`)),
      fit: z.enum(['content']).optional().describe(say('For explanations, lay out at the chat width and size the height to the content.', 'Para explicações, use a largura do chat e ajuste a altura ao conteúdo.')),
      duration_ms: z.number().int().min(0).max(20000).optional().describe(say('Animation length; 0 (the default) for a static picture.', 'Duração da animação; 0 (o padrão) para uma imagem estática.')),
      title: z.string().optional().describe(say('Short caption shown with the picture.', 'Legenda curta mostrada com a imagem.')),
      interactive: z.boolean().optional().describe(say('The live frame takes mouse and touch (drag, click, sliders), for prototypes the person should try. The chat does not scroll over it. Default false.',
        'O quadro ao vivo recebe mouse e toque (arrastar, clicar, sliders), para protótipos que a pessoa deve experimentar. O chat não rola sobre ele. Padrão false.')),
      replace: z.string().optional().describe(say('The id of an earlier shown render this call changes, after the person saw it; the new frame takes its place.', 'O id de um render mostrado antes que esta chamada muda, depois que a pessoa o viu; o quadro novo toma o lugar dele.')),
      check: z.boolean().optional().describe(say('Render in the background and report the PNG, problems and a check_id without showing anything. Check first, then call once without it, passing from_check, to show the final version.',
        'Renderiza em segundo plano e relata o PNG, os problemas e um check_id, sem mostrar nada. Verifique primeiro e depois chame uma vez sem ele, passando from_check, para mostrar a versão final.')),
    }, (a) => renderUi(a, 'render_ui', checks), LOAD)],
  });
}

function replayServer() {
  return createSdkMcpServer({
    name: 'replay', version: '1.0.0', alwaysLoad: true,
    tools: [tool('open', replayDescription(), {
      path: z.string().describe(say('Absolute path of the replay.json manifest.', 'Caminho absoluto do manifesto replay.json.')),
      page: z.number().optional().describe(say('Page to open at, 1-based. Default 1.', 'Página em que abrir, a partir de 1. Padrão 1.')),
      check: z.boolean().optional().describe(say('Render and report without showing the replay; use it to validate, then call once without check to show it.', 'Renderiza e relata sem mostrar o replay; use para validar e depois chame uma vez sem check para mostrá-lo.')),
    }, openReplay, LOAD)],
  });
}

// The session reads the call's input from the Codex item, like it reads the tool_use on Claude tabs; the handler only acknowledges.
export function progressServer() {
  return createSdkMcpServer({
    name: 'agents-panel', version: '1.0.0', alwaysLoad: true,
    tools: [tool('progress', say('Report task progress to the agents panel the user watches: the task, how many steps, how many are done, and the step now running. Cheap; batch it with your next real tool call.',
      'Relata o progresso da tarefa ao painel de agentes que o usuário acompanha: a tarefa, quantos passos, quantos estão feitos e o passo que roda agora. É barato; agrupe com a sua próxima chamada de ferramenta de verdade.'), {
      task: z.string().optional().describe(say('Short task title, on the first call', 'Título curto da tarefa, na primeira chamada')),
      total: z.number().int().min(1).describe(say('Number of steps in the task', 'Número de passos da tarefa')),
      done: z.number().int().min(0).describe(say('Steps finished so far', 'Passos concluídos até agora')),
      step: z.string().describe(say('The step running now, a few words', 'O passo que roda agora, em poucas palavras')),
    }, async () => said(say('Progress noted.', 'Progresso anotado.')), LOAD)],
  });
}

// A fresh server for one MCP session; null for a name that is not a mod tool server. checks: the tab's render_ui checks.
export function modServer(name: string, checks: VisualChecks = new Map()) {
  if (name === 'visual') return visualServer(checks).instance;
  if (name === 'replay') return replayServer().instance;
  if (name === 'agents-panel') return progressServer().instance;
  return null;
}
