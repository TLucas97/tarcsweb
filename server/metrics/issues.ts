import { execFile } from 'node:child_process';
import { homedir } from 'node:os';
import { git, NETWORK_MS } from '../github/exec.ts';
import { parseGitHub } from '../github/local.ts';
import { tr } from '../i18n.ts';
import { tailFile } from '../procLog.ts';
import type { ClientMessage, Incident, IncidentDryRun, ServerMessage } from '../protocol.ts';
import { REBUILD_SOURCE } from '../shell.ts';
import { ask } from '../titles.ts';
import { REPO_SLUG } from '../update.ts';
import { limitFor } from './limits.ts';
import { filed, incident } from './store.ts';

const cwd = import.meta.dirname;

async function originOf(dir: string) {
  const remote = await git(dir, ['remote', 'get-url', 'origin']);
  const repo = remote.ok && parseGitHub('origin', remote.out);
  return repo ? repo.owner + '/' + repo.name : null;
}

// The checkout the desktop app rebuilds from, then the folder this server runs from; neither is a checkout in a release.
export async function pickRepo(dirs: (string | null)[]) {
  for (const dir of dirs) {
    const repo = dir && await originOf(dir);
    if (repo) return repo;
  }
  return REPO_SLUG;
}
let repository: Promise<string> | undefined;
export const targetRepo = () => (repository ??= pickRepo([REBUILD_SOURCE, cwd]));

// Lines leave the machine, so home paths, emails, query strings and token-like strings go; the rest stays as written.
function privateLine(line: string) {
  return line.slice(0, 1000).replaceAll(homedir(), '~').replace(/\/(?:home|Users)\/[^/\s]+/g, '~')
    .replace(/[\w.+-]+@[\w-]+\.[\w.-]+/g, '[email]').replace(/(https?:\/\/[^\s?#]+)[?#]\S*/g, '$1?…')
    .replace(/\b[A-Za-z0-9_\-+/=]{32,}\b/g, '[redacted]').replaceAll('```', "'''");
}

// The facts the issue is written from, and the issue itself when the writer is unavailable.
async function facts(item: Incident) {
  const { category, provider, kind, at, ms, outcome } = item;
  const tool = privateLine(item.tool);
  const what = { stuck: 'Tool exceeded its time limit', timeout: 'Tool timed out', 'early-exit': 'Background command exited early with a nonzero code' }[kind];
  const limit = kind === 'early-exit' ? 15_000 : limitFor(category);
  const lines = [what + '.', '', '- Tool: ' + tool, '- Category: ' + category, '- Provider: ' + provider,
    '- Started: ' + new Date(at).toISOString(), '- Duration: ' + (ms == null ? 'still running' : ms + ' ms'),
    '- Outcome: ' + (outcome ?? 'pending'), '- Limit: ' + (limit == null ? 'none' : limit + ' ms')];
  for (const log of item.logs) {
    const tail = await tailFile(log.path).catch(() => null);
    const text = tail ? tail.text.trimEnd().split(/\r?\n/).slice(-40).map(privateLine).join('\n') : 'Log unavailable';
    lines.push('', '### ' + log.label, '', '```text', text, '```');
  }
  return { title: what + ' (' + tool + ')', body: lines.join('\n') };
}

const WRITER = `You file bug reports for tarcsweb, a desktop app that runs coding agents. You get one incident the app
recorded (a tool call that hung, timed out or exited early) with its facts and log tails, and maybe a note from the user.
Write a GitHub issue a maintainer can act on: a short specific title (under 90 characters), then a body with what
happened, the facts, what the logs suggest (quote only the lines that matter, in fenced blocks) and the user's note if
given. Use only the facts and logs given: add no OS, shell, model or environment details of your own, and do not guess
causes the logs don't support. Never add personal paths, emails, tokens or names.
Reply with JSON only: {"title": "...", "body": "..."}.`;

async function write(item: Incident, context: string) {
  const fallback = await facts(item);
  const note = context.trim() ? '\n\nUser note:\n' + privateLine(context.trim()) : '';
  const reply = await ask(fallback.title + '\n\n' + fallback.body + note, () => {}, WRITER, { maxTokens: 2000, timeoutMs: 90_000 })
    .catch(() => null);
  try {
    const json = reply && JSON.parse(reply.slice(reply.indexOf('{'), reply.lastIndexOf('}') + 1));
    if (typeof json?.title === 'string' && json.title.trim() && typeof json.body === 'string' && json.body.trim()) {
      return { title: json.title.trim().slice(0, 200), body: json.body.slice(0, 60_000) };
    }
  } catch {}
  return { title: fallback.title, body: fallback.body + note };
}

// Two clicks (or two windows) on one incident share the same run, so it never files twice.
const filing = new Map<string, Promise<ServerMessage>>(); // At most one entry per incident while it runs.
export function fileIssue(m: Extract<ClientMessage, { type: 'incident-file' }>): Promise<ServerMessage> {
  const running = filing.get(m.id);
  if (running) return running.then((r) => ({ ...r, req: m.req }) as ServerMessage);
  const job = create(m).finally(() => filing.delete(m.id));
  filing.set(m.id, job);
  return job;
}

async function create({ id, req, context }: Extract<ClientMessage, { type: 'incident-file' }>): Promise<ServerMessage> {
  const reply = { type: 'incident-filed' as const, id, req };
  const item = await incident(id);
  if (!item) return { ...reply, url: null, error: tr('Incident not found.') };
  if (item.issue) return { ...reply, url: item.issue.url, error: null };
  const [repo, { title, body }] = await Promise.all([targetRepo(), write(item, context ?? '')]);
  const args = ['issue', 'create', '--repo', repo, '--title', title, '--body-file', '-'];
  if (process.env.CW_INCIDENT_DRY_RUN === '1') {
    const command = ['gh', ...args].map((a) => (/^[\w./:-]+$/.test(a) ? a : JSON.stringify(a))).join(' ');
    const dryRun: IncidentDryRun = { repo, command, title, body };
    return { ...reply, url: null, error: null, dryRun };
  }
  // The gh account signed in for this user files it; the body goes through stdin, never the command line.
  const url = await new Promise<string | null>(resolve => {
    const child = execFile('gh', args, { cwd, timeout: NETWORK_MS, env: { ...process.env, GH_PROMPT_DISABLED: '1' } },
      (err, out) => resolve(err ? null : out.trim()));
    child.stdin!.on('error', () => resolve(null)).end(body);
  });
  const match = url && /^https:\/\/github\.com\/[^/]+\/[^/]+\/issues\/(\d+)$/.exec(url);
  if (!match) return { ...reply, url: null, error: tr('Could not create the issue.') };
  await filed(id, { url: match[0], number: Number(match[1]) });
  return { ...reply, url, error: null };
}
