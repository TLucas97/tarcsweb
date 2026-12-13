import { tr } from './i18n.ts';
import { useEffect, useLayoutEffect, useRef, type KeyboardEvent } from 'react';
import { closeSession, deleteSession, deleteWithWorktree, resumeSession, setArchived, togglePin } from './actions.ts';
import { ArchiveIcon, BranchIcon, Check, PairIcon, PencilIcon, TrashIcon, XIcon, useArm } from './bits.tsx';
import { usePins } from './prefs.ts';
import { PhoneIcon, toggleRemote } from './Remote.tsx';
import { LinkIcon, openLink } from './Link.tsx';
import { handoffLive } from './handoff.ts';
import { send } from './socket.ts';
import { setPalette, useStore } from './store.ts';
import { WIDGET_MAX, removeWidget, useWidgets, widgetFor } from './widgets/state.ts';
import { Swatches } from './sessionColor.tsx';
import { readGroupSummary } from './GroupNote.tsx';

const ReloadIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round"><path d="M10.5 6A4.5 4.5 0 1 1 9.2 2.8M10 1v2.4H7.6" /></svg>
);
const WidgetIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round"><rect x="1.2" y="1.8" width="9.6" height="8.4" rx="2" /><path d="M3.6 4.4h4.8M3.6 6.4h2.8" /></svg>
);
const HandoffIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round"><path d="M2.8 1.2h3.9l2.5 2.4v7.2H2.8zM6.6 1.2v2.4h2.6M4.4 6.2h3M4.4 8.2h3" /></svg>
);
const RetitleIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round"><path d="M1.6 3.4h5M1.6 6h3.4M1.6 8.6h2.6M8.8 5.2l.5 1.4 1.4.5-1.4.5-.5 1.4-.5-1.4-1.4-.5 1.4-.5z" /></svg>
);
export const PinIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round"><path d="M4.4 1.2h3.2M5 1.2v3.4L3 6.8h6L7 4.6V1.2M6 6.8v4" /></svg>
);

// past: a closed session shown in the dock; it opens instead of closing and has no inline rename.
export type MenuTarget = { id: string; left: number; top: number; past?: boolean };

export const HistIcon = () => (
  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round"><circle cx="6" cy="6" r="4.6" /><path d="M6 3.6V6l1.6 1.1" /></svg>
);

