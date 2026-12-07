import type { SDKMessage, SDKRateLimitInfo } from '@anthropic-ai/claude-agent-sdk';
import type { ServerEvent } from '../protocol.ts';
import { APP_TOOLS, STREAMED, VISUAL_TOOL, describeTool, parsePartial, type ToolLog } from '../tools.ts';
import { connectFor } from '../connect.ts';
import { tr } from '../i18n.ts';
import { localOutput } from '../commands.ts';
import { isPlaceholder } from '../text.ts';
import { tuning } from '../profile.ts';
import { guard } from './util.ts';
import type { AdvisorCalls } from './advisor.ts';
import type { CacheCreation } from './handoff.ts';
import type { WorkRoots } from './workRoots.ts';

type Streaming = { id: string; name: string; json: string; timer: ReturnType<typeof setTimeout> | null };
type Thought = { id: string; index: number; since: number; text: string; pending: string; end?: number; matched?: boolean };

const LOCAL_SEEN_MAX = 200;
// Visuals and prototypes are never parsed while they stream: their HTML is not shown until done, so the card only counts KB.
const WRITING: Record<string, string> = { [VISUAL_TOOL]: 'Writing a visual', [APP_TOOLS.prototype]: 'Writing a prototype' };
// The building card waits for this much input, so a short call (a from_check show) goes straight to its card.
const BUILD_MIN = 1024;
export type ResultMessage = Extract<SDKMessage, { type: 'result' }>;
export type SystemMessage = Extract<SDKMessage, { type: 'system' }>;

export type StreamHost = {
  accountId: string;
  cwd: string;
  tools: ToolLog;
  workRoots: WorkRoots;
  // A phone turn holds the stream until its prompt is read.
  intercept: (m: SDKMessage) => boolean;
  track: (m: SDKMessage) => void;
  lifecycle: (uuid: string | undefined, state: string | undefined) => void;
  openTurn: () => void;
  // A main-thread request started, with the cache writes its usage reports.
  cacheUsed: (creation: CacheCreation) => void;
  showReasoning: () => boolean;
  // A streamed chunk of the main reply.
  replyDelta: (id: string, delta: string) => void;
  // A whole text block that never streamed; delta is what the chat shows.
  replyText: (id: string, text: string, delta: string, synthetic: boolean) => void;
  activity: (text: string) => void;
  push: (e: ServerEvent) => void;
  touch: () => void;
  // Every tool_use in an assistant message, subagents' included.
  toolSeen: (id: string, name: string, input: unknown) => void;
  mainToolCall: (id: string, name: string, input: unknown) => void;
  dropLogPartials: (id: string) => void;
  toolResult: (id: string, content: unknown, isError: boolean) => void;
  // A mod rewrote this main-thread tool result.
  toolRewritten: (id: string) => void;
  result: (m: ResultMessage) => void;
  rateLimit: (info: SDKRateLimitInfo) => void;
  system: (m: SystemMessage) => void;
  advisor: AdvisorCalls;
};

// The Claude CLI's message stream: streamed text and tool input, assistant blocks and tool results; turn ends and system events go back to the core.
export class Stream {
  private host: StreamHost;
  // Message ids of this turn whose text came as deltas; cleared at turn end.
  private streamedIds = new Set<string>();
  private currentMsgId: string | null = null;
  private streaming = new Map<number, Streaming>();
  private lastPartial = new Map<string, string>();
  private thought: Thought | null = null;
  private thoughtTimer: ReturnType<typeof setTimeout> | null = null;
  // A compaction re-sends kept local command output under the same uuid, often turns later; capped at LOCAL_SEEN_MAX.
  private localSeen = new Set<string>();

  constructor(host: StreamHost) {
    this.host = host;
  }

