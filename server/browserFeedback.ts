import { randomUUID } from 'node:crypto';
import { mkdir, readdir, rm, writeFile } from 'node:fs/promises';
import { SourceMap } from 'node:module';
import { join } from 'node:path';
import { CACHE_DIR } from './config.ts';
import { localUrl } from './files.ts';
import { tr } from './i18n.ts';
import { say } from './modelText.ts';
import type { BrowserClientMessage, BrowserFeedback } from './protocol.ts';

type Send = (method: string, params?: object) => Promise<any>;
type Cdp = { send: (method: string, params?: object, session?: string) => Promise<any> };
type Spot = { file: string; line: number; column: number };
// source: a line in the file the user wrote. at: only a frame in the served module, whose lines count transformed code.
type Component = { name: string; source?: Spot; at?: Spot };
type Details = ReturnType<typeof describe>;
type Rect = { x: number; y: number; width: number; height: number };
type Feedback = Exclude<Extract<BrowserClientMessage, { type: 'feedback' }>, { action: 'marks' }>;
type FeedbackAnchor = { locator: string | Rect; frame?: string; framePath?: string };
export type FeedbackAnchors = Map<string, FeedbackAnchor>;
export type FeedbackPin = { id: string; number: number };
type PinAnchor = FeedbackPin & { locator: string | Rect };
const dir = join(CACHE_DIR, 'browser', 'feedback');
const world = 'tarcsweb-feedback';
const layer = '__tarcswebFeedback';

// Runs on the resolved node; React metadata is best effort and never inferred from DOM class names.
function describe(this: Element, chipOnly = false) {
  const e = this;
  const r = e.getBoundingClientRect();
  const path: string[] = [];
  for (let n: Element | null = chipOnly ? null : e; n; n = n.parentElement) {
    if (n.id) { path.unshift(`#${CSS.escape(n.id)}`); break; }
    const siblings = n.parentElement ? [...n.parentElement.children].filter((s) => s.tagName === n!.tagName) : [n];
    path.unshift(n.localName + (siblings.length > 1 ? `:nth-of-type(${siblings.indexOf(n) + 1})` : ''));
  }
  const styles = chipOnly ? null : getComputedStyle(e);
  const computed = styles ? Object.fromEntries(['color', 'background-color', 'font-size', 'font-family', 'display', 'position'].map((k) => [k, styles.getPropertyValue(k)])) : {};
  const key = Object.keys(e).find((k) => k.startsWith('__reactFiber$'));
  let fiber = key ? (e as any)[key] : null;
  let child = fiber;
  const components: Component[] = [];
  for (let i = 0; fiber && i < 50 && components.length < (chipOnly ? 1 : 6); i++, child = fiber, fiber = fiber._debugOwner ?? fiber.return) {
    const t = fiber.type;
    if (typeof t !== 'function' && typeof t !== 'object') continue;
    const name = t?.displayName || t?.name || t?.render?.displayName || t?.render?.name;
    if (!name) continue;
    // Where this component renders the previous one: React 18 keeps the JSX source, React 19 only a call stack.
    const source = child._debugSource;
    const stack = child._debugStack?.stack;
    const frame = typeof stack === 'string' ? stack.split('\n').slice(1).find((s: string) => !/(node_modules|\/deps\/)/.test(s)) : null;
    const at = frame?.trim().replace(/^at (?:.*? \()?/, '').replace(/\)$/, '').match(/^(.*):(\d+):(\d+)$/);
    components.push({ name, ...(source ? { source: { file: source.fileName, line: source.lineNumber, column: source.columnNumber } }
      : at ? { at: { file: at[1], line: Number(at[2]), column: Number(at[3]) } } : {}) });
  }
  return { url: location.href, tag: e.localName, id: e.id, classes: [...e.classList], selector: path.join(' > '), text: chipOnly ? '' : (e instanceof HTMLElement ? e.innerText : e.textContent || '').slice(0, 200),
    box: { x: r.x, y: r.y, width: r.width, height: r.height }, computed, components,
    clip: { x: Math.max(0, r.x + scrollX), y: Math.max(0, r.y + scrollY), width: r.width, height: r.height, scale: 1 } };
}

