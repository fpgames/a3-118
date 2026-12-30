export type Point = readonly [number, number];
export type Shape = (width: number, height: number) => readonly Point[];

export const tabPlate: Shape = (w, h) => [
  [0, 0],
  [0.46 * w, 0],
  [0.46 * w + 10, 5],
  [w, 0],
  [w, h],
  [0.62 * w, h],
  [0.62 * w - 10, h - 5],
  [0, h],
];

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

export const nodePlate: Shape = (w, h) => [
  [9, 0.08 * h],
  [0.44 * w, 0.03 * h],
  [0.44 * w + 9, 0.1 * h],
  [w, 0],
  [w - 9, 0.92 * h],
  [0.58 * w, 0.97 * h],
  [0.58 * w - 9, 0.9 * h],
  [0, h],
];

export const segmentPlate: Shape = (w, h) => [
  [6, 0],
  [w + 6, 0],
  [w - 6, h],
  [-6, h],
];

export const cardFrame: Shape = (w, h) => [
  [0, 7],
  [0.52 * w, 7],
  [0.52 * w + 9, 0],
  [w, 0],
  [w, h - 18],
  [w - 18, h],
  [0, h],
];

export const tornFrame: Shape = (w, h) => [
  [-7, -5],
  [0.38 * w, 2],
  [0.38 * w + 7, -5],
  [w + 8, -9],
  [w - 3, 0.46 * h],
  [w + 1, 0.53 * h],
  [w + 6, h + 7],
  [0.64 * w, h],
  [0.64 * w - 8, h + 6],
  [-8, h + 8],
  [2, 0.6 * h],
  [-2, 0.53 * h],
];

export const outline: Shape = (w, h) =>
  nodePlate(w, h).map(([x, y], index) => [
    x + (x > w / 2 ? 9 : -9) + ((index % 3) - 1) * 2,
    y + (y > h / 2 ? 8 : -8) + (index % 2 === 0 ? -2 : 2),
  ]);

export const points = (all: readonly Point[]): string =>
  all.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(" ");

export const clip = (all: readonly Point[], dx: number, dy: number): string =>
  `polygon(${all.map(([x, y]) => `${(x + dx).toFixed(1)}px ${(y + dy).toFixed(1)}px`).join(",")})`;
