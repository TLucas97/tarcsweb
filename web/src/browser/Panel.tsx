import { tr, locale } from '../i18n.ts';
import { lazy, Suspense, useEffect, useEffectEvent, useLayoutEffect, useRef, useState, type FormEvent, type KeyboardEvent, type PointerEvent } from 'react';
import type { BrowserButton, BrowserChoice, BrowserClientMessage, BrowserRecording, BrowserServerMessage, BrowserState, BrowserTab, BrowserVideo } from '../../../server/protocol.ts';
import { BROWSER_TEXT_MAX } from '../../../server/protocol.ts';
import { currentSummary, useStore } from '../store.ts';
import { browserSocketUrl, onBrowserKey } from './key.ts';
import { Check, ChevLeft, ChevRight, FOSI, XIcon, reduceMotion, useEscape } from '../bits.tsx';
import { clock } from './Video.tsx';
import { useLayoutVars } from '../layoutVars.ts';
import { Led } from '../led.tsx';
import { closedBrowser, onCloseRequest } from './open.ts';
import { AgentCursor } from './cursor.ts';
import { ClaudeSetup, dismissStep, dismissedStep, setupStep } from './ClaudeSetup.tsx';
import { Library } from './Library.tsx';
import { roveMenu } from '../Menus.tsx';
import { onTheme } from '../theme.ts';
import { putCommand } from '../SendToChat.tsx';
import { send as sendApp } from '../socket.ts';
import type { Capture } from './Feedback.tsx';

const Editor = lazy(() => import('./Feedback.tsx'));
const Frames = lazy(() => import('./Feedback.tsx').then((m) => ({ default: m.Frames })));
const Marks = lazy(() => import('./Feedback.tsx').then((m) => ({ default: m.Marks })));
// A message takes 10 files: one image per mark plus the text file.
const CAPTURES_MAX = 9;
const TRAY_FULL = tr("The tray is full. Attach or remove captures first.");
// Closing the panel keeps its bounded draft; sending or removing the marks clears it.
let feedbackDraft: { owner: string | null; captures: Capture[]; note: string } = { owner: null, captures: [], note: '' };

type Meta = { w: number; h: number };
type MouseMsg = Extract<BrowserClientMessage, { type: 'mouse' }>;
type View = { open: boolean; visible: boolean; w: number; h: number; dpr: number };
type Hooks = { state: (s: BrowserState) => void; linked: (on: boolean) => void; frame: () => void; recordings: (list: BrowserRecording[]) => void; feedback: (m: Extract<BrowserServerMessage, { type: 'feedback' }>) => void };

// The panel's own socket: JSON state and input, and binary JPEG or PNG frames.
class Link {
  meta: Meta = { w: 0, h: 0 };
  canvas: HTMLCanvasElement | null = null;
  cursor: AgentCursor | null = null;
  private view: View = { open: true, visible: !document.hidden, w: 0, h: 0, dpr: devicePixelRatio };
  private ws: WebSocket | null = null;
  private hooks: Hooks;
  private retry = 0;
  private timer = 0;
  private closed = false;
  private busy = false;
  private next: { image: Blob; socket: WebSocket } | null = null;
  private decodeTask = new MessageChannel();
  private scheduled = false;
  private ctx: CanvasRenderingContext2D | null = null;
  private ctxOf: HTMLCanvasElement | null = null;

  private offKey: () => void;

  constructor(hooks: Hooks) {
    this.hooks = hooks;
    this.decodeTask.port1.onmessage = () => {
      this.scheduled = false;
      const next = this.next;
      this.next = null;
      if (next && this.view.visible) this.paint(next.image, next.socket);
    };
    // A new key means a restarted server, so a pending retry goes now.
    this.offKey = onBrowserKey(() => {
      if (this.closed || this.ws?.readyState === WebSocket.OPEN) return;
      const old = this.ws;
      this.ws = null;
      old?.close();
      this.retry = 0;
      this.connect();
    });
    this.connect();
  }

  private connect() {
    clearTimeout(this.timer);
    const url = browserSocketUrl(false);
    if (!url) return;
    const ws = new WebSocket(url);
    ws.binaryType = 'blob';
    this.ws = ws;
    ws.onopen = () => {
      this.retry = 0;
      this.hooks.linked(true);
      this.sendView();
      // Asked on every connect: the More menu shows the count, and the server pushes later changes to this socket.
      this.send({ type: 'record-list' });
    };
    ws.onmessage = (e) => {
      if (this.ws !== ws) return;
      if (typeof e.data !== 'string') {
        if (!this.view.visible) return;
        this.next = { image: e.data as Blob, socket: ws };
        return this.schedulePaint();
      }
      const m = JSON.parse(e.data) as BrowserServerMessage;
      if (m.type === 'state') this.hooks.state(m.state);
      else if (m.type === 'feedback') this.hooks.feedback(m);
      else if (m.type === 'meta') {
        this.meta = { w: m.w, h: m.h };
        this.fitCanvas();
      } else if (m.type === 'recordings') this.hooks.recordings(m.list);
      else if (m.type === 'cursor' && this.canvas?.classList.contains('on')) this.cursor?.point(m.kind, m.x, m.y, m.shape, this.canvas, this.meta);
    };
    ws.onclose = () => {
      if (this.ws !== ws) return;
      this.next = null;
      this.ws = null;
      this.hooks.linked(false);
      if (!this.closed && !useStore.getState().quit) this.timer = window.setTimeout(() => this.connect(), Math.min(5000, 400 * 2 ** this.retry++));
    };
  }

  send(m: BrowserClientMessage) {
    if (this.ws?.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(m));
  }

  // The canvas takes the page's CSS size, so a frame fitted to the stage maps 1:1 to screen pixels; CSS max sizes
  // scale it down only when the page is wider than the stage (Chrome's minimum window width).
  fitCanvas() {
    const c = this.canvas;
    const { w, h } = this.meta;
    if (!c || !w || !h) return;
    c.style.width = `${w}px`;
    c.style.height = `${h}px`;
  }

  setView(patch: Partial<View>) {
    const next = { ...this.view, ...patch };
    if (next.visible === this.view.visible && next.w === this.view.w && next.h === this.view.h && next.dpr === this.view.dpr) return;
    this.view = next;
    this.sendView();
  }

  // The monitor size lets the server fit Chrome's hidden screen to the largest the panel can get.
  private sendView() {
    this.send({ type: 'view', ...this.view, sw: screen.width, sh: screen.height });
  }

  // Coalesce queued messages without waiting for the next display refresh.
  private schedulePaint() {
    if (this.busy || this.scheduled || !this.next) return;
    this.scheduled = true;
    this.decodeTask.port2.postMessage(null);
  }

