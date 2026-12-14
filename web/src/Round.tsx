import { tr } from './i18n.ts';
import { useEffect, useState, type KeyboardEvent } from 'react';
import { ROUND_CANCELLED, type RichDetail, type RoundKind, type RoundPick, type RoundSpec } from '../../server/protocol.ts';
import { pickChoiceLocal, useSession, type RichItem } from './store.ts';
import { send } from './socket.ts';
import { SendTextBtn } from './SendToChat.tsx';
import { autosizeRef } from './autosize.ts';
import { compose, useFit, useStartTheme } from './frameDoc.ts';
import { watchFar, watchNear } from './near.ts';
import { XIcon } from './bits.tsx';
import './ui/card-reading.css';

const EMPTY: RoundPick = { option: null, note: '' };
const HINT: Record<Exclude<RoundKind, 'choice'>, string> = { text: tr('Type your answer'), number: tr('A number'), path: tr('A path') };
// A cancel or interrupt reads as "Round cancelled"; any other error is a rejected call, shown as is.
const cancelled = (e: string) => e === ROUND_CANCELLED || /interrupt/i.test(e);
// Unsent answers survive a session switch; dropped on submit, oldest first past the cap.
const drafts = new Map<string, { picks: RoundPick[]; extra: string }>();
const DRAFTS_MAX = 20;

const isAnswered = (p: RoundPick) => p.option !== null || !!p.note.trim();

// "1. Question → Option · note" per question, then the "Anything else" note.
function roundText(spec: RoundSpec, picks: RoundPick[], extra: string) {
  const lines = spec.questions.map((q, i) => {
    const p = picks[i] ?? EMPTY;
    const label = p.option !== null ? q.options[p.option]?.label : null;
    const note = p.note.trim();
    return `${i + 1}. ${q.title} → ${[label, note].filter(Boolean).join(' · ') || 'no answer'}`;
  });
  return `${spec.title ? `Round "${spec.title}"` : 'Round'}, my answers:\n${lines.join('\n')}${extra ? `\n\nAnything else: ${extra}` : ''}`;
}

const ownBox = (el: HTMLDivElement) => el;

// ask_predict's static picture, fit to the card's width and themed like a render_ui frame; loaded near the viewport only.
function RoundVisual({ v, title }: { v: NonNullable<RoundSpec['visual']>; title: string }) {
  const [ref, k] = useFit(v.width, ownBox);
  const theme = useStartTheme(true);
  const [near, setNear] = useState(false);
  useEffect(() => (near ? watchFar(ref.current!, () => setNear(false)) : watchNear(ref.current!, () => setNear(true))), [near, ref]);
  return (
    <div className="rnd-vis" ref={ref}>
      <div className="vbox" style={{ width: v.width * k, height: v.height * k }}>
        {near && (
          <iframe
            className="live-vis" sandbox="allow-scripts" tabIndex={-1} title={title} srcDoc={compose(v.html, title, false, '', theme)}
            data-themed="" width={v.width} height={v.height} style={k < 1 ? { transform: `scale(${k})`, transformOrigin: '0 0' } : undefined}
          />
        )}
      </div>
    </div>
  );
}

