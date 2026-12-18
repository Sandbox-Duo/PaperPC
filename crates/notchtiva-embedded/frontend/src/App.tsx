import React, { useCallback, useEffect, useState } from 'react';
import {
  AgentStatus,
  AppShortcut,
  NotchtivaConfig,
  AudioState,
  ClipboardEntry,
  ControlsState,
  DEFAULT_TAB_ORDER,
  LanShareState,
  MediaInfo,
  PanelId,
  PinnedSite,
  ReminderItem,
  ShelfFile,
  SystemStats,
  TodoItem,
  WaterLog,
} from './types';
import { bridge, isTauriRuntime } from './lib/bridge';
import { AlbumPalette, extractAlbumPalette } from './lib/themes';
import { computePrayerSnapshot } from './lib/prayer';
import { DynamicIsland } from './components/DynamicIsland';
import { SettingsModal } from './components/SettingsModal';

const DEFAULT_CONFIG: NotchtivaConfig = {
  shape: 'island',
  alignment: 'center',
  verticalOffsetPx: 0,
  idleMode: 'clock',
  scale: 1,
  theme: 'obsidian',
  glassFinish: 'crystal',
  barStyle: 'wave',
  visualizer: 'bars',
  motion: 'fluid',
  albumTint: true,
  gameStrip: false,
  enableLyrics: true,
  enableWeather: false,
  weatherCity: 'Jakarta',
  use24hClock: true,
  hiddenTabs: [],
  tabOrder: DEFAULT_TAB_ORDER,
  prayerCity: 'Jakarta',
  prayerMethod: 'Kemenag',
  prayerPauseMedia: true,
  waterGoalMl: 1500,
  waterGlassMl: 250,
  waterReminderOn: false,
  previewWallpaper: 'bloom',
  appSearchEnabled: true,
  appSearchDesktop: true,
  appSearchProgramFiles: true,
  appSearchCRoot: true,
  appSearchBackground: '#17191f',
  appSearchText: '#f5f6fa',
  appSearchAccent: '#79a8ff',
};

const DEFAULT_SITES: PinnedSite[] = [
  { id: 's_ytm', name: 'YT Music', url: 'https://music.youtube.com' },
  { id: 's_yt', name: 'YouTube', url: 'https://www.youtube.com' },
  { id: 's_dev', name: 'Localhost', url: 'http://localhost:3000' },
];

function todayDateKey(): string {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

function playSoftAlertChime(): void {
  try {
    const AudioCtx = window.AudioContext || (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!AudioCtx) return;
    const ctx = new AudioCtx();
    const t = ctx.currentTime;
    [587.33, 880].forEach((freq, idx) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'sine';
      osc.frequency.value = freq;
      const start = t + idx * 0.14;
      gain.gain.setValueAtTime(0.001, start);
      gain.gain.linearRampToValueAtTime(0.055, start + 0.02);
      gain.gain.exponentialRampToValueAtTime(0.001, start + 0.34);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(start);
      osc.stop(start + 0.36);
    });
    window.setTimeout(() => {
      ctx.close().catch(() => {});
    }, 800);
  } catch {
    // Ignore blocked audio contexts before user gesture.
  }
}

function loadJson<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    return raw ? { ...fallback, ...JSON.parse(raw) } : fallback;
  } catch {
    return fallback;
  }
}

function loadList<T>(key: string, fallback: T[]): T[] {
  try {
    const raw = localStorage.getItem(key);
    return raw ? JSON.parse(raw) : fallback;
  } catch {
    return fallback;
  }
}

function loadWaterLog(): WaterLog {
  const key = todayDateKey();
  try {
    const raw = localStorage.getItem('notchtiva.water') || localStorage.getItem('atoll.water');
    if (raw) {
      const parsed = JSON.parse(raw) as WaterLog;
      if (parsed.dateKey === key) return parsed;
    }
  } catch {
    // Ignore storage read errors.
  }
  return { dateKey: key, totalMl: 0, hourlyMl: {} };
}

function sameMedia(a: MediaInfo, b: MediaInfo, checkPos: boolean): boolean {
  return (
    a.hasSession === b.hasSession &&
    a.isPlaying === b.isPlaying &&
    a.title === b.title &&
    a.artist === b.artist &&
    a.album === b.album &&
    (a.artworkKey || '') === (b.artworkKey || '') &&
    a.artworkDataUrl === b.artworkDataUrl &&
    a.durationSec === b.durationSec &&
    (!checkPos || Math.abs(a.positionSec - b.positionSec) < 1.25)
  );
}

