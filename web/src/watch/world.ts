import { tr, locale } from '../i18n.ts';
import { toolLabel } from '../agentActivity.ts';
import { clamp, eio, eo, fit, hash } from '../robot.tsx';
import { activityOf } from '../led.tsx';
import { actionPhrase, cardSlots, packCards, type AgentEnd, type CheckAt, type Row, type Say, type Station, type WatchModel } from './model.ts';
import { BOT_H, FLY, LANE_Y0, RISE, live, pose, stepX, type Pose } from './lanes.ts';
import type { CheckKind } from '../../../server/protocol.ts';
import { BOX_HALF, LABEL_W, RH, baseOf, quiet, wallOf, type Box, type Node, type Story } from './story.ts';

// Watch mode's world, drawn on one canvas in world units (a 600-unit tall stage scaled to the area).
// Ported from notes/identity/watch/v3.html: the metal floor, workpads, the artifact he builds, rows and leader lines.

export const DH = 600;
export const G = 400;
const FT = 18;
const PANEL = 55;
const ROWS_SHOWN = 5;
const ART_SHOWN = 9;
const GLY = '░▒/\\<>+=*#%&0123456789ABCDEFX';
const MONO = '"CaskaydiaCove Nerd Font Mono","Intel One Mono",ui-monospace,monospace';
const pad2 = (i: number) => String(i).padStart(2, '0');
const lerp = (a: number, b: number, u: number) => a + (b - a) * u;
const PHASE: Record<string, string> = { explore: tr("EXPLORE"), build: tr("BUILD"), check: tr("CHECK") };

type Pal = {
  amber: string; ink: string; soft: string; muted: string; faint: string; red: string; green: string; morph: string; line: string; hot: string;
  slab: string[]; slabTop: string; seam: string; seamHi: string; streak: string; shadow: string; shadow2: string; cap: string; capTop: string;
  padIdle: string; padBusy: string; padDone: string; padBusyTop: string; padDoneTop: string; padText: string; padTextDone: string; padEdge: string;
  ped: string; pedTop: string; flash: string; glow: string; walk: string; plug: string; card: string; cardLine: string;
  cRead: [string, string]; cSearch: [string, string]; cEdit: [string, string]; cNew: [string, string]; cRun: [string, string];
  cFault: [string, string]; cRich: [string, string]; cOther: [string, string]; cFixed: [string, string]; beam: string;
  // Callout cards: a question open and answered, an error open and recovered (fill, stroke); glow tints as "r g b".
  nOpen: [string, string]; nDone: [string, string]; fOpen: [string, string]; fDone: [string, string]; glowRgb: string; redRgb: string;
  // Agent cards: running, returned (fill, stroke); the recess the face sits in; the progress track.
  aRun: [string, string]; aDone: [string, string]; slot: string; slotLine: string; barOff: string; barDone: string;
  // Story trees: each subagent's colour, by the order it started at its station; what a hollow node is filled with.
  subs: string[]; hole: string;
};
const DARK: Pal = {
  amber: '#e8b64c', ink: '#dcd7cc', soft: '#c4beb2', muted: '#a09b8f', faint: '#7d786d', red: '#d08a80', green: '#8fae8c', morph: '#b8954c', line: '#5a564d', hot: '#ffd27a',
  slab: ['#4a463f', '#3a3832', '#2d2b27', '#232220'], slabTop: '#77726a', seam: '#181715', seamHi: 'rgb(255 255 255 / .07)', streak: 'rgb(255 255 255 / .035)',
  shadow: 'rgb(0 0 0 / .22)', shadow2: 'rgb(0 0 0 / .25)', cap: '#5c5850', capTop: '#8a857a',
  padIdle: '#4a4740', padBusy: '#48433a', padDone: '#3d3a34', padBusyTop: '#c9b07a', padDoneTop: '#857658', padText: '#5d5950', padTextDone: '#9a8c6a', padEdge: '#1b1a17',
  ped: '#3a3731', pedTop: '#7a756b', flash: '#fff1cc', glow: 'rgb(232 182 76 / .2)', walk: 'rgb(246 204 112 / .95)', plug: '#26241f',
  card: '#22211d', cardLine: '#4a4740',
  cRead: ['#23221e', '#8d877b'], cSearch: ['#23221e', '#6d685e'], cEdit: ['#7d6230', '#e8b64c'], cNew: ['#e8b64c', '#ffe1a0'], cRun: ['#2b2925', '#6d685e'],
  cFault: ['#6e3a33', '#d08a80'], cRich: ['#a7c49f', '#e4f0dc'], cOther: ['#23221e', '#5a564d'], cFixed: ['#33302b', '#6b5a52'], beam: '#e8b64c',
  nOpen: ['#2b271e', '#e8b64c'], nDone: ['#21231f', '#6b7d68'], fOpen: ['#2c201d', '#d08a80'], fDone: ['#22211d', '#5a564d'], glowRgb: '232 182 76', redRgb: '208 138 128',
  aRun: ['#2b271e', '#e8b64c'], aDone: ['#22211d', '#6d685e'], slot: '#171614', slotLine: '#3d3a34', barOff: '#34322d', barDone: '#8a7a55',
  // No greens, ambers or reds: a box's border uses those for its state.
  subs: ['#6fa3db', '#c294d6', '#79c2c2', '#9a96e8', '#e08fc0'], hole: '#1e1d1a',
};
const LIGHT: Pal = {
  amber: '#b7841f', ink: '#2b2a27', soft: '#4a4842', muted: '#747168', faint: '#a9a59a', red: '#9f2f2d', green: '#3f7a45', morph: '#a8812f', line: '#c9c3b5', hot: '#d99a1c',
  slab: ['#e2ddd0', '#d3cdbf', '#c5bfaf', '#b8b1a1'], slabTop: '#f7f4ec', seam: '#9e9787', seamHi: 'rgb(255 255 255 / .55)', streak: 'rgb(255 255 255 / .3)',
  shadow: 'rgb(43 42 39 / .08)', shadow2: 'rgb(43 42 39 / .1)', cap: '#aaa394', capTop: '#ece8dd',
  padIdle: '#b9b2a2', padBusy: '#eadfc2', padDone: '#ddd6c4', padBusyTop: '#b7841f', padDoneTop: '#a8925f', padText: '#a39c8c', padTextDone: '#86703f', padEdge: '#a39c8c',
  ped: '#d3ccbc', pedTop: '#f2eee4', flash: '#fff6df', glow: 'rgb(183 132 31 / .18)', walk: 'rgb(183 132 31 / .95)', plug: '#f6f3ec',
  card: '#fffdf8', cardLine: '#d8d2c4',
  cRead: ['#f4f1ea', '#8d877b'], cSearch: ['#f4f1ea', '#b3ad9f'], cEdit: ['#ecd6a4', '#b7841f'], cNew: ['#c9952c', '#7c5612'], cRun: ['#eeeae0', '#a9a39a'],
  cFault: ['#f5d9d5', '#9f2f2d'], cRich: ['#cfe1c9', '#3f7a45'], cOther: ['#f4f1ea', '#c9c3b5'], cFixed: ['#eee9df', '#b9a99f'], beam: '#c99325',
  nOpen: ['#fbf2dd', '#b7841f'], nDone: ['#f1f5ef', '#7d9a78'], fOpen: ['#fcebe8', '#9f2f2d'], fDone: ['#fffdf8', '#d8d2c4'], glowRgb: '183 132 31', redRgb: '159 47 45',
  aRun: ['#fbf2dd', '#b7841f'], aDone: ['#fffdf8', '#c9c3b5'], slot: '#2c2b27', slotLine: '#1b1a17', barOff: '#e4dfd3', barDone: '#c2ae80',
  subs: ['#2f6fb0', '#8a4fa0', '#2f8585', '#5a55c0', '#b0457e'], hole: '#faf9f5',
};

export type Area = { x: number; y: number; w: number; h: number };
export type Info = { k: string; tone?: 'red' | 'green' | ''; title: string; path?: string; rows: [string, string, string?][] };
// quiet: takes clicks but shows no hover card (that agent's side panel is already open).
export type Hit = { x: number; y: number; w: number; h: number; key: string; info: () => Info; quiet?: boolean };
type Cell = { t: number; n: number; k: 'read' | 'search' | 'edit' | 'new' | 'run' | 'fault' | 'fixed' | 'needs' | 'rich' | 'agent' | 'other'; col?: string };
type G2 = CanvasRenderingContext2D;
// Callout cards sit right of the station, above the floor; each hangs off its own plug by a leader line.
const SLOT = { dx: 230, y: G - 334, w: 340, gap: 9, col: 384 };
// Cards end above this line, so he never walks through one.
const HEAD = G - 156;
const PLUG = 100;
const ART = -128;
// A card in its column, with the floor plug its leader line rises from.
type Placed = { r: Row; x: number; y: number; w: number; h: number; px: number };
// The robot's panel centre above the floor and its dot pitch, in world units: where a face lifts from and lands.
const FACE_Y = G - 52;
const FACE_P = 30;
// A lane robot's dot pitch: its three slabs side by side.
const MINI_P = BOT_H * 0.3;

const CHECK_WORD: Record<CheckKind, string> = { types: tr("types"), tests: tr("tests"), build: tr("build##check"), lint: 'lint' };
// A check's short name: "tsc" when the command says so, else its kind.
export const checkName = (kind: CheckKind, text: string) => (kind === 'types' && /\btsc\b/.test(text) ? 'tsc' : CHECK_WORD[kind]);
export const checkText = (c: { kind: CheckKind; label: string; state: CheckAt['state'] }) => tr("{name} {status}", { name: checkName(c.kind, c.label), status: tr(c.state === 'running' ? "running" : c.state === 'failed' ? "failed" : "ok") });

const ANSWERS: Record<string, string> = {
  'Sent back': tr('Sent back'),
  Approved: tr('Approved'),
  Declined: tr('Declined'),
  Answered: tr('Answered'),
  Allowed: tr('Allowed'),
  Denied: tr('Denied'),
  Recovered: tr('Recovered'),
};
export const answerLabel = (answer: string) => ANSWERS[answer] ?? answer;

// The newest result of each kind of check, oldest kind first.
export function latestChecks(list: readonly CheckAt[]) {
  const by = new Map<CheckKind, CheckAt>();
  for (const c of list) (by.delete(c.kind), by.set(c.kind, c));
  return [...by.values()];
}

// Durations read like the scrubber: "4.2 s", "1:05", "1:02:05".
export function dur(s: number) {
  if (!(s >= 0)) return '';
  if (s < 60) return `${s < 10 ? s.toFixed(1) : Math.round(s)} s`;
  const n = Math.round(s), m = Math.floor(n / 60), h = Math.floor(m / 60), p = (v: number) => String(v).padStart(2, '0');
  return h ? `${h}:${p(m % 60)}:${p(n % 60)}` : `${m}:${p(n % 60)}`;
}

// The point a fraction u along a polyline: where a growing edge's tip is.
function polyAt(pts: [number, number][], u: number): [number, number] {
  let len = 0;
  for (let i = 1; i < pts.length; i++) len += Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]);
  let left = clamp(u, 0, 1) * len;
  for (let i = 1; i < pts.length; i++) {
    const [ax, ay] = pts[i - 1], [bx, by] = pts[i], d = Math.hypot(bx - ax, by - ay);
    if (left <= d) return [ax + ((bx - ax) * left) / (d || 1), ay + ((by - ay) * left) / (d || 1)];
    left -= d;
  }
  return pts[pts.length - 1];
}

// Story tree timing, in view seconds: an edge's growth (eased) and a cable up to a subagent's box.
const GROW = 0.45;
const CABLE = 1.1;
const POP = 0.22;
// How far left of a stop its incoming edge may start (a run along the ceiling).
const TOP_REACH = 260;
// An orthogonal polyline with each corner rounded (radius up to r, never past half a segment), sampled so it can grow
// like any other polyline.
function ortho(pts: [number, number][], r: number): [number, number][] {
  const out: [number, number][] = [pts[0]];
  for (let i = 1; i < pts.length - 1; i++) {
    const [ax, ay] = pts[i - 1], [bx, by] = pts[i], [cx, cy] = pts[i + 1];
    const l1 = Math.hypot(bx - ax, by - ay), l2 = Math.hypot(cx - bx, cy - by), k = Math.min(r, l1 / 2, l2 / 2);
    if (k < 0.5) {
      out.push([bx, by]);
      continue;
    }
    const p0x = bx + ((ax - bx) * k) / l1, p0y = by + ((ay - by) * k) / l1, p1x = bx + ((cx - bx) * k) / l2, p1y = by + ((cy - by) * k) / l2;
    out.push([p0x, p0y]);
    for (let q = 1; q <= 6; q++) {
      const u = q / 6, v = 1 - u;
      out.push([v * v * p0x + 2 * v * u * bx + u * u * p1x, v * v * p0y + 2 * v * u * by + u * u * p1y]);
    }
  }
  out.push(pts[pts.length - 1]);
  return out;
}

// A polyline stroked up to a fraction of its length, so a leader line draws out from its plug.
function polyTo(g: G2, pts: [number, number][], u: number) {
  if (u <= 0) return;
  let len = 0;
  for (let i = 1; i < pts.length; i++) len += Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]);
  let left = Math.min(1, u) * len;
  g.beginPath();
  g.moveTo(pts[0][0], pts[0][1]);
  for (let i = 1; i < pts.length && left > 0; i++) {
    const [ax, ay] = pts[i - 1], [bx, by] = pts[i], d = Math.hypot(bx - ax, by - ay), v = Math.min(1, left / (d || 1));
    g.lineTo(ax + (bx - ax) * v, ay + (by - ay) * v);
    left -= d;
  }
  g.stroke();
}

// Soft light baked once per tint: a radial gradient per frame would cost more than one drawImage.
const sprites = new Map<string, HTMLCanvasElement>();
function glow(g: G2, x: number, y: number, r: number, a: number, rgb: string) {
  if (a <= 0.01) return;
  let c = sprites.get(rgb);
  if (!c) {
    c = document.createElement('canvas');
    c.width = c.height = 128;
    const s = c.getContext('2d')!, gr = s.createRadialGradient(64, 64, 0, 64, 64, 64);
    gr.addColorStop(0, `rgb(${rgb} / .9)`); gr.addColorStop(0.35, `rgb(${rgb} / .35)`); gr.addColorStop(1, `rgb(${rgb} / 0)`);
    s.fillStyle = gr;
    s.fillRect(0, 0, 128, 128);
    sprites.set(rgb, c);
  }
  const a0 = g.globalAlpha;
  g.globalAlpha = a0 * a;
  g.drawImage(c, x - r, y - r, 2 * r, 2 * r);
  g.globalAlpha = a0;
}

