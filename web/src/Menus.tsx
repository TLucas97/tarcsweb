import { tr, trx } from './i18n.ts';
import { Fragment, useEffect, useId, useRef, useState, type KeyboardEvent, type MouseEvent, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { beginSetting, currentSummary, patchMcpList, patchSummary, setDefaults, setMcpAuth, settingReq, useStore, type McpAuth } from './store.ts';
import { send } from './socket.ts';
import { Check, Chev, PlugIcon, Seg, ShieldIcon, pref, reduceMotion } from './bits.tsx';
import { Led } from './led.tsx';
import { isNarrow } from './narrow.ts';
import { inTauri, openExternal } from './tauri.ts';
import { useSetup, useClaudeReady, loadClaudeModels, loadCodexModels, loadOpencodeModels, saveSettings } from './setup.ts';
import {
  CODEX_EFFORTS, EFFORTS, OPENCODE_DEFAULT, PROVIDER_LABEL, codexFast, opencodeEfforts, providerOf, type ClaudeModel, type ClientMessage, type CodexModel, type CodexSpeed, type Effort, type McpGroup, type McpPhase, type McpRow, type Mode,
  type OpencodeModel, type OpencodeStatus, type Provider, type SessionSummary, type Settings,
} from '../../server/protocol.ts';

// Names map to the SDK's PermissionMode.
export const PM: [Mode, string, string][] = [
  ['default', 'Ask', 'Asks before edits and commands'],
  ['acceptEdits', 'Accept edits', 'Edits go through, commands ask'],
  ['plan', 'Plan', 'Reads and plans, changes nothing'],
  ['auto', 'Auto', 'A classifier decides each call'],
  ['bypassPermissions', 'Bypass', 'Runs everything without asking'],
];
export const M: [string, string, string][] = [
  ['claude-opus-5-5', 'Opus 5.5', 'Complex, multi-step work'],
  ['claude-sonnet-5-5', 'Sonnet 5.5', 'Everyday coding'],
  ['claude-haiku-5-5', 'Haiku 5.5', 'Quick reads and searches'],
  ['claude-fable-5-2', 'Fable 5.2', 'Small, precise edits'],
];
export const E: Record<Effort, string> = {
  low: 'Quick answers', medium: 'Balanced', high: 'Thinks it through', xhigh: 'Very thorough, slower', max: 'Everything it has', ultra: 'Deepest, hands parts to helper agents',
};

// A pick with no tab open also saves as Settings › New sessions, so a reload or another window keeps it.
function keepDefaults(patch: Partial<Settings>) {
  const state = useStore.getState();
  const provider = providerOf(patch.model ?? state.defaults.model);
  const saved = useSetup.getState().settings?.providerDefaults?.[provider];
  setDefaults({ ...(patch.model && provider !== providerOf(state.defaults.model) ? { ...saved, codexAgentSpeed: saved?.codexAgentSpeed ?? 'standard' } : {}), ...patch });
  const next = useStore.getState().defaults;
  // The server keeps its saved mode for a Bypass pick, and other windows are not switched to Bypass.
  void saveSettings({ defaults: next }).then((error) => {
    if (!error && next.mode !== 'bypassPermissions') pref.set('newDefaults', next);
  });
}

// The current session's settings, or the ones the next new session starts with.
export function useSettings(): [Settings, (patch: Partial<Settings>) => void] {
  const summary = useStore(currentSummary);
  const defaults = useStore((s) => s.defaults);
  const settings: Settings = summary ? { mode: summary.mode, model: summary.model, effort: summary.effort, speed: summary.speed ?? 'standard', codexAgentSpeed: summary.codexAgentSpeed, advisor: !!summary.advisor } : defaults;
  return [settings, applySettings];
}

// Also used by the composer's app commands (/model, /effort, /mode).
export function applySettings({ advisor, ...patch }: Partial<Settings>) {
  // Read fresh state: two calls in one tick must not both start from the same render.
  const live = currentSummary(useStore.getState());
  // The advisor is per tab and never a default for new ones.
  if (!live) return Object.keys(patch).length ? keepDefaults(patch) : undefined;
  const next = { mode: live.mode, model: live.model, effort: live.effort, ...patch };
  // Shown only once it went out; the server's answer confirms it or puts the old value back.
  const go = (sent: Partial<Settings>, msg: (req: string) => ClientMessage) => {
    const req = settingReq();
    if (send(msg(req))) beginSetting(live.id, req, sent);
    else useStore.setState({ notice: tr('Not connected'), noticeInfo: false });
  };
  if (patch.mode) go({ mode: next.mode }, (req) => ({ type: 'set-mode', sessionId: live.id, mode: next.mode, req }));
  const speed = patch.speed && providerOf(next.model) === 'codex' ? patch.speed : undefined;
  if (patch.model || patch.effort) {
    go({ model: next.model, effort: next.effort, ...(speed ? { speed } : {}) }, (req) => ({ type: 'set-model', sessionId: live.id, model: next.model, effort: next.effort, ...(speed ? { speed } : {}), req }));
  }
  else if (speed && live.provider === 'codex') go({ speed }, (req) => ({ type: 'set-speed', sessionId: live.id, speed, req }));
  const codexAgentSpeed = patch.codexAgentSpeed;
  if (codexAgentSpeed) go({ codexAgentSpeed }, (req) => ({ type: 'set-codex-agent-speed', sessionId: live.id, speed: codexAgentSpeed, req }));
  if (advisor !== undefined) go({ advisor }, (req) => ({ type: 'set-advisor', sessionId: live.id, on: advisor, req }));
}

// True while a change to these fields of the current session waits for the server.
function usePending(fields: (keyof Settings)[]) {
  return useStore((s) => !!s.current && !!s.settingsPending[s.current]?.some((p) => fields.some((f) => p.patch[f] !== undefined)));
}

export const AGENT_SPEEDS: [CodexSpeed, string][] = [['standard', 'Standard'], ['fast', 'Fast']];

export function useCodexAgentSpeed(enabled: boolean, sessionId: string | null = null) {
  const connected = useStore((s) => s.connected);
  const status = useSetup((s) => s.codex);
  const support = useSetup((s) => sessionId ? s.codexAgentFastSession : s.codexAgentFastDefault);
  const signedIn = status?.signedIn;
  useEffect(() => {
    if (enabled && connected) send({ type: 'codex-agent-fast', sessionId });
  }, [enabled, connected, sessionId, signedIn]);
  const match = support?.sessionId === sessionId ? support : null;
  return {
    installed: match?.installed ?? status?.installed ?? false,
    available: match?.available === true,
    hint: match?.available ? 'Fast uses more of your Codex plan.' : match ? 'Fast is unavailable for the default Codex agent model.' : 'Checking Fast availability…',
  };
}

// Shift+Tab never lands on Auto or Bypass; those take a click. From either, it goes back to Ask.
const CYCLE: Mode[] = ['default', 'acceptEdits', 'plan'];
export const nextMode = (m: Mode) => CYCLE[(CYCLE.indexOf(m) + 1) % CYCLE.length];

// Arrow keys, Home and End move between a menu's items, like the session menu; the effort slider keeps its own arrows.
export function roveMenu(e: KeyboardEvent<HTMLElement>) {
  if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key) || (e.target as HTMLElement).closest('[role="slider"]')) return false;
  const items = [...e.currentTarget.querySelectorAll<HTMLElement>('.mi:not(:disabled)')];
  if (!items.length) return false;
  e.preventDefault();
  const n = items.length;
  const i = items.indexOf(document.activeElement as HTMLElement);
  const next = e.key === 'Home' ? 0 : e.key === 'End' ? n - 1 : e.key === 'ArrowDown' ? (i + 1) % n : i < 0 ? n - 1 : (i - 1 + n) % n;
  items[next].focus();
  return true;
}

