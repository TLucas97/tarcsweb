import { Suspense, lazy, useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import type { Attachment, PairBrief, PairOpen } from '../../server/protocol.ts';
import { Folded } from './AgentChat.tsx';
import { FileChip } from './Composer.tsx';
import { useAnswering } from './answering.ts';
import { useAutosize } from './autosize.ts';
import { Check, Chev, ExtIcon, PairIcon, XIcon, baseName } from './bits.tsx';
import { openText } from './Focus.tsx';
import { tr, trx } from './i18n.ts';
import { Led } from './led.tsx';
import { roveMenu } from './Menus.tsx';
import { answerDraft, controlsOf, editDraft, openPeer, retargetDraft, summaryOf, useDraftEdits, usePeer } from './pairing.ts';
import { ChunkGuard } from './Stale.tsx';
import { currentSummary, useStore, type Item } from './store.ts';
import { inTauri } from './tauri.ts';
import { useSetup } from './setup.ts';

const NewLinkedPop = lazy(() => import('./PairOpen.tsx').then((m) => ({ default: m.NewLinkedPop })));

// The server's limit for one message.
const TEXT_MAX = 16_000;

// A message the agent wrote for a paired session: the user edits and sends it, then it shows what became of it.
export function PairDraftCard({ item }: { item: Extract<Item, { kind: 'pair-draft' }> }) {
  // One that was already answered when the row mounted (history) shows without the entrance.
  const [fresh] = useState(item.draft.state === 'pending');
  if (item.draft.state === 'pending') return <Pending item={item} />;
  const { state, text, files, error } = item.draft;
  if (state === 'discarded') return null;
  if (item.draft.auto) return <AutoRow id={item.id} target={item.draft.target} saved={item.draft.name} opened={!!item.draft.open} state={state} text={text} files={files} error={error} />;
  return <Sent id={item.id} target={item.draft.target} saved={item.draft.name} state={state} text={text} files={files} error={error} fresh={fresh} />;
}

const Files = ({ files }: { files?: Attachment[] }) => !!files?.length && <div className="pair-files">{files.map((f, i) => <FileChip key={i} file={f} />)}</div>;

// What the agent says the draft covers, so the user checks it against the conversation before sending.
function Brief({ brief }: { brief?: PairBrief }) {
  if (!brief) return null;
  return (
    <div className="pair-brief">
      <section><h4>{tr('Covers')}</h4><ul>{brief.points.map((p, i) => <li key={i} dir="auto">{p}</li>)}</ul></section>
      {brief.skills.length > 0 && <section><h4>{tr('Skills')}</h4><ul>{brief.skills.map((s, i) => <li key={i} dir="auto"><b>{s.name}</b> {s.why}</li>)}</ul></section>}
      <section><h4>{tr('Skill search')}</h4><p dir="auto">{brief.search}</p></section>
      {brief.added.length > 0 && <section className="add"><h4>{tr('Added by the agent')}</h4><ul>{brief.added.map((a, i) => <li key={i} dir="auto">{a}</li>)}</ul></section>}
    </div>
  );
}

// Where a drafted paired session will open; the user sees it before the send opens it.
function Opens({ open }: { open?: PairOpen }) {
  if (!open) return null;
  return (
    <dl className="pair-open">
      <dt>{tr('Folder')}</dt><dd dir="auto">{open.folder}</dd>
      <dt>{tr('Model')}</dt><dd>{open.model} · {open.effort}</dd>
      <dt>{tr('Worktree')}</dt><dd>{tr(open.worktree ? 'New worktree' : 'Same folder')}</dd>
      <dt>{tr('Request')}</dt><dd dir="auto">{open.instruction}</dd>
    </dl>
  );
}

// "{n} points · {m} images · {k} files", from the brief and the attachments.
function counts(brief: PairBrief | undefined, files: Attachment[] | undefined) {
  const n = brief?.points.length ?? 0;
  const img = files?.filter((f) => f.kind === 'image').length ?? 0;
  const other = (files?.length ?? 0) - img;
  return [
    n > 0 && tr(n === 1 ? '{n} point' : '{n} points', { n }),
    img > 0 && tr(img === 1 ? '{n} image' : '{n} images', { n: img }),
    other > 0 && tr(other === 1 ? '{n} file' : '{n} files', { n: other }),
  ].filter(Boolean).join(' · ');
}

// "To · {name} ▾": the other sessions this controller controls. On an open draft it opens the folder and model popover.
function ToChip({ id, controller, target, name, open, sending }: { id: string; controller: string; target: string; name: string; open?: PairOpen; sending: boolean }) {
  const btn = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const menuId = useId();
  const [editing, setEditing] = useState(false);
  const others = useStore((s) => controlsOf(currentSummary(s))).filter((t) => t !== target);
  const roster = useStore((s) => s.roster);
  useEffect(() => {
    const p = menu.current;
    if (!p) return;
    const place = (e: Event) => {
      if ((e as ToggleEvent).newState !== 'open') return;
      const r = btn.current!.getBoundingClientRect();
      p.style.left = `${r.left}px`;
      p.style.top = `${r.bottom + 6}px`;
    };
    const focus = (e: Event) => (e as ToggleEvent).newState === 'open' && p.querySelector<HTMLElement>('.mi')?.focus({ preventScroll: true });
    p.addEventListener('beforetoggle', place);
    p.addEventListener('toggle', focus);
    return () => { p.removeEventListener('beforetoggle', place); p.removeEventListener('toggle', focus); };
  }, []);
  const label: ReactNode = open ? tr('New linked session · {folder}', { folder: baseName(open.folder) }) : trx('To · {name}', { name: <b dir="auto">{name}</b> });
  const canMove = open ? !sending : !sending && others.length > 0;
  return (
    <>
      <button
        ref={btn} type="button" className="pair-to" disabled={!canMove} aria-label={tr('Change destination')} title={tr('Change destination')}
        {...(open ? { 'aria-expanded': editing, onClick: () => setEditing(!editing) } : { popoverTarget: menuId, 'aria-haspopup': 'menu' as const })}
      >
        <PairIcon /><span className="n">{label}</span>{canMove && <Chev />}
      </button>
      {!open && (
        <div ref={menu} id={menuId} className="pop mpop ctx pair-to-pop" popover="auto" role="menu" aria-label={tr('Change destination')} onKeyDown={(e) => roveMenu(e)}>
          {others.map((t) => (
            <button key={t} type="button" className="mi" role="menuitem" onClick={() => { menu.current!.hidePopover(); retargetDraft(controller, id, { target: t }); }}>
              <span className="nm2" dir="auto">{roster.find((r) => r.id === t)?.name ?? t}</span>
              <span className="side"><span className="ck"><Check /></span></span>
            </button>
          ))}
        </div>
      )}
      {open && editing && (
        <ChunkGuard><Suspense fallback={null}>
          <NewLinkedPop anchor={btn} sessionId={controller} initial={open} onSave={(v) => retargetDraft(controller, id, { open: v })} onClose={() => setEditing(false)} />
        </Suspense></ChunkGuard>
      )}
    </>
  );
}

function Pending({ item }: { item: Extract<Item, { kind: 'pair-draft' }> }) {
  const { id, draft } = item;
  const current = useStore((s) => s.current);
  const { row, name = draft.name, account: peerAccount = draft.account } = usePeer(draft.target);
  const openIn = draft.open?.account;
  const openAccount = useSetup((s) => (openIn ? s.accounts?.find((a) => a.id === openIn)?.name : undefined)) ?? openIn;
  const account = draft.open ? openAccount : peerAccount;
  const text = useDraftEdits((s) => s[id]) ?? draft.text;
  const sending = useAnswering((s) => !!s.ids[id]);
  const [more, setMore] = useState(false);
  const [editing, setEditing] = useState(false);
  const details = useId();
  const busy = row?.state === 'working' || row?.state === 'waiting';
  const submit = () => {
    if (!current || !text.trim()) return;
    setEditing(false);
    answerDraft(current, id, text.trim());
  };
  // Keeps Enter and Esc here from also answering a permission or stopping the turn.
  const onKey = (e: KeyboardEvent) => {
    e.stopPropagation();
    if (inTauri() && (e.nativeEvent.keyCode === 229 || e.key === 'Process')) return;
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && !e.nativeEvent.isComposing) (e.preventDefault(), submit());
  };
  const count = counts(draft.brief, draft.files);
  return (
    <form className="frame pair-card pair-light" data-id={id} onKeyDown={onKey} onSubmit={(e) => (e.preventDefault(), submit())}>
      <div className="pair-dh">
        {current && <ToChip id={id} controller={current} target={draft.target} name={name} open={draft.open} sending={sending} />}
        {account && <span className="pair-acct">{account}</span>}
        {(count || draft.open) && (
          <button type="button" className="pair-cnt" aria-expanded={more} aria-controls={details} onClick={() => setMore(!more)}>{count || tr('Details')}<Chev /></button>
        )}
      </div>
      {editing && !sending
        ? <DraftEditor id={id} text={text} label={tr(draft.open ? 'Handoff' : 'Message')} />
        : <div className="pair-body"><Folded text={text} /></div>}
      {more && <div id={details}><Opens open={draft.open} /><Files files={draft.files} /><Brief brief={draft.brief} /></div>}
      {draft.error && <div className="pair-why" role="status"><b>{tr('Not sent')}</b> {draft.error}</div>}
      <div className="pair-df">
        <button type="button" className="pr-btn" disabled={sending} aria-pressed={editing} onClick={() => setEditing(!editing)}>{tr(editing ? 'Done editing' : 'Edit')}</button>
        <button type="button" className="min" disabled={sending} aria-label={tr('Discard')} title={tr('Discard')} onClick={() => current && answerDraft(current, id, null)}><XIcon /></button>
        <button type="submit" className="go2" disabled={sending || !text.trim()} aria-busy={sending || undefined} data-robot-react="happy">
          {tr(draft.open ? 'Open session' : busy ? 'Queue' : 'Send')} <span aria-hidden="true">↑</span><kbd aria-hidden="true">Ctrl ↵</kbd>
        </button>
      </div>
    </form>
  );
}

