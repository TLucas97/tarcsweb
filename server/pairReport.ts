import type { ServerEvent, ToolDetail } from './protocol.ts';

// Across all turns since delivery, including separators.
export const REPORT_MAX = 12000;
export type Report = { text: string; summary: string[] };

// Cards drawn in the reply; any other tool call is work, and the reply starts after the last one.
const CARDS = new Set(['table', 'chart', 'picture', 'choice', 'round', 'checklist', 'upload', 'visual', 'prototype', 'replay', 'image', 'plan', 'practice-offer', 'visual-mode']);

export function turnReport(turn: ServerEvent[]) {
  const start = turn.findLastIndex(e => e.type === 'tool' && !CARDS.has(e.detail?.kind ?? ''));
  const parts: string[] = [];
  const prose: number[] = [];
  let textId: string | null = null;
  for (const e of turn.slice(start + 1)) {
    if (e.type === 'text') {
      if (e.id === textId) parts[parts.length - 1] += e.delta;
      else {
        prose.push(parts.length);
        parts.push(e.delta);
      }
      textId = e.id;
    } else if (e.type === 'tool' && e.detail && !e.partial) {
      const card = cardText(e.detail);
      if (card) parts.push(card);
      textId = null;
    }
  }
  const text = parts.map(p => readable(p).trim()).filter(Boolean).join('\n\n');
  return {
    text: text.length > REPORT_MAX ? text.slice(0, REPORT_MAX - 1) + '…' : text,
    summary: reportSummary(prose.map(i => parts[i]).join('\n\n')),
  };
}

export function reportSummary(raw: string) {
  const lines: string[] = [];
  let fence = '';
  const rows = stretches(raw, '$1').split(/\r?\n/);
  let table = false;
  for (const [i, row] of rows.entries()) {
    const line = row.trim();
    if (fence) {
      if (line.startsWith(fence) && !line.slice(fence.length).trim()) fence = '';
      continue;
    }
    fence = /^(~{3,}|`{3,})/.exec(line)?.[0] ?? '';
    table = line.includes('|') && (table || /^\s*\|?\s*:?-+:?\s*\|/.test(rows[i + 1] ?? ''));
    if (fence || table || /^(?:\||[-*_]{3,}$)/.test(line)) continue;
    const plain = line.replace(/^(?:(?:#{1,6}|>|[-*+]|\d+[.)]|\[[ xX]\])\s+)+/, '')
      .replace(/[*`]|~~|(?<!\w)_+|_+(?!\w)/g, '').trim();
    if (!plain || /^(?:!\[|\[Image:)/.test(plain)) continue;
    for (const sentence of plain.length > 160 ? plain.split(/(?<=[.!?])\s+/) : [plain]) {
      const head = sentence.slice(0, 159);
      lines.push(sentence.length <= 160 ? sentence : (head.replace(/\s+\S*$/, '') || head) + '…');
      if (lines.length === 3) return lines;
    }
  }
  return lines;
}

function cardText(d: ToolDetail): string {
  switch (d.kind) {
    case 'table': return [`**${d.table.title}**${d.table.note ? ` (${d.table.note})` : ''}`, row(d.table.columns), row(d.table.columns.map(() => '---')), ...d.table.rows.map(row)].join('\n');
    case 'chart': return [`**${d.chart.title}**${d.chart.unit ? ` (${d.chart.unit})` : ''}`, ...d.chart.series.map(s => `- ${s.name}: ${s.values.map((v, i) => `${d.chart.labels[i] ?? i} ${v}`).join(', ')}`)].join('\n');
    case 'picture': return `[Image: ${d.path}${d.caption ? ` | ${d.caption}` : ''}]`;
    case 'choice': return [`Question: ${d.choice.question}`, ...d.choice.options.map(o => `- ${o.label}${o.description ? `: ${o.description}` : ''}`)].join('\n');
    case 'round': return [`Questions: ${d.round.title}`, ...d.round.questions.map(q => `- ${q.title}${q.options?.length ? ` (${q.options.map(o => o.label).join(' / ')})` : ''}`)].join('\n');
    case 'checklist': return [`Checklist: ${d.checklist.title}`, ...d.checklist.items.map(i => `- [ ] ${i.label}${i.note ? `: ${i.note}` : ''}`)].join('\n');
    case 'upload': return `[Asked for files: ${d.prompt}]`;
    case 'visual': return `[Visual: ${d.title}]`;
    case 'prototype': return `[Prototype: ${d.title}${d.question ? ` | ${d.question}` : ''}]`;
    case 'replay': return `[Replay: ${d.title}]`;
    default: return '';
  }
}

const row = (cells: string[]) => `| ${cells.map(c => String(c ?? '').replace(/\|/g, '\\|').replace(/\n/g, ' ')).join(' | ')} |`;

function stretches(text: string, form: '$1' | '$2') {
  let out = text;
  for (let i = 0; i < 8 && /\{\{[^{}]*\|[^{}]*\}\}/.test(out); i++) out = out.replace(/\{\{([^{}|]*)\|([^{}]*)\}\}/g, form);
  return out;
}

function readable(text: string) {
  return stretches(text, '$2').replace(/```ui\n([^]*?)\n```/g, (whole, json: string) => {
    try { return uiText(JSON.parse(json)); } catch { return whole; }
  });
}

type Ui = Record<string, any>;
function uiText(b: Ui): string {
  const head = b.title ? `**${b.title}**\n` : '';
  const list = (items: unknown[], f: (x: any) => string) => (Array.isArray(items) ? items : []).map(x => `- ${typeof x === 'string' ? x : f(x)}`).join('\n');
  switch (b.type) {
    case 'checklist': return head + list(b.items, i => `[${i.done ? 'x' : ' '}] ${i.text}${i.state === 'blocked' ? ' (blocked)' : ''}${i.note ? `: ${i.note}` : ''}`);
    case 'steps': return head + list(b.items, i => `${i.title}${i.detail ? `: ${i.detail}` : ''}`);
    case 'timeline': return head + list(b.items, i => `${i.date} ${i.title}${i.detail ? `: ${i.detail}` : ''}`);
    case 'callout': return `**${b.title ?? b.tone ?? 'Note'}**: ${b.body ?? ''}`;
    case 'beforeafter': return `${head}Before:\n${b.before}\n\nAfter:\n${b.after}${b.note ? `\n\n${b.note}` : ''}`;
    case 'kv': return head + Object.entries(b.items ?? {}).map(([k, v]) => `- ${k}: ${v}`).join('\n');
    case 'stats': return head + list(b.items, i => `${i.label}: ${i.value}${i.delta ? ` (${i.delta})` : ''}`);
    case 'files': return head + list(b.items, i => `${i.path}${i.note ? `: ${i.note}` : ''}`);
    case 'compare': return head + list(b.items, i => `${i.name}: ${Object.entries(i.facts ?? {}).map(([k, v]) => `${k} ${v}`).join('; ')}`) + (b.pick ? `\nPick: ${b.pick}` : '');
    case 'proscons': return head + list(b.items, i => `${i.name}: pros ${(i.pros ?? []).join('; ')}; cons ${(i.cons ?? []).join('; ')}`);
    case 'progress': return head + list(b.items, i => `${i.label}: ${i.value}${i.max ? `/${i.max}` : ''}${i.unit ? ` ${i.unit}` : ''}`);
    case 'diagram': return head + list(b.edges, e => `${e[0]} → ${e[1]}${e[2] ? ` (${e[2]})` : ''}`);
    case 'topic': return `## ${b.title}`;
    default: return head + JSON.stringify({ ...b, title: undefined }, null, 1);
  }
}
