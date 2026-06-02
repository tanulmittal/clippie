import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type Clip = {
  id: number;
  content: string;
  content_type: "text" | "url" | "code" | "color" | "file" | "image" | string;
  hash: string;
  app_source: string | null;
  created_at: number;
  pinned: boolean;
};

function App() {
  const inputRef = useRef<HTMLInputElement>(null);
  const queryRef = useRef("");
  const [query, setQuery] = useState("");
  const [clips, setClips] = useState<Clip[]>([]);
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    queryRef.current = query;
  }, [query]);

  useEffect(() => {
    void refresh("");

    const unlistenClip = listen<Clip>("clip-added", () => {
      void refresh(queryRef.current);
    });

    const unlistenPalette = listen("palette-opened", () => {
      requestAnimationFrame(() => inputRef.current?.focus());
      void refresh(queryRef.current);
    });

    return () => {
      void unlistenClip.then((unlisten) => unlisten());
      void unlistenPalette.then((unlisten) => unlisten());
    };
  }, []);

  useEffect(() => {
    const handle = window.setTimeout(() => {
      void refresh(query);
    }, 90);

    return () => window.clearTimeout(handle);
  }, [query]);

  useEffect(() => {
    setSelectedIndex(0);
  }, [query]);

  async function refresh(nextQuery: string) {
    setLoading(true);
    setError(null);

    try {
      const nextClips = nextQuery.trim()
        ? await invoke<Clip[]>("search_clips", { query: nextQuery })
        : await invoke<Clip[]>("recent_clips", { limit: 60 });

      setClips(nextClips);
      setSelectedIndex((index) => clamp(index, 0, Math.max(nextClips.length - 1, 0)));
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setLoading(false);
    }
  }

  async function pasteSelected() {
    const clip = clips[selectedIndex];
    if (!clip) return;
    await pasteClip(clip.id);
  }

  async function pasteClip(id: number) {
    setError(null);
    try {
      await invoke("paste_clip", { id });
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  }

  async function togglePin(id: number) {
    try {
      await invoke("toggle_pin", { id });
      await refresh(query);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  }

  function handleKeyDown(event: React.KeyboardEvent) {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setSelectedIndex((index) => clamp(index + 1, 0, Math.max(clips.length - 1, 0)));
    }

    if (event.key === "ArrowUp") {
      event.preventDefault();
      setSelectedIndex((index) => clamp(index - 1, 0, Math.max(clips.length - 1, 0)));
    }

    if (event.key === "Enter") {
      event.preventDefault();
      void pasteSelected();
    }

    if (event.key === "Escape") {
      event.preventDefault();
      void invoke("hide_window");
    }
  }

  const selectedClip = clips[selectedIndex] ?? null;

  return (
    <main className="app" onKeyDown={handleKeyDown}>
      <div className="search">
        <input
          ref={inputRef}
          value={query}
          autoFocus
          spellCheck={false}
          placeholder="Search clipboard…"
          onChange={(e) => setQuery(e.currentTarget.value)}
        />
        <span className="hint">
          {navigator.platform.toLowerCase().includes("mac") ? "Cmd" : "Ctrl"} Shift V
        </span>
      </div>

      {error ? <div className="error">{error}</div> : null}

      <div className="results">
        {loading ? (
          <div className="empty">Loading…</div>
        ) : clips.length === 0 ? (
          <div className="empty">
            {query.trim() ? "No matching clips" : "Copy something to get started"}
          </div>
        ) : (
          clips.map((clip, index) => (
            <button
              key={clip.id}
              className={`row ${index === selectedIndex ? "selected" : ""}`}
              type="button"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                setSelectedIndex(index);
                void pasteClip(clip.id);
              }}
            >
              <div className="row-text">{singleLine(clip.content)}</div>
              <div className="row-meta">
                {clip.app_source ? <span>{clip.app_source}</span> : null}
                <span>{labelFor(clip.content_type)}</span>
                <span>{relativeTime(clip.created_at)}</span>
                {clip.pinned ? <span className="pin">Pinned</span> : null}
              </div>
            </button>
          ))
        )}
      </div>

      {selectedClip && (
        <aside className="preview">
          <div className="preview-header">
            <span className="preview-type">{labelFor(selectedClip.content_type)}</span>
            <button type="button" onClick={() => void togglePin(selectedClip.id)}>
              {selectedClip.pinned ? "Unpin" : "Pin"}
            </button>
          </div>
          <PreviewContent clip={selectedClip} />
          <div className="preview-footer">
            <span>{selectedClip.app_source ?? "Unknown source"}</span>
            <span>{formatDate(selectedClip.created_at)}</span>
          </div>
        </aside>
      )}
    </main>
  );
}

function PreviewContent({ clip }: { clip: Clip }) {
  if (clip.content_type === "color") {
    return (
      <div className="preview-body">
        <div
          className="swatch"
          style={{ backgroundColor: clip.content.trim() }}
        />
        <code>{clip.content.trim()}</code>
      </div>
    );
  }

  if (clip.content_type === "url") {
    return (
      <div className="preview-body">
        <a href={clip.content} target="_blank" rel="noreferrer">
          {clip.content}
        </a>
      </div>
    );
  }

  if (clip.content_type === "code") {
    return (
      <pre className="preview-body code">{clip.content}</pre>
    );
  }

  return <div className="preview-body text">{clip.content}</div>;
}

function clamp(value: number, min: number, max: number) {
  return Math.min(Math.max(value, min), max);
}

function singleLine(content: string) {
  return content.replace(/\s+/g, " ").trim();
}

function labelFor(type: string) {
  const labels: Record<string, string> = {
    text: "Text",
    url: "URL",
    code: "Code",
    color: "Color",
    file: "File",
    image: "Image",
  };
  return labels[type] ?? type;
}

function relativeTime(unix: number) {
  const delta = Math.max(0, Math.floor(Date.now() / 1000) - unix);
  if (delta < 60) return "now";
  if (delta < 3600) return `${Math.floor(delta / 60)}m ago`;
  if (delta < 86400) return `${Math.floor(delta / 3600)}h ago`;
  return `${Math.floor(delta / 86400)}d ago`;
}

function formatDate(unix: number) {
  return new Intl.DateTimeFormat(undefined, {
    dateStyle: "medium",
    timeStyle: "short",
  }).format(new Date(unix * 1000));
}

export default App;
