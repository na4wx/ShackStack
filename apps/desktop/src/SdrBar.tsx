import { useEffect, useRef, useState } from "react";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { SdrStatus } from "../../../packages/contracts/generated/SdrStatus";
import { message, send } from "./api";

const DEMODS: [string, string][] = [["usb", "USB"], ["lsb", "LSB"], ["cw", "CW"], ["am", "AM"], ["fm", "FM"], ["data-fm", "FM data"]];

/** Opens an IQ recording or an rtl_tcp server. */
export function SdrOpen({ run }: { run: (c: Command) => Promise<unknown> }) {
  const [path, setPath] = useState("");
  const [address, setAddress] = useState(() => localStorage.getItem("sdrAddress") ?? "127.0.0.1:1234");
  const [mhz, setMhz] = useState("145.000");
  return (
    <details className="sdropen">
      <summary>SDR…</summary>
      <form className="row wrap" onSubmit={(e) => {
        e.preventDefault();
        if (path.trim()) void run({ type: "open_iq", path: path.trim() });
      }}>
        <input aria-label="IQ recording path" placeholder="Path to a SigMF or IQ WAV recording" value={path} onChange={(e) => setPath(e.target.value)} />
        <button type="submit" disabled={!path.trim()}>Open IQ recording</button>
      </form>
      <form className="row wrap" onSubmit={(e) => {
        e.preventDefault();
        localStorage.setItem("sdrAddress", address);
        void run({ type: "connect_sdr", address, center_hz: Math.round(+mhz * 1e6), sample_rate: 1_024_000, gain_db: null });
      }}>
        <input aria-label="rtl_tcp address" value={address} onChange={(e) => setAddress(e.target.value)} />
        <label>Center MHz <input inputMode="decimal" size={9} value={mhz} onChange={(e) => setMhz(e.target.value)} /></label>
        <button type="submit" disabled={!(+mhz > 0)}>Connect rtl_tcp</button>
      </form>
    </details>
  );
}

/** The wideband picture of an SDR source; click it to move the receiver. Hidden otherwise. */
export function SdrPanel() {
  const [status, setStatus] = useState<SdrStatus | null>(null);
  const [problem, setProblem] = useState("");
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    let stopped = false;
    const poll = async () => {
      const r = await send({ type: "sdr_status" }).catch(() => null);
      if (stopped) return;
      if (r?.type === "sdr") setStatus(r.data);
      setTimeout(poll, r?.type === "sdr" && r.data ? 200 : 1000);
    };
    void poll();
    return () => {
      stopped = true;
    };
  }, []);
  useEffect(() => {
    const c = canvas.current;
    if (!c || !status) return;
    c.width = c.clientWidth;
    c.height = c.clientHeight;
    const g = c.getContext("2d")!;
    const style = getComputedStyle(document.documentElement);
    g.clearRect(0, 0, c.width, c.height);
    g.strokeStyle = style.getPropertyValue("--accent");
    g.beginPath();
    status.row.forEach((db, i) => g.lineTo((i / status.row.length) * c.width, ((-10 - Math.max(-110, db)) / 100) * c.height));
    g.stroke();
    // The receiver feeding the decoder is the solid marker.
    for (const r of status.receivers) {
      g.fillStyle = style.getPropertyValue(r.id === status.selected ? "--warn" : "--muted");
      g.fillRect((0.5 + r.offset_hz / status.sample_rate) * c.width - 1, 0, 2, c.height);
    }
  }, [status]);
  if (!status) return null;
  const set = (offset_hz: number, demod: string) =>
    send({ type: "set_sdr_receiver", offset_hz, demod }).then(() => setProblem("")).catch((e) => setProblem(message(e)));
  const act = (command: Command) =>
    send(command).then(() => setProblem("")).catch((e) => setProblem(message(e)));
  const mhz = (offset: number) => (status.center_hz === null ? `${(offset / 1000).toFixed(1)} kHz` : `${((status.center_hz + offset) / 1e6).toFixed(4)} MHz`);
  return (
    <section className="sdrpanel" aria-label="Wideband receiver">
      <div className="row">
        <span className="label">SDR</span>
        <span className="mono">{mhz(status.offset_hz)}</span>
        <select aria-label="Demodulator" value={status.demod} onChange={(e) => void set(status.offset_hz, e.target.value)}>
          {DEMODS.map(([id, name]) => <option key={id} value={id}>{name}</option>)}
        </select>
        {status.center_hz !== null && (
          <label>Center MHz <input key={status.center_hz} defaultValue={(status.center_hz / 1e6).toFixed(4)} size={10}
            onKeyDown={(e) => {
              if (e.key !== "Enter") return;
              void send({ type: "tune_sdr", center_hz: Math.round(+e.currentTarget.value * 1e6) })
                .then(() => setProblem("")).catch((err) => setProblem(message(err)));
            }} /></label>
        )}
        <span className="muted mono">{status.level_dbfs === null ? "" : `${status.level_dbfs.toFixed(0)} dBFS`}</span>
        <span className="muted mono">{mhz(-status.sample_rate / 2)} – {mhz(status.sample_rate / 2)}</span>
        {problem && <span className="warn">{problem}</span>}
      </div>
      <fieldset className="receivers">
        <legend>Receivers: the chosen one feeds the decoder and headset</legend>
        {status.receivers.map((r) => (
          <span key={r.id} className="receiver">
            <label>
              <input type="radio" name="sdr-receiver" checked={r.id === status.selected}
                onChange={() => void act({ type: "select_sdr_receiver", id: r.id })} />
              <span className="mono">{mhz(r.offset_hz)}</span> {DEMODS.find((d) => d[0] === r.demod)?.[1]}
              <span className="muted mono">{r.level_dbfs === null ? "" : ` ${r.level_dbfs.toFixed(0)} dBFS`}</span>
            </label>
            {r.id !== status.selected && (
              <button aria-label={`Remove the receiver at ${mhz(r.offset_hz)}`} onClick={() => void act({ type: "remove_sdr_receiver", id: r.id })}>×</button>
            )}
          </span>
        ))}
        <button disabled={status.receivers.length >= 8}
          onClick={() => void act({ type: "add_sdr_receiver", offset_hz: status.offset_hz, demod: status.demod })}>Add receiver</button>
        {status.load !== null && <span className={status.load > 0.8 ? "warn" : "muted"}>processing {(status.load * 100).toFixed(0)}% of real time</span>}
      </fieldset>
      <canvas ref={canvas} title="Click to move the chosen receiver" onClick={(e) => {
        const box = e.currentTarget.getBoundingClientRect();
        void set(Math.round(((e.clientX - box.left) / box.width - 0.5) * status.sample_rate / 100) * 100, status.demod);
      }} />
    </section>
  );
}
