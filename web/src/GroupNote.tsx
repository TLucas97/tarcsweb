import { tr, trx, locale } from './i18n.ts';
import type { GroupState, SessionOrigin } from '../../server/protocol.ts';
import { openText } from './Focus.tsx';
import { send } from './socket.ts';
import { useStore } from './store.ts';

type S = ReturnType<typeof useStore.getState>;

const groupOf = (s: S, id: string | null) => (id ? s.groups.find((g) => g.main.id === id || g.children.some((m) => m.id === id)) : undefined);

// An open tab's name, else a group member's last known one.
function nameOf(s: Pick<S, 'roster' | 'groups'>, id: string) {
  const open = s.roster.find((r) => r.id === id);
  if (open) return open.name;
  for (const g of s.groups) for (const m of [g.main, ...g.children]) if (m.id === id || m.savedId === id) return m.name;
  return null;
}

// Entries start with their author's session id; the reader shows the member's name instead.
const named = (text: string, g: GroupState | undefined) =>
  text.replace(/^\[([^\]\n]+)\] /gm, (_tag, id: string) => {
    const m = g && [g.main, ...g.children].find((x) => x.id === id || x.savedId === id);
    return `**${m?.name ?? tr('Former session')}:** `;
  });

// Agents break lines with a single newline, which Markdown would fold into one paragraph.
const breaks = (text: string) => text.replace(/([^\n])\n(?=[^\n])/g, '$1  \n');
const read = (text: string, g: GroupState | undefined, from: Element) => openText({ paste: breaks(named(text, g)), md: true, label: tr('Shared group summary') }, from);

// The session menu's request opens the reader when the answer lands, wherever the conversation is scrolled.
let asked: string | null = null;
export function readGroupSummary(id: string) {
  if (!send({ type: 'group-read', sessionId: id })) return void useStore.setState({ notice: tr('Not connected'), noticeInfo: false });
  asked = id;
}
useStore.subscribe((s, prev) => {
  const got = s.groupSummary;
  if (!asked || !got || got === prev.groupSummary || got.sessionId !== asked) return;
  asked = null;
  useStore.setState({ groupSummary: null });
  if (!got.text) return void useStore.setState({ notice: tr('The shared summary is empty'), noticeInfo: true });
  const from = document.querySelector('.conv');
  if (from) read(got.text, groupOf(s, got.sessionId), from);
});

export const GroupIcon = () => (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="2" y="1.8" width="7.5" height="4" rx="1.2" /><path d="M4.5 5.8v6.7H8M4.5 8.5H8" /><rect x="8" y="7" width="6" height="3" rx="1" /><rect x="8" y="11" width="6" height="3" rx="1" />
  </svg>
);

const ROLE = { main: [tr('main session'), tr('the main session')], child: [tr('sub-session'), tr('a sub-session')], peer: [tr('session'), tr('another session')] } as const;

// A message another session sent here, named after that session; the tooltip says who wrote it.
export function OriginTag({ origin }: { origin: SessionOrigin }) {
  const roster = useStore((s) => s.roster);
  const groups = useStore((s) => s.groups);
  const name = nameOf({ roster, groups }, origin.sessionId);
  if (origin.role === 'call') return <span className="rc-from" title={tr('Sent from a voice call')}>{tr('From voice call')}</span>;
  if (origin.role === 'commander') return <span className="rc-from" title={tr(origin.actor === 'user' ? 'You sent this from the commander session' : 'The commander session sent this')}>{tr('From commander')}</span>;
  if (origin.role === 'delegated') return <span className="rc-from" title={tr('The app sent this when a session the commander gave work to ended its turn')}>{trx('Task ended in {session}', { session: <b dir="auto">{name ?? tr('a closed session')}</b> })}</span>;
  if (origin.role === 'approval') return <span className="rc-from" title={tr('Auto-approve is on: the app sent these asks from other sessions for the commander to answer')}>{tr('Asks for auto-approve')}</span>;
  if (origin.role === 'consult') return <span className="rc-from" title={tr('You asked about a permission waiting in this session')}>{trx('About an ask in {session}', { session: <b dir="auto">{name ?? tr('a closed session')}</b> })}</span>;
  const [kind, unnamed] = ROLE[origin.role];
  const where = name ?? unnamed;
  return (
    <span className="rc-from" title={tr(origin.actor === 'user' ? 'You sent this from {session}' : 'The agent in {session} sent this', { session: where })}>
      {name ? trx('From {kind} {name}', { kind, name: <b dir="auto">{name}</b> }) : tr('From {session}', { session: unnamed })}
    </span>
  );
}

// Under the newest row: what the group added while the main session was away, and the cleanup notice.
export function GroupNote() {
  const current = useStore((s) => s.current);
  const roster = useStore((s) => s.roster);
  const groups = useStore((s) => s.groups);
  const gid = roster.find((r) => r.id === current)?.group?.id;
  const group = groups.find((g) => g.id === gid);
  const summary = useStore((s) => (s.groupSummary?.sessionId === s.current ? s.groupSummary.text : ''));
  if (!group) return null;
  const first = summary && named(summary, group).split('\n').find((l) => l.trim())?.replace(/\*\*/g, '');
  return (
    <>
      {summary && (
        <div className="hon">
          <span className="hon-ic"><GroupIcon /></span>
          <div className="hon-txt">
            <span className="hon-t"><b>{tr('Shared summary')}</b><span dir="auto">{first}</span></span>
            <small>{tr('Added since you last read it')}</small>
          </div>
          <button
            type="button" className="hon-open"
            onClick={(e) => {
              read(summary, group, e.currentTarget.closest('.hon') ?? e.currentTarget);
              useStore.setState({ groupSummary: null });
            }}
          >
            {tr('Read##verb')}
          </button>
        </div>
      )}
      {group.cleanupNotice && group.cleanupAt !== null && (
        <div className="hon gn-clean">
          <span className="hon-ic"><GroupIcon /></span>
          <div className="hon-txt">
            <span className="hon-t"><b>{tr('Group cleanup')}</b><span>{new Date(group.cleanupAt).toLocaleDateString(locale, { month: 'short', day: 'numeric' })}</span></span>
            <small>{tr('Removes the group and its shared summary, not its sessions')}</small>
          </div>
          <button type="button" className="hon-open" onClick={() => send({ type: 'group-keep', groupId: group.id })}>{tr('Keep group')}</button>
        </div>
      )}
    </>
  );
}
