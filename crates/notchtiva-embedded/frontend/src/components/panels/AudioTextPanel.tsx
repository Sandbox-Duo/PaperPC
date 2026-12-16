import React, { useEffect, useRef, useState } from 'react';
import { bridge } from '../../lib/bridge';
import { MicIcon } from '../Icons';

export const AudioTextPanel: React.FC = () => {
  const [listening, setListening] = useState(false);
  const [holdMode, setHoldMode] = useState(false);
  const [partial, setPartial] = useState('');
  const [lines, setLines] = useState<string[]>([]);
  const [error, setError] = useState<string | null>(null);
  const listeningRef = useRef(false);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    bridge
      .onTranscription((payload) => {
        if (payload.error) {
          setError(payload.error);
          setListening(false);
          listeningRef.current = false;
          return;
        }
        setError(null);
        if (payload.partial) {
          setPartial(payload.text);
        } else if (payload.text.trim()) {
          setPartial('');
          setLines((prev) => [...prev, payload.text.trim()].slice(-12));
        }
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
      bridge.stopTranscription().catch(() => {});
    };
  }, []);

  const start = async () => {
    if (listeningRef.current) return;
    setError(null);
    listeningRef.current = true;
    setListening(true);
    try {
      await bridge.startTranscription();
    } catch (e) {
      listeningRef.current = false;
      setListening(false);
      setError(String(e));
    }
  };

  const stop = async () => {
    if (!listeningRef.current) return;
    listeningRef.current = false;
    setListening(false);
    setPartial('');
    await bridge.stopTranscription().catch(() => {});
  };

  const transcript = [...lines, partial].filter(Boolean).join(' ');

  return (
    <div className="panel-stack">
      <div className="panel-header-row">
        <span className="panel-kicker">Voice to Text</span>
        <button
          type="button"
          className={`chip-btn ${holdMode ? 'primary' : ''}`}
          onClick={() => setHoldMode((value) => !value)}
          title="Hold-to-talk or click once to toggle"
        >
          {holdMode ? 'Hold to talk' : 'Toggle mode'}
        </button>
      </div>

      <div className="inline-form">
        {holdMode ? (
          <button
            type="button"
            className={`chip-btn primary ${listening ? 'picking' : ''}`}
            onPointerDown={(event) => {
              event.currentTarget.setPointerCapture(event.pointerId);
              start();
            }}
            onPointerUp={() => stop()}
            onPointerCancel={() => stop()}
            onPointerLeave={() => stop()}
          >
            <MicIcon size={14} muted={!listening} /> {listening ? 'Listening…' : 'Hold to talk'}
          </button>
        ) : (
          <button
            type="button"
            className={`chip-btn primary ${listening ? 'picking' : ''}`}
            onClick={() => (listening ? stop() : start())}
          >
            <MicIcon size={14} muted={!listening} /> {listening ? 'Stop listening' : 'Start listening'}
          </button>
        )}
        <button
          type="button"
          className="chip-btn"
          disabled={!transcript}
          onClick={() => navigator.clipboard?.writeText(transcript).catch(() => {})}
        >
          Copy
        </button>
        <button
          type="button"
          className="chip-btn"
          disabled={!lines.length && !partial}
          onClick={() => {
            setLines([]);
            setPartial('');
          }}
        >
          Clear
        </button>
      </div>

      {error && <p className="panel-hint">{error}</p>}
      <div className="scroll-list">
        {lines.map((line, index) => (
          <div key={`${index}-${line}`} className="row-card">
            <div className="row-main">
              <span className="row-title">{line}</span>
            </div>
          </div>
        ))}
        {partial && (
          <div className="row-card highlight">
            <div className="row-main">
              <span className="row-meta">{partial}</span>
            </div>
          </div>
        )}
        {!lines.length && !partial && !error && (
          <p className="panel-hint">
            {listening ? 'Speak now…' : 'Use Toggle mode or Hold to talk to transcribe speech in real time.'}
          </p>
        )}
      </div>
    </div>
  );
};
