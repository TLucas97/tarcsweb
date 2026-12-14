import type { EngineInterface, Register } from 'claude-code'

type Options = Parameters<Register>[1]

type Shot = {
  id: string
  png: string
  html: string
  columns: number
  rows: number
  width: number
  height: number
  durationMs: number
  title?: string
  // tarcsweb only: the page follows the app's theme, and the PNG shows `shown` (light, dark or carbon).
  themed?: boolean
  shown?: string
  // The page's natural height in px, for the `content:` line; fit: the canvas followed it (tarcsweb's fit: "content").
  content?: number
  fit?: boolean
}

const THEMES = new Set(['light', 'dark', 'carbon'])

// The theme tarcsweb's clients last reported (server/modTools.ts writes it); dark, the app's default, until then.
async function pageTheme($: EngineInterface): Promise<string> {
  const home = (await $.env.get('HOME')) ?? ''
  const t = (await $.fs.read(`${home}/.cache/visual/page-theme`).catch(() => '')).trim()
  return THEMES.has(t) ? t : 'dark'
}

type HelperEvent =
  | { ev: 'ready'; socket: string }
  | { ev: 'frame'; tag: string; file: string }
  | { ev: 'done'; tag: string }
  | { ev: 'error'; tag: string; message: string }

const TOOL = 'mcp__visual__render_ui'
// Cells the transcript spends left of a tool result (the `⎿` gutter), plus slack.
const INDENT = 6
const FALLBACK_COLUMNS = 120

// tarcsweb's language setting picks the text: pt-BR, or English for anything else.
let isPt = false
async function loadLanguage($: EngineInterface) {
  try {
    const home = (await $.env.get('HOME')) ?? ''
    isPt = JSON.parse(await $.fs.read(`${home}/.config/tarcsweb/config.json`)).language === 'pt-BR'
  } catch {
    isPt = false
  }
}
const tr = (en: string, pt: string) => (isPt ? pt : en)

const DESCRIPTION = `Render HTML as a picture inline in the transcript (the person's terminal shows real pixels).

Use it when a visual explains better than text: connected cards or flow diagrams, component or screen prototypes, side-by-side variants (e.g. three button versions; show states like normal/hover/pressed next to each other; only tarcsweb with \`interactive: true\` takes input), UI rebuilt from a local reference image, and animations. Do not use it for short or yes/no answers, or when plain text, a table or a code block is enough.
Use \`ui\` blocks (\`chart\`, \`donut\`, \`heatmap\`) for standard or multi-series charts and \`render_ui\` for custom figures with one accent color.

Before the first explanatory visual of a session, load the \`visual:visual-explainer\` skill and follow its style (clean, thin lines, color tokens, motion rules). Component prototypes follow the design the person gives instead.

Effort follows intent: a component or screen the user wants to see as they imagine it is a fidelity job, so match it closely and take the time it needs; an explanation is a focus job, so cover it fully without ornaments. Never simplify a request just to finish sooner. Build the asked page count, variants, states and rows; never add unrequested ones. Write the HTML once and fix it with small edits. Draw a figure (SVG diagram, isometric figure, animation) only when the idea is spatial, changes over time, or is a structure that text plus a short code excerpt cannot show; then draw it: a figure that makes the mechanism click is worth the time. Never decoration, and at most one figure per picture. Motion only shows order or change, one animated sequence at most. Load only the skills this tool or the request names. Fix only what a reader would notice; for an explanation, at most 2 check rounds.

Canvas: \`width\` px (fit it to the content; it is drawn left-aligned, never stretched) by rows x 19 px (20 rows = 380 px); nothing scrolls. A light base style (white background, dark text, 16px body padding, 18px Atkinson Hyperlegible) comes first and your CSS overrides it. It also defines the page colors as CSS variables (\`--bg\`, \`--ink\`, \`--muted\`, \`--faint\`, \`--line\`, \`--tint\`, \`--accent\`, \`--bad\`, \`--ok\`, \`--warn\`); paint with them instead of hardcoded colors. The image sits next to ~15px terminal text: keep every text 16px or larger, and pick the library that fits the content (the skill has the table). Inline <style>/<script>, CDN scripts and styles (GSAP, Motion, Tailwind, Chart.js...), <canvas>, and local files by absolute file:// URL (e.g. images from image generation) all work.

With duration_ms > 0 the picture shows the page at that moment and gets a play button that replays the animation once in real time: start the animation on load and finish it by duration_ms.

The result lists console errors, page errors, failed requests and \`layout:\` lines for content past the canvas edge. Its \`content: Npx -> rows: M\` line gives the page's real height: set \`rows\` to M. It also gives the picture's id and PNG path, which you can Read to check the picture yourself. To fix a picture, call again with \`replace\` set to its id: in tarcsweb the new frame takes the old one's place, so the person never sees two.`

