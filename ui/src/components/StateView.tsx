import type { ReactNode } from 'react';
import type { Async } from '../hooks.ts';
import { Icon } from './Icon.tsx';
import { SkeletonBlock, SkeletonChart, SkeletonRows } from './Skeleton.tsx';

interface Props<T> {
  result: Async<T>;
  onRetry: () => void;
  /** Shape of the loading placeholder: match the content that will replace it. */
  skeleton?: 'chart' | 'rows' | 'block';
  isEmpty?: (data: T) => boolean;
  emptyTitle?: string;
  emptyHint?: string;
  children: (data: T) => ReactNode;
}

/** One place for the four states every data view needs: loading, error, empty, ready. */
export function StateView<T>({ result, onRetry, skeleton = 'block', isEmpty, emptyTitle, emptyHint, children }: Props<T>) {
  if (result.state === 'error') {
    return (
      <div className="state state-error fade-in" role="alert">
        <span className="state-icon"><Icon name="alert" size={24} /></span>
        <strong>Could not load this</strong>
        <span>{result.message}</span>
        <button type="button" className="btn" onClick={onRetry}>
          <Icon name="refresh" size={16} /> Try again
        </button>
      </div>
    );
  }
  if (result.data === null) {
    return (
      <div role="status" aria-live="polite">
        {skeleton === 'chart' ? <SkeletonChart /> : skeleton === 'rows' ? <SkeletonRows /> : <SkeletonBlock />}
        <span className="sr-only">Loading</span>
      </div>
    );
  }
  if (isEmpty?.(result.data)) {
    return (
      <div className="state fade-in">
        <span className="state-icon"><Icon name="inbox" size={24} /></span>
        <strong>{emptyTitle ?? 'Nothing here yet'}</strong>
        <span>{emptyHint ?? 'Data appears after Hawkbyte has watched some traffic.'}</span>
      </div>
    );
  }
  return (
    <div className={result.state === 'loading' ? 'fade-in refreshing' : 'fade-in'} aria-busy={result.state === 'loading'}>
      {children(result.data)}
    </div>
  );
}
