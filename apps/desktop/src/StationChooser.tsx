import { useEffect, useState } from "react";
import { connectStation, forgetStation, message, remoteStation, savedStations, useThisComputer } from "./api";
import Icon from "./icons";
import { PREF, pref, setPref } from "./prefs";

/** The stations connected to before, and a form for another one. */
function RemoteForm({ onDone }: { onDone: () => void }) {
  const [saved, setSaved] = useState<string[]>([]);
  const [url, setUrl] = useState("");
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    savedStations().then(
      (list) => {
        setSaved(list);
        // An address used before tokens were saved still needs its token typed once.
        if (list.length === 0) setUrl(pref(PREF.remoteUrl));
      },
      (e) => setError(message(e)),
    );
  }, []);
  const connect = async (to: string, key: string) => {
    setBusy(true);
    setError("");
    try {
      const address = await connectStation(to, key);
      setPref(PREF.remoteUrl, address);
      setPref(PREF.station, "remote");
      onDone();
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(false);
    }
  };
  const forget = async (address: string) => {
    if (!window.confirm(`Forget ${address} and its access token?`)) return;
    try {
      await forgetStation(address);
      setSaved((list) => list.filter((a) => a !== address));
    } catch (e) {
      setError(message(e));
    }
  };
  return (
    <>
      {saved.length > 0 && (
        <ul className="stations">
          {saved.map((address) => (
            <li key={address} className="row">
              <button type="button" className="station" disabled={busy || address === remoteStation()} onClick={() => void connect(address, "")}>
                <Icon name="link" />{address}{address === remoteStation() && " (connected)"}
              </button>
              <button type="button" disabled={busy} aria-label={`Forget ${address}`} onClick={() => void forget(address)}>Forget</button>
            </li>
          ))}
        </ul>
      )}
      <form className="fields" onSubmit={(e) => { e.preventDefault(); void connect(url, token); }}>
        <label>
          {saved.length > 0 ? "Another station's address" : "Station address"}
          <input value={url} placeholder="10.0.0.231:14747" spellCheck={false} onChange={(e) => setUrl(e.target.value)} />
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
    </>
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
          sound card stay there and this window is its screen. It transmits only if the station allows it.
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