function areaDetails(rect: Rect, inspect: typeof describe) {
  const best: { element: Element; score: number }[] = [];
  for (const element of document.body?.querySelectorAll('*') ?? []) {
    const box = element.getBoundingClientRect();
    const w = Math.min(box.right, rect.x + rect.width) - Math.max(box.left, rect.x);
    const h = Math.min(box.bottom, rect.y + rect.height) - Math.max(box.top, rect.y);
    if (w <= 0 || h <= 0 || getComputedStyle(element).visibility !== 'visible') continue;
    const score = (w * h) / (box.width * box.height) + (element.matches('button, a, input, select, textarea, [role], h1, h2, h3') ? 1 : 0);
    if (best.length === 5 && score <= best[4].score) continue;
    best.push({ element, score });
    best.sort((a, b) => b.score - a.score);
    if (best.length > 5) best.pop();
  }
  return { url: location.href, elements: best.map(({ element }) => inspect.call(element)) };
}

// Runs in the isolated world. Only the fixed, inert host is shared with the page.
function createLayer() {
  const host = document.createElement('tarcsweb-feedback');
  host.style.cssText = 'all:initial!important;position:fixed!important;inset:0!important;display:block!important;contain:strict!important;z-index:2147483647!important;pointer-events:none!important';
  const root = host.attachShadow({ mode: 'closed' });
  const style = new CSSStyleSheet();
  style.replaceSync(`
    * { box-sizing: border-box; pointer-events: none; }
    .outline { position: absolute; top: 0; left: 0; outline: 2px solid var(--accent, #d97757); border-radius: 4px; }
    .chip, .pin { position: absolute; background: var(--accent, #d97757); color: white; font: 600 12px/20px system-ui, sans-serif; }
    .chip { bottom: calc(100% + 4px); left: -2px; padding: 0 6px; border-radius: 4px; white-space: nowrap; }
    .outline.low .chip { top: calc(100% + 4px); bottom: auto; }
    .pin { top: 0; left: 0; width: 20px; height: 20px; border-radius: 50%; text-align: center; }
  `);
  root.adoptedStyleSheets = [style];
  const outline = document.createElement('div');
  outline.className = 'outline';
  const chip = document.createElement('span');
  chip.className = 'chip';
  outline.append(chip);
  root.append(outline);
  const anchors = new Map<string, Element | Rect>();
  let hovering: Element | null = null;
  let pins: { outline: HTMLElement; badge: HTMLElement; anchor: Element | Rect }[] = [];
  let frame = 0;
  const observer = new ResizeObserver(schedule);
  const position = (element: HTMLElement, x: number, y: number) => {
    element.style.transform = `translate(${x}px, ${y}px)`;
  };
  const size = (element: HTMLElement, rect: Rect) => {
    position(element, rect.x, rect.y);
    element.style.width = `${rect.width}px`;
    element.style.height = `${rect.height}px`;
  };
  const accent = (element: HTMLElement, color?: string) => {
    element.style.setProperty('--accent', color && CSS.supports('color', color) ? color : '');
  };
  function draw() {
    frame = 0;
    const box = hovering?.isConnected ? hovering.getBoundingClientRect() : null;
    outline.hidden = !box;
    if (box) {
      size(outline, box);
      outline.classList.toggle('low', box.y < 24);
    }
    for (const { outline, badge, anchor } of pins) {
      const rect = anchor instanceof Element ? anchor.getBoundingClientRect() : { ...anchor, x: anchor.x - scrollX, y: anchor.y - scrollY };
      const width = document.documentElement.clientWidth;
      const height = document.documentElement.clientHeight;
      badge.hidden = outline.hidden = (anchor instanceof Element && !anchor.isConnected)
        || rect.x + rect.width <= 0 || rect.y + rect.height <= 0 || rect.x >= width || rect.y >= height;
      size(outline, rect);
      position(badge, Math.max(0, Math.min(width - 20, rect.x - 10)), Math.max(0, Math.min(height - 20, rect.y - 10)));
    }
  }
  function schedule() {
    if (!frame) frame = requestAnimationFrame(draw);
  }
  function sync() {
    observer.disconnect();
    if (hovering || pins.length) {
      if (!host.isConnected) {
        document.documentElement.append(host);
        addEventListener('scroll', schedule, true);
        addEventListener('resize', schedule);
      }
      observer.observe(document.documentElement);
      if (hovering) observer.observe(hovering);
      for (const { anchor } of pins) if (anchor instanceof Element) observer.observe(anchor);
      draw();
    } else {
      host.remove();
      removeEventListener('scroll', schedule, true);
      removeEventListener('resize', schedule);
      cancelAnimationFrame(frame);
      frame = 0;
    }
  }
  return {
    hover(element: Element | null, name = '', color?: string) {
      hovering = element;
      chip.textContent = name;
      accent(outline, color);
      sync();
    },
    anchor(id: string, anchor: Element | Rect) {
      anchors.set(id, anchor);
      if (anchors.size > 40) anchors.delete(anchors.keys().next().value!);
    },
    marks(marks: PinAnchor[], color?: string, loaded = false) {
      for (const { outline, badge } of pins) {
        outline.remove();
        badge.remove();
      }
      const missing: string[] = [];
      pins = marks.flatMap(({ id, number, locator }) => {
        const previous = anchors.get(id);
        const anchor = previous instanceof Element && previous.isConnected ? previous
          : typeof locator === 'string' ? document.querySelector(locator) : locator;
        if (!anchor) {
          if (loaded && document.readyState === 'complete') missing.push(id);
          return [];
        }
        const outline = document.createElement('div');
        outline.className = 'outline';
        const badge = document.createElement('span');
        badge.className = 'pin';
        badge.textContent = String(number);
        accent(outline, color);
        accent(badge, color);
        root.append(outline, badge);
        return [{ outline, badge, anchor }];
      });
      sync();
      return missing;
    },
    suspend(hidden: boolean) {
      host.style.setProperty('visibility', hidden ? 'hidden' : 'visible', 'important');
    },
  };
}

