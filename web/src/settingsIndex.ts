// Every setting by name, so Ctrl+K can open Settings on its row without loading the Settings chunk.
// label is the field's English label (Settings.tsx Field/Switch `label`, matched by data-field); words are extra search terms.
export type SettingsPane = 'general' | 'appearance' | 'sessions' | 'sound' | 'account' | 'updates' | 'tour';
export type SettingsTab = 'system' | 'integrations' | 'theme' | 'text' | 'details' | 'new' | 'context' | 'helpers' | 'alerts' | 'sounds' | 'voice';
export type SettingsTarget = { pane: SettingsPane; tab?: SettingsTab; field?: string };

export const PANE_LABEL: Record<SettingsPane, string> = {
  general: 'General', appearance: 'Appearance', sessions: 'Sessions', sound: 'Sound & voice', account: 'Account', updates: 'Updates', tour: 'Tour',
};

// A section's tabs in order; a section with none shows no tab bar.
export const PANE_TABS: Record<SettingsPane, { id: SettingsTab; label: string }[]> = {
  general: [{ id: 'system', label: 'System' }, { id: 'integrations', label: 'Integrations' }],
  appearance: [{ id: 'theme', label: 'Theme' }, { id: 'text', label: 'Text' }, { id: 'details', label: 'Details' }],
  sessions: [{ id: 'new', label: 'New##tab' }, { id: 'context', label: 'Context' }, { id: 'helpers', label: 'Helpers' }],
  sound: [{ id: 'alerts', label: 'Alerts' }, { id: 'sounds', label: 'Sounds' }, { id: 'voice', label: 'Voice' }],
  account: [],
  updates: [],
  tour: [],
};

type Entry = { pane: SettingsPane; tab?: SettingsTab; label: string; words?: string };
const at = (pane: SettingsPane, tab: SettingsTab | undefined, list: [string, string?][]): Entry[] => list.map(([label, words]) => ({ pane, tab, label, words }));

export const SETTINGS_INDEX: Entry[] = [
  ...at('general', 'system', [
    ['Interface language', 'language ui idioma'], ['Agent language', 'language reply prompt agent idioma'],
    ['Keep the computer awake while agents work', 'sleep power'], ['Lite mode', 'performance slow fast'],
    ['View engine', 'chrome tauri desktop window'], ['Ask which engine to use at startup'],
  ]),
  ...at('general', 'integrations', [
    ['Connect terminal sessions', 'hooks cli terminal'], ['Add to the folder menu', 'file manager dolphin'], ['Desktop app', 'install'],
    ['Content providers', 'pika elevenlabs api key cap spend budget video image voice'],
  ]),
  ...at('appearance', 'theme', [['Theme', 'dark light carbon color'], ['Background', 'grid backdrop']]),
  ...at('appearance', 'text', [['Fonts', 'font typeface'], ['App', 'font typeface'], ['Messages', 'font typeface'], ['Text size', 'zoom'], ['Replies', 'stretch summary tldr']]),
  ...at('appearance', 'details', [['Robot', 'steps trail'], ['Click ripple'], ['App cursor', 'pointer']]),
  ...at('sessions', 'new', [
    ['Provider', 'claude codex opencode'], ['Model'], ['Permission mode', 'bypass ask plan'], ['Effort', 'reasoning thinking'],
    ['Browser for agents', 'chrome'], ['Build visuals', 'visual prototype render'],
  ]),
  ...at('sessions', 'context', [['Handoff and compact at', 'compact tokens'], ['Hand off idle sessions'], ['Clean up inactive session groups'], ['Code Mode']]),
  ...at('sessions', 'helpers', [["Show Claude's reasoning", 'thinking'], ['Tutor'], ['Side notes (You should know)'], ['Suspicion alerts after each reply', 'claims checkers']]),
  ...at('sound', 'alerts', [['Desktop notifications', 'notifications'], ['Push to my phone', 'ntfy notifications']]),
  ...at('sound', 'sounds', [['While agents work', 'sound music'], ['Work sound volume', 'sound'], ['Robot voice', 'sound voice'], ['Voice volume', 'sound'], ['Other sound effects', 'sound']]),
  ...at('sound', 'voice', [['Voice call', 'voice'], ['Recap voice', 'voice listen'], ['Listen button on replies', 'voice'], ['Voice input (hold Space)', 'voice dictation microphone']]),
];
