import { tr, trx, locale } from './i18n.ts';
import { useEffect, useEffectEvent, useId, useRef, useState, type CSSProperties, type RefObject } from 'react';
import type { PracticeClosing, PracticeItemView, PracticeView } from '../../server/protocol.ts';
import { leavePractice, PRACTICE_MARKS as MARKS, useStore } from './store.ts';
import { send } from './socket.ts';
import { reduceMotion } from './bits.tsx';
import { compose, useFit, useStartTheme } from './frameDoc.ts';
import { useLayoutVars } from './layoutVars.ts';

// Practice mode (notes/tutor/practice-mode-decision.md): takes over the conversation column while a block runs.
// The server grades and owns the queue; this view renders its snapshot and sends clicks.

// Miss: the option settles first, then the hint and the figure cue, same delay every time.
const HINT_DELAY = 340;
const SWAP_OUT = 100;
const LATE_MS = 60_000;
const GAPS = [92, 74, 86, 78];
// The figure box's ratio before any figure arrived (the render_ui default canvas).
const BOX = { w: 960, h: 380 };

type FigOp = { op: 'cue'; cue?: string } | { op: 'play' | 'reset' } | { op: 'step'; k: number };
type Fig = { post: (m: FigOp) => void };
const isLocal = (v: PracticeView) => v.blockId.startsWith('local:');

export default function Practice() {
  const sid = useStore((s) => s.current);
  const view = useStore((s) => (s.current ? s.practice[s.current] : undefined));
  if (!sid || !view) return null;
  return <Mode sid={sid} view={view} />;
}

function Mode({ sid, view }: { sid: string; view: PracticeView }) {
  const root = useRef<HTMLElement>(null);
  const head = useRef<HTMLHeadingElement>(null);
  const [status, setStatus] = useState('');
  const lang = view.lang || undefined;
  const closing = view.phase === 'closing' || view.phase === 'closed';

  // Focus moves in on open and goes back to the control that opened practice, or the composer, on leaving.
  useEffect(() => {
    const back = document.activeElement;
    head.current?.focus({ preventScroll: true });
    return () => {
      const el = back instanceof HTMLElement && back.isConnected && back !== document.body && !back.closest('.pr-mode') ? back : document.querySelector<HTMLElement>('.input textarea');
      el?.focus({ preventScroll: true });
    };
  }, []);

  // Escape never leaves the mode, and never reaches the app's interrupt while practice_wait holds the turn.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || document.querySelector(':popover-open:not([popover=manual])')) return;
      const t = e.target as Element;
      if (t === document.body || root.current?.contains(t)) e.stopPropagation();
    };
    document.addEventListener('keydown', onKey, true);
    return () => document.removeEventListener('keydown', onKey, true);
  }, []);

  // The composer's height (--ch) lands on this root too, so it sits exactly where the conversation does.
  const bind = useLayoutVars(root);
  const leave = () => leavePractice(sid, view.blockId);
  // On the closing screen practice-end is Back to chat: the server answers with a null view.
  const end = () => {
    if (isLocal(view)) return leave();
    if (closing) leave();
    send({ type: 'practice-end', sessionId: sid, blockId: view.blockId });
  };

  const cur = view.dashes.findIndex((d) => d.current);
  return (
    <section className="conv pr-mode" ref={bind} aria-labelledby="pr-title">
      <header className="pr-top">
        <h2 id="pr-title" className="pr-title" tabIndex={-1} ref={head}>{trx("Practice · {topic}", { topic: <span lang={lang}>{view.topic}</span> })}</h2>
        <button type="button" className="pr-end" onClick={end}>{tr(closing ? "Back to chat" : "End practice")}</button>
      </header>
      {!closing && (
        <>
          <div className="pr-dashes" aria-hidden="true">
            {view.dashes.map((d, i) => <span key={i} className={`pr-dash ${d.state}${d.current ? ' cur' : ''}`}></span>)}
          </div>
          {cur >= 0 && <p className="pr-sr">{tr("Question {current} of {total}", { current: cur + 1, total: view.dashes.length })}</p>}
        </>
      )}
      <div className="pr-body">
        <div className="pr-in">
          {closing ? <Closing sid={sid} view={view} closing={view.closing} /> : <Slot sid={sid} view={view} cur={cur} setStatus={setStatus} leave={leave} />}
        </div>
      </div>
      <div className="pr-sr" role="status">{status}</div>
    </section>
  );
}

