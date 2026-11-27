// Lightweight SVG charts (donut + sunburst) — no chart library.
import React from 'react';

export const PALETTE = [
  '#4c8dff',
  '#22d3ee',
  '#34d399',
  '#fbbf24',
  '#f472b6',
  '#a78bfa',
  '#fb7185',
  '#60a5fa',
  '#2dd4bf',
  '#f59e0b',
];

export type Slice = { label: string; value: number; color: string };

function polar(cx: number, cy: number, r: number, angle: number) {
  const rad = ((angle - 90) * Math.PI) / 180;
  return { x: cx + r * Math.cos(rad), y: cy + r * Math.sin(rad) };
}

function arcPath(cx: number, cy: number, r0: number, r1: number, a0: number, a1: number) {
  const large = a1 - a0 > 180 ? 1 : 0;
  const p0 = polar(cx, cy, r1, a0);
  const p1 = polar(cx, cy, r1, a1);
  const p2 = polar(cx, cy, r0, a1);
  const p3 = polar(cx, cy, r0, a0);
  return [
    `M ${p0.x} ${p0.y}`,
    `A ${r1} ${r1} 0 ${large} 1 ${p1.x} ${p1.y}`,
    `L ${p2.x} ${p2.y}`,
    `A ${r0} ${r0} 0 ${large} 0 ${p3.x} ${p3.y}`,
    'Z',
  ].join(' ');
}

export function Donut({
  data,
  size = 190,
  thickness = 26,
  center,
}: {
  data: Slice[];
  size?: number;
  thickness?: number;
  center?: React.ReactNode;
}) {
  const total = data.reduce((s, d) => s + d.value, 0);
  const cx = size / 2;
  const cy = size / 2;
  const r = size / 2 - 2;
  const r0 = r - thickness;
  let angle = 0;
  return (
    <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`}>
      {total === 0 && <circle cx={cx} cy={cy} r={(r + r0) / 2} fill="none" stroke="#16203a" strokeWidth={thickness} />}
      {total > 0 &&
        data.map((d) => {
          const sweep = (d.value / total) * 360;
          const path = arcPath(cx, cy, r0, r, angle, angle + sweep - 0.6);
          angle += sweep;
          return <path key={d.label} d={path} fill={d.color} opacity={0.92} />;
        })}
      {center && (
        <foreignObject x={cx - r0} y={cy - r0} width={r0 * 2} height={r0 * 2}>
          <div style={{ display: 'grid', placeItems: 'center', height: '100%', textAlign: 'center' }}>{center}</div>
        </foreignObject>
      )}
    </svg>
  );
}

/**
 * Two-ring sunburst: inner ring = categories, outer ring = file types.
 */
export function Sunburst({
  categories,
  size = 240,
}: {
  categories: Record<string, Record<string, number>>;
  size?: number;
}) {
  const cx = size / 2;
  const cy = size / 2;
  const r1 = size / 2 - 2;
  const r0 = r1 * 0.42;
  const r2 = r1 * 0.72;

  const catSlices: Slice[] = Object.entries(categories)
    .map(([label, exts], i) => ({
      label,
      value: Object.values(exts).reduce((s, v) => s + v, 0),
      color: PALETTE[i % PALETTE.length],
    }))
    .filter((s) => s.value > 0);

  const total = catSlices.reduce((s, d) => s + d.value, 0);
  if (total === 0) return null;

  const catArcs: { slice: Slice; a0: number; a1: number }[] = [];
  let angle = 0;
  for (const s of catSlices) {
    const sweep = (s.value / total) * 360;
    catArcs.push({ slice: s, a0: angle, a1: angle + sweep });
    angle += sweep;
  }

  return (
    <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`}>
      {catArcs.map(({ slice, a0, a1 }) => (
        <path
          key={slice.label}
          d={arcPath(cx, cy, r0, r1, a0, a1 - 0.4)}
          fill={slice.color}
          opacity={0.9}
        >
          <title>{`${slice.label}: ${slice.value}`}</title>
        </path>
      ))}
      {catArcs.map(({ slice, a0, a1 }) => {
        const exts = Object.entries(categories[slice.label] ?? {})
          .filter(([, v]) => v > 0)
          .sort((a, b) => b[1] - a[1]);
        const catTotal = exts.reduce((s, [, v]) => s + v, 0);
        let a = a0;
        return exts.map(([ext, v], i) => {
          const sweep = (v / catTotal) * (a1 - a0);
          const path = arcPath(cx, cy, r1 + 1, r2, a, a + Math.max(sweep - 0.4, 0.2));
          a += sweep;
          const shade = 0.55 + 0.35 * (1 - i / Math.max(exts.length, 1));
          return (
            <path key={`${slice.label}-${ext}`} d={path} fill={slice.color} opacity={shade}>
              <title>{`${ext} (${slice.label}): ${v}`}</title>
            </path>
          );
        });
      })}
    </svg>
  );
}

export function Legend({ data }: { data: Slice[] }) {
  return (
    <div className="legend">
      {data.map((d) => (
        <span key={d.label}>
          <i style={{ background: d.color }} />
          {d.label}
        </span>
      ))}
    </div>
  );
}
