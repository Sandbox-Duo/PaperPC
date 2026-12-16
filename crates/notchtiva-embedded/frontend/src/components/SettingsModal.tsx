import React, { useEffect, useRef, useState } from 'react';
import {
  NotchtivaConfig,
  BarStyle,
  DEFAULT_TAB_ORDER,
  GlassFinish,
  IdleMode,
  IslandAlignment,
  IslandShape,
  MotionMode,
  PanelId,
  PrayerMethod,
  ThemeId,
  VisualizerStyle,
} from '../types';
import { THEMES } from '../lib/themes';
import { PRAYER_CITIES } from '../lib/prayer';
import { bridge } from '../lib/bridge';
import { ALL_TABS } from './DynamicIsland';
import { ChevronDownIcon, ChevronUpIcon, CloseIcon, EyeIcon } from './Icons';

interface Props {
  open: boolean;
  standalone?: boolean;
  config: NotchtivaConfig;
  displayServer: string;
  onChange: (patch: Partial<NotchtivaConfig>) => void;
  onClose: () => void;
}

type SettingsSection = 'appearance' | 'notch' | 'music' | 'wellness' | 'pages' | 'about';

const SECTIONS: Array<{ id: SettingsSection; label: string }> = [
  { id: 'appearance', label: 'Appearance' },
  { id: 'notch', label: 'Notch & Glass' },
  { id: 'music', label: 'Music & Lyrics' },
  { id: 'wellness', label: 'Prayer & Water' },
  { id: 'pages', label: 'Pages & Order' },
  { id: 'about', label: 'Keys & Signing' },
];

const BARS: Array<{ id: BarStyle; label: string }> = [
  { id: 'wave', label: 'Wave' },
  { id: 'pixels', label: 'Pixels' },
  { id: 'comet', label: 'Comet' },
  { id: 'shape', label: 'Song shape' },
  { id: 'simple', label: 'Simple' },
  { id: 'hearts', label: 'Hearts' },
];

