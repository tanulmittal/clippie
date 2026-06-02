## Clippie Agent Notes

Clippie is a Tauri 2 clipboard manager. Keep clipboard capture, persistence, tray/menu-bar, hotkey, paste automation, hashing, and classification in Rust; the React UI is only a consumer of Tauri commands and events.

## Commands

- Install/update JS deps: `npm install`.
- Desktop dev loop: `npm run dev` from repo root. Tauri starts Vite through `beforeDevCommand`; do not run only `npm run dev:ui` unless you only need the web UI.
- Frontend typecheck/build: `npm run build:ui` (`tsc && vite build`).
- Rust tests: `cargo test` from `src-tauri/`.
- Focused Rust test: `cargo test classifies_urls` from `src-tauri/`.
- Full release build: `npm run build` from repo root. It runs `build:ui`, compiles Rust, then bundles `Clippie.app` and the DMG.
- If changing launch/tray behavior, smoke test the bundle directly: `"src-tauri/target/release/bundle/macos/Clippie.app/Contents/MacOS/clippie" >/tmp/clippie-launch.log 2>&1 & pid=$!; sleep 3; kill -0 "$pid" && kill "$pid"`.
- To update the installed macOS app after a successful build: `ditto "src-tauri/target/release/bundle/macos/Clippie.app" "/Applications/Clippie.app"`.
- There is no repo lint script; use `npm run build:ui` for frontend typecheck/build validation.

## Entry Points And Boundaries

- Rust app entrypoint is `src-tauri/src/lib.rs`; `src-tauri/src/main.rs` only calls `clippie_lib::run()`.
- UI entrypoint is `src/main.tsx`; all app UI and Tauri invokes currently live in `src/App.tsx`.
- Tauri config is `src-tauri/tauri.conf.json`; the main window is intentionally `visible: false`, borderless, transparent, always-on-top, non-resizable, and skip-taskbar. Opening happens via tray/hotkey.
- Vite dev server must stay at `127.0.0.1:1420` with `strictPort: true`; this matches `tauri.conf.json`.
- Do not edit generated/build output under `src-tauri/target/`, `src-tauri/gen/`, or `dist/`.

## Native Layer Gotchas

- Global hotkey registration is best-effort in `register_global_hotkey`. Do not change it back to `.with_shortcut(...).expect(...)`; a claimed hotkey can panic during macOS startup.
- Tray setup is intentionally non-fatal. Menu-bar visibility depends on `Image::from_bytes(include_bytes!("../icons/icon.png"))` and `.icon_as_template(true)`.
- `src-tauri/icons/icon.png` must be a valid PNG. A malformed placeholder previously built successfully but crashed at app launch with `invalid icon`.
- Clipboard polling runs in a background thread every 700ms using `arboard`; it must keep capturing while the UI window is hidden.
- SQLite is opened in the app data dir as `clippie.sqlite`, then falls back to temp and in-memory if setup fails. Preserve that launch-safe behavior.
- FTS5 is maintained by triggers in `configure_database`; search should stay SQLite-backed, not client-side filtering.
- Deduplication uses SHA-256 over the exact copied text. Do not trim before hashing/storing; only skip all-whitespace content.
- macOS source detection and paste automation use `osascript`/System Events. Paste may require Accessibility permission. Linux paste assumes `xdotool`; Windows paste uses PowerShell SendKeys.

## UI Notes

- UI receives new clips through the `clip-added` event and refocuses on `palette-opened`.
- `Enter` invokes `paste_clip`, `Esc` invokes `hide_window`, and row click pastes that row immediately.
- Keep the command-palette workflow keyboard-first: copy in any app, click menu-bar `C` or press `Cmd/Ctrl+Shift+V`, search, Enter to paste.
- If adding frontend Tauri API calls, update `src-tauri/capabilities/default.json`; it currently only grants core defaults and global-shortcut permissions.

## Verification Expectations

- For UI-only changes, run `npm run build:ui`.
- For Rust behavior, run `cargo test` in `src-tauri/`.
- For Tauri config, tray, icon, permissions, paste, or launch changes, run `npm run build` plus the direct bundle smoke test.

## Product Constraints To Preserve

- Local-first only: no telemetry, accounts, hosted sync, or cloud services unless explicitly requested.
- Prefer Tauri/Rust over Electron for this app.
- Future sync, if added, should be optional P2P/CRDT-based rather than server/account-based.
