import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  AgentStatus,
  NotchtivaConfig,
  AudioState,
  ClipboardEntry,
  ControlsState,
  LanShareState,
  MediaInfo,
  PanelId,
  PinnedSite,
  ReminderItem,
  ShelfFile,
  SystemStats,
  TodoItem,
  AppShortcut,
  WaterLog,
} from '../types';
import { DampedSpring, SPRINGS, buildIslandOutlinePath } from '../lib/springs';
import { AlbumPalette, THEMES } from '../lib/themes';
import { bridge } from '../lib/bridge';
import {
  BellIcon,
  ClipboardIcon,
  FolderIcon,
  GearIcon,
  GlobeIcon,
  LauncherIcon,
  MicIcon,
  MusicIcon,
  SlidersIcon,
  TerminalIcon,
  WidgetsIcon,
} from './Icons';
import { VisualizerCanvas } from './VisualizerCanvas';
import { LiquidGlassLayer } from './LiquidGlassLayer';
import { AmbientParticlesCanvas } from './AmbientParticlesCanvas';
import { AlbumMeshCanvas } from './AlbumMeshCanvas';
import { MusicPanel } from './panels/MusicPanel';
import { WebPanel } from './panels/WebPanel';
import { NotificationsPanel } from './panels/NotificationsPanel';
import { WidgetsPanel } from './panels/WidgetsPanel';
import { ShelfPanel } from './panels/ShelfPanel';
import { ClipboardPanel } from './panels/ClipboardPanel';
import { ControlsPanel } from './panels/ControlsPanel';
import { LauncherPanel } from './panels/LauncherPanel';
import { CallsPanel } from './panels/CallsPanel';
import { AgentsDeckPanel } from './panels/AgentsDeckPanel';
import { AudioTextPanel } from './panels/AudioTextPanel';
import { ApplicationSearch } from './ApplicationSearch';

interface Props {
  config: NotchtivaConfig;
  expanded: boolean;
  pinnedOpen: boolean;
  hidden: boolean;
  activeTab: PanelId;
  splitLyrics: boolean;
  media: MediaInfo;
  audio: AudioState;
  controls: ControlsState;
  stats: SystemStats;
  clipboard: ClipboardEntry[];
  shelfFiles: ShelfFile[];
  lanState: LanShareState;
  agents: AgentStatus[];
  palette: AlbumPalette | null;
  callSec: number;
  focusSecLeft: number;
  focusRunning: boolean;
  focusRound: number;
  waterLog: WaterLog;
  reminders: ReminderItem[];
  notifications: Array<{ id: string; title: string; body: string; timeLabel: string }>;
  todos: TodoItem[];
  pinnedSites: PinnedSite[];
  shortcuts: AppShortcut[];
  toast: { title: string; accent?: string } | null;
  settingsOpen: boolean;
  onExpandChange: (open: boolean) => void;
  onSetPinned: (pinned: boolean) => void;
  onSelectTab: (tab: PanelId) => void;
  onToggleSplitLyrics: () => void;
  onOpenSettings: () => void;
  onUpdateConfig: (patch: Partial<NotchtivaConfig>) => void;
  onMediaAction: (action: 'play_pause' | 'next' | 'previous' | 'seek', val?: number) => Promise<boolean | void> | void;
  onVolume: (v: number) => void;
  onToggleMute: () => void;
  onToggleMic: () => void;
  onBrightness: (b: number) => void;
  onToggleRadio: (kind: 'wifi' | 'bluetooth' | 'night_light' | 'power') => void;
  onToggleKeepAwake: () => void;
  onAddSite: (name: string, url: string) => void;
  onRemoveSite: (id: string) => void;
  onCopyQuickResult: (val: string) => void;
  onAddReminder: (title: string, mins: number) => void;
  onSnoozeReminder: (id: string) => void;
  onDoneReminder: (id: string) => void;
  onClearNotifications: () => void;
  onToggleFocus: () => void;
  onResetFocus: (mins: number, round?: number) => void;
  onSelectFocusRound: (round: number) => void;
  onDrinkWater: (ml: number) => void;
  onUndoWater: (ml: number) => void;
  onAddTodo: (text: string) => void;
  onToggleTodo: (id: string) => void;
  onRemoveTodo: (id: string) => void;
  onAddShelfPaths: (paths: string[]) => void;
  onRemoveShelfFile: (id: string) => void;
  onClearShelfFiles: () => void;
  onStartLan: () => void;
  onStopLan: () => void;
  onApprovePhone: () => void;
  onDisconnectPhone: () => void;
  onRefreshAgents: () => void;
  onCopyClip: (id: string, fallback?: string) => void;
  onPinClip: (id: string) => void;
  onRemoveClip: (id: string) => void;
  onClearClip: () => void;
  onAddPreviewClip: (txt: string) => void;
  onAddShortcut: (name: string, target: string) => void;
  onRemoveShortcut: (id: string) => void;
}

export const ALL_TABS: Array<{ id: PanelId; label: string; Icon: React.FC<{ size?: number }> }> = [
  { id: 'music', label: 'Music', Icon: MusicIcon },
  { id: 'web', label: 'Calc, Notes & Web', Icon: GlobeIcon },
  { id: 'notifications', label: 'Reminders & Alerts', Icon: BellIcon },
  { id: 'widgets', label: 'Widgets, Prayer & Water', Icon: WidgetsIcon },
  { id: 'shelf', label: 'File Shelf', Icon: FolderIcon },
  { id: 'clipboard', label: 'Clipboard', Icon: ClipboardIcon },
  { id: 'controls', label: 'Quick Controls', Icon: SlidersIcon },
  { id: 'launcher', label: 'Snip, Color & Apps', Icon: LauncherIcon },
  { id: 'calls', label: 'Calls & Mic Mute', Icon: MicIcon },
  { id: 'agents', label: 'AI Agents & Remote', Icon: TerminalIcon },
  { id: 'transcribe', label: 'Voice to Text', Icon: MicIcon },
];