  private paint(image: Blob, socket: WebSocket) {
    this.busy = true;
    createImageBitmap(image)
      .then((bmp) => {
        const c = this.canvas;
        if (c && this.ws === socket && this.view.visible) {
          if (c.width !== bmp.width || c.height !== bmp.height) Object.assign(c, { width: bmp.width, height: bmp.height });
          if (this.ctxOf !== c) [this.ctx, this.ctxOf] = [c.getContext('2d', { alpha: false }), c];
          this.ctx?.drawImage(bmp, 0, 0);
          this.hooks.frame();
        }
        bmp.close();
      }, () => {})
      .finally(() => {
        this.busy = false;
        this.schedulePaint();
      });
  }

  close() {
    this.closed = true;
    this.decodeTask.port1.close();
    this.decodeTask.port2.close();
    this.next = null;
    this.offKey();
    clearTimeout(this.timer);
    this.ws?.close();
    this.ws = null;
  }
}

// Panel point to page CSS px; the frame is drawn with object-fit: contain, so the letterbox is taken out.
function toPage(c: HTMLCanvasElement | null, m: Meta, cx: number, cy: number) {
  if (!c || !m.w || !m.h) return null;
  const r = c.getBoundingClientRect();
  const k = Math.min(r.width / m.w, r.height / m.h);
  if (!k) return null;
  const x = (cx - r.left - (r.width - m.w * k) / 2) / k;
  const y = (cy - r.top - (r.height - m.h * k) / 2) / k;
  return { x, y, inside: x >= 0 && y >= 0 && x <= m.w && y <= m.h };
}

const mods = (e: { altKey: boolean; ctrlKey: boolean; metaKey: boolean; shiftKey: boolean }) =>
  (e.altKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.metaKey ? 4 : 0) | (e.shiftKey ? 8 : 0);
const BUTTONS: BrowserButton[] = ['left', 'middle', 'right'];

const blank = (url: string) => !url || url === 'about:blank' || url.startsWith('chrome://newtab') || url.startsWith('chrome://new-tab-page');
// How long a saved recording or a server notice stays in the dock's status.
const FLASH_MS = 8000;

// Typed text to a URL: schemes and hosts go as they are, anything else is a search.
function toUrl(input: string) {
  const t = input.trim();
  if (!t) return null;
  if (/^(localhost|127\.0\.0\.1|\[[0-9a-f:]+\])(:\d+)?(\/|$)/i.test(t)) return `http://${t}`;
  if (/^[a-z][a-z0-9+.-]*:/i.test(t)) return t;
  if (!/\s/.test(t) && /^[^/]+\.[a-z]{2,}(:\d+)?(\/.*)?$/i.test(t)) return `https://${t}`;
  return `https://www.google.com/search?q=${encodeURIComponent(t)}`;
}

function tabLabel(t: BrowserTab) {
  if (t.title && t.title !== t.url) return t.title;
  if (blank(t.url)) return tr("New tab");
  try {
    return new URL(t.url).host || t.url;
  } catch {
    return t.url;
  }
}

const ReloadIcon = () => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M11.6 6.9A4.6 4.6 0 1 1 10.2 3.6M11.4 1.8v2.4H9" />
  </svg>
);
const RecIcon = () => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden="true">
    <circle cx="7" cy="7" r="5.4" />
    <circle cx="7" cy="7" r="2.4" style={{ fill: 'currentColor', stroke: 'none' }} />
  </svg>
);
const AreaIcon = () => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeDasharray="2.2 2.2" aria-hidden="true">
    <rect x="2" y="2.5" width="10" height="9" rx="1.5" />
  </svg>
);
const MarkIcon = () => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinejoin="round" aria-hidden="true">
    <path d="M2.6 1.8 11.4 6l-3.7 1.2L6.4 11z" />
  </svg>
);
const CameraIcon = () => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M2 4.6c0-.4.3-.7.7-.7h1.8l1-1.4h3l1 1.4h1.8c.4 0 .7.3.7.7v6.2c0 .4-.3.7-.7.7H2.7a.7.7 0 0 1-.7-.7z" />
    <circle cx="7" cy="7.6" r="2" />
  </svg>
);
const PlusIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" aria-hidden="true">
    <path d="M6 1.5v9M1.5 6h9" />
  </svg>
);
const DotsIcon = () => (
  <svg width="14" height="14" viewBox="0 0 14 14" fill="currentColor" aria-hidden="true">
    <circle cx="3" cy="7" r="1.1" /><circle cx="7" cy="7" r="1.1" /><circle cx="11" cy="7" r="1.1" />
  </svg>
);

// Ticks once a second, only while a recording runs.
function Elapsed({ since }: { since: number }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, []);
  return <>{clock(now - since)}</>;
}

const DRIVE_LINGER_MS = 1500;
const ENTER = [{ opacity: 0, transform: 'translateY(8px) scale(.985)' }, { opacity: 1, transform: 'none' }];

const MORE_POP = 'brwMorePop';
// null clears the pick, so the session's next browser call asks again.
const CHOICES: [BrowserChoice | null, string][] = [[null, tr("Ask first")], ['background', tr("Background##browser")], ['chrome', tr("My Chrome")]];
const SKILLS = [['tarcsweb:learn-app', tr("Learn this app")], ['tarcsweb:validate-pr', tr("Validate PR")]] as const;

type MoreProps = { recs: number; running: boolean; linked: boolean; onRecordings: () => void; onPower: () => void; onSkill: (cmd: string) => void };