  handle(m: SDKMessage) {
    const h = this.host;
    if (h.intercept(m)) return;
    h.track(m);
    const life = m as unknown as { type: string; command_uuid?: string; state?: string };
    if (life.type === 'command_lifecycle') return h.lifecycle(life.command_uuid, life.state);
    switch (m.type) {
      case 'stream_event': {
        if (m.parent_tool_use_id) return;
        const ev = m.event;
        if (ev.type === 'message_start') {
          this.currentMsgId = ev.message.id;
          this.stop();
          h.openTurn();
          h.cacheUsed(ev.message.usage?.cache_creation);
        } else if (ev.type === 'content_block_start' && ev.content_block.type === 'thinking' && this.currentMsgId && h.showReasoning()) {
          const since = Date.now();
          const id = `${this.currentMsgId}:thinking:${ev.index}`;
          this.thought = { id, index: ev.index, since, text: '', pending: ev.content_block.thinking };
          this.flushThought();
        } else if (ev.type === 'content_block_delta' && ev.delta.type === 'thinking_delta') {
          const t = this.thought;
          if (!t || t.index !== ev.index || t.end || !ev.delta.thinking) return;
          t.pending += ev.delta.thinking;
          this.thoughtTimer ??= setTimeout(() => guard('thinking flush', () => this.flushThought()), tuning().flushMs);
        } else if (ev.type === 'content_block_delta' && ev.delta.type === 'text_delta' && this.currentMsgId) {
          this.streamedIds.add(this.currentMsgId);
          h.replyDelta(`${this.currentMsgId}:${ev.index}`, ev.delta.text);
        } else if (ev.type === 'content_block_start' && ev.content_block.type === 'server_tool_use' && ev.content_block.name === 'advisor') {
          h.advisor.start(ev.content_block.id);
        } else if (ev.type === 'message_delta') {
          const its = (ev.usage as { iterations?: unknown } | null)?.iterations;
          if (Array.isArray(its)) h.advisor.usage(its);
        } else if (ev.type === 'content_block_start' && ev.content_block.type === 'tool_use' && STREAMED.has(ev.content_block.name)) {
          const b = ev.content_block;
          this.streaming.set(ev.index, { id: b.id, name: b.name, json: '', timer: null });
          if (!WRITING[b.name]) this.partial(b.id, h.tools.call(b.id, b.name, {}, true));
          h.activity(WRITING[b.name] ?? describeTool(h.cwd, b.name, {}));
        } else if (ev.type === 'content_block_delta' && ev.delta.type === 'input_json_delta') {
          const st = this.streaming.get(ev.index);
          if (!st) return;
          st.json += ev.delta.partial_json;
          st.timer ??= setTimeout(() => guard('partial input', () => {
            st.timer = null;
            if (this.streaming.get(ev.index) !== st) return;
            if (WRITING[st.name]) {
              if (st.json.length >= BUILD_MIN) this.partial(st.id, h.tools.building(st.id, st.name, Math.floor(st.json.length / 1024)));
              return;
            }
            const input = parsePartial(st.json);
            if (input && typeof input === 'object') this.partial(st.id, h.tools.call(st.id, st.name, input, true));
          }), tuning().partialMs);
        } else if (ev.type === 'content_block_stop') {
          if (this.thought?.index === ev.index) this.finishThought(this.thought);
          const st = this.streaming.get(ev.index);
          if (st?.timer) clearTimeout(st.timer);
          this.streaming.delete(ev.index);
        }
        return;
      }
      case 'assistant': {
        h.touch();
        for (const block of m.message.content) {
          if (block.type !== 'tool_use') continue;
          h.workRoots.toolCall(block.id, block.name, block.input);
          h.toolSeen(block.id, block.name, block.input);
          if (m.parent_tool_use_id) h.tools.subCall(block.id, block.name, block.input);
        }
        if (m.parent_tool_use_id) return;
        if (m.message.model !== '<synthetic>') h.openTurn();
        // The CLI's own text says to run /login, which this app has no use for; a fresh check shows the sign-in gate instead.
        const signedOut = m.error === 'authentication_failed';
        if (signedOut) {
          if (h.accountId !== 'main') return connectFor(h.accountId).expired();
          void connectFor(h.accountId).recheck();
          h.push({ type: 'error', message: tr('Claude is signed out or its sign-in expired. Sign in again from Settings › Account.') });
        } else if (m.error) h.push({ type: 'error', message: `Assistant error: ${m.error}` });
        const msg = m.message;
        for (const [index, block] of msg.content.entries()) {
          if (signedOut && block.type === 'text') continue;
          if (block.type === 'tool_use') {
            this.dropPartials(block.id);
            h.mainToolCall(block.id, block.name, block.input);
          } else if (block.type === 'server_tool_use' && block.name === 'advisor') h.advisor.start(block.id);
          else if (block.type === 'advisor_tool_result') h.advisor.result(block.tool_use_id, block.content);
          else if (block.type === 'thinking' && h.showReasoning()) {
            const t = this.thought;
            if (t && !t.matched && this.currentMsgId === msg.id) {
              t.matched = true;
              this.finishThought(t, block.thinking);
            } else if (block.thinking.trim()) {
              h.push({ type: 'thinking', id: `${m.uuid}:thinking:${index}`, text: block.thinking });
            }
          } else if (block.type === 'text' && !this.streamedIds.has(msg.id)) {
            const synthetic = msg.model === '<synthetic>';
            if (synthetic && this.localSeen.has(m.uuid)) continue;
            // The CLI's filler for a turn that never answered; it arrives with the next prompt, after the quiet notice.
            if (synthetic && isPlaceholder(block.text)) continue;
            if (synthetic) {
              this.localSeen.add(m.uuid);
              if (this.localSeen.size > LOCAL_SEEN_MAX) this.localSeen.delete(this.localSeen.values().next().value!);
            }
            // Fallback for text that never arrived as deltas. <synthetic> marks a local command's output (/usage, /context), not a model reply.
            h.replyText(`${msg.id}:${m.uuid}`, block.text, synthetic ? localOutput(block.text) : block.text, synthetic);
          }
        }
        return;
      }
      case 'user': {
        if (!Array.isArray(m.message.content)) return;
        for (const b of m.message.content) {
          if (b.type !== 'tool_result') continue;
          h.workRoots.toolResult(b.tool_use_id, !!b.is_error);
          // A subagent's results draw nothing; only its visual checks are kept for the main's from_check.
          if (m.parent_tool_use_id) h.tools.subResult(b.tool_use_id, b.content);
          else h.toolResult(b.tool_use_id, b.content, !!b.is_error);
        }
        // Not in the SDK types yet: set when a mod's session.append hook changed a result before Claude read it.
        const meta = (m as { tool_result_meta?: { id?: string; rewritten_by_plugin?: boolean }[] }).tool_result_meta;
        if (!m.parent_tool_use_id && Array.isArray(meta)) for (const r of meta) if (r.rewritten_by_plugin && r.id) h.toolRewritten(r.id);
        return;
      }
      case 'tool_progress':
        // Long calls report what they run; the main thread's goes to the live line, with the time once it passes a minute.
        if (m.parent_tool_use_id || !m.description) return;
        return h.activity(m.elapsed_time_seconds >= 60 ? `${m.description} · ${Math.floor(m.elapsed_time_seconds / 60)}m` : m.description);
      case 'result':
        h.advisor.turnEnd(m.modelUsage);
        return h.result(m);
      case 'rate_limit_event':
        h.advisor.rateLimit(m.rate_limit_info);
        return h.rateLimit(m.rate_limit_info);
      case 'system':
        if (m.subtype === 'permission_denied') h.workRoots.toolResult(m.tool_use_id, true);
        return h.system(m);
    }
  }