const DESCRIPTION_PT = `Renderiza HTML como uma imagem dentro da transcrição (o terminal da pessoa mostra pixels de verdade).

Use quando um visual explica melhor que texto: cards conectados ou diagramas de fluxo, protótipos de componente ou tela, variantes lado a lado (ex.: três versões de um botão; mostre estados como normal/hover/pressionado um ao lado do outro; só o tarcsweb com \`interactive: true\` recebe interação), UI refeita a partir de uma imagem de referência local e animações. Não use para respostas curtas ou de sim/não, nem quando texto simples, uma tabela ou um bloco de código basta.
Use blocos \`ui\` (\`chart\`, \`donut\`, \`heatmap\`) para gráficos padrão ou com várias séries e \`render_ui\` para figuras próprias com uma cor de destaque.

Antes do primeiro visual explicativo de uma sessão, carregue a skill \`visual-explainer\` e siga o estilo dela (limpo, linhas finas, tokens de cor, regras de movimento). Protótipos de componente seguem o design que a pessoa der.

O esforço segue a intenção: um componente ou tela que o usuário quer ver como imagina é um trabalho de fidelidade, então chegue bem perto e leve o tempo que precisar; uma explicação é um trabalho de foco, então cubra tudo sem enfeites. Nunca simplifique um pedido só para terminar antes. Faça a quantidade pedida de páginas, variantes, estados e rows; nunca acrescente o que não pediram. Escreva o HTML uma vez e corrija com edições pequenas. Desenhe uma figura (diagrama SVG, figura isométrica, animação) só quando a ideia é espacial, muda no tempo, ou é uma estrutura que texto mais um trecho curto de código não consegue mostrar; aí desenhe: uma figura que faz o mecanismo fazer sentido vale o tempo. Nunca decoração, e no máximo uma figura por imagem. Movimento só mostra ordem ou mudança, no máximo uma sequência animada. Carregue só as skills que esta ferramenta ou o pedido cita. Corrija só o que um leitor notaria; em uma explicação, no máximo 2 rodadas de checagem.

Canvas: \`width\` px (ajuste ao conteúdo; é desenhado alinhado à esquerda, nunca esticado) por rows x 19 px (20 rows = 380 px); nada rola. Um estilo base claro (fundo branco, texto escuro, 16px de padding no body, Atkinson Hyperlegible de 18px) vem primeiro e o seu CSS o sobrescreve. Ele também define as cores da página como variáveis CSS (\`--bg\`, \`--ink\`, \`--muted\`, \`--faint\`, \`--line\`, \`--tint\`, \`--accent\`, \`--bad\`, \`--ok\`, \`--warn\`); pinte com elas em vez de cores fixas. A imagem fica ao lado de texto de terminal de ~15px: mantenha todo texto em 16px ou mais, e escolha a biblioteca que cabe no conteúdo (a skill tem a tabela). <style>/<script> inline, scripts e estilos de CDN (GSAP, Motion, Tailwind, Chart.js...), <canvas> e arquivos locais por URL file:// absoluta (ex.: imagens geradas) funcionam.

Com duration_ms > 0 a imagem mostra a página naquele momento e ganha um botão de play que repete a animação uma vez em tempo real: comece a animação no carregamento e termine até duration_ms.

O resultado lista erros de console, erros de página, requisições que falharam e linhas \`layout:\` para conteúdo além da borda do canvas. A linha \`content: Npx -> rows: M\` dá a altura real da página: use \`rows\` igual a M. Também dá o id da imagem e o caminho do PNG, que você pode abrir com Read para conferir a imagem. Para corrigir uma imagem, chame de novo com \`replace\` igual ao id dela: no tarcsweb o novo frame toma o lugar do antigo, então a pessoa nunca vê dois.`

const inputSchema = () => ({
  type: 'object',
  properties: {
    html: { type: 'string', description: tr('A full document or a fragment: free HTML, CSS and JS.', 'Um documento completo ou um fragmento: HTML, CSS e JS livres.') },
    width: {
      type: 'integer',
      minimum: 320,
      maximum: 1800,
      default: 960,
      description: tr('Canvas width in px, fit to the content; capped at the terminal width.', 'Largura do canvas em px, ajustada ao conteúdo; limitada à largura do terminal.'),
    },
    rows: { type: 'integer', minimum: 4, maximum: 30, default: 20, description: tr('Height in terminal rows (19 px each).', 'Altura em linhas do terminal (19 px cada).') },
    duration_ms: {
      type: 'integer',
      minimum: 0,
      maximum: 20000,
      default: 0,
      description: tr('Animation length; 0 for a static picture.', 'Duração da animação; 0 para uma imagem estática.'),
    },
    title: { type: 'string', description: tr('Short caption shown beside the buttons.', 'Legenda curta mostrada ao lado dos botões.') },
    interactive: {
      type: 'boolean',
      default: false,
      description: tr('tarcsweb only: the live frame takes mouse and touch (drag, click, sliders), for prototypes the person should try. The chat does not scroll over it.', 'Só no tarcsweb: o frame ao vivo recebe mouse e toque (arrastar, clicar, sliders), para protótipos que a pessoa deve experimentar. O chat não rola sobre ele.'),
    },
    replace: { type: 'string', description: tr('The id of an earlier render this call fixes; in tarcsweb the new frame takes its place.', 'O id de uma renderização anterior que esta chamada corrige; no tarcsweb o novo frame toma o lugar dela.') },
  },
  required: ['html'],
  additionalProperties: false,
})

