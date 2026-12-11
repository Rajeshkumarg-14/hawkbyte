// Loading placeholders shaped like the content they stand in for. They appear only if loading
// takes longer than ~160 ms (see .skel in styles.css), so fast loads never flash a placeholder.

const BAR_HEIGHTS = [38, 62, 48, 80, 55, 92, 66, 44, 74, 58, 86, 50, 70, 40, 64, 78, 52, 88, 60, 46, 72, 56, 82, 68];

export function SkeletonChart() {
  return (
    <div className="panel skel skel-chart" aria-hidden="true">
      <span className="skel-line" style={{ width: '38%', height: 22 }} />
      <span className="skel-line" style={{ width: '24%', marginTop: 10 }} />
      <div className="skel-bars">
        {BAR_HEIGHTS.map((h, i) => (
          <i key={i} style={{ height: `${h}%`, animationDelay: `${i * 40}ms` }} />
        ))}
      </div>
    </div>
  );
}

export function SkeletonRows({ rows = 7 }: { rows?: number }) {
  return (
    <div className="panel skel skel-rows" aria-hidden="true">
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className="skel-row">
          <span className="skel-avatar" />
          <span className="skel-line" style={{ width: `${70 - ((i * 13) % 30)}%` }} />
          <span className="skel-line" style={{ width: '55%' }} />
          <span className="skel-line" style={{ width: '70%', justifySelf: 'end' }} />
        </div>
      ))}
    </div>
  );
}

export function SkeletonBlock({ lines = 3 }: { lines?: number }) {
  return (
    <div className="skel" aria-hidden="true">
      {Array.from({ length: lines }, (_, i) => (
        <span key={i} className="skel-line" style={{ width: `${90 - i * 18}%`, marginBottom: 12 }} />
      ))}
    </div>
  );
}
