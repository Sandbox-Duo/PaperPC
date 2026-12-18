export type IslandShape = 'notch' | 'island';
export type IslandAlignment = 'center' | 'left' | 'right';
export type IdleMode = 'sensor' | 'clock' | 'mascot' | 'minimal';
export type GlassFinish = 'crystal' | 'frosted' | 'smoked';
export type PrayerMethod = 'Kemenag' | 'MWL' | 'ISNA';
export type PreviewWallpaper = 'aurora' | 'snow' | 'bloom';

export type ThemeId =
  | 'obsidian'
  | 'graphite'
  | 'liquid-glass'
  | 'rose'
  | 'lavender'
  | 'peach'
  | 'sakura';
export type BarStyle = 'wave' | 'pixels' | 'comet' | 'shape' | 'simple' | 'hearts';
export type VisualizerStyle = 'pixels' | 'bars';
export type MotionMode = 'fluid' | 'balanced' | 'battery';

export type PanelId =
  | 'music'
  | 'web'
  | 'notifications'
  | 'widgets'
  | 'shelf'
  | 'clipboard'
  | 'controls'
  | 'launcher'
  | 'calls'
  | 'agents'
  | 'transcribe';

export const DEFAULT_TAB_ORDER: PanelId[] = [
  'music',
  'web',
  'notifications',
  'widgets',
  'shelf',
  'clipboard',
  'controls',
  'launcher',
  'calls',
  'agents',
  'transcribe',
];

export interface MediaInfo {
  hasSession: boolean;
  appName: string;
  title: string;
  artist: string;
  album: string;
  isPlaying: boolean;
  canSeek: boolean;
  positionSec: number;
  durationSec: number;
  artworkDataUrl: string | null;
  artworkKey?: string;
  source: string;
}

export interface AudioState {
  masterVolume: number;
  masterMuted: boolean;
  micMuted: boolean;
  micActive: boolean;
  micAppName: string | null;
  micSupported: boolean;
}

export interface ControlsCapabilities {
  brightness: boolean;
  wifi: boolean;
  bluetooth: boolean;
  colorPicker: boolean;
  snip: boolean;
  keepAwake: boolean;
}

export interface ControlsState {
  volume: number;
  muted: boolean;
  brightness: number | null;
  wifiEnabled: boolean | null;
  bluetoothEnabled: boolean | null;
  keepAwake: boolean;
  powerMode: string;
  capabilities: ControlsCapabilities;
}

export interface SystemStats {
  cpuPercent: number;
  ramUsedGb: number;
  ramTotalGb: number;
  ramPercent: number;
  cpuTempC: number | null;
  gpuPercent: number | null;
  gpuTempC: number | null;
  batteryPercent: number | null;
  batteryCharging: boolean | null;
  uptimeSec: number;
  osLabel: string;
  displayServer: string;
}

export interface ClipboardEntry {
  id: string;
  kind: 'text' | 'link' | 'image' | 'file' | string;
  preview: string;
  content: string;
  imageDataUrl: string | null;
  createdAtMs: number;
  pinned: boolean;
}

export interface ShelfFile {
  id: string;
  name: string;
  path: string;
  sizeBytes: number;
  mime: string;
  addedAtMs: number;
}

export interface AgentStatus {
  id: string;
  name: string;
  iconKey?: string | null;
  status: 'active' | 'waiting' | 'idle' | string;
  detail: string;
  pid: number | null;
  updatedAtMs: number;
}

export interface LanShareState {
  running: boolean;
  shelfUrl: string | null;
  deckUrl: string | null;
  token: string;
  shelfQrSvg: string | null;
  deckQrSvg: string | null;
  pairedDevice: string | null;
  pendingDevice: string | null;
  error: string | null;
}

export interface BackdropFrame {
  supported: boolean;
  width: number;
  height: number;
  avgLuma: number;
  rgbaBase64: string;
  hash: number;
}

export interface ScreenBounds {
  width: number;
  height: number;
  maxVerticalOffset: number;
}

export interface ReminderItem {
  id: string;
  title: string;
  dueAtMs: number;
  done: boolean;
}

export interface TodoItem {
  id: string;
  text: string;
  done: boolean;
}

export interface PinnedSite {
  id: string;
  name: string;
  url: string;
}

export interface AppShortcut {
  id: string;
  name: string;
  target: string;
}

export interface WaterLog {
  dateKey: string;
  totalMl: number;
  hourlyMl: Record<number, number>;
}

export interface NotchtivaConfig {
  shape: IslandShape;
  alignment: IslandAlignment;
  verticalOffsetPx: number;
  idleMode: IdleMode;
  scale: number;
  theme: ThemeId;
  glassFinish: GlassFinish;
  barStyle: BarStyle;
  visualizer: VisualizerStyle;
  motion: MotionMode;
  albumTint: boolean;
  gameStrip: boolean;
  enableLyrics: boolean;
  enableWeather: boolean;
  weatherCity: string;
  use24hClock: boolean;
  hiddenTabs: PanelId[];
  tabOrder: PanelId[];
  prayerCity: string;
  prayerMethod: PrayerMethod;
  prayerPauseMedia: boolean;
  waterGoalMl: number;
  waterGlassMl: number;
  waterReminderOn: boolean;
  previewWallpaper: PreviewWallpaper;
  appSearchEnabled: boolean;
  appSearchDesktop: boolean;
  appSearchProgramFiles: boolean;
  appSearchCRoot: boolean;
  appSearchBackground: string;
  appSearchText: string;
  appSearchAccent: string;
}

export interface ApplicationSearchResult {
  name: string;
  path: string;
  source: string;
  icon_data_url: string | null;
}

export interface ApplicationSearchResponse {
  results: ApplicationSearchResult[];
  warnings: string[];
}
