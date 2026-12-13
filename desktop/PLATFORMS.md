# Desktop platform notes

The GPUI workflow builds release binaries for Linux, Windows and macOS with Rust 1.98.1. The sidecar archives include the native executable, its video plugin, and PDFium. The Tauri workflow builds installers and includes the server resources.

Run `cargo fetch --locked` from `desktop/` to prime the Cargo cache before the Linux source launcher's offline build.

## Smoke checks

Run the GPUI workflow manually or push to a `ci/**` branch. Windows and macOS launch the release executable with `TARCSWEB_SMOKE_DIR` pointing to generated `sample.pdf` and `sample.mp4` files. The client uses its native PDF and video views without a Node server.

Download `tarcsweb-gpui-smoke-<OS>-<ARCH>` for the OS screenshot and `smoke.json`. The run checks whether the window opened, how many PDF pages and playback frames were drawn, the video backend, and the tray, hotkey, notification and instance setup results. It exits with status 1 if a check fails within the 60-second budget.

On Windows, `notifications: {"Ok": null}` means the notifier accepted one real toast. The Windows job also waits for the banner text to appear through UI Automation and saves the full desktop as `toast.jpg`. A missing banner fails the job even if the notifier accepted the request. Inspect the artifact to confirm the banner is visible.

## Windows notification identity

The GPUI process and notifier use the Tauri Start Menu shortcut's AppUserModelID, `dev.tarcsweb.app`. The current-user NSIS installer runs `tarcsweb-desktop.exe --register-notifications` to set `DisplayName` and `IconUri` under `HKCU\Software\Classes\AppUserModelId\dev.tarcsweb.app`. Uninstall removes the key.

For a portable run, keep `toast.png` beside `tarcsweb-desktop.exe` and run `.\tarcsweb-desktop.exe --register-notifications` once as the desktop user, and again after moving the folder. A bare build can use `src-tauri/icons/128x128.png` as `toast.png`. The Windows smoke uses the same command. The source launcher supports Linux only.

## File actions

| Platform | Copy an image | Open and drag out |
| --- | --- | --- |
| Linux | GPUI clipboard on X11. Wayland uses `wl-copy` with `image/png`. | The system file association opens media. GPUI supplies staged files to supported desktop drag targets. |
| Windows | GPUI writes the PNG clipboard format. | Windows opens the file association and handles staged image drags through its shell. |
| macOS | GPUI writes PNG to the system pasteboard. | macOS opens the file association. GPUI supplies the staged files to the AppKit dragging session. |

The smoke run checks rendering and playback. Pasting in another app, opening a file in the registered viewer and dropping an image into Explorer or Finder require an interactive check.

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

- The server lists the native engine on Linux, Windows and macOS. It marks the engine available when it finds the binary (`CW_NATIVE_BIN`, `tarcsweb-desktop` on `PATH`, or this checkout's release build). Check the release workflow and installed app on each platform before shipping.
- The Tauri launcher starts `tarcsweb-desktop` (or `--choose-engine` on first run) with `TARCSWEB_WS_URL` pointing at its server. It uses `TARCSWEB_NATIVE_BIN`, then the binary beside its own executable, then the checkout build in dev.
- On Linux, build with `cargo build --release` in `desktop/`. Keep `libtarcsweb_media.so` beside `tarcsweb-desktop`, including when overriding `TARCSWEB_NATIVE_BIN`. Both files go in `usr/bin` in the DEB and AppImage.
- PDFium 160.0.8179.0 uses a separate SHA-256 pin for Linux x64, Windows x64 and arm64, and macOS x64 and arm64. The sidecar archive includes `lib/LICENSE` and `lib/licenses/`. Linux places the library at `lib/libpdfium.so`. Windows and macOS place `pdfium.dll` or `libpdfium.dylib` beside the executable.
- Tauri bundles place the Windows DLL in `pdfium/` beside the executable and the macOS dylib in `Contents/Frameworks/`. Linux packages retain `usr/bin/lib/libpdfium.so`.
- The loader also checks the platform cache for the pinned version under `tarcsweb/pdfium/160.0.8179.0/<platform>-<arch>/`. The cache root is `${XDG_CACHE_HOME:-$HOME/.cache}` on Linux, `%LOCALAPPDATA%` on Windows, and `~/Library/Caches` on macOS.
- Packaging requires PDFium. The Linux source launcher records the installation or warning in `launcher.log`. It retries when an existing x64 installation lacks the library. For an offline build, extract the matching archive and set `TARCSWEB_PDFIUM` to its library. Keep `LICENSE` and `licenses/` at the archive root.
- Update the pins in `scripts/tauri/native.mjs`, the loader version in `desktop/src/media/pdf/worker.rs`, and the `pdfium-render` feature in `desktop/Cargo.toml` together. Linux arm64 PDFium is pending.
- A switch counts only once the new client reports `engine-ready` with its switch number (web: the `eg` URL parameter; native: `TARCSWEB_ENGINE_GEN`). Until then nothing is saved and the old client stays open; after 30 s the switch fails.
- `--choose-engine` exits 0 after a pick, 3 when the user closes it without one, and 4 when no window could open. The launcher shows its bundled chooser page for any other status.
- On Linux a second native start (same server) brings the running window forward through a socket in `XDG_RUNTIME_DIR` and exits.
- Windows: an owned server lives in a Job Object that ends with the client, so a native client that owns its server stays open after another engine takes over and says so.
