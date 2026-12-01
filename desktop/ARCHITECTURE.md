# Native desktop contracts

The window uses the Node server's JSON WebSocket at `/ws`. The web client and
native client can connect to the same instance at the same time.

## Modules

| Module | Entry points and ownership |
|---|---|
| `protocol/` | `ClientMessage`, `ServerMessage`, `ServerEvent`, `SeqEvent` and wire payloads. |
| `state/` | `Store`, `SessionState`, `ConnectionState`. Roster, ordered tabs, folder groups, event history, asks, settings, panels and notifications. |
| `theme/` | `Appearance`, `Palette`, `TextScale::size(TypeRole)`, `install_fonts`. Global CSS tokens, Lexend and CaskaydiaCove Nerd Font Mono. |
| `server/` | `ServerRuntime`, `start`, `Incoming`, `Endpoint`. Node lifecycle, WebSocket worker and heartbeat. |
| `shell/` | `Desktop`. Window layout, subscription and scroll coordination, toast placement and stress hooks. |
| `conversation/` | `Desktop::render_conversation`, `Transcript::apply`, row dispatch. Markdown and virtual list rows. |
| `blocks/` | `render_block`, `BlockContext`, `BLOCK_RENDERERS`, `render_permission`. Inline block and card views. |
| `composer/` | `Desktop::init_composer`, `render_composer`, `reset_composer`, `focus_composer`. Kit editor and prompt actions. |
| `dock/` | `Desktop::render_dock`, `render_tab_picker`. Folder control and tabs. |
| `panels/` | `Desktop::render_panel`, `PanelId`, `PANELS`. Side panel registry and views. |

## Data flow

The worker decodes incoming frames to `ServerMessage`. Sequenced events arrive
as `ServerMessage::Event(SeqEvent)`. Unknown messages and event bodies carry
their JSON. `Desktop::receive` batches updates to `Store` and then notifies GPUI.
`SessionState` deduplicates by sequence, keeps a bounded event tail and projects
events onto `Transcript`. A history response prepends rows with GPUI's
`ListState::splice`, preserving the visible anchor. Four inactive conversations
can retain their loaded pages. The server supplies missing events on subscribe.

Views use `Desktop::store` and `Desktop::palette`. Clicks call
`Desktop::request(ClientMessage)`, `Desktop::select`, or a local store action.
The composer can send to any selected session. Stress mode is read-only.

## Extending a module

- Add a side surface in `panels/`. Register its `PanelId`, label, and renderer in
  `PANELS`. Route composer controls through `composer/` and tab controls through
  `dock/`. Add a new shell slot only when the surface needs a new viewport region.
- Add an inline block in `blocks/` and register its JSON `type` in
  `BLOCK_RENDERERS`. Conversation callers use `render_block(kind, data, context)`
  and can keep Markdown source when the registry returns `None`.
- Extend `Transcript::apply` for a new event and register its row in
  `Desktop::render_row` in `conversation/`. To update the underlying wire types,
  run `node desktop/scripts/generate-protocol.mjs | rustfmt --edition 2024 --emit stdout > desktop/src/protocol/wire.rs`
  from the workspace root.

## Server lifecycle

The native client probes 24817 then 24816 by identity and WebSocket handshake.
It makes no takeover request. If neither listener is usable, it starts
`server/boot.ts` from the worktree on the first free port from 24816.
`TARCSWEB_WS_URL` selects an attach-only loopback endpoint.
`TARCSWEB_SERVER_PORT` limits both attach and spawn to one port.

The child gets `CW_PORT`, loopback `CW_ORIGINS`, and `CW_DIST` when web assets
are available. `CW_SHELL=service` selects the server's non-Tauri mode. The server
uses its normal config and live workspace for live ports. On exit, the app stops
its own Unix process group or Windows Job Object and leaves attached servers
running. See [platform notes](PLATFORMS.md) for server and Node resolution.
