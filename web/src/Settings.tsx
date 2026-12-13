import { createContext, useContext, useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore, type CSSProperties, type KeyboardEvent, type ReactNode, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { CALL_VOICES, CLAIM_CHECKERS_MAX, CLAIMS_MODEL, OPENCODE_DEFAULT, OPEN_MODE_LABEL, PROVIDERS, PROVIDER_LABEL, claimAgent, providerOf, type Provider, type BrowserDefault, type CallVoice, type ClaimChecker, type ConfigLanguage, type EngineInfo, type Effort, type Mode, type OpenMode, type Settings as SessionSettings, type SettingsPatch, type SettingsView, type ShellInfo, type VisualBuild } from '../../server/protocol.ts';
import { PowerIcon, Check, Chev, CopyBtn, FOSI, MidCut, SPRING, Seg, XIcon, pref, reduceMotion, tilde, trapTab } from './bits.tsx';
import { onNotice, setDefaults, useStore } from './store.ts';
import { isBusy } from './actions.ts';
import { AGENT_SPEEDS, E, FALLBACK_EFFORTS, PM, claudeItems, codexItems, opencodeItems, roveMenu, useCodexAgentSpeed } from './Menus.tsx';
import { checkAgain, checkCodex, checkOpencode, hereEngine, herePath, loadClaudeModels, loadCodexModels, loadOpencodeModels, loadCallVoices, loadSettings, plainOpenError, saveSettings, switchEngine, useSetup } from './setup.ts';
import { appInfo, inTauri, notifyAllowed, notifyPermission } from './tauri.ts';
import { canCall } from './call.ts';
import { THEME_MODES, setThemeMode, useThemeMode, type ThemeMode } from './theme.ts';
import { FOCUS_IDS, setPref, usePref, useSavedPref, type PrefValue } from './prefs.ts';
import { useLite } from './perf.ts';
import { useDictation } from './dictation.ts';
import { closeTrack, setVoiceOn } from './Voice.tsx';
import { send } from './socket.ts';
import { CodexAccount, ExternalIcon, OpencodeAccount, SignInFlow, SignedIn } from './Account.tsx';
import { checkUpdates, doneRun, failedRun, isActive, startUpdate, useUpdate } from './releases.ts';
import { UpdateSteps, busyText, notesUrl, useBusySessions } from './Update.tsx';
import { ClaudeAccounts } from './Accounts.tsx';
import { accountWanted, loadAccounts } from './setup.ts';
import { ESSENTIALS, READY, type Chapter } from './tour/chapters.ts';
import { playTour } from './tour/state.ts';
import { TourIcon } from './tour/Entry.tsx';
import { dropPreview, loadHooks, previewHooks, setHooks, useTerminal } from './terminal.ts';
import { loadFolderMenu, setFolderMenu, useFolderMenu } from './folderOpen.ts';
import { DesktopInstallSection } from './DesktopInstall.tsx';
import { LinkRelayField } from './LinkRelayField.tsx';
import { tr, trx } from './i18n.ts';
import { PANE_LABEL, PANE_TABS, type SettingsPane, type SettingsTab } from './settingsIndex.ts';
import { onSettingsTarget, takeSettingsTarget } from './SettingsEntry.tsx';
import { askQuit } from './HeaderMenu.tsx';
import { ContentProviders } from './content/Providers.tsx';

type Save = { saving: boolean; saved: boolean; error: string | null };

// Per-pane save state, so "Saved" and errors show next to what changed.
function useSave() {
  const [st, setSt] = useState<Save>({ saving: false, saved: false, error: null });
  const timer = useRef(0);
  useEffect(() => () => clearTimeout(timer.current), []);
  const save = async (patch: SettingsPatch) => {
    clearTimeout(timer.current);
    setSt({ saving: true, saved: false, error: null });
    const error = await saveSettings(patch);
    setSt({ saving: false, saved: !error, error });
    if (!error) timer.current = window.setTimeout(() => setSt((s) => ({ ...s, saved: false })), 1600);
    return error;
  };
  return [st, save] as const;
}

const svg = (body: ReactNode) => () => (
  <svg width="16" height="16" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">{body}</svg>
);
const AppearanceIcon = svg(<><circle cx="7" cy="7" r="5.2" /><path d="M7 1.8a5.2 5.2 0 0 1 0 10.4z" fill="currentColor" stroke="none" /></>);
const AccountIcon = svg(<path d="M7 6.6a2.4 2.4 0 1 0 0-4.8 2.4 2.4 0 0 0 0 4.8zM2.6 12.2c.5-2.4 2.2-3.8 4.4-3.8s3.9 1.4 4.4 3.8" />);
const BellIcon = svg(<path d="M3.5 9.6V6.4a3.5 3.5 0 0 1 7 0v3.2l1.1 1.3H2.4zM5.8 12.4h2.4" />);
const UpdateIcon = svg(<path d="M11.7 6.3A4.8 4.8 0 0 0 3 4.3M2.3 7.7A4.8 4.8 0 0 0 11 9.7M3 1.8v2.5h2.5M11 12.2V9.7H8.5" />);
const NewIcon = svg(<><rect x="1.8" y="1.8" width="10.4" height="10.4" rx="2.4" /><path d="M7 4.6v4.8M4.6 7h4.8" /></>);
const WindowIcon = svg(<><rect x="1.8" y="2.4" width="10.4" height="9.2" rx="2" /><path d="M1.8 5h10.4" /></>);

type PaneId = SettingsPane;
const pane = (id: PaneId, Icon: () => ReactNode) => ({ id, label: PANE_LABEL[id], Icon });
const PANES: { id: PaneId; label: string; Icon: () => ReactNode }[] = [
  pane('general', WindowIcon),
  pane('appearance', AppearanceIcon),
  pane('sessions', NewIcon),
  pane('sound', BellIcon),
  pane('account', AccountIcon),
  pane('updates', UpdateIcon),
  pane('tour', TourIcon),
];
// Reopening lands on the pane and tabs used last, for as long as the page lives.
let lastPane: PaneId = 'appearance';
const lastTab: Partial<Record<PaneId, SettingsTab>> = {};

// Reserves the space of data that is still on its way, so nothing jumps when it lands.
const Sk = ({ w, h = 14 }: { w: number | string; h?: number }) => <span className="set-sk" style={{ width: w, height: h }} aria-hidden="true"></span>;

// The header's trailing slot; a tab's save status or action renders into it from inside the tab.
const SideCtx = createContext<HTMLElement | null>(null);
function PaneHead({ side }: { id?: string; side?: ReactNode }) {
  const el = useContext(SideCtx);
  return side && el ? createPortal(side, el) : null;
}

const SaveNote = ({ st }: { st: Save }) => <span className="set-ok" role="status">{st.saving ? tr('Saving…') : st.saved ? tr('Saved') : ''}</span>;

// The "i" beside a label: a real button, so hover and keyboard focus both open the longer explanation.
function Info({ label, hint }: { label: string; hint: string }) {
  const id = useId();
  return (
    <>
      <button type="button" className="set-i" data-tip={tr(hint)} aria-label={tr('More about {label}', { label: tr(label) })} aria-describedby={id}>i</button>
      <span id={id} className="sr">{tr(hint)}</span>
    </>
  );
}

// One titled group: rows share one list box with hairlines; list={false} holds a card or other free content.
function Group({ title, hint, list = true, children }: { title: string; hint?: string; list?: boolean; children: ReactNode | ((labelId: string) => ReactNode) }) {
  const id = useId();
  return (
    <section className="set-grp" aria-labelledby={id} data-field={title}>
      <h3><span id={id}>{tr(title)}</span>{hint && <Info label={title} hint={hint} />}</h3>
      <div className={list ? 'set-list' : 'set-free'}>{typeof children === 'function' ? children(id) : children}</div>
    </section>
  );
}

// A row: label, optional one line and "i" on the leading side, the control trailing; wide stacks the control below.
// data-field lets Ctrl+K land on it.
function Field({ label, hint, line, wide, children }: { label: string; hint?: string; line?: string; wide?: boolean; children: (labelId: string) => ReactNode }) {
  const id = useId();
  return (
    <div className={wide ? 'set-f wide' : 'set-f'} data-field={label}>
      <div className="set-l">
        <div className="set-lt"><span id={id}>{tr(label)}</span>{hint && <Info label={label} hint={hint} />}</div>
        {line && <small>{tr(line)}</small>}
      </div>
      <div className="set-c">{children(id)}</div>
    </div>
  );
}

type Tile<T> = { v: T; name: string; preview: ReactNode; tip?: string };

// A radio group drawn as preview cards; a click applies at once, arrows move and apply too.
function Tiles<T extends string | boolean>({ labelledBy, value, options, disabled, onPick }: { labelledBy: string; value: T; options: Tile<T>[]; disabled?: boolean; onPick: (v: T) => void }) {
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (disabled) return;
    const step = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const i = options.findIndex((o) => o.v === value);
    const next = options[(i + step + options.length) % options.length].v;
    onPick(next);
    e.currentTarget.querySelector<HTMLElement>(`[data-v="${String(next)}"]`)?.focus();
  };
  return (
    <div className="set-tiles" role="radiogroup" aria-labelledby={labelledBy} onKeyDown={onKeyDown} style={{ '--n': options.length === 5 || options.length === 6 ? 3 : Math.min(4, options.length) } as CSSProperties}>
      {options.map((o) => (
        <button
          key={String(o.v)} type="button" role="radio" className="set-tile" data-v={String(o.v)} aria-checked={o.v === value}
          data-tip={o.tip ? tr(o.tip) : undefined} aria-description={o.tip ? tr(o.tip) : undefined}
          tabIndex={o.v === value ? 0 : -1} disabled={disabled} onClick={() => o.v !== value && onPick(o.v)}
        >
          <span className="set-pv" aria-hidden="true">{o.preview}</span>
          <span className="set-tn">{tr(o.name)}<span className="set-ck"><Check /></span></span>
        </button>
      ))}
    </div>
  );
}

type OpenTile = { v: OpenMode; name: string; desc: string; off?: boolean };

function OpenTiles({ labelledBy, value, options, disabled, onPick }: { labelledBy: string; value: OpenMode | undefined; options: OpenTile[]; disabled?: boolean; onPick: (v: OpenMode) => void }) {
  const id = useId();
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (disabled) return;
    const step = e.key === 'ArrowRight' || e.key === 'ArrowDown' ? 1 : e.key === 'ArrowLeft' || e.key === 'ArrowUp' ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const i = Math.max(0, options.findIndex((o) => o.v === value));
    let j = i;
    do j = (j + step + options.length) % options.length;
    while (options[j].off && j !== i);
    const next = options[j].v;
    if (next === value) return;
    onPick(next);
    e.currentTarget.querySelector<HTMLElement>(`[data-v="${String(next)}"]`)?.focus();
  };
  return (
    <div className="set-tiles tauri-open-tiles" role="radiogroup" aria-labelledby={labelledBy} onKeyDown={onKeyDown} style={{ '--n': 1 } as CSSProperties}>
      {options.map((o, i) => (
        <button
          key={String(o.v)} type="button" role="radio" className="set-tile" data-v={String(o.v)} aria-checked={o.v === value}
          aria-describedby={`${id}-${i}`} data-tip={tr(o.desc)}
          tabIndex={o.v === (value ?? options.find((x) => !x.off)?.v) ? 0 : -1} disabled={disabled || o.off} onClick={() => o.v !== value && onPick(o.v)}
        >
          <span className="set-tn">{tr(o.name)}<span className="set-ck"><Check /></span></span>
          <span className="sr" id={`${id}-${i}`}>{tr(o.desc)}</span>
        </button>
      ))}
    </div>
  );
}

// Shows the saved view at once; the server's reply replaces it, which also undoes a refused change.
const optimistic = (patch: Partial<SettingsView>) => useSetup.setState((s) => (s.settings ? { settings: { ...s.settings, ...patch } } : s));