// A trigger inside the + menu opens its popover from the + button, which stays on screen while the menu hides.
export const anchorOf = (el: HTMLElement) => (el.closest('.plus-pop') && el.closest('form')?.querySelector<HTMLElement>('.plus-btn')) || el;

// A second trigger outside the + menu (the composer's mode chip), set on its click; the popover opens above it instead.
const invokers = new Map<string, HTMLElement>();

// Popovers sit above their button, right-aligned to it; from the + button, at the composer's left edge, they open rightward.
// focusItem puts focus on the checked item on open, so arrows work at once.
function usePopover(popId: string, focusItem = false) {
  const btnRef = useRef<HTMLButtonElement>(null);
  const popRef = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    if (!focusItem) return;
    const pop = popRef.current!;
    const onShown = (e: Event) => {
      if ((e as ToggleEvent).newState !== 'open') return;
      (pop.querySelector<HTMLElement>('.mi[aria-checked="true"]') ?? pop.querySelector<HTMLElement>('.mi'))?.focus({ preventScroll: true });
    };
    pop.addEventListener('toggle', onShown);
    return () => pop.removeEventListener('toggle', onShown);
  }, [popId, focusItem]);
  useEffect(() => {
    const pop = popRef.current!;
    const onToggle = (e: Event) => {
      const next = (e as ToggleEvent).newState === 'open';
      const from = invokers.get(popId);
      invokers.delete(popId);
      setOpen(next);
      if (!next) return;
      const a = from ?? anchorOf(btnRef.current!);
      const r = a.getBoundingClientRect();
      const plus = a.classList.contains('plus-btn');
      pop.style.left = plus ? r.left + 'px' : '';
      pop.style.right = plus ? '' : Math.max(12, innerWidth - r.right) + 'px';
      pop.style.transformOrigin = from ? 'bottom right' : '';
      pop.style.bottom = innerHeight - r.top + 10 + 'px';
      pop.style.setProperty('--pop-room', Math.max(0, r.top - 22) + 'px');
      // A short narrow window, or a chip mid-dialog, has little room above it; the menu scrolls instead of leaving the top edge.
      pop.style.maxHeight = !pop.classList.contains('model-pop') && (isNarrow() || a.closest('dialog')) ? r.top - 22 + 'px' : '';
    };
    pop.addEventListener('beforetoggle', onToggle);
    return () => pop.removeEventListener('beforetoggle', onToggle);
  }, [popId]);
  return { btnRef, popRef, open };
}

// A pick blinks the highlight once; returns false while a blink is running.
function blink(list: HTMLElement, done: () => void) {
  if (list.classList.contains('busy')) return false;
  const fast = reduceMotion();
  list.classList.add('busy', 'blink');
  setTimeout(() => list.classList.remove('blink'), fast ? 0 : 90);
  setTimeout(() => {
    list.classList.remove('busy');
    done();
  }, fast ? 0 : 190);
  return true;
}

export function ModeMenu() {
  const [settings, apply] = useSettings();
  const { btnRef, popRef, open } = usePopover('modePop', true);
  const listRef = useRef<HTMLDivElement>(null);
  const [picked, setPicked] = useState<Mode | null>(null);
  const checked = picked ?? settings.mode;
  const name = PM.find((x) => x[0] === settings.mode)![1];
  const pending = usePending(['mode']);

  const pick = (k: Mode) => {
    const ok = blink(listRef.current!, () => {
      apply({ mode: k });
      setPicked(null);
      popRef.current!.hidePopover();
    });
    if (ok) setPicked(k);
  };
  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if (roveMenu(e)) return;
    const k = +e.key;
    if (k >= 1 && k <= PM.length) pick(PM[k - 1][0]);
  };

  return (
    <>
      <button
        type="button" ref={btnRef} className={`mi${settings.mode === 'bypassPermissions' ? ' risk' : ''}${pending ? ' pending' : ''}`} popoverTarget="modePop"
        role="menuitem" aria-haspopup="menu" aria-expanded={open} aria-busy={pending || undefined} aria-label={tr('Permission mode: {mode}', { mode: tr(name) })}
      >
        <span className="nm2"><ShieldIcon />{tr("Permission mode")}</span><span className="side md">{tr(name)}</span>
      </button>
      {/* Outside the + menu's DOM, so /mode can show it while that menu is closed. */}
      {createPortal(<div className="pop mpop" id="modePop" popover="auto" ref={popRef} aria-label={tr("Permission mode")} onKeyDown={onKeyDown}>
        <div className="pg"><span>{tr("Permissions")}</span><span>{trx('{key} cycles', { key: <kbd>⇧⇥</kbd> })}</span></div>
        <div className="mlist" ref={listRef}>
          <div role="menu">
            {PM.map(([k, n, d], i) => (
              <button type="button" key={k} className="mi" role="menuitemradio" aria-checked={k === checked} onClick={() => pick(k)}>
                <span className="nm2">{tr(n)}</span><small>{tr(d)}</small>
                <span className="side"><span className="ck"><Check /></span><kbd>{i + 1}</kbd></span>
              </button>
            ))}
          </div>
          <i className="hl"></i>
        </div>
      </div>, document.body)}
    </>
  );
}

const SHORT: Partial<Record<Mode, string>> = { acceptEdits: 'Edits' };

