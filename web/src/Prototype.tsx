import { tr, trx } from './i18n.ts';
import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent } from 'react';
import { createPortal } from 'react-dom';
import { PROTO_COMMENT_LEN, PROTO_COMMENTS_MAX, ROUND_CANCELLED, type ProtoAnswer, type ProtoComment, type RichDetail } from '../../server/protocol.ts';
import { pickChoiceLocal, useSession, type RichItem } from './store.ts';
import { send } from './socket.ts';
import { watchNear } from './near.ts';
import { compose, followsTheme, pageTheme, useFit, useStartTheme } from './frameDoc.ts';
import { fenced, SendTextBtn } from './SendToChat.tsx';
import { FxBtn, useFull, type Stage } from './Focus.tsx';
import { pauseOffscreen } from './perf.ts';
import { Pending } from './bits.tsx';
import { useBuildNotice } from './announce.ts';
import { OpenTabBtn } from './OpenInBrowser.tsx';
import { CopyImageBtn } from './CopyImage.tsx';
import { sign } from './LocalImage.tsx';

type Detail = Extract<RichDetail, { kind: 'prototype' }>;
type Values = Record<string, unknown>;
// A comment with the page it sits on (the variant's index, 0 for a single page).
type Pin = ProtoComment & { page: number };

// Runs in the page before its own scripts: reads named controls, keeps window.proto.set values, and answers the card.
// Every change is also reported as a draft, so a remounted card can restore what the user had set.
// A srcdoc page resolves links against the app's URL, so links and form submits are kept from navigating the frame away.
// Pick mode outlines the element under the pointer and reports the clicked one; pins are numbered badges over their elements.
const BRIDGE = `<script>(()=>{
const own={},SKIP=/^(button|submit|reset|image|file)$/,UI='data-proto-ui';let timer=0,picking=false,hl=null,pins=[],raf=0;
const each=(f)=>{for(const el of document.querySelectorAll('input[name],select[name],textarea[name]')){const t=(el.type||'').toLowerCase();if(!SKIP.test(t))f(el,t)}};
const read=()=>{const out={};each((el,t)=>{const k=el.name;
if(t==='radio'){if(el.checked)out[k]=el.value;else if(!(k in out))out[k]=null}
else if(t==='checkbox')out[k]=el.checked;
else if(t==='range'||t==='number')out[k]=Number.isFinite(el.valueAsNumber)?el.valueAsNumber:null;
else out[k]=el.value});return Object.assign(out,own)};
const post=(op,values)=>parent.postMessage({proto:1,op,values:values||read()},'*');
const soon=()=>{clearTimeout(timer);timer=setTimeout(()=>post('draft'),200)};
window.proto={set(k,v){try{own[String(k)]=v===undefined?null:JSON.parse(JSON.stringify(v))}catch{return}soon()},get:(k)=>own[String(k)]};
addEventListener('input',soon,true);addEventListener('change',soon,true);
const mine=(el)=>!el||!el.closest||!!el.closest('['+UI+']')||el===document.documentElement||el===document.body;
const box=()=>{if(!hl){hl=document.createElement('div');hl.setAttribute(UI,'');hl.style.cssText='position:fixed;pointer-events:none;z-index:2147483647;border:2px solid #b7841f;border-radius:3px;background:rgba(183,132,31,.1);display:none';document.documentElement.appendChild(hl)}return hl};
const sel=(el)=>{const p=[];let e=el;for(;e&&e.nodeType===1&&e!==document.body;e=e.parentElement){if(e.id){p.unshift('#'+CSS.escape(e.id));break}let s=e.tagName.toLowerCase();const sib=e.parentElement?[...e.parentElement.children].filter((x)=>x.tagName===e.tagName):[e];if(sib.length>1)s+=':nth-of-type('+(sib.indexOf(e)+1)+')';p.unshift(s)}if(e===document.body)p.unshift('body');const s=p.join(' > ');return s.length>4000?s.slice(s.indexOf(' > ',s.length-4000)+3):s};
const desc=(el)=>{const t=el.tagName.toLowerCase(),c=typeof el.className==='string'?el.className.trim().split(/\\s+/)[0]:'';const x=(el.innerText||el.value||el.getAttribute('aria-label')||el.getAttribute('placeholder')||el.getAttribute('alt')||'').replace(/\\s+/g,' ').trim();return ('<'+t+(c?'.'+c:'')+'>'+(x?' "'+(x.length>60?x.slice(0,60)+'…':x)+'"':'')).slice(0,300)};
const pick=(on)=>{picking=on;document.documentElement.style.cursor=on?'crosshair':'';if(!on&&hl)hl.style.display='none'};
addEventListener('mouseover',(e)=>{if(!picking)return;const el=e.target,b=box();if(mine(el)){b.style.display='none';return}const r=el.getBoundingClientRect();b.style.display='block';b.style.left=r.left+'px';b.style.top=r.top+'px';b.style.width=r.width+'px';b.style.height=r.height+'px'},true);
for(const n of ['pointerdown','mousedown','pointerup','mouseup'])addEventListener(n,(e)=>{if(picking){e.preventDefault();e.stopPropagation()}},true);
addEventListener('click',(e)=>{if(!picking)return;e.preventDefault();e.stopPropagation();const el=e.target;if(mine(el))return;pick(false);post('pin',{on:desc(el),selector:sel(el)})},true);
addEventListener('keydown',(e)=>{if(picking&&e.key==='Escape'){e.preventDefault();pick(false);post('unpick',{})}},true);
const draw=()=>{for(const b of document.querySelectorAll('[data-proto-pin]'))b.remove();for(const p of pins){let el=null;try{el=document.querySelector(p.selector)}catch{}if(!el)continue;const r=el.getBoundingClientRect(),b=document.createElement('div');b.setAttribute(UI,'');b.setAttribute('data-proto-pin','');b.textContent=String(p.n);
b.style.cssText='position:fixed;z-index:2147483646;pointer-events:none;min-width:18px;height:18px;padding:0 5px;box-sizing:border-box;border-radius:9px;background:#9b6e16;color:#fff;font:600 11px/18px system-ui,sans-serif;text-align:center;box-shadow:0 0 0 2px #fff;left:'+Math.max(0,r.left-6)+'px;top:'+Math.max(0,r.top-6)+'px';document.documentElement.appendChild(b)}};
const later=()=>{if(!pins.length)return;cancelAnimationFrame(raf);raf=requestAnimationFrame(draw)};
addEventListener('resize',later);addEventListener('scroll',later,true);addEventListener('DOMContentLoaded',()=>new ResizeObserver(later).observe(document.body));
addEventListener('click',(e)=>{const a=e.target.closest&&e.target.closest('a[href]');if(!a||e.defaultPrevented)return;e.preventDefault();const h=a.getAttribute('href')||'';const t=h.startsWith('#')&&h.length>1&&document.getElementById(decodeURIComponent(h.slice(1)));if(t)t.scrollIntoView()});
addEventListener('submit',(e)=>e.preventDefault());
parent.postMessage({proto:1,op:'hello',values:{}},'*');
addEventListener('message',(e)=>{const d=e.data;if(e.source!==parent||!d||d.proto!==1)return;
if(d.op==='collect')post('values');
if(d.op==='pick')pick(!!d.on);
if(d.op==='pins'&&Array.isArray(d.pins)){pins=d.pins;draw()}
if(d.op==='restore'&&d.values){const v=d.values,seen=new Set();each((el,t)=>{const k=el.name;if(!(k in v))return;const x=v[k];
if(t==='radio')el.checked=el.value===x;else if(t==='checkbox')el.checked=x===true;else el.value=x==null?'':String(x);
seen.add(k);el.dispatchEvent(new Event('input',{bubbles:true}));el.dispatchEvent(new Event('change',{bubbles:true}))});
for(const k in v)if(!seen.has(k))own[k]=v[k]}});
})()</script>`;
// The browser tab answers no card: window.proto keeps its values in the page, and a form never submits it away.
const TAB_SHIM = `<script>(()=>{const own={};window.proto={set(k,v){own[String(k)]=v},get:(k)=>own[String(k)]};addEventListener('submit',(e)=>e.preventDefault())})()</script>`;