// A toggle that applies on click; the label is clickable too, so the whole text is a target.
function Switch({ label, hint, line, on, disabled, busy, onFlip }: { label: string; hint?: string; line?: string; on: boolean; disabled?: boolean; busy?: boolean; onFlip: () => void }) {
  const id = useId();
  return (
    <div className="set-swrow" data-field={label}>
      <div className="set-l">
        <div className="set-lt"><label htmlFor={id}>{tr(label)}</label>{hint && <Info label={label} hint={hint} />}</div>
        {line && <small>{tr(line)}</small>}
        {hint && <small id={`${id}-h`} className="sr">{tr(hint)}</small>}
      </div>
      <button
        id={id} type="button" role="switch" className="set-sw" aria-checked={on} aria-busy={busy} disabled={disabled}
        aria-describedby={hint ? `${id}-h` : undefined} onClick={onFlip}
      >
        <i></i>
      </button>
    </div>
  );
}

// A small window in a fixed palette, so each theme previews itself whatever theme is on.
const Win = ({ t }: { t: Exclude<ThemeMode, 'system'> }) => <span className="pv-win" data-t={t}><b></b><i></i><i></i><i></i><em></em></span>;
const THEME_PV: Record<ThemeMode, ReactNode> = {
  system: <><Win t="light" /><span className="pv-half"><Win t="dark" /></span></>,
  light: <Win t="light" />,
  dark: <Win t="dark" />,
  carbon: <Win t="carbon" />,
  forest: <Win t="forest" />,
  kanagawa: <Win t="kanagawa" />,
  flexoki: <Win t="flexoki" />,
  gruvbox: <Win t="gruvbox" />,
  nord: <Win t="nord" />,
  mist: <Win t="mist" />,
};

// id, name, and the face each option is drawn in, if not the app's.
type Face<T> = [T, string, string?];
const FONTS: Face<PrefValue<'font'>>[] = [
  ['lexend', 'Lexend', 'var(--font-lexend)'],
  ['noto-serif', 'Noto Serif', 'var(--font-noto-serif)'],
  ['dyslexic', 'OpenDyslexic', 'var(--font-dyslexic)'],
  ['roboto-mono', 'Roboto Mono', 'var(--font-roboto-mono)'],
  ['roboto-slab', 'Roboto Slab', 'var(--font-roboto-slab)'],
  ['bebas', 'Bebas Neue', 'var(--font-bebas)'],
  ['jetbrains-mono', 'JetBrains Mono', 'var(--font-jetbrains-mono)'],
  ['fira-code', 'Fira Code', 'var(--font-fira-code)'],
  ['bricolage', 'Bricolage Grotesque', 'var(--font-bricolage)'],
  ['maven', 'Maven Pro', 'var(--font-maven)'],
  ['shantell', 'Shantell Sans', 'var(--font-shantell)'],
  ['geist', 'Geist', 'var(--font-geist)'],
  ['figtree', 'Figtree', 'var(--font-figtree)'],
  ['plex-sans', 'IBM Plex Sans', 'var(--font-plex-sans)'],
  ['atkinson-next', 'Atkinson Hyperlegible Next', 'var(--font-atkinson-next)'],
  ['literata', 'Literata', 'var(--font-literata)'],
  ['newsreader', 'Newsreader', 'var(--font-newsreader)'],
];
const MSG_FONTS: Face<PrefValue<'msgFont'>>[] = [['app', 'Same as app', 'var(--sans)'], ...FONTS];

// A compact picker: a button that opens a menu; font options draw the button and every option in their own face.
// extra renders beside an item, outside its button; onOpen hears the menu open and close.
function MenuPick<T extends string>({ labelledBy, value, options, disabled, unavailable, onPick, extra, onOpen }: { labelledBy: string; value: T; options: Face<T>[]; disabled?: boolean; unavailable?: T[]; onPick: (v: T) => void; extra?: (v: T) => ReactNode; onOpen?: (open: boolean) => void }) {
  const id = useId();
  const btn = useRef<HTMLButtonElement>(null);
  const pop = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const opened = useRef(onOpen);
  opened.current = onOpen;
  useEffect(() => {
    const p = pop.current!;
    const place = (e: Event) => {
      if ((e as ToggleEvent).newState !== 'open') return;
      const r = btn.current!.getBoundingClientRect();
      p.style.left = `${r.left}px`;
      p.style.top = `${r.bottom + 6}px`;
      p.style.width = `${r.width}px`;
    };
    const toggled = (e: Event) => {
      const on = (e as ToggleEvent).newState === 'open';
      setOpen(on);
      opened.current?.(on);
      if (on) (p.querySelector<HTMLElement>('[aria-checked="true"]:not(:disabled)') ?? p.querySelector<HTMLElement>('.mi:not(:disabled)'))?.focus({ preventScroll: true });
    };
    p.addEventListener('beforetoggle', place);
    p.addEventListener('toggle', toggled);
    return () => {
      p.removeEventListener('beforetoggle', place);
      p.removeEventListener('toggle', toggled);
    };
  }, []);
  const [, name, face] = options.find((o) => o[0] === value) ?? options[0];
  return (
    <>
      <button ref={btn} type="button" className="set-fp" popoverTarget={id} aria-haspopup="menu" aria-expanded={open} aria-labelledby={`${labelledBy} ${id}-v`} disabled={disabled}>
        <span id={`${id}-v`} style={{ fontFamily: face }}>{tr(name)}</span><Chev />
      </button>
      <div className="pop mpop ctx set-fpop" id={id} popover="auto" ref={pop} role="menu" aria-labelledby={labelledBy} onKeyDown={roveMenu}>
        {options.map(([v, n, f]) => {
          const item = (
            <button
              key={v} type="button" className="mi" role="menuitemradio" aria-checked={v === value} disabled={unavailable?.includes(v)}
              onClick={() => {
                pop.current!.hidePopover();
                if (v !== value) onPick(v);
              }}
            >
              <span className="nm2" style={{ fontFamily: f }}>{tr(n)}</span>
              <span className="side"><span className="ck"><Check /></span></span>
            </button>
          );
          const more = extra?.(v);
          return more ? <div key={v} className="mi-row">{item}{more}</div> : item;
        })}
      </div>
    </>
  );
}
const SIZES: Tile<PrefValue<'textScale'>>[] = [
  { v: 's', name: 'Small', preview: <span className="pv-aa" style={{ fontSize: 18 }}>Aa</span> },
  { v: 'm', name: 'Medium', preview: <span className="pv-aa" style={{ fontSize: 21 }}>Aa</span> },
  { v: 'l', name: 'Large', preview: <span className="pv-aa" style={{ fontSize: 24 }}>Aa</span> },
  { v: 'xl', name: 'Extra large', preview: <span className="pv-aa" style={{ fontSize: 28 }}>Aa</span> },
];
const BACKDROPS: Tile<PrefValue<'backdrop'>>[] = [
  { v: 'grid', name: 'Animated grid', tip: 'A faint grid that lights up under the mouse.', preview: <span className="pv-grid"><i></i></span> },
  { v: 'plain', name: 'Plain', tip: 'Just the theme color. Nothing runs behind the app.', preview: <span className="pv-plain"></span> },
  { v: 'grain', name: 'Paper grain', tip: 'Fine paper texture with a faint light from above.', preview: <span className="pv-plain bd-grain" /> },
  { v: 'linen', name: 'Linen', tip: 'Fine woven threads with warm light from the left.', preview: <span className="pv-plain bd-linen" /> },
  { v: 'steel', name: 'Brushed steel', tip: 'Fine horizontal strokes with a cool sheen.', preview: <span className="pv-plain bd-steel" /> },
  { v: 'stone', name: 'Matte stone', tip: 'Soft mineral patches with tiny flecks.', preview: <span className="pv-plain bd-stone" /> },
];

const REPLY_HINT: Record<PrefValue<'replyStyle'>, string> = {
  stretch: 'Short answers. Click an underlined phrase to grow it in place.',
  summary: 'Full answers, with a TL;DR on top of long ones.',
};

// Open sessions whose reload waits for their reply or agents to end; the server refuses a reload while busy.
const restyle = new Set<string>();
const restyleSubs = new Set<() => void>();
let restyleRev = 0;
let unwatchRestyle: (() => void) | null = null;
// The server's reply notice names no session, so one reload goes out at a time and an id leaves only once confirmed.
let restyleAsking: string | null = null;
// Refused while they looked idle here (a handoff, say); retried once their state changes.
const restyleHeld = new Set<string>();
const RELOAD_REFUSED = /^(?:Session is busy|Agents are still running)/;

function flushRestyle() {
  const open = new Set(useStore.getState().roster.map((r) => r.id));
  let changed = false;
  for (const id of restyle) {
    if (!open.has(id)) {
      restyle.delete(id);
      restyleHeld.delete(id);
      if (restyleAsking === id) restyleAsking = null;
      changed = true;
    } else if (!restyleAsking && !restyleHeld.has(id) && !isBusy(id) && send({ type: 'reload', sessionId: id })) restyleAsking = id;
  }
  if (!restyle.size && unwatchRestyle) {
    unwatchRestyle();
    unwatchRestyle = null;
  }
  if (changed) {
    restyleRev++;
    for (const fn of restyleSubs) fn();
  }
}

function restyleReply(message: string) {
  const id = restyleAsking;
  if (!id || (message !== 'Session reloaded' && !RELOAD_REFUSED.test(message))) return;
  restyleAsking = null;
  if (message === 'Session reloaded') {
    restyle.delete(id);
    restyleRev++;
    for (const fn of restyleSubs) fn();
  } else restyleHeld.add(id);
  flushRestyle();
}

function watchRestyle() {
  const offRoster = useStore.subscribe((s, old) => {
    // A lost socket loses the reply too; the reload goes again after hello.
    if (!s.connected) restyleAsking = null;
    if (s.roster === old.roster) return;
    for (const id of restyleHeld) {
      const now = s.roster.find((r) => r.id === id);
      const was = old.roster.find((r) => r.id === id);
      if (now?.state !== was?.state || now?.background !== was?.background) restyleHeld.delete(id);
    }
    flushRestyle();
  });
  const offNotice = onNotice(restyleReply);
  return () => {
    offRoster();
    offNotice();
  };
}

// The prompt changes with it, so every open session reloads to pick it up: idle ones now, busy ones once they go idle.
function pickReplyStyle(v: PrefValue<'replyStyle'>) {
  setPref('replyStyle', v);
  for (const r of useStore.getState().roster) restyle.add(r.id);
  restyleHeld.clear();
  restyleRev++;
  unwatchRestyle ??= watchRestyle();
  flushRestyle();
  for (const fn of restyleSubs) fn();
}

const onRestyle = (fn: () => void) => {
  restyleSubs.add(fn);
  return () => void restyleSubs.delete(fn);
};

// True while the current session's new reply style waits for its reply to end.
function useRestylePending() {
  const current = useStore((s) => s.current);
  useSyncExternalStore(onRestyle, () => restyleRev);
  return !!current && restyle.has(current);
}

// One line per view engine, so they compare at a glance: whether the app or Chrome is here, and the OS.
function openTiles(sh: ShellInfo, engines: EngineInfo[], tray: boolean): OpenTile[] {
  const app = sh.kind === 'tauri';
  const mac = sh.os === 'mac';
  const keys = tr('Ctrl+Tab and {key}+1–9', { key: mac ? 'Cmd' : 'Ctrl' });
  const noChrome = 'Chrome or Chromium was not found, so it opens in your default browser.';
  const join = (...l: (string | false)[]) => l.filter((part): part is string => !!part).map((part) => tr(part)).join(' ');
  const desc: Record<OpenMode, string> = {
    desktop: !app ? 'Opens in the tarcsweb desktop app.' : join(
      'A window of its own, outside the browser.',
      !canCall() && tr(sh.chrome ? 'Voice calls need Chrome.' : 'Voice calls need a browser.'),
      mac && 'Its look follows the Safari version of your macOS.',
    ),
    'chrome-app': !sh.chrome ? noChrome : join(
      'A Chrome window with no tabs or address bar.',
      !app ? 'Closing it keeps tarcsweb running.' : tray && (mac ? 'Closing it keeps tarcsweb running in the menu bar.' : 'Closing it keeps tarcsweb running in the tray.'),
    ),
    'chrome-tab': join(sh.chrome ? tr('A tab in Chrome, which keeps {keys} for itself.', { keys }) : noChrome, 'Closing the tab does not stop tarcsweb.'),
    native: 'A window drawn by the Rust client, without a browser engine.',
  };
  return engines.map((e) => ({ v: e.mode, name: OPEN_MODE_LABEL[e.mode], desc: e.available ? desc[e.mode] : e.reason ?? desc[e.mode], off: !e.available }));
}

