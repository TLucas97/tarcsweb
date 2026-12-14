import { TOOL_CATEGORIES, type MetricRow, type MetricsCompare, type ToolCategory, type ToolRun, type TurnTimeline } from '../protocol.ts';

export type Turn = Pick<TurnTimeline, 'turn' | 'prompt' | 'start' | 'end'> & { sessionId: string };

export function timeline({ turn, prompt, start, end }: Turn, ordered: Iterable<ToolRun>): TurnTimeline {
  const result: TurnTimeline = { turn, prompt, start, end, spans: [], more: 0, totals: {}, model: 0 };
  const until = end ?? Date.now();
  const covered: Partial<Record<ToolCategory, number>> = {};
  let cursor = start;
  for (const { id, category, tool, label, start: from, end: to, outcome, stuck } of ordered) {
    // A call still open in an ended turn was cut off with it.
    const cut = to === null && end !== null;
    if (result.spans.length < 400) result.spans.push({ id, category, tool, label, start: from, end: cut ? end : to, outcome: cut ? 'interrupted' : outcome, stuck });
    else result.more++;
    const last = covered[category] ?? start;
    const stop = to ?? until;
    result.totals[category] = (result.totals[category] ?? 0) + Math.max(0, stop - Math.max(last, from));
    covered[category] = Math.max(stop, last);
    result.model += Math.max(0, from - cursor);
    cursor = Math.max(cursor, stop);
  }
  result.model += Math.max(0, until - cursor);
  return result;
}

// One shell tool runs builds, dev servers and plain commands; each gets its own row under its category.
export const rowKey = ({ tool, category }: Pick<ToolRun, 'tool' | 'category'>) =>
  tool === 'Bash' || tool === 'shell' ? `${tool}:${category}` : tool;

export function compare(count: number, runs: (from: number) => Iterable<ToolRun>): Omit<MetricsCompare, 'since' | 'total'> {
  const monday = new Date();
  monday.setHours(0, 0, 0, 0);
  monday.setDate(monday.getDate() - (monday.getDay() + 6) % 7 - 7 * (count - 1));
  const weeks: string[] = [];
  const starts: number[] = [];
  for (let i = 0; i < count; i++) {
    weeks.push([monday.getFullYear(), monday.getMonth() + 1, monday.getDate()].map(n => String(n).padStart(2, '0')).join('-'));
    starts.push(monday.getTime());
    monday.setDate(monday.getDate() + 7);
  }

  // At most two samples per stored run (tool and category), discarded after this request.
  const groups = new Map<string, { category: ToolCategory; samples: number[][] }>();
  function group(key: string, category: ToolCategory) {
    let g = groups.get(key);
    if (!g) groups.set(key, g = { category, samples: weeks.map(() => []) });
    return g;
  }
  for (const category of TOOL_CATEGORIES) group('category:' + category, category);
  let index = 0;
  for (const { tool, start, category, ms } of runs(starts[0])) {
    while (index + 1 < count && starts[index + 1] <= start) index++;
    const g = group(rowKey({ tool, category }), category);
    if (ms === null) continue;
    g.samples[index].push(ms);
    group('category:' + category, category).samples[index].push(ms);
  }
  const minN = 10;
  const rows: MetricRow[] = [];
  for (const [key, { samples, category }] of groups) {
    const values = samples.map(a => {
      const n = a.length;
      if (!n) return null;
      a.sort((a, b) => a - b);
      return { n, p50: a[Math.ceil(n * .5) - 1], p95: a[Math.ceil(n * .95) - 1] };
    });
    const row: MetricRow = { key, category, label: key.startsWith('category:') ? category : key.replace(/^(Bash|shell):.*$/, '$1'), weeks: values };
    const latest = values.at(-1);
    const prev = values.slice(0, -1).flatMap(w => w && w.n >= minN ? [w.p95] : []).slice(-4).sort((a, b) => a - b);
    if (latest && latest.n >= minN && prev.length) {
      const base = (prev[Math.floor((prev.length - 1) / 2)] + prev[Math.floor(prev.length / 2)]) / 2;
      if (base > 0 && latest.p95 >= base * 2) row.regression = { week: weeks[count - 1], ratio: latest.p95 / base, base };
    }
    rows.push(row);
  }
  return { weeks, rows, minN };
}