// tarcsweb frames scale to the chat and open full screen, so a phone screen at real size (844 px) fits; the terminal keeps 30.
const WEB_ROWS_MAX = 60
// The column width a fit: "content" check lays its page out at.
const FIT_WIDTH = 840

// tarcsweb (TARCSWEB=1) draws the frame live in a web page, so it gets the web wording.
const WEB_DESCRIPTION = `Render HTML as a picture inline in the conversation; in this web UI it runs live in the page.

It is the default way to think with the user in pictures, and it never blocks the conversation, so use it whenever an idea is easier to judge seen than described. A picture is one of two kinds:
- A **mockup**: a component in its states, a screen, a strip of flow screens side by side, 2-3 design directions next to each other, a clickable flow (\`interactive: true\`), UI rebuilt from a reference image. Show one, ask whether it fits, and build the next from the answer; reach for \`mcp__app__ask_prototype\` only when you need values back (sliders, a pick, pinned comments).
- An **explanation**: connected cards or a flow diagram, a custom illustration, a figure or an animation that makes a mechanism click. Before the first explanation of a session, load the \`visual:visual-explainer\` skill and follow its style.
Use \`ui\` blocks (\`chart\`, \`donut\`, \`heatmap\`) for standard or multi-series charts and \`render_ui\` for custom figures with one accent color.
Do not use it for short or yes/no answers, or when plain text, a table or a code block is enough.

Effort follows intent. A mockup is a fidelity job: real content and density, real type sizes, the real screen size, the piece among its neighbours, as many screens, states and motions as the design needs. When the session has a technique search or design skills, look up the pattern the mockup shows and build with what fits. An explanation is a focus job: cover it fully without ornaments, draw a figure only when the idea is spatial, changes over time, or is a structure text cannot show, at most one figure and one animated sequence per picture. Never simplify a request just to finish sooner. Build the asked page count, variants, states and rows; never add unrequested ones. Write the HTML once and fix it with small edits. Load only the skills this tool or the request names. Fix what a reader would notice.

Canvas: \`width\` px (fit it to the content) by rows x 19 px (20 rows = 380 px, 60 rows fit a 390x844 phone at real size); nothing scrolls. A base style comes first and your CSS overrides it: 16px body padding, 18px Atkinson Hyperlegible, and the page colors as CSS variables that follow the app's theme (light, dark or carbon): \`--bg\` (background), \`--ink\` (text, main strokes), \`--muted\`, \`--faint\`, \`--line\`, \`--tint\`, \`--accent\`, \`--bad\`, \`--ok\` and \`--warn\`. An explanation, and a mockup with no look of its own, paints everything with them and never redefines them or hardcodes a color (hex, rgb, white, black): text, borders, SVG fills and strokes (\`fill: var(--ink)\`), chart options and \`<canvas>\` drawing (read them with getComputedStyle, again on the window's \`themechange\` event, and redraw). Text on an \`--ink\` or \`--accent\` fill uses \`--bg\`. A mockup of a product with its own look wears that look instead: link its built CSS by file:// URL or write its colors, fonts and radii, and paint its own surface so it reads the same in every theme. A raster image keeps its own colors, so frame it with a 1px \`--line\` border instead of setting it on a white panel. An explanation keeps every text 16px or larger and picks the library that fits (the skill has the table); a mockup uses the real sizes of its design. Inline <style>/<script>, CDN scripts and styles (GSAP, Motion, Tailwind, Chart.js...), <canvas>, and local files by absolute file:// URL (e.g. images from image generation) all work.

With duration_ms > 0 the picture is an animation: start it on load and finish it by duration_ms.

With \`fit: "content"\` the page lays out at the chat's width and its height follows its content: use it for explanations, never for mockups.

The result lists console errors, page errors, failed requests and \`layout:\` lines for content past the canvas edge, the picture's id and the PNG path of a headless render, drawn in the theme the app shows now. Its \`content: Npx -> rows: M\` line gives the page's real height: set \`rows\` to M.

Size the work to the ask; the person waits for every round.
- A simple picture (one component in its states, one infographic or diagram, a short explanation on one screen) goes out in one call, without \`check\`. Write it once. An explanation uses \`fit: "content"\` so its height is never guessed. Do not Read the PNG. Fix only when the result reports a problem (an error or a \`layout:\` line), once, with \`replace\` set to its id.
- An ambitious picture (a whole screen or page, several screens or design directions, an animation, fidelity to an existing product) is checked first. Call with \`check: true\`: it renders in the background, returns the PNG, the problems and a \`check_id\`, and shows nothing. Read the PNG and fix, at most 2 rounds, stopping as soon as one is clean. Then show it with one call that passes only \`from_check\` set to that \`check_id\`.
Otherwise use \`replace\` only for a change the person asks for after seeing the picture: the new frame takes the old one's place.`