  private flushThought() {
    if (this.thoughtTimer) clearTimeout(this.thoughtTimer);
    this.thoughtTimer = null;
    const t = this.thought;
    if (!t) return;
    const delta = t.pending;
    t.pending = '';
    if (!delta && t.text) return;
    t.text += delta;
    this.host.push({ type: 'thinking-delta', id: t.id, delta, since: t.since });
  }

  private finishThought(t: Thought, text?: string) {
    if (this.thoughtTimer) clearTimeout(this.thoughtTimer);
    this.thoughtTimer = null;
    const full = text || (t.text + t.pending);
    t.pending = '';
    if (t.end && full === t.text) return;
    t.text = full;
    t.end ??= Date.now();
    this.host.push({ type: 'thinking', id: t.id, text: full, since: t.since, end: t.end });
  }

  // A streaming rich tool's input so far; replaced in the log by the final call.
  private partial(id: string, ev: Extract<ServerEvent, { type: 'tool' }> | null) {
    if (!ev) return;
    // Unchanged frames are not resent; a building card changes once per KB.
    const json = JSON.stringify(ev);
    if (this.lastPartial.get(id) === json) return;
    this.lastPartial.set(id, json);
    this.host.push(ev);
  }

  private dropPartials(id: string) {
    for (const [k, st] of this.streaming) {
      if (st.id !== id) continue;
      if (st.timer) clearTimeout(st.timer);
      this.streaming.delete(k);
    }
    this.host.dropLogPartials(id);
    this.lastPartial.delete(id);
  }

  stop() {
    if (this.thought) this.finishThought(this.thought);
    this.thought = null;
    for (const st of this.streaming.values()) if (st.timer) clearTimeout(st.timer);
    this.streaming.clear();
  }

  // Calls still streaming their input; they never get a result of their own.
  partialIds() {
    return this.lastPartial.keys();
  }

  // Turn end: a message's deltas and its assistant blocks never span two turns.
  turnEnded() {
    // Work-root tool calls stay pending past the turn: a subagent's result can land after it (the map is capped).
    this.lastPartial.clear();
    this.streamedIds.clear();
  }
}
