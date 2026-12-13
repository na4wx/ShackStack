import { useCallback, useEffect, useState } from "react";
import type { AccessoryConfig } from "../../../packages/contracts/generated/AccessoryConfig";
import type { AccessoryRequest } from "../../../packages/contracts/generated/AccessoryRequest";
import type { AccessoryStatus } from "../../../packages/contracts/generated/AccessoryStatus";
import type { Antenna } from "../../../packages/contracts/generated/Antenna";
import { message, send } from "./api";
import Icon from "./icons";

const BLANK: Antenna = { label: "", bands: [], radio_port: 0, switch_position: 0, in_use_elsewhere: false };
const shown = (v: number | null, unit: string) => (v === null ? "unavailable" : `${v.toFixed(1)}${unit}`);

/** Polls the accessories while its screen is open. */
function useAccessories(every: number) {
  const [status, setStatus] = useState<AccessoryStatus | null>(null);
  const [problem, setProblem] = useState("");
  const ask = useCallback(async (request: AccessoryRequest) => {
    try {
      const r = await send({ type: "accessory", request });
      if (r.type === "accessories") setStatus(r.data);
      return true;
    } catch (e) {
      setProblem(message(e));
      return false;
    }
  }, []);
  const act = useCallback((request: AccessoryRequest) => {
    setProblem("");
    return ask(request);
  }, [ask]);
  useEffect(() => {
    void ask({ do: "status" });
    const id = setInterval(() => void ask({ do: "status" }), every);
    return () => clearInterval(id);
  }, [ask, every]);
  return { status, problem, act };
}

/** On the operating screen: shown only when the profile has antennas. */
export function AntennaPicker() {
  const { status, problem, act } = useAccessories(2000);
  if (!status?.config.antennas.length) return null;
  return (
    <div className="transport">
      <label>
        Antenna{" "}
        <select aria-label="Antenna in use" value={status.config.selected ?? ""}
          onChange={(e) => void act({ do: "select_antenna", index: Number(e.target.value) })}>
          <option value="" disabled>Choose…</option>
          {status.config.antennas.map((a, i) => <option key={i} value={i}>{a.label}</option>)}
        </select>
      </label>
      {status.interlock && <span className="warn" role="status">Transmit inhibited: {status.interlock}</span>}
      {problem && <span className="warn" role="alert">{problem}</span>}
    </div>
  );
}