// The bar's overflow menu: where agents browse, recordings, the QA skills and the power switch.
function MoreMenu({ recs, running, linked, onRecordings, onPower, onSkill }: MoreProps) {
  const btnRef = useRef<HTMLButtonElement>(null);
  const popRef = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const id = useStore((s) => currentSummary(s)?.id ?? null);
  const choice = useStore((s) => currentSummary(s)?.browserChoice ?? null);
  const skillWhy = useStore((s) => (!s.current ? tr("Open a Claude conversation first") : currentSummary(s)?.caps?.slash === false ? tr("Codex tabs don't load these skills") : null));

  useEffect(() => {
    const pop = popRef.current!;
    const onToggle = (e: Event) => {
      const next = (e as ToggleEvent).newState === 'open';
      setOpen(next);
      if (!next) return;
      const r = btnRef.current!.getBoundingClientRect();
      pop.style.top = `${Math.round(r.bottom + 6)}px`;
      pop.style.right = `${Math.max(12, Math.round(innerWidth - r.right))}px`;
    };
    const onShown = (e: Event) => {
      if ((e as ToggleEvent).newState === 'open') pop.querySelector<HTMLElement>('.mi:not(:disabled)')?.focus({ preventScroll: true });
    };
    pop.addEventListener('beforetoggle', onToggle);
    pop.addEventListener('toggle', onShown);
    return () => {
      pop.removeEventListener('beforetoggle', onToggle);
      pop.removeEventListener('toggle', onShown);
    };
  }, []);

  const hide = () => popRef.current!.hidePopover();
  const pick = (next: BrowserChoice | null) => {
    hide();
    if (!id || next === choice) return;
    if (!sendApp({ type: 'set-browser', sessionId: id, choice: next })) useStore.setState({ notice: tr("Not connected to tarcsweb"), noticeInfo: false });
  };

  return (
    <>
      <button
        type="button" ref={btnRef} className={`brw-nav${open ? ' open' : ''}`} popoverTarget={MORE_POP}
        aria-haspopup="menu" aria-expanded={open} aria-label={tr("More")} title={tr("More")}
      >
        <DotsIcon />
      </button>
      <div className="pop ctx brw-more-pop" id={MORE_POP} popover="auto" ref={popRef} role="menu" aria-label={tr("More")} onKeyDown={roveMenu}>
        <div className="pg"><span>{tr("Where this session's agents browse")}</span></div>
        {CHOICES.map(([c, name]) => (
          <button key={c ?? 'ask'} type="button" className="mi" role="menuitemradio" aria-checked={c === choice} disabled={!id} onClick={() => pick(c)}>
            <span className="nm2">{name}</span>
            <span className="side"><span className="ck"><Check /></span></span>
          </button>
        ))}
        <div className="sep"></div>
        <button type="button" className="mi" role="menuitem" onClick={() => (hide(), onRecordings())}>
          <span className="nm2">{recs ? tr("Recordings ({n})", { n: recs }) : tr("Recordings")}</span>
        </button>
        <div className="sep"></div>
        <div className="pg"><span>{tr("Fills in the composer")}</span></div>
        {SKILLS.map(([cmd, name]) => (
          <button key={cmd} type="button" className="mi" role="menuitem" disabled={!!skillWhy} title={skillWhy ?? `/${cmd}`} onClick={() => (hide(), onSkill(cmd))}>
            <span className="nm2">{name}</span>
          </button>
        ))}
        <div className="sep"></div>
        <button type="button" className="mi" role="menuitem" disabled={!linked} onClick={() => (hide(), onPower())}>
          <span className="nm2">{tr(running ? "Stop the browser" : "Start the browser")}</span>
        </button>
      </div>
    </>
  );
}

