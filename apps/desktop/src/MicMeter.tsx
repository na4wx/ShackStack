import { useEffect, useState } from "react";
import { hereMicLevel, type MicReading } from "./here";

const SEGMENTS = 24;
/** Below this, after a second of talking, the microphone is not really picking anything up. */
const SILENT_DB = -55;
const db = (peak: number) => 20 * Math.log10(Math.max(peak, 1e-6));
/** -60 dB to full scale, along the bar. */
const along = (peak: number) => Math.max(0, Math.min(1, (db(peak) + 60) / 60));

/** What to say about a talk, and whether something is wrong. */
export function verdict(r: MicReading | null, talking: boolean, heldMs: number): [string, boolean] {
  if (!r) return talking && heldMs > 1500 ? ["The microphone did not start", true] : ["Microphone level", false];
  const last = talking ? "" : "Last talk: ";
  if (r.problem) return [`${last}${r.problem}`, true];
  if (!talking || heldMs > 1000) {
    if (!r.captured) return [`${last}no audio from the microphone`, true];
    if (db(r.best) < SILENT_DB) return [`${last}the microphone is silent`, true];
  }
  const peak = `peak ${Math.round(db(r.best))} dB`;
  if (r.reached > 0) return [`${last}${talking ? "Station is receiving" : "the station received it"} · ${peak}`, false];
  if (!talking || heldMs > 1500) return [`${last}the station is not taking the audio`, true];
  return [`Connecting · ${peak}`, false];
}

/** The level of this computer's microphone while talking, and whether it reaches the station. */
export default function MicMeter({ holding }: { holding: boolean }) {
  const [state, setState] = useState<{ reading: MicReading | null; talking: boolean; held: number }>(
    { reading: null, talking: false, held: 0 });
  useEffect(() => {
    if (!holding) return;
    const start = Date.now();
    let reading: MicReading | null = null;
    let over = false;
    const poll = async () => {
      const held = Date.now() - start;
      const next = await hereMicLevel().catch(() => null);
      // Until this talk's microphone opens, the reading is still the one before it.
      if (next && next.ms <= held + 300) reading = next;
      if (!over) setState({ reading, talking: true, held });
    };
    setState({ reading: null, talking: true, held: 0 });
    const id = setInterval(() => void poll(), 100);
    return () => {
      over = true;
      clearInterval(id);
      setState({ reading, talking: false, held: Date.now() - start });
    };
  }, [holding]);

  const { reading, talking, held } = state;
  const [said, bad] = verdict(reading, talking, held);
  const lit = talking && reading ? Math.round(along(reading.now) * SEGMENTS) : 0;
  return (
    <div className={bad ? "mic-level bad" : "mic-level"} title="This computer's microphone, on its way to the station">
      <span className="lcd-segments" role="meter" aria-label="Microphone level"
        aria-valuetext={talking && reading ? `${Math.round(db(reading.now))} dB` : "idle"}>
        {Array.from({ length: SEGMENTS }, (_, i) => (
          <i key={i} className={`${i < lit ? "on" : ""} ${i >= SEGMENTS - 2 ? "red" : ""}`} />
        ))}
      </span>
      <span role="status">{said}</span>
    </div>
  );
}
