import React, { useState } from 'react';
import { LanShareState, ShelfFile } from '../../types';

interface Props {
  files: ShelfFile[];
  lan: LanShareState;
  onAddPaths: (paths: string[]) => void;
  onRemoveFile: (id: string) => void;
  onClearFiles: () => void;
  onStartShare: () => void;
  onStopShare: () => void;
}

function fmtBytes(n: number): string {
  if (n >= 1_048_576) return `${(n / 1_048_576).toFixed(1)} MB`;
  if (n >= 1024) return `${Math.round(n / 1024)} KB`;
  return n > 0 ? `${n} B` : 'staged';
}

export const ShelfPanel: React.FC<Props> = ({
  files,
  lan,
  onAddPaths,
  onRemoveFile,
  onClearFiles,
  onStartShare,
  onStopShare,
}) => {
  const [pathInput, setPathInput] = useState('');
  const [showQr, setShowQr] = useState(false);

  const handleManualAdd = (e: React.FormEvent) => {
    e.preventDefault();
    if (!pathInput.trim()) return;
    onAddPaths([pathInput.trim()]);
    setPathInput('');
  };

  if (showQr) {
    return (
      <div className="panel-stack">
        <div className="panel-header-row">
          <span className="panel-kicker">Send to Phone (Same Wi-Fi)</span>
          <button type="button" className="chip-btn" onClick={() => setShowQr(false)}>
            Back
          </button>
        </div>

        {lan.error ? (
          <div className="row-card">
            <div className="row-main">
              <span className="row-title">Wi-Fi Server Unavailable</span>
              <span className="row-meta">{lan.error}</span>
            </div>
          </div>
        ) : lan.running && lan.shelfQrSvg ? (
          <div className="qr-stage">
            <div className="qr-box" dangerouslySetInnerHTML={{ __html: lan.shelfQrSvg }} />
            <div className="qr-info">
              <p className="row-title">Scan with phone camera</p>
              <p className="row-meta">Download shelf files or upload photos straight back to this PC.</p>
              <code className="qr-url">{lan.shelfUrl}</code>
              <button type="button" className="chip-btn" onClick={onStopShare}>
                Stop Wi-Fi Server
              </button>
            </div>
          </div>
        ) : (
          <div className="row-card">
            <div className="row-main">
              <span className="row-title">Starting local server...</span>
              <span className="row-meta">Waiting for LAN address</span>
            </div>
          </div>
        )}
      </div>
    );
  }

  return (
    <div className="panel-stack">
      <div className="panel-header-row">
        <span className="panel-kicker">File Shelf · {files.length}</span>
        <div className="row-actions">
          {files.length > 0 && (
            <button type="button" className="link-btn" onClick={onClearFiles}>
              Clear
            </button>
          )}
          <button
            type="button"
            className="chip-btn primary"
            onClick={() => {
              onStartShare();
              setShowQr(true);
            }}
          >
            Send to Phone
          </button>
        </div>
      </div>

      <form className="inline-form" onSubmit={handleManualAdd}>
        <input
          type="text"
          value={pathInput}
          onChange={(e) => setPathInput(e.target.value)}
          placeholder="Drop files on island or paste file path..."
          className="compact-input"
          aria-label="File path to add to shelf"
        />
        <button type="submit" className="chip-btn">
          Stage
        </button>
      </form>

      <div className="scroll-list">
        {files.length === 0 ? (
          <p className="panel-hint">
            Drag files onto the island while organizing folders, or open Send to Phone to receive uploads from mobile.
          </p>
        ) : (
          files.map((f) => (
            <div key={f.id} className="row-card">
              <div className="row-main">
                <span className="row-title">{f.name}</span>
                <span className="row-meta">{fmtBytes(f.sizeBytes)}</span>
              </div>
              <button
                type="button"
                className="mini-x"
                aria-label={`Remove ${f.name}`}
                onClick={() => onRemoveFile(f.id)}
              >
                ×
              </button>
            </div>
          ))
        )}
      </div>
    </div>
  );
};