// ---- An agent's face: a copy of his 3x3 panel. Its LED patterns are led.tsx's, replayed from a seed so any T draws the same frame. ----
type Pat = 'think' | 'search' | 'read' | 'edit' | 'run' | 'check' | 'fault' | 'calm';
const RING = [0, 1, 2, 5, 8, 7, 6, 3];
const CHECK = [3, 7, 5, 2];
const XS = [0, 2, 4, 6, 8];
const TAU: Record<Pat, number> = { think: 0.38, search: 0.2, read: 0.13, edit: 0.16, run: 0.14, check: 0.25, fault: 0.07, calm: 0.5 };
const STILL: Record<Pat, number[]> = { think: [4], search: [4, 1, 2], read: [0, 1, 2], edit: [0, 1, 2, 3, 4], run: [3, 4, 5], check: CHECK, fault: XS, calm: [4] };
const hit = (b: Float32Array, i: number, v: number) => void (b[i] = Math.max(b[i], v));
function tickPat(p: Pat, k: number, seed: number, b: Float32Array) {
  switch (p) {
    case 'think': if (k % 4 === 0) hit(b, (hash(k, seed, 9) * 9) | 0, 1); break;
    case 'search': if (k % 2 === 0) hit(b, RING[(k / 2) % 8], 1); break;
    case 'read': { const c = ((k / 2) | 0) % 12; if (k % 2 === 0 && c < 9) hit(b, c, 1); break; }
    case 'edit': { const c = ((k / 3) | 0) % 13; if (k % 3 === 0 && c < 9) hit(b, c, 1); break; }
    case 'run': { const c = ((k / 2) | 0) % 4; if (k % 2 === 0 && c < 3) for (const r of [0, 1, 2]) hit(b, r * 3 + c, r === 1 ? 1 : 0.75); break; }
    case 'check': CHECK.forEach((i, n) => k >= n * 1.4 && (b[i] = 1)); break;
    case 'fault':
      if (k <= 10) { if (k % 2 === 0) for (const i of XS) hit(b, i, 1.25); break; }
      for (const i of XS) hit(b, i, 0.42 + 0.16 * (0.5 + 0.5 * Math.cos((k / 8) * Math.PI)));
      if (hash(k, seed, 3) < 0.04) hit(b, XS[(hash(k, seed, 4) * 5) | 0], 1);
      break;
    case 'calm': { const v = 0.5 + 0.4 * (0.5 + 0.5 * Math.cos((k / 32) * Math.PI)); hit(b, 4, v); for (const i of [1, 3, 5, 7]) hit(b, i, v * 0.3); }
  }
}
// The panel `age` seconds into a pattern: the last few 20 fps ticks replayed with their decay.
function ledFrame(p: Pat, age: number, seed: number, b: Float32Array, still: boolean) {
  b.fill(0);
  if (still || age < 0) {
    for (const i of STILL[p]) b[i] = 1;
    return;
  }
  const K = Math.floor(age / 0.05), tau = TAU[p], f = Math.exp(-0.05 / tau);
  for (let k = Math.max(0, K - Math.ceil((4 * tau) / 0.05)); k <= K; k++) {
    for (let i = 0; i < 9; i++) b[i] *= f;
    tickPat(p, k, seed, b);
  }
  if (p === 'search') hit(b, 4, 0.22);
  if (p === 'edit') {
    const c = ((K / 3) | 0) % 13;
    if (c < 12) for (let i = 0; i <= Math.min(c, 8); i++) b[i] = Math.max(b[i], 1);
  }
}
const FACE = { plate: '#2c2b27', edge: '#0d0c0b', off: '#4a453d', on: '#f2c255', onRgb: '242 194 85', red: '#d08a80', redRgb: '208 138 128' };
// p: dot pitch in world units; plate: 0 to 1, the dark square behind the dots.
function drawFace(g: G2, x: number, y: number, p: number, b: ArrayLike<number>, alpha: number, plate: number, red = false) {
  const r = p * 0.3, a0 = g.globalAlpha;
  if (plate > 0.01) {
    g.globalAlpha = a0 * alpha * plate;
    g.fillStyle = FACE.plate; g.strokeStyle = FACE.edge; g.lineWidth = Math.max(1, p * 0.1);
    g.beginPath(); g.roundRect(x - p * 1.75, y - p * 1.75, p * 3.5, p * 3.5, p * 0.45); g.fill(); g.stroke();
  }
  for (let i = 0; i < 9; i++) {
    const cx = x + ((i % 3) - 1) * p, cy = y + (((i / 3) | 0) - 1) * p, v = Math.min(1.3, b[i]);
    g.globalAlpha = a0 * alpha;
    g.fillStyle = FACE.off; g.beginPath(); g.arc(cx, cy, r, 0, 7); g.fill();
    if (v > 0.02) {
      glow(g, cx, cy, r * 3.2, Math.min(1, v) * 0.7, red ? FACE.redRgb : FACE.onRgb);
      g.globalAlpha = a0 * alpha * Math.min(1, v * 1.1);
      g.fillStyle = red ? FACE.red : FACE.on; g.beginPath(); g.arc(cx, cy, r, 0, 7); g.fill();
    }
  }
  g.globalAlpha = a0;
}
const quad = (a: number, c: number, b: number, u: number) => (1 - u) * (1 - u) * a + 2 * (1 - u) * u * c + u * u * b;

// His slab rim and unlit dot, as the big robot reads them at this size.
const MINI_RIM = '#5c5850';
const MINI_OFF = '#5d574c';
// A lane robot: his three slabs and 3x3 panel, small, feet at (x, y). body: slab alpha; dots: panel alpha.
function drawMini(g: G2, x: number, y: number, b: ArrayLike<number>, body: number, dots: number, red: boolean, lift: number, sq: number, shade: string) {
  const h = BOT_H, cw = MINI_P, w = cw * 3, a0 = g.globalAlpha;
  if (body > 0.01) {
    g.globalAlpha = a0 * body * (1 - Math.min(0.6, lift / 30));
    g.fillStyle = shade;
    g.beginPath(); g.roundRect(x - w / 2 + 2, y - 2, w - 4, 4, 2); g.fill();
  }
  g.save();
  g.translate(x, y - lift);
  if (sq) g.scale(1 + sq * 0.5, 1 - sq);
  if (body > 0.01) {
    g.globalAlpha = a0 * body;
    g.fillStyle = FACE.plate; g.strokeStyle = MINI_RIM; g.lineWidth = 1.2;
    for (let s = 0; s < 3; s++) (g.beginPath(), g.roundRect(-w / 2 + s * cw + 0.8, -h, cw - 1.6, h, 2.5), g.fill(), g.stroke());
  }
  if (dots > 0.01) {
    const r = cw * 0.29;
    // Unlit dots in one path; the lit ones glow on top.
    g.globalAlpha = a0 * dots;
    g.fillStyle = MINI_OFF;
    g.beginPath();
    for (let i = 0; i < 9; i++) {
      const cx = ((i % 3) - 1) * cw, cy = -h / 2 + (((i / 3) | 0) - 1) * cw, rr = i === 4 ? r * 0.65 : r;
      g.moveTo(cx + rr, cy);
      g.arc(cx, cy, rr, 0, 7);
    }
    g.fill();
    for (let i = 0; i < 9; i++) {
      const cx = ((i % 3) - 1) * cw, cy = -h / 2 + (((i / 3) | 0) - 1) * cw, v = Math.min(1.3, b[i]), rr = i === 4 ? r * 0.65 : r;
      if (v > 0.02) {
        glow(g, cx, cy, rr * 3.2, Math.min(1, v) * 0.7, red ? FACE.redRgb : FACE.onRgb);
        g.globalAlpha = a0 * dots * Math.min(1, v * 1.1);
        g.fillStyle = red ? FACE.red : FACE.on; g.beginPath(); g.arc(cx, cy, rr, 0, 7); g.fill();
      }
    }
  }
  g.restore();
  g.globalAlpha = a0;
}

export class World {
  P = DARK;
  dark = true;
  sans = '"Lexend",system-ui,sans-serif';
  ts = 1;
  area: Area = { x: 0, y: 0, w: 1, h: 1 };
  s = 1;
  dpr = 1;
  cam = 0;
  floorEnd = 0;
  live = true;
  still = false;
  T = 0;
  hits: Hit[] = [];
  robotX = NaN;
  // Something on screen keeps moving on its own (a pulse, sparks): the loop repaints the world at 20 fps.
  anim = false;
  faces = false;
  // A story edge, cable or node is mid-growth: the loop repaints every frame until it lands.
  grow = false;
  // The next agent end or step ahead of view time, so the loop is awake when it comes.
  next = Infinity;
  // Zoom (1: the stage fills the area) and the world y at the area's top; the floor stays put at the bottom.
  z = 1;
  camY = 0;
  // Lane poses at the current view time, and the agent whose side panel is open (the camera follows it).
  poses: Pose[] = [];
  sel = '';
  // Stations draw story trees, with each subagent as a box in its tree instead of a lane robot.
  tree = true;
  // The lanes drawn this frame, for the label pass.
  private labs: { p: Pose; grow: number; w: number }[] = [];
  private leds = new Float32Array(9);
  private m: WatchModel | null = null;
  private vx0 = 0;
  private vx1 = 0;
  private memo = new Map<string, unknown>();
  private grads = new Map<number, CanvasGradient>();
  private tf = { k: 1, ox: 0, oy: 0 };

  // Canvases cannot see CSS variables: palette, fonts and text size are read here, on open and on every theme change.
  theme() {
    const root = document.documentElement;
    this.dark = root.dataset.theme === 'dark';
    this.P = this.dark ? DARK : LIGHT;
    const cs = getComputedStyle(root);
    this.sans = cs.getPropertyValue('--sans').trim() || this.sans;
    this.ts = parseFloat(cs.getPropertyValue('--text-scale')) || 1;
    this.memo.clear();
    this.grads.clear();
  }

  layout(a: Area, dpr: number) {
    this.area = a;
    this.dpr = dpr;
    this.s = a.h / DH;
  }

  // Screen px per world unit.
  get k() {
    return this.s * this.z;
  }

  get vw() {
    return this.area.w / this.k;
  }

  // Zoomed out, the area shows more world above the stage; its bottom edge stays the stage's.
  fitCamY() {
    this.camY = DH - this.area.h / this.k;
  }

  get laneH() {
    return Math.round(120 + 44 * (this.ts - 1));
  }

  laneY(slot: number) {
    return LANE_Y0 - slot * this.laneH;
  }

  // Lane labels and the open card keep a readable size as the camera zooms out.
  // In eighths, so a zoom in progress does not make a new font size, and new text measurements, every frame.
  get lc() {
    return Math.round(clamp(1 / this.z, 1, 1.6) * 8) / 8;
  }

  font(size: number, weight = 400, mono = true) {
    return `${weight} ${(size * this.ts).toFixed(2)}px ${mono ? MONO : this.sans}`;
  }

  private remember<T>(k: string, f: () => T): T {
    let v = this.memo.get(k) as T | undefined;
    if (v === undefined) {
      if (this.memo.size > 3000) this.memo.clear();
      this.memo.set(k, (v = f()));
    }
    return v;
  }
  private tw(g: G2, str: string) {
    return this.remember(`m|${g.font}|${str}`, () => g.measureText(str).width);
  }
  private fit1(g: G2, str: string, max: number) {
    return this.remember(`f|${g.font}|${max | 0}|${str}`, () => {
      if (g.measureText(str).width <= max) return str;
      let lo = 0, hi = str.length;
      while (lo < hi) {
        const m = (lo + hi + 1) >> 1;
        if (g.measureText(str.slice(0, m) + '…').width <= max) lo = m;
        else hi = m - 1;
      }
      return str.slice(0, lo) + '…';
    });
  }
  private wrap(g: G2, text: string, max: number) {
    return this.remember(`w|${g.font}|${max | 0}|${text}`, () => {
      const lines: string[] = [];
      let cur = '';
      for (const w of text.split(/(?<= )|(?<=\/)/)) {
        const t = cur + w;
        if (g.measureText(t.trimEnd()).width > max && cur) (lines.push(cur.trimEnd()), (cur = w));
        else cur = t;
      }
      if (cur) lines.push(cur.trimEnd());
      return lines;
    });
  }

  private age(t: number) {
    return this.still ? 1e3 : this.T - t;
  }
  private wall(T: number) {
    return this.m ? this.m.wallOf(T) : T;
  }
  // A subtle C-style scramble while a text is fresh, only when watching live.
  private txt(g: G2, str: string, x: number, y: number, color: string, t: number | null = null) {
    if (t != null && this.live && !this.still) {
      const a = this.age(t);
      if (a >= 0 && a < 0.36) {
        const tick = Math.floor(a * 20), seed = (t * 7.31) % 97;
        let out = '';
        for (let i = 0; i < str.length; i++) out += str[i] === ' ' || a >= 0.06 + hash(i, seed, 5) * 0.3 ? str[i] : GLY[(hash(i, seed, tick) * GLY.length) | 0];
        g.fillStyle = this.P.morph;
        g.fillText(out, x, y);
        return;
      }
    }
    g.fillStyle = color;
    g.fillText(str, x, y);
  }
  private hit(x: number, y: number, w: number, h: number, key: string, info: () => Info, quiet = false) {
    const { k, ox, oy } = this.tf;
    this.hits.push({ x: ox + x * k, y: oy + y * k, w: w * k, h: h * k, key, info, quiet });
  }

  // ---- Beam: a wedge of light and a spray of glyphs from his panel to the thing being made. ----
  private beam(g: G2, t: number, px: number, bx: number, by: number, bw: number, bh: number, seed = 0) {
    if (this.still) return;
    const a = this.age(t);
    if (a < 0 || a > 0.75) return;
    const on = fit(a, 0, 0.07) * (1 - fit(a, 0.3, 0.75));
    // From his panel where he is now: a beam's tail can outlast his stay by a few frames.
    const sx = (Number.isNaN(this.robotX) ? px : this.robotX) + 18, sy = G - PANEL - 8, P = this.P;
    g.save();
    g.globalAlpha = 0.09 * on;
    g.fillStyle = P.beam;
    g.beginPath(); g.moveTo(sx, sy); g.lineTo(bx, by); g.lineTo(bx + bw, by); g.lineTo(bx + bw, by + bh); g.lineTo(bx, by + bh); g.closePath(); g.fill();
    g.globalAlpha = 0.5 * on;
    g.strokeStyle = P.hot;
    g.lineWidth = 1;
    g.beginPath(); g.moveTo(sx, sy); g.lineTo(bx, by + bh / 2); g.stroke();
    g.font = `10px ${MONO}`;
    const tick = Math.floor(a * 20);
    for (let q = 0; q < 10; q++) {
      const d0 = hash(q, seed, 1) * 0.16, u = fit(a, d0, d0 + 0.28);
      if (u <= 0 || u >= 1) continue;
      const tx = bx + hash(q, seed, 2) * bw, ty = by + hash(q, seed, 3) * bh, e = eo(u);
      g.globalAlpha = 1 - u * 0.8;
      g.fillStyle = q % 3 ? P.hot : P.amber;
      g.fillText(GLY[(hash(q, seed, tick) * GLY.length) | 0], lerp(sx, tx, e), lerp(sy, ty, e) - Math.sin(Math.PI * u) * 14 * (hash(q, seed, 4) - 0.5));
    }
    g.restore();
  }

