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
import type { PageThemeName } from './protocol.ts';
import { PROTO_ROWS_MAX, THEME_LINE, VISUAL_ROWS_MAX } from './tools.ts';

// The mod tools (progress, render_ui, replay open) for Codex tabs, which have no Claude Code plugin runtime.
// The web page draws them from the call's input; render_ui and replay also render in the visual mod's helper, so the model gets its PNGs and problems.

const CELL = { width: 9, height: 19 };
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
      throw new Error(`the visual mod's helper is missing (${script})`);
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
        reject(new Error('the visual helper did not start within 60 s'));
        c.kill('SIGTERM');
      }, 60_000);
      const gone = (e?: Error) => {
        clearTimeout(late);
        if (child === c) child = null;
        helper = null;
        reject(e ?? new Error('the visual helper exited'));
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
      req.destroy(new Error(`the visual helper did not answer within ${ms / 1000} s`));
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
export type RenderArgs = { html?: string; width?: number; rows?: number; duration_ms?: number; title?: string; interactive?: boolean; check?: boolean; from_check?: string; light?: boolean };
type Render = { id: string; columns: number; rows: number; durationMs: number; title?: string; png: string; html: string; problems: string[]; themed: boolean };
// A session's render_ui checks by check_id, for a later from_check; the session owns the map, which keeps the newest CHECKS_MAX.
export type VisualChecks = Map<string, { args: RenderArgs; render: Render }>;
const CHECKS_MAX = 30;

// Same report as the visual mod, so ToolLog reads the png, id and check_id lines back.
function report(r: Render, head: string, check: boolean, own: boolean) {
  return said([
    head,
    // A check has no frame to replace; only render_ui's own checks get an id to show them by.
    ...(!check ? [`id: ${r.id}`] : own ? [`check_id: ${r.id}`] : []),
    `cells: ${r.columns}x${r.rows}`, `px: ${r.columns * CELL.width}x${r.rows * CELL.height}`, `duration_ms: ${r.durationMs}`,
    // Right after duration_ms, before the page's own title: tools.ts reads the marker only from this spot.
    ...(r.themed ? [`${THEME_LINE} (follows the app's theme; this PNG shows ${shownTheme()})`] : []),
    ...(r.title ? [`title: ${r.title}`] : []),
    `png: ${r.png}`, `html: ${r.html}`,
    ...(r.problems.length ? [`Problems (${r.problems.length}):`, ...r.problems.slice(0, 20).map((p) => `- ${p.slice(0, 300)}`)] : ['No console errors, page errors or failed requests.']),
  ].join('\n'));
}

// ask_prototype's check renders here too (tool names it in the errors) and keeps its own checks, so it passes no map.
export async function renderUi(asked: RenderArgs, tool = 'render_ui', checks?: VisualChecks) {
  const own = !!checks;
  const from = checks && asked.from_check !== undefined ? checks.get(asked.from_check) : undefined;
  if (own && asked.from_check !== undefined && !from) return failed(`No check with check_id ${asked.from_check}; call again with html.`);
  // The checked call's params, overridden by the ones given here; check never carries over.
  const a: RenderArgs = from ? { ...from.args, ...asked, check: asked.check } : asked;
  const html = a.html ?? '';
  if (!html.trim()) return failed(`${tool} needs a non-empty \`html\` string${own ? ', or from_check' : ''}.`);
  const columns = Math.ceil(clamp(a.width, 320, 1800, 960) / CELL.width);
  const rows = clamp(a.rows, 4, tool === 'ask_prototype' ? PROTO_ROWS_MAX : VISUAL_ROWS_MAX, 20);
  const durationMs = clamp(a.duration_ms, 0, 20000, 0);
  const title = a.title?.trim() ? a.title.trim().slice(0, 80) : undefined;
  const id = `${Date.now().toString(36)}-${randomUUID().slice(0, 8)}`;
  // Same page and canvas as the check: show its render as is, under a fresh id so a later replace finds this frame.
  if (from && !a.check && from.args.html === html && from.render.columns === columns && from.render.rows === rows && from.render.durationMs === durationMs
    && !!from.args.interactive === !!a.interactive) {
    return report({ ...from.render, id, title }, 'Shown to the person under this call, from the checked render.', false, own);
  }
  let done: Record<string, unknown>;
  const themed = a.light !== true;
  try {
    // An interactive page may scroll, so only its right edge is checked.
    const body = {
      id, html, title, width: columns * CELL.width, height: rows * CELL.height, durationMs, checkLayout: { bottom: a.interactive !== true }, ...(themed ? { theme: shownTheme() } : {}),
    };
    done = await post(await startHelper(), '/render', body, RENDER_MS);
  } catch (e) {
    // An error result makes the web frame show this text instead of the picture, as a denied render does on Claude tabs.
    return failed(`${tool} failed: no preview was rendered (${errText(e)}), so there is no PNG to check.`);
  }
  const r: Render = { id, columns, rows, durationMs, title, png: String(done.png), html: String(done.html), problems: [...problemsOf(done), ...(await webProblems(html))], themed };
  const ms = Number(done.ms);
  if (!a.check) return report(r, `Rendered in ${ms} ms and shown to the person under this call.`, false, own);
  if (!checks) return report(r, `Checked in ${ms} ms; nothing was shown to the person.`, true, own);
  checks.set(id, { args: { ...a, html }, render: r });
  if (checks.size > CHECKS_MAX) checks.delete(checks.keys().next().value!);
  return report(r, `Checked in ${ms} ms; nothing was shown to the person. Read the PNG, fix and check again, or show it with one call without check and without html, passing from_check: "${id}".`, true, own);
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
          ? `web: file://${path} looks built at runtime; the web viewer rewrites only full literal file:// paths`
          : `web: file://${path} is a ${ext} file, which the web viewer does not serve; inline it`);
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
  if (!isAbsolute(path)) return failed('replay needs `path`, the absolute path of a replay.json manifest.');
  const m = await manifestPages(path);
  if (typeof m === 'string') return failed(`replay failed: ${m}`);
  // An opted-in replay follows the app's theme, and its PNGs show the theme the app shows now.
  const size = `Canvas ${REPLAY_CANVAS.width}x${REPLAY_CANVAS.height} CSS px, PNGs at ${REPLAY_SCALE}x${m.themed ? `, in the ${shownTheme()} theme` : ''}.`;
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
    if (a.check) return failed(`replay failed: ${errText(e)}`);
    report.push(`No page was rendered for checking (${errText(e)}).`);
  }
  if (a.check) {
    const next = 'Not shown. Fix the problems and the PNGs that look wrong, check again, then call once without check to show it.';
    return said([`Checked ${m.pages.length} pages. ${size} ${next}`, ...report].join('\n'));
  }
  return said([`Rendered ${m.pages.length} pages. ${size} The replay is open in the chat.`, ...report].join('\n'));
}

