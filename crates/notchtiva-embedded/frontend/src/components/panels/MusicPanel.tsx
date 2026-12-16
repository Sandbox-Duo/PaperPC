import React, { useEffect, useMemo, useRef, useState } from 'react';
import { BarStyle, MediaInfo } from '../../types';
import { AlbumPalette } from '../../lib/themes';
import { isTauriRuntime } from '../../lib/bridge';
import { LyricsIcon, MusicIcon, PaletteIcon, VolumeIcon } from '../Icons';
import { MusicProgressCanvas } from '../MusicProgressCanvas';
import { VisualizerCanvas } from '../VisualizerCanvas';

interface LyricLine {
  time: number;
  text: string;
}

const PREVIEW_LYRICS: Record<string, LyricLine[]> = {
  'Neon Harbor': [
    { time: 0, text: 'harbor lights across the bay' },
    { time: 6, text: 'sodium reflections drift away' },
    { time: 14, text: 'hold the channel open late tonight' },
    { time: 24, text: 'every signal glowing warm and bright' },
    { time: 36, text: 'quiet waves against the steel pier' },
    { time: 50, text: 'stay a little longer right here' },
  ],
  'Night Train to Kyoto': [
    { time: 0, text: 'sliding past the rain-soaked glass' },
    { time: 12, text: 'station lanterns flicker fast' },
    { time: 25, text: 'miles of cedar in the blue mist' },
    { time: 40, text: 'counting every town we missed' },
    { time: 58, text: 'morning breaks in golden haze' },
    { time: 75, text: 'carrying us through quiet days' },
  ],
  'Static Bloom': [
    { time: 0, text: 'we fold the summer light' },
    { time: 18, text: 'into paper birds tonight' },
    { time: 38, text: 'and send them through the sky' },
    { time: 56, text: 'to find you by the tide' },
    { time: 68, text: 'every wing a little song' },
    { time: 84, text: 'that carries us along' },
    { time: 105, text: 'until the horizon wakes again' },
  ],
};

interface Props {
  media: MediaInfo;
  volume: number;
  muted: boolean;
  barStyle: BarStyle;
  albumTintEnabled: boolean;
  enableLyrics: boolean;
  splitLyrics: boolean;
  palette: AlbumPalette | null;
  fallbackAccent: string;
  reducedMotion: boolean;
  onAction: (action: 'play_pause' | 'next' | 'previous' | 'seek', val?: number) => Promise<boolean | void> | void;
  onVolume: (v: number) => void;
  onToggleMute: () => void;
  onToggleAlbumTint: () => void;
  onToggleSplitLyrics: () => void;
}

function fmtTime(sec: number): string {
  const s = Math.max(0, Math.floor(sec));
  const m = Math.floor(s / 60);
  const rem = s % 60;
  return `${m}:${rem < 10 ? '0' : ''}${rem}`;
}

function cleanTrackAndArtist(rawTitle: string, rawArtist: string): { title: string; artist: string } {
  let title = rawTitle.trim();
  let artist = rawArtist.trim();

  // Windows SMTC / YouTube Music often appends " — Album - Single" inside the artist string.
  artist = artist
    .split(/\s+[—•|]\s+/)[0]
    .replace(/\s*-\s*Topic$/i, '')
    .trim();

  if (
    (!artist || /^(youtube|chrome|edge|msedge|browser|firefox|preview player)$/i.test(artist)) &&
    title.includes(' - ')
  ) {
    const parts = title.split(' - ');
    if (parts.length >= 2) {
      artist = parts[0].trim();
      title = parts.slice(1).join(' - ').trim();
    }
  }

  title = title
    .replace(/\s*[\[(](?:official\s*(?:music\s*)?(?:video|audio|lyric\s*video|visualizer)|lyrics?|mv|hd|4k|remaster(?:ed)?(?:\s*\d+)?|feat\.?[^\])]*|ft\.?[^\])]*)[\])]/gi, '')
    .replace(/\s+(?:feat\.?|ft\.?)\s+.*$/i, '')
    .replace(/\s{2,}/g, ' ')
    .trim();

  return { title: title || rawTitle.trim(), artist };
}

