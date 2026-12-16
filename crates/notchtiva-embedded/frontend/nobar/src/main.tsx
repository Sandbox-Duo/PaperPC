import React, { useEffect, useState } from 'react';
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
  width: 260,
  height: 560,
  font_family: 'Segoe UI',
  font_size: 13,
  require_fullscreen: true,
  edge_trigger_px: 8,
  apps: [],
};

function App() {
  const [settings, setSettings] = useState<NoBarSettings>(DEFAULT_NOBAR);
  const [status, setStatus] = useState<string | null>(null);
  const [dragOver, setDragOver] = useState(false);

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
      invoke('nobar_trash_paths', { paths })
        .then(() => setStatus(`${paths.length} item(ns) movido(s) para a lixeira`))
        .catch((error) => setStatus(String(error)));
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

  const runApp = async (app: NoBarApp) => {
    setStatus(null);
    try {
      if (app.builtin === 'trash') {
        await invoke('nobar_launch', { target: 'shell:RecycleBinFolder' });
      } else if (app.builtin === 'last_screenshot') {
        const path = await invoke<string>('nobar_open_last_screenshot');
        setStatus(`Aberto: ${path}`);
      } else if (app.target.trim()) {
        await invoke('nobar_launch', { target: app.target.trim() });
      }
    } catch (error) {
      setStatus(String(error));
    }
  };

  const emptyTrash = async (event: React.MouseEvent) => {
    event.preventDefault();
    if (!window.confirm('Esvaziar a lixeira?')) return;
    setStatus(null);
    try {
      await invoke('nobar_empty_trash');
      setStatus('Lixeira esvaziada');
    } catch (error) {
      setStatus(String(error));
    }
  };

  return (
    <div
      className={`nobar-root ${dragOver ? 'drag-over' : ''}`}
      style={{
        fontFamily: settings.font_family || 'Segoe UI',
        fontSize: `${settings.font_size || 13}px`,
      }}
    >
      <div className="nobar-header">
        <span className="nobar-dot" />
        <span>WindowsNoBarHelper</span>
      </div>
      <div className="nobar-apps">
        {settings.apps.map((app) => (
          <button
            key={app.id}
            type="button"
            className={`nobar-app ${app.builtin === 'trash' ? 'trash' : ''}`}
            onClick={() => runApp(app)}
            onContextMenu={
              app.builtin === 'trash'
                ? emptyTrash
                : (event) => event.preventDefault()
            }
            title={
              app.builtin === 'trash'
                ? 'Clique para abrir a lixeira; botão direito para esvaziar; larga ficheiros aqui'
                : app.target || app.name
            }
          >
            <span className="nobar-icon">{app.icon || app.name.slice(0, 1).toUpperCase()}</span>
            <span className="nobar-label">{app.name}</span>
          </button>
        ))}
      </div>
      <div className="nobar-footer">
        {dragOver ? 'Larga os ficheiros para mover para a lixeira' : status || 'Borda do ecrã · larga ficheiros para a lixeira'}
      </div>
    </div>
  );
}

createRoot(document.getElementById('root')!).render(<App />);
