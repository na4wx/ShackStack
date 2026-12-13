import { useEffect, useState } from "react";
import { desktop, message } from "./api";
import { ordered, typing } from "./controls";
import Icon from "./icons";
import { PREF, pref, setPref } from "./prefs";

const KEYS: Record<string, "dit" | "dah"> = { BracketLeft: "dit", BracketRight: "dah" };

interface Props {
  armed: boolean;
  wpm: number;
  toneHz: number;
  generation: number;
}

/** CW by hand from the keyboard: `[` and `]` are the paddles, or either is the key. */
export default function HandKey({ armed, wpm, toneHz, generation }: Props) {
  const [on, setOn] = useState(false);
  const [type, setType] = useState(() => pref(PREF.keyType, "iambic-b"));
  const [problem, setProblem] = useState("");
  const live = on && armed;
  useEffect(() => {
    if (!live) return;
    const down = { dit: false, dah: false };
    const report = () =>
      void ordered({ type: "hand_key", ...down, key: type, wpm, tone_hz: toneHz, generation })
        .then(() => setProblem(""))
        .catch((e) => setProblem(message(e)));
    const change = (e: KeyboardEvent, closed: boolean) => {
      const contact = KEYS[e.code];
      if (!contact || (closed && (typing(e.target) || e.ctrlKey || e.metaKey || e.altKey))) return;
      e.preventDefault();
      if (down[contact] === closed) return;
      down[contact] = closed;
      report();
    };
    const press = (e: KeyboardEvent) => change(e, true);
    const lift = (e: KeyboardEvent) => change(e, false);
    const release = () => {
      if (!down.dit && !down.dah) return;
      down.dit = down.dah = false;
      report();
    };
    // The station releases a held contact if these stop arriving.
    const beat = setInterval(() => (down.dit || down.dah) && report(), 250);
    window.addEventListener("keydown", press);
    window.addEventListener("keyup", lift);
    window.addEventListener("blur", release);
    return () => {
      clearInterval(beat);
      window.removeEventListener("keydown", press);
      window.removeEventListener("keyup", lift);
      window.removeEventListener("blur", release);
      release();
    };
  }, [live, type, wpm, toneHz, generation]);

  return (
    <div className="row">
      <button type="button" aria-pressed={on} onClick={(e) => {
        setOn(!on);
        setProblem("");
        e.currentTarget.blur();
      }}><Icon name="antenna" />Hand key {on ? "on" : "off"}</button>
      {on && (<>
        <label>Key <select value={type} onChange={(e) => {
          setType(e.target.value);
          setPref(PREF.keyType, e.target.value);
          e.target.blur();
        }}>
          <option value="straight">Straight</option>
          <option value="iambic-a">Paddles, iambic A</option>
          <option value="iambic-b">Paddles, iambic B</option>
        </select></label>
        <span className="muted">
          {armed ? (type === "straight" ? "Hold [ or ] to key." : "[ is dit, ] is dah.") : "Connect the radio first."}{" "}
          {desktop ? "Sidetone plays on the headset chosen in Settings, if one is." : "No sidetone in a browser: use the radio's monitor."}
        </span>
      </>)}
      {problem && <span className="warn" role="status">{problem}</span>}
    </div>
  );
}