// Runs in the page, so the dev server answers these fetches like the module loads it already served.
async function sourceMaps(urls: string[]) {
  return Promise.all(urls.map(async (u) => {
    try {
      const code = await (await fetch(u)).text();
      const ref = /\/\/[#@] ?sourceMappingURL=(\S+)\s*$/.exec(code)?.[1];
      if (!ref) return null;
      const url = new URL(ref, u).href;
      const map = await (await fetch(url)).text();
      return map.length < 5e6 ? { url, map } : null;
    } catch {
      return null;
    }
  }));
}

// A source as the path the user knows: the dev server's path for its own files, else the name the map gives.
function shown(file: string, base: string) {
  try {
    const u = new URL(file, base);
    return ['http:', 'https:', 'file:'].includes(u.protocol) ? decodeURIComponent(u.pathname) : file;
  } catch {
    return file;
  }
}

// React 19 frames point into the served module; its source map gives the line in the original file.
async function locate(send: Send, components: Component[]) {
  const urls = [...new Set(components.flatMap((c) => (c.at && /^https?:/.test(c.at.file) ? [c.at.file] : [])))];
  if (!urls.length) return;
  const { result } = await send('Runtime.evaluate', { expression: `(${sourceMaps})(${JSON.stringify(urls)})`, awaitPromise: true, returnByValue: true });
  const maps = new Map<string, { map: SourceMap; base: string }>();
  (result?.value as ({ url: string; map: string } | null)[] | undefined)?.forEach((m, i) => {
    if (!m) return;
    // A map that does not parse leaves that location marked unavailable.
    try {
      maps.set(urls[i], { map: new SourceMap(JSON.parse(m.map)), base: m.url.startsWith('data:') ? urls[i] : m.url });
    } catch {}
  });
  for (const c of components) {
    const m = c.at && maps.get(c.at.file);
    if (!m) continue;
    const o = m.map.findOrigin(c.at!.line, c.at!.column);
    if ('fileName' in o && o.fileName) c.source = { file: shown(o.fileName, m.base), line: o.lineNumber, column: o.columnNumber };
  }
}

function label(d: Details) {
  const text = d.text.replace(/\s+/g, ' ').trim();
  const what = d.tag + (d.id ? `#${d.id}` : d.classes[0] ? `.${d.classes[0]}` : '');
  const quote = text ? ` "${text.length > 24 ? `${text.slice(0, 24)}…` : text}"` : '';
  return `${d.components[0] ? `${d.components[0].name} › ` : ''}${what}${quote}`;
}

function report(d: Details, page = true) {
  const b = d.box;
  const lines = [
    ...(page ? [`${say('Page', 'Página')}: ${d.url}`] : []),
    `${say('Element', 'Elemento')}: <${d.tag}${d.id ? ` id="${d.id}"` : ''}${d.classes.length ? ` class="${d.classes.join(' ')}"` : ''}>`,
    `${say('Selector', 'Seletor')}: ${d.selector}`,
    ...(d.text.trim() ? [`${say('Text', 'Texto')}: ${JSON.stringify(d.text.trim())}`] : []),
    `${say('Box', 'Caixa')}: ${Math.round(b.width)}×${Math.round(b.height)} ${say('at', 'em')} x ${Math.round(b.x)}, y ${Math.round(b.y)} (${say('CSS px in the viewport', 'px CSS na área visível')})`,
    `${say('Styles', 'Estilos')}: ${Object.entries(d.computed).map(([k, v]) => `${k}: ${v}`).join('; ')}`,
  ];
  if (!d.components.length) lines.push(say('React: no component found (needs a React dev build)', 'React: nenhum componente encontrado (precisa de um build de desenvolvimento do React)'));
  else lines.push(say('React components, nearest first; each location is the JSX in that component that leads to this element:', 'Componentes React, do mais próximo ao mais distante; cada local é o JSX daquele componente que leva a este elemento:'), ...d.components.map((c) => `  ${c.name}${
    c.source ? ` ${say('at', 'em')} ${c.source.file}:${c.source.line}:${c.source.column}` : c.at ? ` ${say('in', 'em')} ${shown(c.at.file, c.at.file)} ${say('(original line unavailable)', '(linha original indisponível)')}` : ` ${say('(location unavailable)', '(local indisponível)')}`}`));
  return lines.join('\n');
}

async function saveCapture(id: string, png: Buffer) {
  await mkdir(dir, { recursive: true });
  const path = join(dir, `${Date.now()}-${id}.png`);
  await writeFile(path, png);
  // At most 40 captures survive, including captures from previous server runs.
  const files = (await readdir(dir)).filter((n) => n.endsWith('.png')).sort();
  await Promise.all(files.slice(0, Math.max(0, files.length - 40)).map((n) => rm(join(dir, n), { force: true })));
  return path;
}

export class BrowserFeedbackLayer {
  private send: Send;
  private main: string;
  private contexts = new Map<string, number>();
  private queue: Promise<unknown> = Promise.resolve();
  private hoverRequest = 0;
  private hoverContext?: number;
  private hoverNode?: number;
  private hoverColor?: string;
  private anchors: FeedbackAnchors;

  constructor(cdp: Cdp, session: string, main: string, anchors: FeedbackAnchors) {
    this.send = (method, params = {}) => cdp.send(method, params, session);
    this.main = main;
    this.anchors = anchors;
  }

  request(m: Feedback) {
    const seq = ++this.hoverRequest;
    const next = this.queue.then(() => m.action === 'hover' && seq !== this.hoverRequest ? null : this.handle(m, seq));
    this.queue = next.catch(() => {});
    return next;
  }

  marks(pins: FeedbackPin[], color?: string, loaded = false) {
    if (!pins.length) ++this.hoverRequest;
    const next = this.queue.then(async () => {
      if (!pins.length) await this.hide();
      const frames = new Map<string, PinAnchor[]>();
      const framePaths = new Map<string, string>();
      const idsByPath = new Map<string, string>();
      if (pins.length) {
        const { frameTree } = await this.send('Page.getFrameTree');
        const collect = (tree: { frame: { id: string; url: string }; childFrames?: typeof tree[] }, path = '') => {
          frames.set(tree.frame.id, []);
          if (path) {
            framePaths.set(tree.frame.id, path);
            idsByPath.set(path, tree.frame.id);
          }
          tree.childFrames?.forEach((child, index) => collect(child, `${path}/${index}:${encodeURIComponent(child.frame.url)}`));
        };
        collect(frameTree);
      } else for (const frame of this.contexts.keys()) frames.set(frame, []);
      const missing: string[] = [];
      for (const pin of pins) {
        const anchor = this.anchors.get(pin.id);
        let frame = anchor?.frame ?? this.main;
        if (anchor?.framePath && !frames.has(frame)) frame = idsByPath.get(anchor.framePath) ?? frame;
        const entries = frames.get(frame);
        if (anchor && entries) {
          if (anchor.frame) {
            anchor.framePath = framePaths.get(frame);
            anchor.frame = frame;
          }
          entries.push({ ...pin, locator: anchor.locator });
        }
        else if (loaded) missing.push(pin.id);
      }
      for (const [frame, entries] of frames) {
        const ctx = entries.length ? await this.context(frame) : this.contexts.get(frame);
        if (ctx === undefined) continue;
        missing.push(...await this.evaluate(`globalThis.${layer}.marks(${JSON.stringify(entries)}, ${JSON.stringify(color)}, ${loaded})`, ctx));
      }
      return missing;
    });
    this.queue = next.catch(() => {});
    return next;
  }

  navigated(frame: string) {
    const context = this.contexts.get(frame);
    if (this.hoverContext === context) {
      this.hoverContext = undefined;
      this.hoverNode = undefined;
    }
    this.contexts.delete(frame);
  }

  private async evaluate(expression: string, contextId?: number) {
    const result = await this.send('Runtime.evaluate', { expression, contextId, awaitPromise: true, returnByValue: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    return result.result.value;
  }

  private async context(frame: string) {
    const previous = this.contexts.get(frame);
    if (previous !== undefined) return previous;
    const { executionContextId: context } = await this.send('Page.createIsolatedWorld', { frameId: frame, worldName: world });
    await this.evaluate(`void (globalThis.${layer} ??= (${createLayer})())`, context);
    this.contexts.set(frame, context);
    return context;
  }

  private async onNode(backendNodeId: number, functionDeclaration: string, args: unknown[], executionContextId?: number) {
    const { object } = await this.send('DOM.resolveNode', { backendNodeId, executionContextId });
    try {
      const result = await this.send('Runtime.callFunctionOn', {
        objectId: object.objectId, functionDeclaration, arguments: args.map((value) => ({ value })), returnByValue: true,
      });
      if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
      return result.result.value;
    } finally {
      await this.send('Runtime.releaseObject', { objectId: object.objectId }).catch(() => {});
    }
  }

  private layers(call: string) {
    return Promise.all([...this.contexts.values()].map((ctx) => this.evaluate(`void globalThis.${layer}.${call}`, ctx).catch(() => {})));
  }

  private async hide() {
    const ctx = this.hoverContext;
    this.hoverContext = undefined;
    this.hoverNode = undefined;
    if (ctx !== undefined) await this.evaluate(`void globalThis.${layer}.hover(null)`, ctx).catch(() => {});
  }

  private async handle(m: Feedback, seq: number): Promise<BrowserFeedback | null> {
    if (m.action === 'off') {
      await this.hide();
      return null;
    }
    if (m.action !== 'hover') await this.hide();
    if (m.action !== 'hover' && m.action !== 'pick' && m.action !== 'area' && m.action !== 'screenshot') throw new Error('Unknown feedback action');
    const id = randomUUID();
    let details: Details[] = [];
    let clip: Rect;
    let box: Rect | undefined;
    let name: string;
    let url: string | undefined;
    let anchor: FeedbackAnchor | undefined;
    const { cssContentSize, cssVisualViewport: view } = m.action === 'hover' ? {} : await this.send('Page.getLayoutMetrics');
    if (m.action === 'hover' || m.action === 'pick') {
      if (!Number.isFinite(m.x) || !Number.isFinite(m.y)) throw new Error('Invalid pick coordinates');
      const { backendNodeId, frameId } = await this.send('DOM.getNodeForLocation', { x: Math.round(m.x!), y: Math.round(m.y!), includeUserAgentShadowDOM: false });
      if (m.action === 'hover' && ((this.hoverNode === backendNodeId && this.hoverColor === m.color) || seq !== this.hoverRequest)) return null;
      const d: Details = await this.onNode(backendNodeId, describe.toString(), [m.action === 'hover']);
      const ctx = await this.context(frameId ?? this.main);
      if (m.action === 'hover') {
        if (seq !== this.hoverRequest) return null;
        if (this.hoverContext !== ctx) await this.hide();
        const chip = d.components[0] ? `${d.components[0].name} › ${d.tag}` : d.tag + (d.classes[0] ? `.${d.classes[0]}` : '');
        await this.onNode(backendNodeId, `function(name, color) { globalThis.${layer}.hover(this, name, color); }`, [chip, m.color], ctx);
        this.hoverContext = ctx;
        this.hoverNode = backendNodeId;
        this.hoverColor = m.color;
        return null;
      }
      await this.onNode(backendNodeId, `function(id) { globalThis.${layer}.anchor(id, this); }`, [id], ctx);
      anchor = { frame: frameId === this.main ? undefined : frameId, locator: d.selector };
      if (frameId && frameId !== this.main) {
        const { model } = await this.send('DOM.getBoxModel', { backendNodeId });
        const quad = model.border as number[];
        const xs = quad.filter((_, i) => i % 2 === 0);
        const ys = quad.filter((_, i) => i % 2 === 1);
        box = { x: Math.min(...xs), y: Math.min(...ys), width: Math.max(...xs) - Math.min(...xs), height: Math.max(...ys) - Math.min(...ys) };
        clip = { ...box, x: Math.max(0, box.x + view.pageX), y: Math.max(0, box.y + view.pageY) };
      } else {
        box = d.box;
        clip = d.clip;
      }
      details = [d];
      name = label(d);
    } else if (m.action === 'area') {
      if (![m.x, m.y, m.w, m.h].every(Number.isFinite) || m.w <= 0 || m.h <= 0) throw new Error('Invalid capture area');
      const x = Math.max(0, Math.round(m.x));
      const y = Math.max(0, Math.round(m.y));
      box = { x, y, width: Math.min(Math.round(m.x + m.w), view.clientWidth) - x, height: Math.min(Math.round(m.y + m.h), view.clientHeight) - y };
      if (box.width <= 0 || box.height <= 0) throw new Error('Capture area is outside the viewport');
      clip = { ...box, x: x + view.pageX, y: y + view.pageY };
      const area = await this.evaluate(`(${areaDetails})(${JSON.stringify(box)}, ${describe})`);
      details = area.elements;
      url = area.url;
      name = tr('Area {size}', { size: `${box.width}×${box.height}` });
      anchor = { locator: clip };
    } else {
      clip = { x: 0, y: 0, width: cssContentSize.width, height: cssContentSize.height };
      name = tr('Full page');
      url = await this.evaluate('location.href');
    }
    if (!clip.width || !clip.height) throw new Error('Empty capture');
    let data: string;
    await this.layers('suspend(true)');
    try {
      const onScreen = !!box && box.x >= 0 && box.y >= 0 && box.x + box.width <= view.clientWidth && box.y + box.height <= view.clientHeight;
      const scale = Math.min(1, 4096 / Math.max(clip.width, clip.height));
      ({ data } = await this.send('Page.captureScreenshot', { format: 'png', captureBeyondViewport: !onScreen, clip: { ...clip, scale } }));
    } finally {
      await this.layers('suspend(false)');
    }
    const path = await saveCapture(id, Buffer.from(data, 'base64'));
    if (anchor) {
      this.anchors.set(id, anchor);
      if (this.anchors.size > 40) this.anchors.delete(this.anchors.keys().next().value!);
    }
    await locate((urls) => this.evaluate(`(${sourceMaps})(${JSON.stringify(urls)})`), details.flatMap((d) => d.components))
      .catch((error) => console.log('browser: feedback source maps', error));
    const page = `${tr('Page')}: ${url ?? ''}`;
    const text = m.action === 'pick' ? report(details[0]) : m.action === 'area' && box
      ? [page, tr('Area {size} at x {x}, y {y} (CSS px in the viewport)', { size: `${box.width}×${box.height}`, x: String(box.x), y: String(box.y) }), ...details.map((d) => report(d, false))].join('\n\n')
      : `${page}\n${tr('Full-page screenshot')}`;
    return { id, src: localUrl(path), name, text };
  }
}
