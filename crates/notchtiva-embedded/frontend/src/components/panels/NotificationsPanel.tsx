import React, { useState } from 'react';
import { ReminderItem } from '../../types';

interface Props {
  reminders: ReminderItem[];
  notifications: Array<{ id: string; title: string; body: string; timeLabel: string }>;
  onAddReminder: (title: string, minutes: number) => void;
  onSnoozeReminder: (id: string) => void;
  onDoneReminder: (id: string) => void;
  onClearNotifications: () => void;
}

export const NotificationsPanel: React.FC<Props> = ({
  reminders,
  notifications,
  onAddReminder,
  onSnoozeReminder,
  onDoneReminder,
  onClearNotifications,
}) => {
  const [title, setTitle] = useState('');
  const [mins, setMins] = useState(15);

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!title.trim()) return;
    onAddReminder(title.trim(), Math.max(1, mins));
    setTitle('');
  };

  const now = Date.now();
  const activeReminders = reminders.filter((r) => !r.done);

  return (
    <div className="panel-stack">
      <div className="panel-header-row">
        <span className="panel-kicker">Reminders & Alerts</span>
        {notifications.length > 0 && (
          <button type="button" className="link-btn" onClick={onClearNotifications}>
            Clear alerts
          </button>
        )}
      </div>

      <form className="inline-form" onSubmit={submit}>
        <input
          type="text"
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          placeholder="Remind me to..."
          className="compact-input"
          aria-label="Reminder text"
        />
        <select
          value={mins}
          onChange={(e) => setMins(Number(e.target.value))}
          className="compact-select"
          aria-label="Minutes until reminder"
        >
          <option value={5}>5m</option>
          <option value={15}>15m</option>
          <option value={30}>30m</option>
          <option value={60}>1h</option>
        </select>
        <button type="submit" className="chip-btn primary">
          Set
        </button>
      </form>

      <div className="scroll-list">
        {activeReminders.map((r) => {
          const leftMin = Math.ceil((r.dueAtMs - now) / 60000);
          const due = leftMin <= 0;
          return (
            <div key={r.id} className={`row-card ${due ? 'highlight' : ''}`}>
              <div className="row-main">
                <span className="row-title">{r.title}</span>
                <span className="row-meta">{due ? 'Due now' : `in ${leftMin}m`}</span>
              </div>
              <div className="row-actions">
                <button type="button" className="chip-btn" onClick={() => onSnoozeReminder(r.id)}>
                  +10m
                </button>
                <button type="button" className="chip-btn primary" onClick={() => onDoneReminder(r.id)}>
                  Done
                </button>
              </div>
            </div>
          );
        })}

        {notifications.map((n) => (
          <div key={n.id} className="row-card">
            <div className="row-main">
              <span className="row-title">{n.title}</span>
              <span className="row-meta">{n.body}</span>
            </div>
            <span className="mono-time">{n.timeLabel}</span>
          </div>
        ))}

        {activeReminders.length === 0 && notifications.length === 0 && (
          <p className="panel-hint">No active reminders or alerts. Set a quick timer above.</p>
        )}
      </div>
    </div>
  );
};
