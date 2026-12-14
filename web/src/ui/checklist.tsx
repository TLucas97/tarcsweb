import type { CSSProperties, ReactNode } from 'react';
import { tr, trx } from '../i18n.ts';
import { InlineText } from '../InlineText.tsx';
import { Card } from './card.tsx';
import { schema, type Data } from './checklist.schema.ts';
import { defineUi } from './define.ts';
import { count, draw, fade, grow, pop, rise, type Stage } from './motion.ts';
type Mark = 'done' | 'todo' | 'blocked';
// The desktop client's checklist (blocks/structure.rs) uses the same limits.
const PAIR_MIN = 4;
const PAIR_TEXT = 90;
const PAIR_NOTE = 120;

function markOf(it: Data['items'][number]): Mark {
  if (it.state === 'blocked') return 'blocked';
  if (it.state === 'done') return 'done';
  const d = it.done;
  return d === true || d === 1 || (typeof d === 'string' && /^(true|yes|done|x|1)$/i.test(d.trim())) ? 'done' : 'todo';
}

const SAY: Record<Mark, string> = { done: tr('Done: '), todo: tr('Not done: '), blocked: tr('Blocked: ') };
const ICON: Record<Mark, ReactNode> = {
  done: (
    <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
      <path className="ub-ck" pathLength="1" d="M2.5 6.2 5 8.6 9.6 3.6" />
    </svg>
  ),
  blocked: (
    <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round">
      <path className="ub-ck" pathLength="1" d="M3.2 6h5.6" />
    </svg>
  ),
  todo: null,
};

// Rows rise in order and each finished one ticks; the tally counts along and the bar fills over the same span.
const enter: Stage = (root) => {
  const rows = [...root.querySelectorAll('.ub-cl-i')];
  const gap = Math.min(55, 420 / Math.max(1, rows.length));
  const span = Math.max(360, (rows.length - 1) * gap + 260);
  return [
    ...fade(root.querySelectorAll('.ub-cl-p'), { duration: 240 }),
    ...grow(root.querySelectorAll('.ub-cl-f'), 'X', { delay: 80, duration: span }),
    ...count(root.querySelectorAll('.ub-cl-cnt'), { delay: 80, duration: span }),
    ...rows.flatMap((li, i) => [
      ...rise([li], { delay: 60 + i * gap, duration: 300 }, 4),
      ...pop(li.querySelectorAll('.ub-cl-b:is(.done,.blocked)'), { delay: 120 + i * gap, duration: 220 }, 0.7),
      ...draw(li.querySelectorAll('.ub-ck'), { delay: 190 + i * gap, duration: 220 }),
    ]),
  ];
};

function Checklist({ b }: { b: Data }) {
  const marks = b.items.map(markOf);
  const done = marks.filter((m) => m === 'done').length;
  const blocked = marks.filter((m) => m === 'blocked').length;
  const n = b.items.length;
  // Two columns only for lists of short lines; the card's width decides in CSS.
  const pair = n >= PAIR_MIN && b.items.every((it) => it.text.length <= PAIR_TEXT && (it.note?.length ?? 0) <= PAIR_NOTE);
  return (
    <Card title={b.title} label={tr('Checklist')} stage={enter} className="ub-cl">
      <div className="ub-cl-p">
        <span className="ub-cl-tally">
          {/* The hidden copy reserves the final width, so counting never moves the line. */}
          {trx('{done} of {n} done', { n, done: <b className="ub-cl-num">
            <span className="ub-sr">{done}</span>
            <span className="ub-ghost" aria-hidden="true">{done}</span>
            <span className="ub-cl-cnt" aria-hidden="true">{done}</span>
          </b> })}
          {blocked > 0 && <span className="ub-cl-bk">{tr(' · {n} blocked', { n: blocked })}</span>}
        </span>
        <span className="ub-cl-bar" aria-hidden="true">
          <i className="ub-cl-f" style={{ width: `${(done / n) * 100}%` }}></i>
        </span>
      </div>
      <ul className={pair ? 'ub-cl-l ub-cl-2' : 'ub-cl-l'} style={pair ? ({ '--rows': Math.ceil(n / 2) } as CSSProperties) : undefined}>
        {b.items.map((it, i) => {
          const m = marks[i];
          return (
            <li key={i} className={`ub-cl-i ${m}`}>
              <span className={`ub-cl-b ${m}`} aria-hidden="true">{ICON[m]}</span>
              <div className="ub-cl-c">
                <span className="ub-cl-t"><span className="ub-sr">{SAY[m]}</span><InlineText>{it.text}</InlineText></span>
                {it.note && <span className="ub-cl-n"><InlineText>{it.note}</InlineText></span>}
              </div>
            </li>
          );
        })}
      </ul>
    </Card>
  );
}

export const checklist = defineUi({ schema, Component: Checklist, label: tr('Building checklist…') });