  // ---- Floor ----
  private slabGrad(g: G2, y: number) {
    let gr = this.grads.get(y);
    if (!gr) {
      gr = g.createLinearGradient(0, y, 0, y + FT);
      const [a, b, c, d] = this.P.slab;
      gr.addColorStop(0, a); gr.addColorStop(0.14, b); gr.addColorStop(0.6, c); gr.addColorStop(1, d);
      this.grads.set(y, gr);
    }
    return gr;
  }
  private slab(g: G2, xa: number, xb: number, y: number, seam = 160) {
    if (xb <= xa) return;
    const P = this.P;
    g.fillStyle = P.shadow; g.fillRect(xa + 2, y + FT, xb - xa - 4, 9);
    g.fillStyle = P.shadow2; g.fillRect(xa + 1, y + FT, xb - xa - 2, 3);
    g.fillStyle = this.slabGrad(g, y); g.fillRect(xa, y, xb - xa, FT);
    g.fillStyle = P.slabTop; g.fillRect(xa, y, xb - xa, 1.2);
    g.fillStyle = P.streak; g.fillRect(xa, y + 6, xb - xa, 1); g.fillRect(xa, y + 11, xb - xa, 1);
    for (let x = Math.ceil(xa / seam) * seam; x < xb - 2; x += seam) {
      g.fillStyle = P.seam; g.fillRect(x, y + 2, 1.2, FT - 2);
      g.fillStyle = P.seamHi; g.fillRect(x + 1.2, y + 2, 1, FT - 2);
    }
  }
  private cap(g: G2, x: number, y: number, side: number) {
    const cx = side < 0 ? x : x - 5;
    g.fillStyle = this.P.cap; g.fillRect(cx, y, 5, FT);
    g.fillStyle = this.P.capTop; g.fillRect(cx, y, 5, 1.2);
  }
  private walkLine(g: G2, x0: number, x1: number, y: number) {
    if (x1 <= x0) return;
    g.lineCap = 'round';
    g.strokeStyle = this.P.glow; g.lineWidth = 6; g.beginPath(); g.moveTo(x0, y); g.lineTo(x1, y); g.stroke();
    g.strokeStyle = this.P.walk; g.lineWidth = 2; g.beginPath(); g.moveTo(x0, y); g.lineTo(x1, y); g.stroke();
  }
  // Workpad inlaid where he stands; it warms while he works on it.
  private pad(g: G2, st: Station, here: boolean, done: boolean, xa: number, xb: number, y: number) {
    const P = this.P, busy = here && !done;
    if (!here) {
      g.strokeStyle = P.padIdle; g.lineWidth = 1; g.setLineDash([4, 4]);
      g.strokeRect(xa + 0.5, y + 2.5, xb - xa - 1, FT - 4); g.setLineDash([]);
    } else {
      g.fillStyle = busy ? P.padBusy : P.padDone; g.fillRect(xa, y + 1.2, xb - xa, FT - 1.2);
      g.fillStyle = busy ? P.padBusyTop : P.padDoneTop; g.fillRect(xa, y, xb - xa, busy ? 1.6 : 1.2);
      g.fillStyle = P.padEdge; g.fillRect(xa, y + 2, 1, FT - 2); g.fillRect(xb - 1, y + 2, 1, FT - 2);
    }
    g.font = `600 10px ${MONO}`;
    g.fillStyle = !here ? P.padText : busy ? P.amber : P.padTextDone;
    g.textBaseline = 'middle';
    g.fillText(st.kind === 'step' ? pad2(st.num + 1) : PHASE[st.phase ?? ''] ?? tr("WORK"), xa + 8, y + FT / 2 + 1);
    g.textBaseline = 'alphabetic';
  }
  private plug(g: G2, x: number, y: number, col: string) {
    g.fillStyle = this.P.plug; g.strokeStyle = col; g.lineWidth = 1.4;
    g.beginPath(); g.roundRect(x - 6, y - 5, 12, 7, 2); g.fill(); g.stroke();
    g.fillStyle = col; g.beginPath(); g.arc(x, y - 1.5, 1.8, 0, 7); g.fill();
  }
  // A box drawn as if assembled: outline traces round, fill comes in, a scan line passes down it.
  private matBox(g: G2, x: number, y: number, w: number, h: number, t: number, stroke: string, fill: string, lw = 1.4) {
    const a = this.live ? this.age(t) : 9, m = fit(a, 0.04, 0.42, 0, 1, eo);
    if (m <= 0) return 0;
    const Pm = 2 * (w + h);
    g.save();
    g.globalAlpha = fit(a, 0.12, 0.45); g.fillStyle = fill;
    g.beginPath(); g.roundRect(x, y, w, h, 9); g.fill();
    g.globalAlpha = 1; g.strokeStyle = stroke; g.lineWidth = lw;
    if (m < 1) g.setLineDash([Pm * m, Pm]);
    g.beginPath(); g.roundRect(x, y, w, h, 9); g.stroke(); g.setLineDash([]);
    if (a > 0.18 && a < 0.62 && !this.still) {
      const yy = y + h * fit(a, 0.18, 0.62, 0, 1, eio);
      g.globalAlpha = 0.85 * (1 - fit(a, 0.5, 0.62)); g.fillStyle = this.P.hot; g.fillRect(x + 2, yy, w - 4, 1.2);
      g.globalAlpha = 0.12; g.fillRect(x + 2, y + 2, w - 4, yy - y - 2);
    }
    g.restore();
    return fit(a, 0.22, 0.5);
  }

