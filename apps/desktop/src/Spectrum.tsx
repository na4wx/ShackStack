import { createPortal } from "react-dom";
import { useEffect, useRef, useState } from "react";
import { send, spectrum } from "./api";
import { useControl } from "./controls";

const HISTORY = 240;
/** How long to wait between asking for new rows, in ms. */
const PACE = { full: 50, lowPower: 125 };
const stored = (key: string, fallback: number) => Number(localStorage.getItem(key) ?? fallback);
/** Waterfall colour stops: low, middle, high as theme variables or fixed colours. */
const PALETTES: Record<string, [string, string, string]> = {
  Theme: ["--panel-raw", "--accent-raw", "--hot-raw"],
  Heat: ["#000018", "#d0451b", "#ffe27a"],
  Green: ["#001005", "#1f9d4a", "#e4ffe0"],
  Gray: ["#000000", "#808080", "#ffffff"],
};

interface Props {
  /** Where the controls go: a row this screen already has. */
  bar: HTMLElement | null;
  /** No waterfall: a mode with nothing to pick off one. */
  traceOnly: boolean;
  sampleRate: number;
  /** The highest audio frequency the mode has a use for. */
  widthHz: number | undefined;
  /** The receive tone; `null` for a mode that has none to choose. */
  selectedHz: number | null;
  onSelect: (hz: number) => void;
  /** Moves the radio to what is clicked; `null` when there is none to move. */
  onTune: ((hz: number) => void) | null;
  /** A transmission is pending or running: the radio may not be moved. */
  busy: boolean;
  /** Changes when the theme does, so colours are re-read. */
  theme: string;
  /** No waterfall, and fewer redraws, for a computer that struggles to draw. */
  lowPower: boolean;
}

function rgb(name: string): [number, number, number] {
  const value = name.startsWith("#") ? name : getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  // The release build shortens #ffffff to #fff.
  const hex = value.length === 4 ? value.slice(1).replace(/./g, "$&$&") : value.slice(1);
  return [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16)) as [number, number, number];
}

