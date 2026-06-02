# Clippie

The clipboard manager that behaves like a command palette.

Clippie quietly remembers what you copy, makes it instantly searchable, and pastes it back into the app you were using. No accounts. No cloud. No telemetry. Just a fast local clipboard history for people who copy, search, and paste all day.

## Why Clippie

- **Search your clipboard like Spotlight**: Press `Cmd+Shift+V`, type a few characters, hit Enter.
- **Keep your flow**: Pick a clip and Clippie pastes it directly into the active app.
- **Runs in the background**: Clipboard capture lives in the native Tauri/Rust layer, so history keeps updating while the window is hidden.
- **Actually local-first**: History is stored in a local SQLite database. No hosted sync, tracking, or remote services.
- **Smarter history**: Clippie classifies URLs, code, colors, files, and plain text so copied content is easier to scan.
- **Fast full-text search**: Search is backed by SQLite FTS5, not slow client-side filtering.
- **Mac-style utility app**: Menu-bar access, global hotkey, keyboard-first palette, and a minimal native-feeling UI.

## How It Works

1. Copy text from any app.
2. Open Clippie from the menu bar or with `Cmd+Shift+V`.
3. Search your clipboard history.
4. Press Enter to paste the selected clip back into the active app.

On macOS, paste automation uses System Events and may require Accessibility permission for Clippie or the terminal running it.

## Current Features

- Background clipboard polling with `arboard`
- Local SQLite persistence with `rusqlite`
- SQLite FTS5 search through `clips_fts`
- SHA-256 deduplication by exact clipboard content
- Source app detection on macOS
- Content classification for URLs, code, colors, files, and text
- Pin and unpin clipboard items
- Tray/menu-bar entry
- Global hotkey: `Cmd/Ctrl+Shift+V`
- Paste selected clip into the active app

## Tech Stack

- Tauri 2
- Rust
- React + TypeScript + Vite
- SQLite + FTS5

## Run Locally

```sh
npm install
npm run dev
```

## Build

```sh
npm run build
```

## Roadmap

- URL title and favicon enrichment
- Syntax-highlighted code previews
- Better Windows and Linux source detection
- Optional peer-to-peer sync, not hosted account-based sync

## Not Planned

- Telemetry
- Accounts
- Hosted cloud sync
- Electron rewrite
