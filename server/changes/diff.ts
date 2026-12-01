import type { DiffLine } from '../protocol.ts';

// Past either limit, the changed middle counts as removed plus added.
const DISTANCE_MAX = 2000;
const MYERS_CHARS_MAX = 300_000;

export const split = (s: string) => (s ? s.replace(/\n$/, '').split('\n') : []);
export const fastPair = (a: string, b: string) => a.length + b.length > MYERS_CHARS_MAX;

function bounds(a: string[], b: string[]) {
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (end < a.length - start && end < b.length - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  return { start, end };
}

// Myers' O(ND) line diff; fast keeps only the common ends.
export function diffLines(a: string[], b: string[], fast = false): DiffLine[] {
  const { start, end } = bounds(a, b);
  const A = a.slice(start, a.length - end);
  const B = b.slice(start, b.length - end);
  const head: DiffLine[] = a.slice(0, start).map((t) => [' ', t]);
  const tail: DiffLine[] = a.slice(a.length - end).map((t) => [' ', t]);
  return [...head, ...(fast ? plain(A, B) : middle(A, B)), ...tail];
}

const plain = (A: string[], B: string[]): DiffLine[] => [...A.map((t) => ['-', t] as DiffLine), ...B.map((t) => ['+', t] as DiffLine)];

function distance(A: string[], B: string[], trace?: Int32Array[]) {
  const N = A.length;
  const M = B.length;
  const max = Math.min(N + M, DISTANCE_MAX);
  const off = max + 1;
  const V = new Int32Array(2 * max + 3);
  for (let d = 0; d <= max; d++) {
    for (let k = -d; k <= d; k += 2) {
      let x = k === -d || (k !== d && V[off + k - 1] < V[off + k + 1]) ? V[off + k + 1] : V[off + k - 1] + 1;
      let y = x - k;
      while (x < N && y < M && A[x] === B[y]) {
        x++;
        y++;
      }
      V[off + k] = x;
      if (x >= N && y >= M) return d;
    }
    trace?.push(V.slice(off - d, off + d + 1));
  }
  return -1;
}

function middle(A: string[], B: string[]): DiffLine[] {
  if (!A.length || !B.length) return plain(A, B);
  const trace: Int32Array[] = [];
  const found = distance(A, B, trace);
  if (found < 0) return plain(A, B);
  const out: DiffLine[] = [];
  let x = A.length;
  let y = B.length;
  for (let d = found; d > 0; d--) {
    const prev = trace[d - 1];
    const at = (k: number) => prev[k + d - 1];
    const k = x - y;
    const down = k === -d || (k !== d && at(k - 1) < at(k + 1));
    const pk = down ? k + 1 : k - 1;
    const px = at(pk);
    const py = px - pk;
    while (x > px && y > py) {
      x--;
      y--;
      out.push([' ', A[x]]);
    }
    if (down) out.push(['+', B[--y]]);
    else out.push(['-', A[--x]]);
  }
  while (x > 0 && y > 0) {
    x--;
    y--;
    out.push([' ', A[x]]);
  }
  return out.reverse();
}

export function countEdits(before: string, after: string): [number, number] {
  const a = split(before);
  const b = split(after);
  const { start, end } = bounds(a, b);
  const n = a.length - start - end;
  const m = b.length - start - end;
  if (!n || !m || fastPair(before, after) || Math.abs(n - m) > DISTANCE_MAX) return [m, n];
  const d = distance(a.slice(start, a.length - end), b.slice(start, b.length - end));
  return d < 0 ? [m, n] : [(d + m - n) / 2, (d + n - m) / 2];
}
