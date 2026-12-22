// What the FT-991's raw 0-255 meter readings stand for. The tables are Hamlib's FT991_STR_CAL and
// FT991_RFPOWER_METER_CAL (rigs/yaesu/ft991.h, commit 928392489c260a795b812f3ffd9766cd3b06a2d5,
// LGPL-2.1-or-later; (C) Frank Singleton, Nate Bargmann, Stephane Fillod; the power table is credited
// there to FLRig, W1HKJ). Hamlib marks the S table "TBC", so treat both as approximate.
// Hamlib has no table for ALC or SWR, so those are shown unscaled.

/** [raw reading, dB relative to S9] */
const SIGNAL: [number, number][] = [
  [0, -54], [12, -48], [27, -42], [40, -36], [55, -30], [65, -24], [80, -18], [95, -12], [112, -6], [130, 0],
  [150, 10], [172, 20], [190, 30], [220, 40], [240, 50], [255, 60],
];
/** [raw reading, watts] */
const POWER: [number, number][] = [[0, 0], [10, 0.8], [50, 8], [100, 26], [150, 54], [200, 92], [250, 140]];

/** Straight lines between the table's points, held at its ends. */
function read(table: [number, number][], raw: number): number {
  const above = table.findIndex(([x]) => raw <= x);
  if (above < 0) return table[table.length - 1][1];
  if (above === 0) return table[0][1];
  const [[x0, y0], [x1, y1]] = [table[above - 1], table[above]];
  return y0 + ((raw - x0) / (x1 - x0)) * (y1 - y0);
}

export const signalDb = (raw: number) => read(SIGNAL, raw);
export const powerWatts = (raw: number) => read(POWER, raw);

/** "S7", or "S9+20" above S9. */
export const sUnits = (db: number) =>
  db > 2 ? `S9+${Math.round(db / 10) * 10 || 5}` : `S${Math.max(0, Math.min(9, Math.round((db + 54) / 6)))}`;

/** Where a signal sits on a radio's S scale: S9 is three fifths of the way along. */
export const signalPosition = (db: number) => (db <= 0 ? ((db + 54) / 54) * 0.6 : 0.6 + (db / 60) * 0.4);
