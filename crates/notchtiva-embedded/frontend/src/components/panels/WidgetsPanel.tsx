import React, { useEffect, useState } from 'react';
import { PrayerMethod, SystemStats, TodoItem, WaterLog } from '../../types';
import { computePrayerSnapshot, PRAYER_CITIES } from '../../lib/prayer';
import { WaterDropIcon } from '../Icons';

interface Props {
  stats: SystemStats;
  todos: TodoItem[];
  focusSecLeft: number;
  focusRunning: boolean;
  focusRound: number;
  use24hClock: boolean;
  enableWeather: boolean;
  weatherCity: string;
  prayerCity: string;
  prayerMethod: PrayerMethod;
  prayerPauseMedia: boolean;
  waterLog: WaterLog;
  waterGoalMl: number;
  waterGlassMl: number;
  waterReminderOn: boolean;
  onToggleFocus: () => void;
  onResetFocus: (mins: number, round?: number) => void;
  onSelectFocusRound: (round: number) => void;
  onAddTodo: (text: string) => void;
  onToggleTodo: (id: string) => void;
  onRemoveTodo: (id: string) => void;
  onEnableWeather: (city: string) => void;
  onChangePrayerCity: (city: string) => void;
  onTogglePrayerPause: () => void;
  onDrinkWater: (ml: number) => void;
  onUndoWater: (ml: number) => void;
  onToggleWaterReminder: () => void;
}

interface WeatherSnapshot {
  tempC: number;
  label: string;
  city: string;
}

type WidgetSubTab = 'today' | 'prayer' | 'water';

const FOCUS_ROUNDS = [
  { id: 1, label: '1', mins: 25 },
  { id: 2, label: '2', mins: 25 },
  { id: 3, label: '3', mins: 25 },
  { id: 4, label: '4', mins: 25 },
  { id: 5, label: 'Long', mins: 15 },
];

