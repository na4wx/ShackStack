// Fails if theme text colours fall below WCAG AA (4.5:1) on their backgrounds.
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../apps/desktop/src/styles.css", import.meta.url), "utf8");
const hex = (h) => (h.length === 4 ? [...h.slice(1)].map((c) => c + c).join("") : h.slice(1));
const luminance = (h) => {
  const [r, g, b] = [0, 2, 4].map((i) => parseInt(hex(h).slice(i, i + 2), 16) / 255)
    .map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a, b) => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};
const blocks = [...css.matchAll(/(:root|\[data-theme="(\w+)"\]) \{([^}]*--bg[^}]*)\}/g)];
const base = {};
let failed = 0;
for (const [, , name = "midnight", body] of blocks) {
  const t = { ...base, ...Object.fromEntries([...body.matchAll(/--([\w-]+):\s*(#\w+)/g)].map((m) => [m[1], m[2]])) };
  if (name === "midnight") Object.assign(base, t);
  const pairs = [["text", "bg"], ["text", "panel-raw"], ["muted", "bg"], ["muted", "panel-raw"],
    ["accent-raw", "bg"], ["warn", "bg"], ["on-accent", "accent-raw"]];
  for (const [fg, bg] of pairs) {
    const r = ratio(t[fg], t[bg]);
    if (r < 4.5) failed++;
    console.log(`${r < 4.5 ? "FAIL" : "ok  "} ${name.padEnd(9)} ${fg} on ${bg}: ${r.toFixed(2)}`);
  }
}
if (blocks.length !== 6) throw new Error(`expected 6 themes, found ${blocks.length}`);
process.exit(failed ? 1 : 0);
