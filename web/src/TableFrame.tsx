import { tr } from './i18n.ts';
import { useEffect, useRef, useState } from 'react';
import type { TableSpec } from '../../server/protocol.ts';
import { InlineText } from './InlineText.tsx';
import { Pending } from './bits.tsx';
import { FxBtn } from './Focus.tsx';
import { mdTable, SendTextBtn } from './SendToChat.tsx';

// Shared by show_table's card (Rich.tsx) and its fenced fallback (Markdown.tsx), which cannot import Rich without a cycle.

const NUM = /^[-+−]?[$€£]?[\d.,]+\s*[%a-zµ]*$/i;
function pill(text: string) {
  if (/^(passed|pass|ok|success)$/i.test(text)) return <span className="pill ok">{text}</span>;
  if (/^(failed|fail|error)$/i.test(text)) return <span className="pill f">{text}</span>;
  if (/^(skipped|skip|pending)$/i.test(text)) return <span className="pill sk">{text}</span>;
  return <InlineText>{text}</InlineText>;
}

// show_table's args written as a ```mcp__app__show_table fence instead of a call; same caps as tableSpec in server/tools.ts.
export function fencedTable(body: string): TableSpec | null {
  let o: unknown;
  try {
    o = JSON.parse(body);
  } catch {
    return null;
  }
  if (!o || typeof o !== 'object') return null;
  const { title, note, columns, rows, align } = o as Record<string, unknown>;
  if (!Array.isArray(columns) || !Array.isArray(rows)) return null;
  const cell = (c: unknown) => (c === null || c === undefined ? '' : typeof c === 'object' ? JSON.stringify(c) : String(c)).slice(0, 300);
  return {
    title: typeof title === 'string' ? (title.length > 120 ? `${title.slice(0, 119)}…` : title) : '',
    note: typeof note === 'string' ? note.slice(0, 80) : '',
    columns: columns.slice(0, 12).map(cell),
    rows: rows.slice(0, 200).map((r) => (Array.isArray(r) ? r.slice(0, 12).map(cell) : [])),
    align: Array.isArray(align) ? align.slice(0, 12).map((a) => (a === 'right' || a === 'center' ? a : 'left')) : [],
  };
}

const tableText = (t: TableSpec) => {
  const head = [t.title && `**${t.title}**`, t.note && `(${t.note})`].filter(Boolean).join(' ');
  return `${head ? `${head}\n\n` : ''}${mdTable(t.columns, t.rows, t.align)}`;
};

