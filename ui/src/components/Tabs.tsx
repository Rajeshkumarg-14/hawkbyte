import { useRef, type CSSProperties, type KeyboardEvent } from 'react';

interface Props<T extends string> {
  label: string;
  idPrefix: string;
  tabs: readonly { id: T; label: string }[];
  value: T;
  onChange: (v: T) => void;
}

/** WAI-ARIA tabs: arrow keys move focus and selection, with a sliding underline. */
export function Tabs<T extends string>({ label, idPrefix, tabs, value, onChange }: Props<T>) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const index = Math.max(0, tabs.findIndex((t) => t.id === value));
  const style = { '--n': tabs.length, '--i': index } as CSSProperties;

  function onKey(e: KeyboardEvent<HTMLDivElement>) {
    const move = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : e.key === 'Home' ? -index : e.key === 'End' ? tabs.length - 1 - index : 0;
    if (!move) return;
    e.preventDefault();
    const next = (index + move + tabs.length) % tabs.length;
    const t = tabs[next];
    if (t) {
      onChange(t.id);
      refs.current[next]?.focus();
    }
  }

  return (
    <div className="tabs" role="tablist" aria-label={label} style={style} onKeyDown={onKey}>
      {tabs.map((t, i) => (
        <button
          key={t.id}
          ref={(el) => { refs.current[i] = el; }}
          type="button"
          role="tab"
          id={`${idPrefix}-${t.id}`}
          aria-selected={t.id === value}
          aria-controls={`${idPrefix}-panel`}
          tabIndex={t.id === value ? 0 : -1}
          className="tab"
          onClick={() => onChange(t.id)}
        >
          {t.label}
        </button>
      ))}
    </div>
  );
}
