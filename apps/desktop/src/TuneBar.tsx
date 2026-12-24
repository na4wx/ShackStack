import { useState } from "react";
import { message, send } from "./api";
import Icon from "./icons";
import ModePicker from "./ModePicker";
import { BANDS, bandOf } from "./panels";
import { PREF, pref, setPref } from "./prefs";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";

const RADIO_MODES: [string, string][] = [
  ["usb", "USB"], ["lsb", "LSB"], ["cw", "CW"], ["am", "AM"], ["fm", "FM"],
  ["data-usb", "Data USB"], ["data-lsb", "Data LSB"], ["data-fm", "Data FM"],
];
/** What the radio reports, as the choice that sets it. */
const REPORTED: Record<string, string> = {
  USB: "usb", LSB: "lsb", CW: "cw", CWR: "cw", AM: "am", AMN: "am", FM: "fm", FMN: "fm",
  PKTUSB: "data-usb", PKTLSB: "data-lsb", PKTFM: "data-fm", PKT: "data-fm", DIG: "data-usb",
};
/** Where a band button lands when the mode has no usual frequency there. */
const BAND_START: Record<string, number> = {
  "160m": 1_900_000, "80m": 3_800_000, "60m": 5_357_000, "40m": 7_200_000, "30m": 10_125_000, "20m": 14_200_000,
  "17m": 18_130_000, "15m": 21_300_000, "12m": 24_950_000, "10m": 28_400_000, "6m": 50_125_000,
  "2m": 146_520_000, "70cm": 446_000_000,
};
/** Key caps, as printed on a radio. */
const MODE_KEYS: Record<string, string> = { "data-usb": "DATA-U", "data-lsb": "DATA-L", "data-fm": "DATA-FM" };
const STEPS = [10, 100, 500, 1000, 5000, 12500, 25000, 100000];

const format = (hz: number) => `${(hz / 1e6).toFixed(3)} ${String(hz % 1000).padStart(3, "0")}`;
/** The usual repeater offset where this frequency is, in MHz. */
const usualOffset = (hz: number) => (hz >= 420e6 ? 5 : hz >= 144e6 ? 0.6 : hz >= 50e6 ? 1 : 0.1);

interface Props {
  snap: Snapshot | null;
  /** Dial used for logging and test files when no radio is connected. */
  manualHz: number;
  setManualHz: (hz: number) => void;
  chooseMode: (id: string) => void;
  connectRadio: () => void;
}