  // ---- One frame. ----
  draw(g: G2, m: WatchModel, T: number, robotX: number) {
    const a = this.area, s = this.k, dpr = this.dpr;
    this.T = T;
    this.m = m;
    this.robotX = robotX;
    this.hits = [];
    this.anim = this.faces = this.grow = false;
    this.next = Infinity;
    this.tf = { k: s, ox: a.x - this.cam * s, oy: a.y - this.camY * s };
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(a.x, a.y, a.w, a.h);
    g.save();
    g.beginPath(); g.rect(a.x, a.y, a.w, a.h); g.clip();
    g.setTransform(dpr * s, 0, 0, dpr * s, dpr * this.tf.ox, dpr * this.tf.oy);
    this.vx0 = this.cam - 40;
    this.vx1 = this.cam + this.vw + 40;
    const st = m.stations;
    if (!st.length) return void g.restore();
    const f0 = st[0].x - 420, f1 = Math.max(this.floorEnd, st[0].x + 420);
    const xa = Math.max(f0, this.vx0), xb = Math.min(f1, this.vx1);
    this.slab(g, xa, xb, G);
    if (f0 >= this.vx0) this.cap(g, f0, G, -1);
    if (f1 <= this.vx1) this.cap(g, f1, G, 1);
    this.walkLine(g, Math.max(st[0].x - 80, this.vx0), Math.min(robotX, this.vx1), G);
    this.labs.length = 0;
    if (!this.tree) {
      for (const p of this.poses) this.laneBack(g, m, p, T);
      this.laneLabels(g, T);
    }
    // Stations sit in x order, so the visible ones are a contiguous run.
    let lo = 0, hi = st.length - 1, i0 = st.length;
    // A station's cards reach up to four columns right of it; its tree as far as its widest.
    const reach = this.tree ? Math.max(1800, m.treeMax + 120) : 1800;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      if (st[mid].x + reach >= this.vx0) (i0 = mid), (hi = mid - 1);
      else lo = mid + 1;
    }
    let i1 = i0;
    for (; i1 < st.length && st[i1].x - 340 <= this.vx1; i1++) this.station(g, m, st[i1], i1, T);
    // Cables dragged behind him go over the stations' own, even from a station already off screen.
    if (this.tree) for (let i = Math.max(0, i0 - 8); i < i1; i++) for (const b of st[i].story.boxes) if (b.next && T >= b.go && T < b.left) this.drag(g, b, this.storyCol(st[i].story, b.lane.row.aid), T);
    if (!this.tree) for (const p of this.poses) if (p.x + 40 >= this.vx0 && p.x - 40 <= this.vx1) this.bot(g, p, T, true);
    g.restore();
    g.globalAlpha = 1;
  }

  // Floor end eases out as new stations appear, so the floor grows instead of popping.
  floorTarget(m: WatchModel, T: number) {
    const st = m.stations;
    for (let i = st.length - 1; i >= 0; i--) if (T >= shownAt(st[i])) return st[i].x + Math.max(420, this.tree ? st[i].story.end + 80 : 0);
    return (st[0]?.x ?? 0) + 420;
  }

  // The dotted sky is a CSS layer moved by transform (parallax at 0.12): repainting it with the world cost frames at 4x.
  // Its size and dots stay at the unzoomed scale: zooming only moves it, so it never re-rasterizes. dy keeps its
  // bottom edge on the stage as the camera zooms out.
  skyBox() {
    const s = this.s, k = this.k, step = 34 * s, a = this.area;
    return { top: a.y + 20 * s, h: (G - 80) * s, step, x: -((this.cam * k * 0.12) % step), dy: (G - 60 - this.camY) * k - (G - 60) * s };
  }

  // ---- A station: its pad, title, the artifact he builds and the rows under the floor. ----
  private station(g: G2, m: WatchModel, st: Station, i: number, T: number) {
    const P = this.P, xs = st.x, sched = i < m.routeLen, here = sched && T >= st.arr;
    const shown = shownAt(st);
    if (T < shown - 0.01) return;
    const ap = this.still ? 1 : fit(T - shown, 0, 0.5, 0, 1, eo);
    if (st.kind === 'start') {
      g.fillStyle = P.ped; g.fillRect(xs - 90, G - 6, 180, 6);
      g.fillStyle = P.pedTop; g.fillRect(xs - 90, G - 6, 180, 1.2);
      return;
    }
    if (st.kind === 'ask') return this.ask(g, st, here, ap);
    const done = !Number.isNaN(st.done) && T >= st.done, busy = here && !done;
    g.globalAlpha = ap;
    this.pad(g, st, here, done, xs - 120, xs + 120, G);
    // Title: a faint promise ahead of him, written properly once he is there.
    const sx = xs - 170, sy = G - 290;
    g.font = this.font(18, 500, false);
    const lines = this.wrap(g, st.label || tr("Working"), 330).slice(0, 3);
    const ta = here && this.live ? this.age(st.arr) : 9, rev = here ? fit(ta, 0.05, 0.5, 0, 1, eo) : 1;
    g.globalAlpha = ap * (here ? 1 : 0.55);
    g.font = this.font(13, 600);
    const tag = st.kind === 'step' ? pad2(st.num + 1) : PHASE[st.phase ?? ''] ?? tr("WORK");
    const sTxt = `${tag}  ${tr(done ? "✓ DONE" : here ? "● NOW" : "NEXT")}`;
    this.txt(g, sTxt, sx + 12, sy, here ? P.amber : P.faint, done ? st.done : here ? st.arr : null);
    let tx0 = sx + 24 + this.tw(g, sTxt);
    if (done && here && !st.past) {
      const d = dur(this.wall(st.done) - this.wall(st.arr));
      g.font = this.font(12);
      g.fillStyle = P.faint;
      g.fillText(d, tx0, sy);
      tx0 += this.tw(g, d) + 12;
    }
    // Pills stop short of the lane riser that climbs beside the title.
    if (here) this.pills(g, latestChecks(m.checksAt(st, T)), tx0, sy, xs + RISE - 14);
    g.save();
    g.font = this.font(18, 500, false);
    const lh = 23 * this.ts;
    const tw0 = Math.max(...lines.map((l) => this.tw(g, l)), 10) + 20;
    if (rev < 1) (g.beginPath(), g.rect(sx, sy + 6, tw0 * rev + 12, lines.length * lh + 12), g.clip());
    g.fillStyle = !here ? P.faint : busy ? P.ink : P.soft;
    lines.forEach((l, j) => g.fillText(l, sx + 12, sy + 26 + j * lh));
    g.restore();
    if (rev > 0 && rev < 1) {
      g.fillStyle = P.hot; g.globalAlpha = 0.9;
      g.fillRect(sx + 12 + tw0 * rev, sy + 8, 1.5, lines.length * lh + 4);
    }
    g.globalAlpha = 1;
    if (here) this.beam(g, st.arr, xs, sx + 8, sy + 6, Math.min(tw0, 320), lines.length * lh + 8, 11 + st.id);
    const info = () => this.infoStation(m, st);
    this.hit(sx, sy - 16, 340, 30 + lines.length * lh, `st|${st.id}`, info);
    this.hit(xs - 120, G, 240, FT, `st|${st.id}`, info);
    if (!here) return;
    if (this.tree) {
      if (this.z >= 0.5) {
        const say = m.sayAt(st, T);
        if (say) this.caption(g, st, say, xs - 134, G + FT + 17, 504);
      }
      return this.story(g, m, st, T);
    }
    const n = visibleRows(st, T);
    const art = this.artifact(g, st, n, xs + ART, G, 17, done);
    this.hit(xs + ART - art.w / 2, art.top, art.w, G - art.top, `art|${st.id}`, info);
    this.sparks(g, st, xs + ART, art.top);
    // Zoomed far out for many lanes the rows are too small to read; skipping them keeps those frames cheap.
    if (this.z >= 0.5) {
      const say = m.sayAt(st, T);
      if (say) this.caption(g, st, say, xs - 134, G + FT + 17, 504);
      this.rows(g, st, n, xs - 150, G + FT + 2, G + FT + (say ? 40 : 32), 27, 520, 13.5);
    }
    this.callouts(g, st);
  }

  // His narration before the work here, one italic line above the rows; it fades in as the row it led to lands.
  private caption(g: G2, st: Station, say: Say, x: number, y: number, maxW: number) {
    g.font = `italic ${this.font(13.5, 400, false)}`;
    const line = this.fit1(g, say.s, maxW);
    g.globalAlpha = this.live && !this.still ? fit(this.age(say.t), 0, 0.3) : 1;
    g.textBaseline = 'middle';
    this.txt(g, line, x, y, this.P.muted);
    g.textBaseline = 'alphabetic';
    g.globalAlpha = 1;
    this.hit(x, y - 10, Math.min(maxW, this.tw(g, line)), 20, `say|${st.id}`, () => ({ k: tr("SAID"), title: say.s, rows: [[tr("At"), st.past ? tr("before watch opened") : clockOf(say.w)], [tr("In"), st.label || tr("Working")]] }));
  }

  // Check results as small pills on the title's tag line: green ok, red failed, amber running; y is that line's baseline.
  private pills(g: G2, list: CheckAt[], x: number, y: number, maxX: number) {
    if (!list.length) return;
    const P = this.P, a0 = g.globalAlpha, ts = this.ts, h = 17 * ts, top = y - 4.5 * ts - h / 2;
    g.font = this.font(11.5, 600);
    g.textBaseline = 'middle';
    for (const c of list.slice(-3)) {
      const s = checkText(c), w = this.tw(g, s) + 14;
      if (x + w > maxX) break;
      const col = c.state === 'ok' ? P.green : c.state === 'failed' ? P.red : P.amber;
      g.globalAlpha = a0 * 0.12;
      g.fillStyle = col;
      g.beginPath(); g.roundRect(x, top, w, h, h / 2); g.fill();
      g.globalAlpha = a0 * 0.7;
      g.strokeStyle = col; g.lineWidth = 1;
      g.beginPath(); g.roundRect(x + 0.5, top + 0.5, w - 1, h - 1, h / 2); g.stroke();
      g.globalAlpha = a0;
      g.fillStyle = col;
      g.fillText(s, x + 7, top + h / 2 + 0.5);
      x += w + 6;
    }
    g.textBaseline = 'alphabetic';
  }

  // An error he has not got past sparks off the artifact for a moment; after that the red cells and its card say it.
  private sparks(g: G2, st: Station, cx: number, top: number) {
    if (this.still) return;
    for (let i = st.calls.length - 1; i >= 0; i--) {
      const f = st.calls[i];
      if (f.kind !== 'fault' || f.t > this.T || (f.res !== null && this.T >= f.res)) continue;
      const a = this.age(f.t);
      if (a > 2.7) return;
      this.anim = true;
      if (a < 0.8) glow(g, cx, G - 40, 120 * (1 - a / 0.8) + 20, 1 - a / 0.8, this.P.redRgb);
      for (let q = 0; q < 8; q++) {
        const life = 0.9, ph = ((a + q * 0.17) % life) / life, ang = hash(q, 7, 1) * Math.PI - Math.PI, sp = 26 + hash(q, 8, 1) * 40;
        g.globalAlpha = (1 - ph) * (1 - fit(a, 2.2, 2.7));
        g.fillStyle = q % 2 ? this.P.hot : this.P.red;
        g.fillRect(cx + Math.cos(ang) * sp * ph, top + 10 + Math.sin(ang) * sp * ph + 40 * ph * ph, 2.5, 2.5);
      }
      g.globalAlpha = 1;
      return;
    }
  }

  // ---- Cards: the latest question, the latest error and each agent here, in columns, each on its own plug. ----
  // Slots keep the order things first appeared in, so a new card never moves the ones already standing.
  private placeCards(g: G2, st: Station): Placed[] {
    const slots = cardSlots(st, this.T), cols = packCards(slots), out: Placed[] = [];
    for (let i = 0; i < slots.length; ) {
      const c = cols[i];
      let k = i;
      while (k < slots.length && cols[k] === c) k++;
      const col = slots.slice(i, k);
      const hs = col.map((r) => (r.kind === 'agent' ? this.agentH() : this.callH(g, r)));
      const total = hs.reduce((a, b) => a + b, 0) + (hs.length - 1) * SLOT.gap;
      // A full column lifts so its last card clears his head as he walks past.
      let y = Math.max(24, Math.min(SLOT.y, HEAD - total));
      const x = st.x + SLOT.dx + c * SLOT.col;
      col.forEach((r, j) => {
        out.push({ r, x, y, w: SLOT.w, h: hs[j], px: c ? x - 34 + j * 12 : st.x + PLUG + j * 30 });
        y += hs[j] + SLOT.gap;
      });
      i = k;
    }
    return out;
  }
  private callH(g: G2, r: Row) {
    g.font = this.font(13);
    return Math.round(44 + Math.min(3, this.wrap(g, r.label, SLOT.w - 28).length) * 18 * this.ts);
  }
  private agentH() {
    return Math.round(50 + 16 * this.ts);
  }

  private callouts(g: G2, st: Station) {
    for (const p of this.placeCards(g, st)) this.card(g, st, p);
  }

  // Plug on the floor, then the leader: up from it, a rounded corner, across to the card's middle.
  private leader(g: G2, p: Placed, cy: number, col: string, alpha: number, t: number) {
    const rr = Math.min(18, (p.x - p.px) / 2);
    g.strokeStyle = col; g.lineWidth = 1.5; g.lineCap = 'round'; g.lineJoin = 'round';
    g.globalAlpha = alpha;
    polyTo(g, [[p.px, G - 5], [p.px, cy + rr], [p.px + rr, cy], [p.x, cy]], this.live ? fit(this.age(t), 0, 0.4, 0, 1, eo) : 1);
    g.globalAlpha = 1;
    g.lineCap = 'butt';
  }

  private card(g: G2, st: Station, pl: Placed) {
    const P = this.P, T = this.T, r = pl.r, { x, y, w, h, px } = pl, isNeeds = r.kind === 'needs';
    const open = r.res === null || T < r.res;
    const [fill, stroke] = isNeeds ? (open ? P.nOpen : P.nDone) : open ? P.fOpen : P.fDone;
    const good = isNeeds && !r.err;
    g.font = this.font(13);
    const lines = this.wrap(g, r.label, w - 28).slice(0, 3);
    if (this.wrap(g, r.label, w - 28).length > 3) lines[2] = this.fit1(g, lines[2] + '…', w - 28);
    const lh = 18 * this.ts;
    const col = open ? (isNeeds ? P.amber : P.red) : isNeeds ? (good ? P.green : P.faint) : P.line;
    this.plug(g, px, G, col);
    if (isNeeds && open && !this.still) {
      this.anim = true;
      const p = 0.5 + 0.5 * Math.cos(this.age(r.t) * 5);
      g.globalAlpha = 0.25 + 0.5 * p;
      g.strokeStyle = P.amber; g.lineWidth = 1.5;
      g.beginPath(); g.arc(px, G - 2, 12 + 4 * p, 0, 7); g.stroke();
      g.globalAlpha = 1;
    }
    this.leader(g, pl, y + Math.min(h / 2, 39), open ? col : P.line, open ? 0.75 : 1, r.t);
    const c = this.matBox(g, x, y, w, h, r.t + 0.15, stroke, fill, open ? 1.8 : 1.3);
    if (!c) return;
    g.globalAlpha = c;
    const head = open ? tr(isNeeds ? "Needs you" : "Error") : answerLabel(r.ans) || tr(isNeeds ? "Answered" : "Recovered");
    g.font = this.font(14, 600, false);
    this.txt(g, head, x + 14, y + 25, open ? (isNeeds ? P.amber : P.red) : good || !isNeeds ? P.green : P.muted, open ? null : r.res);
    const w1 = open ? this.wall(T) : r.w1 ?? this.wall(r.res!);
    const span = dur(Math.max(0, w1 - r.w0));
    const when = isNeeds ? tr(open ? "waiting {duration}" : "waited {duration}", { duration: span }) : open ? span : tr("after {duration}", { duration: span });
    g.font = this.font(12);
    g.textAlign = 'right';
    this.txt(g, when, x + w - 14, y + 25, open ? P.muted : P.faint, open ? null : r.res);
    g.textAlign = 'left';
    g.font = this.font(13);
    const ink = open ? (isNeeds ? P.ink : P.red) : P.faint;
    lines.forEach((l, j) => {
      const ly = y + 48 + j * lh;
      this.txt(g, l, x + 14, ly, ink, r.t);
      // A recovered error stays readable, struck through.
      if (!open && !isNeeds) {
        g.strokeStyle = P.faint; g.lineWidth = 1;
        g.beginPath(); g.moveTo(x + 14, ly - 4); g.lineTo(x + 14 + this.tw(g, l), ly - 4); g.stroke();
      }
    });
    g.globalAlpha = 1;
    this.beam(g, r.t + 0.15, st.x, x, y, w, h, 81 + st.id);
    if (!open) this.beam(g, r.res!, st.x, x, y, w, h, 83 + st.id);
    this.hit(x, y, w, h, `call|${st.id}|${r.key}`, () => this.infoCall(st, r));
  }

  // Where an agent stands at view time T: running until its end, then how it ended.
  private agentAt(r: Row): AgentEnd & { state: AgentEnd['fin'] } {
    const e = this.m!.agentEnd(r);
    return { ...e, state: e.end !== null && this.T >= e.end ? e.fin : 'running' };
  }
  // The face's pattern: what the agent is doing while it runs, a check once it returns, the X if it failed.
  private faceLed(r: Row, e: AgentEnd & { state: string }, b: Float32Array) {
    const T = this.T, run = e.state === 'running';
    const pat: Pat = run ? (activityOf(this.m!.agentNote(r.aid, this.wall(T))?.s) as Pat) : e.state === 'failed' ? 'fault' : e.state === 'stopped' ? 'calm' : 'check';
    const age = T - (run ? r.t : e.end!);
    // Running faces keep moving; an outcome plays once and settles on its still frame.
    const settled = !run && age > (pat === 'fault' ? 0.9 : 1.2);
    ledFrame(pat, age, hash(r.t, 3, 1) * 97, b, this.still || settled);
    // A running face is small: 10 fps of world repaints is enough for it; an outcome plays at the usual 20.
    if (!this.still && !settled) run ? (this.faces = true) : (this.anim = true);
    if (pat === 'fault' && settled) for (const i of XS) b[i] = 0.8;
  }

  // Faces that landed back on him in the last 0.6 s: his panel pulses once for each.
  landings(T: number, out: number[]) {
    if (this.still || this.tree) return;
    for (const p of this.poses) {
      if (p.s !== 'done' && p.s !== 'stopped') continue;
      const a = T - p.tHome;
      if (a >= 0 && a < 0.6) out.push(p.tHome);
    }
  }

  // ---- Lanes: each agent is a small robot on its own floor above the stage, like a branch off his walk. ----
  // Poses at T, once per frame: the camera, the world and the flying layer all read them.
  lanes(m: WatchModel, T: number) {
    const out = this.poses;
    out.length = 0;
    for (const l of m.agents) if (l.row.t <= T) out.push(pose(m, l, T, this.still));
    return out;
  }

  // What the auto camera must show of the lanes live at T: the highest top and the x span of their robots.
  // Trees: zoom out just enough for the highest line drawn near him by T; the reach is fixed, so zooming never changes it.
  private treeFit(T: number) {
    const m = this.m;
    if (!m) return null;
    // Around the selected agent's box when its panel is open, else around him.
    const bx = this.sel ? this.boxX(m, this.sel) : NaN, rx = Number.isNaN(bx) ? this.robotX : bx;
    if (Number.isNaN(rx)) return null;
    let top = Infinity, hi = rx;
    for (const st of m.stations) {
      if (st.x > rx + 1400) break;
      if (st.x + st.story.end < rx - 900) continue;
      // Running boxes near him stay in frame: the camera zooms out for them as it does for height.
      for (const b of st.story.boxes) if (T >= b.t && T < b.left && this.agentAt(b.lane.row).state === 'running') hi = Math.max(hi, st.x + b.x + 2 * BOX_HALF + 8 + LABEL_W);
      if (st.story.top - 16 >= top) continue;
      for (const n of st.story.nodes) if (n.t <= T) top = Math.min(top, n.y - 16);
    }
    return top < 40 || hi > rx ? { top: Math.min(top, 40), lo: rx, hi } : null;
  }

  laneFit(T: number) {
    if (this.tree) return this.treeFit(T);
    let top = Infinity, lo = Infinity, hi = -Infinity;
    for (const p of this.poses) {
      if (!live(p, T)) continue;
      const l = p.lane;
      top = Math.min(top, this.laneY(l.slot) - BOT_H - 46 * this.lc * this.ts);
      // The robots matter, not where a long lane began; its start may scroll off the left.
      lo = Math.min(lo, Math.max(l.bx - 30, p.x - 320));
      hi = Math.max(hi, p.x + 70, l.bx + 300, p.s === 'running' && p.n ? stepX(l, p.n) + 30 : -Infinity);
    }
    // Coarse x span: the camera moves when a lane outgrows a block, not on every step.
    return top === Infinity ? null : { top, lo: Math.floor(lo / 256) * 256, hi: Math.ceil(hi / 256) * 256 };
  }

  // Riser, lane floor and label, behind the stations. The riser leaves a plug beside the station he spawned it from,
  // climbs to the lane and runs along it; when the agent ends it comes back down where his result returned.
  private laneBack(g: G2, m: WatchModel, p: Pose, T: number) {
    const P = this.P, l = p.lane, r = l.row, y = this.laneY(l.slot), bx = l.bx, f = p.fade;
    const ended = p.e.end !== null && T >= p.e.end, run = p.s === 'running', bad = p.s === 'failed';
    const ahead = run && p.n ? stepX(l, p.n) : run ? p.x + 30 : p.mx;
    if (p.e.end !== null && p.e.end > T) this.next = Math.min(this.next, p.e.end);
    if (run) this.wakeAt(m, p, T);
    if (bx - 20 > this.vx1 || Math.max(ahead, p.x) + 20 < this.vx0) return;
    const col = run ? P.amber : bad ? P.red : p.s === 'stopped' ? P.faint : P.barDone;
    const grow = this.live && !this.still ? fit(this.age(r.t), 0, 0.5, 0, 1, eo) : 1;
    const rr = 14, thin = f >= 1;
    if ((grow < 1 || (T >= p.tOut && T < p.tHome + 0.5) || (f > 0 && f < 1)) && !this.still) this.anim = true;
    // The lane floor under its path, with a notch per step; it goes once the lane fades to a line.
    if (!thin && grow >= 1) {
      g.globalAlpha = 1 - f;
      const xb = ended ? Math.max(p.mx, p.x) : Math.max(ahead, p.x + 20);
      g.fillStyle = P.slab[1]; g.fillRect(bx + rr, y, xb - bx - rr, 5);
      g.fillStyle = P.slabTop; g.fillRect(bx + rr, y, xb - bx - rr, 1);
      const n = Math.min(40, Math.max(p.n, p.k));
      for (let k = 1; k <= n; k++) {
        const tx = stepX(l, k);
        if (tx > xb) break;
        g.fillStyle = k <= p.k ? col : P.padIdle;
        g.fillRect(tx - 1, y - 5, 2, 5);
      }
      g.globalAlpha = 1;
    }
    // Plug and riser; the part it has walked glows like his own walk line. Once the lane fades, the plugs and
    // the climbs across the stage go, and only the lane stays as a thin line with its two corners.
    const xl = ended ? (bad ? p.x : Math.max(p.x, bx + rr)) : p.x, vert = 1 - f, base = run || bad ? 0.75 : 1;
    const climb = (pts: [number, number][], u: number) => {
      if (vert <= 0.01) return;
      g.globalAlpha = base * vert;
      polyTo(g, pts, u);
    };
    if (vert > 0.01) (g.globalAlpha = vert), this.plug(g, bx, G, col);
    g.lineCap = 'round'; g.lineJoin = 'round';
    g.strokeStyle = thin ? P.line : col; g.lineWidth = thin ? 1 : 1.5;
    climb([[bx, G - 5], [bx, y + rr]], grow >= 1 ? 1 : 0);
    g.globalAlpha = thin ? 0.8 : base;
    polyTo(g, grow < 1 ? [[bx, G - 5], [bx, y + rr], [bx + rr, y], [Math.max(bx + rr, xl), y]] : [[bx, y + rr + 6], [bx, y + rr], [bx + rr, y], [Math.max(bx + rr, xl), y]], grow);
    if (!thin && !bad && grow >= 1 && p.x > bx + rr) {
      g.globalAlpha = (1 - f) * (run ? 1 : 0.6);
      g.strokeStyle = P.glow; g.lineWidth = 5; g.beginPath(); g.moveTo(bx + rr, y); g.lineTo(p.x, y); g.stroke();
      g.strokeStyle = P.walk; g.lineWidth = 1.6; g.beginPath(); g.moveTo(bx + rr, y); g.lineTo(p.x, y); g.stroke();
    }
    // Merge: from the lane's end down to the stage floor, drawn as the result comes back.
    if (ended && Number.isFinite(p.mx) && (bad || T >= p.tOut)) {
      const u = this.still || !this.live ? 1 : fit(T - (bad ? p.e.end! : p.tOut), 0, 0.45, 0, 1, eo), mx = p.mx;
      g.strokeStyle = thin ? P.line : col; g.lineWidth = thin ? 1 : 1.5;
      g.globalAlpha = thin ? 0.8 : bad ? 0.5 : 1;
      if (bad) g.setLineDash([3, 4]);
      polyTo(g, u < 1 ? [[xl, y], [mx - rr, y], [mx, y + rr], [mx, G - 5]] : [[xl, y], [mx - rr, y], [mx, y + rr], [mx, y + rr + 6]], u);
      if (u >= 1) climb([[mx, y + rr], [mx, G - 5]], 1);
      g.setLineDash([]);
      g.globalAlpha = 1;
      if (u >= 1 && vert > 0.01) (g.globalAlpha = vert), this.plug(g, mx, G, col);
    }
    g.globalAlpha = 1;
    g.lineCap = 'butt';
    this.labs.push({ p, grow, w: 0 });
  }

  // Each lane's name and what it is doing, at its start; once faded only the name stays. Two passes, so the
  // canvas font changes twice per frame instead of twice per lane.
  private laneLabels(g: G2, T: number) {
    const P = this.P, c = this.lc, ts = this.ts, L = this.labs;
    if (!L.length) return;
    const at = (p: Pose) => ({ lx: p.lane.bx + 22, ly: this.laneY(p.lane.slot) - BOT_H - 12 });
    g.font = this.font(13.5 * c, 600, false);
    for (const q of L) {
      const p = q.p, r = p.lane.row, thin = p.fade >= 1, { lx, ly } = at(p);
      g.globalAlpha = q.grow * (thin ? 0.75 : 1);
      // A faded lane's name stays within its own line, so a later lane at this height has room.
      const name = this.fit1(g, p.e.p?.name || r.label || tr("Agent"), thin ? clamp(p.mx - p.lane.bx - 40, 60, 300 * c) : 300 * c);
      this.txt(g, name, lx, thin ? ly : ly - 17 * ts * c, thin ? P.faint : P.ink, r.t);
      q.w = this.tw(g, name);
    }
    g.font = this.font(12 * c);
    for (const q of L) {
      const p = q.p, r = p.lane.row, run = p.s === 'running', bad = p.s === 'failed', { lx, ly } = at(p);
      if (p.fade < 1) {
        // "12 actions · Reading store.ts  3/5" while it runs; the count stays beside the outcome.
        const did = p.count ? tr(p.count === 1 ? "{n} action" : "{n} actions", { n: p.count }) : '';
        const doing = p.act ? actionPhrase(p.act) : p.note?.s || (tr(p.e.fin === 'running' ? "Starting" : "Working"));
        const tag = run ? `${did ? `${did} · ` : ''}${doing}${p.n ? `  ${Math.min(p.k, p.n)}/${p.n}` : ''}`
          : bad ? tr("failed ✕") + (did ? ` · ${did}` : '') + `  ${p.e.p?.said ?? ''}` : p.s === 'stopped' ? tr("stopped") + (did ? ` · ${did}` : '') : tr("returned ✓") + (did ? ` · ${did}` : '') + `  ${p.e.p?.said ?? ''}`;
        const line = this.fit1(g, tag.trim(), 300 * c);
        g.globalAlpha = q.grow * (1 - p.fade);
        // A new action or step scrambles in as it lands.
        const tn = run ? (p.act ? p.act.t : p.note ? T - (this.wall(T) - p.note.w) : r.t) : p.e.end;
        this.txt(g, line, lx, ly, run ? P.muted : bad ? P.red : p.s === 'stopped' ? P.faint : P.green, tn);
        q.w = Math.max(q.w, this.tw(g, line));
      }
      const top = ly - (p.fade >= 1 ? 16 : 34) * ts * c;
      this.hit(lx, top, q.w, ly + 6 * c - top, `lane|${r.aid}`, () => this.infoAgent(p.lane.st, r), this.sel === r.aid);
    }
    g.globalAlpha = 1;
  }

  // A step or action logged ahead of the lagged view: the loop must be awake when its hop or label lands.
  private wakeAt(m: WatchModel, p: Pose, T: number) {
    const l = m.agentNotes(p.lane.row.aid), w = this.wall(T);
    for (let i = l.length - 1; i >= 0 && l[i].w > w; i--) this.next = Math.min(this.next, T + (l[i].w - w));
    this.next = Math.min(this.next, m.nextAction(p.lane.row.aid, T));
  }

  // A hop plays on the flying layer at full rate; a slow walk, or any motion while the world repaints every frame
  // anyway (scrubbing), stays on the world.
  private onFly(p: Pose) {
    return p.moving && !p.slow && this.live && !this.still;
  }

  // The lane robot; moving ones are drawn on the flying layer every frame instead.
  private bot(g: G2, p: Pose, T: number, hits: boolean) {
    const r = p.lane.row, y = this.laneY(p.lane.slot), b = this.leds, bad = p.s === 'failed';
    if (T < p.tIn || (p.body <= 0.01 && !bad)) return;
    const dots = bad || T < p.tOut ? 1 : 0;
    // A moving robot is drawn on the flying layer; the world only keeps its hit box.
    const fly = this.onFly(p);
    if (fly && hits) this.next = Math.min(this.next, p.until);
    if (p.moving && !fly) this.anim = true;
    if (!hits || !fly) {
      this.faceLed(r, { ...p.e, state: p.s }, b);
      g.globalAlpha = bad ? 1 - 0.45 * p.fade : 1;
      drawMini(g, p.x, y, b, bad ? 1 : p.body, dots, bad, p.lift, p.sq, this.P.shadow2);
      g.globalAlpha = 1;
    }
    if (hits) this.hit(p.x - 26, y - BOT_H - 4, 52, BOT_H + 8, `lane|${r.aid}`, () => this.infoAgent(p.lane.st, r), this.sel === r.aid);
  }

  // ---- The flying layer, drawn every frame above the robot: faces leaving his panel for their lanes and coming
  // home when the result returns, and lane robots mid-hop. Returns whether it drew anything.
  flights(g: G2, m: WatchModel, T: number, robotX: number) {
    if (this.still || this.tree || !this.poses.length) return false;
    this.T = T;
    this.m = m;
    let any = false;
    const b = this.leds, k = this.k, a = this.area, d = this.dpr;
    const begin = () => {
      if (any) return;
      any = true;
      g.setTransform(d * k, 0, 0, d * k, d * (a.x - this.cam * k), d * (a.y - this.camY * k));
    };
    const vx0 = this.cam - 60, vx1 = this.cam + this.vw + 60;
    for (const p of this.poses) {
      const r = p.lane.row, y = this.laneY(p.lane.slot), fy = y - BOT_H / 2;
      const out = fit(T - r.t, 0.05, 0.05 + FLY);
      const home = p.s === 'done' || p.s === 'stopped' ? fit(T - p.tOut, 0, FLY) : 0;
      const flying = out > 0 && out < 1 ? out : home > 0 && home < 1 ? 1 - home : -1;
      if (flying >= 0) {
        begin();
        // One arc between his panel and the lane robot's; the face shrinks from his panel's size to its own.
        const u = eio(flying), sx = robotX, sy = FACE_Y, fx = out < 1 ? stepX(p.lane, 0) : p.x;
        const cx = lerp(sx, fx, 0.4), cy = Math.min(sy, fy) - 60;
        const x = quad(sx, cx, fx, u), yy = quad(sy, cy, fy, u), pitch = lerp(FACE_P, MINI_P, u);
        this.faceLed(r, { ...p.e, state: p.s }, b);
        drawFace(g, x, yy, pitch, b, fit(flying, 0, 0.12), fit(flying, 0.3, 0.7));
      }
      if (this.onFly(p) && p.x > vx0 && p.x < vx1) (begin(), this.bot(g, p, T, false));
    }
    return any;
  }

  private ask(g: G2, st: Station, here: boolean, ap: number) {
    const P = this.P, x = st.x - 150, w = 410, y = G - 346;
    g.globalAlpha = ap;
    this.plug(g, x + 30, G, here ? P.amber : P.line);
    g.globalAlpha = 1;
    if (!here) return;
    g.font = this.font(15, 400, false);
    const all = this.wrap(g, st.label, w - 32);
    const lines = all.slice(0, 4);
    if (all.length > 4) lines[3] = this.fit1(g, lines[3] + '…', w - 32);
    const lh = 21 * this.ts, h = 62 + lines.length * lh;
    g.strokeStyle = P.line; g.lineWidth = 1.5;
    g.beginPath(); g.moveTo(x + 30, y + h); g.lineTo(x + 30, G - 5); g.stroke();
    const c = this.matBox(g, x, y, w, h, st.arr, P.cardLine, P.card);
    g.globalAlpha = c;
    g.font = this.font(12, 600);
    g.fillStyle = P.faint;
    g.fillText(tr("YOU ASKED"), x + 16, y + 24);
    g.textAlign = 'right';
    if (!st.past) g.fillText(clockOf(this.wall(st.t0)), x + w - 16, y + 24);
    g.textAlign = 'left';
    g.font = this.font(15, 400, false);
    g.fillStyle = P.ink;
    lines.forEach((l, i) => g.fillText(l, x + 16, y + 50 + i * lh));
    g.globalAlpha = 1;
    this.beam(g, st.arr, st.x, x, y, w, h, 91 + st.id);
    this.hit(x, y, w, h, `ask|${st.id}`, () => ({ k: tr("YOU ASKED"), title: st.label, rows: st.past ? [[tr("From"), tr("before watch opened")]] : [[tr("At"), clockOf(this.wall(st.t0))]] }));
  }

  // The Overview's large sculpture of a station at T: settled, no flashes or scramble. Returns its top and width.
  sculpture(g: G2, m: WatchModel, st: Station, T: number, C: number, cx: number, base: number) {
    const still = this.still, live = this.live, t0 = this.T, m0 = this.m;
    Object.assign(this, { still: true, live: false, T, m });
    const r = this.artifact(g, st, visibleRows(st, T), cx, base, C, !Number.isNaN(st.done) && T >= st.done);
    Object.assign(this, { still, live, T: t0, m: m0 });
    return r;
  }
  // Facts for the Overview: an agent's state at T and the panel row behind it.
  agentFacts(m: WatchModel, r: Row, T: number) {
    const m0 = this.m, t0 = this.T;
    this.m = m;
    this.T = T;
    const e = this.agentAt(r);
    this.m = m0;
    this.T = t0;
    return e;
  }

  // ---- The artifact: a small sculpture of cells, one row per thing he made here. ----
  private artifact(g: G2, st: Station, n: number, cx: number, base: number, C: number, done: boolean) {
    const P = this.P, T = this.T, gap = Math.round(C * 0.28), pw = 5 * (C + gap) + 6;
    g.fillStyle = P.ped; g.fillRect(cx - pw / 2, base - 7, pw, 7);
    g.fillStyle = P.pedTop; g.fillRect(cx - pw / 2, base - 7, pw, 1.2);
    const from = Math.max(0, n - ART_SHOWN);
    // Older rows sink into the pedestal; a count beside it says how many.
    if (from > 0) {
      g.font = `600 10px ${MONO}`;
      g.fillStyle = P.faint;
      g.textAlign = 'right';
      g.fillText(`×${from + 1}`, cx - pw / 2 - 5, base - 1);
      g.textAlign = 'left';
    }
    let top = base - 7;
    for (let r = from; r < n; r++) {
      const row = st.rows[r], it = cellOf(row, T, P, row.kind === 'agent' ? this.agentAt(row).state : '');
      const y = base - 7 - (r - from + 1) * (C + gap), x0 = cx - (it.n * (C + gap) - gap) / 2;
      top = y;
      for (let c = 0; c < it.n; c++) {
        const x = x0 + c * (C + gap), a = this.live ? this.age(it.t + c * 0.05) : 9;
        if (a < 0) continue;
        if (a < 0.3 && !this.still) {
          g.strokeStyle = P.morph; g.lineWidth = 1; g.strokeRect(x + 0.5, y + 0.5, C - 1, C - 1);
          g.font = `${Math.round(C * 0.8)}px ${MONO}`; g.fillStyle = P.hot; g.textAlign = 'center'; g.textBaseline = 'middle';
          g.fillText(GLY[(hash(c, it.t, Math.floor(a * 20)) * GLY.length) | 0], x + C / 2, y + C / 2 + 1);
          g.textAlign = 'left'; g.textBaseline = 'alphabetic';
          continue;
        }
        this.cell(g, it, x, y, C);
        if (a < 0.7 && !this.still) {
          g.globalAlpha = (1 - a / 0.7) * 0.6; g.fillStyle = P.flash; g.fillRect(x, y, C, C); g.globalAlpha = 1;
        }
      }
    }
    if (done) {
      const a = this.live ? this.age(st.done) : 9, w = 5 * (C + gap) - gap;
      g.globalAlpha = fit(a, 0, 0.4);
      g.fillStyle = P.hot; g.fillRect(cx - w / 2, top - gap - 3, w, 2);
      glow(g, cx, top - gap - 2, C * 3, 0.35, P.glowRgb);
      g.font = `600 13px ${MONO}`; g.fillStyle = P.amber; g.textAlign = 'center'; g.fillText('✓', cx, top - gap - 10); g.textAlign = 'left';
      g.globalAlpha = 1;
    }
    return { top: top - (done ? 26 : 4), w: pw };
  }
  private cell(g: G2, it: Cell, x: number, y: number, C: number) {
    const P = this.P, r = Math.max(2, C * 0.18);
    const box = ([f, s]: [string, string], lw = 1.2) => {
      g.fillStyle = f; g.strokeStyle = s; g.lineWidth = lw;
      g.beginPath(); g.roundRect(x + 0.5, y + 0.5, C - 1, C - 1, r); g.fill(); g.stroke();
    };
    switch (it.k) {
      case 'read': box(P.cRead); break;
      case 'search': box(P.cSearch); g.fillStyle = P.muted; g.beginPath(); g.arc(x + C / 2, y + C / 2, C * 0.16, 0, 7); g.fill(); break;
      case 'edit': box(P.cEdit); break;
      case 'new': box(P.cNew); break;
      case 'run': box(P.cRun); g.fillStyle = it.col ?? P.amber; g.fillRect(x + C * 0.25, y + C * 0.42, C * 0.5, C * 0.16); break;
      case 'fault': box(P.cFault); break;
      // Recovered: the red cell cools and gets a slash.
      case 'fixed': box(P.cFixed); g.strokeStyle = P.cFixed[1]; g.beginPath(); g.moveTo(x + 3, y + C - 3); g.lineTo(x + C - 3, y + 3); g.stroke(); break;
      case 'needs': {
        const c = it.col ?? P.amber;
        box([P.cRead[0], c]); g.strokeStyle = c; g.beginPath(); g.arc(x + C / 2, y + C / 2, C * 0.24, 0, 7); g.stroke();
        break;
      }
      case 'rich': box(P.cRich); break;
      case 'agent': {
        const c = it.col ?? P.amber;
        box([P.cRead[0], c]);
        g.fillStyle = c;
        const a0 = g.globalAlpha;
        for (let i = 0; i < 9; i++) {
          g.globalAlpha = a0 * (i % 2 ? 0.45 : 0.9);
          g.fillRect(x + C * (0.22 + 0.22 * (i % 3)) - 1, y + C * (0.22 + 0.22 * ((i / 3) | 0)) - 1, 2.2, 2.2);
        }
        g.globalAlpha = a0;
        break;
      }
      default: box(P.cOther);
    }
  }

  // ---- Rows under the floor, on one trunk line from the pad: the newest few, written left to right by the beam. ----
  private rows(g: G2, st: Station, n: number, x: number, yTop: number, y0: number, dy: number, maxW: number, size: number) {
    const P = this.P, T = this.T;
    if (!n) return;
    // A failed command gets a second line saying why.
    const why = (r: Row) => r.kind === 'run' && r.err && !!r.why && r.res != null && T >= r.res;
    const dropped = n === st.rows.length ? st.more : 0;
    const lines = (f: number) => {
      let c = n - f + (f + dropped ? 1 : 0);
      for (let k = f; k < n; k++) if (why(st.rows[k])) c++;
      return c;
    };
    // Lines that fit above the stage's bottom edge (the caption moves them down); older rows fold into "+N earlier".
    const room = Math.max(2, Math.floor((DH - 9 - y0) / dy) + 1);
    let from = Math.max(0, n - ROWS_SHOWN);
    while (from < n - 1 && lines(from) > room) from++;
    const earlier = from + dropped, shown = lines(from);
    const last = y0 + (shown - 1) * dy;
    g.strokeStyle = P.line; g.lineWidth = 1.5; g.lineCap = 'butt';
    g.beginPath(); g.moveTo(x, yTop); g.lineTo(x, last); g.stroke();
    let j = 0;
    if (earlier) {
      g.font = this.font(12.5);
      g.fillStyle = P.faint;
      g.textBaseline = 'middle';
      g.strokeStyle = P.line; g.beginPath(); g.moveTo(x, y0); g.lineTo(x + 9, y0); g.stroke();
      g.fillText(tr("+{n} earlier", { n: earlier }), x + 16, y0 + 1);
      g.textBaseline = 'alphabetic';
      j = 1;
    }
    for (let k = from; k < n; k++, j++) {
      const r = st.rows[k], y = y0 + j * dy, a = this.live ? this.age(r.t) : 9;
      // Text appears left to right behind a bright edge, as the beam writes it.
      const rev = this.still ? 1 : fit(a, 0.08, 0.42, 0, 1, eo);
      g.globalAlpha = this.still ? 1 : fit(a, 0, 0.12);
      g.strokeStyle = P.line; g.lineWidth = 1.5; g.beginPath(); g.moveTo(x, y); g.lineTo(x + 9, y); g.stroke();
      g.textBaseline = 'middle';
      this.icon(g, r, x + 22, y);
      const tx = x + 38;
      const meta: [string, string][] = [];
      let name = r.label, col = P.ink, tMeta = r.t;
      if (r.kind === 'file') {
        name = r.label.slice(r.label.lastIndexOf('/') + 1) || r.label;
        col = r.mode === 'read' ? P.soft : P.ink;
        tMeta = r.tLast;
        if (r.mode === 'read') meta.push([tr("read"), P.faint]);
        else {
          meta.push([`+${r.add}`, P.green], [`−${r.rm}`, P.red]);
          if (r.created) meta.push([tr("new"), P.amber]);
        }
        if (r.err && r.res != null && T >= r.res) meta.push([tr("failed"), P.red]);
      } else if (r.kind === 'run') {
        if (r.res != null && T >= r.res) (meta.push([tr(r.err ? "failed" : "ok"), r.err ? P.red : P.green]), (tMeta = r.res));
        else meta.push([tr("running"), P.amber]);
      } else if (r.kind === 'search') (col = P.soft), meta.push(['search', P.faint]);
      else if (r.kind === 'needs') {
        if (r.res != null && T >= r.res) (meta.push([answerLabel(r.ans).toLowerCase() || tr("answered"), r.err ? P.faint : P.green]), (tMeta = r.res), (col = P.soft));
        else meta.push([tr("asked you"), P.amber]);
      } else if (r.kind === 'fault') {
        const fixed = r.res != null && T >= r.res;
        col = fixed ? P.faint : P.red;
        if (fixed) (meta.push(['recovered', P.green]), (tMeta = r.res!));
      } else if (r.kind === 'agent') {
        const a = this.agentAt(r), s = a.state;
        meta.push([tr(s === 'running' ? "agent" : s === 'done' ? "returned" : s === 'failed' ? "failed" : "stopped"), s === 'failed' ? P.red : s === 'done' ? P.green : P.faint]);
        if (s !== 'running') tMeta = a.end!;
      }
      g.font = this.font(size);
      const metaW = meta.reduce((w, [t]) => w + this.tw(g, t) + 8, 0);
      const shownName = this.fit1(g, name, maxW - 38 - metaW - 6);
      const nw = this.tw(g, shownName);
      const fullW = nw + 10 + metaW;
      g.save();
      if (rev < 1) (g.beginPath(), g.rect(tx - 2, y - 14, fullW * rev + 2, 28), g.clip());
      this.txt(g, shownName, tx, y + 1, col, r.t);
      if (r.kind === 'fault' && col === P.faint) (g.strokeStyle = P.faint), (g.lineWidth = 1), g.beginPath(), g.moveTo(tx, y + 1), g.lineTo(tx + nw, y + 1), g.stroke();
      let mx = tx + nw + 10;
      for (const [t, c] of meta) (this.txt(g, t, mx, y + 1, c, tMeta), (mx += this.tw(g, t) + 8));
      g.restore();
      if (rev > 0 && rev < 1) (g.fillStyle = P.hot), (g.globalAlpha = 0.9), g.fillRect(tx + fullW * rev, y - 9, 1.5, 18);
      g.textBaseline = 'alphabetic';
      g.globalAlpha = 1;
      this.beam(g, r.t, st.x, tx - 6, y - 10, Math.min(fullW, 220), 20, k + st.id * 7);
      if (r.tLast !== r.t) this.beam(g, r.tLast, st.x, tx - 6, y - 10, Math.min(fullW, 220), 20, k + 31);
      if (r.res != null) this.beam(g, r.res, st.x, tx - 6, y - 10, Math.min(fullW, 220), 20, k + 53);
      this.hit(x + 10, y - dy / 2 + 1, mx - x - 10, dy - 2, `row|${st.id}|${r.key}`, () => this.infoRow(st, r));
      if (why(r)) {
        j++;
        g.font = this.font(size - 1.5);
        g.textBaseline = 'middle';
        g.globalAlpha = this.live && !this.still ? fit(this.age(r.res!), 0, 0.25) : 1;
        this.txt(g, this.fit1(g, r.why, maxW - 38), tx, y + dy - 2, P.red, r.res!);
        g.globalAlpha = 1;
        g.textBaseline = 'alphabetic';
        this.hit(x + 10, y + dy / 2 - 1, maxW - 10, dy - 2, `row|${st.id}|${r.key}`, () => this.infoRow(st, r));
      }
    }
  }
  private icon(g: G2, r: Row, cx: number, cy: number) {
    const P = this.P;
    g.lineWidth = 1.5;
    if (r.kind === 'file') {
      if (r.mode === 'read') {
        g.strokeStyle = P.muted; g.beginPath(); g.arc(cx, cy, 5.5, 0, 7); g.stroke();
        g.fillStyle = P.muted; g.beginPath(); g.arc(cx, cy, 1.8, 0, 7); g.fill();
      } else {
        g.fillStyle = r.created ? P.amber : P.cEdit[0]; g.strokeStyle = P.amber; g.lineWidth = 1.2;
        g.beginPath(); g.roundRect(cx - 6, cy - 6, 12, 12, 2.5); g.fill(); g.stroke();
      }
    } else if (r.kind === 'search') {
      g.strokeStyle = P.muted; g.beginPath(); g.arc(cx - 1.5, cy - 1.5, 4.5, 0, 7); g.moveTo(cx + 2, cy + 2); g.lineTo(cx + 6, cy + 6); g.stroke();
    } else if (r.kind === 'run') {
      g.font = `600 14px ${MONO}`; g.fillStyle = P.amber; g.textAlign = 'center'; g.fillText('$', cx, cy + 1); g.textAlign = 'left';
    } else if (r.kind === 'fault') {
      g.strokeStyle = r.res != null && this.T >= r.res ? P.faint : P.red; g.lineWidth = 2;
      g.beginPath(); g.moveTo(cx - 4.5, cy - 4.5); g.lineTo(cx + 4.5, cy + 4.5); g.moveTo(cx + 4.5, cy - 4.5); g.lineTo(cx - 4.5, cy + 4.5); g.stroke();
    } else if (r.kind === 'needs') {
      g.strokeStyle = r.res != null && this.T >= r.res ? (r.err ? P.faint : P.green) : P.amber; g.beginPath(); g.arc(cx, cy, 5, 0, 7); g.stroke();
    } else if (r.kind === 'agent') {
      const s = this.agentAt(r).state;
      g.fillStyle = s === 'running' ? P.amber : s === 'failed' ? P.red : s === 'done' ? P.green : P.muted;
      for (let i = 0; i < 9; i++) g.fillRect(cx - 5.5 + (i % 3) * 4.5, cy - 5.5 + ((i / 3) | 0) * 4.5, 2.2, 2.2);
    } else {
      g.fillStyle = r.kind === 'rich' ? P.green : P.muted;
      g.beginPath(); g.arc(cx, cy, 3, 0, 7); g.fill();
    }
  }

  // ---- Story tree: what each agent touched here, growing out of the station in the order it happened. ----
  // Rows are placed by the model, so they keep their pitch at any text size.
  private rh() {
    return RH;
  }
  // Main agent amber; subagents in the colours of the order they started, kept as they follow him.
  private storyCol(s: Story, who: string) {
    if (who === 'main') return this.P.amber;
    const b = s.boxes.find((x) => x.lane.row.aid === who);
    return this.P.subs[(b?.c ?? 0) % this.P.subs.length];
  }
  // When a node starts growing: after the folder it hangs from, and after its agent's box is out.
  private nodeT(s: Story, n: Node): number {
    let t = n.t;
    if (n.depth === 2 && n.fork) t = Math.max(t, this.nodeT(s, n.fork) + (n.fork.kids[0] === n ? GROW : 0));
    if (n.who !== 'main') {
      const b = s.boxes.find((x) => x.lane.row.aid === n.who);
      if (b) t = Math.max(t, b.t + CABLE);
    }
    return t;
  }
  // A fixed growth time: one that waited for a call's result would stretch when the result came and redraw the edge.
  private nodeEnd(t0: number) {
    return t0 + GROW;
  }
  // Subway-map edges: risers and runs with rounded corners. A stop is entered from the left on its own row (labels sit
  // to its right), from above on the ceiling run; a file branches off its folder's spine; the first stop rises out
  // of the floor (main) or the top of the box (subagent).
  private edgePts(s: Story, n: Node, X: number): [number, number][] {
    const x = X + n.x, y = n.y;
    if (n.depth === 2) {
      const f = n.fork!, fx = X + f.x, sx = fx + 16;
      return ortho([[fx + 5, f.y], [sx, f.y], [sx, y], [x - 5, y]], 8);
    }
    const a = n.from;
    if (!a) {
      if (n.who === 'main') return ortho([[X + 112, G + 6], [x, G + 6], [x, y + 5]], 14);
      const b = s.boxes.find((q) => q.lane.row.aid === n.who);
      return [[x, (b ? b.y : y + 40) - BOX_HALF], [x, y + 5]];
    }
    const ax = X + a.x, ay = a.y;
    if (n.top) return ortho([[ax, ay - 5], [ax, y - 13], [x, y - 13], [x, y - 5]], 8);
    if (x - ax < 12) return [[ax, ay - 5], [x, y + 5]];
    // Through an empty row the line takes two steps, its middle riser at a spot that varies by row.
    if (!Number.isNaN(n.skip)) {
      const mx = ax + (x - 5 - ax) * [0.3, 0.55, 0.75][n.r % 3];
      return ortho([[ax, ay - 5], [ax, n.skip], [mx, n.skip], [mx, y], [x - 5, y]], 10);
    }
    return ortho([[ax, ay - 5], [ax, y], [x - 5, y]], 14);
  }

  private story(g: G2, m: WatchModel, st: Station, T: number) {
    const s = st.story;
    if (!s.nodes.length && !s.boxes.length) return;
    const X = st.x, still = this.still;
    for (const b of s.boxes) this.box(g, m, st, b, T);
    g.lineCap = 'round';
    g.lineJoin = 'round';
    const shown: [Node, number, number][] = [];
    for (let i = 0; i < s.nodes.length; i++) {
      const n = s.nodes[i], nx = X + n.x;
      // Edges come in from the left, so a stop just right of the view can still have its line on screen.
      if (nx - TOP_REACH > this.vx1 || nx + LABEL_W < this.vx0) continue;
      const t0 = this.nodeT(s, n);
      if (T < t0 || (n.kind === 'more' && !n.hid.some((h) => h.t <= T))) continue;
      const t1 = this.nodeEnd(t0), u = still ? 1 : eo(clamp((T - t0) / (t1 - t0), 0, 1)), c = this.storyCol(s, n.who);
      const pts = this.edgePts(s, n, X);
      g.strokeStyle = c;
      g.lineWidth = n.who === 'main' ? 1.6 : 1.4;
      g.globalAlpha = n.kind === 'more' ? 0.5 : 0.85;
      polyTo(g, pts, u);
      if (u < 1) {
        this.anim = this.grow = true;
        const [px, py] = polyAt(pts, u);
        g.globalAlpha = 1;
        g.fillStyle = c;
        g.beginPath(); g.arc(px, py, 3.2, 0, 7); g.fill();
        continue;
      }
      shown.push([n, i, t1]);
    }
    g.globalAlpha = 1;
    g.lineCap = 'butt';
    for (const [n, i, t1] of shown) this.node(g, m, st, n, i, t1, T);
  }

  // A node's glyph, label and outcome; it pops in as its edge arrives.
  private node(g: G2, m: WatchModel, st: Station, n: Node, i: number, t1: number, T: number) {
    const P = this.P, s = st.story, X = st.x;
    const x = X + n.x, y = n.y, rh = this.rh();
    // A summary line counts its calls up to T; each one that joins pulses the glyph once.
    const g0 = quiet(n) ? callsAt(n, T) : null;
    if (g0 && g0.next < Infinity) this.next = Math.min(this.next, g0.next);
    const c = this.storyCol(s, n.who);
    const q = this.still ? 1 : fit(T - t1, 0, POP) * (g0 && g0.n > 1 ? fit(T - g0.last, 0, POP) * 0.25 + 0.75 : 1);
    if (q < 1) this.anim = this.grow = true;
    const sc = 0.5 + 0.5 * q + (q > 0 && q < 1 ? 0.35 * Math.sin(q * Math.PI) : 0);
    const meta: [string, string][] = [];
    let label = n.path, ink = P.soft, dim = false;
    g.save();
    g.translate(x, y);
    g.scale(sc, sc);
    g.lineWidth = 1.6;
    const ring = (stroke: string, r = 4.5) => {
      g.fillStyle = P.hole; g.strokeStyle = stroke;
      g.beginPath(); g.arc(0, 0, r, 0, 7); g.fill(); g.stroke();
    };
    switch (n.kind) {
      case 'fork': {
        ring(c);
        g.fillStyle = c; g.beginPath(); g.arc(0, 0, 1.7, 0, 7); g.fill();
        ink = P.faint;
        // Files past the visit's share (or on the ceiling run) only count here.
        const k = n.hid.filter((h) => h.t <= T).length;
        if (k) meta.push([tr(k === 1 ? "+{n} file" : "+{n} files", { n: k }), P.faint]);
        break;
      }
      case 'file': {
        const f = fileAt(n, T);
        label = baseOf(n.path);
        if (f.edit) {
          g.fillStyle = c; g.beginPath(); g.arc(0, 0, 5.2, 0, 7); g.fill();
          ink = P.ink;
          meta.push([`+${f.add}`, P.green], [`−${f.rm}`, P.red]);
          if (f.created) meta.push([tr("new"), P.amber]);
        } else ring(f.bad ? P.red : c);
        if (f.bad) meta.push([tr("failed"), P.red]);
        break;
      }
      case 'run': {
        const a = n.acts[0], done = a.res !== null && T >= a.res, col = !done ? P.amber : a.err ? P.red : P.green;
        if (!done && !this.still) (this.faces = true), (g.globalAlpha = 0.55 + 0.45 * Math.cos((T - t1) * 5));
        // A small diamond: filled once it settled, an outline while it runs.
        g.beginPath(); g.moveTo(0, -4.2); g.lineTo(4.2, 0); g.lineTo(0, 4.2); g.lineTo(-4.2, 0); g.closePath();
        if (done) (g.fillStyle = a.err ? P.red : c), g.fill();
        else (g.fillStyle = P.hole), g.fill(), (g.strokeStyle = col), (g.lineWidth = 1.5), g.stroke();
        g.globalAlpha = 1;
        if (a.check) meta.push([checkText({ kind: a.check, label: a.cmd || a.label, state: !done ? 'running' : a.err ? 'failed' : 'ok' }), col]);
        else if (!done) meta.push([tr("running"), P.amber]);
        else if (a.err) meta.push([tr("failed"), P.red]);
        break;
      }
      case 'search':
        g.strokeStyle = c; g.beginPath(); g.arc(-1.2, -1.2, 3.6, 0, 7); g.moveTo(1.6, 1.6); g.lineTo(4.6, 4.6); g.stroke();
        ink = P.muted;
        break;
      case 'agent':
        g.fillStyle = c;
        for (let i = 0; i < 9; i++) g.fillRect(-4.6 + (i % 3) * 3.6, -4.6 + ((i / 3) | 0) * 3.6, 2, 2);
        break;
      case 'needs': {
        const r = n.row!, done = r.res !== null && T >= r.res;
        if (!done && !this.still) {
          this.anim = true;
          const p = 0.5 + 0.5 * Math.cos((T - r.t) * 5);
          g.globalAlpha = 0.3 + 0.5 * p; g.strokeStyle = P.amber; g.beginPath(); g.arc(0, 0, 8 + 3 * p, 0, 7); g.stroke(); g.globalAlpha = 1;
        }
        ring(done ? (r.err ? P.faint : P.green) : P.amber, 5);
        g.fillStyle = done ? (r.err ? P.faint : P.green) : P.amber; g.font = `600 9px ${MONO}`; g.textAlign = 'center'; g.textBaseline = 'middle';
        g.fillText('?', 0, 0.5);
        g.textAlign = 'left'; g.textBaseline = 'alphabetic';
        ink = done ? P.soft : P.ink;
        meta.push(done ? [answerLabel(r.ans).toLowerCase() || tr("answered"), r.err ? P.faint : P.green] : [tr("asked you"), P.amber]);
        break;
      }
      case 'fault': {
        const r = n.row!, fixed = r.res !== null && T >= r.res;
        g.strokeStyle = fixed ? P.faint : P.red; g.lineWidth = 2;
        g.beginPath(); g.moveTo(-4, -4); g.lineTo(4, 4); g.moveTo(4, -4); g.lineTo(-4, 4); g.stroke();
        ink = fixed ? P.faint : P.red;
        dim = fixed;
        if (fixed) meta.push(['recovered', P.green]);
        break;
      }
      case 'more': {
        const k = n.hid.filter((h) => h.t <= T).length;
        g.fillStyle = P.faint;
        for (let i = -1; i <= 1; i++) (g.beginPath(), g.arc(i * 4, 0, 1.3, 0, 7), g.fill());
        label = tr("+{n} more", { n: k });
        ink = P.faint;
        break;
      }
      case 'calls': {
        const k = g0!, one = k.n === 1 ? n.acts.find((a) => a.t <= T) : undefined;
        g.beginPath(); g.moveTo(0, -4.4); g.lineTo(4.4, 0); g.lineTo(0, 4.4); g.lineTo(-4.4, 0); g.closePath();
        if (k.busy && !this.still) (this.faces = true), (g.globalAlpha = 0.55 + 0.45 * Math.cos((T - k.last) * 5));
        if (k.busy) (g.fillStyle = P.hole), g.fill(), (g.strokeStyle = P.amber), (g.lineWidth = 1.5), g.stroke();
        else (g.fillStyle = k.bad ? P.red : c), g.fill();
        g.globalAlpha = 1;
        label = one ? one.label : k.what;
        ink = one ? P.muted : P.soft;
        if (k.bad) meta.push([tr(k.bad === 1 ? "{n} failed##singular" : "{n} failed", { n: k.bad }), P.red]);
        if (k.busy) meta.push([tr("running"), P.amber]);
        break;
      }
      default:
        g.strokeStyle = c; g.strokeRect(-3, -3, 6, 6);
        ink = P.muted;
    }
    g.restore();
    const key = `tree|${st.id}|${i}`, info = () => this.infoNode(m, st, n);
    // Label and its outcome, fading in with the node.
    // A folder's label clears its files' spine; labels stop at the column to their right.
    const lx = x + (n.kind === 'fork' ? 22 : 10), right = X + Math.min(n.x + LABEL_W, wallOf(s, n.who) - 6);
    g.globalAlpha = q;
    g.font = this.font(12);
    const metaW = meta.reduce((w, [t]) => w + this.tw(g, t) + 7, 0);
    g.font = n.kind === 'fork' ? this.font(12.5) : this.font(13);
    const room = Math.max(30, right - lx - metaW - 6);
    const shown = n.kind === 'fork' ? this.fitTail(g, label, room) : this.fit1(g, label, room);
    g.textBaseline = 'middle';
    this.txt(g, shown, lx, y + 0.5, ink, t1);
    const nw = this.tw(g, shown);
    if (dim) (g.strokeStyle = P.faint), (g.lineWidth = 1), g.beginPath(), g.moveTo(lx, y + 0.5), g.lineTo(lx + nw, y + 0.5), g.stroke();
    let mx = lx + nw + 8;
    g.font = this.font(12);
    for (const [t, col] of meta) (this.txt(g, t, mx, y + 0.5, col, t1), (mx += this.tw(g, t) + 7));
    g.textBaseline = 'alphabetic';
    g.globalAlpha = 1;
    if (n.who === 'main' && n.kind !== 'fork') this.beam(g, t1, X, lx - 6, y - 10, Math.min(mx - lx, 200), 20, n.r * 7 + i * 31 + st.id);
    this.hit(x - 8, y - rh / 2 + 1, mx - x + 4, rh - 2, key, info);
  }

  // A subagent's box, high in its column: a cable through the floor that rises into it, its 3x3 panel lit while it
  // works, its name and state beside it. A box that followed him here is cabled from its last one under the floor.
  private box(g: G2, m: WatchModel, st: Station, b: Box, T: number) {
    if (T < b.t || this.dud(m, b)) return;
    const P = this.P, s = st.story, X = st.x, x = X + b.x, r = b.lane.row, c = this.storyCol(s, r.aid);
    const yy = G + 9 + 3 * (b.i % 3), bx = x + BOX_HALF, by = b.y, top = by - BOX_HALF;
    // A cable dragged here behind him is already laid up to where he landed; only the rest grows.
    const dragged = !!b.prev && b.prev.go < b.prev.left;
    const pts = ortho([[dragged ? X : Number.isNaN(b.back) ? X + 112 : b.back, yy], [bx, yy], [bx, by + BOX_HALF]], 16);
    const u = this.still ? 1 : eio(clamp((T - b.t) / CABLE, 0, 1));
    g.strokeStyle = c; g.lineWidth = 1.8; g.lineCap = 'round'; g.lineJoin = 'round';
    g.globalAlpha = 0.9;
    if (dragged) (g.beginPath(), g.moveTo(b.back, yy), g.lineTo(X, yy), g.stroke());
    polyTo(g, pts, u);
    g.globalAlpha = 1;
    g.lineCap = 'butt';
    if (u < 1) {
      this.anim = this.grow = true;
      const [px, py] = polyAt(pts, u);
      g.fillStyle = c; g.beginPath(); g.arc(px, py, 3.2, 0, 7); g.fill();
      return;
    }
    const q = this.still ? 1 : fit(T - b.t - CABLE, 0, POP);
    if (q < 1) this.anim = this.grow = true;
    // Followed him on: this box goes dark and points at where it went.
    const e = this.agentAt(r), gone = T >= b.left && !this.dud(m, b.next), run = e.state === 'running' && !gone;
    if (b.left > T) this.next = Math.min(this.next, b.go > T ? b.go : b.left);
    // One state table, as for him: working in its own colour, needs-you amber, returned green, failed red,
    // stopped or moved on faint. Its lines keep its own colour, so each tree still reads as one agent.
    const wait = run && this.live && e.p?.state === 'waiting';
    const on = gone || e.state === 'stopped' ? P.faint : wait ? P.amber : e.state === 'failed' ? P.red : e.state === 'done' ? P.green : c;
    g.globalAlpha = q;
    g.fillStyle = P.hole; g.strokeStyle = on; g.lineWidth = 1.8;
    g.beginPath(); g.roundRect(bx - BOX_HALF, top, 2 * BOX_HALF, 2 * BOX_HALF, 5); g.fill(); g.stroke();
    // Its panel replays what it is doing, like his; a returned agent shows the check, a failed one the X.
    const L = this.leds;
    if (gone) L.fill(0);
    else this.faceLed(r, e, L);
    for (let i = 0; i < 9; i++) {
      const dx = bx + ((i % 3) - 1) * 9, dy = top + 18 + (((i / 3) | 0) - 1) * 9, v = Math.min(1, L[i]);
      g.globalAlpha = q;
      g.fillStyle = P.line; g.beginPath(); g.arc(dx, dy, 2.6, 0, 7); g.fill();
      if (v > 0.02) (g.globalAlpha = q * v), (g.fillStyle = on), g.beginPath(), g.arc(dx, dy, 2.6, 0, 7), g.fill();
    }
    g.globalAlpha = q;
    const lx = bx + BOX_HALF + 8, maxW = Math.min(LABEL_W, X + wallOf(s, r.aid) - 6 - lx);
    g.font = this.font(13.5, 600, false);
    const name = this.fit1(g, e.p?.name || r.label || tr("Agent"), maxW);
    g.textBaseline = 'middle';
    this.txt(g, name, lx, top + 10, P.ink, b.t + CABLE);
    const nw = this.tw(g, name);
    const { act, count } = m.actionAt(r.aid, Math.min(T, e.end ?? Infinity));
    const did = count ? tr(count === 1 ? "{n} action" : "{n} actions", { n: count }) : '';
    const line = gone ? tr("moved on →") : wait ? tr("needs you") : run ? (act ? actionPhrase(act) : tr("Starting")) : e.state === 'done' ? tr("returned ✓") + (did ? ` · ${did}` : '') : e.state === 'failed' ? tr("failed ✕") + (did ? ` · ${did}` : '') : tr("stopped") + (did ? ` · ${did}` : '');
    g.font = this.font(12);
    const sl = this.fit1(g, line, maxW);
    this.txt(g, sl, lx, top + 27, run && !wait ? P.muted : on, gone ? b.left : run ? (act?.t ?? r.t) : e.end);
    g.textBaseline = 'alphabetic';
    g.globalAlpha = 1;
    if (e.end !== null && e.end > T) this.next = Math.min(this.next, e.end);
    if (run) this.next = Math.min(this.next, m.nextAction(r.aid, T));
    this.hit(bx - BOX_HALF - 2, top - 2, lx - bx + BOX_HALF + 2 + Math.max(nw, this.tw(g, sl)), 2 * BOX_HALF + 4, `lane|${r.aid}`, () => this.infoAgent(b.lane.st, r), this.sel === r.aid);
  }

  // A box it followed him to but failed in before doing anything there: the failure shows on the box with its work.
  private dud(m: WatchModel, b: Box | null) {
    if (!b?.prev) return false;
    const e = this.agentAt(b.lane.row);
    return e.state === 'failed' && (m.actionAt(b.lane.row.aid, e.end!).act?.t ?? -Infinity) < b.since;
  }

  // Its cable trails him under the floor while he walks to the station it follows him to, the plug at his feet.
  private drag(g: G2, b: Box, c: string, T: number) {
    const n = b.next!, x0 = n.back, hx = Math.max(x0, this.robotX), yy = G + 9 + 3 * (n.i % 3);
    if (!(hx > x0)) return;
    if (!this.still && T < b.left) this.anim = true;
    g.strokeStyle = c; g.lineWidth = 1.8; g.globalAlpha = 0.9;
    g.beginPath(); g.moveTo(x0, yy); g.lineTo(hx, yy); g.stroke();
    g.fillStyle = c; g.beginPath(); g.arc(hx, yy, 3.2, 0, 7); g.fill();
    g.globalAlpha = 1;
  }

  // A long folder keeps its tail: "…/src/watch/".
  private fitTail(g: G2, str: string, max: number) {
    return this.remember(`t|${g.font}|${max | 0}|${str}`, () => {
      if (g.measureText(str).width <= max) return str;
      let lo = 0, hi = str.length;
      while (lo < hi) {
        const m = (lo + hi + 1) >> 1;
        if (g.measureText('…' + str.slice(str.length - m)).width <= max) lo = m;
        else hi = m - 1;
      }
      return '…' + str.slice(str.length - lo);
    });
  }

  // The camera's handle on a subagent's box: its x, or NaN when it has none.
  boxX(m: WatchModel, aid: string) {
    const o = m.boxOf(aid);
    return o ? o.st.x + o.b.x + BOX_HALF : NaN;
  }

  private whoName(m: WatchModel, who: string) {
    if (who === 'main') return tr("Main");
    const l = m.laneOf(who);
    return l ? m.agentEnd(l.row).p?.name || l.row.label || tr("Agent") : tr("Agent");
  }

  private infoNode(m: WatchModel, st: Station, n: Node): Info {
    const T = this.T, at = (t: number) => (st.past ? tr("before watch opened") : clockOf(this.wall(t)));
    const who = this.whoName(m, n.who);
    if (n.kind === 'fork') {
      const all = [...n.kids, ...n.hid].filter((x) => x.t <= T), hid = n.hid.filter((h) => h.t <= T);
      let read = 0, edited = 0;
      for (const x of all) fileAt(x, T).edit ? edited++ : read++;
      const rows: [string, string, string?][] = [[tr("Entered by"), who], [tr("Files"), tr("{read} read, {edited} edited", { read, edited })]];
      if (hid.length) rows.push([tr("Counted"), hid.slice(0, 6).map((h) => baseOf(h.path)).join(', ') + (hid.length > 6 ? '…' : '')]);
      return { k: tr("FOLDER"), title: n.path, rows };
    }
    if (n.kind === 'more') {
      const hid = n.hid.filter((h) => h.t <= T);
      return { k: tr("MORE"), title: tr("{n} more by {name}", { n: hid.length, name: who }), rows: [[tr("Latest"), hid.slice(-6).map((h) => baseOf(h.path)).join(', ')]] };
    }
    if (n.kind === 'file') {
      const f = fileAt(n, T);
      // Everyone who touched this file at this station, folded leaves included.
      const by = new Map<string, { edit: boolean; add: number; rm: number }>();
      const scan = (x: Node) => {
        if (x.kind !== 'file' || x.path !== n.path || x.t > T) return;
        const fx = fileAt(x, T), o = by.get(x.who) ?? { edit: false, add: 0, rm: 0 };
        by.set(x.who, { edit: o.edit || fx.edit, add: o.add + fx.add, rm: o.rm + fx.rm });
      };
      for (const x of st.story.nodes) (scan(x), x.hid.forEach(scan));
      const rows: [string, string, string?][] = [...by].map(([w, o]) => [this.whoName(m, w), o.edit ? tr("edited +{add} −{removed}", { add: o.add, removed: o.rm }) : tr("read")] as [string, string]);
      rows.push([tr("First"), at(n.acts[0]?.t ?? n.t)], [tr("In"), st.label || tr("Working")]);
      if (f.bad) rows.push([tr("Result"), tr("edit failed"), 'r']);
      return { k: f.created ? tr("FILE · CREATED") : f.edit ? tr("FILE · EDITED") : tr("FILE · READ"), title: baseOf(n.path), path: n.path, rows };
    }
    if ((n.kind === 'needs' || n.kind === 'fault') && n.row) return this.infoCall(st, n.row);
    if (n.kind === 'calls') {
      // Every call on the line up to T, newest last; the card keeps the latest dozen.
      const k = callsAt(n, T), seen = n.acts.filter((a) => a.t <= T);
      const rows = seen.slice(-12).map((a): [string, string, string?] => {
        const out = a.res !== null && T >= a.res;
        return [toolLabel(a.verb === 'background' ? 'run' : a.verb), a.err && out ? tr("{name} · failed", { name: a.label }) + (a.why ? `: ${a.why}` : '') : out || !a.cmd ? a.label : tr("{name} · running", { name: a.label }), a.err && out ? 'r' : ''];
      });
      if (seen.length > 12) rows.unshift(['…', tr("{n} earlier", { n: seen.length - 12 })]);
      return { k: tr("CALLS · {name}", { name: who.toUpperCase() }), tone: k.bad ? 'red' : '', title: `${k.what}${k.bad ? ' · ' + tr(k.bad === 1 ? "{n} failed##singular" : "{n} failed", { n: k.bad }) : ''}`, rows };
    }
    const a = n.acts[0];
    if (n.kind === 'run' && a) {
      const out = a.res !== null && T >= a.res;
      const rows: [string, string, string?][] = [[tr("By"), who], [tr("Started"), at(a.t)], [tr("Result"), tr(out ? a.err ? "failed" : "ok" : "running"), out ? (a.err ? 'r' : 'g') : 'a']];
      if (out && a.why) rows.push([tr("Why"), a.why, 'r']);
      if (out && !st.past && a.w1 !== null) rows.push([tr("Took"), dur(a.w1 - a.w0)]);
      return { k: a.check ? tr("CHECK · {name}", { name: checkName(a.check, a.cmd || a.label).toUpperCase() }) : tr("COMMAND"), tone: out ? (a.err ? 'red' : 'green') : '', title: a.label, path: a.cmd && a.cmd !== a.label ? `$ ${a.cmd}` : undefined, rows };
    }
    const k = n.kind === 'search' ? tr("SEARCH") : n.kind === 'agent' ? tr("AGENT") : tr("TOOL");
    return { k, title: n.path, rows: [[tr("By"), who], [tr("At"), at(n.t)], [tr("In"), st.label || tr("Working")]] };
  }

  // ---- Hover card content ----
  private infoStation(m: WatchModel, st: Station): Info {
    const T = this.T, here = m.stations.indexOf(st) < m.routeLen && T >= st.arr, done = !Number.isNaN(st.done) && T >= st.done;
    const n = here ? visibleRows(st, T) : 0;
    let read = 0, edited = 0, add = 0, rm = 0, runs = 0, searches = 0;
    for (let i = 0; i < n; i++) {
      const r = st.rows[i];
      if (r.kind === 'file') r.mode === 'read' ? read++ : (edited++, (add += r.add), (rm += r.rm));
      else if (r.kind === 'run') runs++;
      else if (r.kind === 'search') searches++;
    }
    const head = st.kind === 'step' ? st.plan ? tr("STEP {current} OF {total}", { current: st.num + 1, total: st.plan.texts.length }) : tr("STEP {n}", { n: st.num + 1 }) : tr("{name} PHASE", { name: PHASE[st.phase ?? ''] ?? tr("WORK") });
    const rows: [string, string, string?][] = [];
    if (here && !st.past) rows.push([tr("Arrived"), `${clockOf(this.wall(st.arr))} · ${st.legs.map((l) => l.g).join(' + ')}`]);
    if (done && here && !st.past) rows.push([tr("Finished"), `${clockOf(this.wall(st.done))} · ${dur(this.wall(st.done) - this.wall(st.arr))}`]);
    if (st.past) rows.push([tr("From"), tr("before watch opened")]);
    if (here) rows.push([tr("Files"), tr("{read} read, {edited} edited", { read, edited })]);
    if (edited) rows.push([tr("Lines"), `+${add} −${rm}`]);
    if (searches || runs) rows.push([tr("Calls"), tr("{search} search, {run} run", { search: searches, run: runs })]);
    const checks = here ? latestChecks(m.checksAt(st, T)) : [];
    if (checks.length) {
      const tone = checks.some((c) => c.state === 'failed') ? 'r' : checks.some((c) => c.state === 'running') ? 'a' : 'g';
      rows.push([tr("Checks"), checks.map(checkText).join(' · '), tone]);
    }
    if (st.plan) rows.push([tr("Plan"), st.plan.title || tr("Plan")]);
    return { k: `${head} · ${tr(done ? "DONE" : here ? "IN PROGRESS" : "NEXT")}`, title: st.label || tr("Working"), rows };
  }
  private infoRow(st: Station, r: Row): Info {
    const T = this.T, at = st.past ? tr("before watch opened") : clockOf(r.w0);
    if (r.kind === 'file') {
      return {
        k: r.created ? tr("FILE · CREATED") : r.mode === 'edited' ? tr("FILE · EDITED") : tr("FILE · READ"), title: r.label.slice(r.label.lastIndexOf('/') + 1), path: r.label,
        rows: [[tr("In"), st.label], r.mode === 'edited' ? [tr("Lines here"), `+${r.add} −${r.rm}`] : [tr("First read"), at], [tr("Calls"), String(r.n)]],
      };
    }
    if (r.kind === 'run') {
      const out = r.res != null && T >= r.res;
      const cmd = r.cmd && r.cmd !== r.label ? { title: r.label, path: `$ ${r.cmd}` } : { title: `$ ${r.cmd || r.label}` };
      const rows: [string, string, string?][] = [[tr("Started"), at], [tr("Result"), tr(out ? r.err ? "failed" : "ok" : "running"), out ? (r.err ? 'r' : 'g') : 'a']];
      if (out && r.why) rows.push([tr("Why"), r.why, 'r']);
      if (out && !st.past) rows.push([tr("Took"), dur(this.took(r))]);
      return { k: tr("COMMAND"), tone: out ? (r.err ? 'red' : 'green') : '', ...cmd, rows };
    }
    if (r.kind === 'needs' || r.kind === 'fault') return this.infoCall(st, r);
    if (r.kind === 'agent') return this.infoAgent(st, r);
    const k = { search: tr("SEARCH"), agent: tr("AGENT"), rich: tr("CARD"), other: tr("TOOL") }[r.kind as string] ?? tr("TOOL");
    return { k, title: r.label, rows: [[tr("At"), at], [tr("In"), st.label]] };
  }
  private infoAgent(st: Station, r: Row): Info {
    const e = this.agentAt(r), s = e.state, p = e.p, at = st.past ? tr("before watch opened") : clockOf(r.w0);
    const rows: [string, string, string?][] = [[tr("Started"), at], [tr("In"), st.label || tr("Working")]];
    if (s === 'running') rows.push([tr("Running for"), dur(this.wall(this.T) - r.w0), 'a']);
    else if (!st.past) rows.push([tr(s === 'done' ? "Returned" : s === 'failed' ? "Failed" : "Stopped"), tr("{time} · after {duration}", { time: clockOf(this.wall(e.end!)), duration: dur(this.wall(e.end!) - r.w0) }), s === 'done' ? 'g' : s === 'failed' ? 'r' : '']);
    if (p?.model) rows.push([tr("Model"), p.model]);
    if (p?.steps?.task) rows.push([tr("Task"), p.steps.task]);
    if (s === 'running' && e.fin === 'running' && p?.now) rows.push([tr("Now"), p.now]);
    if (s !== 'running' && p?.said) rows.push([tr("Said"), p.said, s === 'failed' ? 'r' : '']);
    const k = tr(s === 'running' ? "AGENT · RUNNING" : s === 'done' ? "AGENT · RETURNED" : s === 'failed' ? "AGENT · FAILED" : "AGENT · STOPPED");
    return { k, tone: s === 'failed' ? 'red' : s === 'done' ? 'green' : '', title: p?.name || r.label, rows };
  }
  private infoCall(st: Station, r: Row): Info {
    const T = this.T, open = r.res === null || T < r.res, isNeeds = r.kind === 'needs';
    const at = st.past ? tr("before watch opened") : clockOf(r.w0);
    const rows: [string, string, string?][] = [[tr(isNeeds ? "Asked##watch" : "At"), at], [tr("In"), st.label || tr("Working")]];
    if (open) rows.push([tr(isNeeds ? "Waiting" : "Since"), dur(this.wall(T) - r.w0), isNeeds ? 'a' : 'r']);
    else if (!st.past) rows.push([isNeeds ? answerLabel(r.ans) || tr("Answered") : tr("Recovered"), tr("after {duration}", { duration: dur(this.took(r)) }), isNeeds && r.err ? '' : 'g']);
    return { k: tr(isNeeds ? (open ? "NEEDS YOU" : "QUESTION") : open ? "ERROR" : "ERROR · RECOVERED"), tone: isNeeds ? (open ? '' : 'green') : open ? 'red' : 'green', title: r.label, rows };
  }
  // Real time from a row to its outcome, cut idle included.
  private took(r: Row) {
    return (r.w1 ?? this.wall(r.res ?? r.t)) - r.w0;
  }
}