// The composer's always-visible mode: opens ModeMenu's popover above itself; the + menu's row opens the same one.
export function ModeChip() {
  const [settings] = useSettings();
  const pending = usePending(['mode']);
  const [open, setOpen] = useState(false);
  const [pressed, setPressed] = useState(false);
  // Pressed only when this chip opened the menu, not the + menu's row; aria-expanded follows the menu either way.
  const mine = useRef(false);
  useEffect(() => {
    const pop = document.getElementById('modePop');
    if (!pop) return;
    const onToggle = (e: Event) => {
      const isOpen = (e as ToggleEvent).newState === 'open';
      setOpen(isOpen);
      setPressed(isOpen && mine.current);
      mine.current = false;
    };
    pop.addEventListener('beforetoggle', onToggle);
    return () => pop.removeEventListener('beforetoggle', onToggle);
  }, []);
  const [, name, desc] = PM.find((x) => x[0] === settings.mode)!;
  return (
    <button
      type="button" className={`seg mode-seg${settings.mode === 'bypassPermissions' ? ' risk' : ''}${pending ? ' pending' : ''}`} popoverTarget="modePop"
      aria-haspopup="menu" aria-expanded={open} data-pressed={pressed || undefined} aria-busy={pending || undefined} aria-label={tr('Permission mode: {mode}', { mode: tr(name) })}
      title={tr('Permission mode: {mode}. {desc} (Shift+Tab cycles)', { mode: tr(name), desc: tr(desc) })}
      onClick={(e) => {
        mine.current = true;
        invokers.set('modePop', e.currentTarget);
      }}
    >
      <ShieldIcon /><span className="md">{tr(SHORT[settings.mode] ?? name)}</span>
    </button>
  );
}

type ModelItem = { id: string; name: string; desc: string; provider: Provider; efforts: Effort[]; defaultEffort: Effort };
const CLAUDE_ITEMS: ModelItem[] = M.map(([id, name, desc]) => ({ id, name, desc, provider: 'claude', efforts: EFFORTS, defaultEffort: 'high' }));
export function claudeItems(models: ClaudeModel[] | null): ModelItem[] {
  return models ? models.map((m) => ({ id: m.id, name: m.name, desc: oneLineDesc(m.description), provider: 'claude', efforts: m.efforts, defaultEffort: m.efforts.includes('high') ? 'high' : m.efforts[0] ?? 'high' })) : CLAUDE_ITEMS;
}
const GROUP = PROVIDER_LABEL;
// Efforts shown for a model the loaded catalogs do not list; an unknown OpenCode model may have no variants at all.
export const FALLBACK_EFFORTS: Record<Provider, Effort[]> = { claude: EFFORTS, codex: CODEX_EFFORTS, opencode: [] };

export function codexItems(models: CodexModel[] | null): ModelItem[] {
  return (models ?? []).map((m) => {
    const efforts = CODEX_EFFORTS.filter((e) => m.efforts.includes(e));
    const def = efforts.includes(m.defaultEffort as Effort) ? (m.defaultEffort as Effort) : efforts[0] ?? 'medium';
    return { id: m.id, name: m.name, desc: oneLineDesc(m.description), provider: 'codex', efforts: efforts.length ? efforts : ['medium'], defaultEffort: def };
  });
}

// OpenCode's default model first, then the catalog; efforts are each model's variants, none when it has no variants.
export function opencodeItems(models: OpencodeModel[] | null): ModelItem[] {
  if (!models?.length) return [];
  return [
    { id: OPENCODE_DEFAULT, name: 'Provider default', desc: 'The model OpenCode picks', provider: 'opencode', efforts: [], defaultEffort: 'high' },
    ...models.map((m): ModelItem => {
      const efforts = opencodeEfforts(m);
      const def = efforts.includes(m.defaultEffort as Effort) ? (m.defaultEffort as Effort) : efforts[0] ?? 'high';
      return { id: m.id, name: m.name, desc: m.providerName, provider: 'opencode', efforts, defaultEffort: def };
    }),
  ];
}

// Why the OpenCode list is empty, or null when it has models (or an error shown on its own).
export function opencodeNote(status: OpencodeStatus | null, models: OpencodeModel[] | null, error: string | null) {
  if (status?.installed === false) return 'Install OpenCode to use its models';
  if (status && !status.versionOk) return 'OpenCode 2.x is required';
  if (error) return null;
  if (!models) return 'Loading OpenCode models…';
  return models.length ? null : 'Run opencode auth login in a terminal to connect a provider';
}
const oneLineDesc = (s: string) => (s.length > 60 ? `${s.slice(0, 57).replace(/\s+\S*$/, '')}…` : s);