export default function Spectrum({ bar, traceOnly, sampleRate, widthHz, selectedHz, onSelect, onTune, busy, theme, lowPower }: Props) {
  /** Never remembered: a click moves the radio only after being asked to in this session. */
  const [clickTunes, setClickTunes] = useState(false);
  const tuning = clickTunes && !!onTune;
  useControl(({ action, amount }) => {
    if (action === "waterfall") setFloor(Math.min(ceil - 10, -140 + amount));
  });
  const nyquist = sampleRate / 2;
  // 1 fits the mode's audio; below 1 shows more of what the sound card delivers.
  const [zoom, setZoom] = useState(1);
  useEffect(() => setZoom(1), [widthHz]);
  const [cursor, setCursor] = useState<number | null>(null);
  const [peakHold, setPeakHold] = useState(false);
  const [floor, setFloor] = useState(() => stored("spectrumFloor", -95));
  const [ceil, setCeil] = useState(() => stored("spectrumCeil", -5));
  const [average, setAverage] = useState(() => stored("spectrumAverage", 1));
  const [palette, setPalette] = useState(() => (localStorage.getItem("spectrumPalette") ?? "Theme").replace("Grey", "Gray"));
  const [fftSize, setFftSize] = useState(() => stored("spectrumFft", 0));
  const [options, setOptions] = useState(false);
  useEffect(() => {
    localStorage.setItem("spectrumFloor", String(floor));
    localStorage.setItem("spectrumCeil", String(ceil));
    localStorage.setItem("spectrumAverage", String(average));
    localStorage.setItem("spectrumPalette", palette);
  }, [floor, ceil, average, palette]);
  useEffect(() => {
    if (!fftSize) return;
    localStorage.setItem("spectrumFft", String(fftSize));
    void send({ type: "set_fft_size", size: fftSize }).catch(() => {});
  }, [fftSize]);
  // A station from before modes declared a width sends none.
  const fitted = Math.min(nyquist, widthHz || 3500);
  const span = Math.min(nyquist, fitted / zoom);
  // The view starts at 0 Hz, and only follows the selected tone when that would fall outside it.
  const centre = selectedHz ?? fitted / 2;
  const lo = span >= fitted && centre < span ? 0 : Math.min(Math.max(0, centre - span / 2), nyquist - span);
  const hi = lo + span;

  const trace = useRef<HTMLCanvasElement>(null);
  const fall = useRef<HTMLCanvasElement>(null);
  const view = useRef({ lo, hi, nyquist, selectedHz, peakHold, floor, ceil, average });
  view.current = { lo, hi, nyquist, selectedHz, peakHold, floor, ceil, average };
  const data = useRef({
    next: 0,
    generation: 0,
    latest: null as Float32Array | null,
    peak: null as Float32Array | null,
    store: document.createElement("canvas"),
    dirty: true,
  });

  useEffect(() => {
    data.current.next = 0;
    data.current.generation = 0;
    let stopped = false;
    // What the canvases show now: nothing is redrawn until this or the data changes.
    let drawn = "";
    const [bg, mid, top] = (PALETTES[palette] ?? PALETTES.Theme).map(rgb);

    const colour = (db: number, out: Uint8ClampedArray, at: number) => {
      const { floor, ceil } = view.current;
      const t = Math.min(1, Math.max(0, (db - floor) / (ceil - floor)));
      const [a, b, k] = t < 0.6 ? [bg, mid, t / 0.6] : [mid, top, (t - 0.6) / 0.4];
      for (let c = 0; c < 3; c++) out[at + c] = a[c] + (b[c] - a[c]) * k;
      out[at + 3] = 255;
    };

    const push = (row: Float32Array) => {
      const d = data.current;
      if (!lowPower) {
        const g = d.store.getContext("2d")!;
        g.drawImage(d.store, 0, 1);
        const image = g.createImageData(row.length, 1);
        row.forEach((db, i) => colour(db, image.data, i * 4));
        g.putImageData(image, 0, 0);
      }
      // The trace is smoothed; the waterfall and peak hold keep every row.
      const k = 1 / view.current.average;
      if (!d.latest || d.latest.length !== row.length) d.latest = row.slice();
      else row.forEach((db, i) => (d.latest![i] += k * (db - d.latest![i])));
      if (!d.peak || d.peak.length !== row.length) d.peak = row.slice();
      else row.forEach((db, i) => (d.peak![i] = Math.max(d.peak![i], db)));
    };

    const draw = (fresh: boolean) => {
      const t = trace.current;
      const w = fall.current;
      if (!t) return;
      const scale = lowPower ? Math.min(1, devicePixelRatio) : devicePixelRatio;
      const canvases = w ? [t, w] : [t];
      const state = JSON.stringify([view.current, scale, canvases.map((c) => [c.clientWidth, c.clientHeight])]);
      if (!fresh && state === drawn) return;
      drawn = state;
      const { lo, hi, nyquist, selectedHz, peakHold, floor, ceil } = view.current;
      for (const c of canvases) {
        const width = Math.round(c.clientWidth * scale);
        const height = Math.round(c.clientHeight * scale);
        if (c.width !== width || c.height !== height) Object.assign(c, { width, height });
      }
      const x = (hz: number) => ((hz - lo) / (hi - lo)) * t.width;
      const { store, latest, peak } = data.current;

      if (w) {
        const wg = w.getContext("2d")!;
        wg.clearRect(0, 0, w.width, w.height);
        wg.imageSmoothingEnabled = false;
        if (latest) {
          const sx = (lo / nyquist) * store.width;
          const sw = ((hi - lo) / nyquist) * store.width;
          wg.drawImage(store, sx, 0, sw, HISTORY, 0, 0, w.width, w.height);
        }
      }

      const g = t.getContext("2d")!;
      const style = getComputedStyle(document.documentElement);
      g.clearRect(0, 0, t.width, t.height);
      g.font = `${11 * scale}px ui-monospace, monospace`;
      g.fillStyle = g.strokeStyle = style.getPropertyValue("--line");
      g.lineWidth = 1;
      const step = [50, 100, 200, 500, 1000, 2000, 5000].find((s) => x(lo + s) >= 62 * scale) ?? 10000;
      // The frequencies stand in a strip of their own, clear of the trace.
      const strip = 15 * scale;
      const plot = Math.max(1, t.height - strip);
      g.fillRect(0, plot, t.width, 1);
      for (let hz = Math.ceil(lo / step) * step; hz < hi; hz += step) {
        g.fillRect(x(hz), 0, 1, plot + 4 * scale);
        g.fillStyle = style.getPropertyValue("--muted");
        g.fillText(`${hz} Hz`, x(hz) + 4, t.height - 4 * scale);
        g.fillStyle = style.getPropertyValue("--line");
      }
      const line = (row: Float32Array, colourName: string) => {
        const binHz = nyquist / row.length;
        g.strokeStyle = style.getPropertyValue(colourName);
        g.lineWidth = scale;
        g.beginPath();
        for (let i = Math.floor(lo / binHz); i <= Math.min(row.length - 1, Math.ceil(hi / binHz)); i++) {
          const y = ((ceil - Math.max(floor, row[i])) / (ceil - floor)) * plot;
          g.lineTo(x(i * binHz), y);
        }
        g.stroke();
      };
      if (peakHold && peak) line(peak, "--muted");
      if (latest) line(latest, "--accent");
      // Receive passband marker (decoder tone, not a radio dial).
      if (selectedHz === null) return;
      const label = `RX ${Math.round(selectedHz)}`;
      const at = Math.min(x(selectedHz), t.width - g.measureText(label).width - 8 * scale);
      g.fillStyle = style.getPropertyValue("--panel-raw");
      g.fillRect(at, plot + 1, g.measureText(label).width + 8 * scale, strip);
      g.fillStyle = style.getPropertyValue("--warn");
      g.fillRect(x(selectedHz) - scale, 0, 2 * scale, t.height);
      g.fillText(label, at + 4 * scale, t.height - 4 * scale);
    };

    const poll = async () => {
      try {
        const d = data.current;
        const frame = await spectrum(d.next);
        if (stopped) return;
        if (frame.generation !== d.generation || d.store.width !== frame.bins) {
          const restart = d.generation !== 0 && d.next !== 0;
          d.generation = frame.generation;
          d.latest = d.peak = null;
          d.store.width = frame.bins;
          d.store.height = HISTORY;
          if (restart) {
            d.next = 0;
            return void setTimeout(poll, 0);
          }
        }
        frame.rows.forEach(push);
        d.next = frame.first + frame.rows.length;
        draw(frame.rows.length > 0);
      } catch {
        /* the status strip reports connection loss */
      }
      if (!stopped) setTimeout(poll, lowPower ? PACE.lowPower : PACE.full);
    };
    void poll();
    return () => {
      stopped = true;
    };
  }, [theme, sampleRate, palette, lowPower]);

  const hzAt = (clientX: number, el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    return lo + ((clientX - r.left) / r.width) * (hi - lo);
  };
  const clamp = (hz: number) => Math.round(Math.min(nyquist - 1, Math.max(50, hz)));

  return (
    <section className="spectrum" aria-label={traceOnly ? "Spectrum · audio passband, dBFS" : "Spectrum and waterfall · audio passband, dBFS"}>
      {bar && createPortal(
        <>
          {onTune && (
            <label title="What clicking the spectrum does">Click <select value={clickTunes ? "radio" : "tone"} onChange={(e) => setClickTunes(e.target.value === "radio")}>
              <option value="tone">sets tone</option>
              <option value="radio">tunes radio</option>
            </select></label>
          )}
          {tuning && busy && <span className="warn">Not while transmitting</span>}
          <button aria-expanded={options} onClick={() => setOptions(!options)}>Display…</button>
          <button onClick={() => setZoom((z) => z / 2)} disabled={span >= nyquist} aria-label="Zoom out">−</button>
          <span className="mono" title="Width shown">{+(span / 1000).toFixed(1)} kHz</span>
          <button onClick={() => setZoom((z) => Math.min(8, z * 2))} disabled={zoom >= 8} aria-label="Zoom in">+</button>
        </>,
        bar,
      )}
      {options && (
        <div className="spectrum-bar">
          {selectedHz !== null && <label>Tone Hz <input type="number" min={50} max={nyquist - 1} step={10} value={Math.round(selectedHz)}
            onChange={(e) => e.target.value && onSelect(clamp(+e.target.value))} /></label>}
          <label><input type="checkbox" checked={peakHold} onChange={(e) => {
            data.current.peak = null;
            setPeakHold(e.target.checked);
          }} /> Peak hold</label>
          <label>Floor dB <input type="number" min={-160} max={ceil - 10} step={5} value={floor}
            onChange={(e) => e.target.value && setFloor(Math.min(ceil - 10, +e.target.value))} /></label>
          <label>Top dB <input type="number" min={floor + 10} max={20} step={5} value={ceil}
            onChange={(e) => e.target.value && setCeil(Math.max(floor + 10, +e.target.value))} /></label>
          <label>Averaging <select value={average} onChange={(e) => setAverage(+e.target.value)}>
            {[1, 2, 4, 8, 16].map((n) => <option key={n} value={n}>{n === 1 ? "Off" : `${n} rows`}</option>)}
          </select></label>
          {!lowPower && <label>Colors <select value={palette} onChange={(e) => setPalette(e.target.value)}>
            {Object.keys(PALETTES).map((p) => <option key={p}>{p}</option>)}
          </select></label>}
          <label>FFT <select value={fftSize} onChange={(e) => setFftSize(+e.target.value)}>
            {!fftSize && <option value={0}>Default</option>}
            {[512, 1024, 2048, 4096, 8192, 16384].map((n) => <option key={n} value={n}>{n}</option>)}
          </select></label>
        </div>
      )}
      <div
        className="plots"
        {...(selectedHz === null ? {} : {
          tabIndex: 0,
          role: "slider",
          "aria-label": "Signal selection. Left and right arrows move the receive tone.",
          "aria-valuemin": 50,
          "aria-valuemax": nyquist,
          "aria-valuenow": Math.round(selectedHz),
        })}
        onPointerMove={(e) => setCursor(hzAt(e.clientX, e.currentTarget))}
        onPointerLeave={() => setCursor(null)}
        onClick={(e) => {
          if (selectedHz === null) return;
          const hz = clamp(hzAt(e.clientX, e.currentTarget));
          if (!tuning) onSelect(hz);
          else if (!busy) onTune(hz);
        }}
        onKeyDown={(e) => {
          if (selectedHz === null) return;
          const step = e.shiftKey ? 100 : 10;
          if (e.key === "ArrowLeft") onSelect(clamp(selectedHz - step));
          if (e.key === "ArrowRight") onSelect(clamp(selectedHz + step));
        }}
      >
        <canvas ref={trace} className="trace" />
        {!lowPower && !traceOnly && <canvas ref={fall} className="waterfall" />}
        {cursor !== null && <span className="mono cursor">{Math.round(cursor)} Hz</span>}
      </div>
    </section>
  );
}
