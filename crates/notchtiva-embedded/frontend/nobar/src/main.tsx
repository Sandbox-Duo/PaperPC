import React, { useEffect, useMemo, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

interface NoBarApp {
  id: string;
  name: string;
  target: string;
  icon?: string | null;
  builtin?: string | null;
}

interface NoBarSettings {
  enabled: boolean;
  side: string;
  width: number;
  height: number;
  font_family: string;
  font_size: number;
  require_fullscreen: boolean;
  edge_trigger_px: number;
  apps: NoBarApp[];
}

interface EmbeddedSettings {
  notchtiva: unknown;
  nobar: NoBarSettings;
}

const DEFAULT_NOBAR: NoBarSettings = {
  enabled: false,
  side: 'right',
  width: 280,
  height: 560,
  font_family: 'Segoe UI',
  font_size: 14,
  require_fullscreen: false,
  edge_trigger_px: 24,
  apps: [],
};

function BuiltinIcon({ kind }: { kind?: string | null }) {
  if (kind === 'trash') {
    return (
      <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
        <path d="M4 7h16" />
        <path d="M9 7V5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2" />
        <path d="M6.5 7l.9 11.1A2 2 0 0 0 9.4 20h5.2a2 2 0 0 0 2-1.9L17.5 7" />
        <path d="M10 11v5M14 11v5" />
      </svg>
    );
  }
  if (kind === 'last_screenshot') {
    return (
      <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
        <rect x="3" y="5" width="18" height="14" rx="2.5" />
        <circle cx="12" cy="12" r="3.2" />
        <path d="M7 5l1.2-2h7.6L17 5" />
      </svg>
    );
  }
  return (
    <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
      <rect x="4" y="4" width="6.5" height="6.5" rx="1.6" />
      <rect x="13.5" y="4" width="6.5" height="6.5" rx="1.6" />
      <rect x="4" y="13.5" width="6.5" height="6.5" rx="1.6" />
      <rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.6" />
    </svg>
  );
}

function App() {
  const [settings, setSettings] = useState<NoBarSettings>(DEFAULT_NOBAR);
  const [status, setStatus] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [dragOver, setDragOver] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];
    invoke<EmbeddedSettings>('get_embedded_settings')
      .then((all) => {
        if (!disposed && all?.nobar) setSettings(all.nobar);
      })
      .catch(() => {});
    listen<NoBarSettings>('nobar://settings', (event) => {
      if (event.payload) setSettings(event.payload);
    }).then((fn) => (disposed ? fn() : unlisteners.push(fn)));
    listen<{ paths: string[]; x: number; y: number }>('nobar://files-dropped', (event) => {
      const paths = event.payload?.paths ?? [];
      if (!paths.length) return;
      setDragOver(false);
      setError(null);
      setBusy('trash');
      invoke('nobar_trash_paths', { paths })
        .then(() => setStatus(`${paths.length} item(ns) movido(s) para a lixeira`))
        .catch((reason) => setError(String(reason)))
        .finally(() => setBusy(null));
    }).then((fn) => (disposed ? fn() : unlisteners.push(fn)));
    listen('nobar://files-over', () => setDragOver(true)).then((fn) =>
      disposed ? fn() : unlisteners.push(fn),
    );
    listen('nobar://files-leave', () => setDragOver(false)).then((fn) =>
      disposed ? fn() : unlisteners.push(fn),
    );
    return () => {
      disposed = true;
      unlisteners.forEach((fn) => fn());
    };
  }, []);

  useEffect(() => {
    if (!status) return;
    const timer = window.setTimeout(() => setStatus(null), 3600);
    return () => window.clearTimeout(timer);
  }, [status]);

  const builtinApps = useMemo(
    () => settings.apps.filter((app) => app.builtin),
    [settings.apps],
  );
  const otherApps = useMemo(
    () => settings.apps.filter((app) => !app.builtin),
    [settings.apps],
  );

  const runApp = async (app: NoBarApp) => {
    setError(null);
    setStatus(null);
    setBusy(app.id);
    try {
      if (app.builtin === 'trash') {
        await invoke('nobar_launch', { target: 'shell:RecycleBinFolder' });
      } else if (app.builtin === 'last_screenshot') {
        const path = await invoke<string>('nobar_open_last_screenshot');
        setStatus(`Aberto: ${path}`);
      } else if (app.target.trim()) {
        await invoke('nobar_launch', { target: app.target.trim() });
      } else {
        throw new Error(`A aplicação '${app.name}' não tem destino configurado`);
      }
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  const emptyTrash = async (event: React.MouseEvent) => {
    event.preventDefault();
    if (!window.confirm('Esvaziar a lixeira?')) return;
    setError(null);
    setStatus(null);
    setBusy('trash-empty');
    try {
      await invoke('nobar_empty_trash');
      setStatus('Lixeira esvaziada');
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(null);
    }
  };

  const renderTile = (app: NoBarApp) => {
    const isTrash = app.builtin === 'trash';
    const isBuiltinShot = app.builtin === 'last_screenshot';
    return (
      <button
        key={app.id}
        type="button"
        className={`nobar-app ${isTrash ? 'trash' : ''} ${isBuiltinShot ? 'shot' : ''} ${
          busy === app.id ? 'busy' : ''
        } ${dragOver && isTrash ? 'drop-target' : ''}`}
        onClick={() => runApp(app)}
        onContextMenu={isTrash ? emptyTrash : (event) => event.preventDefault()}
        title={
          isTrash
            ? 'Clique para abrir a lixeira; botão direito para esvaziar; larga ficheiros aqui'
            : app.target || app.name
        }
      >
        <span className="nobar-icon">
          {app.icon ? app.icon : <BuiltinIcon kind={app.builtin} />}
        </span>
        <span className="nobar-label">{app.name}</span>
        {isTrash && <span className="nobar-badge">Largar</span>}
      </button>
    );
  };

  return (
    <div
      className={`nobar-root ${dragOver ? 'drag-over' : ''} side-${settings.side === 'left' ? 'left' : 'right'}`}
      style={{
        fontFamily: settings.font_family || 'Segoe UI',
        fontSize: `${settings.font_size || 14}px`,
      }}
    >
      <div className="nobar-glow" />
      <header className="nobar-header">
        <div className="nobar-brand">
          <span className="nobar-dot" />
          <div>
            <div className="nobar-title">WindowsNoBarHelper</div>
            <div className="nobar-subtitle">Atalhos rápidos na borda</div>
          </div>
        </div>
        <span className="nobar-pill">LIVE</span>
      </header>

      <section className="nobar-section">
        <div className="nobar-section-title">SISTEMA</div>
        <div className="nobar-grid">{builtinApps.map(renderTile)}</div>
      </section>

      <section className="nobar-section nobar-grow">
        <div className="nobar-section-title">APLICAÇÕES</div>
        <div className="nobar-grid nobar-scroll">
          {otherApps.map(renderTile)}
          {!otherApps.length && (
            <div className="nobar-empty">Adiciona aplicações no ficheiro Lua do PaperPC.</div>
          )}
        </div>
      </section>

      <footer className={`nobar-footer ${error ? 'error' : status ? 'success' : ''}`}>
        {dragOver
          ? 'Larga os ficheiros para mover para a lixeira'
          : error || status || 'Borda do ecrã · larga ficheiros para a lixeira'}
      </footer>

      {dragOver && (
        <div className="nobar-drop-overlay">
          <div className="nobar-drop-card">
            <BuiltinIcon kind="trash" />
            <strong>Larga para a lixeira</strong>
            <span>Os ficheiros são movidos com possibilidade de restaurar</span>
          </div>
        </div>
      )}
    </div>
  );
}

createRoot(document.getElementById('root')!).render(<App />);