// RFC 4180: quote a cell holding a comma, a quote or a line break, and double its quotes.
const tableCsv = (t: TableSpec) =>
  [t.columns, ...t.rows.map((r) => t.columns.map((_, i) => r[i] ?? ''))]
    .map((r) => r.map((c) => (/[",\r\n]/.test(c) ? `"${c.replace(/"/g, '""')}"` : c)).join(','))
    .join('\n');

// Draws the table on a canvas (no dependency) in the current theme colors and downloads it as a PNG.
async function savePng(t: TableSpec, cls: (i: number) => string | undefined) {
  await document.fonts.load('14px Lexend');
  const css = getComputedStyle(document.documentElement);
  const color = (name: string) => css.getPropertyValue(name).trim();
  const FONT = 'Lexend, "Atkinson Hyperlegible", system-ui, sans-serif';
  const PX = 14, PY = 8, LH = 20, MAX = 320;
  const g = document.createElement('canvas').getContext('2d')!;
  const font = (px: number, weight = 400) => (g.font = `${weight} ${px}px ${FONT}`);
  const wrap = (text: string, w: number) => {
    const out: string[] = [];
    for (const para of text.split('\n')) {
      let line = '';
      for (const word of para.split(/\s+/)) {
        for (let rest = word; ; ) {
          const next = line ? `${line} ${rest}` : rest;
          if (g.measureText(next).width <= w || !next) {
            line = next;
            break;
          }
          if (line) {
            out.push(line);
            line = '';
            continue;
          }
          let n = rest.length - 1;
          while (n > 1 && g.measureText(rest.slice(0, n)).width > w) n--;
          out.push(rest.slice(0, n));
          rest = rest.slice(n);
        }
      }
      out.push(line);
    }
    return out;
  };
  const cell = (r: string[], i: number) => (r[i] ?? '').replace(/\s*\n\s*/g, ' ');
  font(14);
  const widths = t.columns.map((c, i) => Math.min(MAX, Math.max(48, ...[c, ...t.rows.map((r) => cell(r, i))].map((s) => Math.ceil(g.measureText(s).width)))) + PX * 2);
  const rows = [t.columns, ...t.rows];
  const heights = rows.map((r, k) => {
    font(k ? 14 : 12);
    return Math.max(...widths.map((w, i) => wrap(cell(r, i), w - PX * 2).length)) * LH + PY * 2;
  });
  const titleH = t.title ? 40 : 0;
  const W = widths.reduce((a, b) => a + b, 0);
  const H = titleH + heights.reduce((a, b) => a + b, 0);
  const k = Math.min(2, 16000 / H);
  const cv = g.canvas;
  cv.width = Math.round(W * k);
  cv.height = Math.round(H * k);
  g.scale(k, k);
  g.fillStyle = color('--surface');
  g.fillRect(0, 0, W, H);
  g.textBaseline = 'middle';
  if (t.title) {
    font(15, 600);
    g.fillStyle = color('--ink');
    g.textAlign = 'left';
    g.fillText(t.title, PX, titleH / 2 + 2);
  }
  let y = titleH;
  rows.forEach((r, j) => {
    font(j ? 14 : 12);
    g.fillStyle = color(j ? '--ink' : '--faint');
    let x = 0;
    widths.forEach((w, i) => {
      const side = cls(i) === 'num' ? 'right' : cls(i) === 'mid' ? 'center' : 'left';
      g.textAlign = side;
      const tx = side === 'right' ? x + w - PX : side === 'center' ? x + w / 2 : x + PX;
      wrap(cell(r, i), w - PX * 2).forEach((ln, n) => g.fillText(ln, tx, y + PY + LH / 2 + n * LH));
      x += w;
    });
    y += heights[j];
    g.fillStyle = color(j ? '--soft' : '--line');
    g.fillRect(0, y - 1, W, 1);
  });
  const blob = await new Promise<Blob | null>((ok) => cv.toBlob(ok, 'image/png'));
  if (!blob) throw new Error('encode');
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = `${(t.title || 'table').replace(/[^\p{L}\p{N}._ -]+/gu, '').trim().slice(0, 80) || 'table'}.png`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 4000);
}

// One export action; its label turns into `done` for a moment once the job finished.
function ExportBtn({ label, done, job }: { label: string; done: string; job: () => Promise<unknown> | void }) {
  const [ok, setOk] = useState(false);
  const timer = useRef(0);
  useEffect(() => () => clearTimeout(timer.current), []);
  return (
    <button
      type="button" className="btnx"
      onClick={() => {
        void Promise.resolve(job()).then(() => {
          setOk(true);
          clearTimeout(timer.current);
          timer.current = window.setTimeout(() => setOk(false), 1200);
        });
      }}
    >
      {ok ? done : label}
    </button>
  );
}

export function TableFrame({ t, id }: { t: TableSpec; id?: string }) {
  const numeric = t.columns.map((_, i) => {
    const cells = t.rows.map((r) => r[i] ?? '').filter((c) => c && c !== '—' && c !== '-');
    return cells.length > 0 && cells.every((c) => NUM.test(c.trim()));
  });
  const cls = (i: number) => (t.align[i] === 'right' || (!t.align[i] && numeric[i]) ? 'num' : t.align[i] === 'center' ? 'mid' : undefined);
  const send = t.columns.length > 0 && <SendTextBtn text={() => tableText(t)} what={tr('the table')} />;
  return (
    <div className="frame" data-id={id}>
      {t.title || t.note ? (
        <div className="fh"><span className="n">{t.title}</span>{t.note && <span className="end"><InlineText>{t.note}</InlineText></span>}{send}<FxBtn label={t.title || tr('Table')} /></div>
      ) : (
        <div className="ub-acts">{send}<FxBtn label={tr('Table')} /></div>
      )}
      {!t.columns.length && <div className="vmsg"><Pending text={tr('Building the table…')} /></div>}
      <div className="tscroll">
        <table className="tbl">
          <thead><tr>{t.columns.map((c, i) => <th key={i} className={cls(i)}>{c}</th>)}</tr></thead>
          <tbody>
            {t.rows.map((r, j) => <tr key={j}>{t.columns.map((_, i) => <td key={i} className={cls(i)}>{pill(r[i] ?? '')}</td>)}</tr>)}
          </tbody>
        </table>
      </div>
      {t.columns.length > 0 && (
        <div className="tbl-x">
          <ExportBtn label={tr('Copy CSV')} done={tr('Copied')} job={() => navigator.clipboard.writeText(tableCsv(t))} />
          <ExportBtn label={tr('Copy Markdown')} done={tr('Copied')} job={() => navigator.clipboard.writeText(mdTable(t.columns, t.rows, t.align))} />
          <ExportBtn label={tr('Save PNG')} done={tr('Saved')} job={() => savePng(t, cls)} />
        </div>
      )}
    </div>
  );
}
