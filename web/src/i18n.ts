import { Fragment, createElement, type ReactNode } from 'react';
import type { ConfigLanguage } from '../../server/protocol.ts';

const KEY = 'cw:lang';
const read = (): ConfigLanguage => {
  try {
    return localStorage.getItem(KEY) === 'pt-BR' ? 'pt-BR' : 'en';
  } catch {
    return 'en';
  }
};

// Fixed for the page's life: module constants and compiled components keep their text, so a switch reloads.
export const lang = read();
export const locale = lang === 'pt-BR' ? 'pt-BR' : 'en-US';
let catalog: Record<string, string> = {};

// Must settle before any module that calls tr() is imported; a failed load leaves the page in English.
export async function loadCatalog() {
  document.documentElement.lang = lang;
  if (lang === 'pt-BR') catalog = await import('./catalog.ts').then((m) => m.default, () => ({}));
}

export function followLanguage(next: ConfigLanguage) {
  if (next === lang) return;
  try {
    localStorage.setItem(KEY, next);
  } catch {}
  // Without storage a reload would come back in the same language and loop.
  if (read() === next) location.reload();
}

// The English text is the key. "Open##verb" tells two meanings of one word apart; the part after ## never shows.
const text = (key: string) => catalog[key] ?? key.split('##', 1)[0]!;

export const tr = (key: string, vars?: Record<string, string | number>) =>
  vars ? text(key).replace(/\{(\w+)\}/g, (m, k: string) => String(vars[k] ?? m)) : text(key);

// A sentence with elements inside: trx('Press {key} to send', { key: <kbd>Enter</kbd> }).
export const trx = (key: string, parts: Record<string, ReactNode>): ReactNode =>
  createElement(Fragment, null, ...text(key).split(/(\{\w+\})/).map((s) => {
    const name = /^\{(\w+)\}$/.exec(s)?.[1];
    return name && name in parts ? parts[name] : s;
  }));
