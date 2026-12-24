import { useEffect, useState, type ReactNode } from "react";
import type { AlertRules } from "../../../packages/contracts/generated/AlertRules";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { RadioModel } from "../../../packages/contracts/generated/RadioModel";
import type { Profile } from "../../../packages/contracts/generated/Profile";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";
import type { AudioDevice } from "../../../packages/contracts/generated/AudioDevice";
import { desktop, lease, local, message, send } from "./api";
import { hereDevices, hereListen, type HereDevices } from "./here";
import { StationLocation } from "./StationChooser";
import { PREF, pref, setPref, radioKey, useVolume } from "./prefs";
import Volume from "./Volume";
import { connectRadio, disconnectRadio } from "./radio";
import { REMOTE_HEADSET } from "./here";
import Icon, { type IconName } from "./icons";
import { VoiceTextSettings } from "./VoiceText";
import { FrequencySettings } from "./SavedFrequencies";
import ControlsSettings from "./ControlsSettings";
import Accessories from "./Accessories";
import Assistant from "./Assistant";

const THEMES = ["midnight", "amber", "daylight", "night", "field", "oled"];
const BAUD = [4800, 9600, 19200, 38400, 57600, 115200];
const DEFAULT_NTP = "pool.ntp.org";
const NTP_SERVERS = [DEFAULT_NTP, "time.nist.gov", "time.cloudflare.com", "time.google.com", "time.apple.com", "time.windows.com"];
const CALLSIGN = /^[A-Z0-9/]{3,12}$/;

export type SettingsTab = "station" | "radio" | "frequencies" | "audio" | "modes" | "clock" | "alerts" | "appearance" | "remote" | "controls" | "accessories" | "assistant";
// In groups, each in the order a new station is set up.
const GROUPS: [string, [SettingsTab, string, IconName][]][] = [
  ["Set up", [
    ["station", "Station", "user"], ["radio", "Radio", "radio"], ["audio", "Audio", "headset"], ["clock", "Clock", "clock"],
  ]],
  ["Operating", [
    ["frequencies", "Frequencies", "antenna"], ["modes", "Modes", "modes"], ["alerts", "Alerts", "bell"],
    ["accessories", "Accessories", "antenna"], ["assistant", "Assistant", "messages"],
  ]],
  ["App", [
    ["appearance", "Appearance", "palette"], ["controls", "Controls", "link"],
    ...(desktop ? [] : [["remote", "Remote control", "link"] as [SettingsTab, string, IconName]]),
  ]],
];
/** Background, panel and accent of each theme, for its preview. */
const SWATCH: Record<string, [string, string, string]> = {
  midnight: ["#14171b", "#1b1f25", "#35c7dd"], amber: ["#17130d", "#1f1a12", "#ffb000"],
  daylight: ["#eef1f4", "#ffffff", "#00677a"], night: ["#0b0000", "#140202", "#dd4a40"],
  field: ["#000000", "#ffffff", "#ffff00"], oled: ["#000000", "#000000", "#35c7dd"],
};

/** A dropdown of known values, with room to type another. */
function Choice({ label, value, fallback = "", options, custom, placeholder, onChange }: {
  label: string;
  value: string;
  /** Shown when nothing has been chosen. */
  fallback?: string;
  options: string[];
  custom: string;
  placeholder: string;
  onChange: (v: string) => void;
}) {
  const [typing, setTyping] = useState(false);
  const other = typing || (value !== "" && !options.includes(value));
  return (
    <>
      <label>
        {label}
        <select value={other ? "custom" : value || fallback} onChange={(e) => {
          setTyping(e.target.value === "custom");
          onChange(e.target.value === "custom" ? "" : e.target.value);
        }}>
          {!options.includes("") && !(value || fallback) && !other && <option value="">Choose…</option>}
          {options.map((o) => <option key={o} value={o}>{o}</option>)}
          <option value="custom">{custom}</option>
        </select>
      </label>
      {other && (
        <label>
          Custom {label.toLowerCase()}
          <input value={value} placeholder={placeholder} onChange={(e) => onChange(e.target.value)} />
        </label>
      )}
    </>
  );
}