// Right-click menu for a dock tab; opens below the tab, styled like the composer popovers.
export function SessionMenu({ target, onClose, onRename }: { target: MenuTarget | null; onClose: () => void; onRename: (id: string) => void }) {
  const popRef = useRef<HTMLDivElement>(null);
  const [armed, press] = useArm();

  useLayoutEffect(() => {
    const pop = popRef.current!;
    if (!target) {
      if (pop.matches(':popover-open')) pop.hidePopover();
      return;
    }
    // 272px menu plus a 12px margin, so it never runs off a narrow window.
    pop.style.left = Math.max(12, Math.min(target.left, innerWidth - 284)) + 'px';
    pop.style.top = target.top + 'px';
    if (!pop.matches(':popover-open')) pop.showPopover();
    // Opened beside a sidebar row it can start low on the screen, so it moves up to fit.
    const h = pop.offsetHeight;
    if (target.top + h > innerHeight - 12) pop.style.top = Math.max(12, innerHeight - 12 - h) + 'px';
    pop.querySelector<HTMLElement>('.mi')?.focus({ preventScroll: true });
  }, [target]);

  useEffect(() => {
    const pop = popRef.current!;
    const onToggle = (e: Event) => (e as ToggleEvent).newState === 'closed' && onClose();
    pop.addEventListener('toggle', onToggle);
    return () => pop.removeEventListener('toggle', onToggle);
  }, [onClose]);

  const id = target?.id ?? '';
  const busy = useStore((s) => {
    const r = s.roster.find((x) => x.id === id);
    return !!r && (r.state === 'working' || r.state === 'waiting' || !!r.background);
  });
  // Background agents block a reload but not a handoff, like the automatic one.
  const working = useStore((s) => {
    const r = s.roster.find((x) => x.id === id);
    return !!r && (r.state === 'working' || r.state === 'waiting');
  });
  const handing = useStore((s) => handoffLive(s.maps[id]?.handoff));
  const remote = useStore((s) => s.roster.find((x) => x.id === id)?.remote);
  const remoteOn = !!remote && remote.state !== 'error';
  // Codex tabs have neither; an older server sends no caps.
  const canRemote = useStore((s) => s.roster.find((x) => x.id === id)?.caps?.remote !== false);
  const canHandoff = useStore((s) => s.roster.find((x) => x.id === id)?.caps?.handoff !== false);
  const parent = useStore((s) => s.roster.find((x) => x.id === id)?.parent);
  const branches = useStore((s) => s.roster.find((x) => x.id === id)?.branches);
  const worktree = useStore((s) => s.roster.find((x) => x.id === id)?.worktree);
  const roster = useStore((s) => s.roster);
  const groups = useStore((s) => s.groups);
  const gid = roster.find((x) => x.id === id)?.group?.id;
  const group = groups.find((g) => g.id === gid);
  const isCurrent = useStore((s) => s.current === id);
  const widget = useWidgets((s) => s.list.some((w) => w.id === id));
  const widgetsFull = useWidgets((s) => s.list.length >= WIDGET_MAX);
  const pinned = usePins().includes(id);
  // Another open tab's live link can move to this one when this one has none.
  const links = useStore((s) => s.links);
  const moveFrom = target && !target.past && !links[id]
    ? roster.flatMap((r) => {
      const l = r.id !== id ? links[r.id] : undefined;
      return l?.phase === 'linked' ? [{ from: r.id, peer: l.peer.name }] : [];
    })
    : [];
  const act = (fn: () => void) => () => {
    popRef.current!.hidePopover();
    fn();
  };
  const onDelete = () => {
    if (press(id)) act(() => deleteSession(id))();
  };
  // Closing or archiving a busy session stops its turn and agents, so it takes a second click.
  const guarded = (key: string, fn: () => void) => () => {
    if (!busy || press(key)) act(fn)();
  };
  const closeArmed = !!target && armed === `close:${id}`;
  const archiveArmed = !!target && armed === `archive:${id}`;
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
    e.preventDefault();
    const items = [...popRef.current!.querySelectorAll<HTMLElement>('.mi')];
    const i = items.indexOf(document.activeElement as HTMLElement);
    items[(i + (e.key === 'ArrowDown' ? 1 : items.length - 1)) % items.length]?.focus();
  };
  const isArmed = !!target && armed === id;
  const wtArmed = !!target && armed === `wt:${id}`;
  const groupArmed = !!target && armed === `group:${id}`;
  // Removes the relation and its summary only; every session in it keeps running.
  const onDeleteGroup = () => {
    if (group && press(`group:${id}`)) act(() => send({ type: 'group-delete', groupId: group.id }))();
  };
  const onDeleteWorktree = () => {
    if (press(`wt:${id}`)) act(() => deleteWithWorktree(id))();
  };

  return (
    <div className="pop mpop ctx" popover="auto" ref={popRef} role="menu" aria-label={tr("Session")} data-dock-menu="" onKeyDown={onKeyDown}>
      {target?.past ? (
        <>
          <button className="mi" role="menuitem" onClick={act(() => resumeSession(id))}>
            <span className="nm2"><HistIcon />{tr("Open")}</span><small>{tr("Picks it up where it stopped")}</small>
          </button>
          <button className="mi" role="menuitem" disabled={widgetsFull} onClick={act(() => widgetFor(id, false))}>
            <span className="nm2"><WidgetIcon />{tr("Open as widget")}</span>
            <small>{widgetsFull ? tr('Up to {n} widgets', { n: WIDGET_MAX }) : tr('Reopens it beside this session')}</small>
          </button>
        </>
      ) : (
        <>
          {target && <Swatches id={id} onDone={() => popRef.current!.hidePopover()} />}
          <button className={`mi${closeArmed ? ' danger' : ''}`} role="menuitem" onClick={guarded(`close:${id}`, () => closeSession(id))}>
            <span className="nm2"><XIcon />{tr(closeArmed ? 'Stop and close?' : 'Close')}</span>
            <small>{tr(closeArmed ? 'Click again. Its turn and agents stop' : 'Stops it here; the history stays')}</small>
            <span className="side"><kbd>alt W</kbd></span>
          </button>
          <button className="mi" role="menuitem" onClick={act(() => onRename(id))}>
            <span className="nm2"><PencilIcon />{tr("Rename")}</span><small>{tr("Also renames it in the terminal")}</small>
          </button>
          <button className="mi" role="menuitem" onClick={act(() => send({ type: 'retitle', id }))}>
            <span className="nm2"><RetitleIcon />{tr("Regenerate title")}</span><small>{tr("Names it from the whole conversation")}</small>
          </button>
          <button className="mi" role="menuitemcheckbox" aria-checked={pinned} onClick={act(() => togglePin(id))}>
            <span className="nm2"><PinIcon />{tr(pinned ? 'Unpin' : 'Pin')}</span>
            <small>{tr(pinned ? 'Back to its place among the tabs' : 'Keeps it first on the dock')}</small>
          </button>
          {widget ? (
            <button className="mi" role="menuitem" onClick={act(() => removeWidget(id))}>
              <span className="nm2"><WidgetIcon />{tr("Remove widget")}</span><small>{tr("The session keeps running")}</small>
            </button>
          ) : (
            <button className="mi" role="menuitem" disabled={widgetsFull} onClick={act(() => widgetFor(id, true))}>
              <span className="nm2"><WidgetIcon />{tr("Open as widget")}</span>
              <small>{widgetsFull ? tr('Up to {n} widgets', { n: WIDGET_MAX }) : tr(isCurrent ? 'Shows up once you switch sessions' : 'Chat with it from any session')}</small>
            </button>
          )}
          <button className="mi" role="menuitem" disabled={busy} onClick={act(() => send({ type: 'reload', sessionId: id }))}>
            <span className="nm2"><ReloadIcon />{tr("Reload")}</span>
            <small>{tr(busy ? 'Available once it finishes' : 'Picks up new instructions and settings')}</small>
          </button>
          {canHandoff && (
            <button className="mi" role="menuitem" disabled={working || handing} onClick={act(() => send({ type: 'handoff', sessionId: id }))}>
              <span className="nm2"><HandoffIcon />{tr("Hand off now")}</span>
              <small>{tr(handing ? 'A handoff is running' : working ? 'Available once it finishes' : 'Writes a handoff, then compacts')}</small>
            </button>
          )}
          <button className="mi" role="menuitem" onClick={act(() => setPalette('folder', null, id))}>
            <span className="nm2"><HandoffIcon />{tr("Take to a new session…")}</span>
            <small>{tr("Pick a folder and focus for its handoff")}</small>
          </button>
          {canRemote && (
            <button className="mi" role="menuitemcheckbox" aria-checked={remoteOn} onClick={act(() => toggleRemote(id, !remoteOn))}>
              <span className="nm2"><PhoneIcon />{tr("Remote Control")}</span>
              <small>{tr(remote?.state === 'connecting' ? 'Connecting… click to turn off' : remoteOn ? 'On. Click to turn off' : 'Continue it from your phone')}</small>
              <span className="side"><span className="ck"><Check /></span></span>
            </button>
          )}
          <button className="mi" role="menuitem" onClick={act(() => openLink(id))}>
            <span className="nm2"><LinkIcon />{tr("Link with someone")}</span>
            <small>{tr("See each other's sessions live")}</small>
          </button>
          {roster.some((x) => x.id === id) && (
            <button className="mi" role="menuitem" onClick={act(() => useStore.setState({ pairing: id }))}>
              <span className="nm2"><PairIcon />{tr("Pair sessions")}</span>
            </button>
          )}
          {moveFrom.map((m) => (
            <button key={m.from} className="mi" role="menuitem" onClick={act(() => send({ type: 'link-move', sessionId: id, from: m.from }))}>
              <span className="nm2"><LinkIcon />{tr("Move link here")}</span>
              <span className="side lk-mv">{m.peer}</span>
            </button>
          ))}
          {parent && (
            <button className="mi" role="menuitem" onClick={act(() => resumeSession(parent.id))}>
              <span className="nm2"><BranchIcon />{tr("Branched from")}</span><small>{parent.name}</small>
            </button>
          )}
          {group && (
            <div role="group" aria-label={tr("Session group")}>
              <div className="pg" role="presentation"><span>{tr("Group")}</span></div>
              <button className="mi" role="menuitem" onClick={act(() => readGroupSummary(id))}>
                <span className="nm2"><HandoffIcon />{tr("Read shared summary")}</span>
                {/* unread is the main session's cursor, so a sub-session shows no count. */}
                <small>{group.main.id === id && group.unread ? tr('{n} new since you last read it', { n: group.unread }) : tr('Decisions shared by its sessions')}</small>
              </button>
              <button className={`mi${groupArmed ? ' danger' : ''}`} role="menuitem" onClick={onDeleteGroup}>
                <span className="nm2"><TrashIcon />{tr(groupArmed ? 'Delete the group?' : 'Delete group')}</span>
                <small>{tr(groupArmed ? 'Click again. Its sessions keep running' : 'Removes the group and its shared summary')}</small>
              </button>
            </div>
          )}
          {!!branches?.length && (
            <div role="group" aria-label={tr("Branches")}>
              <div className="pg" role="presentation"><span>{tr("Branches")}</span></div>
              {branches.map((b) => (
                <button key={b.id} className="mi" role="menuitem" onClick={act(() => resumeSession(b.id))}>
                  <span className="nm2"><BranchIcon /><span className="bn" title={b.name}>{b.name}</span></span>
                </button>
              ))}
            </div>
          )}
        </>
      )}
      <button className={`mi${archiveArmed ? ' danger' : ''}`} role="menuitem" onClick={guarded(`archive:${id}`, () => setArchived(id, true))}>
        <span className="nm2"><ArchiveIcon />{tr(archiveArmed ? 'Stop and archive?' : 'Archive')}</span>
        <small>{tr(archiveArmed ? 'Click again. Its turn and agents stop' : 'Closes it and hides it from the list')}</small>
      </button>
      <div className="sep"></div>
      <button className={`mi${isArmed ? ' danger' : ''}`} role="menuitem" onClick={onDelete}>
        <span className="nm2"><TrashIcon />{tr(isArmed ? 'Delete forever?' : 'Delete')}</span>
        <small>{tr(isArmed ? 'Click again. It also disappears from claude --resume' : worktree ? 'Removes the transcript for good; its worktree stays' : 'Removes the transcript for good')}</small>
      </button>
      {worktree && (
        <button className={`mi${wtArmed ? ' danger' : ''}`} role="menuitem" title={worktree} onClick={onDeleteWorktree}>
          <span className="nm2"><TrashIcon />{tr(wtArmed ? 'Delete it and its worktree?' : 'Delete with its worktree')}</span>
          <small>{tr(wtArmed ? 'Click again. Kept if it has uncommitted changes' : 'Also removes the worktree folder; its git branch stays')}</small>
        </button>
      )}
    </div>
  );
}
