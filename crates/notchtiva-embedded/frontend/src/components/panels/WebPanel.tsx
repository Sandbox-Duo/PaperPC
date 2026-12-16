import React, { useEffect, useMemo, useState } from 'react';
import { PinnedSite } from '../../types';
import { bridge } from '../../lib/bridge';
import {
  evaluateQuickCommand,
  fetchLiveFxRates,
  FxRateCache,
  loadCachedFxRates,
} from '../../lib/quickEval';
import { ExternalLinkIcon } from '../Icons';

interface Props {
  sites: PinnedSite[];
  onAddSite: (name: string, url: string) => void;
  onRemoveSite: (id: string) => void;
  onCopyQuickResult?: (value: string) => void;
}

type ToolboxSubTab = 'calc' | 'notes' | 'web';

interface CalcHistoryEntry {
  expr: string;
  display: string;
  copyValue: string;
}

const TILE_ACCENTS = ['#FF4D6D', '#FF5252', '#38D97A', '#7EC8FF', '#C3A6FF', '#F2A93B'];
const NOTES_STORAGE_KEY = 'notchtiva.scratchpad.v1';

const CALC_PRESETS = [
  { label: '+11% PPN', value: '250k + 11%' },
  { label: 'USD > IDR', value: '100 usd to idr' },
  { label: 'UTC > WIB', value: '14:00 utc to wib' },
  { label: 'px > rem', value: '24 px to rem' },
];

function shortHost(rawUrl: string): string {
  try {
    return new URL(rawUrl).hostname.replace(/^www\./, '');
  } catch {
    return rawUrl;
  }
}