// Servers from before the native engine list only these.
const OLD_ENGINES: EngineInfo[] = [{ mode: 'desktop', available: true }, { mode: 'chrome-app', available: true }, { mode: 'chrome-tab', available: true }];

function GeneralPane({ s }: { s: SettingsView | null }) {
  const [st, save] = useSave();
  const [opening, setOpening] = useState<{ busy: boolean; note: string; error: string | null }>({ busy: false, note: '', error: null });
  const [tray, setTray] = useState(false);
  const timer = useRef(0);
  useEffect(() => {
    let live = true;
    void appInfo().then((i) => live && setTray(i?.tray === true));
    return () => {
      live = false;
      clearTimeout(timer.current);
    };
  }, []);
  const mode = s?.openMode;
  const here = hereEngine();
  // Saves, opens the engine now and lets the others close; desktop without the app waits for its next launch.
  const open = async (next: OpenMode) => {
    if (!s || st.saving || opening.busy) return;
    const prev = s.openMode;
    clearTimeout(timer.current);
    optimistic({ openMode: next });
    setOpening({ busy: true, note: '', error: null });
    const r = await switchEngine(next, herePath());
    if (r.error) optimistic({ openMode: prev });
    const note = r.error ? '' : r.later ? tr('Saved. It opens the next time you start the desktop app.') : tr('Opened in {engine}', { engine: tr(OPEN_MODE_LABEL[next]) });
    setOpening({ busy: false, note, error: r.error });
    if (note && !r.later) timer.current = window.setTimeout(() => setOpening((o) => ({ ...o, note: '' })), 1600);
  };
  const note = opening.note || (mode && mode === here ? tr('Already open here') : '');
  const pickLanguage = (patch: { language: ConfigLanguage } | { agentLanguage: ConfigLanguage }) => {
    optimistic(patch);
    void save(patch);
  };
  const LANGS: [ConfigLanguage, string][] = [['en', 'English'], ['pt-BR', 'Português (Brasil)']];
  return (
    <>
      <PaneHead side={<SaveNote st={st} />} />
      <Group title="Language">
        <Field label="Interface language" hint="Menus, buttons and settings in the tarcsweb window.">
          {(id) => s ? <Seg<ConfigLanguage> labelledBy={id} value={s.language} options={LANGS} onPick={(language) => pickLanguage({ language })} /> : <Sk w={250} h={34} />}
        </Field>
        <Field label="Agent language" hint="The language agents reply and write in. Applies to new sessions, or after Reload on a tab.">
          {(id) => s ? <Seg<ConfigLanguage> labelledBy={id} value={s.agentLanguage ?? s.language} options={LANGS} onPick={(agentLanguage) => pickLanguage({ agentLanguage })} /> : <Sk w={250} h={34} />}
        </Field>
      </Group>
      <Group title="This computer">
        <LinkRelayField />
        <Switch
          label="Keep the computer awake while agents work"
          hint="While a session or its agents are working, tarcsweb keeps the screen on and stops the computer from sleeping. Normal power settings return once everything is idle."
          on={s?.keepAwake ?? true} disabled={!s} busy={st.saving}
          onFlip={() => { const keepAwake = !(s?.keepAwake ?? true); optimistic({ keepAwake }); void save({ keepAwake }); }}
        />
        <LiteRow />
      </Group>
      <Group title="View engine">
        {(id) => (
          <>
            <div className="set-f wide">
              {s?.shell ? (
                <>
                  <OpenTiles labelledBy={id} value={mode} options={openTiles(s.shell, s.engines ?? OLD_ENGINES, tray)} disabled={st.saving || opening.busy} onPick={(v) => void open(v)} />
                  <div className="set-row set-mid">
                    <button type="button" className="set-btn" disabled={!mode || st.saving || opening.busy || mode === here} aria-busy={opening.busy} onClick={() => mode && void open(mode)}>
                      {opening.busy && <span className="g spin"></span>}
                      {tr(opening.busy ? 'Opening…' : 'Open now')}
                    </button>
                    <span className="set-note" role="status">{note}</span>
                  </div>
                </>
              ) : <Sk w="100%" h={196} />}
            </div>
            {s?.engines && (
              <Switch
                label="Ask which engine to use at startup"
                hint="The desktop app shows the engine chooser each time it starts, instead of opening the saved engine."
                on={s.askEngine ?? false} busy={st.saving}
                onFlip={() => { const askEngine = !s.askEngine; optimistic({ askEngine }); void save({ askEngine }); }}
              />
            )}
          </>
        )}
      </Group>
      {opening.error && <p className="set-err" role="alert" title={opening.error}>{plainOpenError(opening.error)}</p>}
      {st.error && <p className="set-err" role="alert">{st.error}</p>}
    </>
  );
}

// Lite is a mode of the whole app; the server owns it and broadcasts the profile to every window.
function LiteRow() {
  const lite = useLite();
  const s = useSetup((x) => x.settings);
  const [st, save] = useSave();
  return (
    <Switch
      label="Lite mode" line="Fewer animations, sounds and effects."
      hint={s?.perfForced ? 'Set by CW_PROFILE when the server started.' : 'Turns off extras so the app stays fast on slower machines. Applies to every window.'}
      on={lite} disabled={s?.perfForced} busy={st.saving} onFlip={() => { if (!st.saving) void save({ perf: lite ? 'standard' : 'lite' }); }}
    />
  );
}

// Stored in this browser; the server only hears the reply style, and owns Lite mode.
function AppearancePane({ tab }: { tab: SettingsTab }) {
  const mode = useThemeMode();
  const font = usePref('font');
  const msgFont = usePref('msgFont');
  const size = usePref('textScale');
  const backdrop = usePref('backdrop');
  const reply = usePref('replyStyle');
  const replyLater = useRestylePending();
  const ripple = useSavedPref('clickRipple');
  const cursor = usePref('cursor');
  const robot = usePref('robot');
  const lite = useLite();
  if (tab === 'text') return (
    <>
      <Group title="Fonts">
        <Field label="App">
          {(id) => <div className="set-sel"><MenuPick labelledBy={id} value={font} onPick={(v) => setPref('font', v)} options={FONTS} /></div>}
        </Field>
        <Field label="Messages" hint="Messages covers replies, your messages and the composer. Code stays monospace.">
          {(id) => <div className="set-sel"><MenuPick labelledBy={id} value={msgFont} onPick={(v) => setPref('msgFont', v)} options={MSG_FONTS} /></div>}
        </Field>
      </Group>
      <Group title="Reading">
        <Field label="Text size" line="Conversation, composer and reader." wide>
          {(id) => <Tiles labelledBy={id} value={size} onPick={(v) => setPref('textScale', v)} options={SIZES} />}
        </Field>
        <Field label="Replies" line={replyLater ? 'Applies after the current reply' : undefined}>
          {(id) => <Seg<PrefValue<'replyStyle'>> labelledBy={id} value={reply} options={[['stretch', 'Stretch'], ['summary', 'Summary']]} tips={REPLY_HINT} onPick={pickReplyStyle} />}
        </Field>
      </Group>
    </>
  );
  if (tab === 'details') return (
    <Group title="Details">
      <Switch
        label="Robot" line="Off shows the last steps instead." hint="Off shows a trail of the last steps instead. Robot sounds have their own switches."
        on={robot} onFlip={() => setPref('robot', !robot)}
      />
      <Switch
        label="Click ripple" line={lite ? 'Off in Lite' : 'A faint ring where you click.'}
        hint={lite ? undefined : 'A faint ring where you click. Buttons and links get a warmer one, and close buttons a ring that shrinks.'}
        on={ripple} disabled={lite} onFlip={() => setPref('clickRipple', !ripple)}
      />
      <Switch
        label="App cursor" line="Cursors in the app's colors." hint="Swaps the system cursors (arrow, link hand, text, drag, resize) for a set in the app's colors."
        on={cursor} onFlip={() => setPref('cursor', !cursor)}
      />
    </Group>
  );
  return (
    <>
      <Group title="Theme" list={false}>
        {(id) => <Tiles labelledBy={id} value={mode} onPick={setThemeMode} options={THEME_MODES.map(([v, name, tip]) => ({ v, name, tip, preview: THEME_PV[v] }))} />}
      </Group>
      <Group title="Background" list={false} hint={lite && mode !== 'carbon' ? 'Backgrounds stay still in Lite.' : undefined}>
        {(id) => <Tiles labelledBy={id} value={backdrop} onPick={(v) => setPref('backdrop', v)} options={mode === 'carbon' ? BACKDROPS.filter((b) => b.v !== 'grid') : BACKDROPS} />}
      </Group>
    </>
  );
}

function AccountPane() {
  const status = useSetup((x) => x.status);
  const checking = useSetup((x) => x.checking);
  const codex = useSetup((x) => x.codex);
  const opencode = useSetup((x) => x.opencode);
  const connected = useStore((x) => x.connected);
  // The first look starts Codex's app-server (and OpenCode's server); later opens use the status the server cached.
  useEffect(() => {
    if (connected && !useSetup.getState().codex) checkCodex();
    if (connected && !useSetup.getState().opencode) checkOpencode();
    if (connected) loadAccounts();
  }, [connected]);
  const accounts = useSetup((x) => x.accounts);
  return (
    <>
      <PaneHead id="account" />
      <section className="set-grp" aria-labelledby="set-acct-claude">
        <h3 id="set-acct-claude">Claude</h3>
        {accounts ? <ClaudeAccounts accounts={accounts} /> : <div className="set-card">
          {!status ? (
            <div className="set-skrow tall"><Sk w="46%" /><Sk w={64} h={24} /></div>
          ) : status.loggedIn ? <SignedIn status={status} /> : (
            <>
              <div className="set-acct">
                <span className="set-state">{tr('Not signed in')}</span>
                <button type="button" className="set-clear" onClick={checkAgain} disabled={checking} aria-busy={checking}>{tr(checking ? 'Checking…' : 'Check again')}</button>
              </div>
              <SignInFlow />
              {status.error && <p className="set-err" role="status">{tr("Couldn't check: {error}", { error: status.error })}</p>}
            </>
          )}
        </div>}
      </section>
      <section className="set-grp" aria-labelledby="set-acct-codex">
        <h3 id="set-acct-codex">Codex</h3>
        <div className="set-card">
          {codex ? <CodexAccount status={codex} /> : <div className="set-skrow tall"><Sk w="46%" /><Sk w={64} h={24} /></div>}
        </div>
      </section>
      <section className="set-grp" aria-labelledby="set-acct-opencode">
        <h3 id="set-acct-opencode">OpenCode</h3>
        <div className="set-card">
          {opencode ? <OpencodeAccount status={opencode} /> : <div className="set-skrow tall"><Sk w="46%" /><Sk w={64} h={24} /></div>}
        </div>
      </section>
    </>
  );
}

const voiceFace = (v: string): Face<string> => [v, v[0].toUpperCase() + v.slice(1)];
// A finished replay narration plays from the store without asking the server, so a voice change must drop it.
const dropReadyReplays = () => useStore.setState((s) => ({
  replayVoices: Object.fromEntries(Object.entries(s.replayVoices).filter(([, v]) => v.state !== 'ready')),
}));
// The saved voice stays listed even when the current list lacks it, so the button never shows another name.
const callVoiceOptions = (list: readonly string[], saved: string | null | undefined): Face<string>[] => [
  ['default', 'Codex default'], ...(saved && !list.includes(saved) ? [saved, ...list] : list).map(voiceFace),
];