const VISUAL_DESCRIPTION = `Render HTML as a picture inline in the conversation; in this web UI it runs live in the page.

It is the default way to think with the user in pictures, and it never blocks the conversation, so use it whenever an idea is easier to judge seen than described. A picture is one of two kinds:
- A **mockup**: a component in its states, a screen, a strip of flow screens side by side, 2-3 design directions next to each other, a clickable flow (\`interactive: true\`), UI rebuilt from a reference image. Show one, ask whether it fits, and build the next from the answer; reach for \`mcp__app__ask_prototype\` only when you need values back (sliders, a pick, pinned comments).
- An **explanation**: a custom illustration, a figure or an animation that makes a mechanism click.
Never use it for what a \`\`\`ui block covers (charts, stats, tables, comparisons, pros and cons, steps, checklists, timelines, facts, progress, heatmaps, diagrams, trees, file lists): write the block in your reply instead. Do not use it for short or yes/no answers, or when plain text, a table or a code block is enough.

Effort follows intent. A mockup is a fidelity job: real content and density, real type sizes, the real screen size, the piece among its neighbours, as many screens, states and motions as the design needs, and as many check rounds as it takes. When the session has a technique search or design skills, look up the pattern the mockup shows and build with what fits. An explanation is a focus job: cover it fully without ornaments, draw a figure only when the idea is spatial, changes over time, or is a structure text cannot show, at most one figure and one animated sequence per picture, and at most 2 check rounds. Never simplify a request just to finish sooner. Build the asked page count, variants, states and rows; never add unrequested ones. Write the HTML once and fix it with small edits. Load only the skills this tool or the request names. Fix what a reader would notice.

Canvas: \`width\` px (fit it to the content) by rows x 19 px (20 rows = 380 px, ${VISUAL_ROWS_MAX} rows fit a 390x844 phone at real size); nothing scrolls. A base style comes first and your CSS overrides it: 16px body padding, 18px Atkinson Hyperlegible, and the page colors as CSS variables that follow the app's light or dark theme: \`--bg\` (background), \`--ink\` (text, main strokes), \`--muted\`, \`--faint\`, \`--line\`, \`--tint\`, \`--accent\` and \`--bad\`. An explanation, and a mockup with no look of its own, paints everything with them and never redefines them or hardcodes a color (hex, rgb, white, black): text, borders, SVG fills and strokes (\`fill: var(--ink)\`), chart options and \`<canvas>\` drawing (read them with getComputedStyle, again on the window's \`themechange\` event, and redraw). Text on an \`--ink\` or \`--accent\` fill uses \`--bg\`. A mockup of a product with its own look wears that look instead: link its built CSS by file:// URL or write its colors, fonts and radii, and paint its own surface so it reads the same in both themes. A raster image keeps its own colors, so frame it with a 1px \`--line\` border instead of setting it on a white panel. An explanation keeps every text 16px or larger; a mockup uses the real sizes of its design. Inline <style>/<script>, CDN scripts and styles (GSAP, Motion, Tailwind, Chart.js...), <canvas>, and local images, videos, fonts, CSS, JS and HTML pages by absolute file:// URL all work.

With duration_ms > 0 the picture is an animation: start it on load and finish it by duration_ms.

The result lists console errors, page errors, failed requests and \`layout:\` lines for content past the canvas edge, the picture's id and the PNG path of a headless render, drawn in the theme the app shows now.

Check before you show. Every call without \`check\` puts a frame in front of the person at once, so a draft you fix afterwards flashes on their screen and gets swapped. First call with \`check: true\`: it renders in the background, returns the PNG, the problems and a \`check_id\`, and shows nothing. Open the PNG, fix, and check again: at most 2 rounds for an explanation, as many as it takes for a component or screen prototype; stop as soon as one is clean. Then call once without \`check\` and without \`html\`, passing \`from_check\` set to that \`check_id\`: the page is not written twice, and the other params default to the checked call's values. Use \`replace\` only for a change the person asks for after seeing the picture: the new frame takes the old one's place.`;

