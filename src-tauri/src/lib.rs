use std::{
    fs,
    path::Path,
    process::Command,
    sync::Mutex,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use arboard::Clipboard;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, Runtime, State,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const HOTKEY: &str = "CommandOrControl+Shift+V";
const POLL_INTERVAL: Duration = Duration::from_millis(700);

struct AppState {
    conn: Mutex<Connection>,
    db_path: String,
    last_hash: Mutex<Option<String>>,
}

#[derive(Clone, Debug, Serialize)]
struct Clip {
    id: i64,
    content: String,
    content_type: String,
    hash: String,
    app_source: Option<String>,
    created_at: i64,
    pinned: bool,
}

#[derive(Debug, Serialize)]
struct AppStats {
    clip_count: i64,
    db_path: String,
}

#[tauri::command]
fn search_clips(state: State<'_, AppState>, query: String) -> Result<Vec<Clip>, String> {
    let query = query.trim();

    if query.is_empty() {
        return recent_clips(state, 60);
    }

    let Some(fts_query) = fts_query(query) else {
        return recent_clips(state, 60);
    };

    let conn = state.conn.lock().map_err(|error| error.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT c.id, c.content, c.content_type, c.hash, c.app_source, c.created_at, c.pinned
             FROM clips_fts f
             JOIN clips c ON c.id = f.rowid
             WHERE clips_fts MATCH ?1
             ORDER BY c.pinned DESC, bm25(clips_fts), c.created_at DESC
             LIMIT 60",
        )
        .map_err(|error| error.to_string())?;

    let clips = stmt
        .query_map(params![fts_query], row_to_clip)
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;

    Ok(clips)
}

#[tauri::command]
fn recent_clips(state: State<'_, AppState>, limit: i64) -> Result<Vec<Clip>, String> {
    let limit = limit.clamp(1, 100);
    let conn = state.conn.lock().map_err(|error| error.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT id, content, content_type, hash, app_source, created_at, pinned
             FROM clips
             ORDER BY pinned DESC, created_at DESC
             LIMIT ?1",
        )
        .map_err(|error| error.to_string())?;

    let clips = stmt
        .query_map(params![limit], row_to_clip)
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;

    Ok(clips)
}

#[tauri::command]
fn paste_clip<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    id: i64,
) -> Result<(), String> {
    let content = {
        let conn = state.conn.lock().map_err(|error| error.to_string())?;
        conn.query_row(
            "SELECT content FROM clips WHERE id = ?1",
            params![id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "Clip not found".to_string())?
    };

    Clipboard::new()
        .map_err(|error| error.to_string())?
        .set_text(content)
        .map_err(|error| error.to_string())?;

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }

    thread::spawn(move || {
        thread::sleep(Duration::from_millis(120));
        let _ = trigger_paste_keystroke();
    });

    Ok(())
}

#[tauri::command]
fn toggle_pin(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    let conn = state.conn.lock().map_err(|error| error.to_string())?;
    conn.execute(
        "UPDATE clips SET pinned = CASE pinned WHEN 1 THEN 0 ELSE 1 END WHERE id = ?1",
        params![id],
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

#[tauri::command]
fn hide_window<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("main") {
        window.hide().map_err(|error| error.to_string())?;
    }

    Ok(())
}

#[tauri::command]
fn app_stats(state: State<'_, AppState>) -> Result<AppStats, String> {
    let conn = state.conn.lock().map_err(|error| error.to_string())?;
    let clip_count = conn
        .query_row("SELECT COUNT(*) FROM clips", [], |row| row.get::<_, i64>(0))
        .map_err(|error| error.to_string())?;
    let db_path = state.db_path.clone();

    Ok(AppStats {
        clip_count,
        db_path,
    })
}

pub fn run() {
    let shortcut_plugin = tauri_plugin_global_shortcut::Builder::new().build();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(shortcut_plugin)
        .setup(|app| {
            let (conn, db_path) = open_database(app);

            app.manage(AppState {
                conn: Mutex::new(conn),
                db_path,
                last_hash: Mutex::new(None),
            });

            if let Err(error) = setup_tray(app) {
                eprintln!("failed to initialize tray icon: {error}");
            }

            if !register_global_hotkey(app.handle()) {
                let handle = app.handle().clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(450));
                    let _ = show_palette(&handle);
                });
            }
            start_clipboard_watcher(app.handle().clone());

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_stats,
            hide_window,
            paste_clip,
            recent_clips,
            search_clips,
            toggle_pin
        ])
        .run(tauri::generate_context!())
        .expect("error while running Clippie");
}

