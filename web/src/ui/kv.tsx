import { useId, type CSSProperties } from 'react';
import { tr } from '../i18n.ts';
import { InlineText } from '../InlineText.tsx';
import { Card } from './card.tsx';
import { defineUi } from './define.ts';
import { schema, type Data } from './kv.schema.ts';
import { fade, rise, type Stage } from './motion.ts';

// A value written as `code` keeps a code look (paths, ids, versions).
const val = (s: string) => (/^`[^`]+`$/.test(s) ? <code>{s.slice(1, -1)}</code> : <InlineText>{s}</InlineText>);

// Short pairs fill two columns on a wide card; the desktop client (blocks/structure.rs) uses the same limits.
const paired = (rows: { key: string; value: string; hint?: string }[]) =>
  rows.length >= 4 && rows.every((r) => r.key.length <= 24 && r.value.length <= 32 && (r.hint?.length ?? 0) <= 40);

// Top to bottom; within a row the key leads and its value follows a beat later.
const enter: Stage = (root) => {
  const marks = [...root.querySelectorAll('.ub-kv-gt,.ub-kv-r')];
  const gap = Math.min(40, 420 / Math.max(1, marks.length));
  return marks.flatMap((el, i) =>
    el.classList.contains('ub-kv-gt')
      ? fade([el], { delay: i * gap, duration: 260 })
      : [...rise([el], { delay: i * gap, duration: 300 }, 4), ...fade(el.querySelectorAll('dd'), { delay: i * gap + 60, duration: 260 })],
  );
};

function Kv({ b }: { b: Data }) {
  const id = useId();
  const groups = [...(b.items?.length ? [{ title: undefined, items: b.items }] : []), ...(b.groups ?? []).filter((g) => g.items.length)];
  return (
    <Card title={b.title} label={tr('Facts')} stage={enter} className="ub-kv">
      <div className="ub-kv-w">
        {groups.map((g, gi) => {
          const half = paired(g.items) ? Math.ceil(g.items.length / 2) : 0;
          return (
            <div key={gi} className="ub-kv-g" role={g.title ? 'group' : undefined} aria-labelledby={g.title ? `${id}-${gi}` : undefined}>
              {g.title && <div className="ub-kv-gt" id={`${id}-${gi}`}>{g.title}</div>}
              <dl className={half ? 'ub-kv-l ub-kv-2' : 'ub-kv-l'} style={half ? ({ '--rows': half } as CSSProperties) : undefined}>
                {g.items.map((r, i) => (
                  <div key={i} className={half && i === half ? 'ub-kv-r ub-kv-c2' : 'ub-kv-r'}>
                    <dt>{r.key}</dt>
                    <dd>
                      {val(r.value)}
                      {r.hint && <small><InlineText>{r.hint}</InlineText></small>}
                    </dd>
                  </div>
                ))}
              </dl>
            </div>
          );
        })}
      </div>
    </Card>
  );
}

export const kv = defineUi({ schema, Component: Kv, label: tr('Building facts…') });
