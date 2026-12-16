import React, { useState } from 'react';
import { ControlsState, SystemStats } from '../../types';

interface Props {
  controls: ControlsState;
  stats: SystemStats;
  gameStrip: boolean;
  onVolume: (v: number) => void;
  onToggleMute: () => void;
  onBrightness: (b: number) => void;
  onToggleRadio: (kind: 'wifi' | 'bluetooth' | 'night_light' | 'power') => void;
  onToggleKeepAwake: () => void;
  onToggleGameStrip: () => void;
}

export const ControlsPanel: React.FC<Props> = ({
  controls,
  stats,
  gameStrip,
  onVolume,
  onToggleMute,
  onBrightness,
  onToggleRadio,
  onToggleKeepAwake,
  onToggleGameStrip,
}) => {
  const [notice, setNotice] = useState<string | null>(null);

  return (
    <div className="panel-stack">
      <div className="panel-header-row">
        <span className="panel-kicker">Quick Controls</span>
        <span className="panel-sub">{stats.displayServer}</span>
      </div>

      <div className="controls-sliders">
        <label className="control-slider-row">
          <span className="ctrl-label">Volume</span>
          <input
            type="range"
            min={0}
            max={100}
            value={Math.round((controls.muted ? 0 : controls.volume) * 100)}
            onChange={(e) => onVolume(Number(e.target.value) / 100)}
          />
          <span className="mono-time">{controls.muted ? 'Mute' : `${Math.round(controls.volume * 100)}%`}</span>
        </label>

        <label className="control-slider-row">
          <span className="ctrl-label">Bright</span>
          <input
            type="range"
            min={0}
            max={100}
            disabled={!controls.capabilities.brightness}
            value={controls.brightness ?? 75}
            onChange={(e) => onBrightness(Number(e.target.value))}
          />
          <span className="mono-time">
            {controls.brightness != null ? `${controls.brightness}%` : 'N/A'}
          </span>
        </label>
      </div>

      <div className="controls-grid controls-grid-v2">
        <button
          type="button"
          className={`ctrl-tile ${controls.keepAwake ? 'active awake' : ''}`}
          aria-pressed={controls.keepAwake}
          onClick={() => {
            onToggleKeepAwake();
            setNotice(
              controls.keepAwake
                ? 'Screen sleep policy restored to system timer.'
                : 'Keep Awake locked: display and PC will stay awake.',
            );
          }}
        >
          {controls.keepAwake ? 'Keep Awake: On' : 'Keep Awake'}
        </button>
        <button
          type="button"
          className={`ctrl-tile ${controls.muted ? 'active' : ''}`}
          aria-pressed={controls.muted}
          onClick={onToggleMute}
        >
          {controls.muted ? 'Unmute Audio' : 'Mute Audio'}
        </button>
        <button
          type="button"
          className={`ctrl-tile ${controls.wifiEnabled ? 'active' : ''}`}
          onClick={() => {
            onToggleRadio('wifi');
            if (!controls.capabilities.wifi) setNotice('Opened Windows Wi-Fi settings.');
          }}
        >
          {controls.capabilities.wifi ? 'Wi-Fi' : 'Wi-Fi ↗'}
        </button>
        <button
          type="button"
          className={`ctrl-tile ${controls.bluetoothEnabled ? 'active' : ''}`}
          onClick={() => {
            onToggleRadio('bluetooth');
            if (!controls.capabilities.bluetooth) setNotice('Opened Windows Bluetooth settings.');
          }}
        >
          {controls.capabilities.bluetooth ? 'Bluetooth' : 'Bluetooth ↗'}
        </button>
        <button
          type="button"
          className="ctrl-tile"
          onClick={() => {
            onToggleRadio('night_light');
            setNotice('Opened display Night Light settings.');
          }}
        >
          Night Light ↗
        </button>
        <button
          type="button"
          className={`ctrl-tile ${gameStrip ? 'active' : ''}`}
          aria-pressed={gameStrip}
          onClick={onToggleGameStrip}
        >
          Game Strip {gameStrip ? 'On' : 'Off'}
        </button>
      </div>

      {!controls.capabilities.brightness && (
        <p className="panel-hint">
          Direct brightness requires a laptop panel or DDC/CI external monitor.
        </p>
      )}
      {notice && <p className="panel-hint">{notice}</p>}
    </div>
  );
};
