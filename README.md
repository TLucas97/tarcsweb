# tarcsweb

A desktop and browser app for Claude Code and Codex, running on your own computer with your own subscriptions.

Each session is a tab. A tab runs on Claude Code (through the Agent SDK), Codex or OpenCode, and your skills, hooks, CLAUDE.md and AGENTS.md files and MCP servers work as they do in the terminal.

![Starting a session and sending the first message](assets/readme/start.webp)

## Three ways to open it

The same app runs in a desktop window, in your browser, or as a native client written in Rust. You pick one on first launch and can switch later in Settings › General.

![The view engine chooser: desktop window, browser app window, browser tab, native](assets/readme/modes.png)

| Desktop window (Tauri) | Native client (Rust, GPUI) |
|---|---|
| ![The desktop window](assets/readme/tauri.webp) | ![The native client streaming a reply with a chart](assets/readme/native.webp) |

The browser version is the same interface at http://localhost:24816, in a tab or a Chrome app window.

## What it does

**Claude, Codex or OpenCode in any tab.** Pick the provider and model from the composer. Codex tabs get the same panels, plus image generation.

![Switching a tab to a Codex model](assets/readme/codex.webp)

**Replies that grow.** Answers start short. Click an underlined phrase and it expands in place.

![Clicking underlined phrases to expand a reply](assets/readme/stretch.webp)

**Charts, checklists and question cards.** The model can answer with charts, checklists, diagrams and tables, and asks for decisions in a card you fill in and send.

![A reply with a chart and a checklist, then a question card](assets/readme/cards.webp)

**Agents at work.** Each subagent gets a checklist in the Tasks pane and a row in the Agents pane, with model, progress and a stop button.

![Two subagents reporting progress, one stopped](assets/readme/agents.webp)

**Every edit is a diff.** A turn that edits files leaves a card. Click it for the full diff, split or unified.

![Opening the full diff from a change card](assets/readme/diffs.webp)

**A browser for the agents.** Agents drive their own Chrome in the Browser panel, where you can watch them or take over.

![The agent checking a checkout page in the Browser panel](assets/readme/browser.webp)

**GitHub beside the chat.** The branch, its pull request and checks, open PRs, issues and uncommitted changes.

![The GitHub pane with a pull request and its checks](assets/readme/github.webp)

**Find any session.** Ctrl+K searches by folder, title and what was said in a session.

![Searching past sessions with Ctrl+K](assets/readme/palette.webp)

**Replays and Explain.** Page through a visual replay of a change, or select any text and ask what it means.

![Paging through a replay, then explaining a selected phrase](assets/readme/replays.webp)

Also: voice dictation, read-aloud recaps, a skills library, a file tree, find in page, light, dark and Carbon themes, and phone notifications.

## Install

Download the desktop app for your system. It includes Node and Claude Code.

| System | Download |
|---|---|
| Windows | [tarcsweb-windows-x64.exe](https://github.com/TLucas97/tarcsweb/releases/latest/download/tarcsweb-windows-x64.exe) |
| macOS, Apple silicon | [tarcsweb-macos-arm64.dmg](https://github.com/TLucas97/tarcsweb/releases/latest/download/tarcsweb-macos-arm64.dmg) |
| macOS, Intel | [tarcsweb-macos-x64.dmg](https://github.com/TLucas97/tarcsweb/releases/latest/download/tarcsweb-macos-x64.dmg) |
| Linux | [tarcsweb-linux-x64.AppImage](https://github.com/TLucas97/tarcsweb/releases/latest/download/tarcsweb-linux-x64.AppImage) |

Open the app, sign in to Claude under Settings › Account, and pick a folder. The installers are not signed yet: on Windows click More info › Run anyway, on macOS use Open Anyway in System Settings › Privacy & Security, and on Linux run `chmod +x` on the AppImage first.

For the browser version on Linux, macOS or WSL2:

```sh
npx tarcsweb
```

Without Node, use `curl -fsSL https://raw.githubusercontent.com/TLucas97/tarcsweb/main/get.sh | bash`. Running either again updates to the latest release.

Codex is optional: install it with `npm install -g @openai/codex` and sign in with ChatGPT from Settings › Account.

## License

[MIT](LICENSE). tarcsweb is an independent project and is not made or endorsed by Anthropic.
