import type { CSSProperties } from 'react';

interface Props<T extends string> {
  label: string;
  name: string;
  options: readonly T[];
  value: T;
  onChange: (v: T) => void;
}

/** Radio group styled as a segmented control; the thumb slides between options. */
export function Segmented<T extends string>({ label, name, options, value, onChange }: Props<T>) {
  const style = { '--n': options.length, '--i': Math.max(0, options.indexOf(value)) } as CSSProperties;
  return (
    <div className="seg" role="radiogroup" aria-label={label} style={style}>
      {options.map((o) => (
        <label key={o} className={o === value ? 'on' : undefined}>
          <input type="radio" name={name} value={o} checked={o === value} onChange={() => onChange(o)} />
          <span>{o}</span>
        </label>
      ))}
    </div>
  );
}