const WEB_DESCRIPTION_PT = `Renderiza HTML como uma imagem dentro da conversa; nesta UI web ela roda ao vivo na página.

É o jeito padrão de pensar em imagens com o usuário, e nunca bloqueia a conversa, então use sempre que uma ideia for mais fácil de julgar vista do que descrita. Uma imagem é de um de dois tipos:
- Um **mockup**: um componente em seus estados, uma tela, uma faixa de telas de um fluxo lado a lado, 2-3 direções de design uma ao lado da outra, um fluxo clicável (\`interactive: true\`), UI refeita a partir de uma imagem de referência. Mostre um, pergunte se é isso e faça o próximo a partir da resposta; recorra a \`mcp__app__ask_prototype\` só quando precisar de valores de volta (sliders, uma escolha, comentários fixados).
- Uma **explicação**: cards conectados ou um diagrama de fluxo, uma ilustração própria, uma figura ou uma animação que faz um mecanismo fazer sentido. Antes da primeira explicação de uma sessão, carregue a skill \`visual:visual-explainer\` e siga o estilo dela.
Use blocos \`ui\` (\`chart\`, \`donut\`, \`heatmap\`) para gráficos padrão ou com várias séries e \`render_ui\` para figuras próprias com uma cor de destaque.
Não use para respostas curtas ou de sim/não, nem quando texto simples, uma tabela ou um bloco de código basta.

O esforço segue a intenção. Um mockup é um trabalho de fidelidade: conteúdo e densidade reais, tamanhos de fonte reais, o tamanho real da tela, a peça entre suas vizinhas, tantas telas, estados e movimentos quanto o design precisar. Quando a sessão tem uma busca de técnicas ou skills de design, procure o padrão que o mockup mostra e construa com o que couber. Uma explicação é um trabalho de foco: cubra tudo sem enfeites, desenhe uma figura só quando a ideia é espacial, muda no tempo, ou é uma estrutura que texto não consegue mostrar, no máximo uma figura e uma sequência animada por imagem. Nunca simplifique um pedido só para terminar antes. Faça a quantidade pedida de páginas, variantes, estados e rows; nunca acrescente o que não pediram. Escreva o HTML uma vez e corrija com edições pequenas. Carregue só as skills que esta ferramenta ou o pedido cita. Corrija o que um leitor notaria.

Canvas: \`width\` px (ajuste ao conteúdo) por rows x 19 px (20 rows = 380 px, 60 rows cabem um celular 390x844 em tamanho real); nada rola. Um estilo base vem primeiro e o seu CSS o sobrescreve: 16px de padding no body, Atkinson Hyperlegible de 18px e as cores da página como variáveis CSS que seguem o tema do app (claro, escuro ou carbon): \`--bg\` (fundo), \`--ink\` (texto, traços principais), \`--muted\`, \`--faint\`, \`--line\`, \`--tint\`, \`--accent\`, \`--bad\`, \`--ok\` e \`--warn\`. Uma explicação, e um mockup sem visual próprio, pinta tudo com elas e nunca as redefine nem fixa uma cor (hex, rgb, white, black): texto, bordas, fills e strokes de SVG (\`fill: var(--ink)\`), opções de gráfico e desenho em \`<canvas>\` (leia-as com getComputedStyle, de novo no evento \`themechange\` da window, e redesenhe). Texto sobre um fill \`--ink\` ou \`--accent\` usa \`--bg\`. Um mockup de um produto com visual próprio veste esse visual: linke o CSS compilado dele por URL file:// ou escreva as cores, fontes e raios dele, e pinte a própria superfície para ele aparecer igual em todo tema. Uma imagem raster mantém as próprias cores, então emoldure-a com uma borda \`--line\` de 1px em vez de pô-la em um painel branco. Uma explicação mantém todo texto em 16px ou mais e escolhe a biblioteca que cabe (a skill tem a tabela); um mockup usa os tamanhos reais do design dele. <style>/<script> inline, scripts e estilos de CDN (GSAP, Motion, Tailwind, Chart.js...), <canvas> e arquivos locais por URL file:// absoluta (ex.: imagens geradas) funcionam.

Com duration_ms > 0 a imagem é uma animação: comece no carregamento e termine até duration_ms.

Com \`fit: "content"\` a página se ajusta à largura do chat e a altura segue o conteúdo: use em explicações, nunca em mockups.

O resultado lista erros de console, erros de página, requisições que falharam e linhas \`layout:\` para conteúdo além da borda do canvas, o id da imagem e o caminho do PNG de uma renderização headless, desenhada no tema que o app mostra agora. A linha \`content: Npx -> rows: M\` dá a altura real da página: use \`rows\` igual a M.

Ajuste o trabalho ao pedido; a pessoa espera cada rodada.
- Uma imagem simples (um componente em seus estados, um infográfico ou diagrama, uma explicação curta em uma tela) sai em uma chamada, sem \`check\`. Escreva uma vez. Uma explicação usa \`fit: "content"\`, para a altura nunca ser chutada. Não abra o PNG. Corrija só quando o resultado relatar um problema (um erro ou uma linha \`layout:\`), uma vez, com \`replace\` igual ao id dela.
- Uma imagem ambiciosa (uma tela ou página inteira, várias telas ou direções de design, uma animação, fidelidade a um produto existente) é conferida antes. Chame com \`check: true\`: ele renderiza em segundo plano, devolve o PNG, os problemas e um \`check_id\`, e não mostra nada. Abra o PNG e corrija, no máximo 2 rodadas, parando assim que uma sair limpa. Depois mostre com uma chamada que passa só \`from_check\` igual a esse \`check_id\`.
Fora isso, use \`replace\` só para uma mudança que a pessoa pede depois de ver a imagem: o novo frame toma o lugar do antigo.`