function sameAudio(a: AudioState, b: AudioState): boolean {
  return (
    Math.abs(a.masterVolume - b.masterVolume) < 0.002 &&
    a.masterMuted === b.masterMuted &&
    a.micMuted === b.micMuted &&
    a.micActive === b.micActive &&
    a.micAppName === b.micAppName &&
    a.micSupported === b.micSupported
  );
}

function sameStats(a: SystemStats, b: SystemStats): boolean {
  return (
    Math.round(a.cpuPercent) === Math.round(b.cpuPercent) &&
    a.ramUsedGb.toFixed(1) === b.ramUsedGb.toFixed(1) &&
    a.gpuPercent === b.gpuPercent &&
    a.gpuTempC === b.gpuTempC &&
    a.cpuTempC === b.cpuTempC &&
    a.batteryPercent === b.batteryPercent &&
    a.batteryCharging === b.batteryCharging
  );
}

function loadInitialConfig(): NotchtivaConfig {
  const loaded = loadJson(
    'notchtiva.config.v2',
    loadJson('atoll.config.v2', DEFAULT_CONFIG),
  ) as Omit<NotchtivaConfig, 'idleMode'> & { idleMode?: string };
  if (loaded.idleMode === 'iphone') {
    loaded.idleMode = 'sensor';
  }
  return { ...DEFAULT_CONFIG, ...(loaded as Partial<NotchtivaConfig>) };
}

