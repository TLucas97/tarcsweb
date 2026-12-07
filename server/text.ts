import { homedir } from 'node:os';
import { isAbsolute, relative } from 'node:path';
import type { Wake } from './protocol.ts';

export function oneLine(s: string, max = 140) {
  const flat = s.replace(/\s+/g, ' ').trim();
  return flat.length > max ? flat.slice(0, max - 1) + '…' : flat;
}

const ERR_LINE = /\b(error|errors|failed|failure|fatal|cannot|can't|not found|no such|denied|exception|panic|refused|invalid|ERR!)\b/i;
// The one line of a failed command's output a reader needs: the last that names an error, else the last line.
export function failBrief(text: string, max = 140) {
  const all = text.replace(/<\/?tool_use_error>/g, '').split('\n').map((l) => l.trim()).filter(Boolean);
  const lines = all.filter((l) => !/^Exit code \d+$/.test(l) && !/^at\s/.test(l));
  return oneLine(lines.findLast((l) => ERR_LINE.test(l)) ?? lines.at(-1) ?? all[0] ?? '', max);
}

// Inside the project: relative; under home: ~/...; else as is.
export function displayPath(cwd: string, path: string) {
  if (!isAbsolute(path)) return path;
  const rel = relative(cwd, path);
  if (rel && !rel.startsWith('..') && !isAbsolute(rel)) return rel;
  const home = homedir();
  return path.startsWith(home + '/') ? '~' + path.slice(home.length) : path;
}

// Slash-command wrappers, hook output and interrupt markers the CLI stores as user turns.
export const NOISE = /^\s*(<(command-[a-z]+|local-command-[a-z]+|system-reminder|task-notification|bash-[a-z]+|user-prompt-submit-hook)>|Caveat:|\[Request interrupted)/;
export const FILE_TEXT = /^File (.+?):\n\n/;
// How a commander's replay block opens. key is that conversation's own random id, which only the app writes, so its
// history can leave these blocks out; a fresh nonce follows the key, so no past text can close the block.
export const replayOpen = (key: string) => `<earlier-conversation-${key}-`;

// A <task-notification>'s summary line names what finished: `Agent "x" finished`, `Background command "x" completed (exit code 0)`.
export const NOTE_START = /^\s*<task-notification>/;
const NOTE_SUMMARY = /<summary>([\s\S]*?)<\/summary>/;
// The app's own agents write theirs in either language (agentSummary in modelText.ts); the CLI's stay English.
const NOTE_WHO = /^(Agent|Claude agent|Codex agent|Agente Claude|Agente Codex|Background command|Monitor event:) "([\s\S]+?)"(?=\s+(?:\(|completed|failed|finished|was|is)\b|\s*$)/;
export function wakeOfSummary(summary: string): Wake | null {
  const s = summary.trim();
  if (!s) return null;
  const m = NOTE_WHO.exec(s);
  if (!m) return { via: null, name: oneLine(s, 80) };
  return { via: m[1] === 'Background command' ? 'command' : m[1] === 'Monitor event:' ? 'monitor' : 'agent', name: oneLine(m[2], 80) };
}
export function wakeOfNote(text: string): Wake | null {
  const s = NOTE_SUMMARY.exec(text.slice(0, 2000))?.[1];
  return s ? wakeOfSummary(s) : null;
}
// A whole reply that says nothing: empty, or the filler the CLI (or a model copying it) writes for a turn with no answer.
const PLACEHOLDERS = new Set(['no response requested', 'no response needed', 'no response required', '(no content)', 'nothing to add']);
export const PLACEHOLDER_MAX = 40;
export function isPlaceholder(text: string) {
  const t = text.trim();
  return !t || (t.length <= PLACEHOLDER_MAX && PLACEHOLDERS.has(t.toLowerCase().replace(/[.!]+$/, '')));
}
// A typed /command is stored as tags; shown again as the user typed it.
const CMD_NAME = /<command-name>\/?([^<]+)<\/command-name>/;
const CMD_ARGS = /<command-args>([\s\S]*?)<\/command-args>/;
export function slashOf(text: string) {
  const name = CMD_NAME.exec(text)?.[1]?.trim();
  if (!name) return null;
  const args = CMD_ARGS.exec(text)?.[1]?.trim();
  return `/${name}${args ? ` ${args}` : ''}`;
}