// When a station shows up on the floor: as he sets off toward it, or when a plan promised it.
export const shownAt = (st: Station) => (Number.isNaN(st.dep) ? st.t0 : Math.min(st.t0, st.dep));

// A summary line of quiet calls at view time T: how many of each, how many failed or still run, the newest call's
// time and the next one's (so the loop wakes for it).
function callsAt(n: Node, T: number) {
  let runs = 0, finds = 0, tools = 0, bad = 0, busy = 0, last = -Infinity, next = Infinity;
  for (const a of n.acts) {
    if (a.t > T) {
      next = Math.min(next, a.t);
      continue;
    }
    if (a.verb === 'run' || a.verb === 'background') runs++;
    else if (a.verb === 'search' || a.verb === 'web') finds++;
    else tools++;
    if (a.res === null || T < a.res) busy += a.verb === 'run' || a.verb === 'background' ? 1 : 0;
    else if (a.err) bad++;
    last = Math.max(last, a.t);
  }
  const what = [runs && tr(runs === 1 ? "{n} command" : "{n} commands", { n: runs }), finds && tr(finds === 1 ? "{n} search" : "{n} searches", { n: finds }), tools && tr(tools === 1 ? "{n} tool" : "{n} tools", { n: tools })].filter(Boolean).join(', ');
  return { n: runs + finds + tools, bad, busy, last, next, what };
}