const PANEL_HEIGHTS: Record<PanelId, number> = {
  music: 184,
  web: 236,
  notifications: 232,
  widgets: 274,
  shelf: 230,
  clipboard: 238,
  controls: 236,
  launcher: 232,
  calls: 204,
  agents: 244,
  transcribe: 236,
};

const DOCK_EXTRA_H = 16;

const HOST_W = 560;
const CARD_W = 414;

export const DynamicIsland: React.FC<Props> = (props) => {
  const {
    config,
    expanded,
    pinnedOpen,
    hidden,
    activeTab,
    splitLyrics,
    media,
    audio,
    stats,
    palette,
    callSec,
    focusSecLeft,
    focusRunning,
    focusRound,
    waterLog,
    toast,
    settingsOpen,
  } = props;

  const theme = THEMES[config.theme];
  const reducedMotion =
    config.motion === 'battery' ||
    (typeof window !== 'undefined' && window.matchMedia('(prefers-reduced-motion: reduce)').matches);

  const hasLivePillActivity =
    config.gameStrip || Boolean(toast) || audio.micActive || focusRunning || (media.hasSession && media.isPlaying);

  const isSensorResting = !expanded && config.idleMode === 'sensor' && !hasLivePillActivity;
  const isMascotResting = !expanded && config.idleMode === 'mascot' && !hasLivePillActivity;
  const isMinimalIdle = !expanded && config.idleMode === 'minimal' && !hasLivePillActivity;

  const pillW = config.gameStrip && !expanded
    ? 324
    : toast && !expanded
      ? 288
      : isMinimalIdle
        ? 126
        : isSensorResting
          ? 142
          : isMascotResting
            ? 158
            : media.hasSession && media.isPlaying && !audio.micActive && !focusRunning
              ? 188
              : 222;

  const pillH = config.gameStrip && !expanded
    ? 28
    : isMinimalIdle
      ? 10
      : isSensorResting
        ? 34
        : isMascotResting
          ? 32
          : 36;

  const [dockOpen, setDockOpen] = useState(false);
  const dockOpenTimer = useRef<number | null>(null);
  const dockLeaveTimer = useRef<number | null>(null);
  const prevDockOpenRef = useRef(false);

  const openBottomDock = (immediate = false) => {
    if (dockLeaveTimer.current) {
      clearTimeout(dockLeaveTimer.current);
      dockLeaveTimer.current = null;
    }
    if (dockOpen) return;
    if (immediate) {
      if (dockOpenTimer.current) {
        clearTimeout(dockOpenTimer.current);
        dockOpenTimer.current = null;
      }
      setDockOpen(true);
      return;
    }
    if (!dockOpenTimer.current) {
      dockOpenTimer.current = window.setTimeout(() => {
        dockOpenTimer.current = null;
        setDockOpen(true);
      }, 420);
    }
  };

  const closeBottomDock = () => {
    if (dockOpenTimer.current) {
      clearTimeout(dockOpenTimer.current);
      dockOpenTimer.current = null;
    }
    if (dockLeaveTimer.current) {
      clearTimeout(dockLeaveTimer.current);
    }
    dockLeaveTimer.current = window.setTimeout(() => {
      dockLeaveTimer.current = null;
      setDockOpen(false);
    }, 850);
  };

  useEffect(() => {
    if (!expanded) {
      if (dockOpenTimer.current) {
        clearTimeout(dockOpenTimer.current);
        dockOpenTimer.current = null;
      }
      if (dockLeaveTimer.current) {
        clearTimeout(dockLeaveTimer.current);
        dockLeaveTimer.current = null;
      }
      setDockOpen(false);
    }
  }, [expanded]);

  const isLyricsSplitActive = expanded && activeTab === 'music' && splitLyrics && media.hasSession;
  const [searchQuery, setSearchQuery] = useState('');
  const dockDelta = expanded && dockOpen ? DOCK_EXTRA_H : 0;
  const targetW = expanded ? (isLyricsSplitActive ? 524 : CARD_W) : pillW;
  const targetH = expanded
    ? (isLyricsSplitActive ? 190 : PANEL_HEIGHTS[activeTab]) +
      dockDelta +
      (config.appSearchEnabled ? 40 : 0) +
      (config.appSearchEnabled && searchQuery.trim() ? 164 : 0)
    : pillH;
  const targetNotch = config.shape === 'notch' ? 1 : 0;
  const targetTop = config.shape === 'notch' ? 0 : 10;

  const wSpring = useRef(new DampedSpring(pillW, SPRINGS.close));
  const hSpring = useRef(new DampedSpring(pillH, SPRINGS.close));
  const openSpring = useRef(new DampedSpring(0, SPRINGS.fade));
  const notchSpring = useRef(new DampedSpring(targetNotch, SPRINGS.close));
  const topSpring = useRef(new DampedSpring(targetTop, SPRINGS.close));

  const [geom, setGeom] = useState({
    w: pillW,
    h: pillH,
    openK: 0,
    notchK: targetNotch,
    topY: targetTop,
  });

  const [pointerTilt, setPointerTilt] = useState({ x: 0, y: 0 });
  const [mascotGaze, setMascotGaze] = useState({ x: 0, y: 0 });
  const [mascotPhase, setMascotPhase] = useState<'idle' | 'entering' | 'leaving'>('idle');
  const [hovered, setHovered] = useState(false);
  const [mascotAsleep, setMascotAsleep] = useState(false);
  const [mascotPerked, setMascotPerked] = useState(false);
  const [glassLuma, setGlassLuma] = useState(0.35);
  const [pillArtFailed, setPillArtFailed] = useState(false);
  const [isAnimating, setIsAnimating] = useState(false);

  const enterTimer = useRef<number | null>(null);
  const leaveTimer = useRef<number | null>(null);
  const sleepTimer = useRef<number | null>(null);
  const mascotTimer = useRef<number | null>(null);
  const prevIdleModeRef = useRef(config.idleMode);
  const autoFoldTimer = useRef<number | null>(null);
  const pointerInsideRef = useRef(false);
  const hostRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const prev = prevIdleModeRef.current;
    if (prev === config.idleMode) return;
    prevIdleModeRef.current = config.idleMode;

    if (mascotTimer.current) {
      clearTimeout(mascotTimer.current);
      mascotTimer.current = null;
    }

    if (config.idleMode === 'mascot') {
      setMascotAsleep(false);
      setMascotPhase('entering');
      mascotTimer.current = window.setTimeout(() => {
        mascotTimer.current = null;
        setMascotPhase('idle');
      }, 2150);
    } else if (prev === 'mascot') {
      setMascotAsleep(false);
      setMascotPhase('leaving');
      mascotTimer.current = window.setTimeout(() => {
        mascotTimer.current = null;
        setMascotPhase('idle');
      }, 1250);
    } else {
      setMascotPhase('idle');
    }
  }, [config.idleMode]);

  useEffect(() => {
    return () => {
      if (mascotTimer.current) clearTimeout(mascotTimer.current);
    };
  }, []);

  useEffect(() => {
    setPillArtFailed(false);
  }, [media.artworkDataUrl]);

  const clearAutoFold = () => {
    if (autoFoldTimer.current) {
      clearTimeout(autoFoldTimer.current);
      autoFoldTimer.current = null;
    }
  };

  // Give the user a 4.5s window whenever the island opens automatically (launch, tray, or wake)
  // before tucking back into the pill if no interaction occurred.
  useEffect(() => {
    clearAutoFold();
    if (expanded && !pinnedOpen && !settingsOpen && !pointerInsideRef.current) {
      autoFoldTimer.current = window.setTimeout(() => {
        autoFoldTimer.current = null;
        if (!pointerInsideRef.current && !pinnedOpen && !settingsOpen) {
          props.onExpandChange(false);
        }
      }, 4500);
    }
    return clearAutoFold;
  }, [expanded, pinnedOpen, settingsOpen]);

  const visibleTabs = useMemo(() => {
    const order = config.tabOrder?.length ? config.tabOrder : ALL_TABS.map((t) => t.id);
    const ordered = order
      .map((id) => ALL_TABS.find((t) => t.id === id))
      .filter((x): x is (typeof ALL_TABS)[number] => Boolean(x));
    for (const tab of ALL_TABS) {
      if (!ordered.some((o) => o.id === tab.id)) ordered.push(tab);
    }
    const filtered = ordered.filter((t) => !(config.hiddenTabs || []).includes(t.id));
    return filtered.length ? filtered : [ALL_TABS[0]];
  }, [config.tabOrder, config.hiddenTabs]);

  useEffect(() => {
    if (!isMascotResting || mascotPerked) {
      setMascotAsleep(false);
      if (sleepTimer.current) clearTimeout(sleepTimer.current);
      return;
    }
    sleepTimer.current = window.setTimeout(() => setMascotAsleep(true), 16000);
    return () => {
      if (sleepTimer.current) clearTimeout(sleepTimer.current);
    };
  }, [isMascotResting, mascotPerked]);

  useEffect(() => {
    const dockOnlyToggle = prevDockOpenRef.current !== dockOpen && expanded;
    prevDockOpenRef.current = dockOpen;
    wSpring.current.setTarget(targetW, expanded ? SPRINGS.open : SPRINGS.close);
    hSpring.current.setTarget(
      targetH,
      dockOnlyToggle ? SPRINGS.dock : expanded ? SPRINGS.open : SPRINGS.close,
    );
    openSpring.current.setTarget(expanded ? 1 : 0, SPRINGS.fade);
    notchSpring.current.setTarget(targetNotch, SPRINGS.close);
    topSpring.current.setTarget(targetTop, SPRINGS.close);
  }, [targetW, targetH, expanded, dockOpen, targetNotch, targetTop]);

  useEffect(() => {
    if (!config.appSearchEnabled) setSearchQuery('');
    if (!expanded) setSearchQuery('');
  }, [config.appSearchEnabled, expanded]);

  useEffect(() => {
    let raf = 0;
    let last = performance.now();
    setIsAnimating(true);

    const step = (now: number) => {
      const dt = Math.min(0.05, (now - last) / 1000);
      last = now;
      const m1 = wSpring.current.step(dt, reducedMotion);
      const m2 = hSpring.current.step(dt, reducedMotion);
      const m3 = openSpring.current.step(dt, reducedMotion);
      const m4 = notchSpring.current.step(dt, reducedMotion);
      const m5 = topSpring.current.step(dt, reducedMotion);

      if (m1 || m2 || m3 || m4 || m5) {
        setGeom({
          w: wSpring.current.value,
          h: hSpring.current.value,
          openK: Math.max(0, Math.min(1, openSpring.current.value)),
          notchK: Math.max(0, Math.min(1, notchSpring.current.value)),
          topY: topSpring.current.value,
        });
        raf = requestAnimationFrame(step);
      } else {
        setIsAnimating(false);
      }
    };

    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [targetW, targetH, expanded, targetNotch, targetTop, reducedMotion]);

  useEffect(() => {
    const scaledW = targetW * config.scale;
    const scaledH = targetH * config.scale;
    const left = (HOST_W - scaledW) / 2 - (config.shape === 'notch' ? 10 : 0);
    const width = scaledW + (config.shape === 'notch' ? 20 : 0);
    const top = targetTop;
    bridge.setHitbox(left, top, width, scaledH, expanded);
    bridge.setOverlayPlacement(config.alignment, config.verticalOffsetPx ?? 0, targetTop + scaledH);
  }, [targetW, targetH, targetTop, config.scale, config.shape, config.alignment, config.verticalOffsetPx, expanded]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let unlistenGaze: (() => void) | undefined;

    bridge
      .listen<{ dx: number; dy: number }>('notchtiva://cursor-gaze', (g) => {
        setMascotGaze({
          x: Math.max(-1, Math.min(1, g.dx)),
          y: Math.max(-1, Math.min(1, g.dy)),
        });
      })
      .then((fn) => {
        unlistenGaze = fn;
      });

    const onWinMove = (e: PointerEvent) => {
      if (expanded) return;
      const cx = window.innerWidth * 0.5;
      const cy = 28;
      const dx = Math.max(-1, Math.min(1, (e.clientX - cx) / 360));
      const dy = Math.max(-1, Math.min(1, (e.clientY - cy) / 300));
      setMascotGaze({ x: dx, y: dy });
    };
    window.addEventListener('pointermove', onWinMove, { passive: true });

    bridge
      .listen<{ inside: boolean }>('notchtiva://cursor', (snap) => {
        pointerInsideRef.current = snap.inside;
        setHovered(snap.inside);
        if (snap.inside) {
          if (autoFoldTimer.current) {
            clearTimeout(autoFoldTimer.current);
            autoFoldTimer.current = null;
          }
          setMascotAsleep(false);
          setMascotPerked(true);
          if (leaveTimer.current) {
            clearTimeout(leaveTimer.current);
            leaveTimer.current = null;
          }
          if (!expanded && !enterTimer.current && !hidden) {
            enterTimer.current = window.setTimeout(() => {
              enterTimer.current = null;
              props.onExpandChange(true);
            }, 145);
          }
        } else {
          setMascotPerked(false);
          if (enterTimer.current) {
            clearTimeout(enterTimer.current);
            enterTimer.current = null;
          }
          if (expanded && !pinnedOpen && !settingsOpen && !leaveTimer.current) {
            leaveTimer.current = window.setTimeout(() => {
              leaveTimer.current = null;
              props.onExpandChange(false);
            }, 380);
          }
        }
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => {
      window.removeEventListener('pointermove', onWinMove);
      if (unlistenGaze) unlistenGaze();
      if (unlisten) unlisten();
    };
  }, [expanded, pinnedOpen, settingsOpen, hidden]);

  const clearTimers = () => {
    if (enterTimer.current) {
      clearTimeout(enterTimer.current);
      enterTimer.current = null;
    }
    if (leaveTimer.current) {
      clearTimeout(leaveTimer.current);
      leaveTimer.current = null;
    }
  };

  const handlePointerEnter = () => {
    if (hidden) return;
    pointerInsideRef.current = true;
    setHovered(true);
    if (autoFoldTimer.current) {
      clearTimeout(autoFoldTimer.current);
      autoFoldTimer.current = null;
    }
    setMascotAsleep(false);
    setMascotPerked(true);
    clearTimers();
    if (!expanded) {
      enterTimer.current = window.setTimeout(() => {
        enterTimer.current = null;
        props.onExpandChange(true);
      }, 140);
    }
  };

  const handlePointerLeave = () => {
    pointerInsideRef.current = false;
    setHovered(false);
    clearTimers();
    setMascotPerked(false);
    setPointerTilt({ x: 0, y: 0 });
    if (expanded && !pinnedOpen && !settingsOpen) {
      leaveTimer.current = window.setTimeout(() => {
        leaveTimer.current = null;
        props.onExpandChange(false);
      }, 380);
    }
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const nx = ((e.clientX - rect.left) / Math.max(1, rect.width) - 0.5) * 2;
    const ny = ((e.clientY - rect.top) / Math.max(1, rect.height) - 0.5) * 2;
    setPointerTilt({ x: Math.max(-1, Math.min(1, nx)), y: Math.max(-1, Math.min(1, ny)) });
  };

  const handleIslandClick = (e: React.MouseEvent<HTMLDivElement>) => {
    clearAutoFold();
    if (!expanded || e.defaultPrevented) return;
    const target = e.target as HTMLElement | null;
    if (
      target?.closest(
        'button, a, input, select, textarea, label, [role="button"], [role="tab"], [role="slider"], .island-bottom-dock, [data-no-lock-toggle]',
      )
    ) {
      return;
    }
    const nextPinned = !pinnedOpen;
    props.onSetPinned(nextPinned);
    if (nextPinned) {
      if (leaveTimer.current) {
        clearTimeout(leaveTimer.current);
        leaveTimer.current = null;
      }
    } else if (!pointerInsideRef.current && !settingsOpen && !leaveTimer.current) {
      leaveTimer.current = window.setTimeout(() => {
        leaveTimer.current = null;
        props.onExpandChange(false);
      }, 380);
    }
  };

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.stopPropagation();
      props.onExpandChange(false);
      return;
    }
    if (expanded && (e.key === 'ArrowRight' || e.key === 'ArrowLeft')) {
      const target = e.target as HTMLElement;
      if (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA') return;
      e.preventDefault();
      const idx = visibleTabs.findIndex((t) => t.id === activeTab);
      const next = (idx + (e.key === 'ArrowRight' ? 1 : -1) + visibleTabs.length) % visibleTabs.length;
      props.onSelectTab(visibleTabs[next].id);
    }
  };

  const collapsedRadius = isMinimalIdle ? 5 : geom.h / 2;
  const radius = Math.min(geom.h / 2, collapsedRadius + (34 - collapsedRadius) * geom.openK);
  const albumMeshActive = Boolean(
    expanded && activeTab === 'music' && config.albumTint && media.hasSession,
  );
  const pathStr = useMemo(
    () => buildIslandOutlinePath(geom.w, geom.h, radius, geom.notchK),
    [geom.w, geom.h, radius, geom.notchK],
  );

  const svgPad = 12;
  const svgW = geom.w + svgPad * 2;
  const svgH = geom.h + 4;
  const accentColor = palette ? `rgb(${palette.strongRgb.join(',')})` : theme.accent;
  const activeAgent = props.agents.find((a) => a.status === 'waiting' || a.status === 'active');
  const ringPct =
    stats.batteryPercent != null
      ? stats.batteryPercent
      : Math.min(100, Math.round((waterLog.totalMl / Math.max(250, config.waterGoalMl)) * 100));

  if (hidden) {
    return (
      <div className="island-hidden-anchor">
        <button
          type="button"
          className="island-restore-dot"
          aria-label="Show Notchtiva island"
          onClick={() => props.onExpandChange(true)}
        />
      </div>
    );
  }

  return (
    <div
      ref={hostRef}
      className="island-stage"
      style={{
        width: HOST_W,
        transform: `translateY(${geom.topY.toFixed(2)}px) scale(${config.scale})`,
        transformOrigin: 'top center',
      }}
      onKeyDown={handleKeyDown}
    >
      <div
        className={`island-shell ${config.shape === 'island' ? 'island-floating' : 'island-notch'} ${theme.glass ? 'glass' : ''} ${focusRunning && !expanded ? 'pomo-breathing' : ''}`}
        style={{
          width: geom.w,
          height: geom.h,
          color: theme.text,
          ['--isl-surface' as string]: theme.surface,
          ['--isl-edge' as string]: theme.edge,
          ['--isl-accent' as string]: accentColor,
          ['--isl-text' as string]: theme.text,
          ['--isl-muted' as string]: theme.muted,
          ['--glass-luma' as string]: glassLuma.toFixed(2),
        }}
        onPointerEnter={handlePointerEnter}
        onPointerLeave={handlePointerLeave}
        onPointerMove={handlePointerMove}
        onPointerDown={clearAutoFold}
        onClick={handleIslandClick}
        onDragOver={(e) => {
          e.preventDefault();
          if (!expanded) props.onExpandChange(true);
          if (activeTab !== 'shelf') props.onSelectTab('shelf');
        }}
        onDrop={(e) => {
          e.preventDefault();
          const dropped = Array.from(e.dataTransfer.files).map((f) => (f as File & { path?: string }).path || f.name);
          if (dropped.length) {
            props.onAddShelfPaths(dropped);
            props.onSelectTab('shelf');
            props.onExpandChange(true);
          }
        }}
      >
        <LiquidGlassLayer
          active={theme.glass}
          expanded={expanded}
          animating={isAnimating}
          hovered={hovered}
          glassFinish={config.glassFinish}
          tintRgb={
            config.albumTint && media.hasSession && palette
              ? palette.strongRgb
              : null
          }
          openK={geom.openK}
          width={geom.w}
          height={geom.h}
          radius={radius}
          notchK={geom.notchK}
          shape={config.shape}
          topY={geom.topY}
          scale={config.scale}
          hostWidth={HOST_W}
          reducedMotion={reducedMotion}
          previewWallpaper={config.previewWallpaper}
          pointerTilt={pointerTilt}
          onAvgLuma={setGlassLuma}
        />

        {!theme.glass && !(albumMeshActive && expanded) && (
          <svg
            className="island-shape-svg"
            width={svgW}
            height={svgH}
            viewBox={`${-svgW / 2} 0 ${svgW} ${svgH}`}
            aria-hidden="true"
          >
            <path d={pathStr} fill={theme.surface} />
          </svg>
        )}

        <div
          className="island-content-mask"
          style={{
            borderRadius:
              config.shape === 'notch'
                ? `0 0 ${radius.toFixed(1)}px ${radius.toFixed(1)}px`
                : `${radius.toFixed(1)}px`,
          }}
        >
          <AlbumMeshCanvas
            active={albumMeshActive}
            artworkDataUrl={media.artworkDataUrl}
            palette={palette}
            reducedMotion={reducedMotion}
            isPlaying={media.isPlaying}
          />

          <AmbientParticlesCanvas
            ambience={theme.ambience}
            accentColor={accentColor}
            width={geom.w}
            height={geom.h}
            reducedMotion={reducedMotion}
            mascotGlow={isMascotResting}
          />

          {!expanded && (
            <button
              type="button"
              className="pill-trigger"
              aria-label="Open and lock Notchtiva island"
              aria-expanded={expanded}
              onPointerDown={() => {
                if (enterTimer.current) {
                  clearTimeout(enterTimer.current);
                  enterTimer.current = null;
                }
              }}
              onClick={(e) => {
                e.stopPropagation();
                clearTimers();
                clearAutoFold();
                props.onExpandChange(true);
                props.onSetPinned(true);
              }}
            >
              {config.gameStrip ? (
                <div className="game-strip-row">
                  <span className="gs-chip">CPU {Math.round(stats.cpuPercent)}%</span>
                  <span className="gs-chip">
                    RAM {stats.ramTotalGb > 0 ? `${stats.ramUsedGb.toFixed(1)}G` : '--'}
                  </span>
                  {stats.gpuPercent != null && (
                    <span className="gs-chip">GPU {Math.round(stats.gpuPercent)}%</span>
                  )}
                  {stats.cpuTempC != null && (
                    <span className="gs-chip">{Math.round(stats.cpuTempC)}°C</span>
                  )}
                </div>
              ) : toast ? (
                <div className="pill-toast-row">
                  <span className="pill-toast-dot" style={{ background: toast.accent || accentColor }} />
                  <span className="pill-toast-text">{toast.title}</span>
                </div>
              ) : isMinimalIdle && mascotPhase !== 'leaving' && mascotPhase !== 'entering' ? (
                <div className="minimal-notch-bar" aria-hidden="true" />
              ) : isSensorResting && mascotPhase !== 'leaving' && mascotPhase !== 'entering' ? (
                <div className="sensor-idle-row">
                  <span className="sensor-pill-clock">
                    {new Date().toLocaleTimeString([], {
                      hour: '2-digit',
                      minute: '2-digit',
                      hour12: !config.use24hClock,
                    })}
                  </span>
                  <span className="sensor-cam-ring" aria-hidden="true">
                    <span className="sensor-cam-lens" />
                  </span>
                </div>
              ) : isMascotResting || mascotPhase === 'entering' || mascotPhase === 'leaving' ? (
                <div
                  className={`mascot-eyes-wrap ${mascotPhase} ${mascotAsleep ? 'asleep' : mascotPerked ? 'perked' : ''}`}
                >
                  {mascotPhase === 'entering' ? (
                    <svg className="mascot-char-svg enter" viewBox="0 0 120 38" aria-hidden="true">
                      <defs>
                        <linearGradient id="mMatteGrey" x1="0" y1="0" x2="0" y2="1">
                          <stop offset="0%" stopColor="#d2d8e2" />
                          <stop offset="55%" stopColor="#b0b8c6" />
                          <stop offset="100%" stopColor="#868f9e" />
                        </linearGradient>
                        <linearGradient id="mArmGrey" x1="0" y1="1" x2="1" y2="0">
                          <stop offset="0%" stopColor="#a7b0bf" />
                          <stop offset="100%" stopColor="#cdd4df" />
                        </linearGradient>
                      </defs>
                      <g className="m-enter-body">
                        {/* Seamless matte grey-white dome body + anchored shoulder stub + wrist-pivoted forearm wave */}
                        <path
                          d="M 38 38 C 38 14 46 6 60 6 C 74 6 82 14 82 38 Z"
                          fill="url(#mMatteGrey)"
                        />
                        <path
                          d="M 75 26 Q 81 24.5 85 21"
                          fill="none"
                          stroke="#a7b0bf"
                          strokeWidth="7.2"
                          strokeLinecap="round"
                        />
                        <path
                          className="m-wave-arm"
                          d="M 85 21 C 88 16 90 12 91 9"
                          fill="none"
                          stroke="url(#mArmGrey)"
                          strokeWidth="7.2"
                          strokeLinecap="round"
                        />
                        <rect x="44.5" y="11.5" width="31" height="14.5" rx="7.25" fill="#131822" />
                        <g
                          className="m-enter-eyes"
                          style={{
                            transform: `translate(${(mascotGaze.x * 3.5).toFixed(1)}px, ${(mascotGaze.y * 1.6).toFixed(1)}px)`,
                          }}
                        >
                          <ellipse className="m-svg-eye" cx="52.5" cy="18.8" rx="4.2" ry="6.1" fill="#ffffff" />
                          <ellipse className="m-svg-eye" cx="67.5" cy="18.8" rx="4.2" ry="6.1" fill="#ffffff" />
                        </g>
                      </g>
                      <g className="m-enter-peek-eyes">
                        <g
                          style={{
                            transform: `translate(${(mascotGaze.x * 3.8).toFixed(1)}px, ${(mascotGaze.y * 1.8).toFixed(1)}px)`,
                          }}
                        >
                          <ellipse className="m-svg-eye peek" cx="48.1" cy="19" rx="4.4" ry="6.4" fill="#ffffff" />
                          <ellipse className="m-svg-eye peek" cx="71.9" cy="19" rx="4.4" ry="6.4" fill="#ffffff" />
                        </g>
                      </g>
                    </svg>
                  ) : mascotPhase === 'leaving' ? (
                    <svg className="mascot-char-svg leave" viewBox="0 0 120 38" aria-hidden="true">
                      <defs>
                        <linearGradient id="mLeaveGrey" x1="0" y1="0" x2="0" y2="1">
                          <stop offset="0%" stopColor="#d2d8e2" />
                          <stop offset="55%" stopColor="#b0b8c6" />
                          <stop offset="100%" stopColor="#868f9e" />
                        </linearGradient>
                        <linearGradient id="mLeaveArm" x1="0" y1="1" x2="1" y2="0">
                          <stop offset="0%" stopColor="#a7b0bf" />
                          <stop offset="100%" stopColor="#cdd4df" />
                        </linearGradient>
                      </defs>
                      <g className="m-leave-group">
                        {/* Seamless matte grey-white dome body (zero outline) */}
                        <path
                          d="M 38 38 C 38 14 46 6 60 6 C 74 6 82 14 82 38 Z"
                          fill="url(#mLeaveGrey)"
                        />
                        {/* Left anchored shoulder + connected arm bracing onto bottom frame edge */}
                        <path
                          className="m-prop-arm"
                          d="M 45 26 Q 38 28.5 34 31 L 28 36"
                          fill="none"
                          stroke="url(#mLeaveArm)"
                          strokeWidth="7.2"
                          strokeLinecap="round"
                        />
                        {/* Right anchored shoulder + elbow/hand waving goodbye before hop-drop */}
                        <path
                          d="M 75 26 Q 81 24.5 85 21"
                          fill="none"
                          stroke="#a7b0bf"
                          strokeWidth="7.2"
                          strokeLinecap="round"
                        />
                        <path
                          className="m-bye-arm"
                          d="M 85 21 C 88 16 90 12 91 9"
                          fill="none"
                          stroke="url(#mLeaveArm)"
                          strokeWidth="7.2"
                          strokeLinecap="round"
                        />
                        <rect x="44.5" y="11.5" width="31" height="14.5" rx="7.25" fill="#131822" />
                        <ellipse className="m-svg-eye wink" cx="52.5" cy="18.8" rx="4.3" ry="2.1" fill="#ffffff" />
                        <ellipse className="m-svg-eye" cx="67.5" cy="18.8" rx="4.2" ry="6.1" fill="#ffffff" />
                      </g>
                    </svg>
                  ) : (
                    <div
                      className="mascot-eyes"
                      style={{
                        transform: `translate(${(mascotGaze.x * 3.8).toFixed(1)}px, ${(mascotGaze.y * 1.8).toFixed(1)}px)`,
                      }}
                    >
                      <span className="mascot-eye" />
                      <span className="mascot-eye" />
                    </div>
                  )}
                </div>
              ) : (
                <div className="pill-compact-row">
                  <div className="pill-left">
                    {media.hasSession && media.artworkDataUrl && !pillArtFailed ? (
                      <img
                        src={media.artworkDataUrl}
                        alt=""
                        className="pill-art sensor"
                        onError={() => setPillArtFailed(true)}
                      />
                    ) : audio.micMuted ? (
                      <span className="pill-badge warn">
                        <MicIcon size={13} muted />
                      </span>
                    ) : (
                      <span
                        className="status-ring"
                        style={{ ['--ring-p' as string]: `${ringPct}%` }}
                        title={
                          stats.batteryPercent != null
                            ? `Battery ${stats.batteryPercent}%`
                            : `Water ${ringPct}%`
                        }
                      />
                    )}
                    <span className="pill-label" title={media.hasSession && media.isPlaying ? media.title : undefined}>
                      {audio.micActive
                        ? `MIC ${Math.floor(callSec / 60)}:${String(callSec % 60).padStart(2, '0')}`
                        : focusRunning
                          ? `FOCUS ${focusRound}/4 · ${Math.floor(focusSecLeft / 60)}:${String(focusSecLeft % 60).padStart(2, '0')}`
                          : media.hasSession && media.isPlaying
                            ? 'MIC'
                            : props.controls.keepAwake
                              ? 'AWAKE'
                              : 'Notchtiva'}
                    </span>
                  </div>

                  <div className="pill-right">
                    {activeAgent && (
                      <span
                        className={`pill-agent-dot ${activeAgent.status}`}
                        title={`${activeAgent.name}: ${activeAgent.status}`}
                      />
                    )}
                    {media.hasSession && media.isPlaying ? (
                      <VisualizerCanvas
                        styleKind={config.visualizer}
                        variant={config.shape === 'island' ? 'sensor' : 'pill'}
                        isPlaying={media.isPlaying}
                        accentColor={accentColor}
                        reducedMotion={reducedMotion}
                      />
                    ) : (
                      <span className="pill-clock">
                        {new Date().toLocaleTimeString([], {
                          hour: '2-digit',
                          minute: '2-digit',
                          hour12: !config.use24hClock,
                        })}
                      </span>
                    )}
                  </div>
                </div>
              )}
            </button>
          )}

          {expanded && (
            <div
              className="card-inner"
              style={{
                opacity: Math.max(0, Math.min(1, (geom.openK - 0.12) / 0.88)),
                transform: `scale(${(0.96 + 0.04 * geom.openK).toFixed(3)})`,
                transformOrigin: 'top center',
              }}
            >
              {config.appSearchEnabled && (
                <ApplicationSearch config={config} onQueryChange={setSearchQuery} />
              )}
              <div className="card-panel-body" role="tabpanel">
                {activeTab === 'music' && (
                  <MusicPanel
                    media={media}
                    volume={audio.masterVolume}
                    muted={audio.masterMuted}
                    barStyle={config.barStyle}
                    albumTintEnabled={config.albumTint}
                    enableLyrics={config.enableLyrics}
                    splitLyrics={splitLyrics}
                    palette={palette}
                    fallbackAccent={theme.accent}
                    reducedMotion={reducedMotion}
                    onAction={props.onMediaAction}
                    onVolume={props.onVolume}
                    onToggleMute={props.onToggleMute}
                    onToggleAlbumTint={() => props.onUpdateConfig({ albumTint: !config.albumTint })}
                    onToggleSplitLyrics={props.onToggleSplitLyrics}
                  />
                )}
                {activeTab === 'web' && (
                  <WebPanel
                    sites={props.pinnedSites}
                    onAddSite={props.onAddSite}
                    onRemoveSite={props.onRemoveSite}
                    onCopyQuickResult={props.onCopyQuickResult}
                  />
                )}
                {activeTab === 'notifications' && (
                  <NotificationsPanel
                    reminders={props.reminders}
                    notifications={props.notifications}
                    onAddReminder={props.onAddReminder}
                    onSnoozeReminder={props.onSnoozeReminder}
                    onDoneReminder={props.onDoneReminder}
                    onClearNotifications={props.onClearNotifications}
                  />
                )}
                {activeTab === 'widgets' && (
                  <WidgetsPanel
                    stats={stats}
                    todos={props.todos}
                    focusSecLeft={focusSecLeft}
                    focusRunning={focusRunning}
                    focusRound={focusRound}
                    use24hClock={config.use24hClock}
                    enableWeather={config.enableWeather}
                    weatherCity={config.weatherCity}
                    prayerCity={config.prayerCity}
                    prayerMethod={config.prayerMethod}
                    prayerPauseMedia={config.prayerPauseMedia}
                    waterLog={waterLog}
                    waterGoalMl={config.waterGoalMl}
                    waterGlassMl={config.waterGlassMl}
                    waterReminderOn={config.waterReminderOn}
                    onToggleFocus={props.onToggleFocus}
                    onResetFocus={props.onResetFocus}
                    onSelectFocusRound={props.onSelectFocusRound}
                    onAddTodo={props.onAddTodo}
                    onToggleTodo={props.onToggleTodo}
                    onRemoveTodo={props.onRemoveTodo}
                    onEnableWeather={(city) =>
                      props.onUpdateConfig({ enableWeather: true, weatherCity: city })
                    }
                    onChangePrayerCity={(city) => props.onUpdateConfig({ prayerCity: city })}
                    onTogglePrayerPause={() =>
                      props.onUpdateConfig({ prayerPauseMedia: !config.prayerPauseMedia })
                    }
                    onDrinkWater={props.onDrinkWater}
                    onUndoWater={props.onUndoWater}
                    onToggleWaterReminder={() =>
                      props.onUpdateConfig({ waterReminderOn: !config.waterReminderOn })
                    }
                  />
                )}
                {activeTab === 'shelf' && (
                  <ShelfPanel
                    files={props.shelfFiles}
                    lan={props.lanState}
                    onAddPaths={props.onAddShelfPaths}
                    onRemoveFile={props.onRemoveShelfFile}
                    onClearFiles={props.onClearShelfFiles}
                    onStartShare={props.onStartLan}
                    onStopShare={props.onStopLan}
                  />
                )}
                {activeTab === 'clipboard' && (
                  <ClipboardPanel
                    entries={props.clipboard}
                    onCopy={props.onCopyClip}
                    onTogglePin={props.onPinClip}
                    onRemove={props.onRemoveClip}
                    onClearUnpinned={props.onClearClip}
                    onAddPreviewItem={props.onAddPreviewClip}
                  />
                )}
                {activeTab === 'controls' && (
                  <ControlsPanel
                    controls={props.controls}
                    stats={stats}
                    gameStrip={config.gameStrip}
                    onVolume={props.onVolume}
                    onToggleMute={props.onToggleMute}
                    onBrightness={props.onBrightness}
                    onToggleRadio={props.onToggleRadio}
                    onToggleKeepAwake={props.onToggleKeepAwake}
                    onToggleGameStrip={() => props.onUpdateConfig({ gameStrip: !config.gameStrip })}
                  />
                )}
                {activeTab === 'launcher' && (
                  <LauncherPanel
                    shortcuts={props.shortcuts}
                    onAddShortcut={props.onAddShortcut}
                    onRemoveShortcut={props.onRemoveShortcut}
                  />
                )}
                {activeTab === 'calls' && (
                  <CallsPanel
                    audio={audio}
                    callSec={callSec}
                    onToggleMic={props.onToggleMic}
                    onToggleSpeaker={props.onToggleMute}
                  />
                )}
                {activeTab === 'agents' && (
                  <AgentsDeckPanel
                    agents={props.agents}
                    lan={props.lanState}
                    onStartDeck={props.onStartLan}
                    onStopDeck={props.onStopLan}
                    onApprovePhone={props.onApprovePhone}
                    onDisconnectPhone={props.onDisconnectPhone}
                    onRefreshAgents={props.onRefreshAgents}
                  />
                )}
                {activeTab === 'transcribe' && <AudioTextPanel />}
              </div>

              <div
                className={`island-bottom-dock ${dockOpen ? 'open' : ''}`}
                onPointerEnter={() => openBottomDock(false)}
                onPointerLeave={closeBottomDock}
                onFocus={() => openBottomDock(true)}
                onBlur={(e) => {
                  if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
                    closeBottomDock();
                  }
                }}
              >
                <div
                  className="dock-dots-bar"
                  aria-label="Hover to open navigation bar"
                  onClick={() => openBottomDock(true)}
                >
                  <div className="dock-dots-track">
                    {visibleTabs.map(({ id, label }) => (
                      <span
                        key={id}
                        className={`dock-dot ${activeTab === id ? 'active' : ''}`}
                        title={label}
                      />
                    ))}
                    <span className="dock-dot utility" aria-hidden="true" />
                  </div>
                </div>

                <div className="card-tab-strip" role="tablist" aria-label="Island tools">
                  <div className="tab-icons">
                    {visibleTabs.map(({ id, label, Icon }) => {
                      const selected = activeTab === id;
                      return (
                        <button
                          key={id}
                          type="button"
                          role="tab"
                          aria-selected={selected}
                          aria-label={label}
                          title={label}
                          className={`tab-icon-btn ${selected ? 'selected' : ''}`}
                          onClick={() => props.onSelectTab(id)}
                        >
                          <Icon size={14} />
                        </button>
                      );
                    })}
                  </div>
                  <div className="tab-utilities">
                    <button
                      type="button"
                      className="tab-icon-btn"
                      aria-label="Open Settings"
                      title="Settings"
                      onClick={props.onOpenSettings}
                    >
                      <GearIcon size={14} />
                    </button>
                  </div>
                </div>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