interface Props {
  snap: Snapshot | null;
  theme: string;
  tab: SettingsTab;
  setTab: (t: SettingsTab) => void;
  setTheme: (t: string) => void;
  lowPower: boolean;
  setLowPower: (on: boolean) => void;
  resetLayout: () => void;
  dialHz: number;
}

export default function Settings({ snap, tab, setTab, theme, setTheme, lowPower, setLowPower, resetLayout, dialHz }: Props) {
  const [modeSearch, setModeSearch] = useState("");
  const [profiles, setProfiles] = useState<Profile[]>([]);
  const [form, setForm] = useState<Profile | null>(null);
  const [status, setStatus] = useState("");
  const [radios, setRadios] = useState<RadioModel[]>([]);
  const [rules, setRules] = useState<AlertRules | null>(null);
  const [inputs, setInputs] = useState<AudioDevice[]>([]);
  const [outputs, setOutputs] = useState<AudioDevice[]>([]);
  // With the station elsewhere, "your" audio is this computer's, not the station's.
  const [here, setHere] = useState<HereDevices>({ inputs: [], outputs: [] });
  const loadHere = () => void hereDevices().then(setHere).catch((e) => setStatus(message(e)));
  const [audio, setAudio] = useState(() => ({
    input: pref(PREF.input), radioOutput: pref(radioKey("radioOutput")), radioLevel: pref(radioKey("radioLevel"), "10"),
    mic: pref(PREF.mic), headset: pref(PREF.headset),
  }));
  const volume = String(useVolume());
  const choose = (name: keyof typeof audio, value: string) => {
    setAudio((a) => ({ ...a, [name]: value }));
    setPref(name === "radioOutput" || name === "radioLevel" ? radioKey(name) : PREF[name], value);
  };
  const [ports, setPorts] = useState<string[]>([]);
  const [call, setCall] = useState("");
  const saveRules = (next: AlertRules) => {
    setRules(next);
    void run({ type: "set_alert_rules", rules: next });
  };
  // The station's own choice, so that what another window set is what is shown.
  const radioOutput = snap?.radio_output?.output_id ?? "";
  const current: Profile = form ?? (snap?.profile.name ? snap.profile : {
    name: "Home", callsign: "", grid: "", audio_device_id: "", rig_model: "", rig_address: "", rig_baud: 9600, ntp_server: DEFAULT_NTP,
    ptt_method: "cat", ptt_port: "", rts_high: false,
  });
  const ntp = current.ntp_server;
  const edit = (change: Partial<Profile>) => setForm({ ...current, ...change });
  const run = (command: Command) =>
    send(command)
      .then((r) => {
        if (r.type === "profiles") setProfiles(r.data);
        if (r.type === "radios") setRadios(r.data);
        if (r.type === "serial_ports") setPorts(r.data);
        if (r.type === "audio_inputs") setInputs(r.data);
        if (r.type === "audio_outputs") setOutputs(r.data);
        if (r.type === "alert_rules") setRules((old) => old ?? r.data);
        setStatus("");
        return true;
      })
      .catch((e) => {
        setStatus(message(e));
        return false;
      });
  useEffect(() => {
    void run({ type: "list_profiles" });
    void run({ type: "list_radios" });
    void run({ type: "list_serial_ports" });
    void run({ type: "get_alert_rules" });
    // Listing devices opens none of them.
    void run({ type: "list_audio_inputs" });
    void run({ type: "list_audio_outputs" });
    if (!local()) loadHere();
  }, []);

  type TextKey = "name" | "callsign" | "grid" | "ntp_server";
  const field = (key: TextKey, label: string, placeholder = "") => (
    <label>
      {label}
      <input value={current[key]} placeholder={placeholder} onChange={(e) => setForm({ ...current, [key]: e.target.value })} />
    </label>
  );

  const addCall = () => {
    const next = call.trim().toUpperCase();
    if (!rules || !next) return;
    if (!CALLSIGN.test(next)) {
      setStatus(`${next} does not look like a callsign.`);
      return;
    }
    // Adding a call turns alerts on; a list that does nothing would mislead.
    if (!rules.watch.includes(next)) saveRules({ ...rules, enabled: true, watch: [...rules.watch, next] });
    setCall("");
    setStatus("");
  };

  const listen = (output_id: string, volume: string) =>
    local()
      ? void run({ type: "set_monitor", output_id: output_id || null, volume: Number(volume) / 100 })
      : void hereListen(output_id || null, Number(volume) / 100).then(() => setStatus("")).catch((e) => setStatus(message(e)));
  const device = (label: string, value: string, list: AudioDevice[], none: string, onChange: (v: string) => void) => (
    <label>
      {label}
      <select aria-label={label} value={value} onChange={(e) => onChange(e.target.value)}>
        <option value="">{none}</option>
        {value && !list.some((d) => d.id === value) && <option value={value}>(not connected)</option>}
        {list.map((d) => <option key={d.id} value={d.id}>{d.name}{d.ambiguous && ` (${d.id})`}</option>)}
      </select>
    </label>
  );

  const profileForm = (children: ReactNode, extra?: ReactNode) => (
    <form onSubmit={(e) => {
      e.preventDefault();
      void run({ type: "save_profile", profile: { ...current, ntp_server: current.ntp_server || DEFAULT_NTP } }).then((ok) => ok && setForm(null));
    }}>
      <div className="fields">{children}</div>
      <div className="actions">
        <button className="primary" type="submit" disabled={!current.name}>
          <Icon name="save" />{tab === "radio" ? "Save radio settings" : tab === "clock" ? "Save time server" : "Save profile"}
        </button>
        {extra}
        {form && <span className="warn">Unsaved changes</span>}
        {tab === "station" && snap?.profile.name && (
          <button type="button" className="danger end" onClick={() => void run({ type: "delete_profile", name: snap.profile.name })}>
            <Icon name="trash" />Delete profile
          </button>
        )}
      </div>
    </form>
  );

  const connected = !!snap?.rig?.connected;

  return (
    <section className="panel page settings">
      <div className="settings-tabs" role="tablist" aria-label="Settings">
        {GROUPS.map(([group, tabs]) => (
          <div key={group} className="settings-group" role="presentation">
            <span className="label">{group}</span>
            {tabs.map(([id, name, icon]) => (
              <button key={id} role="tab" aria-selected={tab === id} onClick={() => setTab(id)}><Icon name={icon} />{name}</button>
            ))}
          </div>
        ))}
      </div>
      <div className="settings-body">
        <p role="status" className="warn">{status}</p>

        {tab === "station" && (
          <div className="card">
            <h2><Icon name="user" size={20} />Station profile</h2>
            <p className="hint">Keep one profile for each place you operate from.</p>
            <div className="row wrap">
              {["Home", "Mobile", "Portable", "Remote", ...profiles.map((p) => p.name)]
                .filter((n, i, all) => all.indexOf(n) === i)
                .map((name) => {
                  const saved = profiles.find((p) => p.name === name);
                  return (
                    <button key={name} aria-pressed={snap?.profile.name === name} onClick={() => {
                      if (saved) void run({ type: "activate_profile", name }).then(() => setForm(null));
                      else setForm({ ...current, name });
                    }}>
                      {name}{!saved && " (new)"}
                    </button>
                  );
                })}
            </div>
            {profileForm(<>
              {field("name", "Profile name")}
              {field("callsign", "Callsign", "Your callsign")}
              {field("grid", "Grid", "e.g. AA00aa")}
            </>)}
          </div>
        )}

        {tab === "station" && desktop && <StationLocation />}

        {tab === "radio" && (
          <div className="card">
            <h2><Icon name="radio" size={20} />Radio</h2>
            <p className="hint">The serial or USB connection that reads and tunes the radio.</p>
            {profileForm(<>
              <label>
                Radio
                <select value={current.rig_model} onChange={(e) => edit({ rig_model: e.target.value })}>
                  <option value="">None</option>
                  {radios.map((r) => <option key={r.id} value={r.id}>{r.name}</option>)}
                </select>
              </label>
              <Choice label="Serial port" value={current.rig_address} options={ports} custom="Other or network (tcp://)…"
                placeholder="tcp://host:port" onChange={(rig_address) => edit({ rig_address })} />
              <label>
                Baud rate (match the radio)
                <select value={current.rig_baud || 9600} onChange={(e) => edit({ rig_baud: Number(e.target.value) })}>
                  {BAUD.map((b) => <option key={b} value={b}>{b}</option>)}
                </select>
              </label>
              {current.ptt_method !== "rts" && !current.rig_address.startsWith("tcp://") && (
                <label className="check">
                  <input type="checkbox" checked={current.rts_high} onChange={(e) => edit({ rts_high: e.target.checked })} />
                  Radio needs RTS high
                </label>
              )}
              <label>
                Push to talk
                <select value={current.ptt_method || "cat"} onChange={(e) => edit({ ptt_method: e.target.value })}>
                  <option value="cat">CAT command</option>
                  <option value="rts">RTS line</option>
                  <option value="dtr">DTR line</option>
                  <option value="vox">VOX (the radio keys from the audio)</option>
                </select>
              </label>
              {(current.ptt_method === "rts" || current.ptt_method === "dtr") && (
                <Choice label="PTT port" value={current.ptt_port || "Same as CAT"} options={["Same as CAT", ...ports]} custom="Other…"
                  placeholder="Serial device" onChange={(port) => edit({ ptt_port: port === "Same as CAT" ? "" : port })} />
              )}
            </>, (
              <button type="button" onClick={() => void run({ type: "list_serial_ports" })}><Icon name="refresh" />Refresh ports</button>
            ))}
            {current.ptt_method !== "rts" && !current.rig_address.startsWith("tcp://") && (
              <p className="hint">
                Turn on “Radio needs RTS high” if a Yaesu with CAT RTS enabled (the FT-991A, for one) does not answer.
                Leave it off if anything keys your radio from RTS: it would transmit for as long as it is connected.
              </p>
            )}
            {(current.ptt_method === "rts" || current.ptt_method === "dtr") && (
              <p className="hint">
                Opening a serial port can pulse RTS and DTR for an instant, which this app cannot prevent: connect the
                radio with power turned down or into a dummy load.
              </p>
            )}
            {current.ptt_method === "vox" && (
              <p className="hint">
                With VOX any sound sent to the radio's audio device keys it, including other programs' sounds. Set the
                VOX delay under 3 seconds.
              </p>
            )}
            <div className="actions">
              <button className="primary" disabled={!current.rig_address || !current.rig_model} onClick={() => {
                // Saved as well, so the next start can connect without asking again.
                void run({ type: "save_profile", profile: { ...current, ntp_server: current.ntp_server || DEFAULT_NTP } }).then((ok) => {
                  if (!ok) return;
                  setForm(null);
                  void connectRadio(current).then(() => setStatus("")).catch((e) => setStatus(message(e)));
                });
              }}>
                <Icon name="link" />Save and connect
              </button>
              <button disabled={!snap?.rig} onClick={() => void disconnectRadio().catch((e) => setStatus(message(e)))}><Icon name="unlink" />Disconnect</button>
              <span className={`pill ${connected ? "good" : ""}`}>
                {!snap?.rig ? `Not connected${ports.length ? "" : "; no serial ports found"}` :
                  connected ? `${((snap.rig.dial_hz ?? 0) / 1e6).toFixed(6)} MHz ${snap.rig.mode ?? ""}; PTT ${snap.rig.ptt === null ? "not reported" : snap.rig.ptt ? "ON" : "off"}` :
                    snap.rig.error}
              </span>
            </div>
          </div>
        )}

        {tab === "frequencies" && <FrequencySettings dialHz={dialHz} />}

        {tab === "audio" && (<>
          <div className="card">
            <h2><Icon name="radio" size={20} />Radio audio</h2>
            <p className="hint">The audio interface or USB sound card connected to the radio.</p>
            <div className="fields">
              {device("From the radio (receive)", audio.input, inputs, "None", (v) => {
                choose("input", v);
                void run(v ? { type: "start_live", device_id: v } : { type: "close_source" });
              })}
              {snap?.radio_allowed && device("To the radio (transmit)", radioOutput, outputs.filter((d) => !d.id.startsWith("remote:")), "None", (v) => {
                choose("radioOutput", v);
                void run({ type: "set_radio_output", output_id: v || null, level: Number(audio.radioLevel) / 100 });
              })}
              {snap?.radio_allowed && (
                <label>
                  Transmit level %
                  <input type="number" min={1} max={100} value={audio.radioLevel} onChange={(e) => {
                    choose("radioLevel", e.target.value);
                    const level = Number(e.target.value) / 100;
                    if (radioOutput && level >= 0.01 && level <= 1) void run({ type: "set_radio_output", output_id: radioOutput, level });
                  }} />
                </label>
              )}
            </div>
            {snap?.radio_allowed === false && !local() ? (
              <p className="hint warn">This station cannot transmit. Its service must be started with --allow-radio-transmit (see docs/remote.md).</p>
            ) : (
              <p className="hint">With a radio connected and its audio chosen here, talk and send transmit on it. For a first test use a dummy load and low power.</p>
            )}
          </div>
          <div className="card">
            <h2><Icon name="headset" size={20} />Your audio</h2>
            <p className="hint">
              {local()
                ? "What you talk into and listen on, for voice."
                : "What you talk into and listen on, for voice: this computer's, not the station's. The station sends what it hears here, and your microphone to it while you talk."}
            </p>
            {!local() && !here.inputs.length && (
              <p className="hint">
                {desktop
                  ? "No microphone was found on this computer."
                  : "This browser only allows a microphone on https or localhost, so only listening is offered. To talk, open the station through an SSH tunnel (see docs/remote.md) or use the desktop app."}
              </p>
            )}
            <div className="fields">
              {device("Your microphone", audio.mic, local() ? inputs : here.inputs, "None", (v) => choose("mic", v))}
              {device("Your headset (listen)", audio.headset, local() ? outputs : here.outputs, "Off", (v) => {
                choose("headset", v);
                listen(v, volume);
              })}
              {/* Only the level changes here, so the player on this computer is left running. */}
              <Volume onChange={(percent) => {
                if (audio.headset) void run({ type: "set_monitor", output_id: local() ? audio.headset : REMOTE_HEADSET, volume: percent / 100 });
              }} />
            </div>
            <div className="actions">
              <button onClick={() => {
                void run({ type: "list_audio_inputs" });
                void run({ type: "list_audio_outputs" });
                if (!local()) loadHere();
              }}><Icon name="refresh" />Refresh devices</button>
              <span className="muted">Choices are saved as you make them.</span>
            </div>
          </div>
          <VoiceTextSettings />
        </>)}

        {tab === "clock" && (
          <div className="card">
            <h2><Icon name="clock" size={20} />Clock</h2>
            <p className="hint">FT8 and FT4 need an accurate clock. The app never changes it.</p>
            {profileForm(
              <Choice label="NTP server" value={ntp} fallback={DEFAULT_NTP} options={NTP_SERVERS} custom="Custom…"
                placeholder="time.example.org" onChange={(ntp_server) => edit({ ntp_server })} />,
            )}
            <div className="actions">
              <button onClick={() => void run({ type: "check_clock", server: ntp || DEFAULT_NTP })}>
                <Icon name="refresh" />Check clock (contacts {ntp || DEFAULT_NTP})
              </button>
              <span className={`pill ${snap?.clock ? "good" : ""}`} role="status">
                {snap?.clock_error ? `Failed: ${snap.clock_error}` : snap?.clock
                  ? `Offset ${snap.clock.offset_s.toFixed(3)} s ± ${snap.clock.uncertainty_s.toFixed(3)} s`
                  : "Not checked"}
              </span>
            </div>
          </div>
        )}

        {tab === "modes" && (
          <div className="card">
            <h2><Icon name="modes" size={20} />Modes</h2>
            <p className="hint">Modes switched off are left out of the mode list.</p>
            <input type="search" aria-label="Search modes" placeholder={`Search ${snap?.modules.length ?? ""} modes`}
              value={modeSearch} onChange={(e) => setModeSearch(e.target.value)} />
            <ul className="modes">
              {snap?.modules.filter(({ manifest: m }) => `${m.name} ${m.description}`.toLowerCase().includes(modeSearch.trim().toLowerCase())).map(({ manifest: m, enabled, fault }) => (
                <li key={m.id}>
                  <label>
                    <input type="checkbox" checked={enabled}
                      onChange={(e) => void run({ type: "set_module_enabled", id: m.id, enabled: e.target.checked })} />
                    <strong>{m.name}</strong>
                  </label>
                  <span className="muted">{fault ? `Stopped: ${fault}` : m.description}</span>
                </li>
              ))}
            </ul>
          </div>
        )}

        {tab === "alerts" && rules && (<>
          <div className="card">
            <h2><Icon name="bell" size={20} />Alerts</h2>
            <p className="hint">Shows a notice when a callsign appears in what you receive.</p>
            <div className="switches">
              <label>Alerts on<input type="checkbox" checked={rules.enabled} onChange={(e) => saveRules({ ...rules, enabled: e.target.checked })} /></label>
              <label>Alert on my callsign<input type="checkbox" checked={rules.my_call} onChange={(e) => saveRules({ ...rules, my_call: e.target.checked })} /></label>
              <label>Seconds before repeating an alert<input type="number" min={10} value={rules.cooldown_s || 60}
                onChange={(e) => saveRules({ ...rules, cooldown_s: Math.max(0, +e.target.value) })} /></label>
            </div>
          </div>
          <div className="card">
            <h2>Watched callsigns</h2>
            <form className="row" onSubmit={(e) => {
              e.preventDefault();
              addCall();
            }}>
              <input aria-label="Callsign to watch" placeholder="Callsign" value={call} onChange={(e) => setCall(e.target.value)} />
              <button type="submit" disabled={!call.trim()}><Icon name="plus" />Add</button>
            </form>
            <ul className="watch" aria-label="Watched callsigns">
              {rules.watch.map((c) => (
                <li key={c} className="chip">
                  <span className="mono">{c}</span>
                  <button title={`Delete ${c}`} aria-label={`Delete ${c}`}
                    onClick={() => saveRules({ ...rules, watch: rules.watch.filter((w) => w !== c) })}>
                    <Icon name="trash" />
                  </button>
                </li>
              ))}
              {rules.watch.length === 0 && <li className="muted">No callsigns yet.</li>}
            </ul>
          </div>
        </>)}

        {tab === "controls" && <ControlsSettings />}
        {tab === "accessories" && <Accessories />}
        {tab === "assistant" && <Assistant />}

        {tab === "appearance" && (
          <div className="card">
            <h2><Icon name="palette" size={20} />Appearance</h2>
            <p className="hint">Night keeps your eyes adapted; Field reads in sunlight.</p>
            <div className="swatches" role="group" aria-label="Theme">
              {THEMES.map((t) => (
                <button key={t} aria-pressed={theme === t} onClick={() => setTheme(t)}>
                  <span className="swatch" aria-hidden="true">
                    {SWATCH[t].map((colour, i) => <span key={i} style={{ background: colour }} />)}
                  </span>
                  {t}
                </button>
              ))}
            </div>
            <label>
              <input type="checkbox" checked={lowPower} onChange={(e) => setLowPower(e.target.checked)} /> Low power
            </label>
            <p className="hint">For a small computer or remote desktop: no waterfall, and the screen is redrawn less often.</p>
            <div className="actions">
              <button onClick={resetLayout}><Icon name="refresh" />Reset layout</button>
            </div>
          </div>
        )}

        {tab === "remote" && (
          <div className="card">
            <h2><Icon name="link" size={20} />Remote control</h2>
            <p className="hint">Needed to arm when the service uses tokens. Lapses 30 s after this page goes quiet.</p>
            <div className="actions">
              <button onClick={() => void lease(true).then((h) => setStatus(`Transmit control: ${h}`)).catch((e) => setStatus(message(e)))}>
                Take transmit control
              </button>
              <button onClick={() => void lease(false).then(() => setStatus("Released.")).catch((e) => setStatus(message(e)))}>
                Release
              </button>
            </div>
          </div>
        )}
      </div>
    </section>
  );
}
