// Shared UI primitives: cards, stats, badges, modals, toasts.
import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import { IconClose, IconInfo, IconWarning } from './icons';

export function Card({
  title,
  subtitle,
  actions,
  children,
  className = '',
  bodyClass = '',
}: {
  title?: React.ReactNode;
  subtitle?: React.ReactNode;
  actions?: React.ReactNode;
  children?: React.ReactNode;
  className?: string;
  bodyClass?: string;
}) {
  return (
    <section className={`card ${className}`}>
      {(title || actions) && (
        <header className="card-head">
          <div>
            {title && <h3>{title}</h3>}
            {subtitle && <div className="card-sub">{subtitle}</div>}
          </div>
          {actions && <div className="actions">{actions}</div>}
        </header>
      )}
      <div className={bodyClass || (title || actions ? 'card-body' : '')}>{children}</div>
    </section>
  );
}

export function Stat({
  label,
  value,
  hint,
  tone,
}: {
  label: string;
  value: React.ReactNode;
  hint?: React.ReactNode;
  tone?: 'accent' | 'green' | 'amber' | 'red';
}) {
  const color =
    tone === 'green'
      ? 'var(--green)'
      : tone === 'amber'
        ? 'var(--amber)'
        : tone === 'red'
          ? 'var(--red)'
          : tone === 'accent'
            ? 'var(--accent)'
            : undefined;
  return (
    <div className="stat">
      <div className="stat-label">{label}</div>
      <div className="stat-value" style={color ? { color } : undefined}>
        {value}
      </div>
      {hint && <div className="stat-hint">{hint}</div>}
    </div>
  );
}

export function Badge({
  tone = 'default',
  children,
}: {
  tone?: 'default' | 'ok' | 'warn' | 'err' | 'info' | 'violet';
  children: React.ReactNode;
}) {
  return <span className={`badge ${tone === 'default' ? '' : tone}`}>{children}</span>;
}

export function UsageBar({ used, total, extra = 0 }: { used: number; total: number; extra?: number }) {
  const pctUsed = total > 0 ? Math.min(100, (used / total) * 100) : 0;
  const pctExtra = total > 0 ? Math.min(100 - pctUsed, (extra / total) * 100) : 0;
  return (
    <div className="bar" title={`${used} used of ${total}`}>
      <i className="seg-used" style={{ width: `${pctUsed}%` }} />
      <i className="seg-copy" style={{ width: `${pctExtra}%` }} />
    </div>
  );
}

export function Progress({ percent }: { percent: number }) {
  return (
    <div className="progress">
      <i style={{ width: `${Math.max(0, Math.min(100, percent))}%` }} />
    </div>
  );
}

export function Empty({ title, hint, icon }: { title: string; hint?: string; icon?: React.ReactNode }) {
  return (
    <div className="empty">
      {icon}
      <b>{title}</b>
      {hint && <div style={{ maxWidth: '46ch' }}>{hint}</div>}
    </div>
  );
}

export function Field({
  label,
  hint,
  children,
}: {
  label: string;
  hint?: string;
  children: React.ReactNode;
}) {
  return (
    <div className="field">
      <label>{label}</label>
      {children}
      {hint && <div className="hint">{hint}</div>}
    </div>
  );
}

export function Modal({
  title,
  onClose,
  children,
  footer,
  wide,
}: {
  title: string;
  onClose: () => void;
  children: React.ReactNode;
  footer?: React.ReactNode;
  wide?: boolean;
}) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);
  return (
    <div className="overlay" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className={`modal ${wide ? 'wide' : ''}`}>
        <header className="modal-head">
          <h3>{title}</h3>
          <button className="btn ghost icon" onClick={onClose} aria-label="Close">
            <IconClose />
          </button>
        </header>
        <div className="modal-body">{children}</div>
        {footer && <footer className="modal-foot">{footer}</footer>}
      </div>
    </div>
  );
}

export function Tabs({
  tabs,
  active,
  onChange,
}: {
  tabs: { id: string; label: string }[];
  active: string;
  onChange: (id: string) => void;
}) {
  return (
    <div className="tabs">
      {tabs.map((t) => (
        <button key={t.id} className={`tab ${t.id === active ? 'on' : ''}`} onClick={() => onChange(t.id)}>
          {t.label}
        </button>
      ))}
    </div>
  );
}

// ------------------------------------------------------------------ toasts

type Toast = { id: number; kind: 'ok' | 'err' | 'info'; text: string };
type ToastApi = { push: (kind: Toast['kind'], text: string) => void };

const ToastCtx = createContext<ToastApi>({ push: () => {} });

export function useToast() {
  return useContext(ToastCtx);
}

export function ToastProvider({ children }: { children: React.ReactNode }) {
  const [items, setItems] = useState<Toast[]>([]);
  const push = useCallback((kind: Toast['kind'], text: string) => {
    const id = Date.now() + Math.random();
    setItems((list) => [...list, { id, kind, text }]);
    setTimeout(() => setItems((list) => list.filter((t) => t.id !== id)), 5200);
  }, []);
  const api = useMemo(() => ({ push }), [push]);
  return (
    <ToastCtx.Provider value={api}>
      {children}
      <div className="toasts">
        {items.map((t) => (
          <div key={t.id} className={`toast ${t.kind}`}>
            <span style={{ color: t.kind === 'err' ? 'var(--red)' : t.kind === 'ok' ? 'var(--green)' : 'var(--accent)' }}>
              {t.kind === 'err' ? <IconWarning /> : t.kind === 'ok' ? <IconInfo /> : <IconInfo />}
            </span>
            <span>{t.text}</span>
          </div>
        ))}
      </div>
    </ToastCtx.Provider>
  );
}

/** Wrap an async action: shows an error toast and returns null on failure. */
export function useAction() {
  const { push } = useToast();
  return useCallback(
    async <T,>(fn: () => Promise<T>, okMessage?: string): Promise<T | null> => {
      try {
        const r = await fn();
        if (okMessage) push('ok', okMessage);
        return r;
      } catch (e) {
        push('err', e instanceof Error ? e.message : String(e));
        return null;
      }
    },
    [push],
  );
}