// The saved Listen preference stays editable even when the renderer is unavailable.
function LanguagePane({ s }: { s: SettingsView | null }) {
  const [st, save] = useSave();
  const voice = useStore((x) => x.voiceOn);
  const voiceAvailable = useStore((x) => x.voiceAvailable);
  // The server refuses recaps in Lite; the saved switch stays as it was.
  const lite = useLite();
  const usable = useSetup((x) => x.voicePreviewUsable);
  const preview = useSetup((x) => x.voicePreview);
  const [trial, setTrial] = useState<{ id: string; voice: string } | null>(null);
  const sample = useRef<HTMLAudioElement | null>(null);
  const trialRef = useRef(trial);
  trialRef.current = trial;
  const stopPreview = () => {
    sample.current?.pause();
    sample.current = null;
    if (trialRef.current) send({ type: 'voice-preview-cancel', id: trialRef.current.id });
    trialRef.current = null;
    setTrial(null);
  };
  useEffect(() => () => {
    sample.current?.pause();
    if (trialRef.current) send({ type: 'voice-preview-cancel', id: trialRef.current.id });
  }, []);
  useEffect(() => { stopPreview(); }, [s?.language, usable, lite]);
  // Plays once per preview id; a re-run must not pause it, only stopPreview and unmount do.
  const started = useRef<string | null>(null);
  useEffect(() => {
    if (!trial || preview?.id !== trial.id || preview.state === 'preparing' || started.current === preview.id) return;
    started.current = preview.id;
    if (preview.state === 'failed') {
      useStore.setState({ notice: preview.error || tr('The voice preview failed'), noticeInfo: false });
      setTrial(null); return;
    }
    if (!preview.url) return;
    const a = new Audio(preview.url);
    sample.current = a;
    const done = () => { if (sample.current === a) { sample.current = null; setTrial(null); } };
    a.onended = done;
    a.onerror = () => { if (sample.current === a) useStore.setState({ notice: tr('The voice preview did not load'), noticeInfo: false }); done(); };
    void a.play().catch((err: unknown) => {
      if (sample.current !== a || (err as Error).name === 'AbortError') return;
      useStore.setState({ notice: tr('The voice preview could not play'), noticeInfo: false });
      done();
    });
  }, [preview, trial]);
  const previewButton = (voice: string) => {
    const active = trial?.voice === voice;
    const pending = active && (preview?.id !== trial.id || preview.state === 'preparing');
    const reason = lite ? 'Voice previews are off in Lite' : !usable ? 'Codex voice needs a supported browser and a signed-in Codex account' : undefined;
    return <button type="button" className="mi-play" disabled={!!reason} title={tr(reason ?? (active ? 'Stop preview' : 'Play preview'))} aria-label={tr(active ? 'Stop {voice} preview' : 'Play {voice} preview', { voice })} aria-pressed={active} aria-busy={pending} onClick={() => {
      stopPreview();
      if (active) return;
      closeTrack();
      void import('./voiceCapture.ts').then((m) => m.prepareVoiceCapture());
      const id = crypto.randomUUID();
      if (send({ type: 'voice-preview', id, voice: voice === 'default' ? null : voice })) setTrial({ id, voice });
    }}>{pending ? <span className="g spin" /> : active ? <StopGlyph /> : <PlayGlyph />}</button>;
  };
  const dictation = usePref('voiceInput');
  const dict = useDictation();
  const voices = useSetup((x) => x.callVoices) ?? CALL_VOICES;
  const pickCallVoice = (v: CallVoice | 'default') => {
    const callVoice = v === 'default' ? null : v;
    optimistic({ callVoice });
    void save({ callVoice });
  };
  return (
    <>
      <PaneHead side={<SaveNote st={st} />} />
      <Group title="Voice">
      <Field label="Voice call" hint="The voice Codex speaks in on a voice call. Applies to the next call.">
        {(id) => s
          // The list can boot the call's app-server, so it loads when the picker is reached, not when the pane opens.
          ? <div className="set-cvoice" onPointerEnter={loadCallVoices} onFocusCapture={loadCallVoices}><MenuPick<CallVoice | 'default'> labelledBy={id} value={s.callVoice ?? 'default'} options={callVoiceOptions(voices, s.callVoice)} onPick={pickCallVoice} extra={previewButton} onOpen={(open) => { if (!open) stopPreview(); }} /></div>
          : <Sk w={240} h={38} />}
      </Field>
      <Field label="Recap voice" hint="The voice used by Listen on replies and replays. Local voice is the default and fallback.">
        {(id) => s
          ? <Seg<'kokoro' | 'codex'> labelledBy={id} value={s.recapRenderer ?? 'kokoro'} options={[[ 'kokoro', 'Local' ], [ 'codex', 'Codex' ]]} onPick={(recapRenderer) => { optimistic({ recapRenderer }); void save({ recapRenderer }); dropReadyReplays(); }} />
          : <Sk w={240} h={36} />}
      </Field>
      {s?.recapRenderer === 'codex' && <Field label="Codex recap voice" hint="Uses your signed-in Codex account. Separate from the voice of calls.">
        {(id) => <div className="set-cvoice" onPointerEnter={loadCallVoices} onFocusCapture={loadCallVoices}><MenuPick<CallVoice | 'default'> labelledBy={id} value={s.recapVoice ?? 'default'} options={callVoiceOptions(voices, s.recapVoice)} onPick={(value) => {
          const recapVoice = value === 'default' ? null : value;
          optimistic({ recapVoice }); void save({ recapVoice }); dropReadyReplays();
        }} extra={previewButton} onOpen={(open) => { if (!open) stopPreview(); }} /></div>}
      </Field>}
      <div className="set-stack">
        <Switch
          label="Listen button on replies" hint={voice === null ? undefined : lite ? 'Off in Lite' : 'Reads a summary of the reply.'}
          on={voice === true} disabled={voice === null || lite} onFlip={() => voice !== null && !lite && setVoiceOn(!voice)}
        />
        {voiceAvailable === false && <p className="set-hint">{tr(s?.recapRenderer === 'codex' ? 'Codex voice is unavailable in this window or account. Local voice is used when installed.' : 'Local voice is not installed. Run ./install.sh again and answer yes to voice.')} {tr('Your Listen preference is saved.')}</p>}
      </div>
      <div className="set-stack">
        <Switch
          label="Voice input (hold Space)" hint="Hold Space in the message box and talk, or click the mic to start and again to stop. Transcribed by Claude Code's voice mode, in the language above. Saved in this browser."
          on={dictation} onFlip={() => setPref('voiceInput', !dictation)}
        />
        {dictation && dict.engine === 'unavailable' && dict.reason && <p className="set-hint">{dict.reason}.</p>}
      </div>
      </Group>
      {st.error && <p className="set-err" role="alert">{st.error}</p>}
    </>
  );
}

const BROWSER_OPTIONS: [BrowserDefault, string][] = [['background', 'Panel'], ['chrome', 'My Chrome'], ['ask', 'Ask##browser']];
const BROWSER_HINT: Record<BrowserDefault, string> = {
  ask: 'The first browser task asks',
  background: 'The Browser panel, with no window',
  chrome: 'Your Chrome, through Claude in Chrome',
};
const VISUAL_OPTIONS: [VisualBuild, string][] = [['here', 'Here'], ['background', 'Background agent'], ['ask', 'Ask##browser']];
const VISUAL_HINT: Record<VisualBuild, string> = {
  ask: 'Pictures, prototypes and replays ask first. Applies to every session at once.',
  here: 'Claude builds them in its own turn, so the chat waits. Applies to every session at once.',
  background: 'A subagent builds them and the chat stays free; they take a bit longer. Applies to every session at once.',
};

// Each mode's own line as its tooltip; Bypass carries what it means as a default.
const MODE_TIPS: Partial<Record<Mode, string>> = Object.fromEntries(PM.map(([m, , desc]) => [m, m === 'bypassPermissions' ? 'Every new session runs all tools without asking. Each tab can still switch to another mode.' : desc]));

// What "+" and a new folder open with; saved to the config file, so every window and browser shares it.
function NewSessionsPane({ s }: { s: SettingsView | null }) {
  const [st, save] = useSave();
  const [provider, setProvider] = useState<Provider>('claude');
  const claude = useSetup((s) => s.claudeModels);
  const codex = useSetup((s) => s.codexModels);
  const claudeError = useSetup((s) => s.claudeModelsError);
  const codexError = useSetup((s) => s.codexModelsError);
  const claudeReady = useSetup((s) => s.status?.loggedIn !== false);
  const codexReady = useSetup((s) => s.codex?.installed !== false && s.codex?.signedIn !== false);
  const opencode = useSetup((s) => s.opencodeModels);
  const opencodeError = useSetup((s) => s.opencodeModelsError);
  const opencodeReady = useSetup((s) => s.opencode?.installed !== false);
  const agentSpeed = useCodexAgentSpeed(provider !== 'opencode');
  useEffect(() => {
    if (provider === 'claude' && !claude && claudeReady) loadClaudeModels();
    if (provider === 'codex' && !codex && codexReady) loadCodexModels();
    if (provider === 'opencode' && !opencode && opencodeReady) loadOpencodeModels();
  }, [provider, claudeReady, codexReady, opencodeReady]);
  const d = s?.providerDefaults?.[provider] ?? (s?.defaults && providerOf(s.defaults.model) === provider ? s.defaults : undefined);
  const catalog = provider === 'claude' ? claudeItems(claude) : provider === 'codex' ? codexItems(codex) : opencodeItems(opencode);
  const current = catalog.find((m) => m.id === d?.model || claude?.some((c) => c.id === m.id && c.alias === d?.model));
  const efforts = current?.efforts ?? FALLBACK_EFFORTS[provider];
  const fastAvailable = codex?.find((m) => d?.model ? m.id === d.model || m.model === d.model : m.isDefault)?.serviceTiers?.some((t) => t.id === 'priority') === true;
  const pick = (patch: Partial<SessionSettings>) => {
    if (!d || st.saving) return;
    const next = { ...d, ...patch };
    const previous = s?.providerDefaults;
    const providerDefaults = previous ? { ...previous, [provider]: next } : undefined;
    const active = s?.defaults && providerOf(s.defaults.model) === provider;
    optimistic({ providerDefaults, ...(active ? { defaults: next } : {}) });
    void save({ providerDefaults: { [provider]: next }, ...(active ? { defaults: next } : {}) }).then((error) => {
      if (error) return optimistic({ providerDefaults: previous, ...(active ? { defaults: d } : {}) });
      if (providerOf(useStore.getState().defaults.model) === provider) {
        setDefaults(next);
        pref.set('newDefaults', next);
      }
    });
  };
  const pickBrowser = (browserDefault: BrowserDefault) => {
    if (!s || st.saving) return;
    const prev = s.browserDefault;
    optimistic({ browserDefault });
    void save({ browserDefault }).then((error) => error && optimistic({ browserDefault: prev }));
  };
  const pickVisual = (visualBuild: VisualBuild) => {
    if (!s || st.saving) return;
    const prev = s.visualBuild;
    optimistic({ visualBuild });
    void save({ visualBuild }).then((error) => error && optimistic({ visualBuild: prev }));
  };
  const models: [string, string][] = catalog.map((m) => [m.id, m.name]);
  if (provider === 'codex') models.unshift(['', 'Provider default']);
  if (d && !models.some(([id]) => id === d.model)) models.push([d.model, d.model === OPENCODE_DEFAULT ? 'Provider default' : d.model]);
  const modelsError = { claude: claudeError, codex: codexError, opencode: opencodeError }[provider];
  return (
    <>
      <PaneHead side={<SaveNote st={st} />} />
      <Group title="New sessions">
      <Field label="Provider">{(id) => <Seg<Provider> labelledBy={id} value={provider} options={[['claude', 'Claude'], ['codex', 'Codex'], ['opencode', 'OpenCode']]} onPick={setProvider} />}</Field>
      {s && !d ? <p className="set-err wide" role="alert">{tr('Restart tarcsweb to edit these here.')}</p> : (
        <>
          <Field label="Model" line={current?.desc}>
            {(id) => d ? <MenuPick<string> labelledBy={id} value={d.model} options={models} disabled={st.saving} onPick={(v) => {
              const m = catalog.find((m) => m.id === v);
              pick({ model: v, ...(m && !m.efforts.includes(d.effort) ? { effort: m.defaultEffort } : {}) });
            }} /> : <Sk w={320} h={36} />}
          </Field>
          <Field label="Permission mode" wide>
            {(id) => d ? <Seg<Mode> labelledBy={id} value={d.mode} options={PM.map(([m, n]): [Mode, string] => [m, n])} tips={MODE_TIPS} onPick={(v) => pick({ mode: v })} /> : <Sk w={320} h={36} />}
          </Field>
          {efforts.length > 0 && <Field label="Effort">
            {(id) => d ? <Seg<Effort> labelledBy={id} value={d.effort} options={efforts.map((e): [Effort, string] => [e, e])} tips={E} onPick={(v) => pick({ effort: v })} /> : <Sk w={280} h={36} />}
          </Field>}
          {provider === 'codex' && <Field label="Speed" hint={!fastAvailable && d?.speed === 'fast' ? 'Choose Standard. Fast is unavailable for this model.' : 'Fast increases usage. Applies to new Codex sessions.'}>
            {(id) => d ? <Seg labelledBy={id} value={d.speed ?? 'standard'} options={fastAvailable || d.speed === 'fast' ? [['standard', 'Standard'], ['fast', fastAvailable ? 'Fast' : 'Fast unavailable']] : [['standard', 'Standard']]} onPick={(speed) => { if (speed === 'standard' || fastAvailable) pick({ speed }); }} /> : <Sk w={180} h={36} />}
          </Field>}
          {provider !== 'opencode' && agentSpeed.installed && <Field label="Codex agents speed" hint={agentSpeed.hint}>
            {(id) => d ? <Seg labelledBy={id} value={d.codexAgentSpeed ?? 'standard'} options={AGENT_SPEEDS}
              disabledOption={agentSpeed.available ? undefined : 'fast'} onPick={(codexAgentSpeed) => pick({ codexAgentSpeed })} /> : <Sk w={180} h={36} />}
          </Field>}
        </>
      )}
      </Group>
      {modelsError && <p className="set-err" role="alert">{modelsError}</p>}
      <Group title="Agents">
      {(!s || s.browserDefault) && (
        <Field label="Browser for agents">
          {(id) => s?.browserDefault ? <Seg<BrowserDefault> labelledBy={id} value={s.browserDefault} options={BROWSER_OPTIONS} tips={BROWSER_HINT} onPick={pickBrowser} /> : <Sk w={360} h={34} />}
        </Field>
      )}
      {(!s || s.visualBuild) && (
        <Field label="Build visuals">
          {(id) => s?.visualBuild ? <Seg<VisualBuild> labelledBy={id} value={s.visualBuild} options={VISUAL_OPTIONS} tips={VISUAL_HINT} onPick={pickVisual} /> : <Sk w={400} h={34} />}
        </Field>
      )}
      </Group>
      {st.error && <p className="set-err" role="alert">{st.error}</p>}
    </>
  );
}