// No required list: html or from_check, and the tool call checks that one of them is there.
const webInputSchema = () => {
  const { required: _required, ...open } = inputSchema()
  return {
    ...open,
    properties: {
      ...open.properties,
      html: { type: 'string', description: tr('A full document or a fragment: free HTML, CSS and JS. Leave it out with from_check.', 'Um documento completo ou um fragmento: HTML, CSS e JS livres. Deixe de fora com from_check.') },
      from_check: { type: 'string', description: tr('The check_id of an earlier check: true call: shows that page without sending its HTML again. Params given here override the checked ones.', 'O check_id de uma chamada anterior com check: true: mostra aquela página sem enviar o HTML de novo. Os parâmetros dados aqui valem no lugar dos conferidos.') },
      width: { ...open.properties.width, description: tr('Canvas width in px, fit to the content.', 'Largura do canvas em px, ajustada ao conteúdo.') },
      rows: { ...open.properties.rows, maximum: WEB_ROWS_MAX, description: tr(`Height in rows (19 px each), up to ${WEB_ROWS_MAX}.`, `Altura em linhas (19 px cada), até ${WEB_ROWS_MAX}.`) },
      title: { type: 'string', description: tr('Short caption shown with the picture.', 'Legenda curta mostrada com a imagem.') },
      interactive: {
        ...open.properties.interactive,
        description: tr('The live frame takes mouse and touch (drag, click, sliders), for prototypes the person should try. The chat does not scroll over it.', 'O frame ao vivo recebe mouse e toque (arrastar, clicar, sliders), para protótipos que a pessoa deve experimentar. O chat não rola sobre ele.'),
      },
      replace: { type: 'string', description: tr('The id of an earlier shown render this call changes, after the person saw it; the new frame takes its place.', 'O id de uma renderização já mostrada que esta chamada muda, depois que a pessoa a viu; o novo frame toma o lugar dela.') },
      fit: {
        type: 'string',
        enum: ['content'],
        description: tr('"content": the page takes the chat\'s width and its height follows its content, with no fixed canvas. For explanations, never mockups.', '"content": a página ocupa a largura do chat e a altura segue o conteúdo, sem canvas fixo. Para explicações, nunca mockups.'),
      },
      check: { type: 'boolean', default: false, description: tr('Render in the background and report the PNG, problems and a check_id without showing anything. Check first, then call once without it, passing from_check, to show the final version.', 'Renderiza em segundo plano e relata o PNG, os problemas e um check_id sem mostrar nada. Confira primeiro, depois chame uma vez sem ele, passando from_check, para mostrar a versão final.') },
    },
  }
}

const shots = new Map<string, Shot>()
// Checked renders by check_id, so a show passes from_check instead of writing the HTML again; the newest CHECKS_MAX stay.
const checks = new Map<string, { input: Record<string, unknown>; shot: Shot; problems: string[] }>()
const CHECKS_MAX = 30
const phase = new Map<string, 'playing' | 'played'>()
let helper: Promise<string> | undefined
let viewColumns: number | undefined

const clamp = (value: unknown, min: number, max: number, fallback: number) => {
  const n = typeof value === 'number' && Number.isFinite(value) ? Math.round(value) : fallback
  return Math.min(max, Math.max(min, n))
}

function startHelper($: EngineInterface, options: Options): Promise<string> {
  helper ??= new Promise<string>((resolve, reject) => void pump($, options, resolve, reject))
  return helper
}

