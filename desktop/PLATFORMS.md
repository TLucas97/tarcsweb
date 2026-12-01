# Desktop platform notes

The GPUI workflow builds release binaries for Linux, Windows and macOS with Rust 1.98.1. The artifacts contain the native executable. Installers, signing, a macOS app bundle and bundled server resources are separate packaging work.

## Server

- The binary can attach to an existing tarcsweb server. To start its own, it looks for `server/boot.ts` under `TARCSWEB_ROOT`, then in the ancestors of the working directory and of the executable. A source checkout needs its JavaScript dependencies. Browser surfaces also need `dist/index.html` or a `CW_DIST` override.
- Node resolves from `TARCSWEB_NODE`, a sibling `tarcsweb-node` (`tarcsweb-node.exe` on Windows), or the system search path. The Linux worktree launcher supplies the absolute nvm Node path if present.
- Unix sends `SIGTERM` to the owned server group and gives it time to exit. Windows ends the owned tree with a Job Object and uses the existing Windows config and cache locations. Verify shutdown with live agents on Windows, where closing the job terminates them immediately. Attached servers keep running when the window closes.

## Platform checks before shipping

| Area | Check |
| --- | --- |
| Notifications | Exercise click-to-focus and session routing from an installed build. Windows needs a registered toast identity. macOS needs a bundled app identity and notification permission. |
| Sound | Confirm the default Windows and macOS output devices play Rodio's embedded clips. |
| Fonts | Lexend and JetBrains Mono ship inside the executable. Check system fallback glyphs on Windows and macOS. |
| File chooser and drop | Check native folder dialogs, file drops and non-ASCII paths on Windows and macOS. Linux folder selection requires a working desktop portal. |

The Linux release build and `.desktop` launch passed in nested KWin from a minimal environment. Closing the client stopped its own worktree server and left a separate AppImage server running. The Windows Job Object module type-checked for Windows. Full Windows and macOS builds and runtime checks still need their runners.

## View engine

- The server lists the native engine only on Linux, and only when it finds the binary (`CW_NATIVE_BIN`, `tarcsweb-desktop` on `PATH`, or this checkout's release build). Windows and macOS keep it off until they have CI and a runtime check.
- The Tauri launcher starts `tarcsweb-desktop` (or `--choose-engine` on first run) with `TARCSWEB_WS_URL` pointing at its server. It uses `TARCSWEB_NATIVE_BIN`, then the binary beside its own executable, then the checkout build in dev.
- Bundling is opt-in: `TARCSWEB_NATIVE_BIN=desktop/target/release/tarcsweb-desktop node scripts/tauri/build.mjs <linux-target>` adds it as a second sidecar. Release CI does not set it, so its bundles are unchanged.
- Still needed before shipping it: build the GPUI binary in the release workflow for Linux, check that the AppImage repack (linuxdeploy) keeps the binary working, run the installed deb and AppImage once through the chooser, and confirm the Wayland activation token when the launcher has no webview.
- A switch counts only once the new client reports `engine-ready` with its switch number (web: the `eg` URL parameter; native: `TARCSWEB_ENGINE_GEN`). Until then nothing is saved and the old client stays open; after 30 s the switch fails.
- `--choose-engine` exits 0 after a pick, 3 when the user closes it without one, and 4 when no window could open. The launcher shows its bundled chooser page for any other status.
- On Linux a second native start (same server) brings the running window forward through a socket in `XDG_RUNTIME_DIR` and exits.
- Windows: an owned server lives in a Job Object that ends with the client, so a native client that owns its server stays open after another engine takes over and says so. Native is not offered on Windows yet.