fn open_database<R: Runtime>(app: &tauri::App<R>) -> (Connection, String) {
    match app.path().app_data_dir() {
        Ok(app_data_dir) => {
            if let Err(error) = fs::create_dir_all(&app_data_dir) {
                eprintln!(
                    "failed to create app data directory {}: {error}",
                    app_data_dir.display()
                );
            } else {
                let db_path = app_data_dir.join("clippie.sqlite");

                match init_database(&db_path) {
                    Ok(conn) => return (conn, db_path.display().to_string()),
                    Err(error) => eprintln!(
                        "failed to initialize database at {}: {error}",
                        db_path.display()
                    ),
                }
            }
        }
        Err(error) => eprintln!("failed to resolve app data directory: {error}"),
    }

    let fallback_path = std::env::temp_dir().join("clippie.sqlite");
    match init_database(&fallback_path) {
        Ok(conn) => (conn, fallback_path.display().to_string()),
        Err(error) => {
            eprintln!(
                "failed to initialize fallback database at {}: {error}",
                fallback_path.display()
            );
            let conn = Connection::open_in_memory()
                .expect("SQLite in-memory database should be available for Clippie fallback");
            configure_database(&conn)
                .expect("SQLite in-memory schema should be available for Clippie fallback");
            (conn, "in-memory fallback".to_string())
        }
    }
}

fn register_global_hotkey<R: Runtime>(app: &AppHandle<R>) -> bool {
    match app
        .global_shortcut()
        .on_shortcut(HOTKEY, |app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let _ = toggle_palette(app);
            }
        }) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("failed to register global shortcut {HOTKEY}: {error}");
            false
        }
    }
}

fn setup_tray<R: Runtime>(app: &tauri::App<R>) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show Clippie", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;

    let icon = Image::from_bytes(include_bytes!("../icons/icon.png"))?;

    TrayIconBuilder::new()
        .icon(icon)
        .icon_as_template(true)
        .tooltip("Clippie")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => {
                let _ = show_palette(app);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = toggle_palette(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(())
}

fn start_clipboard_watcher<R: Runtime>(app: AppHandle<R>) {
    thread::spawn(move || loop {
        if let Ok(mut clipboard) = Clipboard::new() {
            if let Ok(content) = clipboard.get_text() {
                if !content.trim().is_empty() {
                    let hash = sha256(&content);
                    let should_capture = app
                        .state::<AppState>()
                        .last_hash
                        .lock()
                        .map(|last_hash| last_hash.as_ref() != Some(&hash))
                        .unwrap_or(false);

                    if should_capture {
                        let app_source = active_app_name();

                        if let Ok(clip) =
                            insert_clip(&app.state::<AppState>(), &content, app_source)
                        {
                            if let Ok(mut last_hash) = app.state::<AppState>().last_hash.lock() {
                                *last_hash = Some(hash);
                            }

                            let _ = app.emit("clip-added", clip);
                        }
                    }
                }
            }
        }

        thread::sleep(POLL_INTERVAL);
    });
}

fn init_database(path: &Path) -> Result<Connection, rusqlite::Error> {
    let conn = Connection::open(path)?;

    configure_database(&conn)?;

    Ok(conn)
}

fn configure_database(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;

         CREATE TABLE IF NOT EXISTS clips (
           id INTEGER PRIMARY KEY,
           content TEXT NOT NULL,
           content_type TEXT NOT NULL,
           hash TEXT NOT NULL UNIQUE,
           app_source TEXT,
           created_at INTEGER NOT NULL,
           pinned INTEGER NOT NULL DEFAULT 0
         );

         CREATE VIRTUAL TABLE IF NOT EXISTS clips_fts USING fts5(
           content,
           content=clips,
           content_rowid=id
         );

         CREATE TRIGGER IF NOT EXISTS clips_ai AFTER INSERT ON clips BEGIN
           INSERT INTO clips_fts(rowid, content) VALUES (new.id, new.content);
         END;

         CREATE TRIGGER IF NOT EXISTS clips_ad AFTER DELETE ON clips BEGIN
           INSERT INTO clips_fts(clips_fts, rowid, content) VALUES ('delete', old.id, old.content);
         END;

         CREATE TRIGGER IF NOT EXISTS clips_au AFTER UPDATE OF content ON clips BEGIN
           INSERT INTO clips_fts(clips_fts, rowid, content) VALUES ('delete', old.id, old.content);
           INSERT INTO clips_fts(rowid, content) VALUES (new.id, new.content);
         END;",
    )?;

    Ok(())
}

fn insert_clip(
    state: &AppState,
    content: &str,
    app_source: Option<String>,
) -> Result<Clip, String> {
    let hash = sha256(content);
    let content_type = classify_content(content);
    let created_at = now_unix();
    let conn = state.conn.lock().map_err(|error| error.to_string())?;

    conn.execute(
        "INSERT INTO clips (content, content_type, hash, app_source, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(hash) DO UPDATE SET created_at = excluded.created_at",
        params![content, content_type, hash, app_source, created_at],
    )
    .map_err(|error| error.to_string())?;

    conn.query_row(
        "SELECT id, content, content_type, hash, app_source, created_at, pinned
         FROM clips
         WHERE hash = ?1",
        params![hash],
        row_to_clip,
    )
    .map_err(|error| error.to_string())
}

fn row_to_clip(row: &Row<'_>) -> rusqlite::Result<Clip> {
    Ok(Clip {
        id: row.get(0)?,
        content: row.get(1)?,
        content_type: row.get(2)?,
        hash: row.get(3)?,
        app_source: row.get(4)?,
        created_at: row.get(5)?,
        pinned: row.get::<_, i64>(6)? == 1,
    })
}