// How long Send waits for the page's answer before falling back to its last draft.
const COLLECT_MS = 1500;
// Unsent values, notes, comments and picks survive a remount or session switch; dropped on send, oldest first past the cap.
type Draft = { values: Values | null; note: string; pins: Pin[]; variant: string | null };
const drafts = new Map<string, Draft>();
const DRAFTS_MAX = 40;
const VALUE_SHOWN = 200;
// Narrower widths the card offers; inline only those under the canvas width, full screen all of them.
const WIDTHS = [{ px: 390, label: tr('Phone'), title: tr('Phone width, 390px') }, { px: 768, label: tr('Tablet'), title: tr('Tablet width, 768px') }];
// Full screen: the card takes the whole stage at 1:1 and the page reflows into it.
const PROTO_STAGE: Stage = { kind: 'prototype', fit: 'fill' };
// Inline, a page wider than the column scales down to this; below it the text gets too small, so it stays 1:1 and scrolls sideways.
const FIT_FLOOR = 0.75;

const CHECK = (
  <svg className="pro-ck" width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M3.5 8.5l3 3 6-7" />
  </svg>
);
const RELOAD = (
  <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M13 8a5 5 0 1 1-1.5-3.5M13 2.5v3h-3" /></svg>
);
const COMMENT = (
  <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round" aria-hidden="true"><path d="M2.5 3.5h11v7h-6l-3 2.5v-2.5h-2z" /></svg>
);

