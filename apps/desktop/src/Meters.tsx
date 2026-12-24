import { useEffect, useState } from "react";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";
import { powerWatts, signalDb, signalPosition, sUnits } from "./calibration";

/** The mode whose remembered power was last applied, kept when the screen is left and reopened. */
let applied = "";

const SEGMENTS = 32;

/** A row of the display: a segmented bar with its scale. Unlit when there is nothing to show. */
function Bar({ label, level, red = 1, scale, readout, title }: {
  label: string;
  /** 0 to 1 along the bar; `null` when unknown or not being measured. */
  level: number | null;
  /** Where the segments turn red. */
  red?: number;
  scale: [number, string][];
  readout: string;
  title: string;
}) {
  const lit = level === null ? 0 : Math.round(Math.max(0, Math.min(1, level)) * SEGMENTS);
  return (
    <div className={level === null ? "lcd-row idle" : "lcd-row"} title={title}>
      <span className="lcd-label">{label}</span>
      <span className="lcd-gauge" role="meter" aria-label={title} aria-valuetext={level === null ? "unavailable" : readout}>
        <span className="lcd-scale" aria-hidden="true">
          {scale.map(([at, text]) => <span key={text} style={{ left: `${at * 100}%` }}>{text}</span>)}
        </span>
        <span className="lcd-segments" aria-hidden="true">
          {Array.from({ length: SEGMENTS }, (_, i) => (
            <i key={i} className={`${i < lit ? "on" : ""} ${i / SEGMENTS >= red ? "red" : ""}`} />
          ))}
        </span>
      </span>
      <span className="lcd-readout mono">{readout}</span>
    </div>
  );
}

const S_SCALE: [number, string][] = [
  [signalPosition(-48), "1"], [signalPosition(-36), "3"], [signalPosition(-24), "5"], [signalPosition(-12), "7"],
  [signalPosition(0), "9"], [signalPosition(20), "+20"], [signalPosition(40), "+40"], [signalPosition(60), "+60"],
];
const PO_SCALE: [number, string][] = [[0.05, "5"], [0.25, "25"], [0.5, "50"], [0.75, "75"], [1, "100"]];

/** Signal or transmit meters, and the power setting, of a radio that reports them. */
export default function Meters({ snap, run }: { snap: Snapshot; run: (command: Command) => void }) {
  const rig = snap.rig;
  const meters = rig?.connected ? rig.meters : null;
  const power = rig?.connected ? rig.power_w : null;
  const mode = snap.modules.find((m) => m.manifest.id === snap.active_module)?.manifest;
  // Remembered per mode on this computer, only when the operator asks for it.
  const key = `power.${mode?.id}`;
  const [remember, setRemember] = useState(false);
  const [dragged, setDragged] = useState<number | null>(null);
  const known = power !== null;
  useEffect(() => {
    const saved = Number(localStorage.getItem(key));
    setRemember(!!saved);
    setDragged(null);
    if (!known) applied = "";
    else if (applied !== key) {
      applied = key;
      if (saved && saved !== power) run({ type: "set_power", watts: saved });
    }
    // Only when the mode or the radio changes, so turning the radio's own knob is left alone.
  }, [key, known]);
  const set = () => {
    if (dragged === null) return;
    run({ type: "set_power", watts: dragged });
    if (remember) localStorage.setItem(key, String(dragged));
    // The radio's answer is what is shown.
    setDragged(null);
  };
  const sending = snap.tx.state === "scheduled" || snap.tx.state === "transmitting";
  const receiving = meters && !meters.transmitting ? meters : null;
  const sendingNow = meters?.transmitting ? meters : null;
  const db = receiving?.signal == null ? null : signalDb(receiving.signal);
  const watts = sendingNow?.power == null ? null : powerWatts(sendingNow.power);
  const raw = (value: number | null | undefined) => (value == null ? null : value / 255);
  const note = !rig?.connected ? "No radio connected" : !meters ? "This radio or station reports no meters" : "";
  // Nothing to show, so the room goes to what is received.
  if (!rig) return null;
  return (
    <div className={sendingNow ? "meters sending" : "meters"} aria-label="Radio meters">
      <Bar label="S" level={db === null ? null : signalPosition(db)} red={0.6} scale={S_SCALE}
        readout={db === null ? "—" : sUnits(db)} title="Signal strength (approximate)" />
      <Bar label="PO" level={watts === null ? null : watts / 100} scale={PO_SCALE}
        readout={watts === null ? "—" : `${Math.round(watts)} W`} title="Power out (approximate)" />
      <Bar label="ALC" level={raw(sendingNow?.alc)} scale={[]} readout=""
        title="ALC, unscaled. For digital modes keep it low by lowering the audio level" />
      <Bar label="SWR" level={raw(sendingNow?.swr)} scale={[]} readout=""
        title="SWR, unscaled. A longer bar is a worse match" />
      {note && <span className="lcd-note">{note}</span>}
      {power !== null && (
        <>
          <label className="power">Power
            <input type="range" min={5} max={100} step={1} value={dragged ?? power} disabled={sending}
              onChange={(e) => setDragged(+e.target.value)} onPointerUp={set} onKeyUp={set} onBlur={set} />
            <span className="mono">{dragged ?? power} W</span>
          </label>
          <label className="check" title="Set this power whenever you choose this mode">
            <input type="checkbox" checked={remember} onChange={(e) => {
              setRemember(e.target.checked);
              if (e.target.checked) localStorage.setItem(key, String(power));
              else localStorage.removeItem(key);
            }} /> Keep for {mode?.name}
          </label>
        </>
      )}
    </div>
  );
}