// own: a form's value (the sub-session dialog) instead of the current tab or the new-session defaults.
export function ModelMenu({ own }: { own?: { id: string; value: Settings; set: (patch: Partial<Settings>) => void } }) {
  const [tabSettings, applyTab] = useSettings();
  const tabSummary = useStore(currentSummary);
  const settings = own?.value ?? tabSettings;
  const apply = own?.set ?? applyTab;
  const summary = own ? null : tabSummary;
  const popId = own?.id ?? 'modelPop';
  const codexStatus = useSetup((s) => s.codex);
  const codexModels = useSetup((s) => s.codexModels);
  const codexError = useSetup((s) => s.codexModelsError);
  const claudeModels = useSetup((s) => s.claudeModels);
  const claudeError = useSetup((s) => s.claudeModelsError);
  const opencodeStatus = useSetup((s) => s.opencode);
  const opencodeModels = useSetup((s) => s.opencodeModels);
  const opencodeError = useSetup((s) => s.opencodeModelsError);
  const [browsing, setBrowsing] = useState<Provider | null>(null);
  const [catalogs, setCatalogs] = useState({ claude: { query: '' }, codex: { query: '' }, opencode: { query: '' } });
  const { btnRef, popRef, open } = usePopover(popId, true);
  const listRef = useRef<HTMLDivElement>(null);
  const itemsRef = useRef<HTMLDivElement>(null);
  const [picked, setPicked] = useState<string | null>(null);
  const [preview, setPreview] = useState<number | null>(null);
  // The catalog loads on the first open; it boots Codex's app-server, so never on page load.
  const wantCodex = codexStatus?.installed !== false && codexStatus?.signedIn !== false;
  // One request per open; reopening after an error clears it and tries again.
  const asked = useRef(false);
  const askedClaude = useRef(false);
  const claudeOk = useClaudeReady();
  useEffect(() => {
    if (!open) askedClaude.current = false;
    if (!open || askedClaude.current || claudeModels || !claudeOk) return;
    askedClaude.current = true;
    loadClaudeModels();
  }, [open, claudeModels, claudeOk]);
  useEffect(() => {
    if (!open) asked.current = false;
    if (!open || asked.current || codexModels || !wantCodex) return;
    asked.current = true;
    if (codexError) useSetup.setState({ codexModelsError: null });
    loadCodexModels();
  }, [open, codexModels, codexError, wantCodex]);
  const provider: Provider = summary?.provider ?? providerOf(settings.model);
  const viewing = browsing ?? provider;
  // Checking OpenCode starts its server, so the list loads only once the OpenCode tab is shown.
  const askedOpencode = useRef(false);
  useEffect(() => {
    if (!open) askedOpencode.current = false;
    if (!open || viewing !== 'opencode' || askedOpencode.current || opencodeModels || opencodeStatus?.installed === false) return;
    askedOpencode.current = true;
    if (opencodeError) useSetup.setState({ opencodeModelsError: null });
    loadOpencodeModels();
  }, [open, viewing, opencodeModels, opencodeError, opencodeStatus]);
  const codex = codexItems(codexModels);
  const opencode = opencodeItems(opencodeModels);
  // Signed out of Claude, its models stay out of the menu like Codex's do.
  const claude = claudeOk ? claudeItems(claudeModels) : [];
  const current = [...claudeItems(claudeModels), ...codex, ...opencode].find((x) => x.id === settings.model || claudeModels?.some((m) => m.id === x.id && m.alias === settings.model));
  const efforts = current?.efforts ?? FALLBACK_EFFORTS[provider];
  const checked = picked ?? current?.id ?? settings.model;
  const eff = Math.max(0, efforts.indexOf(settings.effort));
  const hintAt = Math.min(preview ?? eff, efforts.length - 1);
  const label = current?.name ?? (settings.model && settings.model !== OPENCODE_DEFAULT ? settings.model : 'Provider default');
  const view = catalogs[viewing];
  const catalog = viewing === 'claude' ? claude : viewing === 'codex' ? codex : opencode;
  const selected = catalog.find((m) => m.id === checked) ?? (viewing === provider && settings.model ? { id: settings.model, name: label, desc: 'Current model', provider, efforts, defaultEffort: settings.effort } : null);
  const available = selected && !catalog.some((m) => m.id === selected.id) ? [...catalog, selected] : catalog;
  const visible = view.query.trim() ? available.filter((m) => [`${m.name} ${m.id} ${m.desc}`, `${tr(m.name)} ${m.id} ${tr(m.desc)}`].some((text) => text.toLowerCase().includes(view.query.trim().toLowerCase()))) : available;
  // A model of the other provider takes the tab over in place, so both lists stay usable.
  const keyed = visible;
  const browse = (patch: Partial<typeof view>) => setCatalogs((s) => ({ ...s, [viewing]: { ...s[viewing], ...patch } }));
  const pending = usePending(['model', 'effort', 'speed']) && !own;
  const advisorPending = usePending(['advisor']) && !own;
  const advisorShown = !own && !!summary && provider === 'claude';
  const advisorOn = advisorShown && !!settings.advisor;
  const fastAvailable = codexFast(codexModels?.find((m) => settings.model ? m.id === settings.model || m.model === settings.model : m.isDefault));
  const agentSpeedShown = !own && (provider === 'claude' || provider === 'codex');
  const agentSpeed = useCodexAgentSpeed(open && agentSpeedShown, summary?.id);

  // The menu stays open after a model pick so effort can be set right after.
  const pick = (m: ModelItem) => {
    const useDefaults = !own && (!summary || summary.fresh) && m.provider !== provider;
    const base = useDefaults ? useSetup.getState().settings?.providerDefaults?.[m.provider] ?? settings : settings;
    const effort = m.efforts.includes(base.effort) ? base.effort : m.provider === 'claude' && base.effort === 'ultra' && m.efforts.includes('max') ? 'max' : m.defaultEffort;
    const ok = blink(listRef.current!, () => {
      apply({ model: m.id, effort, ...(useDefaults && summary ? { mode: base.mode, speed: base.speed ?? 'standard' } : {}) });
      setPicked(null);
      itemsRef.current?.querySelector<HTMLElement>(`[data-m="${CSS.escape(m.id)}"]`)?.focus({ preventScroll: true });
    });
    if (ok) setPicked(m.id);
  };
  const setEffort = (i: number) => apply({ effort: efforts[Math.max(0, Math.min(efforts.length - 1, i))] });
  const onKeyDown = (e: KeyboardEvent<HTMLElement>) => {
    if ((e.target as HTMLElement).matches('input')) {
      if (e.key === 'ArrowDown') { e.preventDefault(); itemsRef.current?.querySelector<HTMLElement>('.mi')?.focus(); }
      return;
    }
    if (roveMenu(e)) return;
    const k = +e.key;
    if (k >= 1 && k <= keyed.length) {
      itemsRef.current!.querySelector<HTMLElement>(`[data-m="${keyed[k - 1].id}"]`)?.focus();
      pick(keyed[k - 1]);
    }
  };
  const groups: [Provider, ModelItem[]][] = [[viewing, visible]];
  const codexNote = codexStatus?.installed === false ? 'Install Codex to use its models' : codexError && codexStatus?.signedIn !== false ? null
    : codexStatus?.signedIn === false ? 'Sign in to Codex in Settings › Account to use it'
    : !codexModels ? 'Loading Codex models…' : null;
  const onBarsKey = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
    e.preventDefault();
    setEffort(eff + (e.key === 'ArrowRight' ? 1 : -1));
  };

  return (
    <>
      <button type="button" ref={btnRef} className={`seg${pending ? ' pending' : ''}`} popoverTarget={popId} aria-haspopup="menu" aria-expanded={open} aria-busy={pending || undefined}>
        <span className="md">{tr(label)}</span><span>·</span><span>{settings.effort}</span>{advisorOn && <span className="adv-chip">+ Fable</span>}<Chev />
      </button>
      <div className="pop mpop model-pop" id={popId} popover="auto" ref={popRef} aria-label={tr("Model and effort")} onKeyDown={onKeyDown}>
        <div className="model-browse"><Seg<Provider> small label="Model provider" value={viewing} options={[['claude', 'Claude'], ['codex', 'Codex'], ['opencode', 'OpenCode']]} onPick={setBrowsing} /></div>
        <div className="mcp-sbox"><input className="mcp-search" aria-label={tr('Search {provider} models', { provider: tr(GROUP[viewing]) })} placeholder={tr("Search models")} value={view.query} onChange={(e) => browse({ query: e.target.value })} /></div>
        <div className="mlist" ref={listRef}>
          <div role="menu" ref={itemsRef}>
            {groups.map(([p, items]) => {
              const note = p === 'codex' ? codexNote : p === 'opencode' ? opencodeNote(opencodeStatus, opencodeModels, opencodeError) : !claudeOk ? 'Sign in to Claude in Settings › Account to use it' : claudeError ?? (!claudeModels ? 'Loading Claude models…' : null);
              return (
                <div key={p} role="group" aria-label={tr(GROUP[p])} className="mgroup">
                  <div className="pg" role="presentation"><span>{tr(GROUP[p])}</span></div>
                  {items.map((m) => {
                    const k = keyed.indexOf(m);
                    return (
                      <button
                        type="button" key={m.id} className="mi" role="menuitemradio" aria-checked={m.id === checked} data-m={m.id}
                        onClick={() => pick(m)}
                      >
                        <span className="nm2">{tr(m.name)}</span><small>{tr(m.desc)}</small>
                        <span className="side"><span className="ck"><Check /></span>{k >= 0 && k < 9 && <kbd>{k + 1}</kbd>}</span>
                      </button>
                    );
                  })}
                  {note && <p className="mnote">{tr(note)}</p>}
                  {!items.length && !note && <p className="mnote">{tr("No models found")}</p>}
                </div>
              );
            })}
          </div>
          <i className="hl"></i>
        </div>
        {viewing === 'codex' && codexError && <><p className="mnote" role="alert">{codexError}</p><button type="button" className="mi" onClick={() => { useSetup.setState({ codexModelsError: null }); loadCodexModels(); }}>{tr("Retry loading models")}</button></>}
        {viewing === 'opencode' && opencodeError && <><p className="mnote" role="alert">{opencodeError}</p><button type="button" className="mi" onClick={() => { useSetup.setState({ opencodeModelsError: null, opencodeModels: null }); loadOpencodeModels(); }}>{tr("Retry loading models")}</button></>}
        {viewing === 'claude' && claudeError && <button type="button" className="mi" onClick={() => { useSetup.setState({ claudeModelsError: null }); loadClaudeModels(); }}>{tr("Retry loading models")}</button>}
        {!own && provider === 'codex' && <>
          <div className="sep"></div>
          <div className="effh"><b style={{ fontWeight: 400 }}>{tr("Speed")}</b><Seg small label="Codex speed" value={settings.speed ?? 'standard'} options={fastAvailable || settings.speed === 'fast' ? [['standard', 'Standard'], ['fast', fastAvailable ? 'Fast' : 'Fast unavailable']] : [['standard', 'Standard']]} onPick={(speed) => { if (speed === 'standard' || fastAvailable) apply({ speed }); }} /></div>
          <p className="mnote">{tr(!fastAvailable && settings.speed === 'fast' ? 'Choose Standard. Fast is unavailable for this model.' : 'Fast increases usage.')} {tr(summary?.state === 'working' ? 'Applies to your next new turn, not messages added to this reply.' : 'Applies to your next message.')}</p>
        </>}
        {agentSpeedShown && agentSpeed.installed && <>
          <div className="sep"></div>
          <div className="effh">
            <b style={{ fontWeight: 400 }}>{tr("Codex agents")}</b>
            <Seg small label="Codex agents speed" value={settings.codexAgentSpeed ?? 'standard'} options={AGENT_SPEEDS}
              disabledOption={agentSpeed.available ? undefined : 'fast'} onPick={(codexAgentSpeed) => apply({ codexAgentSpeed })} />
          </div>
          <p className="mnote">{tr(agentSpeed.hint)}</p>
        </>}
        {efforts.length > 0 && <>
        <div className="sep"></div>
        <div className="effh"><b style={{ fontWeight: 400 }}>{tr("Effort")}</b><span>{efforts[hintAt]} · {tr(E[efforts[hintAt]])}</span></div>
        <div
          className={`bars${preview !== null ? ' pv' : ''}`} role="slider" tabIndex={0} aria-label={tr("Effort")} aria-valuemin={1} aria-valuemax={efforts.length}
          aria-valuenow={eff + 1} aria-valuetext={settings.effort} onKeyDown={onBarsKey} onMouseLeave={() => setPreview(null)}
          style={{ gridTemplateColumns: `repeat(${efforts.length},1fr)` }}
        >
          {efforts.map((e, i) => (
            <button
              type="button" key={e} tabIndex={-1} aria-label={e} className={`${i <= eff ? 'on' : ''}${preview !== null && i <= preview ? ' pvon' : ''}`}
              onClick={() => setEffort(i)} onMouseOver={() => setPreview(i)}
            >
              <i style={{ height: 8 + Math.round((i * 20) / Math.max(1, efforts.length - 1)) }}></i>
            </button>
          ))}
        </div>
        <div className="effn"><span>{tr("faster")}</span><span>{tr("deeper")}</span></div>
        </>}
        {advisorShown && viewing === 'claude' && <>
          <div className="sep"></div>
          <div className="adv-set" onClick={(e) => { if (!(e.target as HTMLElement).closest('button')) apply({ advisor: !advisorOn }); }}>
            <span className="adv-set-t" id={`${popId}-adv`}>{tr("Fable advisor")}</span>
            <small id={`${popId}-adv-h`}>{tr("Claude asks Fable at key moments")}</small>
            <button
              type="button" role="switch" className="set-sw" aria-checked={advisorOn} aria-busy={advisorPending || undefined}
              aria-labelledby={`${popId}-adv`} aria-describedby={`${popId}-adv-h`} onClick={() => apply({ advisor: !advisorOn })}
            ><i /></button>
          </div>
          {advisorOn && <p className="mnote adv-cost">{tr("Each review reads the whole conversation again, so it costs more as the chat grows.")}</p>}
        </>}
      </div>
    </>
  );
}