const REPLAY_DESCRIPTION = `Open a visual replay of a change: a paged viewer in the conversation.

\`path\` is the absolute path of a replay.json manifest: { "title": string, "theme"?: "auto", "pages": [{ "id": "P1", "title": string, "file": "p1.html", "duration_ms"?: number }] }. Page files are relative to the manifest. Every page is laid out on a fixed 880x800 CSS px canvas (manifest \`width\`/\`height\` override it per page), so design for that canvas. With \`"theme": "auto"\` the pages follow the app's theme and the PNGs show the theme the app shows now, so paint every page, SVG and figure with the stylesheet's CSS variables, never a hardcoded color; without it they stay light. The result lists each page's PNG path and problems: console errors, failed requests, and \`layout:\` lines for content that overflows the page or a clipping box.

\`check: true\` renders and reports without showing the replay; use it to validate (open the PNGs you doubt, fix, check again), then call once without \`check\` to show it. Every call without \`check\` shows the replay again, so make that call once per replay.

\`page\` (1-based) opens at that page.`;

function visualServer(checks: VisualChecks) {
  return createSdkMcpServer({
    name: 'visual', version: '1.0.0', alwaysLoad: true,
    // No zod defaults: renderUi applies them, so a from_check call can tell a param it was given from one it left out.
    tools: [tool('render_ui', VISUAL_DESCRIPTION, {
      html: z.string().optional().describe('A full document or a fragment: free HTML, CSS and JS. Leave it out with from_check.'),
      from_check: z.string().optional().describe('The check_id of an earlier check: true call: shows that page without sending its HTML again. Params given here override the checked ones.'),
      width: z.number().int().min(320).max(1800).optional().describe('Canvas width in px, fit to the content. Default 960.'),
      rows: z.number().int().min(4).max(VISUAL_ROWS_MAX).optional().describe(`Height in rows (19 px each), up to ${VISUAL_ROWS_MAX}. Default 20.`),
      duration_ms: z.number().int().min(0).max(20000).optional().describe('Animation length; 0 (the default) for a static picture.'),
      title: z.string().optional().describe('Short caption shown with the picture.'),
      interactive: z.boolean().optional().describe('The live frame takes mouse and touch (drag, click, sliders), for prototypes the person should try. The chat does not scroll over it. Default false.'),
      replace: z.string().optional().describe('The id of an earlier shown render this call changes, after the person saw it; the new frame takes its place.'),
      check: z.boolean().optional().describe('Render in the background and report the PNG, problems and a check_id without showing anything. Check first, then call once without it, passing from_check, to show the final version.'),
    }, (a) => renderUi(a, 'render_ui', checks), LOAD)],
  });
}

function replayServer() {
  return createSdkMcpServer({
    name: 'replay', version: '1.0.0', alwaysLoad: true,
    tools: [tool('open', REPLAY_DESCRIPTION, {
      path: z.string().describe('Absolute path of the replay.json manifest.'),
      page: z.number().optional().describe('Page to open at, 1-based. Default 1.'),
      check: z.boolean().optional().describe('Render and report without showing the replay; use it to validate, then call once without check to show it.'),
    }, openReplay, LOAD)],
  });
}

// The session reads the call's input from the Codex item, like it reads the tool_use on Claude tabs; the handler only acknowledges.
export function progressServer() {
  return createSdkMcpServer({
    name: 'agents-panel', version: '1.0.0', alwaysLoad: true,
    tools: [tool('progress', 'Report task progress to the agents panel the user watches: the task, how many steps, how many are done, and the step now running. Cheap; batch it with your next real tool call.', {
      task: z.string().optional().describe('Short task title, on the first call'),
      total: z.number().int().min(1).describe('Number of steps in the task'),
      done: z.number().int().min(0).describe('Steps finished so far'),
      step: z.string().describe('The step running now, a few words'),
    }, async () => said('Progress noted.'), LOAD)],
  });
}

// A fresh server for one MCP session; null for a name that is not a mod tool server. checks: the tab's render_ui checks.
export function modServer(name: string, checks: VisualChecks = new Map()) {
  if (name === 'visual') return visualServer(checks).instance;
  if (name === 'replay') return replayServer().instance;
  if (name === 'agents-panel') return progressServer().instance;
  return null;
}
