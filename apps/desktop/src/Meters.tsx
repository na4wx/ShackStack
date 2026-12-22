import { useEffect, useState } from "react";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";

/** The mode whose remembered power was last applied, kept when the screen is left and reopened. */
let applied = "";

/** The radio's own 0-255 reading; no units, as the radio gives no conversion. */
function Bar({ label, value, title }: { label: string; value: number | null; title: string }) {
  return (
    <span className="meter" title={value === null ? `${title}: unavailable` : `${title}: ${value} of 255`}>
      <span>{label}</span>
      {value === null ? <span className="muted">—</span> : <meter min={0} max={255} value={value} aria-label={title} />}
    </span>
  );
}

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
  if (!meters && power === null) return null;
  const set = () => {
    if (dragged === null) return;
    run({ type: "set_power", watts: dragged });
    if (remember) localStorage.setItem(key, String(dragged));
    // The radio's answer is what is shown.
    setDragged(null);
  };
  const sending = snap.tx.state === "scheduled" || snap.tx.state === "transmitting";
  return (
    <div className="meters" aria-label="Radio meters">
      {meters && (meters.transmitting ? (
        <>
          <Bar label="Po" value={meters.power} title="Power out" />
          <Bar label="ALC" value={meters.alc} title="ALC. For digital modes keep it low, by lowering the audio level" />
          <Bar label="SWR" value={meters.swr} title="SWR. A higher bar is a worse match" />
        </>
      ) : <Bar label="S" value={meters.signal} title="Signal strength" />)}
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
