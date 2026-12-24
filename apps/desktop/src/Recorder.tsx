import { useEffect, useState } from "react";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { RecorderStatus } from "../../../packages/contracts/generated/RecorderStatus";
import { message, send } from "./api";
import Icon from "./icons";

const FORMAT_NAMES: Record<string, string> = { ci16: "16-bit (ci16)", cu8: "8-bit (cu8)", cf32: "Float (cf32)" };
const size = (bytes: number) =>
  bytes >= 1e9 ? `${(bytes / 1e9).toFixed(2)} GB` : `${(bytes / 1e6).toFixed(1)} MB`;
const fileName = (path: string) => path.split(/[\\/]/).pop()!.replace(".sigmf-meta", "");

/** Time machine, IQ recording and bookmarks. Shows only what the open source can do. */
export default function Recorder() {
  const [status, setStatus] = useState<RecorderStatus | null>(null);
  const [problem, setProblem] = useState("");
  const [back, setBack] = useState("30");
  const [length, setLength] = useState("30");
  const [format, setFormat] = useState("ci16");
  const [minutes, setMinutes] = useState("5");
  const [label, setLabel] = useState("");
  const [open, setOpen] = useState(false);

  const refresh = () =>
    send({ type: "recorder_status" })
      .then((r) => r.type === "recorder" && setStatus(r.data))
      .catch(() => setStatus(null));
  useEffect(() => {
    void refresh();
    const id = setInterval(() => void refresh(), 1000);
    return () => clearInterval(id);
  }, []);
  const run = (command: Command) =>
    send(command)
      .then((r) => setProblem(r.type === "saved" ? `Saved ${r.data.path}` : ""))
      .catch((e) => setProblem(message(e)))
      .then(refresh);

  if (!status) return null;
  const { buffer_s, replaying_buffer, iq_formats, iq, iq_files, can_bookmark, bookmarks } = status;
  if (buffer_s === null && !iq_formats.length && !iq_files.length && !can_bookmark) return null;
  const rate = iq_formats.find((f) => f.id === format)?.bytes_per_second ?? 0;
  const seconds = Math.round((+minutes || 0) * 60);
  // Opens by itself while something is running that needs stopping.
  const shown = open || replaying_buffer || !!iq;

  return (
    <>
      <button className="recorder-toggle" aria-expanded={shown} title="Recording, bookmarks and time machine"
        onClick={() => setOpen(!shown)}>
        Record…
        {iq && <strong className="live"> ● IQ {iq.seconds.toFixed(0)} s, {size(iq.bytes)}</strong>}
        {replaying_buffer && <strong className="replay"> ⟲ replaying the buffer</strong>}
      </button>
      {shown && (
    <div className="recorder" role="group" aria-label="Recording, bookmarks and time machine">
      <p role="status" className="warn">{problem}</p>

      {buffer_s !== null && (
        <div className="row wrap">
          <span className="label">Time machine</span>
          <label>From <input inputMode="numeric" size={4} value={back} onChange={(e) => setBack(e.target.value)} /> s ago</label>
          <label>for <input inputMode="numeric" size={4} value={length} onChange={(e) => setLength(e.target.value)} /> s</label>
          <button disabled={!(+back >= 1) || !(+length >= 1)}
            onClick={() => void run({ type: "replay_buffer", back_s: Math.round(+back), seconds: Math.round(+length) })}>
            <Icon name="play" />Replay
          </button>
          {replaying_buffer && <button className="primary" onClick={() => void run({ type: "return_to_live" })}>Back to live</button>}
          <span className="muted">{buffer_s.toFixed(0)} s held. Replay never transmits.</span>
        </div>
      )}

      {iq_formats.length > 0 && (iq ? (
        <div className="row wrap">
          <button onClick={() => void run({ type: "stop_iq_recording" })}><Icon name="stop" />Stop IQ recording</button>
          <span className="mono">{iq.seconds.toFixed(0)} of {iq.max_seconds} s, {size(iq.bytes)}</span>
          <span className="muted">{iq.path}</span>
        </div>
      ) : (
        <div className="row wrap">
          <span className="label">IQ recording</span>
          <select aria-label="IQ sample format" value={format} onChange={(e) => setFormat(e.target.value)}>
            {iq_formats.map((f) => <option key={f.id} value={f.id}>{FORMAT_NAMES[f.id] ?? f.id}</option>)}
          </select>
          <label>Stop after <input inputMode="decimal" size={4} value={minutes} onChange={(e) => setMinutes(e.target.value)} /> min</label>
          <span className="muted">needs about {size(rate * seconds)} ({size(rate * 60)} a minute)</span>
          <button disabled={!(seconds >= 1 && seconds <= 3600)}
            onClick={() => void run({ type: "start_iq_recording", format, max_seconds: seconds })}>
            <Icon name="save" />Record IQ
          </button>
        </div>
      ))}

      {iq_files.length > 0 && !iq && (
        <div className="row wrap">
          <select aria-label="Open an IQ recording" value="" onChange={(e) => void run({ type: "open_iq", path: e.target.value })}>
            <option value="">Open an IQ recording…</option>
            {iq_files.map((f) => <option key={f} value={f}>{fileName(f)}</option>)}
          </select>
        </div>
      )}

      {can_bookmark && (
        <>
          <form className="row wrap" onSubmit={(e) => {
            e.preventDefault();
            void run({ type: "add_bookmark", label }).then(() => setLabel(""));
          }}>
            <input aria-label="Bookmark label" placeholder="Bookmark label (optional)" maxLength={200} value={label}
              onChange={(e) => setLabel(e.target.value)} />
            <button type="submit"><Icon name="save" />Bookmark this moment</button>
          </form>
          {bookmarks.map((b) => (
            <div className="row" key={b.index}>
              <button disabled={!!iq} title={iq ? "Stop recording to go back" : "Go to this bookmark"}
                onClick={() => void run({ type: "seek_bookmark", index: b.index })}>
                {b.seconds.toFixed(1)} s
              </button>
              <span>{b.label}</span>
              <button aria-label={`Delete bookmark ${b.label}`} onClick={() => void run({ type: "delete_bookmark", index: b.index })}>
                <Icon name="trash" />
              </button>
            </div>
          ))}
        </>
      )}
    </div>
      )}
    </>
  );
}