// The composer's + button: one menu for everything besides typing, the model and Send. A row that opens its own popover
// hands over to it: this menu fades out under it and closes with it, so a pick or Esc there closes both.
export function PlusMenu({ onArm, children }: { onArm: () => void; children: ReactNode }) {
  const { btnRef, popRef, open } = usePopover('plusPop', true);
  const handoff = useRef<(() => void) | null>(null);
  useEffect(() => {
    if (!open) handoff.current?.();
  }, [open]);
  const hide = () => popRef.current?.matches(':popover-open') && popRef.current.hidePopover();
  const onClick = (e: MouseEvent<HTMLDivElement>) => {
    const row = (e.target as Element).closest('.mi');
    if (!row || row.closest('[popover]') !== e.currentTarget) return;
    const child = document.getElementById(row.getAttribute('popovertarget') ?? '');
    if (!child) return void hide();
    handoff.current?.();
    const pop = e.currentTarget;
    const onToggle = (ev: Event) => {
      if ((ev as ToggleEvent).newState === 'open') return void (pop.dataset.handed = '');
      off();
      hide();
    };
    const off = () => {
      child.removeEventListener('toggle', onToggle);
      delete pop.dataset.handed;
      handoff.current = null;
    };
    child.addEventListener('toggle', onToggle);
    handoff.current = off;
  };
  // Keys inside a nested menu are that menu's own.
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => (e.target as Element).closest('[popover]') === e.currentTarget && roveMenu(e);
  return (
    <>
      <button
        type="button" ref={btnRef} className="attach plus-btn" popoverTarget="plusPop" aria-haspopup="menu" aria-expanded={open}
        aria-label={tr("Attach and more")} title={tr("Attach, voice, skills and more")} onPointerDown={onArm}
      >
        <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10M3 8h10" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" /></svg>
      </button>
      <div className="pop mpop ctx plus-pop" id="plusPop" popover="auto" ref={popRef} role="menu" aria-label={tr("Attach and more")} onClick={onClick} onKeyDown={onKeyDown}>
        {children}
      </div>
    </>
  );
}