// The current slot: its question, or the wait line while its item is being written. Swaps fade the old one out first.
function Slot({ sid, view, cur, setStatus, leave }: { sid: string; view: PracticeView; cur: number; setStatus: (s: string) => void; leave: () => void }) {
  const next = view.item;
  const [shown, setShown] = useState(next);
  const [out, setOut] = useState(false);
  // The first slot keeps focus on the title; later ones take it, so a screen reader hears the new question.
  const [opened, setOpened] = useState(false);
  // The wait box keeps the last figure's ratio.
  const [box, setBox] = useState(BOX);
  useEffect(() => {
    if (next) setBox({ w: next.figure.width, h: next.figure.height });
    if (next?.id === shown?.id) {
      if (next !== shown) setShown(next);
      return;
    }
    setOpened(true);
    if (!shown || reduceMotion()) return void setShown(next);
    setOut(true);
    const t = setTimeout(() => (setOut(false), setShown(next)), SWAP_OUT);
    return () => clearTimeout(t);
  }, [next]);
  const item = next && shown && next.id === shown.id ? next : shown;
  const last = cur === view.dashes.length - 1;
  return (
    <div className={`pr-slot${out ? ' out' : ''}`}>
      {item ? (
        <Item key={item.id} sid={sid} view={view} item={item} last={last} take={opened} setStatus={setStatus} />
      ) : (
        <Wait key={`${view.blockId}:${view.step?.n ?? cur + 1}`} view={view} n={view.step?.n ?? cur + 1} box={box} take={opened} leave={leave} />
      )}
    </div>
  );
}