const cancelled = (e: string) => e === ROUND_CANCELLED || /interrupt/i.test(e);
const isObj = (v: unknown): v is Values => !!v && typeof v === 'object' && !Array.isArray(v);
const shown = (v: unknown) => {
  const s = typeof v === 'string' ? v : JSON.stringify(v) ?? 'null';
  return s.length > VALUE_SHOWN ? `${s.slice(0, VALUE_SHOWN)}…` : s;
};
const pageKey = (id: string, page: number, many: boolean) => (many ? `${id}#${page}` : id);

function remember(id: string, patch: Partial<Draft>) {
  const next = { values: null, note: '', pins: [], variant: null, ...drafts.get(id), ...patch };
  drafts.delete(id);
  drafts.set(id, next);
  if (drafts.size > DRAFTS_MAX) drafts.delete(drafts.keys().next().value!);
}

// One window listener for every prototype page; each frame's messages go to its own page, matched by event.source.
type Port = (op: string, values: Values) => void;
const ports = new Map<MessageEventSource, Port>();
function onMessage(e: MessageEvent) {
  const port = e.source ? ports.get(e.source) : undefined;
  const d = e.data as { proto?: unknown; op?: unknown; values?: unknown } | null;
  if (port && d && d.proto === 1 && typeof d.op === 'string' && isObj(d.values)) port(d.op, d.values);
}
function listen(win: Window, port: Port) {
  if (!ports.size) window.addEventListener('message', onMessage);
  ports.set(win, port);
  return () => {
    ports.delete(win);
    if (!ports.size) window.removeEventListener('message', onMessage);
  };
}

// The page's HTML (each variant's), then the pick, values, comments and note.
function protoText(d: Detail, answer: ProtoAnswer | null, label: string) {
  const pages = d.variants?.length ? d.variants.map((v) => `Variant "${v.label}":\n${fenced(v.html, 'html')}`).join('\n\n') : fenced(d.html, 'html');
  const head = `Prototype "${d.title || 'Prototype'}"${d.question ? ` (${d.question})` : ''}:\n${pages}`;
  const picked = answer?.variant ? `\n\nPicked variant: ${answer.variant}` : '';
  const values = answer && Object.keys(answer.values).length ? `\n\n${label}:\n${fenced(JSON.stringify(answer.values, null, 2), 'json')}` : `\n\n${label}: none`;
  const comments = answer?.comments?.length
    ? `\n\nComments:\n${answer.comments.map((c, i) => `${i + 1}. ${c.variant ? `[${c.variant}] ` : ''}${c.on} (${c.selector}): ${c.text}`).join('\n')}`
    : '';
  return `${head}${picked}${values}${comments}${answer?.note ? `\n\nNote: ${answer.note}` : ''}`;
}

function CommentList({ pins, onRemove }: { pins: Pin[]; onRemove?: (i: number) => void }) {
  return (
    <ol className="pro-cms">
      {pins.map((p, i) => (
        <li key={i}>
          <span className="pro-cn" aria-hidden="true">{i + 1}</span>
          <span className="pro-ct">
            {p.variant && <span className="pro-cv">{p.variant}</span>}<span className="mono pro-on">{p.on}</span> {p.text}
          </span>
          {onRemove && (
            <button type="button" className="pro-cx" aria-label={tr('Remove comment {n}', { n: i + 1 })} title={tr('Remove')} onClick={() => onRemove(i)}>×</button>
          )}
        </li>
      ))}
    </ol>
  );
}

// The placeholders note behind a "Draft" chip: a click opens it, and screen readers hear it as the chip's description.
function DraftChip({ text }: { text: string }) {
  const id = useId();
  const btn = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const p = pop.current!;
    const place = (e: Event) => {
      if ((e as ToggleEvent).newState !== 'open') return;
      const r = btn.current!.getBoundingClientRect();
      // 390px is hint-pop's max-width, so the clamp always fits; it opens above the chip in the lower half of the window.
      const below = r.top < innerHeight / 2;
      p.style.left = `${Math.max(12, Math.min(r.left, innerWidth - Math.min(390, innerWidth - 24) - 12))}px`;
      p.style.top = below ? `${r.bottom + 6}px` : '';
      p.style.bottom = below ? '' : `${innerHeight - r.top + 6}px`;
      p.toggleAttribute('data-up', !below);
    };
    p.addEventListener('beforetoggle', place);
    return () => p.removeEventListener('beforetoggle', place);
  }, []);
  return (
    <>
      <button ref={btn} type="button" className="pro-dr" popoverTarget={id} aria-describedby={id}>{tr('Draft')}</button>
      <div ref={pop} id={id} popover="auto" role="note" className="pop hint-pop pro-dpop"><b>{tr('Not final.')}</b> {text}</div>
    </>
  );
}