// The draft as an editable textarea; mounted only while editing, so autosize hooks onto it.
function DraftEditor({ id, text, label }: { id: string; text: string; label: string }) {
  const area = useRef<HTMLTextAreaElement>(null);
  useAutosize(area, text);
  useEffect(() => area.current?.focus({ preventScroll: true }), []);
  return <textarea ref={area} value={text} maxLength={TEXT_MAX} aria-label={label} onChange={(e) => editDraft(id, e.target.value)} />;
}

function sentLabel(state: 'sent' | 'queued' | 'held' | 'failed', name: string, opened = false) {
  return state === 'failed' ? tr('Not sent') : state === 'held' ? tr("Waiting for {name}'s handoff", { name })
    : opened ? tr('Opened {name}', { name }) : tr(state === 'queued' ? 'Queued for {name}' : 'Sent to {name}', { name });
}

function Sent({ id, target, saved, state, text, files, error, fresh }: {
  id: string; target: string; saved: string; state: 'sent' | 'queued' | 'held' | 'failed'; text: string; files?: Attachment[]; error?: string; fresh: boolean;
}) {
  const { name = saved } = usePeer(target);
  const bad = state === 'failed';
  return (
    <div className={`frame pair-card pair-sent ${state}${fresh ? ' in' : ''}`} data-id={id}>
      <div className="fh" role={fresh ? 'status' : undefined}>
        <PairIcon />
        <span className="n">{sentLabel(state, name)}</span>
        {bad && error && <span className="pair-err">{error}</span>}
      </div>
      <div className="pair-body"><Folded text={text} /></div>
      <Files files={files} />
    </div>
  );
}