// Built-in packs get a blurb; files in ~/.claude/mcp show their name only.
const MCP_INFO: Record<string, string> = {
  'claude-in-chrome': 'Your Chrome: browse, click, read pages',
  'playwright (panel)': 'Playwright on the Browser panel',
  'devtools (panel)': 'Chrome DevTools on the Browser panel',
};
const MCP_GROUPS: [McpGroup, string][] = [['pack', 'Optional'], ['user', 'Your servers'], ['project', 'Project'], ['claudeai', 'claude.ai'], ['plugin', 'Plugins'], ['other', 'Other']];
// Chrome is a CLI flag, so unlike the other packs it needs a restart.
const CHROME = 'claude-in-chrome';
const CONNECTORS_URL = 'https://claude.ai/customize/connectors';
const GROUP_NAME = Object.fromEntries(MCP_GROUPS) as Record<McpGroup, string>;

// "claude.ai Gmail" reads "Gmail" under claude.ai; "plugin:figma:figma" reads "figma".
function mcpLabel(r: McpRow) {
  if (r.group === 'claudeai') return r.key.replace(/^claude\.ai /, '');
  const [tag, plugin, server] = r.key.split(':');
  if (r.group === 'plugin' && tag === 'plugin' && plugin && server) return plugin === server ? plugin : `${plugin} · ${server}`;
  return r.key;
}

const isBad = (r: McpRow) => r.state === 'failed' || (r.group === 'pack' && r.state === 'needs-auth');

function mcpCount(rows: McpRow[]) {
  const on = rows.filter((r) => r.on && !r.locked && r.group !== 'builtin');
  return { on: on.length, bad: on.some(isBad) };
}

const restarts = (r: McpRow) => r.group !== 'pack' || r.key === CHROME;

// What a row says at a glance: a mark and a short word on the right, and a line under the name only when something needs attention.
type Mark = 'ok' | 'wait' | 'warn' | 'bad' | 'done' | null;
type RowView = { mark: Mark; word: string; sub?: string; tone?: 'warn' | 'bad' };

function mcpView(r: McpRow, live: boolean, phase: McpPhase | undefined, applying: boolean, auth: McpAuth | undefined, flash: string | undefined): RowView {
  if (r.pending || (applying && phase)) return { mark: 'wait', word: 'Pending' };
  if (flash) return { mark: 'done', word: flash };
  if (r.needs) return { mark: null, word: 'Paused', sub: r.needs };
  if (r.state === 'disabled') return { mark: null, word: 'Off in /mcp', sub: 'Turned off in Claude Code for this folder' };
  if (auth && r.on) {
    if (auth.step === 'opening') return { mark: 'wait', word: 'Opening', sub: 'Asking for the sign-in page' };
    if (auth.step === 'checking') return { mark: 'wait', word: 'Checking', sub: 'Looking for your sign-in' };
    if (auth.error) return { mark: 'warn', word: '', sub: auth.error, tone: 'bad' };
    return auth.manual ? { mark: 'wait', word: '', sub: 'Finish in the new tab, then come back' } : { mark: 'wait', word: 'Waiting', sub: 'Finish in the new tab; this updates itself' };
  }
  if (!r.on || !live) return { mark: null, word: '' };
  switch (r.state) {
    case 'connected': return { mark: 'ok', word: r.tools ? tr(r.tools === 1 ? '{n} tool' : '{n} tools', { n: r.tools }) : 'Connected' };
    case 'pending': return { mark: 'wait', word: 'Connecting' };
    case 'needs-auth': return { mark: 'warn', word: '', sub: 'Needs sign-in', tone: 'warn' };
    case 'failed': return { mark: 'bad', word: 'Failed', sub: r.error, tone: 'bad' };
  }
  return { mark: null, word: 'Not loaded' };
}

// Opened inside the click so popup blockers allow it, then pointed at the sign-in page once the server answers.
// null: the desktop app, which opens the page in the system browser once the URL is known.
const authTabs = new Map<string, Window | null>();
const tabKey = (sid: string, server: string) => `${sid}\n${server}`;

// Stage packs and servers together; only Apply changes the session.
export function McpMenu() {
  const summary = useStore(currentSummary);
  // Mounted only with a session, so the popover hook always finds its element. An older server without mcpCount lists packs only.
  return summary && summary.caps?.mcpMenu !== false && (summary.mcpCount || summary.mcp?.length) ? <McpPop key={summary.id} summary={summary} /> : null;
}