export const WebPanel: React.FC<Props> = ({ sites, onAddSite, onRemoveSite, onCopyQuickResult }) => {
  const [subTab, setSubTab] = useState<ToolboxSubTab>('calc');

  // Calc & Live FX state
  const [quickExpr, setQuickExpr] = useState('');
  const [copiedQuick, setCopiedQuick] = useState(false);
  const [fxCache, setFxCache] = useState<FxRateCache>(() => loadCachedFxRates());
  const [syncingFx, setSyncingFx] = useState(false);
  const [history, setHistory] = useState<CalcHistoryEntry[]>([]);

  // Persistent Scratchpad Notes state
  const [noteText, setNoteText] = useState(() => {
    try {
      return localStorage.getItem(NOTES_STORAGE_KEY) || '';
    } catch {
      return '';
    }
  });
  const [copiedNote, setCopiedNote] = useState(false);

  // Web Popups state
  const [name, setName] = useState('');
  const [url, setUrl] = useState('');
  const [addingSite, setAddingSite] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    try {
      localStorage.setItem(NOTES_STORAGE_KEY, noteText);
    } catch {
      // Ignore quota issues.
    }
  }, [noteText]);

  const syncRates = async (force: boolean) => {
    setSyncingFx(true);
    const next = await fetchLiveFxRates(force);
    setFxCache(next);
    setSyncingFx(false);
  };

  useEffect(() => {
    // Refresh stale > 6h FX cache quietly once on panel mount.
    fetchLiveFxRates(false).then(setFxCache);
  }, []);

  const quickResult = useMemo(
    () => evaluateQuickCommand(quickExpr, fxCache.rates, fxCache.isLive),
    [quickExpr, fxCache.rates, fxCache.isLive],
  );

  const commitResultCopy = () => {
    if (!quickResult) return;
    onCopyQuickResult?.(quickResult.copyValue);
    setCopiedQuick(true);
    setHistory((prev) => {
      const cleanExpr = quickExpr.trim();
      const filtered = prev.filter((item) => item.expr !== cleanExpr);
      return [{ expr: cleanExpr, display: quickResult.display, copyValue: quickResult.copyValue }, ...filtered].slice(0, 3);
    });
  };

  const handleSiteSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const rawUrl = url.trim();
    const normalized = rawUrl.startsWith('http://') || rawUrl.startsWith('https://') ? rawUrl : `https://${rawUrl}`;
    try {
      const parsed = new URL(normalized);
      if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
        throw new Error('Unsupported scheme');
      }
      onAddSite(name.trim() || parsed.hostname.replace(/^www\./, ''), parsed.toString());
      setName('');
      setUrl('');
      setAddingSite(false);
      setError(null);
    } catch {
      setError('Enter a valid http(s) URL (e.g. music.youtube.com or localhost:3000).');
    }
  };

  return (
    <div className="panel-stack web-panel-v2">
      <div className="panel-header-row">
        <div className="chip-tabs" role="tablist" aria-label="Toolbox views">
          <button
            type="button"
            role="tab"
            aria-selected={subTab === 'calc'}
            className={`filter-chip ${subTab === 'calc' ? 'active' : ''}`}
            onClick={() => setSubTab('calc')}
          >
            Calc &amp; FX
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={subTab === 'notes'}
            className={`filter-chip ${subTab === 'notes' ? 'active' : ''}`}
            onClick={() => setSubTab('notes')}
          >
            Quick Note
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={subTab === 'web'}
            className={`filter-chip ${subTab === 'web' ? 'active' : ''}`}
            onClick={() => setSubTab('web')}
          >
            Web Popups
          </button>
        </div>

        {subTab === 'calc' && (
          <button
            type="button"
            className={`chip-btn ${fxCache.isLive ? 'primary' : ''}`}
            onClick={() => syncRates(true)}
            disabled={syncingFx}
            title={fxCache.isLive ? 'Refresh live currency rates from open.er-api.com' : 'Fetch live FX rates'}
          >
            {syncingFx ? 'Syncing...' : fxCache.isLive ? 'Live FX' : 'Sync FX'}
          </button>
        )}

        {subTab === 'notes' && (
          <div className="row-actions">
            {noteText.length > 0 && (
              <button type="button" className="link-btn" onClick={() => setNoteText('')}>
                Clear
              </button>
            )}
            <button
              type="button"
              className={`chip-btn ${copiedNote ? 'primary' : ''}`}
              disabled={!noteText.trim()}
              onClick={() => {
                onCopyQuickResult?.(noteText);
                setCopiedNote(true);
                setTimeout(() => setCopiedNote(false), 1500);
              }}
            >
              {copiedNote ? 'Copied' : 'Copy Note'}
            </button>
          </div>
        )}

        {subTab === 'web' && (
          <button
            type="button"
            className={`chip-btn ${addingSite ? 'primary' : ''}`}
            onClick={() => {
              setAddingSite((v) => !v);
              setError(null);
            }}
          >
            {addingSite ? 'Done' : '+ Pin Site'}
          </button>
        )}
      </div>

      {subTab === 'calc' && (
        <>
          <form
            className="math-calc-card"
            onSubmit={(e) => {
              e.preventDefault();
              commitResultCopy();
            }}
          >
            <span className="math-calc-badge" aria-hidden="true">=</span>
            <input
              type="text"
              value={quickExpr}
              onChange={(e) => {
                setQuickExpr(e.target.value);
                setCopiedQuick(false);
              }}
              placeholder="250k + 11% · 100 usd to idr · 14:00 utc to wib"
              className="math-calc-input"
              aria-label="Calculator, currency, unit, or timezone expression"
            />
            {quickResult ? (
              <button
                type="button"
                className={`math-result-pill ${copiedQuick ? 'copied' : ''}`}
                title={quickResult.note}
                onClick={commitResultCopy}
              >
                <span>{copiedQuick ? 'Copied' : quickResult.display}</span>
              </button>
            ) : (
              <span className="math-hint-tag">Enter to copy</span>
            )}
          </form>

          <div className="preset-chips-row">
            {CALC_PRESETS.map((p) => (
              <button
                key={p.label}
                type="button"
                className="preset-chip-btn"
                onClick={() => {
                  setQuickExpr(p.value);
                  setCopiedQuick(false);
                }}
              >
                {p.label}
              </button>
            ))}
          </div>

          <div className="scroll-list">
            {history.length === 0 ? (
              <p className="panel-hint">
                Supports math (+, -, *, /, %), k/jt shorthands, 12 currencies ({fxCache.isLive ? 'live' : 'ref'} rates), C/F, km/mi, px/rem, and timezones (WIB, WITA, UTC, EST).
              </p>
            ) : (
              history.map((item) => (
                <div key={item.expr} className="row-card">
                  <button
                    type="button"
                    className="clip-copy-area"
                    onClick={() => {
                      setQuickExpr(item.expr);
                      onCopyQuickResult?.(item.copyValue);
                    }}
                  >
                    <div className="row-main">
                      <span className="row-title">{item.display}</span>
                      <span className="row-meta">{item.expr}</span>
                    </div>
                  </button>
                  <button
                    type="button"
                    className="chip-btn"
                    onClick={() => onCopyQuickResult?.(item.copyValue)}
                  >
                    Copy
                  </button>
                </div>
              ))
            )}
          </div>
        </>
      )}

      {subTab === 'notes' && (
        <div className="scratchpad-wrap">
          <textarea
            className="scratchpad-input"
            value={noteText}
            onChange={(e) => {
              setNoteText(e.target.value);
              setCopiedNote(false);
            }}
            placeholder="Jot down quick notes, meeting IDs, code snippets, or reminders here. Auto-saved locally..."
            aria-label="Quick scratchpad note"
          />
          <div className="panel-hint">{noteText.length} characters saved locally</div>
        </div>
      )}

      {subTab === 'web' && (
        <>
          {addingSite && (
            <form className="inline-form web-add-form" onSubmit={handleSiteSubmit}>
              <input
                type="text"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="Label (e.g. ChatGPT)"
                className="compact-input short"
                aria-label="Site name"
              />
              <input
                type="text"
                value={url}
                onChange={(e) => setUrl(e.target.value)}
                placeholder="https://..."
                className="compact-input"
                aria-label="Site URL"
              />
              <button type="submit" className="chip-btn primary">
                Add
              </button>
            </form>
          )}
          {error && <p className="panel-error">{error}</p>}

          {sites.length === 0 ? (
            <p className="panel-hint">No pinned apps yet. Click + Pin Site above to add quick floating web windows.</p>
          ) : (
            <div className="site-grid">
              {sites.map((site, i) => {
                const tint = TILE_ACCENTS[i % TILE_ACCENTS.length];
                return (
                  <div key={site.id} className="site-tile glass-card-item">
                    <button
                      type="button"
                      className="site-open-btn"
                      title={`Open ${site.name} in floating desktop window`}
                      onClick={() =>
                        bridge.openWebWindow(site.url, site.name).catch((e) => setError(String(e)))
                      }
                    >
                      <span className="site-dot" style={{ background: `${tint}26`, color: tint, borderColor: `${tint}44` }}>
                        {site.name.slice(0, 1).toUpperCase()}
                      </span>
                      <span className="site-meta-col">
                        <span className="site-name">{site.name}</span>
                        <span className="site-host">{shortHost(site.url)}</span>
                      </span>
                    </button>
                    <button
                      type="button"
                      className="site-ext-btn"
                      title="Open in default browser"
                      aria-label={`Open ${site.name} in external browser`}
                      onClick={() => bridge.launchTarget(site.url)}
                    >
                      <ExternalLinkIcon size={11} />
                    </button>
                    <button
                      type="button"
                      className="site-del-btn"
                      aria-label={`Remove ${site.name}`}
                      onClick={() => onRemoveSite(site.id)}
                    >
                      ×
                    </button>
                  </div>
                );
              })}
            </div>
          )}
          <p className="panel-hint">
            Clicking a site opens a dedicated floating mini-window without iframe blocking; use the arrow icon for your main browser.
          </p>
        </>
      )}
    </div>
  );
};