// Sent under Autopilot, with no card before: one line that opens to the whole message.
function AutoRow({ id, target, saved, opened, state, text, files, error }: {
  id: string; target: string; saved: string; opened: boolean; state: 'sent' | 'queued' | 'held' | 'failed'; text: string; files?: Attachment[]; error?: string;
}) {
  const { name = saved } = usePeer(target);
  const [open, setOpen] = useState(false);
  const body = useId();
  return (
    <div className={`pair-auto ${state}`} data-id={id}>
      <button type="button" className="pair-auto-h" aria-expanded={open} aria-controls={body} onClick={() => setOpen(!open)}>
        <PairIcon />
        <b className="n">{sentLabel(state, name, opened)}</b>
        <span className="pair-auto-x" dir="auto">{state === 'failed' && error ? error : text.split('\n').find((l) => l.trim())?.replace(/\*\*|`/g, '')}</span>
        <Chev />
      </button>
      {open && <div id={body} className="pair-auto-b"><Folded text={text} /><Files files={files} /></div>}
    </div>
  );
}

// A paired session ended the work one of these messages started: three lines, then the whole report on request.
export function PairResultCard({ item }: { item: Extract<Item, { kind: 'pair-result' }> }) {
  const { name = item.name } = usePeer(item.target);
  const lines = item.summary?.length ? item.summary : summaryOf(item.text);
  const title = tr(item.ok ? '{name} finished' : '{name} stopped', { name });
  return (
    <div className={`frame pair-card pair-res${item.ok ? '' : ' bad'}`} data-id={item.id}>
      <div className="fh">
        <Led size="sm" pattern={item.ok ? 'check' : 'fault'} still />
        <span className="n" dir="auto">{title}</span>
      </div>
      {lines.length > 0 && <ul className="pair-sum">{lines.map((l, i) => <li key={i} dir="auto">{inline(l)}</li>)}</ul>}
      <div className="pair-ra">
        {item.text.trim() && (
          <button type="button" className="pr-btn" onClick={(e) => openText({ paste: breaks(item.text), md: true, label: title }, e.currentTarget.closest('.pair-res') ?? e.currentTarget)}>{tr('Full report')}</button>
        )}
        <button type="button" className="pr-btn" onClick={() => openPeer(item.target)}>{tr('Open session')}<ExtIcon /></button>
      </div>
    </div>
  );
}

// Reports break lines with a single newline, which Markdown would fold into one paragraph.
const breaks = (text: string) => text.replace(/([^\n])\n(?=[^\n])/g, '$1  \n');

// `code` spans in a summary line; the rest stays plain text.
const inline = (line: string) => line.split(/(`[^`]+`)/).map((p, i) => (p.length > 2 && p.startsWith('`') && p.endsWith('`') ? <code key={i}>{p.slice(1, -1)}</code> : p));
