// Geometry for the live speed chart. Pure functions so they can be unit-tested.

/** Number of one-second slots across the chart: new data enters at the right edge. */
export const SLOTS = 90;

export interface Geometry {
  width: number;
  height: number;
  /** Value that sits at the very top. */
  max: number;
  /** Vertical padding so lines are not clipped at the edges. */
  pad: number;
}

/** Horizontal distance between two consecutive seconds. */
export function stepOf(width: number): number {
  return width / (SLOTS - 1);
}

/** Pixel position of sample `i` out of `n`, right-aligned so the newest sample is at the edge. */
export function xAt(i: number, n: number, g: Geometry): number {
  return g.width - (n - 1 - i) * stepOf(g.width);
}

export function yAt(v: number, g: Geometry): number {
  const safe = Number.isFinite(v) && v > 0 ? Math.min(v, g.max) : 0;
  return g.height - g.pad - (safe / g.max) * (g.height - g.pad * 2);
}

/** SVG path through the samples. Empty input gives an empty path. */
export function linePath(values: readonly number[], g: Geometry): string {
  if (values.length === 0) return '';
  return values
    .map((v, i) => `${i === 0 ? 'M' : 'L'}${xAt(i, values.length, g).toFixed(1)} ${yAt(v, g).toFixed(1)}`)
    .join(' ');
}

/** Closed shape under the line, for a soft fill. Needs at least two samples to be visible. */
export function areaPath(values: readonly number[], g: Geometry): string {
  if (values.length < 2) return '';
  const line = linePath(values, g);
  const first = xAt(0, values.length, g).toFixed(1);
  const last = xAt(values.length - 1, values.length, g).toFixed(1);
  return `${line} L${last} ${g.height} L${first} ${g.height} Z`;
}

/** A steady ceiling for the data: at least `floor`, rounded up to a 1-2-5 step, never jittering. */
export function ceilingFor(values: readonly number[], floor: number, niceCeil: (v: number) => number): number {
  let m = 0;
  for (const v of values) if (Number.isFinite(v) && v > m) m = v;
  return niceCeil(Math.max(floor, m * 1.05));
}
