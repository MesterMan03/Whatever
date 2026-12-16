// One kilometre square, with a two-metre navigation grid. The terrain
// illustration and every VM use these same channels, fords and outcrops.
export const width = 500,
  height = 500,
  size = width * height;
export const cell = (x: number, y: number) => y * width + x;
export const cx = (i: number) => i % width;
export const cy = (i: number) => Math.floor(i / width);
export const distance = (a: number, b: number) => Math.hypot(cx(a) - cx(b), cy(a) - cy(b));
export const channels = 10;
export const river = (y: number, k: number) =>
  24 +
  50 * k +
  10 * Math.sin(y * 0.068 + 3.1 * k) +
  3.6 * Math.sin(y * 0.167 + k) +
  1.4 * Math.cos(y * 0.29 + 2 * k);
export const radius = (y: number, k: number) =>
  1.9 + 0.38 * Math.sin(y * 0.19 + k) + 0.25 * Math.sin(y * 0.64);
export const ford = (y: number, k: number) => (Math.floor(y) + 11 * k + 4) % (17 + (k % 4)) === 0;
export enum Tile {
  Grass,
  Deep,
  Stone,
  Shallow,
}
export const ground = new Uint8Array(size);
export const shore = new Uint8Array(size);
export const at = (x: number, y: number) =>
  x >= 0 && x < width && y >= 0 && y < height ? cell(x, y) : -1;
export const walkable = (i: number) => ground[i] === Tile.Grass || ground[i] === Tile.Shallow;
export const directions = [1, width, -1, -width];
export function adjacent(n: number) {
  const x = cx(n),
    y = cy(n);
  return [at(x + 1, y), at(x, y + 1), at(x - 1, y), at(x, y - 1)].filter(walkable);
}
for (let y = 0; y < height; y++)
  for (let k = 0; k < channels; k++) {
    const mid = river(y + 0.5, k),
      r = radius(y + 0.5, k);
    const shallow = ford(y, k);
    for (let x = Math.ceil(mid - r - 0.5); x < mid + r - 0.5; x++) {
      const n = cell(x, y);
      ground[n] = shallow ? Tile.Shallow : Tile.Deep;
      shore[n - 1] = shore[n + 1] = 1;
      if (y) shore[n - width] = 1;
      if (y + 1 < height) shore[n + width] = 1;
    }
  }
outcrops: for (let i = 0; i < 460; i++) {
  const x = 4 + ((i * 157) % 492),
    y = 4 + ((i * 359 + i * i * 31) % 491);
  // Keep the banks and crossings clear.
  if (Math.abs(x - river(y, Math.floor(x / 50))) < 10) continue;
  for (let dy = -3; dy <= 3; dy++)
    for (let dx = -4; dx <= 4; dx++) {
      if (ground[cell(x + dx, y + dy)] !== Tile.Grass) continue outcrops;
    }
  const r = 1 + (i % 3),
    s = 1 + (i % 5 === 0 ? 1 : 0);
  for (let u = -r; u <= r; u++)
    for (let v = -s; v <= s; v++) {
      if ((u / r) ** 2 + (v / s) ** 2 <= 1) ground[cell(x + u, y + v)] = Tile.Stone;
    }
}
