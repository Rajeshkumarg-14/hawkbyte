// One authored icon set: 24px grid, 1.75 stroke, round caps. No emoji or text glyphs as icons.
const PATHS = {
  usage: ['M5 20V11', 'M12 20V4', 'M19 20v-6'],
  waterfall: ['M4 6h8', 'M8 12h10', 'M6 18h7'],
  cap: ['M4 15a8 8 0 1 1 16 0', 'M12 15l4-4'],
  settings: ['M4 7h9', 'M17 7h3', 'M4 17h3', 'M11 17h9', 'M13 7a2 2 0 1 0 4 0 2 2 0 1 0-4 0', 'M7 17a2 2 0 1 0 4 0 2 2 0 1 0-4 0'],
  pulse: ['M3 12h4l3-7 4 14 3-7h4'],
  refresh: ['M20 11a8 8 0 1 0-2.3 5.7', 'M20 4v7h-7'],
  chevron: ['M9 6l6 6-6 6'],
  back: ['M19 12H5', 'M11 6l-6 6 6 6'],
  wifi: ['M2.5 9.5a14 14 0 0 1 19 0', 'M5.5 12.8a9.5 9.5 0 0 1 13 0', 'M8.6 16a5 5 0 0 1 6.8 0', 'M12 19.5h.01'],
  check: ['M5 12l5 5 9-10'],
  alert: ['M12 4l9 16H3z', 'M12 10v4', 'M12 17h.01'],
  shield: ['M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z'],
  inbox: ['M4 13l2-7h12l2 7', 'M4 13v5h16v-5', 'M4 13h5l1 2h4l1-2h5'],
  bolt: ['M13 3L5 14h6l-1 7 8-11h-6z'],
  pause: ['M8 5v14', 'M16 5v14'],
  play: ['M7 5l12 7-12 7z'],
} as const;

export type IconName = keyof typeof PATHS;

export function Icon({ name, size = 20 }: { name: IconName; size?: number }) {
  return (
    <svg viewBox="0 0 24 24" width={size} height={size} fill="none" stroke="currentColor" strokeWidth={1.75} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false" className="icon">
      {PATHS[name].map((d) => (
        <path key={d} d={d} />
      ))}
    </svg>
  );
}
