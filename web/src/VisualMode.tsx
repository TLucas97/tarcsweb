import { tr, trx } from './i18n.ts';
import { useId, useState } from 'react';
import { ROUND_CANCELLED, type RichDetail, type VisualKind, type VisualModeAnswer, type VisualWhere } from '../../server/protocol.ts';
import { pickChoiceLocal, useSession, type RichItem } from './store.ts';
import { send } from './socket.ts';

const NOUN: Record<VisualKind, string> = { render_ui: tr('the picture'), ask_prototype: tr('the prototype'), replay: tr('the replay') };
const IN_VISUAL: Record<VisualKind, string> = { render_ui: tr('in the picture'), ask_prototype: tr('in the prototype'), replay: tr('in the replay') };
const WHERE: Record<VisualWhere, string> = { here: tr('In the conversation'), background: tr('In the background') };
// Ticked "Remember" boxes survive a remount or session switch until the card is answered; oldest dropped past the cap.
const ticked = new Set<string>();
const TICKED_MAX = 20;

function VisualModeDone({ id, what, answer, fresh }: { id: string; what: string; answer: VisualModeAnswer | null; fresh: boolean }) {
  return (
    <div className={`say old aqd rnd-done${fresh ? ' in' : ''}`} data-id={id}>
      <div className="rnd-t">
        {what} · {answer?.skipped ? <span className="pick-none">{tr('Closed to reply in chat')}</span> : answer ? <b className="pick">{WHERE[answer.where]}</b> : <span className="pick-none">{tr('Not answered')}</span>}
        {answer?.figure !== undefined &&<> · <b className="pick">{tr(answer.figure ? 'With 3D figure' : 'No 3D figure')}</b></>}
        {/* The local pick has no saved yet; the server's result says whether the config file took it. */}
        {answer?.remember && <span className="pick-none" role="status"> · {tr(answer.saved === undefined ? 'Saving…' : answer.saved ? 'Saved in Settings' : 'Not saved')}</span>}
      </div>
      {answer?.saveError && <div className="rnd-err">{answer.saveError}</div>}
    </div>
  );
}

// visual_mode: pick where the next visual is built; the box saves the pick as the Build visuals setting.
export function VisualMode({ item }: { item: RichItem }) {
  const mode = (item.detail as Extract<RichDetail, { kind: 'visual-mode' }>).mode;
  const sessionId = useSession();
  const [remember, setRemember] = useState(() => ticked.has(item.id));
  const [figure, setFigure] = useState(false);
  const [fresh, setFresh] = useState(false);
  const qid = useId();
  const noun = NOUN[mode.visual] ?? tr('the visual');
  const subject = noun[0].toUpperCase() + noun.slice(1);
  const what = mode.title ? tr('{visual} “{title}”', { visual: subject, title: mode.title }) : subject;
  const r = item.result;
  if (r) return <VisualModeDone id={item.id} what={what} answer={r.error ? null : (r.visualMode ?? null)} fresh={fresh && r.error !== ROUND_CANCELLED} />;

  const flip = (on: boolean) => {
    setRemember(on);
    ticked.delete(item.id);
    if (on) ticked.add(item.id);
    if (ticked.size > TICKED_MAX) ticked.delete(ticked.values().next().value!);
  };
  const pick = (where: VisualWhere, withFigure = figure) => {
    if (!sessionId) return;
    const answer = { where, remember: !mode.fixed && remember, ...(mode.figure ? { figure: withFigure } : {}) };
    if (!send({ type: 'visual-mode-answer', sessionId, id: item.id, ...answer })) return;
    ticked.delete(item.id);
    setFresh(true);
    pickChoiceLocal(sessionId, item.id, answer);
  };

  // The way out without choosing, as on the other ask cards: the tool tells the model to wait for a message.
  const skip = () => {
    if (!sessionId) return;
    const answer = { where: mode.fixed ?? ('here' as const), remember: false, skipped: true as const };
    if (!send({ type: 'visual-mode-answer', sessionId, id: item.id, ...answer })) return;
    ticked.delete(item.id);
    pickChoiceLocal(sessionId, item.id, answer);
  };
  const reply = <button type="button" className="opt" onClick={skip}>{tr('Reply in chat')}</button>;

  // Where is saved in Settings, so the card only asks about the offered figure.
  if (mode.fixed) {
    const where = mode.fixed;
    const inVisual = IN_VISUAL[mode.visual] ?? tr('in the visual');
    return (
      <div className="frame choice aq vmd" data-id={item.id} role="group" aria-labelledby={qid} onKeyDown={(e) => e.stopPropagation()}>
        <div className="vmd-body">
          <p className="vmd-q" id={qid}>{mode.title ? trx('Use an isometric 3D figure {visual} {title}?', { visual: inVisual, title: <b>“{mode.title}”</b> }) : tr('Use an isometric 3D figure {visual}?', { visual: inVisual })}</p>
          <p className="vmd-s">{tr(where === 'here' ? 'It explains the idea as a small 3D object. Built in the conversation, as set in Settings.' : 'It explains the idea as a small 3D object. Built in the background, as set in Settings.')}</p>
        </div>
        <div className="cf">
          <span className="rnd-acts">
            {reply}
            <button type="button" className="vmd-b" onClick={() => pick(where, false)}>{tr('Without figure')}</button>
            <button type="button" className="vmd-b" onClick={() => pick(where, true)}>{tr('With 3D figure')}</button>
          </span>
        </div>
      </div>
    );
  }

  return (
    // Keeps Enter and Space here from also answering a permission or sending the composer.
    <div className="frame choice aq vmd" data-id={item.id} role="group" aria-labelledby={qid} onKeyDown={(e) => e.stopPropagation()}>
      <div className="vmd-body">
        <p className="vmd-q" id={qid}>{mode.title ? trx('Build {visual} {title} here or in the background?', { visual: noun, title: <b>“{mode.title}”</b> }) : tr('Build {visual} here or in the background?', { visual: noun })}</p>
        <p className="vmd-s">{tr('In the background, a subagent builds it and the chat stays free.')}</p>
        {mode.figure && (
          <label className="vmd-rm vmd-fig">
            <input type="checkbox" checked={figure} onChange={(e) => setFigure(e.target.checked)} />
            {tr('Use an isometric 3D figure')}
          </label>
        )}
      </div>
      <div className="cf">
        <label className="vmd-rm">
          <input type="checkbox" checked={remember} onChange={(e) => flip(e.target.checked)} />
          {tr('Remember my choice')}
        </label>
        <span className="rnd-acts">
          {reply}
          <button type="button" className="vmd-b" onClick={() => pick('here')}>{tr('Build it here')}</button>
          <button type="button" className="vmd-b" onClick={() => pick('background')}>{tr('Build in background')}</button>
        </span>
      </div>
    </div>
  );
}
