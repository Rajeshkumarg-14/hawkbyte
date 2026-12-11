import { useCallback, useEffect, useRef, useState } from 'react';

export type Async<T> =
  | { state: 'loading'; data: T | null }
  | { state: 'ready'; data: T }
  | { state: 'error'; message: string; data: T | null };

/** Runs `fn` whenever `deps` change; ignores results of superseded calls. */
export function useAsync<T>(fn: () => Promise<T>, deps: readonly unknown[]): [Async<T>, () => void] {
  const [value, setValue] = useState<Async<T>>({ state: 'loading', data: null });
  const [tick, setTick] = useState(0);
  const latest = useRef(0);
  const fnRef = useRef(fn);
  fnRef.current = fn;

  useEffect(() => {
    const id = ++latest.current;
    setValue((v) => ({ state: 'loading', data: v.data }));
    fnRef
      .current()
      .then((data) => {
        if (id === latest.current) setValue({ state: 'ready', data });
      })
      .catch((e: unknown) => {
        if (id === latest.current)
          setValue((v) => ({ state: 'error', message: e instanceof Error ? e.message : 'Request failed', data: v.data }));
      });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, tick]);

  const reload = useCallback(() => setTick((t) => t + 1), []);
  return [value, reload];
}