function McpPop({ summary }: { summary: SessionSummary }) {
  const { btnRef, popRef, open } = usePopover('mcpPop');
  const list = useStore((s) => s.mcpLists[summary.id]);
  const searchRef = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState('');
  const [draft, setDraft] = useState<Record<string, boolean>>({});
  useEffect(() => {
    if (!open) {
      setQuery('');
      setDraft({});
      return;
    }
    send({ type: 'mcp-status', sessionId: summary.id });
    if (!isNarrow()) searchRef.current?.focus({ preventScroll: true });
  }, [open, summary.id]);
  const rows: McpRow[] = list?.servers ?? summary.mcp.map((p) => ({ ...p, group: 'pack' }));
  const count = summary.mcpCount ?? mcpCount(rows);
  const live = list?.live ?? false;
  const phase = list?.phase;
  const auth = list?.auth;
  const servers = list?.servers;
  useEffect(() => {
    if (!servers) return;
    setDraft((d) => Object.fromEntries(Object.entries(d).filter(([key, on]) => servers.some((r) => r.key === key && r.on !== on))));
  }, [servers]);

  // Short "Applied" / "Signed in" marks after a change lands, by row key; '' is the footer.
  const [flash, setFlash] = useState<Record<string, { word: string; at: number }>>({});
  // Rows whose change waits for a restart; kept through the restart, when the list has no live states.
  const [applying, setApplying] = useState<string[]>([]);
  const prevRows = useRef(new Map<string, McpRow>());
  const prevPhase = useRef<McpPhase | undefined>(undefined);
  useEffect(() => {
    const now = servers ?? [];
    const pend = now.filter((r) => r.pending).map((r) => r.key);
    const all = [...new Set([...applying, ...pend])];
    const add: Record<string, { word: string; at: number }> = {};
    const at = Date.now();
    for (const r of now) {
      const p = prevRows.current.get(r.key);
      if (p?.state === 'needs-auth' && r.state === 'connected') add[r.key] = { word: 'Signed in', at };
    }
    prevRows.current = new Map(now.map((r) => [r.key, r]));
    const was = prevPhase.current;
    prevPhase.current = phase;
    if (!phase && live) {
      for (const k of all) if (!pend.includes(k)) add[k] = { word: 'Applied', at };
      if (was === 'restarting' || was === 'waiting') add[''] = { word: 'Applied', at };
      if (all.length !== pend.length) setApplying(pend);
    } else if (all.length !== applying.length) setApplying(all);
    if (Object.keys(add).length) setFlash((f) => ({ ...f, ...add }));
  }, [servers, phase, live, applying]);
  useEffect(() => {
    if (!Object.keys(flash).length) return;
    const t = setTimeout(() => setFlash((f) => Object.fromEntries(Object.entries(f).filter(([, v]) => Date.now() - v.at < 2400))), 2500);
    return () => clearTimeout(t);
  }, [flash]);

  // Points the tab opened on click at the sign-in page, or closes it when there is nothing to open.
  useEffect(() => {
    for (const [k, tab] of authTabs) {
      const [sid, server] = k.split('\n');
      if (sid !== summary.id) continue;
      const a = auth?.[server];
      if (a?.step === 'opening') continue;
      authTabs.delete(k);
      if (!tab) {
        if (a?.url) openExternal(a.url);
      } else if (a?.url && !tab.closed) {
        tab.opener = null;
        tab.location.href = a.url;
      } else tab.close();
    }
  }, [auth, summary.id]);

  const check = (server: string) => {
    setMcpAuth(summary.id, server, { ...auth?.[server], step: 'checking', error: undefined });
    send({ type: 'mcp-reconnect', sessionId: summary.id, server });
  };
  // claude.ai connectors finish on claude.ai; coming back to this tab checks them.
  // A check that found no sign-in yet keeps watching, so finishing later still lands.
  const manual = Object.entries(auth ?? {}).filter(([, a]) => a.step === 'waiting' && a.manual).map(([k]) => k).join('\n');
  // Opening or Checking that gets no answer turns into an error instead of spinning.
  const busy = Object.entries(auth ?? {}).filter(([, a]) => a.step === 'opening' || a.step === 'checking').map(([k]) => k).join('\n');
  useEffect(() => {
    if (!busy) return;
    const t = setTimeout(() => {
      for (const k of busy.split('\n')) {
        const a = useStore.getState().mcpLists[summary.id]?.auth?.[k];
        if (a?.step === 'opening' || a?.step === 'checking') setMcpAuth(summary.id, k, { ...a, step: 'waiting', error: tr('No answer from the server. Try again.') });
      }
    }, 15_000);
    return () => clearTimeout(t);
  }, [busy, summary.id]);
  useEffect(() => {
    if (!manual) return;
    const onFocus = () => {
      for (const k of manual.split('\n')) {
        setMcpAuth(summary.id, k, { ...useStore.getState().mcpLists[summary.id]?.auth?.[k], step: 'checking', error: undefined });
        send({ type: 'mcp-reconnect', sessionId: summary.id, server: k });
      }
    };
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, [manual, summary.id]);

  const signIn = (row: McpRow) => {
    if (inTauri()) authTabs.set(tabKey(summary.id, row.key), null);
    const tab = inTauri() ? null : window.open('', '_blank');
    if (tab) {
      tab.document.title = tr('Signing in…');
      tab.document.body.textContent = tr('Opening the sign-in page for {server}…', { server: mcpLabel(row) });
      authTabs.set(tabKey(summary.id, row.key), tab);
    }
    setMcpAuth(summary.id, row.key, { step: 'opening' });
    send({ type: 'mcp-auth', sessionId: summary.id, server: row.key });
  };

  const toggle = (row: McpRow) => {
    if (row.locked || phase) return;
    setDraft((d) => {
      const next = { ...d, [row.key]: !(d[row.key] ?? row.on) };
      if (next[row.key] === row.on) delete next[row.key];
      return next;
    });
  };
  const pending = rows.filter((r) => !r.locked && draft[r.key] !== undefined && draft[r.key] !== r.on);
  const apply = (keepDefault: boolean) => {
    const next = rows.map((r) => ({ ...r, on: r.locked ? r.on : draft[r.key] ?? r.on }));
    const packs = next.filter((r) => r.group === 'pack');
    const servers = Object.fromEntries(next.filter((r) => r.group !== 'pack' && !r.locked && r.group !== 'builtin').map((r) => [r.key, r.on]));
    send({ type: 'set-mcp', sessionId: summary.id, keys: packs.filter((r) => r.on).map((r) => r.key), servers, keepDefault });
  };
  // Boots this session's Claude Code without a message, so connectors, plugins and live states show up.
  const start = () => {
    patchMcpList(summary.id, { phase: 'starting', error: undefined });
    send({ type: 'warm', sessionId: summary.id });
  };

  const q = query.trim().toLowerCase();
  const match = (r: McpRow) => !q || [r.key, GROUP_NAME[r.group] ?? '', tr(GROUP_NAME[r.group] ?? '')].some((s) => s.toLowerCase().includes(q));
  const shown = rows.filter((r) => r.group !== 'builtin' && match(r));
  const builtins = rows.filter((r) => r.group === 'builtin');

  return (
    <>
      <button
        type="button" ref={btnRef} className={`mi${count.bad ? ' risk' : ''}`} popoverTarget="mcpPop" role="menuitem" aria-haspopup="menu" aria-expanded={open}
        aria-label={[tr('MCP servers'), count.on ? tr('{n} on', { n: count.on }) : '', count.bad ? tr('needs attention') : ''].filter(Boolean).join(', ')}
      >
        <span className="nm2"><PlugIcon />{tr("MCP servers")}</span>{count.on > 0 && <span className="side md"><span className="mi-n">{count.on}</span></span>}
      </button>
      {/* Outside the + menu's DOM, so /mcp can show it while that menu is closed. */}
      {createPortal(<div className="pop mpop" id="mcpPop" popover="auto" ref={popRef} aria-label={tr("MCP servers")}>
        <div className="pg"><span>{tr("MCP servers")}</span><span>{tr("This session")}</span></div>
        <p className="mcp-hint">{tr("Stage changes, then apply.")}</p>
        <div className="mcp-sbox">
          <input
            ref={searchRef} className="mcp-search" placeholder={tr("Search by name or source")} aria-label={tr("Search MCP servers")} value={query}
            autoComplete="off" spellCheck={false} onChange={(e) => setQuery(e.currentTarget.value)}
            onKeyDown={(e) => { if (e.key === 'Enter') e.preventDefault(); }}
          />
          {query && (
            <button type="button" className="mcp-clear" aria-label={tr("Clear search")} onClick={() => { setQuery(''); searchRef.current?.focus(); }}>
              <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M2 2l6 6M8 2l-6 6" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" /></svg>
            </button>
          )}
        </div>
        <div className="mcp-scroll" role="group" aria-label={tr("Servers")}>
          {[true, false].map((active) => {
            const items = shown.filter((r) => (live ? (r.active ?? (r.state === 'connected' && !r.pending)) : r.on) === active);
            return items.length ? (
              <Fragment key={String(active)}>
                <div className="mcp-gh" role="presentation"><span>{tr(active ? (live ? 'Active in this session' : 'Selected for this session') : live ? 'Not active' : 'Available')}</span></div>
                {items.map((r) => {
                  const view = mcpView(r, live, phase, applying.includes(r.key), auth?.[r.key], flash[r.key]?.word);
                  // A staged row keeps its status line, so the rows under the pointer do not move.
                  return (
                    <McpItem
                      // A pack and a config server can share a name (the shadcn pack and a "shadcn" server).
                      key={`${r.group}:${r.key}`} row={r} onToggle={toggle} onSignIn={signIn} onCheck={check}
                      selected={draft[r.key] ?? r.on} disabled={!!phase} auth={auth?.[r.key]}
                      view={draft[r.key] !== undefined && draft[r.key] !== r.on ? { ...view, mark: 'wait', word: 'Pending' } : view}
                    />
                  );
                })}
              </Fragment>
            ) : null;
          })}
          {!shown.length && <div className="mcp-empty">{q ? tr('No server matches “{query}”', { query: query.trim() }) : tr('No servers')}</div>}
        </div>
        <div className="mcp-apply">
          <span role="status">{pending.length ? tr(pending.length === 1 ? '{n} change ready to apply' : '{n} changes ready to apply', { n: pending.length })
            : rows.some((r) => r.pending) ? tr('Applied changes are pending') : null}</span>
          {/* The footer below says when a pending change lands; this line says what Apply does. */}
          <small>{tr(pending.some(restarts) && live ? 'Claude Code restarts; your chat is kept.' : 'A default applies to new sessions; open sessions keep their choices.')}</small>
          <div><button type="button" disabled={!!phase || !pending.length} onClick={() => apply(false)}>{tr("Apply to this session")}</button>
          <button type="button" disabled={!!phase || !pending.length} onClick={() => apply(true)}>{tr("Apply and keep as default")}</button></div>
        </div>
        {list && <McpFoot live={live} phase={phase} error={list.error} done={!!flash['']} onStart={start} />}
        {builtins.length > 0 && (
          <div className="mcp-built" title={tr("The app needs these, so they stay on")}>{tr('Built-in, always on: {servers}', { servers: builtins.map((b) => b.key).join(', ') })}</div>
        )}
      </div>, document.body)}
    </>
  );
}

// The status line under the list: why states are missing, what Claude Code is doing, or that a change landed.
function McpFoot({ live, phase, error, done, onStart }: { live: boolean; phase?: McpPhase; error?: string; done: boolean; onStart: () => void }) {
  if (phase) {
    const text = phase === 'waiting' ? 'Waiting for this reply to end before restarting Claude Code. The chat continues.'
      : phase === 'restarting' ? 'Restarting Claude Code to apply your change. The chat continues.' : 'Starting Claude Code…';
    return <div className="mcp-foot" role="status"><span className="mcp-mk"><Led size="sm" pattern="calm" /></span><span>{tr(text)}</span></div>;
  }
  if (error) {
    return (
      <div className="mcp-foot bad" role="alert">
        <span title={error}>{error}</span>
        <button type="button" onClick={onStart}>{tr("Check connection")}</button>
      </div>
    );
  }
  if (done) return <div className="mcp-foot ok" role="status"><span className="mcp-mk"><Check /></span><span>{tr("Applied. Same conversation, fresh Claude Code.")}</span></div>;
  if (live) return null;
  return (
    <div className="mcp-foot">
      <span>{tr("Claude Code isn't running here yet, so connections are unchecked.")}</span>
      <button type="button" onClick={onStart}>{tr("Check now")}</button>
    </div>
  );
}

const MARK: Record<Exclude<Mark, null>, ReactNode> = {
  ok: <i className="mcp-dot ok" />, warn: <i className="mcp-dot warn" />, bad: <i className="mcp-dot bad" />,
  done: <span className="mcp-done"><Check /></span>, wait: <Led size="sm" pattern="calm" />,
};

type ItemProps = {
  row: McpRow; view: RowView; auth?: McpAuth;
  selected: boolean; disabled: boolean;
  onToggle: (r: McpRow) => void; onSignIn: (r: McpRow) => void; onCheck: (server: string) => void;
};

// The whole row toggles for a big mouse target; the switch is the control keyboards and screen readers use.
function McpItem({ row, view, auth, selected, disabled, onToggle, onSignIn, onCheck }: ItemProps) {
  const id = useId();
  const stop = (e: MouseEvent) => e.stopPropagation();
  // A row staged off offers no sign-in.
  const needsAuth = row.on && selected && row.state === 'needs-auth' && !row.pending;
  let action: ReactNode = null;
  // A claude.ai connector that is not signed in yet keeps Check; a fresh sign-in would open another tab.
  if (needsAuth && (!auth || (auth.error && !auth.manual))) action = <button type="button" className="mcp-act" onClick={(e) => { stop(e); onSignIn(row); }}>{tr(auth ? 'Try again' : 'Sign in')}</button>;
  else if (needsAuth && auth?.step === 'waiting' && auth.manual) action = <button type="button" className="mcp-act" onClick={(e) => { stop(e); onCheck(row.key); }}>{tr("Check")}</button>;
  // The tab may have been blocked, and claude.ai keeps its own connector settings.
  // Stopped here, so the app's shared link listener never sees it; the desktop app opens it in the system browser itself.
  const stopLink = (e: MouseEvent<HTMLAnchorElement>) => {
    stop(e);
    if (!inTauri()) return;
    e.preventDefault();
    openExternal(e.currentTarget.href);
  };
  const link = needsAuth && auth?.step === 'waiting' && auth.url ? <a href={auth.url} target="_blank" rel="noopener noreferrer" onClick={stopLink}>{tr("Reopen")}</a>
    : needsAuth && auth?.error && row.group === 'claudeai' ? <a href={CONNECTORS_URL} target="_blank" rel="noopener noreferrer" onClick={stopLink}>{tr("Connect on claude.ai")}</a> : null;
  return (
    <div className={`mcp-row${row.locked ? ' locked' : ''}`} onClick={() => onToggle(row)} title={row.error}>
      <span className="mcp-nm">
        <span className="mcp-id"><span id={id} title={mcpLabel(row)}>{mcpLabel(row)}</span><span className="mcp-source">{tr(GROUP_NAME[row.group])}</span></span>
        {MCP_INFO[row.key] && <span className="mcp-inf" title={tr(MCP_INFO[row.key])}>{tr(MCP_INFO[row.key])}</span>}
      </span>
      <span className="mcp-st">
        {view.mark && <span className="mcp-mk">{MARK[view.mark]}</span>}
        {view.word && <span className={`mcp-w${view.mark === 'done' ? ' ok' : ''}`}>{tr(view.word)}</span>}
        {action}
      </span>
      <button
        type="button" role="switch" className="mcp-sw" aria-checked={selected} aria-labelledby={id} disabled={row.locked || disabled}
        onClick={(e) => { stop(e); onToggle(row); }}
      >
        <i></i>
      </button>
      {(view.sub || link) && (
        <small className={`mcp-sub${view.tone ? ` ${view.tone}` : ''}`}>{view.sub && tr(view.sub)}{view.sub && link ? ' · ' : ''}{link}</small>
      )}
    </div>
  );
}
