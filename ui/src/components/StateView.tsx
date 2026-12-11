import type { ReactNode } from 'react';
import type { Async } from '../hooks.ts';

interface Props<T> {
  result: Async<T>;
  onRetry: () => void;
  isEmpty?: (data: T) => boolean;
  emptyTitle?: string;
  emptyHint?: string;
  children: (data: T) => ReactNode;
}

/** One place for the four states every data view needs: loading, error, empty, ready. */
export function StateView<T>({ result, onRetry, isEmpty, emptyTitle, emptyHint, children }: Props<T>) {
  if (result.state === 'error') {
    return (
      <div className="state state-error" role="alert">
        <strong>Could not load this.</strong>
        <span>{result.message}</span>
        <button type="button" className="btn" onClick={onRetry}>Try again</button>
      </div>
    );
  }
  if (result.data === null) {
    return (
      <div className="state" role="status" aria-live="polite">
        <span className="skeleton" aria-hidden="true" />
        <span className="sr-only">Loading</span>
      </div>
    );
  }
  if (isEmpty?.(result.data)) {
    return (
      <div className="state">
        <strong>{emptyTitle ?? 'Nothing here yet'}</strong>
        <span>{emptyHint ?? 'Data appears after Hawkbyte has watched some traffic.'}</span>
      </div>
    );
  }
  return (
    <div className={result.state === 'loading' ? 'refreshing' : undefined} aria-busy={result.state === 'loading'}>
      {children(result.data)}
    </div>
  );
}