const HANDOFF_SIZES = [200_000, 350_000, 500_000, 750_000];
const tokens = (n: number) => (n >= 1_000_000 ? `${+(n / 1_000_000).toFixed(1)}M` : `${Math.round(n / 1000)}k`);

// A size set by hand in config.json shows as one more segment, so it stays picked.
function ClaimCheckersEditor({ rows, busy, onChange }: { rows: ClaimChecker[] | undefined; busy: boolean; onChange: (rows: ClaimChecker[]) => void }) {
  const connected = useStore((x) => x.connected);
  const claudeReady = useSetup((x) => x.status?.loggedIn === true);
  const codexStatus = useSetup((x) => x.codex);
  const codexChecking = useSetup((x) => x.codexChecking);
  const claude = useSetup((x) => x.claudeModels);
  const codex = useSetup((x) => x.codexModels);
  const claudeError = useSetup((x) => x.claudeModelsError);
  const codexError = useSetup((x) => x.codexModelsError);
  const codexReady = codexStatus?.signedIn === true;
  useEffect(() => {
    if (connected && !codexStatus && !codexChecking) checkCodex();
  }, [connected, codexStatus, codexChecking]);
  useEffect(() => {
    if (!connected) return;
    if (claudeReady && !claude && !claudeError) loadClaudeModels();
    if (codexReady && !codex && !codexError) loadCodexModels();
  }, [connected, claudeReady, codexReady, claude, codex, claudeError, codexError]);

  const catalog = {
    claude: claudeReady && claude ? claudeItems(claude) : [],
    codex: codexReady ? codexItems(codex) : [],
    opencode: [],
  };
  const providers: Face<Provider>[] = PROVIDERS.map((provider) => [
    provider, provider === 'opencode' ? tr('OpenCode · not supported yet')
      : (provider === 'claude' ? claudeReady : codexReady) ? tr(PROVIDER_LABEL[provider]) : tr('{provider} · signed out', { provider: tr(PROVIDER_LABEL[provider]) }),
  ]);
  const available = (provider: Provider, skip = -1) => catalog[provider].filter((m) =>
    !rows?.some((r, i) => i !== skip && r.provider === provider && r.model === m.id));
  const first = (provider: Provider, skip = -1) => {
    const models = available(provider, skip);
    return models.find((m) => m.id === CLAIMS_MODEL) ?? models[0];
  };
  const add = first('claude') ?? first('codex');
  return (
    <section className="set-card" aria-label={tr('Claim checkers')}>
      {rows?.map((row, i) => {
        const models: Face<string>[] = available(row.provider, i).map((m) => [m.id, m.name]);
        const missing = !models.some(([id]) => id === row.model);
        if (missing) models.unshift([row.model, row.model]);
        const replace = (next: ClaimChecker) => onChange(rows.map((r, j) => i === j ? next : r));
        return (
          <div key={claimAgent(row)} className="set-card">
            <Field label={tr('Checker {n} provider', { n: i + 1 })}>
              {(id) => <MenuPick labelledBy={id} value={row.provider} options={providers} disabled={busy}
                unavailable={PROVIDERS.filter((p) => !first(p, i))} onPick={(provider) => {
                  const model = first(provider, i);
                  if (model) replace({ provider, model: model.id });
                }} />}
            </Field>
            <Field label={tr('Checker {n} model', { n: i + 1 })}>
              {(id) => <MenuPick labelledBy={id} value={row.model} options={models} disabled={busy || models.length < 2}
                unavailable={missing ? [row.model] : undefined} onPick={(model) => replace({ ...row, model })} />}
            </Field>
            <div><button type="button" className="set-btn" aria-label={tr('Remove checker {n}', { n: i + 1 })} disabled={busy || rows.length <= 1}
              onClick={() => onChange(rows.filter((_, j) => i !== j))}>{tr('Remove')}</button></div>
          </div>
        );
      })}
      {rows && rows.length < CLAIM_CHECKERS_MAX && <div><button type="button" className="set-btn" disabled={busy || !add}
        onClick={() => add && onChange([...rows, { provider: add.provider, model: add.id }])}>{tr('Add checker')}</button></div>}
      {!rows && <Sk w={240} h={36} />}
      {claudeError && <p className="set-err" role="alert">{claudeError}</p>}
      {codexError && <p className="set-err" role="alert">{codexError}</p>}
    </section>
  );
}

function ContextPane({ s, tab }: { s: SettingsView | null; tab: SettingsTab }) {
  const [st, save] = useSave();
  const at = s?.handoffAt ?? null;
  const sizes = at !== null && !HANDOFF_SIZES.includes(at) ? [...HANDOFF_SIZES, at].sort((a, b) => a - b) : HANDOFF_SIZES;
  const pick = (v: string) => {
    const handoffAt = v === 'off' ? null : Number(v);
    optimistic({ handoffAt });
    void save({ handoffAt: handoffAt ?? false });
  };
  const hint = at === null
    ? "No handoff. Claude Code's own auto-compact runs when the context is nearly full."
    : tr('When a turn ends past {count} tokens, Claude writes a handoff note and the session compacts with it. Models with a smaller context window use their own auto-compact.', { count: tokens(at) });
  const notes = s?.youShouldKnow ?? true;
  const flipNotes = () => {
    if (st.saving) return;
    optimistic({ youShouldKnow: !notes });
    void save({ youShouldKnow: !notes });
  };
  const idle = s?.idleHandoff ?? true;
  const flipIdle = () => {
    if (st.saving) return;
    optimistic({ idleHandoff: !idle });
    void save({ idleHandoff: !idle });
  };
  const code = s?.codeMode ?? false;
  const flipCode = () => {
    if (st.saving) return;
    optimistic({ codeMode: !code });
    void save({ codeMode: !code }).then((error) => error && optimistic({ codeMode: code }));
  };
  const rewrites = s?.codeHookRewrites ?? true;
  const flipRewrites = () => {
    if (st.saving) return;
    optimistic({ codeHookRewrites: !rewrites });
    void save({ codeHookRewrites: !rewrites }).then((error) => error && optimistic({ codeHookRewrites: rewrites }));
  };
  const tutor = s?.tutor ?? true;
  const flipTutor = () => {
    if (st.saving) return;
    optimistic({ tutor: !tutor });
    void save({ tutor: !tutor }).then((error) => error && optimistic({ tutor }));
  };
  const claims = s?.claimAutoCheck ?? s?.claimCheck ?? false;
  const reasoning = s?.showReasoning ?? true;
  const flipReasoning = () => {
    if (st.saving) return;
    optimistic({ showReasoning: !reasoning });
    void save({ showReasoning: !reasoning }).then((error) => error && optimistic({ showReasoning: reasoning }));
  };
  const flipClaims = () => {
    if (st.saving) return;
    optimistic({ claimAutoCheck: !claims });
    void save({ claimAutoCheck: !claims }).then((error) => error && optimistic({ claimAutoCheck: claims }));
  };
  return (
    <>
      <PaneHead side={<SaveNote st={st} />} />
      {tab === 'context' ? <Group title="Context">
      <Field label="Handoff and compact at" hint={s ? hint : undefined}>
        {(id) => s
          ? <Seg<string> labelledBy={id} value={at === null ? 'off' : String(at)} options={[...sizes.map((n): [string, string] => [String(n), tokens(n)]), ['off', 'Off']]} onPick={pick} />
          : <Sk w={300} h={34} />}
      </Field>
        <Switch
          label="Hand off idle sessions"
          hint="Applies to Claude sessions over 200k tokens with a 1-hour prompt cache. The handoff runs shortly before the cache expires and uses some of your plan's usage."
          on={idle} disabled={!s} busy={st.saving} onFlip={flipIdle}
        />
        <Switch label="Clean up inactive session groups" hint="Remove group summaries after 30 days of inactivity. A notice appears after 23 days. Conversations and worktrees are kept." on={s?.groupAutoCleanup ?? true} disabled={!s} busy={st.saving} onFlip={() => { const groupAutoCleanup = !s?.groupAutoCleanup; optimistic({ groupAutoCleanup }); void save({ groupAutoCleanup }); }} />
        <Switch
          label="Code Mode"
          hint="Claude writes one JavaScript program that runs several shell, read and search calls in a single step, so fewer rounds re-read the conversation. Every call inside still goes through your hooks and permission rules. Grep and Glob are off in the main conversation; subagents keep them. In Bypass, Bash only starts background processes and read-only commands; in other modes, commands that need your approval run through Bash as usual. Applies to new sessions, or after Reload on a tab."
          on={code} disabled={!s} busy={st.saving} onFlip={flipCode}
        />
        {code && <Switch
          label="Let hooks swap commands in Code Mode"
          hint="Some hooks run a different command in place of the one Claude wrote, for example to shorten its output. Inside Code Mode programs that can change the output a program reads. Turn this off to run commands as written there; hooks can still block them, and Bash outside Code Mode is not affected."
          on={rewrites} disabled={!s} busy={st.saving} onFlip={flipRewrites}
        />}
      </Group> : <>
      <Group title="In the conversation">
        <Switch
          label="Show Claude's reasoning"
          hint="Show Claude’s reasoning summaries in the conversation. Claude starts or stops requesting summaries in new sessions or after Reload on a tab."
          on={reasoning} disabled={!s} busy={st.saving} onFlip={flipReasoning}
        />
        <Switch label="Tutor" on={tutor} disabled={!s} busy={st.saving} onFlip={flipTutor} />
        <Switch
          label="Side notes (You should know)"
          hint="A side agent reads the session and adds heads-up notes about things you or Claude might miss. It uses your plan's usage. Applies to new sessions, or after Reload on a tab."
          on={notes} disabled={!s} busy={st.saving} onFlip={flipNotes}
        />
        <Switch
          label="Suspicion alerts after each reply"
          hint="Flag Claude claims that appear unsupported. Confirm runs the checkers. Alerts are off in Lite."
          on={claims} disabled={!s} busy={st.saving} onFlip={flipClaims}
        />
      </Group>
      <Group title="Claim checkers" hint="Choose up to four models to check Claude replies." list={false}>
        <ClaimCheckersEditor rows={s?.claimCheckers} busy={st.saving} onChange={(claimCheckers) => {
          const previous = s?.claimCheckers;
          optimistic({ claimCheckers });
          void save({ claimCheckers }).then((error) => error && optimistic({ claimCheckers: previous }));
        }} />
      </Group>
      </>}
      {st.error && <p className="set-err" role="alert">{st.error}</p>}
    </>
  );
}

