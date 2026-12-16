import React, { useMemo, useState } from 'react';
import { ClipboardEntry } from '../../types';
import { isTauriRuntime } from '../../lib/bridge';

interface Props {
  entries: ClipboardEntry[];
  onCopy: (id: string, fallbackText?: string) => void;
  onTogglePin: (id: string) => void;
  onRemove: (id: string) => void;
  onClearUnpinned: () => void;
  onAddPreviewItem?: (text: string) => void;
}

const FILTERS = [
  { id: 'all', label: 'All' },
  { id: 'text', label: 'Text' },
  { id: 'link', label: 'Links' },
  { id: 'image', label: 'Images' },
  { id: 'file', label: 'Files' },
];

export const ClipboardPanel: React.FC<Props> = ({
  entries,
  onCopy,
  onTogglePin,
  onRemove,
  onClearUnpinned,
  onAddPreviewItem,
}) => {
  const [filter, setFilter] = useState('all');
  const [query, setQuery] = useState('');
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [previewInput, setPreviewInput] = useState('');

  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    return entries.filter((e) => {
      if (filter !== 'all' && e.kind !== filter) return false;
      if (q && !e.preview.toLowerCase().includes(q) && !e.content.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [entries, filter, query]);

  return (
    <div className="panel-stack">
      <div className="panel-header-row">
        <div className="chip-tabs" role="tablist" aria-label="Clipboard type filter">
          {FILTERS.map((f) => (
            <button
              key={f.id}
              type="button"
              role="tab"
              aria-selected={filter === f.id}
              className={`filter-chip ${filter === f.id ? 'active' : ''}`}
              onClick={() => setFilter(f.id)}
            >
              {f.label}
            </button>
          ))}
        </div>
        {entries.some((e) => !e.pinned) && (
          <button type="button" className="link-btn" onClick={onClearUnpinned}>
            Clear
          </button>
        )}
      </div>

      <div className="inline-form">
        <input
          type="search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search clipboard..."
          className="compact-input"
          aria-label="Search clipboard history"
        />
        {!isTauriRuntime() && onAddPreviewItem && (
          <>
            <input
              type="text"
              value={previewInput}
              onChange={(e) => setPreviewInput(e.target.value)}
              placeholder="Sample copy..."
              className="compact-input short"
              aria-label="Add sample clipboard item"
            />
            <button
              type="button"
              className="chip-btn"
              onClick={() => {
                if (!previewInput.trim()) return;
                onAddPreviewItem(previewInput.trim());
                setPreviewInput('');
              }}
            >
              Add
            </button>
          </>
        )}
      </div>

      <div className="scroll-list">
        {visible.length === 0 ? (
          <p className="panel-hint">
            {entries.length === 0
              ? 'Clipboard history is empty. Copy text, links, files, or screenshots to collect them here.'
              : 'No clipboard items match your filter.'}
          </p>
        ) : (
          visible.map((item) => (
            <div key={item.id} className="row-card">
              <button
                type="button"
                className="clip-copy-area"
                onClick={() => {
                  onCopy(item.id, item.content);
                  setCopiedId(item.id);
                  setTimeout(() => setCopiedId((prev) => (prev === item.id ? null : prev)), 1200);
                }}
              >
                {item.imageDataUrl && (
                  <img src={item.imageDataUrl} alt="Copied preview" className="clip-thumb" />
                )}
                <div className="row-main">
                  <span className="row-title">
                    {copiedId === item.id ? 'Copied to clipboard' : item.preview}
                  </span>
                  <span className="row-meta">{item.kind}</span>
                </div>
              </button>
              <div className="row-actions">
                <button
                  type="button"
                  className={`chip-btn ${item.pinned ? 'primary' : ''}`}
                  aria-label={item.pinned ? 'Unpin item' : 'Pin item'}
                  onClick={() => onTogglePin(item.id)}
                >
                  {item.pinned ? 'Pinned' : 'Pin'}
                </button>
                <button
                  type="button"
                  className="mini-x"
                  aria-label="Delete clipboard entry"
                  onClick={() => onRemove(item.id)}
                >
                  ×
                </button>
              </div>
            </div>
          ))
        )}
      </div>
    </div>
  );
};