function parseLrcText(raw: string): LyricLine[] {
  const entries: LyricLine[] = [];
  for (const rawLine of raw.split('\n')) {
    const matches = [...rawLine.matchAll(/\[(\d+):(\d+(?:\.\d+)?)\]/g)];
    if (!matches.length) continue;
    const text = rawLine
      .replace(/\[(\d+):(\d+(?:\.\d+)?)\]/g, '')
      .replace(/<\d+:\d+(?:\.\d+)?>/g, '')
      .trim();
    if (!text) continue;
    for (const m of matches) {
      entries.push({ time: Number(m[1]) * 60 + Number(m[2]), text });
    }
  }
  entries.sort((a, b) => a.time - b.time);
  return entries;
}

function parsePlainLyrics(raw: string, durationSec: number): LyricLine[] {
  const lines = raw
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => l.length > 0);
  if (!lines.length) return [];
  const total = Math.max(60, durationSec || lines.length * 4);
  const step = total / (lines.length + 1);
  return lines.map((text, idx) => ({
    time: Math.round(step * (idx + 0.5)),
    text,
  }));
}

function pickLyricsFromRecord(record: { syncedLyrics?: string; plainLyrics?: string } | null | undefined, durationSec: number): LyricLine[] {
  if (!record) return [];
  if (record.syncedLyrics) {
    const synced = parseLrcText(String(record.syncedLyrics));
    if (synced.length > 0) return synced;
  }
  if (record.plainLyrics) {
    return parsePlainLyrics(String(record.plainLyrics), durationSec);
  }
  return [];
}