type Perm = NotificationPermission | 'unsupported';
const PERM_TEXT: Record<Perm, string> = {
  granted: 'Browser permission: allowed.',
  default: 'Browser permission: not asked yet. Turning this on asks for it.',
  denied: "Browser permission: blocked. Allow notifications for this site in the browser's site settings, then turn this on.",
  unsupported: 'This browser has no desktop notifications.',
};
// The desktop app asks the system, not a site permission.
const APP_PERM_TEXT: Record<Perm, string> = {
  ...PERM_TEXT,
  granted: 'System permission: allowed.',
  default: 'System permission: not asked yet. Turning this on asks for it.',
  denied: 'System permission: blocked. Allow notifications for tarcsweb in your system settings, then turn this on.',
  unsupported: 'System notifications are not available in this window.',
};
const readPerm = (): Perm => (typeof Notification === 'undefined' ? 'unsupported' : Notification.permission);

// On asks the browser for permission when it has not been given yet; off only stops the notices here.
function DesktopNotices() {
  const want = usePref('desktopNotify');
  const app = inTauri();
  // null while the desktop app is still asked, so no permission text flashes before the answer.
  const [perm, setPerm] = useState<Perm | null>(() => (!app ? readPerm() : notifyAllowed() ? 'granted' : null));
  const [asking, setAsking] = useState(false);
  // The permission can change in the browser's site settings while this is open.
  useEffect(() => {
    let st: PermissionStatus | null = null;
    let live = true;
    if (app) {
      void notifyPermission().then((p) => live && setPerm(p), () => live && setPerm('unsupported'));
      return () => {
        live = false;
      };
    }
    const sync = () => setPerm(readPerm());
    void navigator.permissions?.query({ name: 'notifications' }).then((s) => {
      // Settings may have closed before the query resolved.
      if (!live) return;
      st = s;
      s.addEventListener('change', sync);
    }, () => {});
    return () => {
      live = false;
      st?.removeEventListener('change', sync);
    };
  }, []);
  const on = want && perm === 'granted';
  const flip = async () => {
    if (on) return setPref('desktopNotify', false);
    if (perm !== 'granted') {
      setAsking(true);
      const p = await (app ? notifyPermission(true).catch((): Perm => 'unsupported') : Notification.requestPermission().catch(() => readPerm()));
      setAsking(false);
      setPerm(p);
      if (p !== 'granted') return;
    }
    setPref('desktopNotify', true);
  };
  return (
    <div className="set-stack">
      <Switch
        label="Desktop notifications" hint="While this window is in the background: a session finishes or needs you, an agent fails, or all of a session's agents end."
        on={on} busy={asking} disabled={asking || !perm || perm === 'unsupported' || perm === 'denied'} onFlip={() => void flip()}
      />
      <p className="set-hint" role="status">{perm ? tr((app ? APP_PERM_TEXT : PERM_TEXT)[perm]) : ' '}</p>
    </div>
  );
}

type WorkSound = PrefValue<'soundWork'>;
const PlayGlyph = () => <svg width="12" height="12" viewBox="0 0 14 14" aria-hidden="true"><path d="M4.5 3v8l6.5-4z" fill="currentColor" /></svg>;
const StopGlyph = () => <svg width="12" height="12" viewBox="0 0 14 14" aria-hidden="true"><path d="M4 4h6v6H4z" fill="currentColor" /></svg>;
type Soundscape = (typeof FOCUS_IDS)[number];
const SOUNDSCAPES: Record<Soundscape, string> = {
  'pad-drift': 'Drifting pad', 'lofi-keys': 'Lo-fi keys', 'robot-plinks': 'Robot plinks',
  'rain-tones': 'Rain and bells', 'hum-evolved': 'Steady hum', 'beta-pulse-120': 'Soft arpeggio', 'airport-loops': 'Piano loops', 'robot-workshop': 'Robot workshop',
};
const WORK_SOUNDS: Face<WorkSound>[] = [['off', 'Off'], ['random', 'Random'], ['classic', 'Classic hum'], ...FOCUS_IDS.map((v): Face<WorkSound> => [v, SOUNDSCAPES[v]])];
const isSoundscape = (v: string): v is Soundscape => v in SOUNDSCAPES;
const workHint = (v: WorkSound) =>
  v === 'off' ? 'Nothing plays while agents work.'
    : v === 'random' ? 'A different soundscape each time a long turn starts.'
      : v === 'classic' ? 'A short hum every few seconds during long turns.'
        : 'A quiet loop during long turns.';

// What a preview button plays: a sound from the menu, or the loop beside a volume slider.
type TrialKey = Soundscape | 'classic' | 'work' | 'voice';
// The work volume loop plays the chosen sound; Off and Random use the soundscape last heard here, else the first.
let lastHeard: Soundscape = FOCUS_IDS[0];

// One preview at a time for the whole pane; it stops on a second click, another preview, or when the pane closes.
function useTrial(work: WorkSound) {
  const [playing, setPlaying] = useState<TrialKey | null>(null);
  const [heard, setHeard] = useState(lastHeard);
  const live = useRef(false);
  const workId = work === 'classic' || isSoundscape(work) ? work : heard;
  const listen = (key: TrialKey | null) => {
    live.current = !!key;
    setPlaying(key);
    if (key && isSoundscape(key)) setHeard((lastHeard = key));
    const id = key === 'work' ? workId : key;
    void import('./soundEngine.ts').then((m) => m.preview(id, () => {
      live.current = false;
      setPlaying((p) => (p === key ? null : p));
    }, key === 'work' || key === 'voice'));
  };
  useEffect(() => () => {
    if (live.current) void import('./soundEngine.ts').then((m) => m.preview(null));
  }, []);
  return { playing, listen, workId };
}

// A volume slider with a play button that loops a sample, so a drag is heard as it happens.
function VolumeRow({ label, hint, pref: key, sample, on, onPlay }: { label: string; hint?: string; pref: 'soundWorkVolume' | 'soundVoiceVolume'; sample: string; on: boolean; onPlay: () => void }) {
  const v = useSavedPref(key);
  return (
    <Field label={label} hint={hint}>
      {(id) => (
        <div className="set-vol">
          <input
            type="range" min={0} max={100} step={1} value={v} aria-labelledby={id} aria-valuetext={`${v}%`} style={{ '--v': v / 100 } as CSSProperties}
            onChange={(e) => setPref(key, Number(e.currentTarget.value))}
          />
          <output aria-hidden="true">{v}%</output>
          <button type="button" className="mi-play" aria-pressed={on} aria-label={tr(on ? 'Stop {sample}' : 'Play {sample}', { sample: tr(sample) })} title={tr(on ? 'Stop' : 'Listen')} onClick={onPlay}>
            {on ? <StopGlyph /> : <PlayGlyph />}
          </button>
        </div>
      )}
    </Field>
  );
}

function WorkSoundPick({ lite, playing, listen }: { lite: boolean; playing: TrialKey | null; listen: (key: TrialKey | null) => void }) {
  const work = useSavedPref('soundWork');
  const live = playing !== null && playing !== 'work' && playing !== 'voice';
  // A play button on each sound in the menu, so a pick is heard before it is made.
  const trial = (v: WorkSound) => {
    if (lite || (v !== 'classic' && !isSoundscape(v))) return null;
    const on = playing === v;
    const name = WORK_SOUNDS.find((o) => o[0] === v)![1];
    return (
      <button
        type="button" className="mi-play" tabIndex={-1} aria-pressed={on} aria-label={tr(on ? 'Stop {sample}' : 'Play {sample}', { sample: tr(name) })} title={tr(on ? 'Stop' : 'Listen')}
        onClick={() => listen(on ? null : v)}
      >
        {on ? <StopGlyph /> : <PlayGlyph />}
      </button>
    );
  };
  const pick = (v: WorkSound) => {
    if (playing) listen(null);
    setPref('soundWork', v);
  };
  return (
    <Field label="While agents work" hint={lite ? 'Off in Lite' : workHint(work)}>
      {(id) => (
        <div className="set-work">
          <MenuPick labelledBy={id} value={work} options={WORK_SOUNDS} disabled={lite} onPick={pick} extra={trial} onOpen={(on) => !on && live && listen(null)} />
          {!lite && isSoundscape(work) && (
            <button type="button" className="set-clear" aria-pressed={playing === work} onClick={() => listen(playing === work ? null : work)}>
              {tr(playing === work ? 'Stop' : 'Preview')}
            </button>
          )}
        </div>
      )}
    </Field>
  );
}

// On makes a random topic on the server and applies at once; the topic is shown here only.
function NotificationsPane({ s, tab }: { s: SettingsView | null; tab: SettingsTab }) {
  const [st, save] = useSave();
  const [want, setWant] = useState<boolean | null>(null);
  const on = want ?? !!s?.ntfy;
  const flip = async () => {
    if (st.saving) return;
    setWant(!on);
    await save({ ntfy: !on });
    setWant(null);
  };
  const ntfy = s?.ntfy;
  const work = useSavedPref('soundWork');
  const voice = useSavedPref('soundVoice');
  const fx = useSavedPref('soundFx');
  const lite = useLite();
  const { playing, listen, workId } = useTrial(work);
  const toggle = (key: TrialKey) => listen(playing === key ? null : key);
  return (
    <>
      <PaneHead side={<SaveNote st={st} />} />
      {tab === 'sounds' ? <>
      <Group title="Work sound">
      <WorkSoundPick lite={lite} playing={playing} listen={listen} />
      {!lite && (
        <VolumeRow
          label="Work sound volume" pref="soundWorkVolume" sample={WORK_SOUNDS.find((o) => o[0] === workId)![1]}
          on={playing === 'work'} onPlay={() => toggle('work')}
        />
      )}
      </Group>
      <Group title="Robot">
        <Switch
          label="Robot voice" hint={lite ? 'Off in Lite' : 'A short spoken line when work finishes or needs you.'}
          on={voice} disabled={lite} onFlip={() => setPref('soundVoice', !voice)}
        />
        {!lite && (
          <VolumeRow
            label="Voice volume" hint="Also sets voice recaps and sound effects." pref="soundVoiceVolume" sample="robot voice"
            on={playing === 'voice'} onPlay={() => toggle('voice')}
          />
        )}
        <Switch
          label="Other sound effects" hint={lite ? 'Off in Lite' : 'Message sent, the needs-you chime, and clicks on the robot.'}
          on={fx} disabled={lite} onFlip={() => setPref('soundFx', !fx)}
        />
      </Group>
      </> : <Group title="Alerts">
      <DesktopNotices />
      <div className="set-stack">
        {s ? (
          <>
            <Switch label="Push to my phone" hint="When a session waits for you, or a long turn ends." on={on} busy={st.saving} onFlip={flip} />
            {ntfy && on && (
              <div className="set-ntfy">
                <p className="set-hint">{tr('Install the ntfy app on your phone and subscribe to this topic:')}</p>
                <div className="set-topic">
                  <code className="mono">{ntfy.topic}</code>
                  <CopyBtn text={ntfy.topic} what="topic" />
                </div>
                <a className="si-link" href={`${ntfy.server}/${ntfy.topic}`} target="_blank" rel="noreferrer">{tr('Open on your phone')}<ExternalIcon /></a>
              </div>
            )}
          </>
        ) : <div className="set-skrow"><Sk w="52%" /><Sk w={34} h={20} /></div>}
      </div>
      </Group>}
      {st.error && <p className="set-err" role="alert">{st.error}</p>}
    </>
  );
}

