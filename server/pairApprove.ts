import { say } from './modelText.ts';
import { APPROVAL_BATCH, APPROVAL_CHARS, approvalFits, approvalText } from './sessionText.ts';
import { pinPermissions } from './commanderWatch.ts';
import { destructive, type AskFacts } from './destructive.ts';
import type { PinnedAsk } from './protocol.ts';
import type { Session } from './session.ts';

// A pin under auto-approve: being checked, queued for the controller, with it since its turn-end count was turn (gen: the
// target's switch generation then), held by the checker, left by the controller, or returned when that turn ended unanswered.
type Review =
  | { state: 'checking' | 'returned' } | { state: 'queued'; facts?: AskFacts } | { state: 'reviewing'; turn: number; gen: number }
  | { state: 'held' | 'left'; why: string };
export type Decision = 'allow' | 'deny' | 'leave';

type Host = {
  get(id: string): Session | undefined;
  owner(target: string): string | undefined;
  // The folders a session may write in: its own and its worktree.
  roots(s: Session): string[];
  // A mark moved outside a roster change: the controller's pair rows follow.
  changed(controller: string): void;
};

// Auto-approve for a controller's paired targets: off by default, per target, in memory only so a restart starts it off.
// Asks that pass the destructive checker go to the controller's model, which answers with permission_answer.
export class PairApprove {
  private on = new Set<string>();
  private gen = new Map<string, number>();
  private pins = new Map<string, PinnedAsk>();
  private review = new Map<string, Review>();
  private host: Host;
  constructor(host: Host) { this.host = host; }

  isOn(target: string) { return this.on.has(target); }

  set(target: string, on: boolean) {
    if (on) this.on.add(target);
    else this.on.delete(target);
    this.gen.set(target, (this.gen.get(target) ?? 0) + 1);
    for (const key of this.review.keys()) if (key.startsWith(target + ' ')) this.review.delete(key);
    this.tick();
  }

  forget(target: string) { if (this.on.has(target)) this.set(target, false); }

  // Runs on every roster change.
  tick() {
    const pins = new Map<string, PinnedAsk>();
    for (const target of this.on) {
      const s = this.host.get(target);
      if (s && this.host.owner(target)) pinPermissions(s, pins, this.pins);
    }
    this.pins = pins;
    for (const k of this.review.keys()) if (!pins.has(k)) this.review.delete(k);
    for (const [key, p] of pins) {
      const controller = this.controllerOf(p);
      const r = this.review.get(key);
      if (r?.state === 'reviewing' && controller && !controller.turnRunning && controller.ends > r.turn) this.review.set(key, { state: 'returned' });
      if (r) continue;
      this.review.set(key, { state: 'checking' });
      const gen = this.gen.get(p.ask.sessionId);
      const s = this.host.get(p.ask.sessionId);
      const facts = s?.askCards.get(p.ask.id)?.facts;
      const done = (why: string | null) => {
        if (this.gen.get(p.ask.sessionId) !== gen || this.review.get(key)?.state !== 'checking') return;
        this.review.set(key, why ? { state: 'held', why } : { state: 'queued', facts });
        this.dispatch();
        this.mark(p);
      };
      const check = async () => {
        if (!s) return 'Its session is not open';
        return (await destructive(facts, this.host.roots(s))) ?? (approvalFits(p, facts) ? null : 'Too long to show in full');
      };
      void check().then(done, (err: Error) => done(`Could not be checked: ${err.message}`));
    }
    this.dispatch();
  }

  private controllerOf(p: PinnedAsk) {
    const id = this.host.owner(p.ask.sessionId);
    return id ? this.host.get(id) : undefined;
  }

