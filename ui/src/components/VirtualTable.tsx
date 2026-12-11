import { useState, type ReactNode } from 'react';
import { visibleWindow } from '../format.ts';
import { Icon } from './Icon.tsx';

export interface Column<T> {
  key: string;
  header: string;
  width: string;
  numeric?: boolean;
  render: (row: T) => ReactNode;
}

interface Props<T> {
  rows: readonly T[];
  columns: readonly Column<T>[];
  rowKey: (row: T) => string | number;
  onOpen?: (row: T) => void;
  openLabel?: (row: T) => string;
  label: string;
  height?: number;
}

const ROW = 44;

/** Fixed-row-height virtual list that keeps table semantics for screen readers. */
export function VirtualTable<T>({ rows, columns, rowKey, onOpen, openLabel, label, height = 440 }: Props<T>) {
  const [top, setTop] = useState(0);
  const { start, end } = visibleWindow(top, height, ROW, rows.length);
  const template = [...columns.map((c) => c.width), ...(onOpen ? ['20px'] : [])].join(' ');

  return (
    <div className="vt" role="table" aria-label={label} aria-rowcount={rows.length + 1}>
      <div className="vt-inner">
        <div className="vt-head" role="row" style={{ gridTemplateColumns: template }}>
          {columns.map((c) => (
            <div key={c.key} role="columnheader" className={c.numeric ? 'num' : undefined}>{c.header}</div>
          ))}
          {onOpen && <div role="columnheader" className="sr-only">Open</div>}
        </div>
        <div
          className="vt-body"
          style={{ height: Math.min(height, Math.max(ROW, rows.length * ROW)) }}
          onScroll={(e) => setTop(e.currentTarget.scrollTop)}
          tabIndex={0}
          aria-label={`${label} rows`}
        >
          <div style={{ height: rows.length * ROW, position: 'relative' }}>
            {rows.slice(start, end).map((row, i) => {
              const idx = start + i;
              return (
                <div
                  key={rowKey(row)}
                  role="row"
                  aria-rowindex={idx + 2}
                  className={onOpen ? 'vt-row clickable' : 'vt-row'}
                  style={{ gridTemplateColumns: template, transform: `translateY(${idx * ROW}px)`, height: ROW }}
                >
                  {columns.map((c, ci) => (
                    <div key={c.key} role="cell" className={c.numeric ? 'num' : undefined}>
                      {ci === 0 && onOpen ? (
                        <button type="button" className="cell-btn" onClick={() => onOpen(row)} aria-label={openLabel?.(row)}>
                          {c.render(row)}
                        </button>
                      ) : (
                        c.render(row)
                      )}
                    </div>
                  ))}
                  {onOpen && <div role="cell" aria-hidden="true"><span className="chev"><Icon name="chevron" size={16} /></span></div>}
                </div>
              );
            })}
          </div>
        </div>
      </div>
    </div>
  );
}
