import React from 'react';
import { AgentStatus, LanShareState } from '../../types';

interface Props {
  agents: AgentStatus[];
  lan: LanShareState;
  onStartDeck: () => void;
  onStopDeck: () => void;
  onApprovePhone: () => void;
  onDisconnectPhone: () => void;
  onRefreshAgents: () => void;
}

export const AgentsDeckPanel: React.FC<Props> = ({
  agents,
  lan,
  onStartDeck,
  onStopDeck,
  onApprovePhone,
  onDisconnectPhone,
  onRefreshAgents,
}) => {
  return (
    <div className="panel-stack">
      <div className="panel-header-row">
        <span className="panel-kicker">AI Agents</span>
        <button type="button" className="link-btn" onClick={onRefreshAgents}>
          Refresh
        </button>
      </div>

      {agents.length === 0 ? (
        <p className="panel-hint">
          No local coding agent processes detected (Claude Code, Codex, OpenCode, Gemini CLI, Aider, Hermes).
        </p>
      ) : (
        <div className="agent-list">
          {agents.slice(0, 4).map((a) => (
            <div key={a.id} className="row-card">
              <div className="row-main">
                <span className="row-title">{a.name}</span>
                <span className="row-meta">{a.detail}</span>
              </div>
              <span className={`agent-badge ${a.status}`}>{a.status}</span>
            </div>
          ))}
        </div>
      )}

      <div className="deck-divider" />

      <div className="panel-header-row">
        <span className="panel-kicker">PC Deck (Phone Remote)</span>
        {!lan.running ? (
          <button type="button" className="chip-btn primary" onClick={onStartDeck}>
            Turn On
          </button>
        ) : (
          <button type="button" className="chip-btn" onClick={onStopDeck}>
            Turn Off
          </button>
        )}
      </div>

      {lan.error && <p className="panel-error">{lan.error}</p>}

      {lan.running && lan.deckQrSvg && (
        <div className="qr-stage compact">
          <div className="qr-box small" dangerouslySetInnerHTML={{ __html: lan.deckQrSvg }} />
          <div className="qr-info">
            {lan.pendingDevice ? (
              <>
                <p className="row-title">Phone waiting: {lan.pendingDevice}</p>
                <div className="row-actions">
                  <button type="button" className="chip-btn primary" onClick={onApprovePhone}>
                    Allow Phone
                  </button>
                  <button type="button" className="chip-btn" onClick={onDisconnectPhone}>
                    Deny
                  </button>
                </div>
              </>
            ) : lan.pairedDevice ? (
              <>
                <p className="row-title">Paired: {lan.pairedDevice}</p>
                <button type="button" className="chip-btn" onClick={onDisconnectPhone}>
                  Disconnect
                </button>
              </>
            ) : (
              <>
                <p className="row-title">Scan to open Deck in mobile browser</p>
                <code className="qr-url">{lan.deckUrl}</code>
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
};