export const WidgetsPanel: React.FC<Props> = ({
  stats,
  todos,
  focusSecLeft,
  focusRunning,
  focusRound,
  use24hClock,
  enableWeather,
  weatherCity,
  prayerCity,
  prayerMethod,
  prayerPauseMedia,
  waterLog,
  waterGoalMl,
  waterGlassMl,
  waterReminderOn,
  onToggleFocus,
  onResetFocus,
  onSelectFocusRound,
  onAddTodo,
  onToggleTodo,
  onRemoveTodo,
  onEnableWeather,
  onChangePrayerCity,
  onTogglePrayerPause,
  onDrinkWater,
  onUndoWater,
  onToggleWaterReminder,
}) => {
  const [subTab, setSubTab] = useState<WidgetSubTab>('today');
  const [todoText, setTodoText] = useState('');
  const [cityInput, setCityInput] = useState(weatherCity || 'Jakarta');
  const [weather, setWeather] = useState<WeatherSnapshot | null>(null);
  const [weatherState, setWeatherState] = useState<'idle' | 'loading' | 'error'>('idle');
  const [now, setNow] = useState(() => new Date());

  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 10000);
    return () => clearInterval(id);
  }, []);

  useEffect(() => {
    if (!enableWeather || !weatherCity.trim()) {
      setWeather(null);
      return;
    }
    let cancelled = false;
    setWeatherState('loading');
    fetch(`https://geocoding-api.open-meteo.com/v1/search?name=${encodeURIComponent(weatherCity)}&count=1`)
      .then((r) => r.json())
      .then((geo) => {
        const hit = geo?.results?.[0];
        if (!hit) throw new Error('City not found');
        return fetch(
          `https://api.open-meteo.com/v1/forecast?latitude=${hit.latitude}&longitude=${hit.longitude}&current=temperature_2m,weather_code`,
        )
          .then((r) => r.json())
          .then((w) => ({
            tempC: Math.round(w.current.temperature_2m),
            label: weatherCodeLabel(w.current.weather_code),
            city: hit.name,
          }));
      })
      .then((snap) => {
        if (!cancelled) {
          setWeather(snap);
          setWeatherState('idle');
        }
      })
      .catch(() => {
        if (!cancelled) setWeatherState('error');
      });
    return () => {
      cancelled = true;
    };
  }, [enableWeather, weatherCity]);

  const timeStr = now.toLocaleTimeString([], {
    hour: '2-digit',
    minute: '2-digit',
    hour12: !use24hClock,
  });
  const dateStr = now.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric' });
  const fm = Math.floor(focusSecLeft / 60);
  const fs = focusSecLeft % 60;
  const focusStr = `${fm < 10 ? '0' : ''}${fm}:${fs < 10 ? '0' : ''}${fs}`;

  const prayer = computePrayerSnapshot(prayerCity, prayerMethod, now);
  const waterPct = Math.min(100, Math.round((waterLog.totalMl / Math.max(250, waterGoalMl)) * 100));
  const waterHours = [9, 10, 11, 12, 13, 14, 15, 17, 19, 21];

  return (
    <div className="widgets-layout">
      <div className="panel-header-row">
        <div className="chip-tabs" role="tablist" aria-label="Widgets pages">
          <button
            type="button"
            role="tab"
            aria-selected={subTab === 'today'}
            className={`filter-chip ${subTab === 'today' ? 'active' : ''}`}
            onClick={() => setSubTab('today')}
          >
            Today & Focus
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={subTab === 'prayer'}
            className={`filter-chip ${subTab === 'prayer' ? 'active' : ''}`}
            onClick={() => setSubTab('prayer')}
          >
            Prayer · {prayer.next.label}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={subTab === 'water'}
            className={`filter-chip ${subTab === 'water' ? 'active' : ''}`}
            onClick={() => setSubTab('water')}
          >
            Water · {waterPct}%
          </button>
        </div>
        <span className="mono-time">{dateStr}</span>
      </div>

      {subTab === 'today' && (
        <>
          <div className="widget-card wide">
            <div className="widget-clock-row">
              <div>
                <div className="clock-big">{timeStr}</div>
                <div className="pomo-rounds">
                  {FOCUS_ROUNDS.map((r) => (
                    <button
                      key={r.id}
                      type="button"
                      className={`pomo-round-pill ${focusRound === r.id ? 'on' : ''}`}
                      onClick={() => onSelectFocusRound(r.id)}
                      title={r.id === 5 ? 'Long break (15m)' : `Focus round ${r.id} of 4`}
                    >
                      {r.label}
                    </button>
                  ))}
                </div>
              </div>
              <div className="focus-box">
                <span className="focus-time">{focusStr}</span>
                <div className="focus-btns">
                  <button type="button" className="chip-btn primary" onClick={onToggleFocus}>
                    {focusRunning ? 'Pause' : 'Start'}
                  </button>
                  <button type="button" className="chip-btn" onClick={() => onResetFocus(focusRound === 5 ? 15 : 25)}>
                    Reset
                  </button>
                </div>
              </div>
            </div>
          </div>

          <div className="widget-grid-two">
            <div className="widget-card">
              <span className="widget-label">System</span>
              <div className="stat-line">
                <span>CPU</span>
                <span className="mono-num">
                  {stats.cpuPercent.toFixed(0)}%
                  {stats.cpuTempC != null ? ` · ${Math.round(stats.cpuTempC)}°C` : ''}
                </span>
              </div>
              <div className="stat-line">
                <span>RAM</span>
                <span className="mono-num">
                  {stats.ramTotalGb > 0 ? `${stats.ramUsedGb.toFixed(1)}/${stats.ramTotalGb.toFixed(0)}G` : '--'}
                </span>
              </div>
              <div className="stat-line">
                <span>{stats.batteryPercent != null ? 'Battery' : stats.gpuPercent != null ? 'GPU' : 'Host'}</span>
                <span className="mono-num">
                  {stats.batteryPercent != null
                    ? `${stats.batteryPercent}%${stats.batteryCharging ? ' Charging' : ''}`
                    : stats.gpuPercent != null
                      ? `${Math.round(stats.gpuPercent)}%`
                      : stats.osLabel}
                </span>
              </div>
            </div>

            <div className="widget-card">
              <span className="widget-label">Weather (Opt-in)</span>
              {!enableWeather ? (
                <div className="weather-optin">
                  <input
                    type="text"
                    value={cityInput}
                    onChange={(e) => setCityInput(e.target.value)}
                    placeholder="City"
                    className="compact-input"
                    aria-label="Weather city"
                  />
                  <button type="button" className="chip-btn primary" onClick={() => onEnableWeather(cityInput)}>
                    Load
                  </button>
                </div>
              ) : weatherState === 'loading' ? (
                <p className="widget-muted">Fetching forecast...</p>
              ) : weatherState === 'error' ? (
                <p className="panel-error">Weather unavailable. Check city or network.</p>
              ) : weather ? (
                <div>
                  <div className="weather-temp">{weather.tempC}°C</div>
                  <div className="widget-muted">
                    {weather.label} · {weather.city}
                  </div>
                </div>
              ) : null}
            </div>
          </div>

          <div className="widget-card wide">
            <form
              className="inline-form"
              onSubmit={(e) => {
                e.preventDefault();
                if (!todoText.trim()) return;
                onAddTodo(todoText.trim());
                setTodoText('');
              }}
            >
              <input
                type="text"
                value={todoText}
                onChange={(e) => setTodoText(e.target.value)}
                placeholder="Quick to-do item..."
                className="compact-input"
                aria-label="New to-do item"
              />
              <button type="submit" className="chip-btn primary">
                Add
              </button>
            </form>
            {todos.length > 0 && (
              <div className="todo-list">
                {todos.slice(0, 3).map((t) => (
                  <div key={t.id} className="todo-row">
                    <label className="todo-check">
                      <input type="checkbox" checked={t.done} onChange={() => onToggleTodo(t.id)} />
                      <span className={t.done ? 'done-text' : ''}>{t.text}</span>
                    </label>
                    <button
                      type="button"
                      className="mini-x"
                      aria-label={`Delete ${t.text}`}
                      onClick={() => onRemoveTodo(t.id)}
                    >
                      ×
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        </>
      )}

      {subTab === 'prayer' && (
        <div className="prayer-card">
          <div className="prayer-left">
            <div className="prayer-city-row">
              <select
                value={prayer.city}
                aria-label="Prayer city"
                className="prayer-select"
                onChange={(e) => onChangePrayerCity(e.target.value)}
              >
                {PRAYER_CITIES.map((c) => (
                  <option key={c.name} value={c.name}>
                    {c.name}
                  </option>
                ))}
              </select>
              <button
                type="button"
                className={`chip-btn ${prayerPauseMedia ? 'primary' : ''}`}
                aria-pressed={prayerPauseMedia}
                title="Pause media automatically when prayer time arrives"
                onClick={onTogglePrayerPause}
              >
                {prayerPauseMedia ? 'Mute: On' : 'Mute: Off'}
              </button>
            </div>
            <div className="widget-label">Next prayer</div>
            <div className="prayer-next-name">{prayer.next.label}</div>
            <div className="prayer-next-meta">
              <span className="mono-num">{prayer.next.timeText}</span>
              <span className="prayer-countdown">{prayer.countdownText}</span>
            </div>
            <div className="prayer-bar-track" aria-hidden="true">
              <div className="prayer-bar-fill" style={{ width: `${Math.round(prayer.segmentProgress * 100)}%` }} />
            </div>
          </div>

          <div className="prayer-right">
            <svg viewBox="0 0 180 74" className="prayer-arc-svg" aria-hidden="true">
              <defs>
                <linearGradient id="notchtivaPrayerGrad" x1="0%" y1="0%" x2="100%" y2="0%">
                  <stop offset="0%" stopColor="#19B8FF" />
                  <stop offset="55%" stopColor="#2D5BFF" />
                  <stop offset="100%" stopColor="#7B4BFF" />
                </linearGradient>
              </defs>
              <line x1="8" y1="62" x2="172" y2="62" stroke="rgba(255,255,255,0.12)" strokeWidth="1" />
              <path
                d="M 14 62 Q 90 -8 166 62"
                fill="none"
                stroke="rgba(255,255,255,0.16)"
                strokeWidth="2"
              />
              <path
                d="M 14 62 Q 90 -8 166 62"
                fill="none"
                stroke="url(#notchtivaPrayerGrad)"
                strokeWidth="2.4"
                strokeDasharray="195"
                strokeDashoffset={Math.round(195 * (1 - prayer.dayProgress))}
              />
              {prayer.items.map((item, idx) => {
                const t = idx / (prayer.items.length - 1);
                const x = (1 - t) * (1 - t) * 14 + 2 * (1 - t) * t * 90 + t * t * 166;
                const y = (1 - t) * (1 - t) * 62 + 2 * (1 - t) * t * -8 + t * t * 62;
                const isNext = item.id === prayer.next.id;
                return (
                  <g key={item.id}>
                    <circle
                      cx={x}
                      cy={y}
                      r={isNext ? 4 : 2.5}
                      fill={isNext ? '#FFE9A8' : 'rgba(255,255,255,0.45)'}
                    />
                  </g>
                );
              })}
            </svg>
            <div className="prayer-times-row">
              {prayer.items.map((item) => (
                <div key={item.id} className={`prayer-slot ${item.id === prayer.next.id ? 'on' : ''}`}>
                  <span>{item.label}</span>
                  <strong>{item.timeText}</strong>
                </div>
              ))}
            </div>
          </div>
        </div>
      )}

      {subTab === 'water' && (
        <div className="water-card">
          <div className="water-left">
            <div className="water-top-meta">
              <div>
                <div className="water-total">
                  <strong>{(waterLog.totalMl / 1000).toFixed(2)}</strong>
                  <span> / {(waterGoalMl / 1000).toFixed(1)} L</span>
                </div>
                <div className="widget-muted">
                  Today · {waterPct}% · {waterLog.totalMl >= waterGoalMl ? 'Goal reached' : `${waterGoalMl - waterLog.totalMl} ml left`}
                </div>
              </div>
              <button
                type="button"
                className={`chip-btn ${waterReminderOn ? 'primary' : ''}`}
                aria-pressed={waterReminderOn}
                onClick={onToggleWaterReminder}
              >
                {waterReminderOn ? 'Alerts On' : 'Alerts Off'}
              </button>
            </div>
            <div className="water-prog-track" aria-hidden="true">
              <div className="water-prog-fill" style={{ width: `${waterPct}%` }} />
            </div>
            <div className="row-actions">
              <button type="button" className="chip-btn primary water-drink-btn" onClick={() => onDrinkWater(waterGlassMl)}>
                <WaterDropIcon size={12} /> +{waterGlassMl} ml Drink
              </button>
              <button
                type="button"
                className="chip-btn"
                disabled={waterLog.totalMl <= 0}
                onClick={() => onUndoWater(waterGlassMl)}
              >
                Undo
              </button>
            </div>
          </div>

          <div className="water-chart-box" aria-label="Hourly water intake chart">
            <div className="water-bars">
              {waterHours.map((hr) => {
                const ml = waterLog.hourlyMl[hr] || 0;
                const hPct = Math.min(100, Math.round((ml / 400) * 100));
                return (
                  <div key={hr} className="water-bar-col" title={`${String(hr).padStart(2, '0')}:00 · ${ml} ml`}>
                    <div className="water-bar-track">
                      <div className="water-bar-fill" style={{ height: `${hPct}%` }} />
                    </div>
                    <span>{String(hr).padStart(2, '0')}</span>
                  </div>
                );
              })}
            </div>
          </div>
        </div>
      )}
    </div>
  );
};

function weatherCodeLabel(code: number): string {
  if (code === 0) return 'Clear';
  if (code <= 3) return 'Cloudy';
  if (code >= 51 && code <= 67) return 'Rain';
  if (code >= 71 && code <= 77) return 'Snow';
  if (code >= 95) return 'Storm';
  return 'Mild';
}