// What the frozen card lists under the frame: the pick, each value sent, the comments, the note, or why nothing was.
function Sent({ answer, error, fresh, pins }: { answer: ProtoAnswer | null; error: string | null; fresh: boolean; pins: Pin[] }) {
  if (error) return <div className="pro-sent"><span className={cancelled(error) ? 'pro-none' : 'pro-err'}>{cancelled(error) ? tr('Prototype cancelled') : error}</span></div>;
  const keys = answer ? Object.keys(answer.values) : [];
  if (!answer || (!keys.length && !answer.note && !answer.variant && !pins.length)) return <div className={`pro-sent${fresh ? ' in' : ''}`}><span className="pro-none">{tr('Closed to reply in chat')}</span></div>;
  return (
    <div className={`pro-sent${fresh ? ' in' : ''}`}>
      {answer.variant && <div className="pro-kv">{trx('Picked {variant}', { variant: <b>{answer.variant}</b> })}</div>}
      {keys.map((k) => (
        <div key={k} className="pro-kv">
          <span className="mono">{k}</span> <span className="pro-to" aria-hidden="true">→</span> <b className="mono">{shown(answer.values[k])}</b>
        </div>
      ))}
      {answer.dropped?.length ? <div className="pro-none">{tr('Too large to send: {values}', { values: answer.dropped.join(', ') })}</div> : null}
      {pins.length ? <CommentList pins={pins} /> : null}
      {answer.note && <div className="pro-note">{answer.note}</div>}
    </div>
  );
}

type PageApi = { collect: () => Promise<Values | null> };

