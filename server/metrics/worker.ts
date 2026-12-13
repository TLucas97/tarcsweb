import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { parentPort, workerData, type MessagePort } from 'node:worker_threads';
import { compare, rowKey, timeline } from './history.ts';
import type { Request } from './store.ts';
import type { ToolRun } from '../protocol.ts';

const { dir, metricsRows, metricsDays, metricsIncidents } = workerData;
mkdirSync(dir, { recursive: true });
const db = new DatabaseSync(join(dir, 'runs.sqlite'));
db.exec(`
  PRAGMA busy_timeout=5000;
  PRAGMA journal_mode=WAL;
  CREATE TABLE IF NOT EXISTS turns (session TEXT, turn TEXT, start INTEGER, data TEXT, PRIMARY KEY(session,turn));
  CREATE INDEX IF NOT EXISTS recent ON turns(session,start);
  CREATE INDEX IF NOT EXISTS turnAge ON turns(start);
  CREATE TABLE IF NOT EXISTS runs (session TEXT, turn TEXT, id TEXT, start INTEGER, data TEXT, PRIMARY KEY(session,turn,id));
  CREATE INDEX IF NOT EXISTS spans ON runs(session,turn,start);
  CREATE INDEX IF NOT EXISTS runAge ON runs(start);
  CREATE TABLE IF NOT EXISTS incidents (id TEXT PRIMARY KEY, start INTEGER, data TEXT);
  CREATE TABLE IF NOT EXISTS hidden (key TEXT PRIMARY KEY, until INTEGER);
`);
// Weeks: hidden rows skip their runs up to the hide time; key '*' (Clear) skips every run before it.
const hiddenRows = () => new Map(db.prepare('SELECT key,until FROM hidden').all().map(row => [String(row.key), Number(row.until)]));

const saveTurn = db.prepare('INSERT OR REPLACE INTO turns VALUES (?,?,?,?)');
const saveRun = db.prepare('INSERT OR REPLACE INTO runs VALUES (?,?,?,?,?)');
const saveIncident = db.prepare(`INSERT INTO incidents VALUES (?,?,?)
  ON CONFLICT(id) DO UPDATE SET data = CASE WHEN json_extract(data,'$.issue') IS NULL THEN excluded.data
    ELSE json_set(excluded.data,'$.issue',json_extract(data,'$.issue')) END`);
const list = db.prepare('SELECT data FROM incidents ORDER BY start DESC,rowid DESC LIMIT 200');
const read = (row: Record<string, unknown>) => JSON.parse(String(row.data));
const day = 86_400_000;

function trim(table: 'runs' | 'turns' | 'incidents') {
  const cap = table === 'incidents' ? metricsIncidents : metricsRows;
  db.prepare('DELETE FROM ' + table + ' WHERE rowid IN (SELECT rowid FROM ' + table +
    ' ORDER BY start,rowid LIMIT max(0,(SELECT count(*) FROM ' + table + ')-?))').run(cap);
}

function prune() {
  const cutoff = Date.now() - metricsDays * day;
  for (const table of ['runs', 'turns', 'incidents'] as const) {
    db.prepare('DELETE FROM ' + table + ' WHERE start < ?').run(cutoff);
    trim(table);
  }
}
prune();
setInterval(prune, day).unref();

function* calls(rows: Iterable<Record<string, unknown>>): Generator<ToolRun> {
  for (const row of rows) yield read(row);
}

function handle(r: Request) {
  switch (r.type) {
    case 'write': {
      let changed = false;
      db.exec('BEGIN IMMEDIATE');
      for (const entry of r.entries) {
        const data = JSON.stringify(entry);
        if ('kind' in entry) {
          saveIncident.run(entry.id, entry.at, data);
          changed = true;
        } else if ('tool' in entry) saveRun.run(entry.sessionId, entry.turn, entry.id, entry.start, data);
        else saveTurn.run(entry.sessionId, entry.turn, entry.start, data);
      }
      trim('turns');
      trim('runs');
      if (changed) trim('incidents');
      db.exec('COMMIT');
      if (changed) parentPort!.postMessage(list.all().map(read));
      return;
    }
    case 'turns': {
      const spans = db.prepare('SELECT data FROM runs WHERE session=? AND turn=? ORDER BY start,rowid');
      // A turn a crash left open ends where the next one began (the DB is shared, so nothing is closed at boot).
      let next: number | null = null;
      return db.prepare('SELECT data FROM turns WHERE session=? ORDER BY start DESC,rowid DESC LIMIT 30').all(r.sessionId).map(row => {
        const turn = read(row);
        if (turn.end === null && next !== null) turn.end = next;
        next = turn.start;
        return timeline(turn, calls(spans.iterate(r.sessionId, turn.turn)));
      });
    }
    case 'compare': {
      const hidden = hiddenRows();
      const floor = hidden.get('*') ?? 0;
      const stats = db.prepare('SELECT min(start) AS since,count(*) AS total FROM runs WHERE start>=?').get(floor);
      const kept = function* (from: number) {
        for (const run of calls(db.prepare('SELECT data FROM runs WHERE start>=? ORDER BY start').iterate(Math.max(from, floor)))) {
          const until = Math.max(hidden.get(rowKey(run)) ?? 0, hidden.get('category:' + run.category) ?? 0);
          if (run.start > until) yield run;
        }
      };
      return { ...stats, ...compare(r.weeks, kept) };
    }
    case 'dismiss':
      if (r.scope === 'incident') db.prepare('DELETE FROM incidents WHERE id=?').run(r.id);
      else if (r.scope === 'turn') {
        db.prepare('DELETE FROM turns WHERE session=? AND turn=?').run(r.sessionId ?? '', r.id);
        db.prepare('DELETE FROM runs WHERE session=? AND turn=?').run(r.sessionId ?? '', r.id);
      } else db.prepare('INSERT OR REPLACE INTO hidden VALUES (?,?)').run(r.id, Date.now());
      if (r.scope === 'incident') parentPort!.postMessage(list.all().map(read));
      return;
    case 'clear':
      if (r.scope === 'incidents') {
        db.exec('DELETE FROM incidents');
        parentPort!.postMessage([]);
      } else if (r.scope === 'turns') {
        db.prepare('DELETE FROM turns WHERE session=?').run(r.sessionId ?? '');
        db.prepare('DELETE FROM runs WHERE session=?').run(r.sessionId ?? '');
      } else {
        db.exec('DELETE FROM hidden');
        db.prepare('INSERT INTO hidden VALUES (?,?)').run('*', Date.now());
      }
      return;
    case 'list': return list.all().map(read);
    case 'get': {
      const row = db.prepare('SELECT data FROM incidents WHERE id=?').get(r.id);
      return row && read(row);
    }
    case 'filed':
      db.prepare("UPDATE incidents SET data=json_set(data,'$.issue',json(?)) WHERE id=?").run(JSON.stringify(r.issue), r.id);
      parentPort!.postMessage(list.all().map(read));
      return;
    case 'drain': return;
  }
}

parentPort!.on('message', ({ request, port }: { request: Request; port?: MessagePort }) => {
  const response = handle(request);
  port?.postMessage(response);
  port?.close();
});
