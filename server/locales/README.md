# Translations

The English text in the code is the key. `pt-BR/*.json` maps it to Brazilian Portuguese. The web client, the server and the desktop client read the same files. A missing key shows in English.

| Where | Call |
| --- | --- |
| `web/src` | `tr('Save')`, `tr('{n} files', { n })`, `trx('Press {key}', { key: <kbd/> })` from `i18n.ts`; `locale` for dates and numbers |
| `server` | `tr('Could not save: {error}', { error })` from `i18n.ts`, for text the user reads |
| `desktop/src` | `tr("Save")`, `trf("{n} files", &[("n", &n)])` from `crate::i18n` |

## Rules

- Wrap only text the user sees: labels, tooltips, aria labels, placeholders, toasts, errors, empty states. Leave alone protocol values, ids, storage keys, CSS classes, log lines, and text sent to a model or parsed back.
- Text compared, stored or used as a map key stays English; translate it where it is drawn.
- The key is a literal, never a template or a concatenation. Put values in `{name}` and keep every `{name}` in the translation.
- Plurals are two keys: `tr(n === 1 ? '{n} file' : '{n} files', { n })`.
- One English word with two meanings gets a suffix that never shows: `tr('Open##verb')`.
- Before adding a key, search `pt-BR/` for it. A key lives in one file only.
- Web and desktop use the same English text, so they share the key.
- In the web client a language switch reloads the page, so `tr()` at module level is fine. On the server and in the desktop client call it at use time, never into a constant.

## Portuguese

Plain Brazilian Portuguese, short enough for the same control, sentence case, infinitive on buttons (Salvar, Cancelar). Say what the English says: no new promises, warnings or explanations. Never mix languages in a sentence.

Kept in English: product names, model names, effort levels, permission mode names, code, commands, paths, key names, and tarcsweb, token, prompt, commit, branch, worktree, diff, pull request, plugin, skill, hook, MCP, Code Mode.

| English | pt-BR |
| --- | --- |
| session | sessão |
| sub-session | subsessão |
| tab | aba |
| agent / subagent | agente / subagente |
| settings | configurações |
| dock | dock |
| panel | painel |
| message | mensagem |
| reply | resposta |
| tool | ferramenta |
| folder / file | pasta / arquivo |
| handoff | handoff |
| recap | resumo falado |
| summary | resumo |
| working | trabalhando |
| needs you | precisa de você |
| sign in / sign out | entrar / sair |
| undo / redo | desfazer / refazer |
| dismiss | dispensar |
| retry | tentar de novo |
| link (session link) | link |
| invite | convite |
| effort | esforço |
| voice call | chamada de voz |
