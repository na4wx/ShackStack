// Real-UI walkthrough in headless Chrome: clicks through replay, decode and
// logging, checks the results, and writes screenshots to docs/screenshots.
// Needs `pnpm dev:web` (or stationd + vite) already running.
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const URL_ = "http://127.0.0.1:1420/";
const CHROME = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const PORT = 9333;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const profile = mkdtempSync(join(tmpdir(), "shackstack-chrome-"));
const chrome = spawn(CHROME, ["--headless=new", `--remote-debugging-port=${PORT}`, `--user-data-dir=${profile}`, "about:blank"], { stdio: "ignore" });
let ws, id = 0;
const waiting = new Map();
const problems = [];

const cdp = (method, params = {}) => new Promise((resolve, reject) => {
  waiting.set(++id, { resolve, reject });
  ws.send(JSON.stringify({ id, method, params }));
});
const js = async (expression) => {
  const r = await cdp("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? "evaluation failed");
  return r.result.value;
};
const until = async (expression, what, ms = 40000) => {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(150)) if (await js(expression)) return;
  throw new Error(`timed out waiting for ${what}`);
};
const click = (text) => js(`(() => { const b = [...document.querySelectorAll("button")].find((b) => b.textContent.trim().startsWith(${JSON.stringify(text)}) && b.offsetParent); if (!b) throw new Error("no button " + ${JSON.stringify(text)}); b.click(); })()`);
const type = (selector, value) => js(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(el, ${JSON.stringify(value)}); el.dispatchEvent(new Event("input", { bubbles: true })); })()`);
const pick = (label, text) => js(`(() => { const el = document.querySelector('select[aria-label="${label}"]'); const o = [...el.options].find((o) => o.textContent.startsWith(${JSON.stringify(text)})); Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set.call(el, o.value); el.dispatchEvent(new Event("change", { bubbles: true })); })()`);
/** Chooses from the searchable mode list. */
const pickMode = async (name) => {
  await js(`document.querySelector('button[aria-label="Operating mode"]').click()`);
  await until(`!!document.querySelector(".modelist .choice")`, "mode list");
  await js(`[...document.querySelectorAll(".modelist .choice")].find((b) => b.firstElementChild.textContent === ${JSON.stringify(name)}).click()`);
};
/** A source is open when its Close button is showing. */
const OPEN = `[...document.querySelectorAll(".transport button")].some((b) => b.textContent === "Close")`;
const PICKER = `!!document.querySelector('.practice button')`;
/** Starts one of the practice recordings offered on the start screen. */
const practice = (name) => js(`[...document.querySelectorAll(".practice button")].find((b) => b.textContent.trim() === ${JSON.stringify(name)}).click()`);
const size = (width, height) => cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
const shot = async (name) => {
  await sleep(500);
  const { data } = await cdp("Page.captureScreenshot", { format: "png" });
  writeFileSync(`docs/screenshots/${name}.png`, Buffer.from(data, "base64"));
};
/** STOP TX fully inside the viewport and nothing overflowing horizontally. */
const layoutOk = async (label) => {
  const r = await js(`(() => { const s = document.querySelector("button.stop").getBoundingClientRect(); const f = document.querySelector(".statusbar").getBoundingClientRect(); return { stop: s.left >= 0 && s.right <= innerWidth && s.bottom <= innerHeight, status: f.bottom <= innerHeight + 1, overflow: document.documentElement.scrollWidth - innerWidth }; })()`);
  if (!r.stop || !r.status || r.overflow > 0) throw new Error(`layout at ${label}: ${JSON.stringify(r)}`);
};

try {
  let target;
  for (let i = 0; i < 50 && !target; i++) {
    await sleep(200);
    target = await fetch(`http://127.0.0.1:${PORT}/json/list`).then((r) => r.json()).then((l) => l.find((t) => t.type === "page")).catch(() => null);
  }
  ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((r) => (ws.onopen = r));
  ws.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    if (m.method === "Runtime.exceptionThrown") {
      // A rejected plain object describes itself only as "Object", so name its fields too.
      const d = m.params.exceptionDetails;
      const fields = d.exception?.preview?.properties?.map((p) => `${p.name}=${p.value}`).join(" ");
      const at = d.stackTrace?.callFrames?.map((f) => `${f.url}:${f.lineNumber + 1}:${f.columnNumber + 1}`).join(" < ");
      problems.push([d.text, d.exception?.description, fields, at].filter(Boolean).join(" "));
    }
    const w = waiting.get(m.id);
    if (w) (waiting.delete(m.id), m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result));
  };
  await cdp("Runtime.enable");
  await size(1440, 900);
  await cdp("Page.navigate", { url: URL_ });
  await until(`!!document.querySelector(".welcome, .transport")`, "app");
  // A running service may still have the recording from an earlier run.
  if (await js(OPEN)) await click("Close");
  await until(PICKER, "start screen");
  await shot("01-start");

  await practice("Morse (CW)");
  await until(OPEN, "recording");
  await pickMode("CW");
  await until(`document.querySelector(".transcript")?.textContent.includes("N0CALL N0CALL K")`, "CW decode");
  // What is received sits above what is typed.
  await until(`document.querySelector(".transcript").getBoundingClientRect().bottom <= document.querySelector(".compose").getBoundingClientRect().top`, "receive above send");
  await click("Replay time");
  await type('input[name="call"]', "N0CALL");
  await layoutOk("1440x900");
  await shot("02-cw-1440x900");

  for (const [w, h] of [[1920, 1080], [1366, 768], [1024, 600], [800, 480]]) {
    await size(w, h);
    await sleep(400);
    await layoutOk(`${w}x${h}`);
    await shot(`03-operate-${w}x${h}`);
  }
  await click("Log contact");
  await layoutOk("800x480 contact");
  await shot("04-contact-800x480");

  await size(1440, 900);
  await click("Save practice contact");
  await until(`document.querySelector(".contact [role=status]").textContent.startsWith("Saved") || document.querySelector(".contact [role=status]").textContent.includes("already exists")`, "save");
  await click("Logbook");
  await until(`document.querySelector("table")?.textContent.includes("N0CALL")`, "logbook row");
  await click("Export ADIF");
  await until(`document.querySelector(".adif")?.textContent.includes("<CALL:6>N0CALL")`, "ADIF");
  await shot("06-logbook");
  await click("Awards");
  await until(`document.querySelector(".notice")?.textContent.includes("Grid squares")`, "awards");
  await click("Back up");
  await until(`document.querySelector(".page [role=status]").textContent.startsWith("Backed up")`, "backup");
  await click("Operate");
  await click("Close");
  await until(PICKER, "source picker");
  await practice("FT8");
  await until(OPEN, "FT8 recording");
  await pickMode("FT8");
  await until(`document.querySelectorAll(".decodes tbody td button").length >= 25`, "two FT8 slots");
  await js(`document.querySelector(".decodes tbody td button").click()`);
  await layoutOk("FT8 1440x900");
  await shot("07-ft8-1440x900");
  await size(800, 480);
  await click("Activity");
  await layoutOk("FT8 800x480");
  await shot("08-ft8-800x480");
  await layoutOk("FT8 transmit 800x480");
  await size(1440, 900);

  // Transmit panel: arm the test output with no source, then stop.
  await click("Operate");
  await click("Close");
  await until(PICKER, "start screen again");
  await practice("Morse (CW)");
  await until(`!!document.querySelector(".transmit")`, "transmit panel");
  await until(`[...document.querySelectorAll(".transmit button")].find((b) => b.textContent.startsWith("Test to file")).disabled`, "replay blocks the test file");
  await shot("09-transmit-replay");
  await pickMode("Voice (USB)");
  await until(`!!document.querySelector(".memories")`, "voice memories");
  await layoutOk("voice");
  await shot("09-voice-memories");
  await js(`document.querySelector(".saved .head button").click()`);
  await until(`!!document.querySelector(".card.saved")`, "frequency settings");
  await click("Add");
  await until(`!!document.querySelector(".savedform")`, "frequency form");
  await type(".savedform .wide input", "Test repeater");
  await type(".savedform label:nth-child(2) input", "146.940");
  await js(`document.querySelector(".savedform button[type=submit]").click()`);
  await until(`document.querySelector(".card.saved table")?.textContent.includes("Test repeater")`, "saved frequency");
  await layoutOk("frequencies");
  await shot("11-settings-frequencies");
  await click("Operate");
  await until(`document.querySelector(".saved ul")?.textContent.includes("Test repeater")`, "frequency on the voice screen");
  await shot("09-saved-frequencies");
  await js(`document.querySelector(".saved .head button").click()`);
  await until(`!!document.querySelector('button[aria-label="Delete Test repeater"]')`, "back in settings");
  await js(`window.confirm = () => true; document.querySelector('button[aria-label="Delete Test repeater"]').click()`);
  await until(`!document.querySelector(".card.saved table")`, "frequency deleted");
  await click("Operate");
  await click("Map");
  await until(`document.querySelector(".map canvas")?.width > 100`, "map");
  await shot("10-map");
  await click("Messages");
  await until(`!!document.querySelector('input[aria-label="TNC address"]')`, "messages");
  await click("Network");
  await until(`!!document.querySelector('input[aria-label="Cluster address"]')`, "network");
  await layoutOk("network");
  await shot("10-network");
  await click("Settings");
  await until(`!!document.querySelector(".settings")`, "settings");
  await click("Station");
  await until(`!!document.querySelector(".settings .fields")`, "station settings");
  await type(".settings .fields label:nth-child(2) input", "N0XYZ");
  await type(".settings .fields label:nth-child(3) input", "AA00");
  await click("Save profile");
  await until(`document.querySelector(".identity").textContent === "N0XYZ"`, "profile saved");
  await layoutOk("settings");
  await shot("11-settings");
  await js(`[...document.querySelectorAll(".settings-tabs button")].find((b) => b.textContent === "Radio").click()`);
  await shot("11-settings-radio");
  await click("Clock");
  await until(`document.querySelector(".settings .fields select").value === "pool.ntp.org"`, "default time server");
  await shot("11-settings-clock");
  await click("Audio");
  await shot("11-settings-audio");
  await click("Modes");
  await until(`document.querySelectorAll(".modes li").length > 8`, "mode list");
  await click("Alerts");
  await type('input[aria-label="Callsign to watch"]', "n0call");
  await click("Add");
  await until(`document.querySelector(".watch").textContent.includes("N0CALL")`, "alert added");
  await shot("11-settings-alerts");
  await js(`document.querySelector('button[aria-label="Delete N0CALL"]').click()`);
  await until(`!document.querySelector(".watch").textContent.includes("N0CALL")`, "alert deleted");
  await click("Appearance");
  await shot("11-settings-appearance");
  for (const theme of ["amber", "daylight", "night", "field", "oled", "midnight"]) {
    await click(theme);
    await until(`document.documentElement.dataset.theme === "${theme}"`, theme);
    await click("Operate");
    await layoutOk(theme);
    if (theme !== "midnight") await shot(`12-theme-${theme}`);
    await click("Settings");
    await click("Appearance");
  }
  await click("STOP TX");
  await until(`document.querySelector(".statusbar").textContent.includes("nothing was keyed")`, "stop acknowledgment");

  if (problems.length) throw new Error(problems.join("\n"));
  console.log("UI walkthrough passed; screenshots in docs/screenshots");
} catch (e) {
  if (ws) await cdp("Page.captureScreenshot", { format: "png" }).then((r) => writeFileSync(join(profile, "failure.png"), Buffer.from(r.data, "base64")));
  console.error(`failure screenshot: ${join(profile, "failure.png")}`);
  if (problems.length) console.error(`page errors:\n${problems.join("\n")}`);
  throw e;
} finally {
  chrome.kill();
}