// One live page of the card: its frame, bridge port, restore after a reload, and the badges of its comments.
function ProtoPage({ html, title, themed, frozen, size, restoreValues, pins, picking, onDraft, onPin, onUnpick, onApi }: {
  html: string; title: string; themed: boolean; frozen: boolean; size: CSSProperties | null; restoreValues: () => Values | null; pins: { n: number; selector: string }[]; picking: boolean;
  onDraft: (values: Values) => void; onPin: (on: string, selector: string) => void; onUnpick: () => void; onApi: (api: PageApi | null) => void;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  const theme = useStartTheme(themed);
  const want = useRef<((v: Values) => void) | null>(null);
  // gen remounts the frame; lost: it kept leaving its own page, so the card stops reloading it and says so.
  const [gen, setGen] = useState(0);
  const [lost, setLost] = useState(false);
  const hello = useRef(false);
  const latest = useRef({ onDraft, onPin, onUnpick, onApi, pins, picking });
  useEffect(() => {
    latest.current = { onDraft, onPin, onUnpick, onApi, pins, picking };
  });

  // A layout effect, so the listener is up before the new page's bridge says hello.
  useLayoutEffect(() => {
    const win = frame.current?.contentWindow;
    if (!win) return;
    return listen(win, (op, values) => {
      if (op === 'hello') hello.current = true;
      else if (op === 'values') want.current?.(values);
      else if (op === 'draft' && !frozen) latest.current.onDraft(values);
      else if (op === 'pin' && typeof values.on === 'string' && typeof values.selector === 'string') latest.current.onPin(values.on, values.selector);
      else if (op === 'unpick') latest.current.onUnpick();
    });
  }, [frozen, gen, lost]);

  const say = (msg: Values) => frame.current?.contentWindow?.postMessage({ proto: 1, ...msg }, '*');
  // Keyed by content: the card rebuilds the list on every render.
  const pinsKey = JSON.stringify(pins);
  useEffect(() => say({ op: 'pins', pins: JSON.parse(pinsKey) }), [pinsKey]);
  useEffect(() => say({ op: 'pick', on: picking }), [picking]);

  useEffect(() => {
    latest.current.onApi({
      collect: () =>
        new Promise<Values | null>((resolve) => {
          const win = frame.current?.contentWindow;
          if (!win) return resolve(null);
          const timer = setTimeout(() => {
            want.current = null;
            resolve(null);
          }, COLLECT_MS);
          want.current = (v) => {
            clearTimeout(timer);
            want.current = null;
            resolve(v);
          };
          win.postMessage({ proto: 1, op: 'collect' }, '*');
        }),
    });
    return () => latest.current.onApi(null);
  }, []);

  const reload = () => {
    hello.current = false;
    setLost(false);
    setGen((g) => g + 1);
  };

  // A remounted or reloaded page starts from its defaults; this puts back what the user had set or sent, and the badges.
  // A load with no hello is some other page (the frame navigated away): it gets the prototype back, twice at most.
  const restore = () => {
    if (!hello.current) {
      if (gen < 2) setGen((g) => g + 1);
      else setLost(true);
      return;
    }
    hello.current = false;
    const values = restoreValues();
    if (values && Object.keys(values).length) say({ op: 'restore', values });
    if (latest.current.pins.length) say({ op: 'pins', pins: latest.current.pins });
    if (latest.current.picking) say({ op: 'pick', on: true });
  };

  if (lost) return <div className="vmsg"><span>{tr('The prototype left its page.')}</span> <button type="button" className="opt" onClick={reload}>{tr('Reload it')}</button></div>;
  return (
    <iframe
      key={gen} ref={frame} className="live-vis" sandbox="allow-scripts" title={title} srcDoc={compose(html, title, true, BRIDGE, theme)}
      data-themed={theme ? '' : undefined} onLoad={restore} style={{ ...size, ...(frozen ? {} : { pointerEvents: 'auto' }) }}
    />
  );
}

// ask_prototype: live pages the user tunes, comments on and picks from, then sends; the card freezes and lists what was sent.
export function Prototype({ item }: { item: RichItem }) {
  const d = item.detail as Detail;
  const sessionId = useSession();
  // The viewer's slots while this card is open full screen; its controls render there instead of in the header.
  const full = useFull(item.id);
  const uid = useId();
  const variants = d.variants?.length ? d.variants : null;
  const pages = variants ?? [{ label: '', html: d.html }];
  const many = !!variants;
  const r = item.result;
  // A relayed card whose session stopped waiting is frozen too, here and in the full-screen controls.
  const frozen = !!r || !!item.gone;
  // A page left empty after the input finished (its path is gone) shows an error in its own slot, so the rest still load.
  const ready = !item.partial;
  // A page on the project's own stylesheets keeps its look, so only an unstyled one follows the app's theme.
  // Read once per mount, so a cancel or interrupt result never flips a live card's theme and reloads its frame.
  const [themed] = useState(() => !d.styled && followsTheme(r));

  const [vw, setVw] = useState<number | null>(null);
  const widths = full ? WIDTHS : WIDTHS.filter((w) => w.px < d.width);
  // A width picked full screen that the inline card does not offer falls back to Fit there.
  const narrow = widths.some((w) => w.px === vw) ? vw : null;
  const pageW = narrow ?? d.width;
  const [ref, fitK] = useFit(pageW);
  const pan = !full && fitK < FIT_FLOOR;
  const k = full || pan ? 1 : fitK;
  // Each mounted page's collect, by page index; read only in handlers.
  const apis = useRef(new Map<number, PageApi>());

  const saved = drafts.get(item.id);
  const [note, setNote] = useState(() => saved?.note ?? '');
  const [pins, setPins] = useState<Pin[]>(() => saved?.pins ?? []);
  const [variant, setVariant] = useState<string | null>(() => saved?.variant ?? null);
  // The variant on show starts on the pick, so a remounted card opens where the user left it.
  const [tab, setTab] = useState(() => Math.max(0, pages.findIndex((p) => p.label === (r?.proto?.variant ?? saved?.variant))));
  // A first visit starts the page; its own replay count lets the other pages keep their state.
  const [ticks, setTicks] = useState<Record<number, number>>(() => ({ [tab]: 0 }));
  const [picking, setPicking] = useState(false);
  const [pending, setPending] = useState<{ page: number; on: string; selector: string } | null>(null);
  const [pendingText, setPendingText] = useState('');
  const [busy, setBusy] = useState(false);
  const [fresh, setFresh] = useState(false);
  const [near, setNear] = useState(false);

  // A frozen card shows what was sent: its pick and its comments, placed on the page they were made on.
  const sentPins: Pin[] = r?.proto?.comments?.map((c) => ({ ...c, page: Math.max(0, pages.findIndex((p) => p.label === c.variant)) })) ?? [];
  const shownPins = frozen ? sentPins : pins;
  const shownVariant = frozen ? (r?.proto?.variant ?? null) : variant;

  // Each iframe is a document of its own: load them only near the viewport, then keep them.
  useEffect(() => {
    if (!ready || near) return;
    return watchNear(ref.current!, () => setNear(true));
  }, [ready, near, ref]);
  useBuildNotice(item.id, item.partial);

  const setPinsSaved = (next: Pin[]) => {
    setPins(next);
    remember(item.id, { pins: next });
  };
  // The pins plus the comment still being typed, so Send never drops it.
  const withPending = (): Pin[] => {
    const text = pendingText.trim();
    return pending && text ? [...pins, { ...pending, text, ...(many ? { variant: pages[pending.page].label } : {}) }].slice(0, PROTO_COMMENTS_MAX) : pins;
  };
  const addPending = () => {
    if (!pending || !pendingText.trim()) return;
    setPinsSaved(withPending());
    setPending(null);
    setPendingText('');
  };
  const pickVariant = (label: string) => {
    const next = variant === label ? null : label;
    setVariant(next);
    remember(item.id, { variant: next });
  };

  // A variant's values come back as "label.key"; a page restores only its own. The longest label wins, so "v1" never takes "v1.2.speed".
  const sentValues = (page: number): Values | null => {
    const all = r?.proto?.values;
    if (!all) return null;
    if (!many) return all;
    const owner = (key: string) => pages.reduce((best, p, i) => (key.startsWith(`${p.label}.`) && (best < 0 || p.label.length > pages[best].label.length) ? i : best), -1);
    const pre = pages[page].label.length + 1;
    return Object.fromEntries(Object.entries(all).filter(([key]) => owner(key) === page).map(([key, v]) => [key.slice(pre), v]));
  };

  const collectAll = async (): Promise<Values> => {
    const got = await Promise.all(pages.map((_, i) => apis.current.get(i)?.collect() ?? Promise.resolve(null)));
    const out: Values = {};
    got.forEach((v, i) => {
      const values = v ?? drafts.get(pageKey(item.id, i, many))?.values ?? {};
      for (const [key, x] of Object.entries(values)) out[many ? `${pages[i].label}.${key}` : key] = x;
    });
    return out;
  };

  // Empty values, note, pick and comments tell the model to stop and wait for a chat message.
  const submit = async (skip = false) => {
    if (item.partial || !sessionId || busy || frozen) return;
    let values: Values = {};
    if (!skip) {
      setBusy(true);
      values = await collectAll();
      setBusy(false);
    }
    const text = skip ? '' : note.trim();
    const comments: ProtoComment[] = skip ? [] : withPending().map(({ page: _, ...c }) => c);
    const picked = skip ? null : variant;
    if (!send({ type: 'proto-answer', sessionId, id: item.id, values, note: text, variant: picked, comments })) return;
    pages.forEach((_, i) => drafts.delete(pageKey(item.id, i, many)));
    drafts.delete(item.id);
    setPicking(false);
    setPending(null);
    setFresh(true);
    pickChoiceLocal(sessionId, item.id, { values, note: text, ...(picked ? { variant: picked } : {}), ...(comments.length ? { comments } : {}) });
  };
  const onKey = (e: KeyboardEvent) => {
    // Keeps Enter here from also answering a permission or sending the composer.
    e.stopPropagation();
    if (e.key !== 'Enter') return;
    e.preventDefault();
    if (e.ctrlKey || e.metaKey) void submit();
  };
  const onPendingKey = (e: KeyboardEvent) => {
    e.stopPropagation();
    if (e.key === 'Enter') (e.preventDefault(), addPending());
    if (e.key === 'Escape') (e.preventDefault(), setPending(null));
  };

  // Attaches the page and its values to the composer only; the tool call stays open.
  const toChat = async () => {
    if (r) return protoText(d, r.proto ? { ...r.proto } : null, 'Sent values');
    const values = near ? await collectAll() : null;
    const comments = pins.map(({ page: _, ...c }) => c);
    return protoText(d, { values: values ?? {}, note: note.trim(), ...(variant ? { variant } : {}), ...(comments.length ? { comments } : {}) }, 'Current values');
  };

  const live = ready && near;
  const title = d.title || tr('Prototype');
  // While the input streams its size is unknown, so a short card names the step; ref stays on it for useFit's column.
  if (item.partial) {
    return (
      <div className="frame pro" data-id={item.id} ref={ref}>
        <div className="fh">
          <span className="tool mono">prototype</span><span className="n">{title}</span>
          {!!d.wrote && <span className="end ig-t">{d.wrote} KB</span>}
        </div>
        {r?.error ? <div className="vmsg bad">{r.error}</div> : <div className="vmsg"><Pending text={tr('Writing the page…')} /></div>}
      </div>
    );
  }
  const cur = Math.min(tab, pages.length - 1);
  const shown = pages[cur];
  const png = r?.pagePngs?.find(({ id }) => id === shown.label)?.png ?? (!r?.pagePngs && !many ? r?.png : undefined);
  const tabTitle = many ? `${title} · ${shown.label}` : title;
  const qid = `${uid}q`;
  // Inline the box takes the scaled page, or the column with a sideways scroll past the floor; full screen CSS fills the stage.
  const boxStyle: CSSProperties | undefined = full ? (narrow ? { width: narrow } : undefined)
    // A missing page shows a one-line error, not an empty canvas-sized box.
    : live && !shown.html ? { width: pageW * k }
    : pan ? { width: pageW, minHeight: d.height } : { width: pageW * k, height: d.height * k };
  // The page keeps its own width when scaled or panned, so it lays out as designed.
  const size: CSSProperties | null = full || (k === 1 && !pan) ? null
    : { width: pageW, height: d.height, flex: 'none', ...(k < 1 ? { transform: `scale(${k})`, transformOrigin: '0 0' } : {}) };

  const showTab = (i: number) => {
    setTab(i);
    setTicks((t) => (t[i] === undefined ? { ...t, [i]: 0 } : t));
  };
  const onTabKey = (e: KeyboardEvent<HTMLElement>) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const n = pages.length;
    const num = /^[1-9]$/.test(e.key) ? Number(e.key) - 1 : -1;
    const next = e.key === 'ArrowRight' ? (cur + 1) % n : e.key === 'ArrowLeft' ? (cur + n - 1) % n : e.key === 'Home' ? 0 : e.key === 'End' ? n - 1 : num < n ? num : -1;
    if (next < 0) return;
    e.preventDefault();
    showTab(next);
    e.currentTarget.querySelectorAll<HTMLElement>('[role=tab]')[next]?.focus();
  };

  // The controls below render in one place at a time, the header or the viewer's slots, so their ids stay unique.
  const tabs = many && live && (
    <span className="pro-tg">
      <span className="pro-tabs" role="tablist" aria-label={tr('Variants')} onKeyDown={onTabKey}>
        {pages.map((p, i) => {
          const picked = shownVariant === p.label;
          return (
            <button
              key={i} id={`${uid}t${i}`} type="button" role="tab" className="pro-tab" aria-selected={i === cur} aria-controls={`${uid}p${i}`}
              tabIndex={i === cur ? 0 : -1} title={p.label} onClick={() => showTab(i)}
            >
              {picked && CHECK}<span className="pro-tl">{p.label}</span>{picked && <span className="sr">{tr(', picked')}</span>}
            </button>
          );
        })}
      </span>
      {!frozen && (
        <button type="button" className="pro-pk" aria-pressed={shownVariant === shown.label} onClick={() => pickVariant(shown.label)}>
          {shownVariant === shown.label ? <>{CHECK}{tr('Picked')}</> : tr('Pick')}<span className="sr"> {shown.label}</span>
        </button>
      )}
    </span>
  );
  const widthCtl = live && widths.length > 0 && (
    <span className="pro-ws" role="group" aria-label={tr('Page width')}>
      {[...widths, { px: 0, label: tr('Fit'), title: tr(full ? 'Full width' : 'Canvas width') }].map((w) => (
        <button key={w.px} type="button" className="pro-w" aria-pressed={(narrow ?? 0) === w.px} title={w.title} onClick={() => setVw(w.px || null)}>{w.label}</button>
      ))}
    </span>
  );
  const acts = (cls: string) => (
    <>
      {png && <CopyImageBtn key={png} src={() => sign(png)} className={cls} />}
      {live && !frozen && (
        <button
          type="button" className={`${cls} pro-cm`} aria-pressed={picking} aria-label={tr('Comment on a part of the prototype')}
          title={pins.length >= PROTO_COMMENTS_MAX ? tr('{n} comments max', { n: PROTO_COMMENTS_MAX }) : tr('Comment on a part of the prototype')}
          disabled={!picking && pins.length >= PROTO_COMMENTS_MAX}
          onClick={() => (setPending(null), setPicking((p) => !p))}
        >
          {COMMENT}
        </button>
      )}
      {live && <button type="button" className={cls} title={tr(many ? 'Replay this variant, keeping the values set' : 'Reload, keeping the values set')} aria-label={tr(many ? 'Replay this variant' : 'Reload the prototype')} onClick={() => setTicks((t) => ({ ...t, [cur]: (t[cur] ?? 0) + 1 }))}>{RELOAD}</button>}
      {ready && <SendTextBtn icon className={cls} text={toChat} what={tr('the prototype and its values')} />}
      {ready && !!shown.html && <OpenTabBtn className={cls} page={() => ({ html: compose(shown.html, tabTitle, true, TAB_SHIM, themed ? pageTheme() : null), title: tabTitle })} />}
    </>
  );
  // The question sits over the note and Send, where the user acts; it wraps instead of truncating.
  const question = d.question ? <p className="pro-q" id={qid}>{d.question}</p> : null;
  const form = (cls: string) => (
    <form className={cls} onSubmit={(e) => (e.preventDefault(), void submit())} onKeyDown={onKey}>
      {question}
      <input
        className="aqo pro-nt" aria-label={tr('Note')} aria-describedby={question ? qid : undefined} placeholder={tr('Note (optional)')} value={note}
        onChange={(e) => (setNote(e.target.value), remember(item.id, { note: e.target.value }))}
      />
      <span className="rnd-acts">
        <button type="button" className="opt" disabled={item.partial || busy} onClick={() => void submit(true)}>{tr('Reply in chat')}</button>
        <button className="go2" type="submit" disabled={item.partial || busy || !near} data-robot-react="happy">{tr('Send')}<kbd aria-hidden="true">Ctrl ↵</kbd></button>
      </span>
    </form>
  );

  return (
    <div className={`frame pro${frozen ? ' done' : ''}`} data-id={item.id} data-fx-real="" ref={ref}>
      <div className="fh pro-h">
        <span className="pro-hl">
          <span className="tool mono">prototype</span>
          <span className="n">{title}</span>
          {!full && d.placeholders && <DraftChip text={d.placeholders} />}
          {!full && tabs}
        </span>
        {/* FxBtn stays mounted while full screen, so focus can return to it on close. */}
        <span className="fh-acts pro-ha">
          {!full && widthCtl}
          {!full && acts('fh-ic')}
          {live && <FxBtn label={title} stage={PROTO_STAGE} />}
        </span>
      </div>
      {full && d.placeholders && createPortal(<DraftChip text={d.placeholders} />, full.extra)}
      {full && createPortal(<>{tabs}{widthCtl}</>, full.tools)}
      {full && createPortal(acts('fv-ic'), full.acts)}
      {full && (frozen ? question && createPortal(<div className="pro-ff">{question}</div>, full.foot) : createPortal(form('pro-ff'), full.foot))}
      {picking && (
        <div className="pro-hint">
          <span>{tr('Click a part of the prototype to comment on it.')}</span>
          <button type="button" className="opt" onClick={() => setPicking(false)}>{tr('Cancel')}</button>
        </div>
      )}
      <div className={`vbox pro-box${many ? ' many' : ''}${pan ? ' pan' : k < 1 ? ' zoom' : ''}`} style={boxStyle} inert={frozen && !pan}>
        {!live ? (
          <div className="vmsg"><span className="think" ref={pauseOffscreen}>{tr('Loading…')}</span></div>
        ) : (
          pages.map((p, i) => {
            const page = !p.html ? <div key={i} className="vmsg bad">{tr("The page's file is missing.")}</div> : (!many || i === cur || ticks[i] !== undefined) && (
              <ProtoPage
                key={`${i}:${ticks[i] ?? 0}`} html={p.html} title={p.label || title} themed={themed} frozen={frozen} size={size}
                onApi={(api) => (api ? apis.current.set(i, api) : apis.current.delete(i))}
                restoreValues={() => (frozen ? sentValues(i) : (drafts.get(pageKey(item.id, i, many))?.values ?? null))}
                pins={shownPins.flatMap((c, n) => (c.page === i ? [{ n: n + 1, selector: c.selector }] : []))}
                picking={picking}
                onDraft={(values) => remember(pageKey(item.id, i, many), { values })}
                onPin={(on, selector) => (setPicking(false), setPendingText(''), setPending({ page: i, on, selector }))}
                onUnpick={() => setPicking(false)}
              />
            );
            if (!many) return page;
            // First show plays the entrance; keeping visited frames mounted preserves their in-page state.
            return (
              <div key={i} id={`${uid}p${i}`} role="tabpanel" aria-labelledby={`${uid}t${i}`} className={`pro-v${i === cur ? ' cur' : ''}`} inert={i !== cur}>
                {page}
              </div>
            );
          })
        )}
      </div>
      {pending && !frozen && (
        <div className="pro-pend" onKeyDown={onPendingKey}>
          <span className="pro-pon">{trx('Comment on {target}', { target: <>{many && <span className="pro-cv">{pages[pending.page].label}</span>}<span className="mono pro-on">{pending.on}</span></> })}</span>
          <input className="aqo pro-nt" aria-label={tr('Comment')} placeholder={tr('What should change here?')} value={pendingText} maxLength={PROTO_COMMENT_LEN.text} autoFocus onChange={(e) => setPendingText(e.target.value)} />
          <span className="rnd-acts">
            <button type="button" className="opt" onClick={() => setPending(null)}>{tr('Cancel')}</button>
            <button type="button" className="go2" disabled={!pendingText.trim()} onClick={addPending}>{tr('Add')}</button>
          </span>
        </div>
      )}
      {frozen ? (
        <>
          {!full && question && <div className="pro-qs">{question}</div>}
          {r && <Sent answer={r.error ? null : (r.proto ?? null)} error={r.error} fresh={fresh} pins={sentPins} />}
        </>
      ) : (
        <>
          {pins.length > 0 && <div className="pro-sent"><CommentList pins={pins} onRemove={(i) => setPinsSaved(pins.filter((_, j) => j !== i))} /></div>}
          {!full && form('cf pro-cf')}
        </>
      )}
    </div>
  );
}