function ago(at: number) {
  const m = Math.round((Date.now() - at) / 60_000);
  return m < 1 ? 'just now' : m < 60 ? `${m} min ago` : m < 1440 ? `${Math.round(m / 60)} h ago` : `${Math.round(m / 1440)} days ago`;
}

// Releases only: the version line with Check now, then whatever the latest release asks for.
function UpdatesPane() {
  const s = useUpdate((x) => x.status);
  const home = useStore((x) => x.home);
  const busy = useBusySessions();
  if (!s) {
    return (
      <>
        <div className="set-card"><div className="set-skrow tall"><Sk w="44%" /><Sk w={84} h={24} /></div></div>
      </>
    );
  }
  const active = isActive(s.run) ? s.run : null;
  const failed = failedRun(s);
  const done = doneRun(s);
  const latest = s.latest;
  const line = s.checking ? 'Checking for updates…'
    : s.checkError ?? (s.available && latest ? `${latest.tag} is available` : s.checkedAt ? `Up to date · checked ${ago(s.checkedAt)}` : 'Not checked yet');
  return (
    <>
      <PaneHead side={<a className="si-link" href={`https://github.com/${s.repo}/releases`} target="_blank" rel="noreferrer">{tr('Releases')}<ExternalIcon /></a>} />
      <div className="set-card">
        <div className="upd-ver">
          <div className="set-l">
            <span>tarcsweb <span className="mono">v{s.current}</span></span>
            <small role="status">{line}</small>
          </div>
          <button type="button" className="set-clear" onClick={checkUpdates} disabled={s.checking || !!active} aria-busy={s.checking}>
            {s.checking ? 'Checking…' : 'Check now'}
          </button>
        </div>
      </div>
      {active ? (
        <div className="set-card" role="status" aria-busy="true">
          <span className="upd-title">Updating to {active.tag}</span>
          <UpdateSteps step={active.step} />
          <p className="set-hint">This page reconnects by itself after the restart.</p>
        </div>
      ) : done ? (
        <div className="set-card">
          <span className="upd-title">Updated to {done.tag}</span>
          <a className="si-link upd-notes" href={notesUrl(s, done.tag)} target="_blank" rel="noreferrer">What's new<ExternalIcon /></a>
        </div>
      ) : s.available && latest ? (
        <div className="set-card">
          <span className="upd-title">{latest.tag} is available</span>
          {s.canUpdate ? (
            <>
              <div className="upd-row">
                <button type="button" className="set-btn" onClick={() => startUpdate(latest.tag)}>{failed ? 'Try again' : `Update to ${latest.tag}`}</button>
                <a className="si-link upd-notes" href={latest.url} target="_blank" rel="noreferrer">What's new<ExternalIcon /></a>
              </div>
              {failed && <p className="set-err" role="alert">The last try failed: {failed.message || 'it stopped early.'} You're still on v{s.current}.</p>}
              <p className="set-hint">
                {busy ? `${busyText(busy)} ` : ''}It downloads, installs and test-starts the release, then restarts the app. If a step fails, you stay on v{s.current}.
                {failed && <> Details are in <span className="mono">{tilde(s.log, home)}</span>.</>}
              </p>
            </>
          ) : (
            <>
              <a className="si-link upd-notes" href={latest.url} target="_blank" rel="noreferrer">What's new<ExternalIcon /></a>
              <p className="set-hint">{s.why}</p>
            </>
          )}
        </div>
      ) : !s.canUpdate && s.why ? <p className="set-hint">{s.why}</p> : null}
    </>
  );
}

// The switch shows the exact change to Claude Code's settings.json first; nothing is written until Apply.
function TerminalPane() {
  const hooks = useTerminal((x) => x.hooks);
  const home = useStore((x) => x.home);
  const preview = useTerminal((x) => x.preview);
  // The state the switch is asking for while its change waits for Apply.
  const [want, setWant] = useState<boolean | null>(null);
  const [st, setSt] = useState<{ saving: boolean; error: string | null; backup: string | null }>({ saving: false, error: null, backup: null });
  useEffect(() => {
    loadHooks();
    return dropPreview;
  }, []);
  const on = hooks?.installed ?? false;
  const shown = want !== null && preview?.on === want ? preview : null;
  const flip = () => {
    if (st.saving || want !== null) return;
    setSt({ saving: false, error: null, backup: null });
    if (previewHooks(!on)) setWant(!on);
    else setSt({ saving: false, error: tr('Not connected to the server'), backup: null });
  };
  const cancel = () => {
    setWant(null);
    dropPreview();
  };
  const apply = async () => {
    if (!shown || want === null) return;
    setSt({ saving: true, error: null, backup: null });
    const r = await setHooks(want, shown.base);
    setSt({ saving: false, ...r });
    if (!r.error) cancel();
  };
  return (
    <Group title="Terminal sessions" list={false} hint={hooks ? tr('Hooks live in {path}', { path: tilde(hooks.path, home) }) : undefined}>
      <div className="set-card">
        {hooks ? (
          <Switch
            label="Connect terminal sessions" on={want ?? on} busy={st.saving || (want !== null && !shown)} disabled={!!hooks.error || st.saving}
            hint="Adds hooks to Claude Code's settings.json. An ask waits up to 2 minutes for you here; then the terminal asks as usual."
            onFlip={flip}
          />
        ) : <div className="set-skrow"><Sk w="52%" /><Sk w={34} h={20} /></div>}
        {hooks?.partial && want === null && <p className="set-hint">{tr('Some of the hooks are missing. Turn this off and on again to restore them.')}</p>}
        {hooks?.error && <p className="set-err" role="alert">{hooks.error}</p>}
        {shown && (
          <div className="tm-confirm" role="group" aria-label={tr('Review the change')}>
            {shown.error ? <p className="set-err" role="alert">{shown.error}</p> : shown.diff ? (
              <>
                <p className="set-hint">{trx(want ? 'This adds these lines in {path}. A backup is saved next to it first.' : 'This removes these lines in {path}. A backup is saved next to it first.', { path: <span className="mono">{shown.diff.path}</span> })}</p>
                <div className="frame dframe tm-diff">
                  <div className="fh">
                    <span className="mono add">+{shown.diff.add}</span>
                    <span className="mono rm">−{shown.diff.rm}</span>
                  </div>
                  <div className="diff mono">
                    {shown.diff.lines.map(([k, t], i) => (
                      <div key={i} className={k === '-' ? 'm' : k === '+' ? 'p' : 'c'}>{k === ' ' ? '  ' : `${k} `}{t}</div>
                    ))}
                    {shown.diff.more > 0 && <div className="c">{'  … '}{tr(shown.diff.more === 1 ? '{n} more lines##singular' : '{n} more lines', { n: shown.diff.more })}</div>}
                  </div>
                </div>
              </>
            ) : <p className="set-hint">{tr('settings.json already matches. Nothing to write.')}</p>}
            <div className="set-row">
              {!shown.error && (
                <button type="button" className="set-btn" disabled={st.saving} aria-busy={st.saving} onClick={() => void apply()}>
                  {tr(shown.diff ? (want ? 'Add hooks' : 'Remove hooks') : 'Done')}
                </button>
              )}
              <button type="button" className="set-clear" disabled={st.saving} onClick={cancel}>{tr('Cancel')}</button>
            </div>
          </div>
        )}
        {st.backup && <p className="set-hint">{trx('Backup saved: {path}', { path: <span className="mono">{st.backup}</span> })}</p>}
      </div>
      {st.error && <p className="set-err" role="alert">{st.error}</p>}
    </Group>
  );
}

// The switch first lists the exact files and registry keys it touches; nothing is written until Apply.
function FolderMenuPane() {
  const menu = useFolderMenu((x) => x.menu);
  const home = useStore((x) => x.home);
  // The state the switch is asking for while its change waits for Apply.
  const [want, setWant] = useState<boolean | null>(null);
  const [st, setSt] = useState<{ saving: boolean; error: string | null }>({ saving: false, error: null });
  useEffect(() => {
    loadFolderMenu();
  }, []);
  const on = menu?.installed ?? false;
  const flip = () => {
    if (st.saving || want !== null) return;
    setSt({ saving: false, error: null });
    setWant(!on);
  };
  const apply = async () => {
    if (want === null) return;
    setSt({ saving: true, error: null });
    const error = await setFolderMenu(want);
    setSt({ saving: false, error });
    if (!error) setWant(null);
  };
  return (
    <Group title="Folder menu" list={false} hint="Needs tarcsweb running when you click">
      <div className="set-card">
        {menu ? (
          <Switch
            label="Add to the folder menu" on={want ?? on} busy={st.saving} disabled={!menu.platform || !!menu.error || st.saving}
            hint={menu.platform
              ? tr('Adds “New tarcsweb session here” and “Continue last tarcsweb session here” to {where}.', { where: tr(menu.where) })
              : 'Not available on this desktop. It works in Dolphin, GNOME Files, Windows Explorer (with tarcsweb in WSL) and Finder.'}
            onFlip={flip}
          />
        ) : <div className="set-skrow"><Sk w="52%" /><Sk w={34} h={20} /></div>}
        {menu?.note && <p className="set-hint">{menu.note}</p>}
        {menu?.partial && want === null && <p className="set-hint">{tr('Some items are missing or out of date. Turn this off and on again to restore them.')}</p>}
        {menu?.error && <p className="set-err" role="alert">{menu.error}</p>}
        {want !== null && menu && (
          <div className="tm-confirm" role="group" aria-label={tr('Review the change')}>
            <p className="set-hint">{tr(want ? 'This creates:' : 'This removes, where tarcsweb made them:')}</p>
            <div className="frame dframe tm-diff">
              <div className="diff mono">
                {menu.entries.map((e) => <div key={e} className={want ? 'p' : 'm'}>{want ? '+ ' : '− '}{tilde(e, home)}</div>)}
              </div>
            </div>
            <div className="set-row">
              <button type="button" className="set-btn" disabled={st.saving} aria-busy={st.saving} onClick={() => void apply()}>
                {tr(want ? 'Add items' : 'Remove items')}
              </button>
              <button type="button" className="set-clear" disabled={st.saving} onClick={() => setWant(null)}>{tr('Cancel')}</button>
            </div>
          </div>
        )}
      </div>
      {st.error && <p className="set-err" role="alert">{st.error}</p>}
    </Group>
  );
}

function TourGroup({ label, list }: { label: string; list: Chapter[] }) {
  if (!list.length) return null;
  return (
    <Group title={label} list={false}>
      <div className="set-card tour-list">
        {list.map((c, i) => (
          <button key={c.id} type="button" className="tour-row" onClick={() => playTour(list, i)}>
            <span className="tour-ri"><TourIcon /></span>
            <span className="tour-rt"><b>{tr(c.title)}</b><span>{tr(c.blurb)}</span></span>
          </button>
        ))}
      </div>
    </Group>
  );
}

function TourPane() {
  return (
    <>
      <PaneHead side={<button type="button" className="set-btn" onClick={() => playTour()}>{tr('Start tour')}</button>} />
      <TourGroup label="The essentials" list={ESSENTIALS} />
      <TourGroup label="More" list={READY.filter((c) => !c.essential)} />
    </>
  );
}

// Lays the dialog (centered at rect `to`) over rect `at` with one uniform scale, so its corners never stretch; `t` < 1 stops partway.
function over(to: DOMRect, at: DOMRect, t = 1) {
  const k = Math.max(at.width / to.width, at.height / to.height, 0.03);
  const dx = at.left + at.width / 2 - (to.left + to.width / 2);
  const dy = at.top + at.height / 2 - (to.top + to.height / 2);
  return `translate(${dx * t}px,${dy * t}px) scale(${1 + (k - 1) * t})`;
}
const liveRect = (el: Element | null) => {
  const r = el?.isConnected ? el.getBoundingClientRect() : null;
  return r && r.width ? r : null;
};

const OUT = 'cubic-bezier(.23,1,.32,1)';

// Grows out of the gear like the focus view and the Work sheet, and springs back into it.
// It starts halfway out with its content drawn and a fast ease-out, so the first frame already reads as the dialog.
function openFx(d: HTMLElement, origin: Element | null): Animation[] {
  const fade = (ms: number) => d.parentElement!.animate([{ opacity: 0 }, { opacity: 1 }], { duration: ms, easing: OUT, pseudoElement: '::before' });
  if (reduceMotion()) return [d.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 120, easing: 'ease' }), fade(120)];
  const at = liveRect(origin);
  const to = d.getBoundingClientRect();
  const from = at ? over(to, at, 0.5) : 'translateY(6px) scale(.97)';
  return [d.animate([{ transform: from, opacity: 0.6 }, { opacity: 1, offset: 0.35 }, { transform: 'none', opacity: 1 }], { duration: 240, easing: OUT }), fade(180)];
}