export const App: React.FC = () => {
  const desktop = isTauriRuntime();
  const isSettingsView =
    typeof window !== 'undefined' && new URLSearchParams(window.location.search).get('view') === 'settings';
  const [config, setConfig] = useState<NotchtivaConfig>(loadInitialConfig);
  const [expanded, setExpanded] = useState(() => isTauriRuntime() && !isSettingsView);
  const [pinnedOpen, setPinnedOpen] = useState(false);
  const [hidden, setHidden] = useState(false);
  const [activeTab, setActiveTab] = useState<PanelId>('music');
  const [splitLyrics, setSplitLyrics] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [, setClockMinute] = useState(() => {
    const d = new Date();
    return d.getHours() * 60 + d.getMinutes();
  });

  const [media, setMedia] = useState<MediaInfo>({
    hasSession: false,
    appName: '',
    title: '',
    artist: '',
    album: '',
    isPlaying: false,
    canSeek: false,
    positionSec: 0,
    durationSec: 0,
    artworkDataUrl: null,
    artworkKey: '',
    source: '',
  });
  const knownArtRef = React.useRef<{ key: string; url: string | null }>({ key: '', url: null });
  const mergeMediaArtwork = useCallback((next: MediaInfo): MediaInfo => {
    const nextKey = next.artworkKey || '';
    if (nextKey && !next.artworkDataUrl && knownArtRef.current.key === nextKey) {
      return { ...next, artworkDataUrl: knownArtRef.current.url };
    }
    knownArtRef.current = { key: nextKey, url: next.artworkDataUrl };
    return next;
  }, []);
  const [palette, setPalette] = useState<AlbumPalette | null>(null);
  const [audio, setAudio] = useState<AudioState>({
    masterVolume: 0.7,
    masterMuted: false,
    micMuted: false,
    micActive: false,
    micAppName: null,
    micSupported: true,
  });
  const [controls, setControls] = useState<ControlsState>({
    volume: 0.7,
    muted: false,
    brightness: null,
    wifiEnabled: null,
    bluetoothEnabled: null,
    keepAwake: false,
    powerMode: 'Balanced',
    capabilities: {
      brightness: false,
      wifi: false,
      bluetooth: false,
      colorPicker: false,
      snip: true,
      keepAwake: desktop,
    },
  });
  const [stats, setStats] = useState<SystemStats>({
    cpuPercent: 0,
    ramUsedGb: 0,
    ramTotalGb: 0,
    ramPercent: 0,
    cpuTempC: null,
    gpuPercent: null,
    gpuTempC: null,
    batteryPercent: null,
    batteryCharging: null,
    uptimeSec: 0,
    osLabel: desktop ? 'Desktop' : 'Browser Preview',
    displayServer: desktop ? 'Native' : 'DOM / Canvas',
  });
  const [clipboard, setClipboard] = useState<ClipboardEntry[]>([]);
  const [shelfFiles, setShelfFiles] = useState<ShelfFile[]>([]);
  const [lanState, setLanState] = useState<LanShareState>({
    running: false,
    shelfUrl: null,
    deckUrl: null,
    token: '',
    shelfQrSvg: null,
    deckQrSvg: null,
    pairedDevice: null,
    pendingDevice: null,
    error: null,
  });
  const [agents, setAgents] = useState<AgentStatus[]>([]);

  const [callSec, setCallSec] = useState(0);
  const [focusSecLeft, setFocusSecLeft] = useState(25 * 60);
  const [focusRunning, setFocusRunning] = useState(false);
  const [focusRound, setFocusRound] = useState(1);
  const [previewHasMedia, setPreviewHasMedia] = useState(true);
  const [waterLog, setWaterLog] = useState<WaterLog>(loadWaterLog);
  const [reminders, setReminders] = useState<ReminderItem[]>(() =>
    loadList('notchtiva.reminders', loadList('atoll.reminders', [])),
  );
  const [notifications, setNotifications] = useState<
    Array<{ id: string; title: string; body: string; timeLabel: string }>
  >([]);
  const [todos, setTodos] = useState<TodoItem[]>(() => loadList('notchtiva.todos', loadList('atoll.todos', [])));
  const [pinnedSites, setPinnedSites] = useState<PinnedSite[]>(() =>
    loadList('notchtiva.sites', loadList('atoll.sites', DEFAULT_SITES)),
  );
  const [shortcuts, setShortcuts] = useState<AppShortcut[]>(() =>
    loadList('notchtiva.shortcuts', loadList('atoll.shortcuts', [])),
  );
  const [toast, setToast] = useState<{ title: string; accent?: string } | null>(null);

  const pushToast = useCallback((title: string, accent?: string) => {
    setToast({ title, accent });
    window.setTimeout(() => {
      setToast((prev) => (prev?.title === title ? null : prev));
    }, 2800);
  }, []);

  useEffect(() => {
    document.documentElement.dataset.runtime = desktop ? 'tauri' : 'browser';
    if (desktop && !isSettingsView && !localStorage.getItem('notchtiva.welcomed')) {
      localStorage.setItem('notchtiva.welcomed', '1');
      pushToast('Notchtiva ready · Hover top edge', '#F2A93B');
    }
    if (!desktop || isSettingsView) return;
    bridge.loadUserConfig().then((diskRaw) => {
      const localRaw = localStorage.getItem('notchtiva.config.v2');
      if (!localRaw && diskRaw) {
        try {
          const parsedDisk = JSON.parse(diskRaw);
          if (parsedDisk?.idleMode === 'iphone') parsedDisk.idleMode = 'sensor';
          const restored = { ...DEFAULT_CONFIG, ...parsedDisk } as NotchtivaConfig;
          localStorage.setItem('notchtiva.config.v2', JSON.stringify(restored));
          setConfig(restored);
          bridge.setOverlayPlacement(restored.alignment, restored.verticalOffsetPx ?? 0, 260 * restored.scale);
          return;
        } catch {
          // Ignore corrupt disk backup and rewrite cleanly below.
        }
      }
      if (localRaw) {
        bridge.saveUserConfig(localRaw);
      }
    });
  }, [desktop, isSettingsView, pushToast]);

  useEffect(() => {
    if (!desktop || isSettingsView) return;
    let disposed = false;
    const unlisteners: Array<() => void> = [];
    const applyLuaSettings = (payload: { notchtiva?: Record<string, unknown> } | null) => {
      const n = payload?.notchtiva;
      if (!n) return;
      setConfig((prev) => {
        const next: NotchtivaConfig = { ...prev };
        if (typeof n.scale === 'number') next.scale = Math.max(0.5, Math.min(2, n.scale));
        if (typeof n.alignment === 'string' && ['left', 'center', 'right'].includes(n.alignment)) {
          next.alignment = n.alignment as NotchtivaConfig['alignment'];
        }
        if (typeof n.offset_y === 'number') next.verticalOffsetPx = Math.max(0, n.offset_y);
        const validTabs = new Set<PanelId>(DEFAULT_TAB_ORDER);
        if (Array.isArray(n.hidden_tabs)) {
          next.hiddenTabs = n.hidden_tabs.filter(
            (id): id is PanelId => typeof id === 'string' && validTabs.has(id as PanelId),
          );
        }
        if (Array.isArray(n.tab_order) && n.tab_order.length) {
          const ordered = n.tab_order.filter(
            (id): id is PanelId => typeof id === 'string' && validTabs.has(id as PanelId),
          );
          next.tabOrder = [...ordered, ...DEFAULT_TAB_ORDER.filter((id) => !ordered.includes(id))];
        }
        if (typeof n.bar_style === 'string') next.barStyle = n.bar_style as NotchtivaConfig['barStyle'];
        if (typeof n.theme === 'string') next.theme = n.theme as NotchtivaConfig['theme'];
        if (typeof n.app_search_enabled === 'boolean') next.appSearchEnabled = n.app_search_enabled;
        if (typeof n.app_search_desktop === 'boolean') next.appSearchDesktop = n.app_search_desktop;
        if (typeof n.app_search_program_files === 'boolean') {
          next.appSearchProgramFiles = n.app_search_program_files;
        }
        if (typeof n.app_search_c_root === 'boolean') next.appSearchCRoot = n.app_search_c_root;
        if (typeof n.app_search_background === 'string') {
          next.appSearchBackground = n.app_search_background;
        }
        if (typeof n.app_search_text === 'string') next.appSearchText = n.app_search_text;
        if (typeof n.app_search_accent === 'string') next.appSearchAccent = n.app_search_accent;
        const serialized = JSON.stringify(next);
        localStorage.setItem('notchtiva.config.v2', serialized);
        bridge.saveUserConfig(serialized);
        bridge.setOverlayPlacement(next.alignment, next.verticalOffsetPx ?? 0, 260 * next.scale);
        return next;
      });
    };
    bridge.getEmbeddedSettings().then((payload) => {
      if (!disposed) applyLuaSettings(payload);
    });
    bridge
      .onEmbeddedSettingsChanged((payload) => {
        if (!disposed) applyLuaSettings(payload);
      })
      .then((fn) => (disposed ? fn() : unlisteners.push(fn)));
    return () => {
      disposed = true;
      unlisteners.forEach((fn) => fn());
    };
  }, [desktop, isSettingsView]);

  const updateConfig = useCallback((patch: Partial<NotchtivaConfig>) => {
    setConfig((prev) => {
      const next = { ...prev, ...patch };
      const serialized = JSON.stringify(next);
      localStorage.setItem('notchtiva.config.v2', serialized);
      bridge.saveUserConfig(serialized);
      if (patch.alignment !== undefined || patch.verticalOffsetPx !== undefined) {
        bridge.setOverlayPlacement(next.alignment, next.verticalOffsetPx ?? 0, 260 * next.scale);
      }
      return next;
    });
    bridge.emitEvent('notchtiva://config-changed', patch);
  }, []);

  useEffect(() => {
    localStorage.setItem('notchtiva.reminders', JSON.stringify(reminders));
  }, [reminders]);

  useEffect(() => {
    localStorage.setItem('notchtiva.todos', JSON.stringify(todos));
  }, [todos]);

  useEffect(() => {
    localStorage.setItem('notchtiva.sites', JSON.stringify(pinnedSites));
  }, [pinnedSites]);

  useEffect(() => {
    localStorage.setItem('notchtiva.shortcuts', JSON.stringify(shortcuts));
  }, [shortcuts]);

  useEffect(() => {
    localStorage.setItem('notchtiva.water', JSON.stringify(waterLog));
  }, [waterLog]);

  const refreshAll = useCallback(async () => {
    const [m, a, c, s, cb, sf, ln, ag] = await Promise.all([
      bridge.getMediaInfo(knownArtRef.current.key),
      bridge.getAudioState(),
      bridge.getControlsState(),
      bridge.getSystemStats(),
      bridge.getClipboardHistory(),
      bridge.getShelfFiles(),
      bridge.getLanShareState(),
      bridge.getAgentsStatus(),
    ]);
    setMedia(mergeMediaArtwork(m));
    setAudio(a);
    setControls(c);
    setStats(s);
    setClipboard(cb);
    setShelfFiles(sf);
    setLanState(ln);
    setAgents(ag);
  }, [mergeMediaArtwork]);

  useEffect(() => {
    if (isSettingsView) {
      bridge.getSystemStats().then(setStats);
      return;
    }
    refreshAll();
  }, [refreshAll, isSettingsView]);

  useEffect(() => {
    if (isSettingsView) return;
    const checkPos = expanded && activeTab === 'music';
    const intervalMs =
      config.motion === 'battery'
        ? 2200
        : media.isPlaying
          ? 950
          : expanded
            ? 1200
            : 1800;
    let lastAudioAt = 0;
    let lastStatsAt = 0;
    let lastExtraAt = 0;
    const statsCadence = config.gameStrip || (expanded && (activeTab === 'widgets' || activeTab === 'controls')) ? 1500 : 3000;

    const id = window.setInterval(async () => {
      const now = performance.now();
      const pollAudio = now - lastAudioAt >= 1800;
      const pollStats = now - lastStatsAt >= statsCadence;
      if (pollAudio) lastAudioAt = now;
      if (pollStats) lastStatsAt = now;

      const [m, a, s] = await Promise.all([
        bridge.getMediaInfo(knownArtRef.current.key),
        pollAudio ? bridge.getAudioState() : Promise.resolve(null),
        pollStats ? bridge.getSystemStats() : Promise.resolve(null),
      ]);
      const mergedMedia = mergeMediaArtwork(m);
      setMedia((prev) => (sameMedia(prev, mergedMedia, checkPos) ? prev : mergedMedia));
      if (a) setAudio((prev) => (sameAudio(prev, a) ? prev : a));
      if (s) setStats((prev) => (sameStats(prev, s) ? prev : s));

      if (now - lastExtraAt >= 1800) {
        lastExtraAt = now;
        if (expanded && activeTab === 'controls') {
          bridge.getControlsState().then(setControls);
        }
        if ((expanded && activeTab === 'agents') || lanState.running) {
          bridge.getLanShareState().then(setLanState);
          bridge.getAgentsStatus().then(setAgents);
        }
      }
    }, intervalMs);
    return () => clearInterval(id);
  }, [config.motion, config.gameStrip, expanded, activeTab, media.isPlaying, lanState.running, isSettingsView, mergeMediaArtwork]);

  useEffect(() => {
    if (!media.artworkDataUrl) {
      setPalette(null);
      return;
    }
    extractAlbumPalette(media.artworkDataUrl).then(setPalette);
  }, [media.artworkDataUrl]);

  useEffect(() => {
    if (!audio.micActive) {
      setCallSec(0);
      return;
    }
    const id = window.setInterval(() => setCallSec((s) => s + 1), 1000);
    return () => clearInterval(id);
  }, [audio.micActive]);

  useEffect(() => {
    if (!focusRunning) return;
    const id = window.setInterval(() => {
      setFocusSecLeft((prev) => {
        if (prev <= 1) {
          setFocusRunning(false);
          playSoftAlertChime();
          pushToast(`Focus round ${focusRound} complete`, '#F2A93B');
          return 0;
        }
        return prev - 1;
      });
    }, 1000);
    return () => clearInterval(id);
  }, [focusRunning, focusRound, pushToast]);

  // Minute scheduler: due reminders, Prayer arrival notice + auto-pause, and hourly Water reminder.
  useEffect(() => {
    let lastCheckedMinute = -1;
    const id = window.setInterval(() => {
      const nowMs = Date.now();
      reminders.forEach((r) => {
        if (!r.done && r.dueAtMs <= nowMs && r.dueAtMs > nowMs - 5500) {
          playSoftAlertChime();
          pushToast(`Reminder: ${r.title}`, '#F2A93B');
          setActiveTab('notifications');
          setExpanded(true);
        }
      });

      const d = new Date();
      const curMin = d.getHours() * 60 + d.getMinutes();
      if (curMin !== lastCheckedMinute) {
        lastCheckedMinute = curMin;
        setClockMinute(curMin);
        const prayer = computePrayerSnapshot(config.prayerCity, config.prayerMethod, d);
        if (prayer.isDueNow) {
          const hit = prayer.items.find((p) => p.minutesFromMidnight === curMin);
          if (hit) {
            pushToast(`Prayer time · ${hit.label}`, '#19B8FF');
            if (config.prayerPauseMedia && media.isPlaying) {
              bridge.controlMedia('play_pause').catch(() => {});
            }
          }
        }
        if (config.waterReminderOn && d.getMinutes() === 0 && d.getHours() >= 8 && d.getHours() <= 21) {
          pushToast('Water break · +250 ml', '#38B6FF');
        }
      }
    }, 5000);
    return () => clearInterval(id);
  }, [reminders, config.prayerCity, config.prayerMethod, config.prayerPauseMedia, config.waterReminderOn, media.isPlaying, pushToast]);

  useEffect(() => {
    let u1: (() => void) | undefined;
    let u2: (() => void) | undefined;
    let u3: (() => void) | undefined;
    let u4: (() => void) | undefined;

    let u5: (() => void) | undefined;
    let u6: (() => void) | undefined;

    bridge.listen<Partial<NotchtivaConfig>>('notchtiva://config-changed', (patch) => {
      if (!patch || typeof patch !== 'object') return;
      setConfig((prev) => {
        const next = { ...prev, ...patch };
        localStorage.setItem('notchtiva.config.v2', JSON.stringify(next));
        return next;
      });
      if (!isSettingsView && patch.idleMode !== undefined) {
        // Preview idle pill switch (including mascot welcome/farewell) immediately on the island.
        setExpanded(false);
      }
    }).then((fn) => (u5 = fn));

    if (isSettingsView) {
      return () => {
        if (u5) u5();
      };
    }

    bridge.listen<ClipboardEntry[]>('notchtiva://clipboard-updated', (items) => {
      setClipboard(items);
      if (items[0]) {
        pushToast(`Copied: ${items[0].preview.slice(0, 26)}`);
      }
    }).then((fn) => (u1 = fn));

    bridge.listen<boolean>('notchtiva://mic-toggled', (muted) => {
      setAudio((prev) => ({ ...prev, micMuted: muted }));
      pushToast(muted ? 'Microphone muted' : 'Microphone live', muted ? '#FF756B' : '#6ED18C');
    }).then((fn) => (u2 = fn));

    bridge.listen<string>('notchtiva://hotkey', (cmd) => {
      if (cmd === 'wake_expand') {
        setHidden(false);
        setExpanded(true);
        pushToast('Notchtiva active', '#F2A93B');
      } else if (cmd === 'toggle_island') {
        setHidden(false);
        setExpanded((v) => !v);
      } else if (cmd === 'toggle_hide') {
        setHidden((v) => !v);
      } else if (cmd === 'open_settings') {
        setHidden(false);
        if (desktop) {
          bridge.openSettingsWindow();
        } else {
          setSettingsOpen(true);
        }
      } else if (cmd === 'play_pause') {
        bridge.getMediaInfo(knownArtRef.current.key).then((m) => setMedia(mergeMediaArtwork(m)));
      }
    }).then((fn) => (u3 = fn));

    bridge.listen<void>('notchtiva://media-changed', () => {
      bridge.getMediaInfo(knownArtRef.current.key).then((m) => {
        const merged = mergeMediaArtwork(m);
        setMedia((prev) => (sameMedia(prev, merged, true) ? prev : merged));
      });
    }).then((fn) => (u6 = fn));

    bridge.listen<{ paths?: string[] }>('tauri://drag-drop', (payload) => {
      if (payload?.paths?.length) {
        bridge.addShelfPaths(payload.paths).then(setShelfFiles);
        setActiveTab('shelf');
        setExpanded(true);
      }
    }).then((fn) => (u4 = fn));

    return () => {
      if (u1) u1();
      if (u2) u2();
      if (u3) u3();
      if (u4) u4();
      if (u5) u5();
      if (u6) u6();
    };
  }, [pushToast, desktop, isSettingsView, mergeMediaArtwork]);

  useEffect(() => {
    bridge.setPinnedOpen(pinnedOpen || (!desktop && settingsOpen));
  }, [pinnedOpen, settingsOpen, desktop]);

  const handleDrinkWater = (ml: number) => {
    const key = todayDateKey();
    const hr = new Date().getHours();
    setWaterLog((prev) => {
      const base = prev.dateKey === key ? prev : { dateKey: key, totalMl: 0, hourlyMl: {} };
      return {
        dateKey: key,
        totalMl: base.totalMl + ml,
        hourlyMl: { ...base.hourlyMl, [hr]: (base.hourlyMl[hr] || 0) + ml },
      };
    });
    pushToast(`+${ml} ml water logged`, '#38B6FF');
  };

  const handleUndoWater = (ml: number) => {
    const key = todayDateKey();
    const hr = new Date().getHours();
    setWaterLog((prev) => {
      if (prev.dateKey !== key || prev.totalMl <= 0) return prev;
      return {
        dateKey: key,
        totalMl: Math.max(0, prev.totalMl - ml),
        hourlyMl: { ...prev.hourlyMl, [hr]: Math.max(0, (prev.hourlyMl[hr] || 0) - ml) },
      };
    });
  };

  if (isSettingsView) {
    return (
      <SettingsModal
        open
        standalone
        config={config}
        displayServer={stats.displayServer}
        onChange={updateConfig}
        onClose={() => bridge.closeSettingsWindow()}
      />
    );
  }

  return (
    <div className={`notchtiva-root ${desktop ? 'desktop-overlay' : 'browser-preview'} wp-${config.previewWallpaper}`}>
      {!desktop && (
        <div className="preview-backdrop">
          <div className="preview-status-bar">
            <span className="preview-brand">Notchtiva</span>
            <span className="preview-env-badge">Browser Preview (Desktop IPC inactive)</span>
          </div>
          <div className="preview-bottom-bar">
            <div className="preview-quick-actions">
              <button type="button" className="chip-btn" onClick={() => setExpanded((v) => !v)}>
                {expanded ? 'Collapse Island' : 'Expand Island'}
              </button>
              <button type="button" className="chip-btn" onClick={() => setSettingsOpen(true)}>
                Settings
              </button>
              <button
                type="button"
                className="chip-btn"
                onClick={() =>
                  updateConfig(
                    config.theme === 'liquid-glass'
                      ? { shape: 'island', theme: 'obsidian', idleMode: 'sensor' }
                      : { shape: 'island', theme: 'liquid-glass', idleMode: 'sensor' },
                  )
                }
              >
                {config.theme === 'liquid-glass' ? 'Style: Liquid Glass' : 'Style: Capsule Pill'}
              </button>
              <button
                type="button"
                className="chip-btn"
                onClick={() =>
                  updateConfig({
                    shape: config.shape === 'island' ? 'notch' : 'island',
                  })
                }
              >
                Shape: {config.shape === 'island' ? 'Island' : 'Notch'}
              </button>
              <button
                type="button"
                className="chip-btn"
                onClick={() =>
                  updateConfig({
                    previewWallpaper:
                      config.previewWallpaper === 'aurora'
                        ? 'bloom'
                        : config.previewWallpaper === 'bloom'
                          ? 'snow'
                          : 'aurora',
                  })
                }
              >
                Wallpaper: {config.previewWallpaper}
              </button>
              <button
                type="button"
                className="chip-btn"
                onClick={() => {
                  const next = !previewHasMedia;
                  setPreviewHasMedia(next);
                  bridge.setPreviewHasMedia(next);
                  bridge.getMediaInfo().then(setMedia);
                }}
              >
                {previewHasMedia ? 'Media: On' : 'Idle: Mascot'}
              </button>
            </div>
            <div className="preview-desk-hint">
              Hover the top notch to expand. Test Liquid Glass over wallpapers, split Lyrics, Prayer Sun Arc, Water tracker, or Mascot resting eyes.
            </div>
          </div>
        </div>
      )}

      <DynamicIsland
        config={config}
        expanded={expanded}
        pinnedOpen={pinnedOpen}
        hidden={hidden}
        activeTab={activeTab}
        splitLyrics={splitLyrics}
        media={media}
        audio={audio}
        controls={controls}
        stats={stats}
        clipboard={clipboard}
        shelfFiles={shelfFiles}
        lanState={lanState}
        agents={agents}
        palette={palette}
        callSec={callSec}
        focusSecLeft={focusSecLeft}
        focusRunning={focusRunning}
        focusRound={focusRound}
        waterLog={waterLog}
        reminders={reminders}
        notifications={notifications}
        todos={todos}
        pinnedSites={pinnedSites}
        shortcuts={shortcuts}
        toast={toast}
        settingsOpen={settingsOpen}
        onExpandChange={(open) => {
          setExpanded(open);
          if (!open) setPinnedOpen(false);
        }}
        onSetPinned={(pinned) => setPinnedOpen(pinned)}
        onSelectTab={(tab) => {
          setActiveTab(tab);
          setExpanded(true);
        }}
        onToggleSplitLyrics={() => setSplitLyrics((v) => !v)}
        onOpenSettings={() => {
          if (desktop) {
            bridge.openSettingsWindow();
          } else {
            setSettingsOpen(true);
          }
        }}
        onUpdateConfig={updateConfig}
        onMediaAction={async (action, val) => {
          try {
            await bridge.controlMedia(action, val);
            setMedia(await bridge.getMediaInfo());
            return true;
          } catch {
            setMedia(await bridge.getMediaInfo());
            return false;
          }
        }}
        onVolume={async (v) => {
          setAudio((prev) => ({ ...prev, masterVolume: v, masterMuted: false }));
          setControls((prev) => ({ ...prev, volume: v, muted: false }));
          await bridge.setMasterVolume(v);
          const [freshAudio, freshControls] = await Promise.all([
            bridge.getAudioState(),
            bridge.getControlsState(),
          ]);
          setAudio(freshAudio);
          setControls(freshControls);
        }}
        onToggleMute={async () => {
          await bridge.toggleMasterMute();
          setControls(await bridge.getControlsState());
          setAudio(await bridge.getAudioState());
        }}
        onToggleMic={async () => {
          const muted = await bridge.toggleMicMute();
          setAudio((prev) => ({ ...prev, micMuted: muted }));
          pushToast(muted ? 'Microphone muted' : 'Microphone live');
        }}
        onBrightness={async (b) => {
          await bridge.setBrightness(b);
          setControls(await bridge.getControlsState());
        }}
        onToggleRadio={async (kind) => {
          await bridge.toggleRadio(kind);
          setControls(await bridge.getControlsState());
        }}
        onToggleKeepAwake={async () => {
          const next = !controls.keepAwake;
          await bridge.setKeepAwake(next);
          setControls(await bridge.getControlsState());
          pushToast(next ? 'Keep Awake locked on' : 'Screen sleep timer restored', next ? '#F4A62A' : undefined);
        }}
        onAddSite={(name, url) =>
          setPinnedSites((prev) => [...prev, { id: `site_${Date.now()}`, name, url }])
        }
        onRemoveSite={(id) => setPinnedSites((prev) => prev.filter((s) => s.id !== id))}
        onCopyQuickResult={(val) => {
          if (navigator.clipboard?.writeText) navigator.clipboard.writeText(val).catch(() => {});
          pushToast(`Copied: ${val}`);
        }}
        onAddReminder={(title, mins) => {
          const dueAtMs = Date.now() + mins * 60000;
          setReminders((prev) => [{ id: `rem_${Date.now()}`, title, dueAtMs, done: false }, ...prev]);
          setNotifications((prev) => [
            {
              id: `notif_${Date.now()}`,
              title: 'Reminder scheduled',
              body: `${title} in ${mins}m`,
              timeLabel: new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }),
            },
            ...prev,
          ]);
        }}
        onSnoozeReminder={(id) =>
          setReminders((prev) =>
            prev.map((r) => (r.id === id ? { ...r, dueAtMs: Date.now() + 10 * 60000 } : r)),
          )
        }
        onDoneReminder={(id) =>
          setReminders((prev) => prev.map((r) => (r.id === id ? { ...r, done: true } : r)))
        }
        onClearNotifications={() => setNotifications([])}
        onToggleFocus={() => setFocusRunning((v) => !v)}
        onResetFocus={(mins, round) => {
          setFocusRunning(false);
          setFocusSecLeft(mins * 60);
          if (round != null) setFocusRound(round);
        }}
        onSelectFocusRound={(round) => {
          setFocusRunning(false);
          setFocusRound(round);
          setFocusSecLeft((round === 5 ? 15 : 25) * 60);
        }}
        onDrinkWater={handleDrinkWater}
        onUndoWater={handleUndoWater}
        onAddTodo={(text) => setTodos((prev) => [{ id: `td_${Date.now()}`, text, done: false }, ...prev])}
        onToggleTodo={(id) =>
          setTodos((prev) => prev.map((t) => (t.id === id ? { ...t, done: !t.done } : t)))
        }
        onRemoveTodo={(id) => setTodos((prev) => prev.filter((t) => t.id !== id))}
        onAddShelfPaths={(paths) => bridge.addShelfPaths(paths).then(setShelfFiles)}
        onRemoveShelfFile={(id) => bridge.removeShelfFile(id).then(setShelfFiles)}
        onClearShelfFiles={() => bridge.clearShelfFiles().then(setShelfFiles)}
        onStartLan={() => bridge.startLanShare().then(setLanState)}
        onStopLan={() => bridge.stopLanShare().then(setLanState)}
        onApprovePhone={() => bridge.approveDeckDevice().then(setLanState)}
        onDisconnectPhone={() => bridge.disconnectDeckDevice().then(setLanState)}
        onRefreshAgents={() => bridge.getAgentsStatus().then(setAgents)}
        onCopyClip={(id, fallback) => bridge.copyClipboardItem(id, fallback)}
        onPinClip={(id) => bridge.toggleClipboardPin(id).then(setClipboard)}
        onRemoveClip={(id) => bridge.removeClipboardItem(id).then(setClipboard)}
        onClearClip={() => bridge.clearClipboardUnpinned().then(setClipboard)}
        onAddPreviewClip={(txt) => bridge.addPreviewClipboard(txt).then(setClipboard)}
        onAddShortcut={(name, target) =>
          setShortcuts((prev) => [...prev, { id: `sc_${Date.now()}`, name, target }])
        }
        onRemoveShortcut={(id) => setShortcuts((prev) => prev.filter((s) => s.id !== id))}
      />

      <SettingsModal
        open={settingsOpen}
        config={config}
        displayServer={stats.displayServer}
        onChange={updateConfig}
        onClose={() => setSettingsOpen(false)}
      />
    </div>
  );
};