// Runs the helper for as long as it lives, turning its stdout lines into blits.
async function pump($: EngineInterface, options: Options, resolve: (socket: string) => void, reject: (error: Error) => void) {
  const chromium = String(options.chromium ?? '').trim()
  const env: Record<string, string> = chromium === '' ? {} : { VISUAL_CHROMIUM: chromium }
  let pending = ''
  try {
    const node = String(options.node ?? '').trim() || 'node'
    const child = $.process.spawn({ argv: [node, `${$.plugin.root}/helper/server.mjs`], env })
    for await (const chunk of child) {
      if (chunk.stream === 'stderr') {
        $.ui.log(`visual helper: ${chunk.text.trim()}`, { to: 'debug' })
        continue
      }
      pending += chunk.text
      let end = pending.indexOf('\n')
      while (end !== -1) {
        handle($, pending.slice(0, end), resolve)
        pending = pending.slice(end + 1)
        end = pending.indexOf('\n')
      }
    }
    reject(new Error(tr('the visual helper exited before it was ready', 'o helper visual saiu antes de ficar pronto')))
  } catch (error) {
    reject(error instanceof Error ? error : new Error(String(error)))
  } finally {
    helper = undefined
    for (const [tag, state] of phase) if (state === 'playing') phase.set(tag, 'played')
    $.ui.invalidate('ui.render')
  }
}

function handle($: EngineInterface, line: string, resolve: (socket: string) => void) {
  let event: HelperEvent
  try {
    event = JSON.parse(line) as HelperEvent
  } catch {
    return
  }
  if (event.ev === 'ready') return resolve(event.socket)
  if (event.ev === 'frame') {
    void $.ui.blit({ requestId: event.tag, key: 'view', source: { file: event.file, format: 'png' } }).catch(() => {})
    return
  }
  if (event.ev === 'error') $.ui.log(`visual: replay failed: ${event.message}`, { to: 'debug' })
  const shot = shots.get(event.tag)
  if (shot) void $.ui.blit({ requestId: event.tag, key: 'view', source: { file: shot.png, format: 'png' } }).catch(() => {})
  phase.set(event.tag, 'played')
  $.ui.invalidate('ui.render')
}

async function post($: EngineInterface, socket: string, path: string, body: unknown): Promise<Record<string, unknown>> {
  const response = await $.http.fetch(`http://visual${path}`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
    socketPath: socket,
  })
  const parsed = JSON.parse(response.text) as Record<string, unknown>
  if (parsed.ok !== true) throw new Error(String(parsed.error ?? `HTTP ${response.status}`))
  return parsed
}

async function play($: EngineInterface, options: Options, tag: string) {
  const shot = shots.get(tag)
  if (!shot || phase.get(tag) === 'playing') return
  phase.set(tag, 'playing')
  $.ui.invalidate('ui.render')
  try {
    const socket = await startHelper($, options)
    // The helper plays <id>.html; a show reusing a check keeps the check's file under its own id.
    const file = shot.html.slice(shot.html.lastIndexOf('/') + 1).replace(/\.html$/, '')
    await post($, socket, '/play', { id: file, tag, width: shot.width, height: shot.height, durationMs: shot.durationMs })
    // A replay whose `done` never arrives must not leave the button stuck.
    $.clock.after(shot.durationMs + 15_000, () => {
      if (phase.get(tag) !== 'playing') return
      phase.set(tag, 'played')
      $.ui.invalidate('ui.render')
    })
  } catch (error) {
    phase.delete(tag)
    $.ui.invalidate('ui.render')
    $.ui.toast(tr(`visual: could not play (${String(error)})`, `visual: não deu para tocar (${String(error)})`))
  }
}

const OPEN_CMD = 'if [ "$(uname -s)" = Darwin ]; then open "$1"; else setsid -f xdg-open "$1"; fi >/dev/null 2>&1'

async function open($: EngineInterface, html: string) {
  // Detached, so the browser xdg-open may start never holds this call open. macOS `open` returns by itself.
  const result = await $.process
    .run(['sh', '-c', OPEN_CMD, 'sh', html], { timeoutMs: 5000 })
    .catch(() => undefined)
  if (result?.exitCode !== 0) $.ui.toast(tr(`visual: could not open ${html}`, `visual: não abriu ${html}`))
}