// The submitted round as one line per question; history keeps only this form.
function RoundDone({ id, spec, picks, extra, fresh, error }: { id: string; spec: RoundSpec; picks: RoundPick[] | null; extra: string; fresh: boolean; error: string | null }) {
  if (error) {
    return (
      <div className="say old aqd rnd-done" data-id={id}>
        <div className="rnd-t">{spec.title}{spec.title ? ' · ' : ''}<span className="rnd-err">{error}</span></div>
      </div>
    );
  }
  const skipped = !!picks && !extra && spec.questions.every((_, i) => !isAnswered(picks[i] ?? EMPTY));
  if (skipped) {
    return (
      <div className={`say old aqd rnd-done${fresh ? ' in' : ''}`} data-id={id}>
        <div className="rnd-t">{spec.title}<span className="pick-none">{spec.title ? ' · ' : ''}{tr('Closed to reply in chat')}</span></div>
        {spec.visual?.html && <RoundVisual v={spec.visual} title={spec.title || spec.questions[0]?.title || tr('Picture')} />}
      </div>
    );
  }
  return (
    <div className={`say old aqd rnd-done${fresh ? ' in' : ''}`} data-id={id}>
      {(spec.title || !picks) && <div className="rnd-t">{spec.title}{!picks && <span className="pick-none">{spec.title ? ' · ' : ''}{tr('Round cancelled')}</span>}</div>}
      {spec.visual?.html && <RoundVisual v={spec.visual} title={spec.title || spec.questions[0]?.title || tr('Picture')} />}
      {spec.questions.map((q, i) => {
        const p = picks?.[i] ?? EMPTY;
        const label = p.option !== null ? q.options[p.option]?.label : null;
        const note = p.note.trim();
        return (
          <div key={i}>
            {q.title} <span className="rnd-to" aria-hidden="true">→</span>{' '}
            {label ? <b className="pick">{label}</b> : note ? <b className={`pick${q.kind === 'path' ? ' mono' : ''}`}>{note}</b> : <span className="pick-none">{tr('no answer')}</span>}
            {label && note && <span className="rnd-nt"> · {note}</span>}
          </div>
        );
      })}
      {extra && <div className="rnd-ex">{extra}</div>}
      {picks && <SendTextBtn icon text={() => roundText(spec, picks, extra)} what={tr('the questions and your answers')} />}
    </div>
  );
}