export const MusicPanel: React.FC<Props> = ({
  media,
  volume,
  muted,
  barStyle,
  albumTintEnabled,
  enableLyrics,
  splitLyrics,
  palette,
  fallbackAccent,
  reducedMotion,
  onAction,
  onVolume,
  onToggleMute,
  onToggleAlbumTint,
  onToggleSplitLyrics,
}) => {
  const [fetchedLines, setFetchedLines] = useState<LyricLine[]>([]);
  const [lyricsLoading, setLyricsLoading] = useState(false);
  const [artFailed, setArtFailed] = useState(false);
  const [livePosSec, setLivePosSec] = useState(media.positionSec);
  const activeItemRef = useRef<HTMLButtonElement | null>(null);
  const lyricsCacheRef = useRef<Map<string, LyricLine[]>>(new Map());
  const syncStampRef = useRef<{ basePos: number; atMs: number; trackKey: string; playing: boolean }>({
    basePos: media.positionSec,
    atMs: typeof performance !== 'undefined' ? performance.now() : 0,
    trackKey: `${media.title}|${media.artist}`,
    playing: media.isPlaying,
  });

  useEffect(() => {
    const now = performance.now();
    const trackKey = `${media.title}|${media.artist}`;
    const prev = syncStampRef.current;
    const predicted = prev.playing ? prev.basePos + Math.max(0, (now - prev.atMs) / 1000) : prev.basePos;
    const delta = media.positionSec - predicted;
    // Prevent coarse Windows SMTC position ticks from snapping our smooth lyric clock backward.
    const sameTrack = prev.trackKey === trackKey && prev.playing && media.isPlaying;
    const isManualSeekOrJump = Math.abs(delta) > 1.15;
    if (!sameTrack || isManualSeekOrJump || delta >= 0.06) {
      syncStampRef.current = { basePos: media.positionSec, atMs: now, trackKey, playing: media.isPlaying };
      setLivePosSec(media.positionSec);
    }
  }, [media.positionSec, media.title, media.artist, media.isPlaying]);

  useEffect(() => {
    if (!media.hasSession || !media.isPlaying) return;
    const stepMs = splitLyrics && fetchedLines.length > 0 ? 220 : 900;
    const id = window.setInterval(() => {
      const elapsed = (performance.now() - syncStampRef.current.atMs) / 1000;
      const next = syncStampRef.current.basePos + Math.max(0, elapsed);
      setLivePosSec(media.durationSec > 0 ? Math.min(media.durationSec, next) : next);
    }, stepMs);
    return () => clearInterval(id);
  }, [media.hasSession, media.isPlaying, media.durationSec, splitLyrics, fetchedLines.length]);

  useEffect(() => {
    setArtFailed(false);
  }, [media.artworkDataUrl]);

  useEffect(() => {
    if ((!enableLyrics && !splitLyrics) || !media.hasSession || !media.title) {
      setFetchedLines([]);
      setLyricsLoading(false);
      return;
    }
    if (!isTauriRuntime() && PREVIEW_LYRICS[media.title]) {
      setFetchedLines(PREVIEW_LYRICS[media.title]);
      setLyricsLoading(false);
      return;
    }

    const cacheKey = `${media.title}|${media.artist}`;
    const cached = lyricsCacheRef.current.get(cacheKey);
    if (cached) {
      setFetchedLines(cached);
      setLyricsLoading(false);
      return;
    }

    const ctrl = new AbortController();
    const { title, artist } = cleanTrackAndArtist(media.title, media.artist || '');
    setLyricsLoading(true);

    const resolveLyrics = async () => {
      const targetDur = media.durationSec > 10 ? Math.round(media.durationSec) : 0;
      try {
        // Stage 1: Exact duration-aware LRCLIB lookup (prevents grabbing mismatched radio-edit timings)
        const durQuery = targetDur > 0 ? `&duration=${targetDur}` : '';
        const getUrl = `https://lrclib.net/api/get?track_name=${encodeURIComponent(title)}&artist_name=${encodeURIComponent(artist)}${durQuery}`;
        const directResp = await fetch(getUrl, { signal: ctrl.signal });
        if (directResp.ok) {
          const directJson = (await directResp.json()) as {
            syncedLyrics?: string;
            plainLyrics?: string;
            duration?: number;
          };
          const durOk =
            targetDur === 0 ||
            !directJson.duration ||
            Math.abs(directJson.duration - targetDur) <= 3.5;
          if (durOk && directJson.syncedLyrics) {
            const lines = pickLyricsFromRecord(directJson, media.durationSec);
            if (lines.length > 0) return lines;
          }
        }

        // Stage 2: Search LRCLIB and rank by syncedLyrics + closest duration match
        const query = [artist, title].filter(Boolean).join(' ');
        const searchUrl = `https://lrclib.net/api/search?q=${encodeURIComponent(query)}`;
        const searchResp = await fetch(searchUrl, { signal: ctrl.signal });
        if (searchResp.ok) {
          const results = (await searchResp.json()) as Array<{
            syncedLyrics?: string;
            plainLyrics?: string;
            duration?: number;
          }>;
          if (Array.isArray(results) && results.length > 0) {
            const syncedCandidates = results.filter((r) => Boolean(r.syncedLyrics));
            const pool = syncedCandidates.length > 0 ? syncedCandidates : results.filter((r) => Boolean(r.plainLyrics));
            if (pool.length > 0) {
              const best =
                targetDur > 0
                  ? [...pool].sort(
                      (a, b) =>
                        Math.abs((a.duration || targetDur) - targetDur) -
                        Math.abs((b.duration || targetDur) - targetDur),
                    )[0]
                  : pool[0];
              const lines = pickLyricsFromRecord(best, media.durationSec);
              if (lines.length > 0) return lines;
            }
          }
        }
      } catch {
        // Ignore abort / network failures and keep clean fallback.
      }
      return PREVIEW_LYRICS[media.title] || [];
    };

    resolveLyrics().then((lines) => {
      if (ctrl.signal.aborted) return;
      if (lyricsCacheRef.current.size >= 40) {
        const oldestKey = lyricsCacheRef.current.keys().next().value;
        if (oldestKey !== undefined) lyricsCacheRef.current.delete(oldestKey);
      }
      lyricsCacheRef.current.set(cacheKey, lines);
      setFetchedLines(lines);
      setLyricsLoading(false);
    });

    return () => ctrl.abort();
  }, [enableLyrics, splitLyrics, media.hasSession, media.title, media.artist, media.durationSec]);

  const syncedLines = useMemo(() => {
    if (fetchedLines.length) return fetchedLines;
    return PREVIEW_LYRICS[media.title] || [];
  }, [fetchedLines, media.title]);

  const LYRIC_LEAD_SEC = 1.05;
  const activeIndex = useMemo(() => {
    if (!syncedLines.length) return -1;
    let idx = 0;
    for (let i = 0; i < syncedLines.length; i++) {
      // Forward lead (+1.05s) compensates Windows SMTC + audio latency so next line previews smoothly.
      if (syncedLines[i].time <= livePosSec + LYRIC_LEAD_SEC) idx = i;
      else break;
    }
    return idx;
  }, [syncedLines, livePosSec]);

  const activeLineProgressPct = useMemo(() => {
    if (activeIndex < 0 || !syncedLines[activeIndex]) return 100;
    const startT = Math.max(0, syncedLines[activeIndex].time - LYRIC_LEAD_SEC);
    const nextRow = syncedLines[activeIndex + 1];
    const endT = nextRow ? Math.max(startT + 0.8, nextRow.time - LYRIC_LEAD_SEC) : startT + 4.5;
    const ratio = (livePosSec - startT) / Math.max(0.4, endT - startT);
    return Math.round(Math.max(8, Math.min(100, ratio * 100)));
  }, [activeIndex, syncedLines, livePosSec]);

  const prevIdxRef = useRef(-1);
  useEffect(() => {
    const prevIdx = prevIdxRef.current;
    prevIdxRef.current = activeIndex;
    if (splitLyrics && activeItemRef.current) {
      const jump = prevIdx >= 0 && Math.abs(activeIndex - prevIdx) > 2;
      activeItemRef.current.scrollIntoView({
        block: 'center',
        behavior: reducedMotion || jump ? 'auto' : 'smooth',
      });
    }
  }, [activeIndex, splitLyrics, reducedMotion]);

  const canSeek = Boolean(media.canSeek && media.durationSec > 0);

  const jumpAndSeek = async (sec: number) => {
    if (!canSeek) return;
    const ok = await onAction('seek', sec);
    if (ok !== false) {
      syncStampRef.current = {
        basePos: sec,
        atMs: performance.now(),
        trackKey: `${media.title}|${media.artist}`,
        playing: media.isPlaying,
      };
      setLivePosSec(sec);
    }
  };

  if (!media.hasSession) {
    return (
      <div className="panel-empty">
        <div className="empty-icon-wrap">
          <MusicIcon size={20} />
        </div>
        <div>
          <p className="empty-title">Nothing playing right now</p>
          <p className="empty-sub">
            Start playback in Spotify, YouTube, Apple Music, or VLC to see artwork, scrub controls, and lyrics here.
          </p>
        </div>
      </div>
    );
  }

  const strongAccent = palette ? `rgb(${palette.strongRgb.join(',')})` : fallbackAccent;
  const subTint = palette ? `rgb(${palette.textRgb.join(',')})` : undefined;
  const progress = media.durationSec > 0 ? Math.min(1, livePosSec / media.durationSec) : 0;
  const inlineLyric = activeIndex >= 0 ? syncedLines[activeIndex]?.text : null;

  return (
    <div className={`music-panel ${splitLyrics ? 'split-lyrics' : ''}`}>
      <div className="music-main-col">
        <div className="music-top-row">
          <div className="cover-wrap" data-paused={!media.isPlaying}>
            {media.artworkDataUrl && !artFailed ? (
              <img
                src={media.artworkDataUrl}
                alt={`${media.title} cover`}
                className="cover-art"
                onError={() => setArtFailed(true)}
              />
            ) : (
              <div className="cover-fallback">
                <MusicIcon size={24} />
              </div>
            )}
            <span className="cover-badge" style={{ backgroundColor: strongAccent }} title={media.appName || media.source}>
              <MusicIcon size={11} />
            </span>
          </div>

          <div className="track-meta">
            <div className="track-title" title={media.title}>
              {media.title}
            </div>
            <div className="track-artist" style={subTint ? { color: subTint } : undefined}>
              {media.artist || media.appName}
            </div>
            {!splitLyrics && enableLyrics && inlineLyric && (
              <div key={`${activeIndex}-${inlineLyric}`} className="track-lyric">
                {inlineLyric}
              </div>
            )}
          </div>

          {!splitLyrics && (
            <div className="music-header-wave">
              <VisualizerCanvas
                styleKind="bars"
                variant="sensor"
                isPlaying={media.isPlaying}
                accentColor={strongAccent}
                reducedMotion={reducedMotion}
              />
            </div>
          )}

          {splitLyrics && (
            <div className="transport-row">
              <button
                type="button"
                className="icon-btn primary-play"
                aria-label={media.isPlaying ? 'Pause playback' : 'Resume playback'}
                onClick={() => onAction('play_pause')}
              >
                {media.isPlaying ? (
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                    <rect x="6" y="4.5" width="4.5" height="15" rx="1.2" />
                    <rect x="13.5" y="4.5" width="4.5" height="15" rx="1.2" />
                  </svg>
                ) : (
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                    <path d="M7 4.5v15l12-7.5z" />
                  </svg>
                )}
              </button>
            </div>
          )}
        </div>

        <MusicProgressCanvas
          styleKind={barStyle}
          progress={progress}
          ratePerMs={media.isPlaying && media.durationSec > 0 ? 1 / (media.durationSec * 1000) : 0}
          isPlaying={media.isPlaying}
          accentColor={strongAccent}
          seedKey={media.title}
          reducedMotion={reducedMotion}
          canSeek={canSeek}
          onSeek={(ratio) => {
            if (canSeek) {
              jumpAndSeek(ratio * media.durationSec);
            }
          }}
        />

        <div className="music-footer">
          <span className="mono-time">{fmtTime(livePosSec)}</span>
          <div className="transport-row sensor-center">
            <button type="button" className="mini-icon-btn" aria-label="Previous track" onClick={() => onAction('previous')}>
              <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                <path d="M11 12 20 5.5v13zM2.5 12 11 5.5v13z" />
              </svg>
            </button>
            <button
              type="button"
              className="mini-icon-btn play-pill"
              aria-label={media.isPlaying ? 'Pause playback' : 'Resume playback'}
              onClick={() => onAction('play_pause')}
            >
              {media.isPlaying ? (
                <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                  <rect x="6" y="4.5" width="4.5" height="15" rx="1.2" />
                  <rect x="13.5" y="4.5" width="4.5" height="15" rx="1.2" />
                </svg>
              ) : (
                <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                  <path d="M7 4.5v15l12-7.5z" />
                </svg>
              )}
            </button>
            <button type="button" className="mini-icon-btn" aria-label="Next track" onClick={() => onAction('next')}>
              <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                <path d="M13 12 4 5.5v13zM21.5 12 13 5.5v13z" />
              </svg>
            </button>
          </div>
          <div className="music-footer-right">
            {!splitLyrics && (
              <div className="vol-inline compact">
                <button
                  type="button"
                  className="mini-icon-btn"
                  aria-label={muted ? 'Unmute audio' : 'Mute audio'}
                  title={muted ? 'Unmute audio' : `Volume ${Math.round(volume * 100)}%`}
                  onClick={onToggleMute}
                >
                  <VolumeIcon size={13} muted={muted} />
                </button>
                <input
                  type="range"
                  min={0}
                  max={100}
                  value={Math.round((muted ? 0 : volume) * 100)}
                  aria-label="Master volume"
                  className="slim-slider micro"
                  onChange={(e) => onVolume(Number(e.target.value) / 100)}
                />
              </div>
            )}
            <button
              type="button"
              className={`mini-icon-btn ${splitLyrics ? 'active' : ''}`}
              aria-label="Toggle split synced lyrics"
              aria-pressed={splitLyrics}
              title="Synced Lyrics"
              onClick={onToggleSplitLyrics}
            >
              <LyricsIcon size={13} />
            </button>
            <button
              type="button"
              className={`mini-icon-btn ${albumTintEnabled ? 'active' : ''}`}
              aria-label="Toggle album color streaks"
              aria-pressed={albumTintEnabled}
              title="Album tint"
              onClick={onToggleAlbumTint}
            >
              <PaletteIcon size={13} />
            </button>
            <span className="mono-time">
              {media.durationSec > 0 ? `-${fmtTime(Math.max(0, media.durationSec - livePosSec))}` : '--:--'}
            </span>
          </div>
        </div>
      </div>

      {splitLyrics && (
        <div className="lyrics-split-col" aria-label="Synced lyrics">
          {lyricsLoading && syncedLines.length === 0 ? (
            <p className="panel-hint">Searching synced lyrics...</p>
          ) : syncedLines.length === 0 ? (
            <p className="panel-hint">No synced lyrics found for this track on LRCLIB.</p>
          ) : (
            <div className="lyrics-scroll">
              {syncedLines.map((row, idx) => {
                const isOn = idx === activeIndex;
                const isPast = activeIndex >= 0 && idx < activeIndex;
                const isNext = activeIndex >= 0 && idx === activeIndex + 1;
                const isFar = activeIndex >= 0 && Math.abs(idx - activeIndex) >= 2;
                const cls = `lyric-jump-btn ${isOn ? 'on' : isPast ? 'past' : isNext ? 'next' : ''} ${isFar ? 'far' : ''}`;
                return (
                  <button
                    key={`${row.time}-${idx}`}
                    ref={isOn ? activeItemRef : null}
                    type="button"
                    className={`${cls} ${canSeek ? 'seekable' : 'locked'}`}
                    style={
                      isOn
                        ? ({ ['--lyric-p' as string]: `${activeLineProgressPct}%` } as React.CSSProperties)
                        : undefined
                    }
                    tabIndex={canSeek ? 0 : -1}
                    onClick={canSeek ? () => jumpAndSeek(row.time) : undefined}
                    title={canSeek ? `Jump to ${fmtTime(row.time)}` : undefined}
                  >
                    {row.text}
                  </button>
                );
              })}
            </div>
          )}
        </div>
      )}
    </div>
  );
};
