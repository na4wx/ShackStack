import { useState } from "react";
import { connectStation, message, remoteStation, useThisComputer } from "./api";
import Icon from "./icons";
import { PREF, pref, setPref } from "./prefs";

/** Address and token of another computer's station. The token is asked for each time the app starts. */
function RemoteForm({ onDone }: { onDone: () => void }) {
  const [url, setUrl] = useState(pref(PREF.remoteUrl));
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const connect = async () => {
    setBusy(true);
    setError("");
    try {
      const address = await connectStation(url, token);
      setPref(PREF.remoteUrl, address);
      setPref(PREF.station, "remote");
      onDone();
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form className="fields" onSubmit={(e) => { e.preventDefault(); void connect(); }}>
      <label>
        Station address
        <input value={url} placeholder="10.0.0.231:14747" autoFocus spellCheck={false} onChange={(e) => setUrl(e.target.value)} />
      </label>
      <label>
        Access token
        <input type="password" value={token} autoComplete="off" onChange={(e) => setToken(e.target.value)} />
      </label>
      {error && <p role="alert" className="warn">{error}</p>}
      <div className="row">
        <button type="submit" disabled={busy || !url.trim()}><Icon name="link" />{busy ? "Connecting…" : "Connect"}</button>
      </div>
    </form>
  );
}

/** Shown at start when the last session ran another computer's station. */
export function StationChooser({ onDone }: { onDone: () => void }) {
  const own = async () => {
    await useThisComputer();
    setPref(PREF.station, "");
    onDone();
  };
  return (
    <section className="panel page station-choice">
      <div className="card">
        <h2><Icon name="link" size={20} />Which station?</h2>
        <p className="hint">
          Run the station on another computer on your network, such as the one the radio is plugged into. Its radio and
          sound card stay there and this window is its screen. A remote station never transmits.
        </p>
        <RemoteForm onDone={onDone} />
      </div>
      <div className="card">
        <h2><Icon name="radio" size={20} />This computer</h2>
        <p className="hint">Use a radio and sound card connected here.</p>
        <button type="button" onClick={() => void own()}>Use this computer</button>
      </div>
    </section>
  );
}

/** In Settings > Station: where the station is, and a way to change it. */
export function StationLocation() {
  const [changing, setChanging] = useState(false);
  const address = remoteStation();
  const leave = async () => {
    await useThisComputer();
    setPref(PREF.station, "");
    window.location.reload();
  };
  return (
    <div className="card">
      <h2><Icon name="link" size={20} />Station location</h2>
      <p className="hint">
        {address ? `Running the station at ${address}. Its radio and sound card are there.` : "Running this computer's own station."}
      </p>
      {address && (
        <div className="row">
          <button type="button" onClick={() => void leave()}>Use this computer</button>
        </div>
      )}
      {!changing ? (
        <div className="row">
          <button type="button" onClick={() => setChanging(true)}>{address ? "Connect to a different station…" : "Run another computer's station…"}</button>
        </div>
      ) : (
        <RemoteForm onDone={() => window.location.reload()} />
      )}
    </div>
  );
}