export default function Accessories() {
  const { status, problem, act } = useAccessories(1000);
  const [draft, setDraft] = useState<AccessoryConfig | null>(null);
  // Typed text, kept as typed until saved.
  const [bands, setBands] = useState<Record<number, string>>({});
  useEffect(() => void act({ do: "read_radio" }), [act]);
  if (!status) return <p role="status" className="warn">{problem || "Loading…"}</p>;
  const config = draft ?? status.config;
  const edit = (change: Partial<AccessoryConfig>) => setDraft({ ...config, ...change });
  const antenna = (i: number, change: Partial<Antenna>) =>
    edit({ antennas: config.antennas.map((a, at) => (at === i ? { ...a, ...change } : a)) });
  const save = async () => {
    const antennas = config.antennas.map((a, i) =>
      bands[i] === undefined ? a : { ...a, bands: bands[i].toLowerCase().split(/[\s,]+/).filter(Boolean) });
    if (await act({ do: "configure", config: { ...config, antennas } })) {
      setDraft(null);
      setBands({});
    }
  };
  const amp = status.amplifier;
  const sw = status.switch;
  const battery = status.battery;
  return (
    <>
      <p role="status" className="warn">{problem}</p>
      {status.interlock && <p role="status" className="warn">Transmit inhibited: {status.interlock}</p>}
      {status.message && <p role="status" className="muted">{status.message}</p>}
      <div className="card">
        <h2><Icon name="antenna" size={20} />Antennas</h2>
        <p className="hint">
          Saved with this station profile. With antennas listed, transmit is refused unless the chosen one covers the
          band and the radio and switch confirm it. Changing anything here stops transmit.
        </p>
        <form onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}>
          {config.antennas.map((a, i) => (
            <div className="row wrap" key={i}>
              <label className="check"><input type="radio" name="antenna" checked={status.config.selected === i} disabled={!!draft}
                onChange={() => void act({ do: "select_antenna", index: i })} /> In use</label>
              <input aria-label={`Antenna ${i + 1} name`} placeholder="Name" value={a.label}
                onChange={(e) => antenna(i, { label: e.target.value })} />
              <input aria-label={`Antenna ${i + 1} bands`} placeholder="Bands, e.g. 20m 15m (empty = any)"
                value={bands[i] ?? a.bands.join(" ")} onChange={(e) => {
                  setBands({ ...bands, [i]: e.target.value });
                  edit({});
                }} />
              <label>Radio socket{" "}
                <select value={a.radio_port} onChange={(e) => antenna(i, { radio_port: Number(e.target.value) })}>
                  <option value={0}>Not set from here</option><option value={1}>1</option><option value={2}>2</option>
                </select></label>
              <label>Switch position{" "}
                <select value={a.switch_position} onChange={(e) => antenna(i, { switch_position: Number(e.target.value) })}>
                  <option value={0}>Not on the switch</option>
                  {[1, 2, 3, 4, 5, 6, 7, 8].map((n) => <option key={n} value={n}>{n}</option>)}
                </select></label>
              <label className="check" title="For a shared antenna: inhibits transmit while ticked">
                <input type="checkbox" checked={a.in_use_elsewhere} onChange={(e) => antenna(i, { in_use_elsewhere: e.target.checked })} />
                In use by other equipment</label>
              <button type="button" aria-label={`Delete antenna ${i + 1}`} onClick={() => {
                setBands({});
                edit({ antennas: config.antennas.filter((_, at) => at !== i), selected: null });
              }}><Icon name="trash" /></button>
            </div>
          ))}
          <div className="fields">
            <label>Antenna switch (your rigctld)
              <input value={config.switch_address} placeholder="host:port" onChange={(e) => edit({ switch_address: e.target.value })} /></label>
            <label>Amplifier (your ampctld)
              <input value={config.amplifier_address} placeholder="host:port" onChange={(e) => edit({ amplifier_address: e.target.value })} /></label>
            <label>Warn when the computer's battery is at (%), 0 = off
              <input type="number" min={0} max={90} value={config.battery_warn_percent}
                onChange={(e) => edit({ battery_warn_percent: Number(e.target.value) })} /></label>
          </div>
          <div className="actions">
            <button type="button" disabled={config.antennas.length >= 16}
              onClick={() => edit({ antennas: [...config.antennas, BLANK] })}><Icon name="plus" />Add antenna</button>
            <button className="primary" type="submit" disabled={!draft}><Icon name="save" />Save accessories</button>
            {draft && <span className="warn">Unsaved changes</span>}
          </div>
        </form>
      </div>

      <div className="card">
        <h2><Icon name="radio" size={20} />Radio's antenna and tuner</h2>
        <p className="hint">
          Over CAT; these commands have not been tried on a real radio. To tune, press the tuner button on the radio:
          this app does not start a tune, because that transmits.
        </p>
        <p>
          {!status.radio_connected ? "No radio connected." : (<>
            Antenna socket: {status.radio_antennas === 0 ? "not available for this radio" : status.radio_antenna ?? "unavailable"}.
            {" "}Tuner: {!status.radio_has_tuner ? "not available for this radio" : status.tuner_on === null ? "unavailable" : status.tuner_on ? "in line" : "bypassed"}.
          </>)}
        </p>
        {status.radio_has_tuner && (
          <div className="actions">
            <button onClick={() => void act({ do: "set_tuner", on: true })}>Put tuner in line</button>
            <button onClick={() => void act({ do: "set_tuner", on: false })}>Bypass tuner</button>
          </div>
        )}
      </div>

      <div className="card">
        <h2><Icon name="link" size={20} />Antenna switch</h2>
        <p className="hint">Through the antenna commands of a Hamlib rigctld. Not tried against a real daemon.</p>
        <p>{!sw ? "Not connected." : sw.position !== null ? `On position ${sw.position}.` : `Position unavailable: ${sw.error}`}</p>
        <div className="actions">
          {sw ? <button onClick={() => void act({ do: "disconnect_switch" })}><Icon name="unlink" />Disconnect switch</button>
            : <button disabled={!status.config.switch_address} onClick={() => void act({ do: "connect_switch" })}><Icon name="link" />Connect switch</button>}
        </div>
      </div>

      <div className="card">
        <h2><Icon name="antenna" size={20} />Amplifier</h2>
        <p className="hint">
          Through a Hamlib ampctld. Not tried against a real daemon or amplifier. While connected, a fault or a lost
          reading inhibits transmit.
        </p>
        {!amp ? <p>Not connected.</p> : (
          <p>
            State: {amp.power ?? "unavailable"}. SWR: {shown(amp.swr, "")}. Forward: {shown(amp.forward_w, " W")}. Reflected:{" "}
            {shown(amp.reflected_w, " W")}. Fault: {amp.fault === null ? "unavailable" : amp.fault || "none reported"}.
            {amp.error && ` (${amp.error})`}
          </p>
        )}
        <div className="actions">
          {amp ? (<>
            <button onClick={() => void act({ do: "set_amplifier", operate: true })}>Operate</button>
            <button onClick={() => void act({ do: "set_amplifier", operate: false })}>Standby</button>
            <button onClick={() => void act({ do: "disconnect_amplifier" })}><Icon name="unlink" />Disconnect amplifier</button>
          </>) : (
            <button disabled={!status.config.amplifier_address} onClick={() => void act({ do: "connect_amplifier" })}>
              <Icon name="link" />Connect amplifier
            </button>
          )}
        </div>
      </div>

      <div className="card">
        <h2>Battery</h2>
        <p>
          {!battery ? "Unavailable: this computer reports no battery." :
            `${battery.percent === null ? "Charge unavailable" : `${battery.percent} %`}, ${battery.on_battery === null ? "power source unavailable" : battery.on_battery ? "running on battery" : "on external power"}.`}
        </p>
      </div>
    </>
  );
}