// A file leaf at view time T: whether it was edited by then (failed edits do not count), the lines, and a failed-only edit.
function fileAt(n: Node, T: number) {
  let edit = false, add = 0, rm = 0, created = false, bad = false;
  for (const a of n.acts) {
    if (a.t > T) break;
    if (a.verb === 'read') continue;
    if (a.err && a.res !== null && T >= a.res) {
      bad = true;
      continue;
    }
    edit = true;
    add += a.add;
    rm += a.rm;
    created ||= a.created;
  }
  return { edit, add, rm, created, bad: bad && !edit };
}

// Rows already made by view time T; rows are kept in the order he makes them.
export function visibleRows(st: Station, T: number) {
  let n = st.rows.length;
  while (n > 0 && st.rows[n - 1].t > T) n--;
  return n;
}

function cellOf(r: Row, T: number, P: Pal, agent: string): Cell {
  switch (r.kind) {
    case 'file':
      if (r.mode === 'read') return { t: r.t, n: 2, k: 'read' };
      return { t: r.tEdit ?? r.t, n: clamp(1 + Math.round(Math.log2(r.add + r.rm + 1) / 1.6), 1, 5), k: r.created ? 'new' : 'edit' };
    case 'search': return { t: r.t, n: 1, k: 'search' };
    case 'run': return { t: r.t, n: 1, k: 'run', col: r.res != null && T >= r.res ? (r.err ? P.red : P.green) : P.amber };
    case 'fault': return { t: r.t, n: 2, k: r.res != null && T >= r.res ? 'fixed' : 'fault' };
    case 'needs': return { t: r.t, n: 1, k: 'needs', col: r.res != null && T >= r.res ? (r.err ? P.faint : P.green) : P.amber };
    case 'rich': return { t: r.t, n: 3, k: 'rich' };
    case 'agent': return { t: r.t, n: 1, k: 'agent', col: agent === 'running' ? P.amber : agent === 'failed' ? P.red : agent === 'done' ? P.green : P.faint };
    default: return { t: r.t, n: 1, k: 'other' };
  }
}

// Time of day for a wall time (epoch seconds), with the date when it is not today.
// Cached per second: ask cards call it every frame they are drawn.
const clocks = new Map<number, string>();
export const clockOf = (wall: number) => {
  const k = Math.floor(wall);
  let s = clocks.get(k);
  if (s !== undefined) return s;
  const d = new Date(k * 1000), p = (v: number) => String(v).padStart(2, '0');
  const time = `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
  s = d.toDateString() === new Date().toDateString() ? time : `${shortDate.format(d)} ${time}`;
  if (clocks.size > 256) clocks.clear();
  clocks.set(k, s);
  return s;
};
const shortDate = new Intl.DateTimeFormat(locale, { month: 'short', day: 'numeric' });
