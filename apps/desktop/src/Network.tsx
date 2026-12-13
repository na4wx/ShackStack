import { useEffect, useState } from "react";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { Reply } from "../../../packages/contracts/generated/Reply";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";
import { message, send } from "./api";
import Icon from "./icons";
import BandMonitor from "./BandMonitor";

const saved = (key: string, fallback = "") => localStorage.getItem(`net.${key}`) ?? fallback;

/** A text box whose value survives restarts. Never used for passwords. */
function useSaved(key: string, fallback = ""): [string, (v: string) => void] {
  const [value, set] = useState(() => saved(key, fallback));
  return [value, (v) => {
    localStorage.setItem(`net.${key}`, v);
    set(v);
  }];
}

type Spots = Extract<Reply, { type: "spots" }>["data"];

/** Everything that talks to something beyond this computer. Each part starts only when asked. */
export default function Network({ snap, tune }: { snap: Snapshot | null; tune: (hz: number) => void }) {
  const [status, setStatus] = useState("");
  const [cluster, setCluster] = useSaved("cluster");
  const [spots, setSpots] = useState<Spots>({ connected: null, spots: [] });
  const [solar, setSolar] = useState<{ label: string; value: string }[]>([]);
  const [reporting, setReporting] = useState({ psk_reporter: false, wsprnet: false });
  const [rotor, setRotor] = useSaved("rotator", "127.0.0.1:4533");
  const [azimuth, setAzimuth] = useState("0");
  const [elevation, setElevation] = useState("0");
  const [gpsd, setGpsd] = useSaved("gpsd", "127.0.0.1:2947");
  const [broker, setBroker] = useSaved("mqtt");
  const [user, setUser] = useSaved("mqttUser");
  const [password, setPassword] = useState("");

  const run = (command: Command, done?: string) =>
    send(command)
      .then((r) => {
        if (r.type === "spots") setSpots(r.data);
        if (r.type === "solar") setSolar(r.data);
        if (r.type === "reporting") setReporting(r.data);
        if (done !== undefined) setStatus(done);
      })
      .catch((e) => setStatus(message(e)));
  useEffect(() => {
    void run({ type: "reporting" });
    const poll = () => {
      void run({ type: "list_spots" });
      void run({ type: "solar" });
    };
    poll();
    const id = setInterval(poll, 2000);
    return () => clearInterval(id);
  }, []);
  const report = (next: typeof reporting) =>
    run({ type: "set_reporting", ...next }, "").then(() => run({ type: "reporting" }));

  return (
    <section className="panel page">
      <h2>Network</h2>
      <p className="muted">Nothing here contacts anything until you press its button or tick its box.</p>
      <p role="status" className="warn">{status || snap?.notice}</p>

      <BandMonitor tune={tune} />

      <div className="card">
        <h2>DX cluster</h2>
        <p className="hint">Logs in with your callsign. Only your callsign is sent.</p>
        <div className="row wrap">
          <input aria-label="Cluster address" placeholder="host:port" value={cluster} onChange={(e) => setCluster(e.target.value)} />
          <button disabled={!cluster.trim()} onClick={() => void run({ type: "connect_cluster", address: cluster }, "")}>
            <Icon name="link" />Connect
          </button>
          <button disabled={!spots.connected} onClick={() => void run({ type: "disconnect_cluster" }, "")}>
            <Icon name="unlink" />Disconnect
          </button>
          <span className="muted">{spots.connected ? `Connected to ${spots.connected}` : "Not connected"}</span>
        </div>
        {spots.spots.length > 0 && (
          <div className="scroll spots">
            <table>
              <thead><tr><th>UTC</th><th>MHz</th><th>Call</th><th>Spotter</th><th>Comment</th></tr></thead>
              <tbody>
                {[...spots.spots].reverse().map((s, i) => (
                  <tr key={i}>
                    <td>{s.time_utc}</td>
                    <td><button title="Tune to this spot" onClick={() => tune(s.frequency_hz)}>{(s.frequency_hz / 1e6).toFixed(4)}</button></td>
                    <td>{s.call}</td><td>{s.spotter}</td><td>{s.comment}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>

      <div className="card">
        <h2>Reception reports</h2>
        <p className="hint">Sends your callsign, grid and what your receiver decodes live, every five minutes. Recordings are never reported.</p>
        <div className="row wrap">
          <label><input type="checkbox" checked={reporting.psk_reporter}
            onChange={(e) => void report({ ...reporting, psk_reporter: e.target.checked })} /> PSK Reporter (FT8, FT4)</label>
          <label><input type="checkbox" checked={reporting.wsprnet}
            onChange={(e) => void report({ ...reporting, wsprnet: e.target.checked })} /> WSPRnet (WSPR)</label>
        </div>
      </div>

      <div className="card">
        <h2>Solar conditions</h2>
        <div className="row wrap">
          <button onClick={() => void run({ type: "fetch_solar" }, "Fetching from NOAA…")}><Icon name="refresh" />Fetch now</button>
        </div>
        <dl className="measurements">
          {solar.map((f) => <div key={f.label}><dt>{f.label}</dt><dd className="mono">{f.value}</dd></div>)}
        </dl>
      </div>

      <div className="card">
        <h2>Rotator</h2>
        <p className="hint">Through your own rotctld. It moves only when you press Point.</p>
        <div className="row wrap">
          <input aria-label="rotctld address" value={rotor} onChange={(e) => setRotor(e.target.value)} />
          <label>Azimuth <input type="number" min={0} max={450} value={azimuth} onChange={(e) => setAzimuth(e.target.value)} /></label>
          <label>Elevation <input type="number" min={0} max={180} value={elevation} onChange={(e) => setElevation(e.target.value)} /></label>
          <button onClick={() => void run({ type: "point_rotator", address: rotor, azimuth: +azimuth, elevation: +elevation }, "")}>Point</button>
          <button className="danger" onClick={() => void run({ type: "stop_rotator", address: rotor }, "")}><Icon name="stop" />Stop rotator</button>
        </div>
      </div>

      <div className="card">
        <h2>GPS</h2>
        <p className="hint">Takes your grid square from your own gpsd.</p>
        <div className="row wrap">
          <input aria-label="gpsd address" value={gpsd} onChange={(e) => setGpsd(e.target.value)} />
          <button onClick={() => void run({ type: "grid_from_gps", address: gpsd }, "Waiting for a fix…")}>Set grid from GPS</button>
          <span className="muted">Grid now: {snap?.profile.grid || "not set"}</span>
        </div>
      </div>

      <div className="card">
        <h2>MQTT and Home Assistant</h2>
        <p className="hint">Publishes frequency, mode, transmit state and alerts to your broker. It accepts no commands. The password is not saved.</p>
        <div className="row wrap">
          <input aria-label="MQTT broker" placeholder="host:port" value={broker} onChange={(e) => setBroker(e.target.value)} />
          <input aria-label="MQTT user" placeholder="user (optional)" value={user} onChange={(e) => setUser(e.target.value)} />
          <input aria-label="MQTT password" type="password" placeholder="password" value={password} onChange={(e) => setPassword(e.target.value)} />
          <button disabled={!broker.trim()} onClick={() => void run({ type: "set_mqtt", address: broker, user, password }, "Publishing.")}>Start</button>
          <button onClick={() => void run({ type: "set_mqtt", address: null, user: "", password: "" }, "Publishing stopped.")}>Stop</button>
        </div>
      </div>
    </section>
  );
}