export default function BrowserPanel() {
  // Captures go to the session shown when the first one was taken, until they are sent or removed.
  const [owner, setOwner] = useState<string | null>(() => feedbackDraft.owner);
  const [captures, setCaptures] = useState<Capture[]>(() => feedbackDraft.captures);
  const [note, setNote] = useState(() => feedbackDraft.note);
  useEffect(() => {
    feedbackDraft = { owner, captures, note };
  }, [owner, captures, note]);
  // The mark whose comment takes focus when it lands.
  const [fresh, setFresh] = useState<string | null>(null);
  const [picking, setPicking] = useState(false);
  // Read by the unmount and key listeners, so leaving picking sends `off` exactly once.
  const pickRef = useRef(false);
  // Area mode: a drag on the page draws the rectangle to capture. The box is moved by style writes, not renders.
  const [area, setArea] = useState(false);
  const areaRef = useRef(false);
  const drag = useRef<{ x: number; y: number; ox: number; oy: number } | null>(null);
  const boxDrawRef = useRef<HTMLElement>(null);
  const urlRef = useRef<HTMLInputElement>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const [feedbackStatus, setFeedbackStatus] = useState('');
  const [capturing, setCapturing] = useState(false);
  const hoverAt = useRef({ x: -1e9, y: -1e9 });
  const hoverNext = useRef<{ x: number; y: number } | null>(null);
  const hoverRaf = useRef(0);
  const boxRef = useRef<HTMLElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const keysRef = useRef<HTMLTextAreaElement>(null);
  const cursorRef = useRef<HTMLDivElement>(null);
  const linkRef = useRef<Link | null>(null);
  const closing = useRef(false);
  const framedRef = useRef(false);
  const last = useRef({ t: 0, x: 0, y: 0, b: -1, n: 1 });
  const move = useRef<MouseMsg | null>(null);
  const raf = useRef(0);
  const [st, setSt] = useState<BrowserState | null>(null);
  const [linked, setLinked] = useState(false);
  const [framed, setFramed] = useState(false);
  const [focus, setFocus] = useState<'keys' | 'url' | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  // The recording open in the stage, and the recording error the owner dismissed.
  const [playing, setPlaying] = useState<BrowserVideo | null>(null);
  const [dismissed, setDismissed] = useState('');
  // A recording saved while the panel is open shows in the dock's status for a while; one saved before it opened does not.
  const [justSaved, setJustSaved] = useState<BrowserVideo | null>(null);
  const savedSeen = useRef<string | null | undefined>(undefined);
  const savedPath = st?.saved?.path ?? null;
  useEffect(() => {
    if (!st) return;
    const was = savedSeen.current;
    savedSeen.current = savedPath;
    if (!savedPath) return void setJustSaved(null);
    if (was === undefined || savedPath === was) return;
    setJustSaved(st.saved);
    const t = setTimeout(() => setJustSaved(null), FLASH_MS);
    return () => clearTimeout(t);
  }, [savedPath, !!st]);
  // A server notice (the browser restarted) shows once, for a while, from when it reaches this panel.
  const [noticeText, setNoticeText] = useState<string | null>(null);
  const noticeAt = st?.notice?.at ?? 0;
  useEffect(() => {
    const n = st?.notice;
    if (!n || Date.now() - n.at > 60_000) return void setNoticeText(null);
    setNoticeText(n.text);
    const t = setTimeout(() => setNoticeText(null), FLASH_MS);
    return () => clearTimeout(t);
  }, [noticeAt]);
  // The recordings library: its list (null until the server answers), whether it covers the stage, and deletes in flight.
  const [recs, setRecs] = useState<BrowserRecording[] | null>(null);
  const [library, setLibrary] = useState(false);
  const [deleting, setDeleting] = useState<ReadonlySet<string>>(() => new Set());
  const [clearing, setClearing] = useState(false);
  const [setupOff, setSetupOff] = useState(dismissedStep);
  const roster = useStore((s) => s.roster);
  const boxEl = useLayoutVars(boxRef);

  const status = linked ? st?.status ?? 'stopped' : 'link';
  const live = status === 'live';
  const active = st?.tabs.find((t) => t.id === st.active) ?? null;
  const send = (m: BrowserClientMessage) => linkRef.current?.send(m);

  // While an agent drives, page input waits for Take over. The state lingers briefly so back-to-back calls do not flicker.
  const driving = live && !!st?.driving;
  const [lingering, setLingering] = useState(false);
  const [took, setTook] = useState(false);
  useEffect(() => {
    if (driving) return void setLingering(true);
    const t = setTimeout(() => {
      setLingering(false);
      setTook(false);
    }, DRIVE_LINGER_MS);
    return () => clearTimeout(t);
  }, [driving]);
  const locked = live && (driving || lingering) && !took;
  // The wheel listener lives outside render, so it reads the lock from here.
  const lockedRef = useRef(false);
  useEffect(() => {
    lockedRef.current = locked;
  }, [locked]);

  const addCapture = (c: Capture) => {
    setOwner((o) => o ?? useStore.getState().current);
    setCaptures((v) => [...v, c]);
    setFresh(c.id);
  };
  useEffect(() => {
    const link = new Link({
      feedback: (m) => {
        setCapturing(false);
        if (m.error) setFeedbackStatus(m.error);
        if (m.item) addCapture({ ...m.item, marks: [] });
      },
      state: setSt,
      linked: (on) => {
        setLinked(on);
        // A capture in flight gets no answer from a closed socket.
        if (!on) setCapturing(false);
      },
      frame: () => {
        if (framedRef.current) return;
        framedRef.current = true;
        setFramed(true);
      },
      recordings: (list) => {
        setRecs(list);
        setDeleting((d) => (d.size ? new Set(list.filter((r) => d.has(r.path)).map((r) => r.path)) : d));
        setClearing(false);
      },
    });
    link.canvas = canvasRef.current;
    link.cursor = cursorRef.current && new AgentCursor(cursorRef.current);
    link.fitCanvas();
    linkRef.current = link;
    return () => {
      link.cursor?.hide();
      cancelAnimationFrame(hoverRaf.current);
      if (pickRef.current) link.send({ type: 'feedback', action: 'off' });
      // Pins stay out of the page while the panel is closed, so agents never see them; reopening sends them again.
      link.send({ type: 'feedback', action: 'marks', ids: [] });
      pickRef.current = false;
      link.close();
      linkRef.current = null;
    };
  }, []);

  // No frames while nobody sees the stage: a hidden tab, the board or Watch hiding #root, or the library or player over it.
  const covered = library || !!playing || !!editing;
  useEffect(() => {
    const link = linkRef.current;
    if (!link) return;
    const sync = () => {
      const d = document.body.dataset;
      link.setView({ visible: !document.hidden && !('board' in d) && !('watch' in d) && !covered });
    };
    sync();
    document.addEventListener('visibilitychange', sync);
    const mo = new MutationObserver(sync);
    mo.observe(document.body, { attributes: true, attributeFilter: ['data-board', 'data-watch'] });
    return () => {
      document.removeEventListener('visibilitychange', sync);
      mo.disconnect();
    };
  }, [covered]);

  // A stopped or restarted Chrome has no picture until its first new frame.
  useEffect(() => {
    if (live) return;
    framedRef.current = false;
    setFramed(false);
  }, [live]);

  const trayFull = captures.length >= CAPTURES_MAX;
  const canPick = live && !playing && !library && !editing && !capturing && !trayFull;
  // Every way out of picking comes here; the page's highlight clears with one `off`.
  const endPick = () => {
    if (!pickRef.current) return;
    pickRef.current = false;
    setPicking(false);
    hoverNext.current = null;
    send({ type: 'feedback', action: 'off' });
  };
  const endArea = () => {
    if (!areaRef.current) return;
    areaRef.current = false;
    drag.current = null;
    setArea(false);
  };
  const startPick = () => {
    endArea();
    if (pickRef.current || !canPick) return void (trayFull && setFeedbackStatus(TRAY_FULL));
    pickRef.current = true;
    hoverAt.current = { x: -1e9, y: -1e9 };
    setPicking(true);
    setFeedbackStatus('');
  };
  const togglePick = () => (pickRef.current ? endPick() : startPick());
  const toggleArea = () => {
    if (areaRef.current) return endArea();
    endPick();
    if (!canPick) return void (trayFull && setFeedbackStatus(TRAY_FULL));
    areaRef.current = true;
    setArea(true);
    setFeedbackStatus('');
  };
  const leaveModes = useEffectEvent(() => {
    endPick();
    endArea();
  });

  // The agent cursor belongs to the tab it acted in.
  const tabId = st?.active;
  useEffect(() => linkRef.current?.cursor?.hide(), [live, tabId]);
  useEffect(() => leaveModes(), [tabId, live]);
  useEffect(() => {
    if (playing || library) leaveModes();
  }, [playing, library]);

  // The page shows a numbered pin on each mark, in the dock's order; every change to the list resends it.
  // Pins and the hover highlight take the dock badge's accent; it is read again on each theme or skin change.
  const accent = useRef('');
  const readAccent = () => {
    accent.current = boxRef.current ? getComputedStyle(boxRef.current).getPropertyValue('--coral').trim() : '';
    return accent.current ? { color: accent.current } : {};
  };
  const markIds = captures.map((c) => c.id).join('\n');
  const sendMarks = useEffectEvent(() => {
    if (linked && live) send({ type: 'feedback', action: 'marks', ids: markIds ? markIds.split('\n') : [], ...readAccent() });
  });
  useEffect(() => sendMarks(), [markIds, linked, live]);
  useEffect(() => onTheme(() => {
    if (markIds) sendMarks();
    else readAccent();
  }), [markIds]);

  // A blank tab has no page to show, so the address field takes the keys.
  const blankTab = live && !!active && blank(active.url);
  useEffect(() => {
    if (blankTab) urlRef.current?.focus({ preventScroll: true });
  }, [blankTab, tabId]);

  // Ctrl+Shift+D toggles picking from anywhere in the app, and Esc leaves picking or area mode even from a text field.
  const onDocKey = useEffectEvent((e: globalThis.KeyboardEvent) => {
    if (e.code === 'KeyD' && e.ctrlKey && e.shiftKey && !e.altKey && !e.metaKey) {
      if (e.repeat) return void e.preventDefault();
      e.preventDefault();
      e.stopPropagation();
      togglePick();
    } else if (e.key === 'Escape' && (pickRef.current || areaRef.current)) {
      e.preventDefault();
      e.stopPropagation();
      endPick();
      endArea();
    }
  });
  useEffect(() => {
    const fn = (e: globalThis.KeyboardEvent) => onDocKey(e);
    document.addEventListener('keydown', fn, true);
    return () => document.removeEventListener('keydown', fn, true);
  }, []);

  // Frames are sized to the stage in device px.
  useEffect(() => {
    const el = stageRef.current;
    if (!el) return;
    let t = 0;
    const ro = new ResizeObserver(([e]) => {
      const { width, height } = e.contentRect;
      clearTimeout(t);
      t = window.setTimeout(() => linkRef.current?.setView({ w: Math.round(width * devicePixelRatio), h: Math.round(height * devicePixelRatio), dpr: devicePixelRatio }), 150);
    });
    ro.observe(el);
    return () => {
      clearTimeout(t);
      ro.disconnect();
    };
  }, []);

  // Starting the entrance reads no layout, so it can run before the first paint.
  useLayoutEffect(() => {
    boxRef.current?.animate(reduceMotion() ? [{ opacity: 0 }, { opacity: 1 }] : ENTER, { duration: reduceMotion() ? 120 : 240, easing: 'cubic-bezier(.23,1,.32,1)' });
  }, []);

  // then runs after the panel is gone, so the focus closedBrowser returns does not take it back from the composer.
  const close = (then?: () => void) => {
    if (closing.current) return;
    closing.current = true;
    const done = () => {
      closedBrowser();
      then?.();
    };
    const el = boxRef.current;
    if (!el) return done();
    el.getAnimations().forEach((a) => a.cancel());
    el.animate([...ENTER].reverse(), { duration: 160, easing: FOSI, fill: 'forwards' }).finished.then(done, done);
  };
  const onClose = useEffectEvent(() => close());
  useEffect(() => {
    onCloseRequest(() => onClose());
    return () => onCloseRequest(null);
  }, []);

  const removeCapture = (id: string) => {
    const next = captures.filter((c) => c.id !== id);
    setCaptures(next);
    if (!next.length) setOwner(null);
  };
  const editItem = editing ? captures.find((c) => c.id === editing) ?? null : null;

  // While typing into the page or a field, Esc belongs to them. The open editor registers its own Esc, so nothing here
  // may stack above it; picking has its own listener.
  useEscape(!focus && !editing, () => {
    if (pickRef.current) endPick();
    else if (areaRef.current) endArea();
    else if (playing) setPlaying(null);
    else if (library) setLibrary(false);
    else close();
  });
  const deleteRec = (path: string) => {
    send({ type: 'record-delete', path });
    setDeleting((d) => new Set(d).add(path));
  };

  // Wheel needs a non-passive listener to keep the app from scrolling; deltas add up to one event per frame.
  useEffect(() => {
    const el = stageRef.current;
    if (!el) return;
    let dx = 0;
    let dy = 0;
    let at: { x: number; y: number; mods: number } | null = null;
    let f = 0;
    const flush = () => {
      f = 0;
      if (at) linkRef.current?.send({ type: 'mouse', kind: 'wheel', x: at.x, y: at.y, button: 'none', buttons: 0, clicks: 0, mods: at.mods, dx, dy });
      dx = dy = 0;
    };
    const onWheel = (e: WheelEvent) => {
      const link = linkRef.current;
      const p = link && toPage(link.canvas, link.meta, e.clientX, e.clientY);
      if (!link || !p?.inside || (e.target as Element).closest('.brw-dock')) return;
      e.preventDefault();
      if (lockedRef.current) return;
      const k = e.deltaMode === 1 ? 40 : e.deltaMode === 2 ? link.meta.h : 1;
      dx += e.deltaX * k;
      dy += e.deltaY * k;
      at = { x: p.x, y: p.y, mods: mods(e) };
      f ||= requestAnimationFrame(flush);
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => {
      el.removeEventListener('wheel', onWheel);
      cancelAnimationFrame(f);
    };
  }, []);

  useEffect(() => () => cancelAnimationFrame(raf.current), []);

  const flushMove = () => {
    raf.current = 0;
    const m = move.current;
    move.current = null;
    if (m) send(m);
  };

  const mouse = (e: PointerEvent, kind: 'move' | 'down' | 'up', clicks: number) => {
    const link = linkRef.current;
    const p = link && toPage(link.canvas, link.meta, e.clientX, e.clientY);
    if (!p) return null;
    const button: BrowserButton = kind === 'move' ? (e.buttons & 1 ? 'left' : e.buttons & 4 ? 'middle' : e.buttons & 2 ? 'right' : 'none') : BUTTONS[e.button] ?? 'left';
    const msg: MouseMsg = { type: 'mouse', kind, x: p.x, y: p.y, button, buttons: e.buttons, clicks, mods: mods(e), dx: 0, dy: 0 };
    return { msg, inside: p.inside };
  };

  const onPointerDown = (e: PointerEvent<HTMLCanvasElement>) => {
    keysRef.current?.focus({ preventScroll: true });
    const now = performance.now();
    const r = mouse(e, 'down', 1);
    if (!live || locked || !r?.inside) return;
    const l = last.current;
    const n = l.b === e.button && now - l.t < 500 && Math.hypot(r.msg.x - l.x, r.msg.y - l.y) < 5 ? Math.min(l.n + 1, 3) : 1;
    last.current = { t: now, x: r.msg.x, y: r.msg.y, b: e.button, n };
    e.currentTarget.setPointerCapture(e.pointerId);
    flushMove();
    send({ ...r.msg, clicks: n });
  };
  const onPointerUp = (e: PointerEvent<HTMLCanvasElement>) => {
    if (!live || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
    const r = mouse(e, 'up', last.current.n);
    flushMove();
    if (r) send(r.msg);
  };
  const onPointerMove = (e: PointerEvent<HTMLCanvasElement>) => {
    if (!live || locked) return;
    const r = mouse(e, 'move', 0);
    if (!r || (!r.inside && !e.buttons)) return;
    move.current = r.msg;
    raf.current ||= requestAnimationFrame(flushMove);
  };

  // The pick layer: the page never sees these events. Hovers under 4 page px are dropped and the rest go once per frame.
  const flushHover = () => {
    hoverRaf.current = 0;
    const h = hoverNext.current;
    hoverNext.current = null;
    if (h && pickRef.current) send({ type: 'feedback', action: 'hover', x: h.x, y: h.y, ...(accent.current ? { color: accent.current } : readAccent()) });
  };
  const onPickMove = (e: PointerEvent<HTMLDivElement>) => {
    if (capturing) return;
    const r = mouse(e, 'move', 0);
    if (!r?.inside) return;
    const { x, y } = r.msg;
    if (Math.abs(x - hoverAt.current.x) + Math.abs(y - hoverAt.current.y) < 4) return;
    hoverAt.current = { x, y };
    hoverNext.current = { x, y };
    hoverRaf.current ||= requestAnimationFrame(flushHover);
  };
  const onPickDown = (e: PointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    if (e.button !== 0 || capturing) return;
    const r = mouse(e, 'down', 1);
    if (!r?.inside) return;
    if (trayFull) return void setFeedbackStatus(TRAY_FULL);
    // The pick itself clears the highlight, so no `off` follows.
    pickRef.current = false;
    setPicking(false);
    hoverNext.current = null;
    setFeedbackStatus('');
    setCapturing(true);
    send({ type: 'feedback', action: 'pick', x: r.msg.x, y: r.msg.y, ...(accent.current ? { color: accent.current } : readAccent()) });
  };

  // Area mode: the rectangle is drawn in stage px and sent in page CSS px, clamped to the page.
  const drawBox = (x0: number, y0: number, x1: number, y1: number) => {
    const b = boxDrawRef.current;
    if (!b) return;
    b.style.transform = `translate(${Math.min(x0, x1)}px, ${Math.min(y0, y1)}px)`;
    b.style.width = `${Math.abs(x1 - x0)}px`;
    b.style.height = `${Math.abs(y1 - y0)}px`;
    b.style.opacity = '1';
  };
  const onAreaDown = (e: PointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    if (e.button !== 0 || capturing) return;
    if (trayFull) return void setFeedbackStatus(TRAY_FULL);
    const r = e.currentTarget.getBoundingClientRect();
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { x: e.clientX, y: e.clientY, ox: r.left, oy: r.top };
    drawBox(e.clientX - r.left, e.clientY - r.top, e.clientX - r.left, e.clientY - r.top);
  };
  const onAreaMove = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (d) drawBox(d.x - d.ox, d.y - d.oy, e.clientX - d.ox, e.clientY - d.oy);
  };
  const onAreaUp = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    drag.current = null;
    if (boxDrawRef.current) boxDrawRef.current.style.opacity = '0';
    const link = linkRef.current;
    if (!d || !link) return;
    const a = toPage(link.canvas, link.meta, d.x, d.y);
    const b = toPage(link.canvas, link.meta, e.clientX, e.clientY);
    if (!a || !b) return;
    const clamp = (v: number, max: number) => Math.max(0, Math.min(max, v));
    const x = clamp(Math.min(a.x, b.x), link.meta.w), y = clamp(Math.min(a.y, b.y), link.meta.h);
    const w = clamp(Math.max(a.x, b.x), link.meta.w) - x, h = clamp(Math.max(a.y, b.y), link.meta.h) - y;
    // A click or a tiny drag is no area; the mode stays on for another try.
    if (w < 4 || h < 4) return;
    endArea();
    setFeedbackStatus('');
    setCapturing(true);
    send({ type: 'feedback', action: 'area', x: Math.round(x), y: Math.round(y), w: Math.round(w), h: Math.round(h) });
  };

  // Keys go to the page; stopping propagation keeps the app's shortcuts (Esc stops a turn) out of it.
  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>, kind: 'down' | 'up') => {
    e.stopPropagation();
    if (e.nativeEvent.isComposing || e.key === 'Process' || e.key === 'Dead' || e.key === 'Unidentified') return;
    // Key ups still go, so a key held before an agent took the tab is not left down.
    if (locked && kind === 'down') return void e.preventDefault();
    // Paste goes through the paste event, which carries the local clipboard.
    if (kind === 'down' && (e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === 'v') return;
    e.preventDefault();
    const printable = [...e.key].length === 1 && !e.ctrlKey && !e.metaKey;
    const text = kind === 'up' ? '' : e.key === 'Enter' ? '\r' : printable ? e.key : '';
    send({ type: 'key', kind, key: e.key, code: e.code, keyCode: e.keyCode, text, mods: mods(e), location: e.location, repeat: e.repeat });
  };

  const go = (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const url = toUrl(draft ?? '');
    if (url) send({ type: 'navigate', url });
    setDraft(null);
    e.currentTarget.querySelector('input')?.blur();
  };

  const start = () => send({ type: 'start' });
  const running = status === 'live' || status === 'starting';
  // Stopped and not held means the server is about to start it for this open panel.
  const shown = status === 'stopped' && !st?.held ? 'starting' : status;
  // The profile is open as a window on the desktop (ClaudeSetup), so the panel has no Chrome of its own meanwhile.
  const desk = status !== 'link' && !!st?.setupWindow;
  const rec = st?.rec ?? null;
  const recError = st?.recError && st.recError !== dismissed ? st.recError : null;
  // The setup card needs a panel that can host Claude in Chrome here.
  const step = !st?.unavailable?.claude && st?.claude ? setupStep(st.claude) : null;
  const setup = step && setupOff !== step ? step : null;
  const showSetup = (on: boolean) => {
    dismissStep(on ? null : step);
    setSetupOff(on ? null : step);
  };
  const onEdit = (id: string) => {
    endPick();
    endArea();
    setEditing(id);
  };
  const marks = captures.length > 0 && (
    <Suspense fallback={null}>
      <Marks
        captures={captures} owner={owner} note={note} fresh={fresh} onFocused={() => setFresh(null)} onNote={setNote} onRemove={removeCapture} onOwner={setOwner} onEdit={onEdit}
        onComment={(id, comment) => setCaptures((v) => v.map((c) => (c.id === id ? { ...c, comment } : c)))}
        onAttached={() => {
          setCaptures([]);
          setOwner(null);
          setNote('');
          useStore.setState({ notice: tr("Captures added to your message."), noticeInfo: true });
          close();
        }}
      />
    </Suspense>
  );
  // The dock's status, most urgent first: what the agent is doing, the mode's hint, a capture in flight, an error, a
  // recording that was just saved, then a server notice.
  const acting = live && (driving || lingering);
  const activity = acting && st?.activity?.text ? st.activity.text : '';
  const error = feedbackStatus || (recError ? tr("Recording failed: {error}", { error: recError }) : '');
  const status2: { text: string; kind: 'agent' | 'hint' | 'bad' | 'saved' | '' } = activity ? { text: activity, kind: 'agent' }
    : picking ? { text: tr("Click an element to capture it."), kind: 'hint' }
    : area ? { text: tr("Drag over the area to capture"), kind: 'hint' }
    : capturing ? { text: tr("Capturing…"), kind: 'hint' }
    : error ? { text: error, kind: 'bad' }
    : justSaved && !rec ? { text: tr("Recording saved · {duration}", { duration: clock(justSaved.ms) }), kind: 'saved' }
    : noticeText ? { text: noticeText, kind: 'hint' }
    : { text: '', kind: '' };
  const markTitle = trayFull ? TRAY_FULL : tr("Mark an element (Ctrl+Shift+D)");
  const showDock = (running || captures.length > 0) && !library && !playing;

  return (
    <>
      <section
        ref={boxEl} className="brw" aria-label={tr("Browser")}
        onFocus={(e) => setFocus(e.target === keysRef.current ? 'keys' : (e.target instanceof HTMLInputElement && e.target.type === 'text') || e.target instanceof HTMLTextAreaElement ? 'url' : null)}
        onBlur={() => setFocus(null)}
      >
        <div className="brw-bar">
          {running && (
            <>
              <button type="button" className="brw-nav" aria-label={tr("Back")} title={tr("Back")} disabled={!live || !st?.canBack} onClick={() => send({ type: 'back' })}><ChevLeft /></button>
              <button type="button" className="brw-nav" aria-label={tr("Forward")} title={tr("Forward")} disabled={!live || !st?.canForward} onClick={() => send({ type: 'forward' })}><ChevRight /></button>
              <button type="button" className={`brw-nav${st?.loading ? ' busy' : ''}`} aria-busy={!!st?.loading} aria-label={tr("Reload")} title={tr("Reload")} disabled={!live} onClick={() => send({ type: 'reload' })}><ReloadIcon /></button>
              {live && (
                <div className="brw-tabs" role="tablist" aria-label={tr("Tabs")}>
                  {st!.tabs.map((t) => {
                    const by = t.owner ? roster.find((r) => r.id === t.owner)?.name : null;
                    const who = t.owner ? (by ? tr("Used by {name}", { name: by }) : tr("Used by an agent")) : null;
                    return (
                      <div key={t.id} className={`brw-tab${t.id === st!.active ? ' on' : ''}`} title={who ? `${who} · ${t.url}` : t.url}>
                        <button type="button" role="tab" aria-selected={t.id === st!.active} aria-description={who ?? undefined} onClick={() => send({ type: 'tab-select', id: t.id })}>
                          {who && <i className="brw-own" aria-hidden="true"></i>}
                          <span>{tabLabel(t)}</span>
                        </button>
                        <button type="button" className="brw-x" aria-label={tr("Close {name}", { name: tabLabel(t) })} title={tr("Close tab")} onClick={() => send({ type: 'tab-close', id: t.id })}><XIcon /></button>
                      </div>
                    );
                  })}
                  <button type="button" className="brw-new" aria-label={tr("New tab")} title={tr("New tab")} onClick={() => send({ type: 'tab-new' })}><PlusIcon /></button>
                </div>
              )}
              <form className="brw-url" onSubmit={go}>
                <input
                  ref={urlRef} value={draft ?? (active && !blank(active.url) ? active.url : '')} placeholder={tr("Search or enter address")} aria-label={tr("Address")}
                  spellCheck={false} autoComplete="off" disabled={!live}
                  onChange={(e) => setDraft(e.target.value)}
                  onFocus={(e) => {
                    setDraft(e.currentTarget.value);
                    e.currentTarget.select();
                  }}
                  onBlur={() => setDraft(null)}
                  onKeyDown={(e) => {
                    e.stopPropagation();
                    if (e.key !== 'Escape') return;
                    setDraft(null);
                    e.currentTarget.blur();
                  }}
                />
              </form>
            </>
          )}
          <span className="brw-gap"></span>
          <MoreMenu
            recs={recs?.length ?? 0} running={running} linked={linked}
            onRecordings={() => setLibrary(true)} onPower={() => send({ type: running ? 'stop' : 'start' })}
            onSkill={(cmd) => close(() => {
              if (!putCommand(cmd)) useStore.setState({ notice: tr("No composer is open to put the command in"), noticeInfo: false });
            })}
          />
          <button type="button" className="brw-nav" aria-label={tr("Close")} title={tr("Close")} onClick={() => close()}><XIcon /></button>
        </div>
        {setup && st?.claude && <ClaudeSetup c={st.claude} step={setup} live={live} windowOpen={st.setupWindow} windowError={st.setupError} send={send} onDismiss={() => showSetup(false)} />}
        <div ref={stageRef} className={`brw-stage${focus === 'keys' ? ' typing' : ''}${blankTab ? ' blank' : ''}${locked && framed && !blankTab ? ' driving' : ''}`}>
          <canvas
            ref={canvasRef} className={live && framed && !blankTab ? 'on' : ''}
            onPointerDown={onPointerDown} onPointerUp={onPointerUp} onPointerMove={onPointerMove}
            onMouseDown={(e) => e.preventDefault()} onContextMenu={(e) => e.preventDefault()}
          />
          <div ref={cursorRef} className="brw-cursor" data-shape="arrow" aria-hidden="true">
            <i />
            <svg className="arrow" width="14" height="20" viewBox="0 0 14 20"><path d="M1 1v14.6l3.7-3.5 2.5 5.8 2.6-1.1-2.5-5.7h5.2z" /></svg>
            <svg className="hand" width="20" height="20" viewBox="0 0 24 24">
              <path d="M8.5 13.4V4a1.5 1.5 0 0 1 3 0v6a1.4 1.4 0 0 1 2.8 0v.6a1.4 1.4 0 0 1 2.8 0v.8a1.3 1.3 0 0 1 2.6 0V16c0 3.1-2.1 5.2-5.2 5.2h-2.3c-1.8 0-3-.7-4-2.1l-3.1-4c-.6-.8-.4-1.8.4-2.3.8-.5 1.7-.3 2.3.4z" />
              <path className="seam" d="M11.5 10.4v2.4M14.3 11v1.8M17.1 11.8v1.2" />
            </svg>
            <svg className="text" width="20" height="20" viewBox="0 0 24 24"><path d="M8.8 4c1.8 0 3.2.6 3.2 2.2v11.6c0 1.6 1.4 2.2 3.2 2.2M15.2 4c-1.8 0-3.2.6-3.2 2.2M8.8 20c1.8 0 3.2-.6 3.2-2.2" /><path d="M8.8 4c1.8 0 3.2.6 3.2 2.2v11.6c0 1.6 1.4 2.2 3.2 2.2M15.2 4c-1.8 0-3.2.6-3.2 2.2M8.8 20c1.8 0 3.2-.6 3.2-2.2" /></svg>
            <b />
          </div>
          {/* Over the page while picking, so clicks pick instead of reaching it; the wheel still scrolls the page. */}
          {picking && <div className="brw-pick" aria-hidden="true" onPointerDown={onPickDown} onPointerMove={onPickMove} onContextMenu={(e) => e.preventDefault()} />}
          {area && (
            <div className="brw-pick" aria-hidden="true" onPointerDown={onAreaDown} onPointerMove={onAreaMove} onPointerUp={onAreaUp} onPointerCancel={onAreaUp} onContextMenu={(e) => e.preventDefault()}>
              <i ref={boxDrawRef} className="brw-area-box"></i>
            </div>
          )}
          {locked && framed && !blankTab && (
            <div className="brw-drive" role="status">
              <i aria-hidden="true"></i>
              <span>{tr("Claude is using this tab")}</span>
              <button type="button" className="brw-take" title={tr("Use the page yourself while Claude works")} onClick={() => setTook(true)}>{tr("Take over")}</button>
            </div>
          )}
          {showDock && (
            <div className={`brw-dock${captures.length ? ' has' : ''}`}>
              {marks}
              <div className="brw-dock-tools">
                <button
                  type="button" className={`brw-mark${picking ? ' on' : ''}`} aria-pressed={picking} aria-label={tr("Pick elements")} title={markTitle}
                  disabled={!picking && !canPick} onClick={togglePick}
                >
                  <MarkIcon /><span>{tr("Mark")}</span>
                </button>
                <button
                  type="button" className={`brw-mark${area ? ' on' : ''}`} aria-pressed={area} title={trayFull ? TRAY_FULL : tr("Capture an area of the page")}
                  disabled={!area && !canPick} onClick={toggleArea}
                >
                  <AreaIcon /><span>{tr("Area")}</span>
                </button>
                <button
                  type="button" className="brw-nav" aria-label={tr("Screenshot the page")} title={trayFull ? TRAY_FULL : tr("Capture the whole page")} disabled={!live || capturing || trayFull}
                  onClick={() => {
                    endPick();
                    endArea();
                    setFeedbackStatus('');
                    setCapturing(true);
                    send({ type: 'feedback', action: 'screenshot' });
                  }}
                >
                  <CameraIcon />
                </button>
                {rec ? (
                  <button
                    type="button" className={`brw-rec${rec.saving ? ' saving' : ''}`} disabled={rec.saving}
                    aria-label={tr(rec.saving ? "Saving the recording" : "Stop recording")} title={rec.saving ? tr("Saving the recording…") : rec.title ? tr("Stop recording · {title}", { title: rec.title }) : tr("Stop recording")}
                    onClick={() => send({ type: 'record', on: false })}
                  >
                    <i aria-hidden="true"></i>{rec.saving ? tr("Saving…") : <Elapsed since={rec.since} />}
                  </button>
                ) : (
                  <button type="button" className="brw-nav" aria-label={tr("Record a video of this tab")} title={st?.recWhy ?? tr("Record a video of this tab")} disabled={!live} onClick={() => send({ type: 'record', on: true })}>
                    <RecIcon />
                  </button>
                )}
                {status2.text && (
                  <span className={`brw-dock-status ${status2.kind}`} role="status" title={status2.text}>
                    {status2.kind === 'agent' && <i aria-hidden="true"></i>}
                    <span>{status2.text}</span>
                  </span>
                )}
                {status2.kind === 'saved' && justSaved && (
                  <button type="button" className="brw-lib-btn brw-dock-act" onClick={() => setPlaying(justSaved)}>{tr("Open##verb")}</button>
                )}
                {status2.kind === 'bad' && (
                  <button
                    type="button" className="brw-x" aria-label={tr("Dismiss")} title={tr("Dismiss")}
                    onClick={() => (feedbackStatus ? setFeedbackStatus('') : setDismissed(recError ?? ''))}
                  ><XIcon /></button>
                )}
              </div>
            </div>
          )}
          <textarea
            ref={keysRef} className="brw-keys" aria-label={tr("Type into the page")} tabIndex={-1} autoCapitalize="off" autoCorrect="off" spellCheck={false}
            onKeyDown={(e) => onKey(e, 'down')} onKeyUp={(e) => onKey(e, 'up')}
            onPaste={(e) => {
              e.preventDefault();
              e.stopPropagation();
              const text = e.clipboardData.getData('text/plain');
              if (locked) return;
              if (text.length > BROWSER_TEXT_MAX) {
                useStore.setState({ notice: tr("That text is too long to paste into the browser ({n} characters; the limit is {limit}).", { n: text.length.toLocaleString(locale), limit: BROWSER_TEXT_MAX.toLocaleString(locale) }), noticeInfo: false });
                return;
              }
              if (text) send({ type: 'text', text });
            }}
            onCompositionEnd={(e) => {
              if (e.data && !locked) send({ type: 'text', text: e.data });
              e.currentTarget.value = '';
            }}
            onInput={(e) => {
              if (!(e.nativeEvent as InputEvent).isComposing) e.currentTarget.value = '';
            }}
          />
          {library && (
            <Library
              list={recs} deleting={deleting} clearing={clearing} onPlay={setPlaying} onDelete={(r) => deleteRec(r.path)}
              onClear={() => {
                send({ type: 'record-clear' });
                setClearing(true);
              }}
              onClose={() => setLibrary(false)}
            />
          )}
          {playing && (
            <div className="brw-play" role="dialog" aria-label={tr("Recording")}>
              <div className="brw-play-bar">
                <b title={playing.title ?? undefined}>{playing.title || tr("Recording")}</b>
                <button
                  type="button" className="brw-link" title={tr("Delete this recording from disk")}
                  onClick={() => {
                    deleteRec(playing.path);
                    setPlaying(null);
                  }}
                >{tr("Delete")}</button>
                <button type="button" className="brw-x" aria-label={tr("Close the recording")} title={tr("Close (esc)")} onClick={() => setPlaying(null)}><XIcon /></button>
              </div>
              <Suspense fallback={<p className="brw-frames-note">{tr("Loading frames…")}</p>}>
                <Frames key={playing.path} video={playing} picked={captures} full={trayFull} onAdd={addCapture} onRemove={removeCapture} />
              </Suspense>
              {marks && <div className="brw-dock has static">{marks}</div>}
            </div>
          )}
          {!(live && (framed || blankTab)) && (
            <div className="brw-state" role="status">
              {desk ? (
                <>
                  <b>{tr("Finish setup in the Chrome window, then close it")}</b>
                  <p>{tr("The browser comes back here once that window is closed.")}</p>
                  <button type="button" className="brw-link" onClick={() => send({ type: 'setup-window', open: false })}>{tr("Close the window")}</button>
                </>
              ) : shown === 'error' ? (
                <>
                  <b>{tr("The browser could not start")}</b>
                  {st?.error && <p>{st.error}</p>}
                  <button type="button" className="set-btn" onClick={start}>{tr("Try again")}</button>
                </>
              ) : shown === 'stopped' ? (
                <>
                  <b>{tr("The browser is stopped")}</b>
                  <button type="button" className="set-btn" onClick={start}>{tr("Start##verb")}</button>
                </>
              ) : (
                <>
                  <Led size="sm" pattern="calm" />
                  <span>{tr(shown === 'link' ? "Connecting…" : shown === 'starting' ? "Starting the browser…" : "Loading…")}</span>
                </>
              )}
            </div>
          )}
          {editItem && (
            <Suspense fallback={null}>
              <Editor
                key={editItem.id} item={editItem} n={captures.indexOf(editItem) + 1}
                onChange={(marks) => {
                  setCaptures((v) => v.map((c) => (c.id === editItem.id ? { ...c, marks } : c)));
                }}
                onClose={() => setEditing(null)}
                onRemove={() => {
                  removeCapture(editItem.id);
                  setEditing(null);
                }}
              />
            </Suspense>
          )}
        </div>
      </section>
      <div className="scrim on" aria-hidden="true" onClick={() => close()} />
    </>
  );
}
