import { useEffect, useState } from "react";
import type { BandReport } from "../../../packages/contracts/generated/BandReport";
import { send } from "./api";

const age = (s: number) => (s < 60 ? `${s.toFixed(0)} s` : `${(s / 60).toFixed(0)} min`);
const mhz = (hz: number) => (hz / 1e6).toFixed(4);

/** Stations this receiver decoded, and apart from them what others reported. */
export default function BandMonitor({ tune }: { tune: (hz: number) => void }) {
  const [report, setReport] = useState<BandReport>({ local: [], remote: [], cluster: null });
  useEffect(() => {
    const poll = () => void send({ type: "band_monitor" }).then((r) => r.type === "band_monitor" && setReport(r.data)).catch(() => {});
    poll();
    const id = setInterval(poll, 2000);
    return () => clearInterval(id);
  }, []);

  return (
    <div className="card">
      <h2>Band monitor</h2>
      <p className="hint">The last hour. Signals are not classified: only modes that decode callsigns list stations.</p>
      <h3>Decoded by this station ({report.local.length})</h3>
      {report.local.length === 0 ? <p className="muted">Nothing decoded yet.</p> : (
        <div className="scroll spots">
          <table aria-label="Decoded by this station">
            <thead><tr><th>Age</th><th>Call</th><th>Frequency</th><th>SNR</th><th>Mode</th><th>Times</th><th>Source</th></tr></thead>
            <tbody>
              {report.local.map((h) => (
                <tr key={`${h.call}/${h.mode}/${h.replayed}`}>
                  <td>{age(h.age_s)}</td><td>{h.call}</td>
                  <td>{h.freq_hz === null ? `audio ${h.audio_hz.toFixed(0)} Hz` : `${mhz(h.freq_hz)} MHz`}</td>
                  <td>{h.snr_db === null ? "unknown" : `${h.snr_db.toFixed(0)} dB`}</td>
                  <td>{h.mode}</td><td>{h.count}</td>
                  <td>{h.replayed ? "replayed recording" : "this receiver"}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <h3>Reported by others ({report.remote.length})</h3>
      <p className="muted">
        {report.cluster ? `DX cluster ${report.cluster}. Not heard here unless it also appears above.` : "No DX cluster connected."}
      </p>
      {report.remote.length > 0 && (
        <div className="scroll spots">
          <table aria-label="Reported by others">
            <thead><tr><th>Age</th><th>Call</th><th>MHz</th><th>Reported by</th><th>Comment</th></tr></thead>
            <tbody>
              {report.remote.map((s) => (
                <tr key={`${s.call}/${s.freq_hz}`}>
                  <td>{age(s.age_s)}</td><td>{s.call}</td>
                  <td><button title="Tune to this report" onClick={() => tune(s.freq_hz)}>{mhz(s.freq_hz)}</button></td>
                  <td>{s.spotter} (cluster)</td><td>{s.comment}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
