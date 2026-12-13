import { tr } from './i18n.ts';
import { TargetRow, lookOf } from './PairRow.tsx';
import { controlsOf } from './pairing.ts';
import { currentSummary, useStore } from './store.ts';

// Above a controller's composer: its linked sessions that wait for the user, with their actions in place.
// Working, Ready and Done live in the Linked tab; this card is how an ask reaches a user who keeps that tab closed.
export default function PairWaiting() {
  const session = useStore(currentSummary);
  const rows = useStore((s) => (s.current ? s.maps[s.current]?.pairs : undefined));
  const roster = useStore((s) => s.roster);
  const waiting = controlsOf(session).filter((t) => lookOf(roster.find((r) => r.id === t)).tone === 'need');
  const heard = waiting.map((t) => `${roster.find((r) => r.id === t)!.name}: ${tr('Needs you')}`).join('. ');
  return (
    <>
      {waiting.length > 0 && (
        <section className="pw" aria-label={tr('Needs you')}>
          <ul className="pw-list">
            {waiting.map((id) => <TargetRow key={id} id={id} data={rows?.find((r) => r.id === id)} />)}
          </ul>
        </section>
      )}
      {/* One polite line, so a new ask is heard without moving focus. */}
      <span className="sr" aria-live="polite">{heard}</span>
    </>
  );
}