export const SettingsModal: React.FC<Props> = ({
  open,
  standalone = false,
  config,
  displayServer,
  onChange,
  onClose,
}) => {
  const [section, setSection] = useState<SettingsSection>('appearance');
  const [autostart, setAutostart] = useState(false);
  const [maxVerticalOffset, setMaxVerticalOffset] = useState(800);
  const [dragOffset, setDragOffset] = useState({ x: 0, y: 0 });
  const dragOrigin = useRef<{ mx: number; my: number; ox: number; oy: number } | null>(null);

  useEffect(() => {
    if (!open) return;
    setDragOffset({ x: 0, y: 0 });
    bridge.getAutostart().then(setAutostart);
    bridge.getScreenBounds().then((b) => setMaxVerticalOffset(Math.max(0, b.maxVerticalOffset)));
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  useEffect(() => {
    const onMove = (e: PointerEvent) => {
      const origin = dragOrigin.current;
      if (!origin) return;
      const dx = e.clientX - origin.mx;
      const dy = e.clientY - origin.my;
      const maxX = Math.max(80, window.innerWidth * 0.36);
      const maxY = Math.max(60, window.innerHeight * 0.32);
      setDragOffset({
        x: Math.max(-maxX, Math.min(maxX, origin.ox + dx)),
        y: Math.max(-maxY, Math.min(maxY, origin.oy + dy)),
      });
    };
    const onUp = () => {
      dragOrigin.current = null;
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    return () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
    };
  }, []);

  if (!open) return null;

  const order = config.tabOrder?.length ? config.tabOrder : DEFAULT_TAB_ORDER;
  const hiddenSet = new Set(config.hiddenTabs || []);

  const moveTab = (id: PanelId, dir: -1 | 1) => {
    const idx = order.indexOf(id);
    if (idx < 0) return;
    const target = idx + dir;
    if (target < 0 || target >= order.length) return;
    const next = [...order];
    [next[idx], next[target]] = [next[target], next[idx]];
    onChange({ tabOrder: next });
  };

  const toggleTabHidden = (id: PanelId) => {
    if (id === 'music') return;
    const next = hiddenSet.has(id)
      ? order.filter((t) => t !== id && hiddenSet.has(t))
      : [...(config.hiddenTabs || []), id];
    onChange({ hiddenTabs: next });
  };

  const dialogBody = (
    <div
      className={`settings-dialog notchtiva-settings ${standalone ? 'standalone' : ''}`}
      role="dialog"
      aria-modal="true"
      aria-label="Notchtiva Settings"
      style={
        standalone
          ? undefined
          : {
              transform: `translate(${dragOffset.x.toFixed(0)}px, ${dragOffset.y.toFixed(0)}px)`,
            }
      }
      onMouseDown={(e) => e.stopPropagation()}
      onClick={(e) => e.stopPropagation()}
    >
      <aside className="settings-sidebar" aria-label="Settings categories">
        <div
          className="settings-brand-side"
          onPointerDown={
            standalone
              ? () => {
                  bridge.startWindowDrag();
                }
              : undefined
          }
        >
          <strong>Notchtiva</strong>
          <span className="settings-ver">v0.5.2</span>
        </div>
        <nav className="settings-nav">
          {SECTIONS.map((s) => (
            <button
              key={s.id}
              type="button"
              className={`settings-nav-btn ${section === s.id ? 'active' : ''}`}
              onClick={() => setSection(s.id)}
            >
              {s.label}
            </button>
          ))}
        </nav>
        <div className="settings-env-pill">{displayServer}</div>
      </aside>

      <div className="settings-main">
        <div
          className="settings-head"
          onPointerDown={(e) => {
            if ((e.target as HTMLElement).closest('button')) return;
            if (standalone) {
              bridge.startWindowDrag();
              return;
            }
            dragOrigin.current = { mx: e.clientX, my: e.clientY, ox: dragOffset.x, oy: dragOffset.y };
          }}
          title="Drag to move"
        >
          <strong className="settings-section-title">
            {SECTIONS.find((s) => s.id === section)?.label}
          </strong>
          <button type="button" className="mini-icon-btn" aria-label="Close settings" onClick={onClose}>
            <CloseIcon size={15} />
          </button>
        </div>

          <div className="settings-body">
            {section === 'appearance' && (
              <>
                <div className="setting-row">
                  <div>
                    <div className="setting-title">Quick Style Preset</div>
                    <div className="setting-desc">Switch instantly between Capsule Pill, Optical Liquid Glass, or Top Notch.</div>
                  </div>
                  <div className="seg-group">
                    <button
                      type="button"
                      aria-pressed={config.shape === 'island' && config.theme !== 'liquid-glass'}
                      onClick={() => onChange({ shape: 'island', theme: 'obsidian' })}
                    >
                      Capsule Pill
                    </button>
                    <button
                      type="button"
                      aria-pressed={config.shape === 'island' && config.theme === 'liquid-glass'}
                      onClick={() =>
                        onChange({
                          shape: 'island',
                          theme: 'liquid-glass',
                          glassFinish: 'crystal',
                        })
                      }
                    >
                      Liquid Glass
                    </button>
                    <button
                      type="button"
                      aria-pressed={config.shape === 'notch'}
                      onClick={() => onChange({ shape: 'notch', theme: 'obsidian' })}
                    >
                      Top Notch
                    </button>
                  </div>
                </div>

                <div className="setting-row">
                  <div>
                    <div className="setting-title">Shape</div>
                    <div className="setting-desc">Floating capsule pill or top bezel attached notch.</div>
                  </div>
                  <div className="seg-group">
                    {(['island', 'notch'] as IslandShape[]).map((s) => (
                      <button
                        key={s}
                        type="button"
                        aria-pressed={config.shape === s}
                        onClick={() => onChange({ shape: s })}
                      >
                        {s === 'island' ? 'Capsule' : 'Notch'}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="setting-row">
                  <div>
                    <div className="setting-title">Surface Theme</div>
                    <div className="setting-desc">Obsidian, Graphite, live Liquid Glass, or animated soft themes.</div>
                  </div>
                  <div className="seg-group">
                    {(Object.keys(THEMES) as ThemeId[]).map((tid) => (
                      <button
                        key={tid}
                        type="button"
                        aria-pressed={config.theme === tid}
                        onClick={() => onChange({ theme: tid })}
                      >
                        {THEMES[tid].label}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="setting-row">
                  <div>
                    <div className="setting-title">Liquid Glass Finish</div>
                    <div className="setting-desc">Tune optical clarity, frost diffusion, and tint depth.</div>
                  </div>
                  <div className="seg-group">
                    {(['crystal', 'frosted', 'smoked'] as GlassFinish[]).map((fin) => (
                      <button
                        key={fin}
                        type="button"
                        aria-pressed={config.glassFinish === fin}
                        onClick={() => onChange({ glassFinish: fin, theme: 'liquid-glass' })}
                      >
                        {fin[0].toUpperCase() + fin.slice(1)}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="setting-row">
                  <div>
                    <div className="setting-title">Alignment</div>
                    <div className="setting-desc">Monitor edge placement.</div>
                  </div>
                  <div className="seg-group">
                    {(['left', 'center', 'right'] as IslandAlignment[]).map((al) => (
                      <button
                        key={al}
                        type="button"
                        aria-pressed={config.alignment === al}
                        onClick={() => onChange({ alignment: al })}
                      >
                        {al[0].toUpperCase() + al.slice(1)}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="setting-row">
                  <div>
                    <div className="setting-title">
                      Vertical Position ({Math.min(maxVerticalOffset, Math.max(0, config.verticalOffsetPx ?? 0))} px
                      {(config.verticalOffsetPx ?? 0) <= 0
                        ? ' · Top edge'
                        : (config.verticalOffsetPx ?? 0) >= maxVerticalOffset
                          ? ' · Bottom edge'
                          : ''}
                      )
                    </div>
                    <div className="setting-desc">
                      Move island up or down within screen limits, or restore the default top placement.
                    </div>
                  </div>
                  <div className="setting-inline-controls">
                    <button
                      type="button"
                      className="chip-btn"
                      aria-label="Move island up"
                      disabled={(config.verticalOffsetPx ?? 0) <= 0}
                      onClick={() =>
                        onChange({
                          verticalOffsetPx: Math.max(0, (config.verticalOffsetPx ?? 0) - 24),
                        })
                      }
                    >
                      Up
                    </button>
                    <input
                      type="range"
                      min={0}
                      max={Math.max(1, maxVerticalOffset)}
                      value={Math.min(maxVerticalOffset, Math.max(0, config.verticalOffsetPx ?? 0))}
                      aria-label="Vertical screen position in pixels"
                      onChange={(e) =>
                        onChange({
                          verticalOffsetPx: Math.min(maxVerticalOffset, Math.max(0, Number(e.target.value))),
                        })
                      }
                    />
                    <button
                      type="button"
                      className="chip-btn"
                      aria-label="Move island down"
                      disabled={(config.verticalOffsetPx ?? 0) >= maxVerticalOffset}
                      onClick={() =>
                        onChange({
                          verticalOffsetPx: Math.min(maxVerticalOffset, (config.verticalOffsetPx ?? 0) + 24),
                        })
                      }
                    >
                      Down
                    </button>
                    <button
                      type="button"
                      className={`chip-btn ${(config.verticalOffsetPx ?? 0) === 0 ? '' : 'primary'}`}
                      disabled={(config.verticalOffsetPx ?? 0) === 0 && config.alignment === 'center'}
                      onClick={() => onChange({ verticalOffsetPx: 0, alignment: 'center' })}
                    >
                      Default
                    </button>
                  </div>
                </div>

                <div className="setting-row">
                  <div>
                    <div className="setting-title">Motion & Scale ({Math.round(config.scale * 100)}%)</div>
                    <div className="setting-desc">Spring physics responsiveness and island size.</div>
                  </div>
                  <div className="setting-inline-controls">
                    <div className="seg-group">
                      {(['fluid', 'balanced', 'battery'] as MotionMode[]).map((m) => (
                        <button
                          key={m}
                          type="button"
                          aria-pressed={config.motion === m}
                          onClick={() => onChange({ motion: m })}
                        >
                          {m[0].toUpperCase() + m.slice(1)}
                        </button>
                      ))}
                    </div>
                    <input
                      type="range"
                      min={85}
                      max={115}
                      value={Math.round(config.scale * 100)}
                      aria-label="Island scale percentage"
                      onChange={(e) => onChange({ scale: Number(e.target.value) / 100 })}
                    />
                  </div>
                </div>
              </>
            )}

            {section === 'notch' && (
              <>
                <div className="setting-row">
                  <div>
                    <div className="setting-title">Idle Pill Style</div>
                    <div className="setting-desc">
                      Sensor shows camera dot + time; Clock shows progress ring; Mascot shows blinking eyes; Minimal hides thin.
                    </div>
                  </div>
                  <div className="seg-group">
                    {(['sensor', 'clock', 'mascot', 'minimal'] as IdleMode[]).map((m) => (
                      <button
                        key={m}
                        type="button"
                        aria-pressed={config.idleMode === m}
                        onClick={() => onChange({ idleMode: m })}
                      >
                        {m[0].toUpperCase() + m.slice(1)}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="setting-row">
                  <div>
                    <div className="setting-title">Clock & Telemetry</div>
                    <div className="setting-desc">Toggle 24-hour clock format and top Game Strip telemetry.</div>
                  </div>
                  <div className="toggle-chips">
                    <button
                      type="button"
                      className={`chip-btn ${config.use24hClock ? 'primary' : ''}`}
                      aria-pressed={config.use24hClock}
                      onClick={() => onChange({ use24hClock: !config.use24hClock })}
                    >
                      24h Clock: {config.use24hClock ? 'On' : 'Off'}
                    </button>
                    <button
                      type="button"
                      className={`chip-btn ${config.gameStrip ? 'primary' : ''}`}
                      aria-pressed={config.gameStrip}
                      onClick={() => onChange({ gameStrip: !config.gameStrip })}
                    >
                      Game Strip: {config.gameStrip ? 'On' : 'Off'}
                    </button>
                  </div>
                </div>

                <div className="setting-row">
                  <div>
                    <div className="setting-title">Liquid Glass Refraction</div>
                    <div className="setting-desc">
                      On Windows 10 (2004+) & 11, Liquid Glass uses Win32 DWM exclusion + real-time GDI sampling into WebGL2 optical rim refraction. On Wayland, it falls back cleanly to dark frosted glass.
                    </div>
                  </div>
                </div>
              </>
            )}

            {section === 'music' && (
              <>
                <div className="setting-row">
                  <div>
                    <div className="setting-title">Progress Bar Style</div>
                    <div className="setting-desc">Canvas scrub indicator style in Music view.</div>
                  </div>
                  <div className="seg-group">
                    {BARS.map((b) => (
                      <button
                        key={b.id}
                        type="button"
                        aria-pressed={config.barStyle === b.id}
                        onClick={() => onChange({ barStyle: b.id })}
                      >
                        {b.label}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="setting-row">
                  <div>
                    <div className="setting-title">Collapsed Visualizer</div>
                    <div className="setting-desc">Animation next to album art while playing.</div>
                  </div>
                  <div className="seg-group">
                    {(['pixels', 'bars'] as VisualizerStyle[]).map((v) => (
                      <button
                        key={v}
                        type="button"
                        aria-pressed={config.visualizer === v}
                        onClick={() => onChange({ visualizer: v })}
                      >
                        {v === 'pixels' ? 'Pixels' : 'Bars'}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="setting-row">
                  <div>
                    <div className="setting-title">Album Glow & LRCLIB Lyrics</div>
                    <div className="setting-desc">Match card ambient lighting to album cover and fetch synced lyrics.</div>
                  </div>
                  <div className="toggle-chips">
                    <button
                      type="button"
                      className={`chip-btn ${config.albumTint ? 'primary' : ''}`}
                      aria-pressed={config.albumTint}
                      onClick={() => onChange({ albumTint: !config.albumTint })}
                    >
                      Album Tint: {config.albumTint ? 'On' : 'Off'}
                    </button>
                    <button
                      type="button"
                      className={`chip-btn ${config.enableLyrics ? 'primary' : ''}`}
                      aria-pressed={config.enableLyrics}
                      onClick={() => onChange({ enableLyrics: !config.enableLyrics })}
                    >
                      Lyrics (LRCLIB): {config.enableLyrics ? 'On' : 'Off'}
                    </button>
                  </div>
                </div>
              </>
            )}

            {section === 'wellness' && (
              <>
                <div className="setting-row">
                  <div>
                    <div className="setting-title">Prayer City & Method</div>
                    <div className="setting-desc">Calculated offline locally from solar elevation.</div>
                  </div>
                  <div className="setting-inline-controls">
                    <select
                      className="compact-select"
                      aria-label="Prayer city setting"
                      value={config.prayerCity}
                      onChange={(e) => onChange({ prayerCity: e.target.value })}
                    >
                      {PRAYER_CITIES.map((c) => (
                        <option key={c.name} value={c.name}>
                          {c.name}
                        </option>
                      ))}
                    </select>
                    <div className="seg-group">
                      {(['Kemenag', 'MWL', 'ISNA'] as PrayerMethod[]).map((m) => (
                        <button
                          key={m}
                          type="button"
                          aria-pressed={config.prayerMethod === m}
                          onClick={() => onChange({ prayerMethod: m })}
                        >
                          {m}
                        </button>
                      ))}
                    </div>
                  </div>
                </div>

                <div className="setting-row">
                  <div>
                    <div className="setting-title">Water Goal & Reminders</div>
                    <div className="setting-desc">Daily hydration target and per-click bottle size.</div>
                  </div>
                  <div className="setting-inline-controls">
                    <div className="seg-group">
                      {[1500, 2000, 2500].map((ml) => (
                        <button
                          key={ml}
                          type="button"
                          aria-pressed={config.waterGoalMl === ml}
                          onClick={() => onChange({ waterGoalMl: ml })}
                        >
                          {(ml / 1000).toFixed(1)} L
                        </button>
                      ))}
                    </div>
                    <div className="seg-group">
                      {[200, 250, 350].map((g) => (
                        <button
                          key={g}
                          type="button"
                          aria-pressed={config.waterGlassMl === g}
                          onClick={() => onChange({ waterGlassMl: g })}
                        >
                          +{g}ml
                        </button>
                      ))}
                    </div>
                  </div>
                </div>
              </>
            )}

            {section === 'pages' && (
              <div className="pages-order-list">
                {order.map((id, idx) => {
                  const meta = ALL_TABS.find((t) => t.id === id);
                  if (!meta) return null;
                  const isHidden = hiddenSet.has(id);
                  return (
                    <div key={id} className="page-order-row">
                      <span className={`page-order-name ${isHidden ? 'muted' : ''}`}>{meta.label}</span>
                      <div className="row-actions">
                        <button
                          type="button"
                          className="mini-icon-btn"
                          disabled={idx === 0}
                          aria-label={`Move ${meta.label} up`}
                          onClick={() => moveTab(id, -1)}
                        >
                          <ChevronUpIcon size={13} />
                        </button>
                        <button
                          type="button"
                          className="mini-icon-btn"
                          disabled={idx === order.length - 1}
                          aria-label={`Move ${meta.label} down`}
                          onClick={() => moveTab(id, 1)}
                        >
                          <ChevronDownIcon size={13} />
                        </button>
                        <button
                          type="button"
                          className={`mini-icon-btn ${!isHidden ? 'active' : ''}`}
                          disabled={id === 'music'}
                          aria-label={isHidden ? `Show ${meta.label}` : `Hide ${meta.label}`}
                          title={id === 'music' ? 'Music stays visible' : isHidden ? 'Show tab' : 'Hide tab'}
                          onClick={() => toggleTabHidden(id)}
                        >
                          <EyeIcon size={13} off={isHidden} />
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}

            {section === 'about' && (
              <>
                <div className="setting-row">
                  <div>
                    <div className="setting-title">Run on Windows Startup</div>
                    <div className="setting-desc">
                      Automatically launch Notchtiva when you sign in to Windows (HKCU Run registry).
                    </div>
                  </div>
                  <button
                    type="button"
                    className={`chip-btn ${autostart ? 'primary' : ''}`}
                    aria-pressed={autostart}
                    onClick={() => {
                      const next = !autostart;
                      bridge.setAutostart(next).then(setAutostart);
                    }}
                  >
                    {autostart ? 'Enabled' : 'Disabled'}
                  </button>
                </div>
                <div className="setting-row">
                  <div>
                    <div className="setting-title">Global Hotkeys</div>
                    <div className="setting-desc">
                      Ctrl+Alt+N (Expand/Collapse) · Ctrl+Alt+M (Mic Mute) · Ctrl+Alt+P (Play/Pause) · Ctrl+Alt+H (Hide/Restore)
                    </div>
                  </div>
                </div>
                <div className="setting-row">
                  <div>
                    <div className="setting-title">Windows SmartScreen & Distribution</div>
                    <div className="setting-desc">
                      Unsigned local builds trigger Windows SmartScreen on new PCs because Windows checks Authenticode certificate reputation rather than app licenses. To distribute publicly without warnings, sign the EXE/MSI via Azure Trusted Signing / SignPath or publish as Microsoft Store MSIX.
                    </div>
                  </div>
                </div>
              </>
            )}
          </div>
        </div>
      </div>
  );

  if (standalone) {
    return <div className="settings-standalone-root">{dialogBody}</div>;
  }

  return (
    <div className="settings-backdrop" onMouseDown={onClose}>
      {dialogBody}
    </div>
  );
};
