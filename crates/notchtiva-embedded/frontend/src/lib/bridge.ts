import { invoke } from '@tauri-apps/api/core';
import { emit, listen, UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { createPreviewCoverSvg } from './themes';
import {
  AgentStatus,
  ApplicationSearchResponse,
  AudioState,
  BackdropFrame,
  ClipboardEntry,
  ControlsState,
  LanShareState,
  MediaInfo,
  ScreenBounds,
  ShelfFile,
  SystemStats,
} from '../types';

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

interface PreviewTrack {
  title: string;
  artist: string;
  album: string;
  durationSec: number;
  cover: string;
}

const PREVIEW_TRACKS: PreviewTrack[] = [
  {
    title: 'Neon Harbor',
    artist: 'Kavi Rao',
    album: 'Night Ferry',
    durationSec: 214,
    cover: createPreviewCoverSvg('Neon Harbor', '#E85D3F', '#39134D'),
  },
  {
    title: 'Night Train to Kyoto',
    artist: 'Mira Sol',
    album: 'Blue Platform',
    durationSec: 263,
    cover: createPreviewCoverSvg('Kyoto', '#144B8F', '#1CA6B8'),
  },
  {
    title: 'Static Bloom',
    artist: 'Juno Vale',
    album: 'Glass Garden',
    durationSec: 187,
    cover: createPreviewCoverSvg('Static Bloom', '#1B4D35', '#76C893'),
  },
];

const previewStore = {
  trackIdx: 2,
  isPlaying: true,
  hasMediaSession: true,
  posSec: 63,
  lastTick: Date.now(),
  volume: 0.72,
  muted: false,
  micMuted: false,
  micActive: false,
  brightness: 82 as number | null,
  wifi: true,
  bluetooth: true,
  keepAwake: false,
  clipboard: [] as ClipboardEntry[],
  shelf: [] as ShelfFile[],
  lanRunning: false,
  lanPaired: false,
};

function currentPreviewMedia(): MediaInfo {
  const now = Date.now();
  const dt = (now - previewStore.lastTick) / 1000;
  previewStore.lastTick = now;
  const track = PREVIEW_TRACKS[previewStore.trackIdx];
  if (previewStore.isPlaying) {
    previewStore.posSec += dt;
    if (previewStore.posSec >= track.durationSec) {
      previewStore.trackIdx = (previewStore.trackIdx + 1) % PREVIEW_TRACKS.length;
      previewStore.posSec = 0;
    }
  }
  const active = PREVIEW_TRACKS[previewStore.trackIdx];
  if (!previewStore.hasMediaSession) {
    return {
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
      source: 'Browser Preview',
    };
  }
  return {
    hasSession: true,
    appName: 'Preview Player',
    title: active.title,
    artist: active.artist,
    album: active.album,
    isPlaying: previewStore.isPlaying,
    canSeek: true,
    positionSec: previewStore.posSec,
    durationSec: active.durationSec,
    artworkDataUrl: active.cover,
    artworkKey: active.title,
    source: 'Browser Preview',
  };
}

export const bridge = {
  async getMediaInfo(knownArtworkKey?: string): Promise<MediaInfo> {
    if (!isTauriRuntime()) return currentPreviewMedia();
    return invoke<MediaInfo>('get_media_info', { knownArtworkKey: knownArtworkKey ?? null });
  },

  async controlMedia(action: 'play_pause' | 'next' | 'previous' | 'seek', seekSec?: number): Promise<void> {
    if (!isTauriRuntime()) {
      if (action === 'play_pause') previewStore.isPlaying = !previewStore.isPlaying;
      else if (action === 'next') {
        previewStore.trackIdx = (previewStore.trackIdx + 1) % PREVIEW_TRACKS.length;
        previewStore.posSec = 0;
      } else if (action === 'previous') {
        previewStore.trackIdx = (previewStore.trackIdx - 1 + PREVIEW_TRACKS.length) % PREVIEW_TRACKS.length;
        previewStore.posSec = 0;
      } else if (action === 'seek' && typeof seekSec === 'number') {
        previewStore.posSec = seekSec;
      }
      return;
    }
    await invoke('control_media', { action, seekSec: seekSec ?? null });
  },

  async getAudioState(): Promise<AudioState> {
    if (!isTauriRuntime()) {
      return {
        masterVolume: previewStore.volume,
        masterMuted: previewStore.muted,
        micMuted: previewStore.micMuted,
        micActive: previewStore.micActive,
        micAppName: previewStore.micActive ? 'Browser Preview Call' : null,
        micSupported: true,
      };
    }
    return invoke<AudioState>('get_audio_state');
  },

  async setMasterVolume(level: number): Promise<void> {
    if (!isTauriRuntime()) {
      previewStore.volume = Math.max(0, Math.min(1, level));
      previewStore.muted = false;
      return;
    }
    await invoke('set_master_volume', { level });
  },

  async toggleMasterMute(): Promise<boolean> {
    if (!isTauriRuntime()) {
      previewStore.muted = !previewStore.muted;
      return previewStore.muted;
    }
    return invoke<boolean>('toggle_master_mute');
  },

  async toggleMicMute(): Promise<boolean> {
    if (!isTauriRuntime()) {
      previewStore.micMuted = !previewStore.micMuted;
      return previewStore.micMuted;
    }
    return invoke<boolean>('toggle_mic_mute');
  },

  async getControlsState(): Promise<ControlsState> {
    if (!isTauriRuntime()) {
      return {
        volume: previewStore.volume,
        muted: previewStore.muted,
        brightness: previewStore.brightness,
        wifiEnabled: previewStore.wifi,
        bluetoothEnabled: previewStore.bluetooth,
        keepAwake: previewStore.keepAwake,
        powerMode: previewStore.keepAwake ? 'Awake Locked' : 'Balanced',
        capabilities: {
          brightness: true,
          wifi: true,
          bluetooth: true,
          colorPicker: true,
          snip: true,
          keepAwake: true,
        },
      };
    }
    return invoke<ControlsState>('get_controls_state');
  },

  async setKeepAwake(enabled: boolean): Promise<boolean> {
    if (!isTauriRuntime()) {
      previewStore.keepAwake = enabled;
      return enabled;
    }
    return invoke<boolean>('set_keep_awake', { enabled });
  },

  async openWebWindow(url: string, title?: string): Promise<void> {
    if (!isTauriRuntime()) {
      window.open(url, '_blank', 'noopener,noreferrer');
      return;
    }
    await invoke('open_web_window', { url, title: title ?? null });
  },

  async setBrightness(percent: number): Promise<void> {
    if (!isTauriRuntime()) {
      previewStore.brightness = percent;
      return;
    }
    await invoke('set_brightness', { percent });
  },

  async toggleRadio(kind: 'wifi' | 'bluetooth' | 'night_light' | 'power'): Promise<boolean> {
    if (!isTauriRuntime()) {
      if (kind === 'wifi') {
        previewStore.wifi = !previewStore.wifi;
        return previewStore.wifi;
      }
      if (kind === 'bluetooth') {
        previewStore.bluetooth = !previewStore.bluetooth;
        return previewStore.bluetooth;
      }
      return true;
    }
    return invoke<boolean>('toggle_radio', { kind });
  },

  async getSystemStats(): Promise<SystemStats> {
    if (!isTauriRuntime()) {
      return {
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
        osLabel: 'Browser Preview',
        displayServer: 'DOM / Canvas',
      };
    }
    return invoke<SystemStats>('get_system_stats');
  },

  async getClipboardHistory(): Promise<ClipboardEntry[]> {
    if (!isTauriRuntime()) return previewStore.clipboard;
    return invoke<ClipboardEntry[]>('get_clipboard_history');
  },

  async addPreviewClipboard(text: string): Promise<ClipboardEntry[]> {
    const trimmed = text.trim();
    if (!trimmed) return previewStore.clipboard;
    const kind = trimmed.startsWith('http://') || trimmed.startsWith('https://') ? 'link' : 'text';
    previewStore.clipboard = [
      {
        id: `cb_${Date.now()}`,
        kind,
        preview: trimmed.slice(0, 140),
        content: trimmed,
        imageDataUrl: null,
        createdAtMs: Date.now(),
        pinned: false,
      },
      ...previewStore.clipboard,
    ];
    return previewStore.clipboard;
  },

  async toggleClipboardPin(id: string): Promise<ClipboardEntry[]> {
    if (!isTauriRuntime()) {
      previewStore.clipboard = previewStore.clipboard.map((c) =>
        c.id === id ? { ...c, pinned: !c.pinned } : c,
      );
      return previewStore.clipboard;
    }
    return invoke<ClipboardEntry[]>('toggle_clipboard_pin', { id });
  },

  async removeClipboardItem(id: string): Promise<ClipboardEntry[]> {
    if (!isTauriRuntime()) {
      previewStore.clipboard = previewStore.clipboard.filter((c) => c.id !== id);
      return previewStore.clipboard;
    }
    return invoke<ClipboardEntry[]>('remove_clipboard_item', { id });
  },

  async clearClipboardUnpinned(): Promise<ClipboardEntry[]> {
    if (!isTauriRuntime()) {
      previewStore.clipboard = previewStore.clipboard.filter((c) => c.pinned);
      return previewStore.clipboard;
    }
    return invoke<ClipboardEntry[]>('clear_clipboard_unpinned');
  },

  async copyClipboardItem(id: string, fallbackText?: string): Promise<void> {
    if (!isTauriRuntime()) {
      if (fallbackText && navigator.clipboard) {
        await navigator.clipboard.writeText(fallbackText).catch(() => {});
      }
      return;
    }
    await invoke('copy_clipboard_item', { id });
  },

  async getShelfFiles(): Promise<ShelfFile[]> {
    if (!isTauriRuntime()) return previewStore.shelf;
    return invoke<ShelfFile[]>('get_shelf_files');
  },

  async addShelfPaths(paths: string[]): Promise<ShelfFile[]> {
    if (!isTauriRuntime()) {
      const next = paths
        .filter((p) => p.trim())
        .map((p, idx) => ({
          id: `sf_${Date.now()}_${idx}`,
          name: p.split(/[\\/]/).pop() || p,
          path: p,
          sizeBytes: 0,
          mime: 'application/octet-stream',
          addedAtMs: Date.now(),
        }));
      previewStore.shelf = [...next, ...previewStore.shelf];
      return previewStore.shelf;
    }
    return invoke<ShelfFile[]>('add_shelf_files', { paths });
  },

  async removeShelfFile(id: string): Promise<ShelfFile[]> {
    if (!isTauriRuntime()) {
      previewStore.shelf = previewStore.shelf.filter((f) => f.id !== id);
      return previewStore.shelf;
    }
    return invoke<ShelfFile[]>('remove_shelf_file', { id });
  },

  async clearShelfFiles(): Promise<ShelfFile[]> {
    if (!isTauriRuntime()) {
      previewStore.shelf = [];
      return [];
    }
    return invoke<ShelfFile[]>('clear_shelf_files');
  },

  async startLanShare(): Promise<LanShareState> {
    if (!isTauriRuntime()) {
      previewStore.lanRunning = true;
      return {
        running: true,
        shelfUrl: null,
        deckUrl: null,
        token: 'preview',
        shelfQrSvg: null,
        deckQrSvg: null,
        pairedDevice: null,
        pendingDevice: null,
        error: 'LAN Wi-Fi server starts in the Tauri desktop app.',
      };
    }
    return invoke<LanShareState>('start_lan_share');
  },

  async stopLanShare(): Promise<LanShareState> {
    if (!isTauriRuntime()) {
      previewStore.lanRunning = false;
      return {
        running: false,
        shelfUrl: null,
        deckUrl: null,
        token: '',
        shelfQrSvg: null,
        deckQrSvg: null,
        pairedDevice: null,
        pendingDevice: null,
        error: null,
      };
    }
    return invoke<LanShareState>('stop_lan_share');
  },

  async getLanShareState(): Promise<LanShareState> {
    if (!isTauriRuntime()) {
      return {
        running: false,
        shelfUrl: null,
        deckUrl: null,
        token: '',
        shelfQrSvg: null,
        deckQrSvg: null,
        pairedDevice: null,
        pendingDevice: null,
        error: null,
      };
    }
    return invoke<LanShareState>('get_lan_share_state');
  },

  async approveDeckDevice(): Promise<LanShareState> {
    if (!isTauriRuntime()) return this.getLanShareState();
    return invoke<LanShareState>('approve_deck_device');
  },

  async disconnectDeckDevice(): Promise<LanShareState> {
    if (!isTauriRuntime()) return this.getLanShareState();
    return invoke<LanShareState>('disconnect_deck_device');
  },

  async getAgentsStatus(): Promise<AgentStatus[]> {
    if (!isTauriRuntime()) return [];
    return invoke<AgentStatus[]>('get_agents_status');
  },

  async triggerCapture(mode: 'screenshot' | 'snip' | 'record'): Promise<string> {
    if (!isTauriRuntime()) {
      return `Capture (${mode}) requires the desktop runtime.`;
    }
    return invoke<string>('trigger_capture', { mode });
  },

  async pickColorAtCursor(): Promise<string> {
    if (!isTauriRuntime()) {
      return 'Color picker requires the desktop runtime.';
    }
    return invoke<string>('pick_color_at_cursor');
  },

  async launchTarget(target: string): Promise<void> {
    if (!isTauriRuntime()) {
      if (target.startsWith('http://') || target.startsWith('https://')) {
        window.open(target, '_blank', 'noopener,noreferrer');
      }
      return;
    }
    await invoke('launch_target', { target });
  },

  async searchApplications(
    query: string,
    sources: { desktop: boolean; programFiles: boolean; cRoot: boolean },
    refresh = false,
  ): Promise<ApplicationSearchResponse> {
    if (!isTauriRuntime()) return { results: [], warnings: [] };
    return invoke<ApplicationSearchResponse>('search_applications', {
      query,
      desktop: sources.desktop,
      programFiles: sources.programFiles,
      cRoot: sources.cRoot,
      refresh,
    });
  },

  async openSearchedApplication(target: string): Promise<void> {
    if (!isTauriRuntime()) throw new Error('Esta acção requer a aplicação de ambiente de trabalho.');
    await invoke('open_searched_application', { target });
  },

  async copySearchedApplicationPath(target: string): Promise<void> {
    if (!isTauriRuntime()) throw new Error('Esta acção requer a aplicação de ambiente de trabalho.');
    await invoke('copy_searched_application_path', { target });
  },

  async revealSearchedApplication(target: string): Promise<void> {
    if (!isTauriRuntime()) throw new Error('Esta acção requer a aplicação de ambiente de trabalho.');
    await invoke('reveal_searched_application', { target });
  },

  async setHitbox(left: number, top: number, width: number, height: number, expanded: boolean): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke('set_island_hitbox', {
      hitbox: { left, top, width, height, expanded },
    }).catch(() => {});
  },

  async setPinnedOpen(pinned: boolean): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke('set_pinned_open', { pinned }).catch(() => {});
  },

  async alignOverlay(alignment: 'center' | 'left' | 'right'): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke('align_overlay_window', { alignment }).catch(() => {});
  },

  async setOverlayPlacement(
    alignment: 'center' | 'left' | 'right',
    verticalOffsetPx: number,
    activeBottomPx: number,
  ): Promise<number> {
    if (!isTauriRuntime()) return verticalOffsetPx;
    return invoke<number>('set_overlay_placement', {
      alignment,
      verticalOffsetPx: Math.round(verticalOffsetPx),
      activeBottomPx,
    }).catch(() => verticalOffsetPx);
  },

  async getScreenBounds(): Promise<ScreenBounds> {
    if (!isTauriRuntime()) {
      const h = typeof window !== 'undefined' ? window.innerHeight : 900;
      return {
        width: typeof window !== 'undefined' ? window.innerWidth : 1440,
        height: h,
        maxVerticalOffset: Math.max(0, h - 60),
      };
    }
    return invoke<ScreenBounds>('get_screen_bounds').catch(() => ({
      width: 1920,
      height: 1080,
      maxVerticalOffset: 980,
    }));
  },

  async openSettingsWindow(): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke('open_settings_window').catch(() => {});
  },

  async closeSettingsWindow(): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke('close_settings_window').catch(() => {});
  },

  async setGlassMode(enabled: boolean): Promise<boolean> {
    if (!isTauriRuntime()) return false;
    return invoke<boolean>('set_glass_mode', { enabled }).catch(() => false);
  },

  async getAutostart(): Promise<boolean> {
    if (!isTauriRuntime()) return false;
    return invoke<boolean>('get_autostart').catch(() => false);
  },

  async setAutostart(enabled: boolean): Promise<boolean> {
    if (!isTauriRuntime()) return enabled;
    return invoke<boolean>('set_autostart', { enabled }).catch(() => enabled);
  },

  setPreviewHasMedia(hasMedia: boolean): void {
    previewStore.hasMediaSession = hasMedia;
  },

  async captureBackdropBehind(
    relX: number,
    relY: number,
    width: number,
    height: number,
  ): Promise<BackdropFrame> {
    if (!isTauriRuntime()) {
      return { supported: false, width: 0, height: 0, avgLuma: 0.3, rgbaBase64: '', hash: 0 };
    }
    return invoke<BackdropFrame>('capture_backdrop_behind', { relX, relY, width, height }).catch(() => ({
      supported: false,
      width: 0,
      height: 0,
      avgLuma: 0.3,
      rgbaBase64: '',
      hash: 0,
    }));
  },

  async captureBackdropBehindBin(
    relX: number,
    relY: number,
    width: number,
    height: number,
    force = false,
  ): Promise<{ supported: boolean; changed: boolean; width: number; height: number; avgLuma: number; data?: Uint8Array }> {
    if (!isTauriRuntime()) {
      return { supported: false, changed: false, width: 0, height: 0, avgLuma: 0.3 };
    }
    try {
      const res = await invoke<ArrayBuffer | Uint8Array>('capture_backdrop_behind_bin', {
        relX,
        relY,
        width,
        height,
        force,
      });
      const bytes = res instanceof Uint8Array ? res : new Uint8Array(res);
      if (bytes.byteLength < 16) {
        return { supported: false, changed: false, width: 0, height: 0, avgLuma: 0.3 };
      }
      const dv = new DataView(bytes.buffer, bytes.byteOffset, 16);
      const flags = dv.getUint32(0, true);
      const w = dv.getUint32(4, true);
      const h = dv.getUint32(8, true);
      const avgLuma = dv.getFloat32(12, true);
      const supported = (flags & 1) !== 0;
      const changed = (flags & 2) !== 0 && w > 0 && h > 0 && bytes.byteLength >= 16 + w * h * 4;
      return {
        supported,
        changed,
        width: w,
        height: h,
        avgLuma,
        data: changed ? bytes.subarray(16, 16 + w * h * 4) : undefined,
      };
    } catch {
      return { supported: false, changed: false, width: 0, height: 0, avgLuma: 0.3 };
    }
  },

  async listen<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) return () => {};
    return listen<T>(event, (ev) => handler(ev.payload));
  },

  async emitEvent<T>(event: string, payload: T): Promise<void> {
    if (!isTauriRuntime()) return;
    await emit(event, payload).catch(() => {});
  },

  async startWindowDrag(): Promise<void> {
    if (!isTauriRuntime()) return;
    await getCurrentWindow().startDragging().catch(() => {});
  },

  async loadUserConfig(): Promise<string | null> {
    if (!isTauriRuntime()) return null;
    try {
      return await invoke<string | null>('load_user_config');
    } catch {
      return null;
    }
  },

  async saveUserConfig(json: string): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke('save_user_config', { json }).catch(() => {});
  },

  async startTranscription(): Promise<void> {
    if (!isTauriRuntime()) throw new Error('Speech recognition requires the desktop runtime');
    await invoke('start_transcription');
  },

  async stopTranscription(): Promise<void> {
    if (!isTauriRuntime()) return;
    await invoke('stop_transcription').catch(() => {});
  },

  async onTranscription(handler: (payload: { text: string; partial: boolean; error?: string | null }) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) return () => {};
    return listen<{ text: string; partial: boolean; error?: string | null }>('notchtiva://transcription', (event) => handler(event.payload));
  },

  async getEmbeddedSettings(): Promise<{ notchtiva?: Record<string, unknown> } | null> {
    if (!isTauriRuntime()) return null;
    return invoke<{ notchtiva?: Record<string, unknown> }>('get_embedded_settings').catch(() => null);
  },

  async onEmbeddedSettingsChanged(handler: (payload: { notchtiva?: Record<string, unknown> }) => void): Promise<UnlistenFn> {
    if (!isTauriRuntime()) return () => {};
    return listen<{ notchtiva?: Record<string, unknown> }>('notchtiva://settings', (event) => handler(event.payload));
  },
};