/** Frequency, band and modes in one place. The radio changes only when a control is used. */
export default function TuneBar({ snap, manualHz, setManualHz, chooseMode, connectRadio }: Props) {
  const [entry, setEntry] = useState<string | null>(null);
  const [step, setStep] = useState(() => Number(pref(PREF.step, "1000")));
  const [problem, setProblem] = useState("");
  const [fmOpen, setFmOpen] = useState(false);
  const [shift, setShift] = useState("simplex");
  const [offset, setOffset] = useState("");
  const [tone, setTone] = useState("off");
  const [hertz, setHertz] = useState(1000);
  const [code, setCode] = useState(23);

  const rig = snap?.rig?.connected ? snap.rig : null;
  const recorded = snap?.source && !snap.source.live ? snap.source : null;
  const active = snap?.modules.find((m) => m.manifest.id === snap.active_module)?.manifest;
  const dial = recorded ? (recorded.dial_hz ?? 0) : rig ? (rig.dial_hz ?? 0) : manualHz;
  const busy = snap?.tx.state === "scheduled" || snap?.tx.state === "transmitting";
  const locked = !!recorded || busy;
  const run = (command: Command) =>
    send(command)
      .then(() => setProblem(""))
      .catch((e) => setProblem(message(e)));
  /** Moves the radio if there is one; otherwise only notes where it is. */
  const tune = (hz: number, mode: string | null = null) => {
    if (rig) void run({ type: "tune_radio", dial_hz: hz, mode });
    else setManualHz(hz);
  };
  const band = dial ? bandOf(dial) : "";
  const inBand = (b: string) => active?.frequencies.find((hz) => bandOf(hz) === b);
  const fm = !!rig?.mode?.includes("FM") || rig?.mode === "PKT" || !!rig?.mode?.startsWith("PKT") && !!active?.radio_mode.includes("fm");
  const offsetMhz = offset === "" ? usualOffset(dial) : Number(offset);
  /** What the connected radio can be given. */
  const can = snap?.repeater ?? null;
  const shifted = can?.shift ? shift : "simplex";
  const ctcss = tone === "encode" || tone === "squelch";
  const dcs = tone.startsWith("dcs");

  return (
    <div className="tuning">
      <div className="field">
        <span className="label">Operating mode</span>
        <ModePicker modules={snap?.modules ?? []} active={snap?.active_module ?? null} disabled={busy} onChoose={chooseMode} />
      </div>
      <div className="frequency">
        <span className="label">{recorded ? "Recorded dial" : rig ? "Radio frequency" : "Frequency (no radio)"}</span>
        <span className="row">
          <button className="step" aria-label="Step down" disabled={locked || !dial} onClick={() => tune(dial - step)}><Icon name="minus" /></button>
          <form onSubmit={(e) => {
            e.preventDefault();
            const hz = Math.round(Number(entry) * 1e6);
            if (hz > 0) tune(hz);
            setEntry(null);
            (document.activeElement as HTMLElement | null)?.blur();
          }}>
            <input className="mono big" aria-label="Frequency in MHz" inputMode="decimal" size={11} disabled={locked}
              title="Click, type a frequency in MHz, press Enter"
              value={entry ?? (dial ? format(dial) : "")} placeholder="—.— — —"
              onFocus={(e) => {
                setEntry(dial ? (dial / 1e6).toFixed(6) : "");
                requestAnimationFrame(() => e.target.select());
              }}
              onBlur={() => setEntry(null)} onChange={(e) => setEntry(e.target.value)} />
          </form>
          <button className="step" aria-label="Step up" disabled={locked || !dial} onClick={() => tune(dial + step)}><Icon name="plus" /></button>
        </span>
      </div>
      <label>
        <span className="label">Step</span>
        <select value={step} onChange={(e) => {
          setStep(+e.target.value);
          setPref(PREF.step, e.target.value);
        }}>
          {STEPS.map((s) => <option key={s} value={s}>{s >= 1000 ? `${s / 1000} kHz` : `${s} Hz`}</option>)}
        </select>
      </label>
      {!!active?.frequencies.length && (
        <label className="presets">
          <span className="label">Frequencies</span>
          <select aria-label="Usual frequencies" value="" disabled={locked}
            onChange={(e) => tune(+e.target.value, active.radio_mode || null)}>
            <option value="">Go to…</option>
            {active.frequencies.map((hz) => (
              <option key={hz} value={hz}>{(hz / 1e6).toFixed(hz % 1000 ? 4 : 3)} ({bandOf(hz)})</option>
            ))}
          </select>
        </label>
      )}
      {fm && rig && !can && <span className="muted">Set repeater shift and tone on the radio.</span>}
      {fm && can && (
        <button className="rpt" aria-expanded={fmOpen} aria-label="Repeater settings" title="Repeater shift and tone"
          onClick={() => setFmOpen(!fmOpen)}>RPT</button>
      )}
      <div className="keys">
        <div className="field">
          <span className="label">Band</span>
          <span className="keyrow" role="group" aria-label="Band">
            {BANDS.map((b) => (
              <button key={b} type="button" className="key" aria-pressed={!!dial && b === band} disabled={locked} title={b}
                onClick={() => {
                  const usual = inBand(b);
                  const start = BAND_START[b];
                  const overFm = start >= 50e6 && active?.capabilities.includes("fm_above_50mhz");
                  tune(usual ?? start, usual ? active?.radio_mode || null : overFm ? "data-fm" : null);
                }}>
                {b === "70cm" ? b : b.slice(0, -1)}
              </button>
            ))}
          </span>
        </div>
        {(rig || recorded?.radio_mode) && (
          <div className="field">
            <span className="label">Radio mode{rig && !REPORTED[rig.mode ?? ""] && rig.mode ? `: ${rig.mode}` : ""}</span>
            {rig ? (
              <span className="keyrow" role="group" aria-label="Radio mode">
                {RADIO_MODES.map(([id, name]) => (
                  <button key={id} type="button" className="key" aria-pressed={REPORTED[rig.mode ?? ""] === id} title={name}
                    disabled={locked} onClick={() => void run({ type: "tune_radio", dial_hz: null, mode: id })}>
                    {MODE_KEYS[id] ?? name}
                  </button>
                ))}
              </span>
            ) : (
              <span className="keyrow">{recorded?.radio_mode}</span>
            )}
          </div>
        )}
      </div>
      {!snap?.rig && !recorded && <button className="connect" onClick={connectRadio}><Icon name="radio" />Connect radio…</button>}
      {snap?.rig && !rig && <span className="warn">Radio: {snap.rig.error}</span>}
      {problem && <span className="warn" role="status" title={problem}>{problem}</span>}
      {fm && fmOpen && can && (
        <div className="repeater" role="dialog" aria-label="Repeater settings">
          {can.shift && (<>
            <label>Shift <select value={shift} onChange={(e) => setShift(e.target.value)}>
              <option value="simplex">Simplex</option>
              <option value="minus">Minus (−)</option>
              <option value="plus">Plus (+)</option>
            </select></label>
            <label title={can.offset_on_radio ? "Enter what the radio's menu is set to; it is used for the band-edge check" : undefined}>
              {can.offset_on_radio ? "Radio's offset MHz" : "Offset MHz"} <input inputMode="decimal" size={5} disabled={shift === "simplex"}
                placeholder={String(usualOffset(dial))} value={offset} onChange={(e) => setOffset(e.target.value)} /></label>
          </>)}
          <label>Tone <select value={tone} onChange={(e) => setTone(e.target.value)}>
            <option value="off">Off</option>
            <option value="encode">Send tone</option>
            <option value="squelch">Send and receive tone</option>
            {can.dcs && <option value="dcs-squelch">DCS, send and receive</option>}
            {can.dcs_encode && <option value="dcs-encode">DCS, send only</option>}
          </select></label>
          {ctcss && (
            <label>CTCSS Hz <select value={hertz} onChange={(e) => setHertz(+e.target.value)}>
              {can.tones.map((t) => <option key={t} value={t}>{(t / 10).toFixed(1)}</option>)}
            </select></label>
          )}
          {dcs && (
            <label>DCS code <select value={code} onChange={(e) => setCode(+e.target.value)}>
              {can.dcs_codes.map((c) => <option key={c} value={c}>{String(c).padStart(3, "0")}</option>)}
            </select></label>
          )}
          <button className="primary" disabled={busy} onClick={() => void run({
            type: "set_repeater", shift: shifted, tone, tone_dhz: hertz, dcs_code: code,
            offset_hz: Math.round(offsetMhz * 1e6) || 0,
          })}>Apply</button>
          <button onClick={() => setFmOpen(false)}>Close</button>
          <span className="muted">These commands have not been checked on a radio: confirm the setting on its display.</span>
        </div>
      )}
    </div>
  );
}
