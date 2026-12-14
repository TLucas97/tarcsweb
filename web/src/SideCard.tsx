import { tr } from './i18n.ts';
import { lazy, Suspense, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { flushSync } from 'react-dom';
import { currentSummary, useGh, useStore } from './store.ts';
import { needsYou } from './DockFolders.tsx';
import { AgentsIcon, CallIcon, Check, ExpandIcon, FilesIcon, GitHubIcon, MetricsIcon, PairIcon, ProcsIcon, WorkIcon, morphBox, pref, useEscape } from './bits.tsx';
import { Led } from './led.tsx';
import { usePills } from './narrow.ts';
import { useLayoutVars } from './layoutVars.ts';
import { cardEdgeDown, cardEdgeReset } from './cardDrag.ts';
import { Agents, Processes } from './Agents.tsx';
import { SessionMap, useWorkGroups } from './SessionMap.tsx';
import { ChunkGuard } from './Stale.tsx';
import { setCallFull, useCallMark, type CallMark } from './call.ts';
import { MIN_KEY, morph, pickTab, savedTab, setFull, setMin, useSide, type SideTab } from './sideState.ts';
import { AssetsIcon } from './content/AssetsIcon.tsx';

// Loads with the first call.
const CallTab = lazy(() => import('./CallTab.tsx'));
// Loads the first time its rail item opens.
const GitHubPane = lazy(() => import('./GitHubPane.tsx'));
// Loads the first time its rail item opens.
const MetricsPane = lazy(() => import('./MetricsPane.tsx'));
// Loads in the first session that is in a pair.
const Pairs = lazy(() => import('./Pairs.tsx'));
// Loads the first time its rail item opens.
const AssetsPane = lazy(() => import('./content/AssetsPane.tsx'));

const CALL_STATUS: Record<CallMark, string> = {
  connecting: 'Connecting', live: 'On call', working: 'Codex is working', ended: 'Call ended', error: 'Call failed',
};
const NAMES: Record<SideTab, string> = { tasks: 'Tasks', agents: 'Agents', procs: 'Processes', files: 'Files', call: 'Call', github: 'GitHub', metrics: 'Metrics', assets: 'Assets', pair: 'Linked##tab' };

// Tasks, Agents, Files and GitHub in one card on the right, picked from a rail on its left (a row on top when narrow),
// plus items that exist only while their source does (Call during a voice call, Paired in a pair). It stays open until minimized on
// purpose, then it is one button in the same spot. Full screen morphs the whole card, rail included.
export function SideCard() {
  const sessionId = useStore((s) => s.current);
  const viewRoot = useStore((s) => s.current ? s.viewRoots[s.current] : undefined);
  const side = useSide();
  const { tab, min, full, files } = side;
  // The badges count what the panes list.
  const groups = useWorkGroups();
  const working = groups.some((g) => g.main && g.live);
  const delegating = groups.some((g) => !g.main && g.live);
  const stepsDone = groups.reduce((done, g) => done + g.done, 0);
  const stepsTotal = groups.reduce((total, g) => total + g.total, 0);
  const work = stepsTotal ? tr('{at} of {total}', { at: stepsDone, total: stepsTotal }) : '';
  const tasksDone = stepsTotal > 0 && stepsDone === stepsTotal;
  const agents = side.agents;
  const agentState = side.agentState;
  const call = useCallMark();
  const pair = useStore((s) => currentSummary(s)?.pair);
  const tabs: SideTab[] = ['tasks', 'agents', 'procs', 'files', ...(call ? ['call' as const] : []), 'github', 'metrics', 'assets', ...(pair ? ['pair' as const] : [])];
  // A stuck call anywhere marks the Metrics rail item, so the warning is one click from its details.
  const stuckAny = useStore((s) => s.roster.some((r) => !!r.stuck));
  // A controller's sessions at work or waiting on the user; a closed one is in neither.
  const roster = useStore((s) => s.roster);
  const peers = pair && 'controls' in pair ? roster.filter((r) => pair.controls.includes(r.id)) : [];
  const peersNeed = peers.filter(needsYou).length;
  const peersWork = !peersNeed && peers.some((r) => r.state === 'working');
  const pairLabel = [tr('Linked##tab'),peersNeed ? tr('Needs you') : peersWork ? tr('Working') : ''].filter(Boolean).join(' · ');
  const procs = side.procs;
  const procLabel = tr('Processes · {status}', { status: procs ? tr('{n} running', { n: procs }) : tr('Idle') });
  // Failing checks on the branch's pull request, known once the GitHub pane has loaded in this session.
  const ghFail = useGh((s) => (sessionId ? s.by[sessionId]?.fail ?? 0 : 0));
  // A tab whose source went away hands the card back to the last saved tab.
  const shown = tabs.includes(tab) ? tab : savedTab();
  useEffect(() => {
    if (shown !== tab) useSide.setState({ tab: shown });
  }, [shown, tab]);
  // Once opened, the GitHub pane stays mounted, hidden like the others, so its lists and menus survive a switch.
  const [ghSeen, setGhSeen] = useState(false);
  const [hslot, setHslot] = useState<HTMLSpanElement | null>(null);
  const [mxSeen, setMxSeen] = useState(false);
  const [asSeen, setAsSeen] = useState(false);
  useEffect(() => {
    if (shown === 'github') setGhSeen(true);
    if (shown === 'metrics') setMxSeen(true);
    if (shown === 'assets') setAsSeen(true);
  }, [shown]);
  // On the Call tab the card's own full screen is the call's.
  const callFull = shown === 'call' && !full;
  const tasksRunning = working || delegating;
  const busy = tasksRunning || agentState === 'running';
  const taskStatus = tr(working ? 'Working' : delegating ? 'Delegating' : tasksDone ? 'Done' : 'Idle');
  const agentStatus = agentState === 'running' ? (agents ? tr('{n} active', { n: agents }) : tr('Running'))
    : agentState === 'waiting' ? (agents ? tr('{n} waiting', { n: agents }) : tr('Waiting'))
    : tr(agentState === 'failed' ? 'Failed' : agentState === 'done' ? 'Done' : 'Idle');
  const narrow = usePills();
  const cardRef = useRef<HTMLElement>(null);
  const miniRef = useRef<HTMLButtonElement>(null);
  const cardEl = useLayoutVars(cardRef);
  const miniEl = useLayoutVars(miniRef);
  // Up in every open session, empty ones too, so GitHub is reachable before the first message.
  // A call keeps it up anywhere, Start screen included.
  const visible = !!sessionId || call !== null;

  // Narrow, the open card is a sheet over the text, so it starts minimized there without saving that.
  useLayoutEffect(() => {
    useSide.setState({ sessionId, min: !!sessionId && (narrow || pref.get<string[]>(MIN_KEY, []).includes(sessionId)), full: false });
  }, [sessionId, narrow]);

  useLayoutEffect(() => {
    morph.el = cardRef.current;
    return () => void (morph.el = null);
  }, []);
  useLayoutEffect(() => {
    const from = morph.from;
    morph.from = null;
    if (from && cardRef.current) morphBox(cardRef.current, from, full);
  }, [full]);
  useLayoutEffect(() => {
    if (!visible) useSide.setState({ full: false });
  }, [visible]);

  useEscape(full, () => setFull(false));
  // Narrow, the open card is a sheet over the text, so Esc puts it away.
  useEscape(narrow && !min && !full, () => setMin(true));

  // Focus follows the control that replaced the one clicked.
  const close = () => {
    flushSync(() => setMin(true));
    miniRef.current?.focus({ preventScroll: true });
  };
  const open = () => {
    flushSync(() => setMin(false));
    cardRef.current?.querySelector<HTMLElement>('[role=tab][aria-selected=true]')?.focus({ preventScroll: true });
  };
  // Arrow keys walk the rail and open what they land on; clicks stay the main way in.
  const onRailKey = (e: KeyboardEvent<HTMLElement>) => {
    const d = e.key === 'ArrowDown' || e.key === 'ArrowRight' ? 1 : e.key === 'ArrowUp' || e.key === 'ArrowLeft' ? -1 : 0;
    if (!d) return;
    e.preventDefault();
    const next = tabs[(tabs.indexOf(shown) + d + tabs.length) % tabs.length]!;
    pickTab(next);
    cardRef.current?.querySelector<HTMLElement>(`#sc-t-${next}`)?.focus();
  };
  const taskLabel = tr('Tasks · {status}', { status: taskStatus }) + (work ? ' · ' + tr('{progress} steps', { progress: work }) : '');
  const ghPanel = <section className="ghp" id="sc-github" role="tabpanel" aria-labelledby="sc-t-github" aria-busy={shown === 'github'} hidden={shown !== 'github'} />;
  const ghLabel = ghFail ?tr(ghFail === 1 ? 'GitHub · {n} check failing' : 'GitHub · {n} checks failing', { n: ghFail }) : 'GitHub';

  return (
    <>
      <aside ref={cardEl} className={`scard${min ? ' tucked' : ''}${full ? ' full' : ''}`} aria-label={tr(call ? 'Tasks, agents, processes, files, call and GitHub' : 'Tasks, agents, processes, files and GitHub')} hidden={!visible} inert={min}>
        <i className="sc-edge" aria-hidden="true" onPointerDown={cardEdgeDown} onDoubleClick={cardEdgeReset} />
        <nav className="sc-rail sc-tabs" role="tablist" aria-label={tr("Panels")} aria-orientation={narrow ? 'horizontal' : 'vertical'} onKeyDown={onRailKey}>
          <button type="button" role="tab" id="sc-t-tasks" aria-controls="sc-tasks" aria-selected={shown === 'tasks'} tabIndex={shown === 'tasks' ? 0 : -1} aria-label={taskLabel} data-state={tasksRunning ? 'running' : tasksDone ? 'done' : 'idle'} title={taskLabel} onClick={() => pickTab('tasks')}>
            {/* A running item shows its LED in the icon's place, as the minimized button does. */}
            <span className="sc-ri">{tasksRunning ? <Led size="sm" pattern={working ? 'calm' : 'delegating'} /> : <WorkIcon />}{work && <span className="sc-tab-status" aria-hidden="true">{work.replace(' of ', '/')}</span>}</span>
            <span className="sc-tab-name" aria-hidden="true">{tr("Tasks")}</span>
          </button>
          <button type="button" role="tab" id="sc-t-agents" aria-controls="sc-agents" aria-selected={shown === 'agents'} tabIndex={shown === 'agents' ? 0 : -1} aria-label={tr('Agents · {status}', { status: agentStatus })} data-state={agentState} title={tr('Agents · {status}', { status: agentStatus })} onClick={() => pickTab('agents')}>
            <span className="sc-ri">{agentState === 'running' ? <Led size="sm" pattern="calm" /> : <AgentsIcon />}{agentState === 'failed' && !agents ? <span className="sc-call-dot sc-fail-dot" aria-hidden="true" />
              : (agentState !== 'idle' && agentState !== 'running') || agents > 0 ? <span className="sc-tab-status" aria-hidden="true">{agentState === 'waiting' ? 'Ⅱ' : agentState === 'done' ? <Check /> : null}{agents > 0 ? agents : null}</span> : null}</span>
            <span className="sc-tab-name" aria-hidden="true">{tr("Agents")}</span>
          </button>
          <button type="button" role="tab" id="sc-t-procs" aria-controls="sc-procs" aria-selected={shown === 'procs'} tabIndex={shown === 'procs' ? 0 : -1} aria-label={procLabel} data-state={procs ? 'running' : 'idle'} title={procLabel} onClick={() => pickTab('procs')}>
            <span className="sc-ri"><ProcsIcon />{procs > 0 && <span className="sc-tab-status" aria-hidden="true">{procs}</span>}</span>
            <span className="sc-tab-name" aria-hidden="true">{tr("Processes")}</span>
          </button>
          <button type="button" role="tab" id="sc-t-files" aria-controls="sc-files" aria-selected={shown === 'files'} tabIndex={shown === 'files' ? 0 : -1} aria-label={tr('Files · {n} changed this session', { n: files })} title={tr('{n} files changed this session', { n: files })} onClick={() => pickTab('files')}>
            <span className="sc-ri"><FilesIcon />{files > 0 && <span className="sc-tab-status" aria-hidden="true">{files}</span>}</span>
            <span className="sc-tab-name" aria-hidden="true">{tr("Files")}</span>
          </button>
          {call && (
            <button type="button" role="tab" id="sc-t-call" aria-controls="sc-call" aria-selected={shown === 'call'} tabIndex={shown === 'call' ? 0 : -1} aria-label={tr('Call · {status}', { status: tr(CALL_STATUS[call]) })} data-call={call} title={tr('Call · {status}', { status: tr(CALL_STATUS[call]) })} onClick={() => pickTab('call')}>
              <span className="sc-ri">{call === 'working' ? <Led size="sm" pattern="calm" /> : <><CallIcon /><i className="sc-call-dot" aria-hidden="true" /></>}</span>
              <span className="sc-tab-name" aria-hidden="true">{tr("Call")}</span>
            </button>
          )}
          <hr className="sc-rail-sep" aria-hidden="true" />
          <button type="button" role="tab" id="sc-t-github" aria-controls="sc-github" aria-selected={shown === 'github'} tabIndex={shown === 'github' ? 0 : -1} aria-label={ghLabel} title={ghLabel} onClick={() => pickTab('github')}>
            <span className="sc-ri"><GitHubIcon />{ghFail > 0 && <span className="sc-tab-status sc-bad" aria-hidden="true">{ghFail}</span>}</span>
            <span className="sc-tab-name" aria-hidden="true">GitHub</span>
          </button>
          <button type="button" role="tab" id="sc-t-metrics" aria-controls="sc-metrics" aria-selected={shown === 'metrics'} tabIndex={shown === 'metrics' ? 0 : -1} aria-label={stuckAny ? tr('Metrics · a call is stuck') : tr('Metrics')} title={stuckAny ? tr('Metrics · a call is stuck') : tr('Metrics')} onClick={() => pickTab('metrics')}>
            <span className="sc-ri"><MetricsIcon />{stuckAny && <span className="sc-call-dot sc-stuck-dot" aria-hidden="true" />}</span>
            <span className="sc-tab-name" aria-hidden="true">{tr('Metrics')}</span>
          </button>
          <button type="button" role="tab" id="sc-t-assets" aria-controls="sc-assets" aria-selected={shown === 'assets'} tabIndex={shown === 'assets' ? 0 : -1} aria-label={tr('Assets')} title={tr('Assets')} onClick={() => pickTab('assets')}>
            <span className="sc-ri"><AssetsIcon /></span>
            <span className="sc-tab-name" aria-hidden="true">{tr('Assets')}</span>
          </button>
          {pair && (
            <button type="button" role="tab" id="sc-t-pair" aria-controls="sc-pair" aria-selected={shown === 'pair'} tabIndex={shown === 'pair' ? 0 : -1} aria-label={pairLabel} data-state={peersNeed ? 'waiting' : peersWork ? 'running' : 'idle'} title={pairLabel} onClick={() => pickTab('pair')}>
              <span className="sc-ri">{peersWork ? <Led size="sm" pattern="calm" /> : <PairIcon />}{peersNeed > 0 && <span className="sc-tab-status" aria-hidden="true">{peersNeed}</span>}</span>
              <span className="sc-tab-name" aria-hidden="true">{tr('Linked##tab')}</span>
            </button>
          )}
        </nav>
        <div className="sc-head">
          <b className="sc-title">{tr(NAMES[shown])}{shown === 'pair' && pair && <span className="pl-count">{'controls' in pair ? pair.controls.length : 1}</span>}</b>
          {/* The open tab's own tools (Agents: search, Stop all) render here through a portal. */}
          <span className="sc-hx" ref={setHslot}></span>
          <button
            className="min expand" aria-pressed={full} aria-label={tr(full ? 'Exit full screen' : callFull ? 'Show the call full screen' : 'Full screen')}
            title={tr(full ? 'Exit full screen (esc)' : callFull ? 'Show the call full screen' : 'Full screen')} onClick={() => (callFull ? setCallFull(true) : setFull(!full))}
          >
            <ExpandIcon out={full} />
          </button>
          <button className="min sc-fold" aria-label={tr("Minimize the side panel")} title={tr("Minimize")} onClick={close}>
            <svg width="10" height="10" viewBox="0 0 10 10"><path d="M1 5h8" /></svg>
          </button>
        </div>
        <SessionMap tab={shown} full={full} groups={groups} />
        <Agents on={shown === 'agents'} full={full} slot={hslot} />
        <Processes on={shown === 'procs'} full={full} slot={hslot} />
        {call && <ChunkGuard><Suspense fallback={null}><CallTab on={shown === 'call' && !min && visible} /></Suspense></ChunkGuard>}
        {/* Until the pane first opens, an empty panel keeps the rail item's aria-controls pointing at something. */}
        {ghSeen || shown === 'github'
          ? <ChunkGuard><Suspense fallback={ghPanel}><GitHubPane key={`${sessionId ?? ''}\0${viewRoot ?? ''}`} on={shown === 'github'} live={shown === 'github' && !min && visible} /></Suspense></ChunkGuard>
          : ghPanel}
        {mxSeen || shown === 'metrics'
          ? <ChunkGuard><Suspense fallback={<section className="ghp" id="sc-metrics" role="tabpanel" hidden={shown !== 'metrics'} />}><MetricsPane on={shown === 'metrics'} live={shown === 'metrics' && !min && visible} /></Suspense></ChunkGuard>
          : <section className="ghp" id="sc-metrics" role="tabpanel" aria-labelledby="sc-t-metrics" hidden />}
        {asSeen || shown === 'assets'
          ? <ChunkGuard><Suspense fallback={<section className="ghp" id="sc-assets" role="tabpanel" hidden={shown !== 'assets'} />}><AssetsPane on={shown === 'assets'} live={shown === 'assets' && !min && visible} /></Suspense></ChunkGuard>
          : <section className="ghp" id="sc-assets" role="tabpanel" aria-labelledby="sc-t-assets" hidden />}
        {pair && <ChunkGuard><Suspense fallback={<div id="sc-pair" hidden />}><Pairs on={shown === 'pair'} live={shown === 'pair' && !min && visible} full={full} slot={hslot} /></Suspense></ChunkGuard>}
      </aside>
      <div className="scrim sc-scrim" aria-hidden="true" onClick={() => (full ? setFull(false) : close())} />
      <button
        ref={miniEl} type="button" className={`sc-mini${min ? ' on' : ''}`} hidden={!visible} inert={!min}
        aria-label={tr("Open the side panel")} title={[tr('Tasks · {status}', { status: taskStatus }), tr('Agents · {status}', { status: agentStatus }), tr('{n} files changed', { n: files }), call ? tr('Call · {status}', { status: tr(CALL_STATUS[call]) }) : '', ghFail ? ghLabel : ''].filter(Boolean).join('; ')} onClick={open}
      >
        {busy ? <span className="sm-led"><Led size="sm" pattern={working ? 'calm' : 'delegating'} /></span> : <WorkIcon />}
        <b>{tr("Work")}</b>
        {work && <em>{work}</em>}
        {agents > 0 && <span className="sc-ag"><AgentsIcon />{agents}</span>}
        {call && <span className="sc-callmk" data-call={call}><CallIcon /></span>}
      </button>
    </>
  );
}
