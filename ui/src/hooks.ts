import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';

/** Current content width of an element, kept up to date. Lets SVG be drawn at true pixel size
 *  so text is never stretched by `preserveAspectRatio="none"`. */
export function useWidth<T extends HTMLElement>(): [RefObject<T | null>, number] {
  const ref = useRef<T | null>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    setWidth(Math.round(el.clientWidth));
    const ro = new ResizeObserver((entries) => {
      const w = entries[0]?.contentRect.width;
      if (w !== undefined) setWidth(Math.round(w));
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, width];
}

/** Loads once, then keeps `data` fresh every `ms` while `active` and the window is visible.
 *  Never stacks requests (a slow one is simply waited for) and keeps the last good data if a
 *  refresh fails, so a hiccup shows as a small notice instead of an empty screen. */
export function usePolled<T>(fn: () => Promise<T>, ms: number, active = true): { data: T | null; error: string | null } {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const fnRef = useRef(fn);
  fnRef.current = fn;
  const busy = useRef(false);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  const run = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    try {
      const v = await fnRef.current();
      if (mounted.current) { setData(v); setError(null); }
    } catch (e) {
      if (mounted.current) setError(e instanceof Error ? e.message : 'Request failed');
    } finally {
      busy.current = false;
    }
  }, []);

  useEffect(() => { void run(); }, [run]);
  useVisibleInterval(() => { void run(); }, ms, active);
  return { data, error };
}

/** Runs `fn` every `ms` while `active`, and never while the window is hidden. */
export function useVisibleInterval(fn: () => void, ms: number, active: boolean): void {
  const saved = useRef(fn);
  saved.current = fn;
  useEffect(() => {
    if (!active) return;
    let id: number | undefined;
    const start = () => {
      if (id === undefined && document.visibilityState === 'visible') id = window.setInterval(() => saved.current(), ms);
    };
    const stop = () => {
      if (id !== undefined) { window.clearInterval(id); id = undefined; }
    };
    const onVis = () => (document.visibilityState === 'visible' ? (saved.current(), start()) : stop());
    start();
    document.addEventListener('visibilitychange', onVis);
    return () => { stop(); document.removeEventListener('visibilitychange', onVis); };
  }, [ms, active]);
}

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

/** Eases a displayed number towards its new value. Jumps straight there under reduced motion. */
export function useTween(target: number, ms = 600): number {
  const [value, setValue] = useState(target);
  const from = useRef(target);
  useEffect(() => {
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) { from.current = target; setValue(target); return; }
    const start = from.current;
    const t0 = performance.now();
    let raf = requestAnimationFrame(function step(now) {
      const p = Math.min(1, (now - t0) / ms);
      from.current = start + (target - start) * (1 - (1 - p) ** 3);
      setValue(from.current);
      if (p < 1) raf = requestAnimationFrame(step);
    });
    return () => cancelAnimationFrame(raf);
  }, [target, ms]);
  return value;
}
