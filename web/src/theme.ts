import { useSyncExternalStore } from 'react';
import { pref } from './bits.tsx';

export type ThemeMode = 'system' | 'light' | 'dark' | 'carbon' | 'forest' | 'kanagawa' | 'flexoki' | 'gruvbox' | 'nord' | 'mist';

export const THEME_MODES: [ThemeMode, string, string][] = [
  ['system', 'System', 'Follows the OS setting'],
  ['light', 'Light', 'Warm paper'],
  ['dark', 'Dark', 'Matte dark'],
  ['carbon', 'Carbon', 'Near-black metal'],
  ['forest', 'Forest', 'Deep green with a lime accent'],
  ['kanagawa', 'Kanagawa', 'Warm ink with a muted red accent'],
  ['flexoki', 'Flexoki', 'Inky black with an orange accent'],
  ['gruvbox', 'Gruvbox', 'Soft retro brown with an orange accent'],
  ['nord', 'Nord', 'Arctic slate with a frost accent'],
  ['mist', 'Mist', 'Cool grey with a teal accent'],
];
// Themes that left the list load as Dark; index.html maps them the same way before first paint.
const RETIRED: Record<string, ThemeMode> = { midnight: 'dark', ember: 'dark' };

// Keep in sync with the boot script in index.html, which treats a missing value as carbon.
const DEFAULT: ThemeMode = 'carbon';
const media = matchMedia('(prefers-color-scheme: dark)');
const subs = new Set<() => void>();

function read(): ThemeMode {
  const m = pref.get<unknown>('theme', DEFAULT);
  return THEME_MODES.find(([id]) => id === m)?.[0] ?? (typeof m === 'string' ? RETIRED[m] : undefined) ?? DEFAULT;
}

let mode = read();
let dark = false;
let meta: HTMLMetaElement | null = null;

function apply() {
  dark = mode === 'system' ? media.matches : mode !== 'light' && mode !== 'mist';
  const root = document.documentElement;
  const next = dark ? 'dark' : 'light';
  if (root.dataset.theme !== next) root.dataset.theme = next;
  if (mode !== 'system' && mode !== 'dark' && mode !== 'light') root.dataset.skin = mode;
  else delete root.dataset.skin;
  // Only while dark: a theme-color in light would recolor the app window's titlebar.
  if (dark && !meta) {
    meta = document.createElement('meta');
    meta.name = 'theme-color';
    document.head.append(meta);
  } else if (!dark && meta) {
    meta.remove();
    meta = null;
  }
  if (meta) {
    const colors: Partial<Record<ThemeMode, string>> = { carbon: '#0a0b0d', forest: '#0f1512', kanagawa: '#181616', flexoki: '#100f0f', gruvbox: '#282828', nord: '#2e3440' };
    meta.content = colors[mode] ?? '#1e1d1a';
  }
  for (const fn of subs) fn();
}

export const themeMode = () => mode;
export const isDark = () => dark;

export function setThemeMode(m: ThemeMode) {
  mode = m;
  pref.set('theme', m);
  apply();
}

export function onTheme(fn: () => void) {
  subs.add(fn);
  return () => {
    subs.delete(fn);
  };
}

export const useThemeMode = () => useSyncExternalStore(onTheme, themeMode);
export const useDark = () => useSyncExternalStore(onTheme, isDark);

media.addEventListener('change', () => {
  if (mode === 'system') apply();
});
// Another tab changed the theme.
addEventListener('storage', (e) => {
  if (e.key !== 'cw:theme') return;
  mode = read();
  apply();
});

apply();
