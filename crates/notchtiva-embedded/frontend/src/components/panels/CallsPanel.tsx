import React, { useState } from 'react';
import { AudioState } from '../../types';
import { MicIcon, VolumeIcon } from '../Icons';

interface Props {
  audio: AudioState;
  callSec: number;
  onToggleMic: () => void;
  onToggleSpeaker: () => void;
}

function fmtCall(sec: number): string {
  const m = Math.floor(sec / 60);
  const s = sec % 60;
  return `${m < 10 ? '0' : ''}${m}:${s < 10 ? '0' : ''}${s}`;
}

export const CallsPanel: React.FC<Props> = ({ audio, callSec, onToggleMic, onToggleSpeaker }) => {
  const [toneStatus, setToneStatus] = useState<string | null>(null);

  const playTestTone = () => {
    try {
      const ctx = new AudioContext();
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'sine';
      osc.frequency.value = 587.33;
      gain.gain.setValueAtTime(0.08, ctx.currentTime);
      gain.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + 0.32);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start();
      osc.stop(ctx.currentTime + 0.34);
      setToneStatus('587 Hz chime OK');
      window.setTimeout(() => setToneStatus(null), 2200);
    } catch {
      setToneStatus('Audio locked');
    }
  };

  return (
    <div className="panel-stack calls-panel-v2">
      <div className="panel-header-row">
        <span className="panel-kicker">Microphone & Calls</span>
        <span className="kbd-badge">Ctrl+Alt+M</span>
      </div>

      <button
        type="button"
        className={`mic-big-btn ${audio.micMuted ? 'muted' : 'live'}`}
        onClick={onToggleMic}
        disabled={!audio.micSupported}
      >
        <div className={`mic-orb ${audio.micMuted ? 'muted' : 'live'}`}>
          <MicIcon size={18} muted={audio.micMuted} />
        </div>
        <div className="mic-copy-col">
          <div className="mic-state-title">
            {!audio.micSupported
              ? 'No Capture Device'
              : audio.micMuted
                ? 'Microphone Muted'
                : 'Microphone Live'}
          </div>
          <div className="mic-state-sub">
            {audio.micActive
              ? `${audio.micAppName || 'Active call'} · ${fmtCall(callSec)}`
              : 'Tap card to mute or unmute system-wide'}
          </div>
        </div>
        <span className={`mic-pill-state ${audio.micMuted ? 'muted' : 'live'}`}>
          {audio.micMuted ? 'MUTED' : 'ON AIR'}
        </span>
      </button>

      <div className="calls-sub-grid">
        <button
          type="button"
          className={`calls-sub-card ${audio.masterMuted ? 'warn' : ''}`}
          onClick={onToggleSpeaker}
        >
          <VolumeIcon size={15} muted={audio.masterMuted} />
          <div className="calls-sub-meta">
            <span className="calls-sub-title">{audio.masterMuted ? 'Speakers Muted' : 'Speakers Active'}</span>
            <span className="calls-sub-desc">
              {audio.masterMuted ? 'Tap to restore output' : `Output ${Math.round(audio.masterVolume * 100)}%`}
            </span>
          </div>
        </button>

        <button type="button" className="calls-sub-card" onClick={playTestTone}>
          <span className="chime-dot" aria-hidden="true" />
          <div className="calls-sub-meta">
            <span className="calls-sub-title">{toneStatus || 'Speaker Check'}</span>
            <span className="calls-sub-desc">Play 587 Hz audio chime</span>
          </div>
        </button>
      </div>
    </div>
  );
};