  // Each idle controller gets its queued asks in one message, within APPROVAL_BATCH asks and APPROVAL_CHARS characters.
  private dispatch() {
    const batches = new Map<Session, { pin: PinnedAsk; facts?: AskFacts }[]>();
    const sizes = new Map<Session, number>();
    for (const [key, r] of this.review) {
      const pin = this.pins.get(key);
      const controller = pin && this.controllerOf(pin);
      if (r.state !== 'queued' || !pin || !controller || controller.turnRunning) continue;
      const batch = batches.get(controller) ?? [];
      const size = (sizes.get(controller) ?? 0) + approvalText([{ pin, facts: r.facts }]).length;
      if (batch.length && (batch.length >= APPROVAL_BATCH || size > APPROVAL_CHARS)) continue;
      sizes.set(controller, size);
      batches.set(controller, [...batch, { pin, facts: r.facts }]);
    }
    for (const [controller, batch] of batches) {
      for (const { pin } of batch) this.review.set(pin.id, { state: 'reviewing', turn: controller.ends, gen: this.gen.get(pin.ask.sessionId) ?? 0 });
      controller.send(approvalText(batch), [], [], [], false, undefined, undefined, [], { sessionId: batch[0].pin.ask.sessionId, role: 'approval', actor: 'agent' });
    }
  }

  // permission_answer from the controller's main thread. Only an ask handed to it in this generation of the target's switch,
  // during the turn that followed, can be answered; the checker runs again here. Allow and deny take the user's buttons' path,
  // never "always allow".
  async answer(controller: string, target: string, askId: string, decision: Decision, reason: string) {
    const key = `${target} ${askId}`;
    const gen = this.gen.get(target);
    const ready = () => {
      if (!this.on.has(target) || this.gen.get(target) !== gen || this.host.owner(target) !== controller) throw new Error(say('Auto-approve is off for that session or was switched since, so the user answers this ask. Do not answer it.', 'A aprovação automática está desligada para essa sessão ou foi trocada desde então, então quem responde a este pedido é o usuário. Não responda.'));
      const s = this.host.get(target);
      const a = s?.askCards.get(askId);
      if (!s || !a?.card || !this.pins.has(key)) throw new Error(say('That ask is no longer waiting: the user or its session settled it.', 'Esse pedido não está mais esperando: o usuário ou a sessão dele o resolveu.'));
      const r = this.review.get(key);
      if (r?.state !== 'reviewing' || r.gen !== gen) throw new Error(say('That ask was not handed to you in this turn, so it stays with the user.', 'Esse pedido não foi entregue a você neste turno, então fica com o usuário.'));
      return { s, a };
    };
    const { s, a } = ready();
    const why = await destructive(a.facts, this.host.roots(s));
    ready();
    const pin = this.pins.get(key)!;
    if (why) {
      this.review.set(key, { state: 'held', why });
      this.mark(pin);
      throw new Error(`${why}. ${say('It stays with the user.', 'Ele fica com o usuário.')}`);
    }
    if (decision === 'leave') {
      this.review.set(key, { state: 'left', why: reason });
      this.mark(pin);
      return say('Left with the user; its pin shows your reason.', 'Deixado com o usuário; o pin dele mostra o seu motivo.');
    }
    s.answerPermission(askId, decision === 'allow', decision === 'deny' ? { feedback: `${say('Denied by the controlling session under auto-approve', 'Negado pela sessão controladora, na aprovação automática')}: ${reason}` } : undefined);
    if (s.askCards.has(askId)) throw new Error(say('That ask is no longer waiting.', 'Esse pedido não está mais esperando.'));
    return decision === 'allow' ? say('Allowed.', 'Permitido.') : say('Denied; the session was told your reason.', 'Negado; a sessão foi informada do seu motivo.');
  }

  // A target's pins with their auto-approve state; checking and queued both read as queued.
  flag(pins: PinnedAsk[]): PinnedAsk[] {
    return pins.map((p) => {
      const r = this.review.get(p.id);
      if (!r || r.state === 'returned') return p;
      return { ...p, auto: r.state === 'checking' ? 'queued' : r.state, ...('why' in r ? { why: r.why } : {}) };
    });
  }

  private mark(p: PinnedAsk) {
    const controller = this.host.owner(p.ask.sessionId);
    if (controller) this.host.changed(controller);
  }
}
