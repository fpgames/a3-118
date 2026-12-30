const SHARDS: readonly (readonly [string, number])[] = [
  ["1240,130 1390,200 1250,250", 0.26],
  ["640,120 672,104 730,214", 0.62],
  ["1090,190 1124,164 1140,184", 0.8],
  ["1500,410 1640,392 1540,362", 0.4],
  ["900,606 926,570 966,588", 0.6],
  ["470,590 512,470 498,610", 0.3],
  ["1690,770 1716,740 1744,748", 0.5],
  ["1180,380 1196,404 1184,414", 0.55],
];
const SPARKS: readonly (readonly [number, number])[] = [
  [108, 1020],
  [494, 952],
  [940, 920],
  [1130, 992],
  [1345, 960],
  [1530, 966],
  [1780, 984],
  [1876, 950],
];

export function Stage() {
  return (
    <svg class="stage" viewBox="0 0 1920 1080" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
      <defs>
        <linearGradient id="wall" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stop-color="var(--night)" />
          <stop offset=".22" stop-color="var(--deep)" />
          <stop offset=".72" stop-color="var(--mid)" />
          <stop offset="1" stop-color="var(--deep)" />
        </linearGradient>
        <radialGradient id="glow" cx=".5" cy=".74" r=".55">
          <stop offset="0" stop-color="var(--high)" stop-opacity=".62" />
          <stop offset="1" stop-color="var(--high)" stop-opacity="0" />
        </radialGradient>
        <radialGradient id="corners" cx=".5" cy=".6" r=".8">
          <stop offset=".5" stop-color="var(--night)" stop-opacity="0" />
          <stop offset="1" stop-color="var(--night)" stop-opacity=".82" />
        </radialGradient>
        <linearGradient id="shard" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stop-color="var(--spark)" />
          <stop offset="1" stop-color="var(--high)" stop-opacity=".35" />
        </linearGradient>
      </defs>
      <rect width="1920" height="1080" fill="url(#wall)" />
      <rect width="1920" height="1080" fill="url(#glow)" />
      <g fill="var(--high)">
        <polygon points="380,0 640,0 420,800 60,800" opacity=".16" />
        <polygon points="1300,0 1700,0 1980,820 1560,820" opacity=".1" />
        <polygon points="0,650 80,480 170,620" opacity=".3" />
        <polygon points="1480,230 1720,20 1890,170" opacity=".2" />
        <path d="M0 838H1920V842L0 850Z" opacity=".18" />
        <path d="M0 1060L640 990 420 1080H0Z" opacity=".3" />
      </g>
      <polygon points="300,600 560,330 700,470" fill="var(--spark)" opacity=".16" />
      {SHARDS.map(([shape, opacity]) => (
        <polygon key={shape} points={shape} fill="url(#shard)" opacity={opacity} />
      ))}
      <rect width="1920" height="1080" fill="url(#corners)" />
      {SPARKS.map(([x, y]) => (
        <circle key={x} cx={x} cy={y} r="2.2" fill="var(--primary)" opacity=".7" />
      ))}
    </svg>
  );
}