fn classify_content(content: &str) -> String {
    let trimmed = content.trim();

    if is_url(trimmed) {
        return "url".to_string();
    }

    if is_hex_color(trimmed) || is_rgb_color(trimmed) {
        return "color".to_string();
    }

    if is_file_path(trimmed) {
        return "file".to_string();
    }

    if is_likely_code(trimmed) {
        return "code".to_string();
    }

    "text".to_string()
}

fn is_url(content: &str) -> bool {
    url::Url::parse(content)
        .map(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
        .unwrap_or(false)
}

fn is_hex_color(content: &str) -> bool {
    let value = content.strip_prefix('#').unwrap_or(content);
    matches!(value.len(), 3 | 6 | 8) && value.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn is_rgb_color(content: &str) -> bool {
    let lower = content.to_ascii_lowercase();
    (lower.starts_with("rgb(") || lower.starts_with("rgba(")) && lower.ends_with(')')
}

fn is_file_path(content: &str) -> bool {
    if content.lines().count() > 1 {
        return false;
    }

    let looks_like_path = content.starts_with('/')
        || content.starts_with("~/")
        || content.starts_with("./")
        || content.starts_with("../")
        || content.chars().nth(1) == Some(':');

    looks_like_path && Path::new(content).exists()
}

fn is_likely_code(content: &str) -> bool {
    let line_count = content.lines().count();
    let has_code_shape = [
        "function ",
        "const ",
        "let ",
        "var ",
        "=>",
        "fn ",
        "impl ",
        "class ",
        "import ",
        "export ",
        "SELECT ",
        "CREATE TABLE",
        "</",
        "<?",
    ]
    .iter()
    .any(|needle| content.contains(needle));
    let punctuation_score = content
        .chars()
        .filter(|ch| matches!(ch, '{' | '}' | '(' | ')' | ';' | '<' | '>' | '='))
        .count();

    has_code_shape || (line_count >= 2 && punctuation_score >= 4)
}

fn fts_query(query: &str) -> Option<String> {
    let terms = query
        .split_whitespace()
        .map(|term| {
            term.chars()
                .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                .collect::<String>()
        })
        .filter(|term| !term.is_empty())
        .map(|term| format!("{term}*"))
        .collect::<Vec<_>>();

    (!terms.is_empty()).then(|| terms.join(" AND "))
}

fn sha256(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    hex::encode(hasher.finalize())
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

fn toggle_palette<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window("main") else {
        return Ok(());
    };

    if window.is_visible()? {
        window.hide()?;
    } else {
        show_palette(app)?;
    }

    Ok(())
}

fn show_palette<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("main") {
        window.show()?;
        window.set_focus()?;
        let _ = window.emit("palette-opened", ());
    }

    Ok(())
}

#[cfg(target_os = "macos")]
fn active_app_name() -> Option<String> {
    let output = Command::new("osascript")
        .arg("-e")
        .arg("tell application \"System Events\" to get name of first application process whose frontmost is true")
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!name.is_empty() && name != "Clippie").then_some(name)
}

#[cfg(not(target_os = "macos"))]
fn active_app_name() -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
fn trigger_paste_keystroke() -> Result<(), String> {
    Command::new("osascript")
        .arg("-e")
        .arg("tell application \"System Events\" to keystroke \"v\" using command down")
        .status()
        .map_err(|error| error.to_string())?
        .success()
        .then_some(())
        .ok_or_else(|| {
            "Paste keystroke failed. macOS may require Accessibility permission.".to_string()
        })
}

#[cfg(target_os = "windows")]
fn trigger_paste_keystroke() -> Result<(), String> {
    Command::new("powershell")
        .arg("-NoProfile")
        .arg("-Command")
        .arg("Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.SendKeys]::SendWait('^v')")
        .status()
        .map_err(|error| error.to_string())?
        .success()
        .then_some(())
        .ok_or_else(|| "Paste keystroke failed".to_string())
}

#[cfg(target_os = "linux")]
fn trigger_paste_keystroke() -> Result<(), String> {
    Command::new("xdotool")
        .arg("key")
        .arg("ctrl+v")
        .status()
        .map_err(|error| error.to_string())?
        .success()
        .then_some(())
        .ok_or_else(|| "Paste keystroke failed. Install xdotool or paste manually.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_urls() {
        assert_eq!(classify_content("https://example.com/docs"), "url");
    }

    #[test]
    fn classifies_colors() {
        assert_eq!(classify_content("#FFAA00"), "color");
        assert_eq!(classify_content("rgba(255, 170, 0, 0.8)"), "color");
    }

    #[test]
    fn classifies_code() {
        assert_eq!(
            classify_content("const value = items.map((item) => item.id);"),
            "code"
        );
    }

    #[test]
    fn builds_safe_fts_queries() {
        assert_eq!(
            fts_query("figma #ffaa00"),
            Some("figma* AND ffaa00*".to_string())
        );
        assert_eq!(fts_query("---"), None);
    }
}