const STAGES = (n: number) => [tr("Writing question {n}", { n }), tr("drawing its figure"), tr("checking the options")];
const clock = (ms: number) => {
  const s = Math.floor(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
};

function Wait({ view, n, box, take, leave }: { view: PracticeView; n: number; box: { w: number; h: number }; take: boolean; leave: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  // The first question waits since the block started; a later one since its slot came up.
  const [since] = useState(() => (n === 1 && view.startedAt > 0 ? Math.min(view.startedAt, Date.now()) : Date.now()));
  const [now, setNow] = useState(since);
  useEffect(() => {
    if (take) ref.current?.focus({ preventScroll: true });
  }, []);
  // No ticking until the wait passes a minute; then a seconds clock and a way back to chat.
  useEffect(() => {
    let iv = 0;
    const t = setTimeout(() => {
      setNow(Date.now());
      iv = window.setInterval(() => setNow(Date.now()), 1000);
    }, Math.max(0, since + LATE_MS - Date.now()));
    return () => (clearTimeout(t), clearInterval(iv));
  }, [since]);
  const stage = view.step?.stage ?? null;
  const late = now - since >= LATE_MS;
  return (
    <div className="pr-wait">
      <div className="pr-fig pr-fwait" style={{ aspectRatio: `${box.w} / ${box.h}`, maxWidth: box.w }} ref={ref} tabIndex={-1}>
        <p className="pr-step">
          {STAGES(n).map((t, i) => (
            <span key={i}>{i > 0 && <span aria-hidden="true"> · </span>}<span className={stage === i ? 'on' : undefined}>{t}</span></span>
          ))}
        </p>
      </div>
      {late && (
        <p className="pr-late">
          <span className="pr-clock">{clock(now - since)}</span>
          <button type="button" className="pr-link" onClick={leave}>{tr("Back to chat")}</button>
        </p>
      )}
    </div>
  );
}

const ownBox = (el: HTMLDivElement) => el;

// The figure: a non-interactive themed frame, driven by {practice: 1, op} messages once it has loaded.
// Its runtime answers {practice: 1, event: 'ready', steps} with the number of state boundaries.
function Figure({ f, api, lang, onReady }: { f: PracticeItemView['figure']; api: RefObject<Fig | null>; lang?: string; onReady: (steps: number) => void }) {
  const [ref, k] = useFit(f.width, ownBox);
  const theme = useStartTheme(true);
  // Built once per item, so a new snapshot never reloads the page mid-animation.
  const [doc] = useState(() => compose(f.html, f.alt, false, '', theme));
  const frame = useRef<HTMLIFrameElement>(null);
  const ready = useRef(false);
  const queue = useRef<FigOp[]>([]);
  useEffect(() => {
    api.current = {
      post: (m) => {
        if (ready.current) frame.current?.contentWindow?.postMessage({ practice: 1, ...m }, '*');
        else queue.current.push(m);
      },
    };
    return () => void (api.current = null);
  }, [api]);
  const ready$ = useEffectEvent((n: number) => onReady(n));
  useEffect(() => {
    const onMsg = (e: MessageEvent) => {
      const d = e.data;
      if (d?.practice !== 1 || d.event !== 'ready' || e.source !== frame.current?.contentWindow) return;
      if (typeof d.steps === 'number' && d.steps >= 2 && d.steps <= 8) ready$(d.steps);
    };
    addEventListener('message', onMsg);
    return () => removeEventListener('message', onMsg);
  }, []);
  const onLoad = () => {
    ready.current = true;
    for (const m of queue.current.splice(0)) frame.current?.contentWindow?.postMessage({ practice: 1, ...m }, '*');
  };
  return (
    <figure className="pr-fig" ref={ref} role="img" aria-label={f.alt} lang={lang}>
      <div className="pr-fbox" style={{ width: f.width * k, height: f.height * k }}>
        <iframe
          ref={frame} className="live-vis" sandbox="allow-scripts" tabIndex={-1} aria-hidden="true" title={f.alt} srcDoc={doc} data-themed=""
          width={f.width} height={f.height} onLoad={onLoad} style={k < 1 ? { transform: `scale(${k})`, transformOrigin: '0 0' } : undefined}
        />
      </div>
    </figure>
  );
}

function Item({ sid, view, item, last, take, setStatus }: { sid: string; view: PracticeView; item: PracticeItemView; last: boolean; take: boolean; setStatus: (s: string) => void }) {
  const uid = useId();
  const lang = view.lang || undefined;
  const fig = useRef<Fig | null>(null);
  const qRef = useRef<HTMLParagraphElement>(null);
  const hintsRef = useRef<HTMLDivElement>(null);
  const nextRef = useRef<HTMLButtonElement>(null);
  const [sentPick, setSentPick] = useState<number | null>(null);
  const [why, setWhy] = useState(item.reason ?? '');
  const [reported, setReported] = useState(false);
  const [k, setK] = useState(0);
  const [steps, setSteps] = useState(2);
  const reduce = reduceMotion();
  const ids = { sessionId: sid, blockId: view.blockId, itemId: item.id };
  const picked = item.picked;
  const miss = !!picked && !picked.right;
  const pending = sentPick !== null && !picked;
  const focusHint = () => (hintsRef.current?.lastElementChild as HTMLElement | null)?.focus({ preventScroll: false });

  const cue = () => fig.current?.post({ op: 'cue', cue: item.cue });
  // Mounted already solved (a reconnect): the figure shows its last state once it says how many it has.
  const [solvedAtMount] = useState(!!picked?.right);
  const onReady = (n: number) => {
    setSteps(n);
    if (solvedAtMount) stepTo(n - 1);
  };
  useEffect(() => {
    if (take) qRef.current?.focus({ preventScroll: true });
    // On mount (or a reconnect) the state is drawn as it is: no delays, no focus moves; only the cue the hints imply.
    if (item.hints.length) cue();
  }, []);

  // seen: the pick whose aftermath is on screen. A pick seen arriving plays it; the state a snapshot mounted with does not.
  const [seen, setSeen] = useState(picked);
  const fresh = !!picked && (seen?.option !== picked.option || seen?.right !== picked.right);
  useEffect(() => {
    if (!picked) {
      setSeen(undefined);
      setSentPick(null);
      return;
    }
    if (!fresh) return;
    if (picked.right) {
      setSeen(picked);
      fig.current?.post({ op: 'play' });
      setStatus(tr("Right. {rule}", { rule: item.rule ?? '' }));
      setK(steps - 1);
      requestAnimationFrame(() => nextRef.current?.focus({ preventScroll: true }));
      return;
    }
    const label = item.options[picked.option] ?? '';
    const t = setTimeout(() => {
      setSeen(picked);
      cue();
      setStatus(tr("Not this one: {label}. It comes back later.", { label }));
      requestAnimationFrame(focusHint);
    }, HINT_DELAY);
    return () => clearTimeout(t);
  }, [picked?.option, picked?.right]);

  // A hint asked for before answering shows at once and takes focus.
  const nHints = useRef(item.hints.length);
  useEffect(() => {
    const grew = item.hints.length > nHints.current;
    nHints.current = item.hints.length;
    if (!grew || picked) return;
    cue();
    requestAnimationFrame(focusHint);
  }, [item.hints.length]);

  const answer = (i: number) => {
    if (picked || pending || item.missed.includes(i)) return;
    if (send({ type: 'practice-answer', ...ids, option: i })) setSentPick(i);
  };
  const next = () => {
    const text = why.trim();
    if (miss && text && text !== item.reason) send({ type: 'practice-reason', ...ids, text });
    send({ type: 'practice-next', sessionId: sid, blockId: view.blockId });
  };
  const replay = () => {
    fig.current?.post({ op: 'reset' });
    fig.current?.post({ op: 'play' });
  };
  const stepTo = (n: number) => {
    setK(n);
    fig.current?.post({ op: 'step', k: n });
  };

  // During the miss delay the newest hint (it came with the snapshot) and the reason field wait.
  const hold = fresh && !picked?.right;
  const hints = hold ? item.hints.slice(0, -1) : item.hints;
  const after = !!picked && !hold;
  const chose = picked ? item.options[picked.option] : '';
  return (
    <div className="pr-item">
      <Figure f={item.figure} api={fig} lang={lang} onReady={onReady} />
      {item.teach && <p className="pr-teach" lang={lang}>{item.teach}</p>}
      <p className="pr-q" id={`${uid}q`} tabIndex={-1} ref={qRef}>
        {item.returning && <span className="pr-again">{tr("Back again")}</span>}
        <span lang={lang}>{item.question}</span>
      </p>
      <div className="pr-opts" role="group" aria-labelledby={`${uid}q`}>
        {item.options.map((o, i) => {
          const state = picked?.option === i ? (picked.right ? 'right' : 'miss') : item.missed.includes(i) ? 'miss' : 'idle';
          const locked = !!picked || pending || state !== 'idle';
          return (
            <button
              key={i} type="button" className="pr-opt" data-state={state} aria-disabled={locked || undefined} aria-busy={sentPick === i && pending ? true : undefined}
              aria-describedby={state === 'idle' ? undefined : `${uid}o${i}`} onClick={() => answer(i)}
            >
              <span className="pr-ol" lang={lang}>{o}</span>
              <span className="pr-tag" aria-hidden="true">
                <span className="pr-tr"><span className="pr-sym">✓</span>{" "}{tr("Right")}</span>
                <span className="pr-tm">{tr("Not this one")}</span>
              </span>
              {state !== 'idle' && <span className="pr-sr" id={`${uid}o${i}`}>{tr(state === 'right' ? "Right" : "Not this one")}</span>}
            </button>
          );
        })}
      </div>
      {hints.length > 0 && (
        <div className="pr-hints" ref={hintsRef}>
          {hints.map((h, i) => <p key={i} className="pr-hint" tabIndex={-1} lang={lang}>{h}</p>)}
        </div>
      )}
      {after && miss && (
        <form className="pr-why" onSubmit={(e) => (e.preventDefault(), next())}>
          <label htmlFor={`${uid}w`}>{trx("Why did you pick {choice}?", { choice: <span lang={lang}>{chose}</span> })}</label>
          <input id={`${uid}w`} lang={lang} value={why} onChange={(e) => setWhy(e.target.value)} autoComplete="off" enterKeyHint="next" />
          <div className="pr-acts"><button type="submit" className="pr-pri">{tr("Next")}</button></div>
        </form>
      )}
      {after && picked?.right && (
        <>
          {item.rule && <p className="pr-rule" lang={lang}>{item.rule}</p>}
          <div className="pr-acts">
            {reduce ? (
              <div className="pr-steps" role="group" aria-label={tr("Figure steps")}>
                {Array.from({ length: steps }, (_, n) => (
                  <button key={n} type="button" className="pr-ghost" aria-pressed={k === n} onClick={() => stepTo(n)}>
                    {steps === 2 ? tr(n ? "After" : "Before") : tr("Step {n}", { n: n + 1 })}
                  </button>
                ))}
              </div>
            ) : (
              <button type="button" className="pr-ghost" onClick={replay}>{tr("Replay##animation")}</button>
            )}
            <button type="button" className="pr-pri" ref={nextRef} onClick={next}>{tr(last ? "Finish" : "Next")}</button>
          </div>
        </>
      )}
      <div className="pr-links">
        {!picked && item.hints.length < 3 && <button type="button" className="pr-link" onClick={() => send({ type: 'practice-hint', ...ids })}>{tr("Hint")}</button>}
        {!picked && <button type="button" className="pr-link" onClick={() => send({ type: 'practice-skip', ...ids })}>{tr("Skip")}</button>}
        <button type="button" className="pr-link" aria-disabled={reported || undefined} onClick={() => !reported && send({ type: 'practice-report', ...ids }) && setReported(true)}>{tr("Report question")}</button>
      </div>
    </div>
  );
}

const day = (iso: string) => {
  const d = new Date(iso.length === 10 ? `${iso}T12:00:00` : iso);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleDateString(locale, { month: 'short', day: 'numeric' });
};

function Closing({ sid, view, closing }: { sid: string; view: PracticeView; closing?: PracticeClosing }) {
  const lang = view.lang || undefined;
  // The snapshot the click was made on: the server's next one ends the wait, saved or not.
  const [savingOn, setSavingOn] = useState<PracticeView | null>(null);
  const saving = savingOn === view;
  const save = (yes: boolean) => {
    if (saving || isLocal(view)) return;
    if (send({ type: 'practice-save', sessionId: sid, blockId: view.blockId, save: yes })) setSavingOn(view);
  };
  // Title, then the body 150 ms later, then each block 74-92 ms after the one before (uneven, so it reads as a wave).
  const at = (i: number) => {
    let d = 150;
    for (let k = 0; k < Math.min(i, 8); k++) d += GAPS[k % GAPS.length];
    return { '--d': `${d}ms` } as CSSProperties;
  };
  const rows = closing?.rows ?? [];
  const n = rows.length;
  const unsolved = closing?.unsolved.length ?? 0;
  return (
    <div className="pr-closing">
      <h3 className="pr-ctitle" lang={lang}>{view.topic}</h3>
      {rows.length > 0 && (
        <ul className="pr-marks">
          {rows.map((r, i) => (
            <li key={r.concept} className="pr-crow" style={at(i)}>
              <span className="pr-cname" lang={lang}>{r.title}</span>
              <span className={`pr-mark ${r.mark}`}><span className="pr-sym" aria-hidden="true">{MARKS[r.mark].sym}</span>{tr(r.mark === 'understood' ? "Understood" : r.mark === 'again' ? "Needs another pass" : r.mark === 'not-yet' ? "Not yet" : "Skipped")}</span>
            </li>
          ))}
        </ul>
      )}
      {closing?.unsolved.map((u, i) => (
        <article key={i} className="pr-uns" style={at(n + i)}>
          <p className="pr-uq" lang={lang}>{u.question}</p>
          <p className="pr-ua"><span className="pr-ual">{tr("Answer")}</span><b lang={lang}>{u.answer}</b></p>
          <p className="pr-ux" lang={lang}>{u.explain}</p>
          <p className="pr-due">{tr("Back for review · {date}", { date: day(u.review) })}</p>
        </article>
      ))}
      {closing?.summary && <p className="pr-sum" lang={lang} style={at(n + unsolved)}>{closing.summary}</p>}
      {closing && (
        <div className="pr-acts" style={at(n + unsolved + 1)}>
          {closing.saved === undefined ? (
            <>
              <button type="button" className="pr-pri" aria-disabled={saving || undefined} onClick={() => save(true)}>{tr("Save progress")}</button>
              <button type="button" className="pr-ghost" aria-disabled={saving || undefined} onClick={() => save(false)}>{tr("Not now")}</button>
            </>
          ) : closing.saved ? (
            <span className="pr-saved"><span className="pr-sym" aria-hidden="true">✓</span>{" "}{tr("Saved")}</span>
          ) : null}
        </div>
      )}
    </div>
  );
}