function closeFx(d: HTMLElement, origin: Element | null, running: Animation[]): Promise<unknown> {
  const wrap = d.firstElementChild!;
  // Start from wherever the opening is now, so an early Esc reverses smoothly.
  const cs = getComputedStyle(d);
  const now = { transform: cs.transform, opacity: cs.opacity };
  const layer = d.parentElement!;
  const bd = getComputedStyle(layer, '::before').opacity;
  const inner = getComputedStyle(wrap).opacity;
  for (const a of running) a.cancel();
  const at = liveRect(origin);
  const o: KeyframeAnimationOptions = { duration: SPRING.ms, easing: SPRING.easing, fill: 'forwards' };
  if (reduceMotion() || !at) {
    const q = { duration: 120, easing: 'ease', fill: 'forwards' } as const;
    layer.animate([{ opacity: bd }, { opacity: 0 }], { ...q, pseudoElement: '::before' });
    return d.animate([{ opacity: now.opacity }, { opacity: 0 }], q).finished;
  }
  const to = d.getBoundingClientRect();
  wrap.animate([{ opacity: inner }, { opacity: 0 }], { duration: 90, easing: FOSI, fill: 'forwards' });
  layer.animate([{ opacity: bd }, { opacity: 0 }], { ...o, pseudoElement: '::before' });
  return d.animate([{ transform: now.transform, opacity: 1 }, { opacity: 1, offset: 0.7 }, { transform: over(to, at), opacity: 0 }], o).finished;
}

export default function Settings({ origin, onClose }: { origin: RefObject<HTMLElement | null>; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const tabsRef = useRef<HTMLDivElement>(null);
  const settings = useSetup((x) => x.settings);
  const status = useSetup((x) => x.status);
  const home = useStore((x) => x.home);
  // A Ctrl+K pick names the pane, its tab and the field to land on.
  const [landing, setLanding] = useState(() => takeSettingsTarget());
  const [pane, setPaneState] = useState<PaneId>(() => (landing ? lastPane = landing.pane : accountWanted() ? lastPane = 'account' : lastPane));
  const [tabs, setTabs] = useState<Partial<Record<PaneId, SettingsTab>>>(() => {
    if (landing?.tab) lastTab[landing.pane] = landing.tab;
    return { ...lastTab };
  });
  const paneTabs = PANE_TABS[pane];
  const tab = tabs[pane] ?? paneTabs[0]?.id ?? 'system';
  // The header's trailing slot, filled by the open tab through PaneHead.
  const [side, setSide] = useState<HTMLElement | null>(null);
  // The pane slides in only on a switch; on open it arrives with the dialog.
  const [switched, setSwitched] = useState(false);
  const anims = useRef<Animation[]>([]);
  const closing = useRef(false);
  const downOnBackdrop = useRef(false);
  const setPane = (p: PaneId) => {
    lastPane = p;
    setPaneState(p);
    setSwitched(true);
  };
  const setTab = (p: PaneId, t: SettingsTab) => {
    lastTab[p] = t;
    setTabs((m) => ({ ...m, [p]: t }));
    setSwitched(true);
  };
  useEffect(() => onSettingsTarget(() => {
    const t = takeSettingsTarget();
    if (!t) return;
    setLanding(t);
    setPane(t.pane);
    if (t.tab) setTab(t.pane, t.tab);
  }), []);
  // Scrolls the picked field into view and marks it briefly; it waits a frame for the pane, whose data may still be loading.
  useEffect(() => {
    const field = landing?.field;
    if (!field) return;
    let tries = 0;
    let raf = 0;
    const find = () => {
      const el = ref.current?.querySelector<HTMLElement>(`[data-field="${CSS.escape(field)}"]`);
      if (!el) {
        if (++tries < 30) raf = requestAnimationFrame(find);
        return;
      }
      el.scrollIntoView({ block: 'center', behavior: reduceMotion() ? 'auto' : 'smooth' });
      el.classList.remove('set-hit');
      void el.offsetWidth;
      el.classList.add('set-hit');
      el.querySelector<HTMLElement>('button:not(:disabled),input,[tabindex="0"]')?.focus({ preventScroll: true });
    };
    raf = requestAnimationFrame(find);
    return () => cancelAnimationFrame(raf);
  }, [landing, pane, tab]);

  const requestClose = () => {
    const d = ref.current!;
    if (closing.current) return;
    closing.current = true;
    const done = () => {
      if (d.parentElement!.contains(document.activeElement)) origin.current?.focus({ preventScroll: true });
      onClose();
    };
    closeFx(d, origin.current, anims.current).then(done, done);
  };

  // Layout effect: the dialog opens before the first paint instead of one frame after it.
  useLayoutEffect(() => {
    const d = ref.current!;
    // A top-layer popover, not showModal: a modal makes the page behind inert, which restyles the whole document first (~50 ms at 1x).
    d.parentElement!.showPopover();
    anims.current = openFx(d, origin.current);
    d.querySelector<HTMLElement>('.set-tab[aria-selected="true"]')?.focus({ preventScroll: true });
    loadSettings();
  }, []);

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    // Keeps the app's global keys (Esc stops a turn) away from the dialog.
    e.stopPropagation();
    if (e.key === 'Escape' && !e.nativeEvent.isComposing) {
      e.preventDefault();
      requestClose();
    } else if (e.key === 'Tab') trapTab(e);
  };

  const onTabKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const step = e.key === 'ArrowDown' || e.key === 'ArrowRight' ? 1 : e.key === 'ArrowUp' || e.key === 'ArrowLeft' ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const i = PANES.findIndex((p) => p.id === pane);
    const next = PANES[(i + step + PANES.length) % PANES.length].id;
    setPane(next);
    tabsRef.current!.querySelector<HTMLElement>(`#set-tab-${next}`)?.focus();
  };

  const onPaneTabKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const step = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
    const i = paneTabs.findIndex((t) => t.id === tab);
    const j = e.key === 'Home' ? 0 : e.key === 'End' ? paneTabs.length - 1 : step ? (i + step + paneTabs.length) % paneTabs.length : -1;
    if (j < 0) return;
    e.preventDefault();
    setTab(pane, paneTabs[j].id);
    e.currentTarget.querySelector<HTMLElement>(`#set-ptab-${paneTabs[j].id}`)?.focus();
  };

  // Where the pane's choices live, as the title's tooltip instead of a footer line.
  const where = pane === 'appearance' ? tr('Saved in this browser only')
    : pane === 'updates' ? undefined
    : pane === 'tour' ? tr('Arrow keys move between clips')
    : pane === 'account' ? (status ? tr('Shared with the claude CLI') + (status.cli?.version ? ` · claude ${status.cli.version}` : '') : undefined)
    : pane === 'general' && tab === 'integrations' ? undefined
    : settings ? tr('Saved to {path}', { path: tilde(settings.path, home) }) : undefined;
  const label = PANES.find((p) => p.id === pane)!.label;

  return (
    // A popover's ::backdrop lets clicks through, so this layer is the backdrop and its ::before the scrim.
    <div
      className="set-layer" popover="manual" onKeyDown={onKeyDown}
      onPointerDown={(e) => {
        downOnBackdrop.current = e.target === e.currentTarget;
        // Keeps focus inside, so keys pressed while it closes stay away from the page.
        if (downOnBackdrop.current) e.preventDefault();
      }}
      onClick={(e) => e.target === e.currentTarget && downOnBackdrop.current && requestClose()}
    >
      {/* A click on plain text focuses the dialog, so keys never fall through to the page's global handlers. */}
      <div className="set" ref={ref} role="dialog" aria-modal="true" aria-labelledby="set-title" tabIndex={-1}>
        <div className="set-wrap">
          <nav className="set-nav" aria-label={tr('Settings sections')}>
            <h1 id="set-title" className="sr">{tr('Settings')}</h1>
            <div className="set-tabs" role="tablist" aria-orientation="vertical" ref={tabsRef} onKeyDown={onTabKey}>
              <span className="hl" aria-hidden="true"></span>
              {PANES.map(({ id, label, Icon }) => (
                <button
                  key={id} id={`set-tab-${id}`} type="button" role="tab" className="set-tab" aria-selected={id === pane} aria-controls="set-pane"
                  tabIndex={id === pane ? 0 : -1} onClick={() => setPane(id)}
                >
                  <Icon /><span>{tr(label)}</span>
                </button>
              ))}
            </div>
            <div className="set-railfoot">
              <button type="button" className="set-tab set-quit" onClick={askQuit}><PowerIcon /><span>{tr('Quit tarcsweb…')}</span></button>
            </div>
          </nav>
          <div className="set-main">
            <header className="set-head">
              <div className="set-ph">
                <h2 data-tip={where} tabIndex={where ? 0 : undefined}>{tr(label)}</h2>
                <div className="set-side" ref={setSide}></div>
              </div>
              {paneTabs.length > 0 && (
                <div className="set-ptabs" role="tablist" aria-label={tr(label)} onKeyDown={onPaneTabKey}>
                  {paneTabs.map((t) => (
                    <button
                      key={t.id} id={`set-ptab-${t.id}`} type="button" role="tab" aria-selected={t.id === tab} aria-controls="set-pane"
                      tabIndex={t.id === tab ? 0 : -1} onClick={() => t.id !== tab && setTab(pane, t.id)}
                    >{tr(t.label)}</button>
                  ))}
                </div>
              )}
            </header>
            <div className={switched ? 'set-pane in' : 'set-pane'} id="set-pane" role="tabpanel" aria-labelledby={paneTabs.length ? `set-ptab-${tab}` : `set-tab-${pane}`} key={`${pane}:${tab}`}>
              <SideCtx value={side}>
              {pane === 'general' && (tab === 'integrations'
                ? <><TerminalPane /><FolderMenuPane /><Group title="Desktop app" list={false}><DesktopInstallSection /></Group><Group title="Content providers" list={false}><ContentProviders /></Group></>
                : <GeneralPane s={settings} />)}
              {pane === 'appearance' && <AppearancePane tab={tab} />}
              {pane === 'sessions' && (tab === 'new' ? <NewSessionsPane s={settings} /> : <ContextPane s={settings} tab={tab} />)}
              {pane === 'sound' && (tab === 'voice' ? <LanguagePane s={settings} /> : <NotificationsPane s={settings} tab={tab} />)}
              {pane === 'account' && <AccountPane />}
              {pane === 'updates' && <UpdatesPane />}
              {pane === 'tour' && <TourPane />}
              </SideCtx>
            </div>
          </div>
          <button type="button" className="set-x" aria-label={tr('Close')} title={tr('Close (esc)')} onClick={requestClose}><XIcon /></button>
        </div>
      </div>
    </div>
  );
}
