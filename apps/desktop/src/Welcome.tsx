import { useEffect, useState, type ReactNode } from "react";
import type { AudioDevice } from "../../../packages/contracts/generated/AudioDevice";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";
import { message, send } from "./api";
import Icon, { type IconName } from "./icons";
import { PREF, pref, setPref } from "./prefs";
import { SdrOpen } from "./SdrBar";

/** Shorter names for the bundled recordings, beside a heading that already says "recording". */
const SHORT: Record<string, string> = { "practice-receive": "Morse (CW)", "ft8-offair": "FT8", "rtty-2125": "RTTY", "packet-1200": "Packet (APRS)" };

interface Props {
  snap: Snapshot;
  run: (c: Command) => Promise<unknown>;
  setUp: (tab: "station" | "radio" | "audio") => void;
  practice: (recording: string) => void;
}

/** One thing to set up: what it is, whether it is done, and the control that does it. */
function Step({ done, icon, title, detail, children }: {
  done: boolean;
  icon: IconName;
  title: string;
  detail: string;
  children?: ReactNode;
}) {
  return (
    <li className={done ? "step done" : "step"}>
      <span className="step-mark" aria-label={done ? "Done" : "To do"}><Icon name={done ? "check" : icon} size={18} /></span>
      <div className="step-body">
        <h3>{title}</h3>
        <p>{detail}</p>
        {children}
      </div>
    </li>
  );
}

/** Shown while nothing is being received: what is left to set up, and ways to start listening. */
export default function Welcome({ snap, run, setUp, practice }: Props) {
  const [inputs, setInputs] = useState<AudioDevice[]>([]);
  const [path, setPath] = useState("");
  const [call, setCall] = useState("");
  const [grid, setGrid] = useState("");
  const [problem, setProblem] = useState("");
  const list = () =>
    send({ type: "list_audio_inputs" })
      .then((r) => r.type === "audio_inputs" && setInputs(r.data))
      .catch((e) => setProblem(message(e)));
  useEffect(() => void list(), []);

  const named = !!snap.profile.callsign;
  const rig = snap.rig?.connected ? snap.rig : null;
  const headset = !!pref(PREF.headset);

  const saveName = () => {
    const profile = snap.profile.name ? snap.profile : {
      name: "Home", callsign: "", grid: "", audio_device_id: "", rig_model: "", rig_address: "", rig_baud: 9600,
      ntp_server: "pool.ntp.org", ptt_method: "cat", ptt_port: "", rts_high: false,
    };
    send({ type: "save_profile", profile: { ...profile, callsign: call, grid } })
      .then(() => setProblem(""))
      .catch((e) => setProblem(message(e)));
  };

  return (
    <div className="welcome">
      <header>
        <h1>{named ? `Welcome, ${snap.profile.callsign}` : "Let’s get you on the air"}</h1>
        <p className="muted">Choose your radio’s sound input to start receiving, or try a recording first.</p>
      </header>
      {problem && <p role="alert" className="warn">{problem}</p>}
      <ol className="steps">
        <Step done={named} icon="user" title="Your station"
          detail={named ? `${snap.profile.callsign}${snap.profile.grid ? ` in ${snap.profile.grid}` : ""}` : "Your callsign goes in your log and in what you send."}>
          {named ? <button type="button" className="quiet" onClick={() => setUp("station")}>Change</button> : (
            <form className="row wrap" onSubmit={(e) => {
              e.preventDefault();
              saveName();
            }}>
              <input aria-label="Your callsign" placeholder="Callsign" size={10} value={call} onChange={(e) => setCall(e.target.value.toUpperCase())} />
              <input aria-label="Your grid" placeholder="Grid (AA00)" size={10} value={grid} onChange={(e) => setGrid(e.target.value)} />
              <button type="submit" className="primary" disabled={!call.trim()}>Save</button>
            </form>
          )}
        </Step>
        <Step done={!!rig} icon="radio" title="Your radio"
          detail={rig ? "Connected. The frequency above follows the radio." : "Optional. Lets the app read and tune the frequency, and transmit."}>
          <button type="button" className={rig ? "quiet" : ""} onClick={() => setUp("radio")}>{rig ? "Change" : "Connect a radio…"}</button>
        </Step>
        <Step done={false} icon="headset" title="Start receiving" detail="The sound card or USB audio that the radio plays into.">
          <div className="row wrap">
            <select aria-label="Listen to" value="" onPointerDown={() => void list()} onChange={(e) => {
              setPref(PREF.input, e.target.value);
              void run({ type: "start_live", device_id: e.target.value });
            }}>
              <option value="">Choose the radio’s audio…</option>
              {inputs.map((d) => <option key={d.id} value={d.id}>{d.name}{d.ambiguous && ` (${d.id})`}</option>)}
            </select>
            <button type="button" className="quiet" onClick={() => setUp("audio")}>
              {headset ? "Speakers and microphone" : "Set up speakers and microphone"}
            </button>
          </div>
        </Step>
      </ol>

      <section className="practice">
        <h2>No radio handy?</h2>
        <p className="muted">Practice with a recording. Nothing is transmitted, and contacts go in a separate practice log.</p>
        <div className="row wrap">
          {snap.recordings.map((r) => (
            <button key={r.id} type="button" onClick={() => practice(r.id)}><Icon name="play" />{SHORT[r.id] ?? r.label}</button>
          ))}
        </div>
      </section>

      <details className="other-sources">
        <summary>Open a file or an SDR</summary>
        <form className="row" onSubmit={(e) => {
          e.preventDefault();
          if (path.trim()) void run({ type: "open_file", path: path.trim() });
        }}>
          <input aria-label="WAV file path" placeholder="Path to a WAV file on the station computer" value={path} onChange={(e) => setPath(e.target.value)} />
          <button type="submit" disabled={!path.trim()}><Icon name="upload" />Open</button>
        </form>
        <SdrOpen run={run} />
      </details>
    </div>
  );
}