// ask_round: up to 5 questions answered together and sent with one click.
export function Round({ item }: { item: RichItem }) {
  const spec = (item.detail as Extract<RichDetail, { kind: 'round' }>).round;
  const sessionId = useSession();
  const [picks, setPicks] = useState<RoundPick[]>(() => drafts.get(item.id)?.picks ?? spec.questions.map(() => EMPTY));
  const [extra, setExtra] = useState(() => drafts.get(item.id)?.extra ?? '');
  const [fresh, setFresh] = useState(false);
  const r = item.result;
  if (r) {
    return <RoundDone id={item.id} spec={spec} picks={r.error ? null : (r.round ?? null)} extra={r.error ? '' : (r.roundExtra ?? '')} fresh={fresh} error={r.error && !cancelled(r.error) ? r.error : null} />;
  }

  const save = (next: { picks: RoundPick[]; extra: string }) => {
    drafts.delete(item.id);
    drafts.set(item.id, next);
    if (drafts.size > DRAFTS_MAX) drafts.delete(drafts.keys().next().value!);
  };
  const update = (next: RoundPick[]) => {
    setPicks(next);
    save({ picks: next, extra });
  };
  const changeExtra = (text: string) => {
    setExtra(text);
    save({ picks, extra: text });
  };
  const setAt = (i: number, patch: Partial<RoundPick>) => update(picks.map((p, k) => (k === i ? { ...p, ...patch } : p)));
  const recs = spec.questions.filter((q) => q.recommended !== null || q.suggested).length;
  const allRec = recs > 0 && spec.questions.every((q, i) => (q.suggested ? picks[i].note === q.suggested : q.recommended === null || picks[i].option === q.recommended));
  const acceptAll = () => update(picks.map((p, i) => {
    const q = spec.questions[i];
    if (q.suggested) return { ...p, note: q.suggested };
    return q.recommended !== null ? { ...p, option: q.recommended } : p;
  }));
  const done = picks.filter(isAnswered).length;
  const total = spec.questions.length;

  // An empty round tells the model to stop and wait for a chat message.
  const submit = (skip = false) => {
    if (item.partial || !sessionId) return;
    const answers = skip ? picks.map(() => EMPTY) : picks.map((p) => ({ option: p.option, note: p.note.trim() }));
    const said = skip ? '' : extra.trim();
    if (!send({ type: 'round-answer', sessionId, id: item.id, answers, ...(said ? { extra: said } : {}) })) return;
    drafts.delete(item.id);
    setFresh(true);
    pickChoiceLocal(sessionId, item.id, answers, said);
  };
  const onKey = (e: KeyboardEvent) => {
    // Keeps Enter here from also answering a permission or sending the composer.
    e.stopPropagation();
    if (e.key !== 'Enter') return;
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      submit();
    } else if (!(e.target instanceof HTMLTextAreaElement)) e.preventDefault();
  };

  return (
    <form className={`frame choice aq rnd${total > 1 ? ' wide' : ''}`} data-id={item.id} onSubmit={(e) => (e.preventDefault(), submit())} onKeyDown={onKey}>
      <div className="fh"><span className="n">{spec.title || tr(total === 1 ? '{n} question' : '{n} questions', { n: total })}</span></div>
      {spec.visual?.html && <RoundVisual v={spec.visual} title={spec.title || spec.questions[0]?.title || tr('Picture')} />}
      <div className="rnd-qs">
        {spec.questions.map((q, i) => {
          const p = picks[i];
          const head = `rd-${item.id}-${i}`;
          const kind = q.kind ?? 'choice';
          return (
            <fieldset key={i} aria-labelledby={head}>
              <div className="rnd-h">
                <span className="aqh">{i + 1}</span>
                <b id={head}>{q.title}</b>
                {/* Kept in the layout while hidden, so picking an option never shifts the header. */}
                <button type="button" className="opt rnd-clr" title={tr('Clear')} aria-label={tr('Clear')}
                  disabled={kind === 'choice' ? p.option === null : !p.note}
                  onClick={() => setAt(i, kind === 'choice' ? { option: null } : { note: '' })}><XIcon /></button>
              </div>
              {q.setup && <p className="rnd-setup">{q.setup}</p>}
              {/* A typed question is one value; the answer travels in the note. */}
              {kind !== 'choice' && (
                <div className="rnd-n rnd-v">
                  <input
                    className={`aqo${kind === 'path' ? ' mono' : ''}`} type={kind === 'number' ? 'number' : 'text'} inputMode={kind === 'number' ? 'decimal' : undefined}
                    spellCheck={kind === 'path' ? false : undefined} aria-labelledby={head} placeholder={q.placeholder || HINT[kind]}
                    value={p.note} onChange={(e) => setAt(i, { note: e.target.value })}
                  />
                  {q.suggested && (
                    <div className="rnd-sug">
                      <button type="button" className="opt" disabled={p.note === q.suggested} onClick={() => setAt(i, { note: q.suggested })}>{tr('Use suggestion')}</button>
                      <span className={kind === 'path' ? 'mono' : undefined}>{q.suggested}</span>
                      {q.why && <small className="rnd-why">{q.why}</small>}
                    </div>
                  )}
                </div>
              )}
              {kind === 'choice' && q.options.map((o, k) => (
                <label key={k} className={`co${k === q.recommended ? ' rec' : ''}`}>
                  <input type="radio" name={head} checked={p.option === k} onChange={() => setAt(i, { option: k })} onClick={() => p.option === k && setAt(i, { option: null })} />
                  <span>
                    <b>{o.label}</b>{k === q.recommended && <span className="rnd-badge">{tr('recommended')}</span>}
                    {o.description && <small>{o.description}</small>}
                    {k === q.recommended && q.why && <small className="rnd-why">{q.why}</small>}
                  </span>
                </label>
              ))}
              {kind === 'choice' && <div className="rnd-n">
                <textarea ref={autosizeRef} className="aqo" rows={1} aria-label={tr('Note for: {question}', { question: q.title })} placeholder={tr('Note, or your own answer')}
                  value={p.note} onChange={(e) => setAt(i, { note: e.target.value })} />
              </div>}
            </fieldset>
          );
        })}
      </div>
      <div className="rnd-x">
        <textarea ref={autosizeRef} className="aqo" rows={1} aria-label={tr('Anything else')} placeholder={tr('Anything else to add? (optional)')}
          value={extra} onChange={(e) => changeExtra(e.target.value)} />
      </div>
      <div className="cf">
        <span className="rnd-count">{tr('{done} of {total} answered', { done, total })}</span>
        <span className="rnd-acts">
          <button type="button" className="opt" disabled={item.partial} onClick={() => submit(true)}>{tr('Reply in chat')}</button>
          {recs > 0 && <button type="button" className="opt rnd-acc" disabled={allRec} onClick={acceptAll}>{tr(allRec ? 'Recommendations accepted' : 'Accept all recommendations')}</button>}
          <button className="go2" type="submit" disabled={item.partial} data-robot-react="happy">{tr('Send round')}<kbd aria-hidden="true">Ctrl ↵</kbd></button>
        </span>
      </div>
    </form>
  );
}
