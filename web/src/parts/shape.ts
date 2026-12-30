export type Point = readonly [number, number];
export type Shape = (width: number, height: number) => readonly Point[];

export const buttonPlate: Shape = (w, h) => [
  [0.005 * w, 0.0375 * h],
  [0.475 * w, 0.0875 * h],
  [0.995 * w, 0.025 * h],
  [0.97 * w, 0.5 * h],
  [0.995 * w, 0.975 * h],
  [0.51 * w, 0.9125 * h],
  [0.005 * w, 0.975 * h],
  [0.03 * w, 0.5 * h],
];

export const points = (all: readonly Point[]): string =>
  all.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(" ");