// After a reload or resume the map is empty; the result text carries what we need.
function recover(tag: string, output: unknown): Shot | undefined {
  const text = typeof output === 'string' ? output : JSON.stringify(output ?? '')
  const id = /\bid: ([\w.-]+)/.exec(text)?.[1]
  const png = /\bpng: (\/[^\s"\\]+\.png)/.exec(text)?.[1]
  const html = /\bhtml: (\/[^\s"\\]+\.html)/.exec(text)?.[1]
  const cells = /\bcells: (\d+)x(\d+)/.exec(text)
  const px = /\bpx: (\d+)x(\d+)/.exec(text)
  if (!id || !png || !html || !cells || !px) return undefined
  const shot: Shot = {
    id,
    png,
    html,
    columns: Number(cells[1]),
    rows: Number(cells[2]),
    width: Number(px[1]),
    height: Number(px[2]),
    durationMs: Number(/\bduration_ms: (\d+)/.exec(text)?.[1] ?? 0),
    title: /\btitle: (.+?)(?:\\n|\n|$)/.exec(text)?.[1],
  }
  shots.set(tag, shot)
  return shot
}

function report(shot: Shot, problems: string[], ms: number, check: boolean, reused = false, rowsMax = 30) {
  const lines = [
    check
      ? tr(
          `Checked in ${ms} ms; nothing was shown to the person. Read the PNG, fix and check again, or show it with one call without check and without html, passing from_check: "${shot.id}".`,
          `Conferido em ${ms} ms; nada foi mostrado à pessoa. Abra o PNG com Read, corrija e confira de novo, ou mostre com uma chamada sem check e sem html, passando from_check: "${shot.id}".`,
        )
      : reused
        ? tr('Shown to the person under this call, from the checked render.', 'Mostrado à pessoa nesta chamada, a partir da renderização conferida.')
        : tr(`Rendered in ${ms} ms and shown to the person under this call.`, `Renderizado em ${ms} ms e mostrado à pessoa nesta chamada.`),
    // A check has no frame to replace; check_id, not id, keeps recover() from drawing it in the terminal.
    check ? `check_id: ${shot.id}` : `id: ${shot.id}`,
    `cells: ${shot.columns}x${shot.rows}`,
    `px: ${shot.width}x${shot.height}`,
    `duration_ms: ${shot.durationMs}`,
    // tarcsweb reads this line back (server/tools.ts THEME_LINE), only right after duration_ms and before the page's own title.
    ...(shot.themed ? [`theme: auto ${tr(`(follows the app's theme; this PNG shows ${shot.shown ?? 'dark'})`, `(segue o tema do app; este PNG mostra ${shot.shown ?? 'dark'})`)}`] : []),
    ...(shot.title ? [`title: ${shot.title}`] : []),
    `png: ${shot.png}`,
    `html: ${shot.html}`,
    ...(shot.content ? [`content: ${shot.content}px -> rows: ${Math.min(rowsMax, Math.max(4, Math.ceil(shot.content / 19)))}`] : []),
  ]
  if (problems.length === 0) lines.push(tr('No console errors, page errors or failed requests.', 'Sem erros de console, erros de página ou requisições com falha.'))
  else lines.push(`${tr('Problems', 'Problemas')} (${problems.length}):`, ...problems.slice(0, 20).map(problem => `- ${problem.slice(0, 300)}`))
  return lines.join('\n')
}

export const register: Register = (on, options) => {
  const cellWidth = clamp(Number(options.cell_width), 4, 40, 9)
  const cellHeight = clamp(Number(options.cell_height), 8, 80, 19)

  on('session.start', async ($, e, next) => {
    const web = (await $.env.get('TARCSWEB')) === '1'
    await loadLanguage($)
    await $.tool.register({ name: 'render_ui', description: web ? tr(WEB_DESCRIPTION, WEB_DESCRIPTION_PT) : tr(DESCRIPTION, DESCRIPTION_PT), inputSchema: web ? webInputSchema() : inputSchema(), isDeferred: false })
    // Drop renders older than 7 days; a resumed old session loses those pictures.
    const prune = $.process.spawn({ argv: ['sh', '-c', 'find "$HOME/.cache/visual" -maxdepth 1 -type f -mtime +7 -delete'] })
    void (async () => { for await (const _ of prune) {} })().catch(() => {})
    return next(e)
  })

  on('session.end', async ($, e, next) => {
    const running = helper
    helper = undefined
    const socket = running && (await running.catch(() => undefined))
    if (socket) await post($, socket, '/quit', {}).catch(() => {})
    return next(e)
  })

  on('tool.call', { tool: TOOL }, async ($, e) => {
    let input = e as unknown as Record<string, unknown>
    const web = (await $.env.get('TARCSWEB')) === '1'
    const fromId = web && typeof input.from_check === 'string' ? input.from_check : undefined
    const from = fromId === undefined ? undefined : checks.get(fromId)
    if (fromId !== undefined && !from) return { deny: tr(`No check with check_id ${fromId} in this session; call again with html.`, `Não há checagem com check_id ${fromId} nesta sessão; chame de novo com html.`) }
    // The checked call's params, overridden by the ones this call gives; check never carries over.
    if (from) input = { ...from.input, ...input, check: input.check }
    if (typeof input.html !== 'string' || input.html.trim() === '') return { deny: tr(`render_ui needs a non-empty \`html\` string${web ? ', or from_check' : ''}.`, `render_ui precisa de uma string \`html\` não vazia${web ? ', ou de from_check' : ''}.`) }
    // tarcsweb scales the frame to fit the chat, so the PNG keeps the asked width just like the frame.
    const room = web ? 255 : clamp((viewColumns ?? FALLBACK_COLUMNS) - INDENT, 20, 255, FALLBACK_COLUMNS)
    const columns = Math.min(room, Math.ceil(clamp(input.width, 320, 1800, 960) / cellWidth))
    const rows = clamp(input.rows, 4, web ? WEB_ROWS_MAX : 30, 20)
    const durationMs = clamp(input.duration_ms, 0, 20000, 0)
    const title = typeof input.title === 'string' && input.title.trim() !== '' ? input.title.trim().slice(0, 80) : undefined
    const id = `${Date.now().toString(36)}-${e.tool_use_id.slice(-8).replace(/[^\w-]/g, '')}`
    const fit = web && input.fit === 'content'
    // A fit page reflows to the chat column; the check lays it out at a typical column width.
    const width = fit ? FIT_WIDTH : columns * cellWidth
    const height = rows * cellHeight
    const check = web && input.check === true
    // Same page and canvas as the check: show its render as is, under a fresh id so a later replace finds this frame.
    const same = from && from.input.html === input.html && from.shot.columns === columns && from.shot.rows === rows
      && from.shot.durationMs === durationMs && (from.input.interactive === true) === (input.interactive === true) && !!from.shot.fit === fit
    if (same && !check) {
      const shot = { ...from.shot, id, title }
      shots.set(e.tool_use_id, shot)
      return { result: report(shot, from.problems, 0, false, true, WEB_ROWS_MAX) }
    }
    try {
      const socket = await startHelper($, options)
      // Content past the canvas edge comes back as problems, so a clipped picture is caught without reading the PNG.
      const checkLayout = { bottom: input.interactive !== true && !fit }
      // tarcsweb's server writes the theme its clients show; dark, the app's default, until one reports. The terminal stays light.
      const shown = web ? await pageTheme($) : undefined
      const theme = shown ? { theme: shown } : {}
      const done = await post($, socket, '/render', { id, html: input.html, title, width, height, durationMs, checkLayout, fit, ...theme })
      const content = Number(done.contentHeight) || undefined
      const shotHeight = fit ? Number(done.height) || height : height
      const shot: Shot = { id, png: String(done.png), html: String(done.html), columns, rows, width, height: shotHeight, durationMs, title, themed: web, content, ...(fit ? { fit } : {}), ...(shown ? { shown } : {}) }
      const problems = Array.isArray(done.problems) ? done.problems.map(String) : []
      if (!check) shots.set(e.tool_use_id, shot)
      else {
        const { tool_use_id: _, ...asked } = input
        checks.set(id, { input: asked, shot, problems })
        if (checks.size > CHECKS_MAX) checks.delete(checks.keys().next().value!)
      }
      return { result: report(shot, problems, Number(done.ms), check, false, web ? WEB_ROWS_MAX : 30) }
    } catch (error) {
      return { deny: tr(`render_ui failed: ${String(error)}`, `render_ui falhou: ${String(error)}`) }
    }
  }).catch(() => ({ deny: tr('render_ui failed inside the visual mod; see the debug log.', 'render_ui falhou dentro do mod visual; veja o log de debug.') }))

  // The tool call has no viewport; remember the width the prompt row last drew at.
  on('ui.render', { component: 'PromptHint' }, ($, e, next) => {
    if (e.viewport) viewColumns = e.viewport.columns
    return next(e)
  })

  // The row header would print the whole HTML; show the caption instead.
  on('ui.render', { component: 'ToolUse', props: { tool: TOOL } }, ($, e, next) => {
    const input = e.props.input as Record<string, unknown> | undefined
    if (!input || typeof input.html !== 'string') return next(e)
    const short = typeof input.title === 'string' && input.title !== '' ? { title: input.title } : { html: tr(`${input.html.length} chars`, `${input.html.length} caracteres`) }
    return next({ ...e, props: { ...e.props, input: short } })
  })

  on('ui.render', { component: 'ToolResult', props: { tool: TOOL } }, async ($, e, next) => {
    if (e.surface !== 'terminal' || e.props.isErrored) return next(e)
    const shot = shots.get(e.requestId) ?? recover(e.requestId, e.props.output)
    if (!shot || !(await $.fs.exists(shot.png))) return next(e)
    if (e.viewport) viewColumns = e.viewport.columns
    const room = Math.max(10, (e.viewport?.columns ?? shot.columns + INDENT) - INDENT)
    const columns = Math.min(shot.columns, room)
    const rows = Math.max(1, Math.round((shot.rows * columns) / shot.columns))
    const state = phase.get(e.requestId)
    const tag = e.requestId
    const { Box, Button, Image, Text } = $.ui.resolve(e)
    return (
      <Box flexDirection="column">
        <Image
          key="view"
          source={{ file: shot.png, format: 'png' }}
          columns={columns}
          rows={rows}
          alt={`[visual${shot.title ? `: ${shot.title}` : ''}] ${shot.html}`}
        />
        <Box flexDirection="row" gap={1}>
          {shot.durationMs > 0 && (
            <Button
              key="play"
              label={state === 'playing' ? tr('playing…', 'tocando…') : state === 'played' ? tr('↻ replay', '↻ repetir') : tr('▶ play', '▶ tocar')}
              onPress={() => void play($, options, tag)}
            />
          )}
          <Button key="open" label={tr('open', 'abrir')} onPress={() => void open($, shot.html)} />
          {shot.title !== undefined && <Text dimColor>{shot.title}</Text>}
        </Box>
      </Box>
    )
  })
}
