import { useEffect, useState } from "react";
import { message, send } from "./api";
import { bindingsChanged, midiSettingChanged, midiSupported, onMidiMoved, setLearning } from "./controls";
import Icon from "./icons";
import { PREF, pref, setPref } from "./prefs";
import type { MidiBinding } from "../../../packages/contracts/generated/MidiBinding";

const ACTIONS: [string, string][] = [
  ["stop_tx", "STOP TX"], ["talk", "Hold to talk (voice)"], ["tune", "Tune (relative knob)"],
  ["volume", "Headset volume"], ["mute", "Mute headset"], ["waterfall", "Waterfall level"],
  ["next_mode", "Next mode"], ["previous_mode", "Previous mode"],
  ...[1, 2, 3, 4, 5].map((n): [string, string] => [`macro_${n}`, `Macro ${n} (fills the message, does not send)`]),
];
const SHORTCUTS: [string, string][] = [
  ["Ctrl/Cmd + . or F14", "STOP TX"],
  ["Space (hold)", "Talk, in a voice mode, when no control has the focus"],
  ["F13 (hold)", "Talk, in a voice mode; what a USB footswitch sends"],
  ["Alt + Up / Down", "Previous or next mode"],
  ["F1 to F9", "Fill the message from a macro (does not send)"],
  ["[ and ]", "Hand key, when switched on in CW"],
];

export default function ControlsSettings() {
  const [on, setOn] = useState(pref(PREF.midi) === "on");
  const [bindings, setBindings] = useState<MidiBinding[]>([]);
  const [learn, setLearn] = useState("");
  const [status, setStatus] = useState("");
  const fail = (e: unknown) => setStatus(message(e));
  useEffect(() => {
    void send({ type: "get_midi_bindings" }).then((r) => r.type === "midi_bindings" && setBindings(r.data)).catch(fail);
  }, []);
  const save = (next: MidiBinding[]) =>
    void send({ type: "save_midi_bindings", bindings: next })
      .then((r) => {
        if (r.type !== "midi_bindings") return;
        setBindings(r.data);
        setStatus("");
        bindingsChanged();
      })
      .catch(fail);
  useEffect(() => {
    if (!learn) return;
    setLearning(true);
    const off = onMidiMoved((control) => {
      save([...bindings.filter((b) => b.control !== control && b.action !== learn), { control, action: learn }]);
      setLearn("");
    });
    return () => {
      setLearning(false);
      off();
    };
  }, [learn, bindings]);

  return (<>
    <div className="card">
      <h2><Icon name="link" size={20} />Keyboard</h2>
      <ul className="modes">
        {SHORTCUTS.map(([keys, does]) => <li key={keys}><strong className="mono">{keys}</strong><span className="muted">{does}</span></li>)}
      </ul>
    </div>
    <div className="card">
      <h2><Icon name="link" size={20} />MIDI controller</h2>
      {!midiSupported() ? (
        <p className="hint">This window has no MIDI support. The macOS app, Chrome and Edge do.</p>
      ) : (<>
        <p className="hint">A controller can talk and STOP; it cannot change what is allowed to transmit.</p>
        <div className="switches">
          <label>Use MIDI controllers<input type="checkbox" checked={on} onChange={(e) => {
            setOn(e.target.checked);
            setPref(PREF.midi, e.target.checked ? "on" : "off");
            setLearn("");
            midiSettingChanged();
          }} /></label>
        </div>
        {on && (
          <ul className="modes">
            {ACTIONS.map(([action, name]) => {
              const bound = bindings.find((b) => b.action === action);
              return (
                <li key={action}>
                  <strong>{name}</strong>
                  <span className="muted mono">{learn === action ? "Move or press the control…" : bound?.control ?? "not set"}</span>
                  <button onClick={() => setLearn(learn === action ? "" : action)}>{learn === action ? "Cancel" : "Learn"}</button>
                  {bound && <button onClick={() => save(bindings.filter((b) => b.action !== action))}><Icon name="trash" />Clear</button>}
                </li>
              );
            })}
          </ul>
        )}
      </>)}
      {status && <p className="warn" role="status">{status}</p>}
    </div>
  </>);
}
