import React, { useEffect, useRef, useState } from 'react';
import { AppShortcut } from '../../types';
import { bridge } from '../../lib/bridge';

interface Props {
  shortcuts: AppShortcut[];
  onAddShortcut: (name: string, target: string) => void;
  onRemoveShortcut: (id: string) => void;
}

function hexToRgbLabel(hex: string): string {
  const clean = hex.replace('#', '');
  if (clean.length !== 6) return hex;
  const r = parseInt(clean.slice(0, 2), 16);
  const g = parseInt(clean.slice(2, 4), 16);
  const b = parseInt(clean.slice(4, 6), 16);
  return `rgb(${r}, ${g}, ${b})`;
}

export const LauncherPanel: React.FC<Props> = ({ shortcuts, onAddShortcut, onRemoveShortcut }) => {
  const [name, setName] = useState('');
  const [target, setTarget] = useState('');
  const [feedback, setFeedback] = useState<string | null>(null);
  const [pickedHex, setPickedHex] = useState<string | null>(null);
  const [swatchHistory, setSwatchHistory] = useState<string[]>([]);
  const [pickerCountdown, setPickerCountdown] = useState<number | null>(null);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timerRef.current != null) window.clearInterval(timerRef.current);
    };
  }, []);

  const runCapture = async (mode: 'snip' | 'record') => {
    try {
      const msg = await bridge.triggerCapture(mode);
      setFeedback(msg);
    } catch (e) {
      setFeedback(String(e));
    }
  };

  const startDelayedColorPicker = () => {
    if (pickerCountdown != null) {
      if (timerRef.current != null) window.clearInterval(timerRef.current);
      timerRef.current = null;
      setPickerCountdown(null);
      setFeedback('Color sampling cancelled');
      return;
    }

    setPickerCountdown(2);
    setFeedback('Point your cursor at any color on screen...');
    let left = 2;
    timerRef.current = window.setInterval(async () => {
      left -= 1;
      if (left > 0) {
        setPickerCountdown(left);
        return;
      }
      if (timerRef.current != null) window.clearInterval(timerRef.current);
      timerRef.current = null;
      setPickerCountdown(null);
      try {
        const hex = await bridge.pickColorAtCursor();
        if (hex.startsWith('#')) {
          setPickedHex(hex);
          setSwatchHistory((prev) => [hex, ...prev.filter((h) => h !== hex)].slice(0, 5));
          setFeedback(`Copied ${hex} (${hexToRgbLabel(hex)})`);
        } else {
          setFeedback(hex);
        }
      } catch (e) {
        setFeedback(String(e));
      }
    }, 950);
  };

  return (
    <div className="panel-stack">
      <div className="capture-row">
        <button type="button" className="capture-btn" onClick={() => runCapture('snip')}>
          Snip Screen
        </button>
        <button type="button" className="capture-btn" onClick={() => runCapture('record')}>
          Game Bar
        </button>
        <button
          type="button"
          className={`capture-btn ${pickerCountdown != null ? 'picking' : ''}`}
          onClick={startDelayedColorPicker}
          title="Gives a 2-second countdown so you can point anywhere before sampling pixel HEX"
        >
          {pickerCountdown != null ? (
            `Point (${pickerCountdown}s)...`
          ) : pickedHex ? (
            <span className="hex-inline">
              <span className="swatch-dot" style={{ background: pickedHex }} />
              {pickedHex}
            </span>
          ) : (
            'Pick Color (2s)'
          )}
        </button>
      </div>

      {swatchHistory.length > 0 && (
        <div className="swatch-history-row" aria-label="Recent sampled colors">
          {swatchHistory.map((hex) => (
            <button
              key={hex}
              type="button"
              className="swatch-pill"
              onClick={() => {
                if (navigator.clipboard?.writeText) navigator.clipboard.writeText(hex).catch(() => {});
                setFeedback(`Copied ${hex}`);
              }}
              title={`Copy ${hex}`}
            >
              <span className="swatch-dot" style={{ background: hex }} />
              <span>{hex}</span>
            </button>
          ))}
        </div>
      )}

      <div className="site-grid">
        {shortcuts.slice(0, 6).map((sc) => (
          <div key={sc.id} className="site-tile">
            <button
              type="button"
              className="site-open-btn"
              onClick={() => bridge.launchTarget(sc.target).catch((e) => setFeedback(String(e)))}
            >
              <span className="site-dot">{sc.name.slice(0, 1).toUpperCase()}</span>
              <span className="site-name">{sc.name}</span>
            </button>
            <button
              type="button"
              className="site-del-btn"
              aria-label={`Remove ${sc.name}`}
              onClick={() => onRemoveShortcut(sc.id)}
            >
              ×
            </button>
          </div>
        ))}
      </div>

      {shortcuts.length < 6 && (
        <form
          className="inline-form"
          onSubmit={(e) => {
            e.preventDefault();
            if (!name.trim() || !target.trim()) return;
            onAddShortcut(name.trim(), target.trim());
            setName('');
            setTarget('');
          }}
        >
          <input
            type="text"
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="App name"
            className="compact-input short"
            aria-label="Shortcut app name"
          />
          <input
            type="text"
            value={target}
            onChange={(e) => setTarget(e.target.value)}
            placeholder="Command, exe, or URL"
            className="compact-input"
            aria-label="Shortcut command or URL"
          />
          <button type="submit" className="chip-btn primary">
            Add
          </button>
        </form>
      )}
      {feedback && <p className="panel-hint">{feedback}</p>}
    </div>
  );
};
