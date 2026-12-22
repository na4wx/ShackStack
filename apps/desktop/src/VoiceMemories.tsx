import { useEffect, useRef, useState } from "react";
import { message, send } from "./api";
import Icon from "./icons";
import type { Command } from "../../../packages/contracts/generated/Command";

interface Props {
  /** Pressing a memory will transmit. */
  ready: boolean;
  mic: string;
  generation: number;
}

/** Recorded messages, each sent with one press or F1 to F9, as on a radio. */
export default function VoiceMemories({ ready, mic, generation }: Props) {
  const [clips, setClips] = useState<string[]>([]);
  const [recording, setRecording] = useState(false);
  const [editing, setEditing] = useState(false);
  const [repeating, setRepeating] = useState(false);
  const [pause, setPause] = useState(5);
  const [path, setPath] = useState("");
  const [problem, setProblem] = useState("");
  const recordingRef = useRef(false);
  recordingRef.current = recording;

  const run = (command: Command) =>
    send(command)
      .then((r) => {
        if (r.type === "clips") setClips(r.data);
        setProblem("");
        return true;
      })
      .catch((e) => {
        setProblem(message(e));
        return false;
      });
  useEffect(() => {
    void run({ type: "list_clips" });
    // Leaving the screen closes the microphone and keeps what was said.
    return () => {
      if (recordingRef.current) void send({ type: "record_memory", mic_id: null }).catch(() => {});
    };
  }, []);

  const play = (name: string) =>
    void run(repeating
      ? { type: "set_repeat", repeat: { message: name, audio_hz: 1500, pause_s: pause }, generation }
      : { type: "transmit_message", text: name, audio_hz: 1500, parity: 0, generation });
  useEffect(() => {
    const press = (e: KeyboardEvent) => {
      const n = /^F([1-9])$/.exec(e.key);
      const name = n && clips[+n[1] - 1];
      if (!name || e.repeat || !ready || recording) return;
      e.preventDefault();
      play(name);
    };
    window.addEventListener("keydown", press);
    return () => window.removeEventListener("keydown", press);
  });
  const record = () => {
    void run({ type: "record_memory", mic_id: recording ? null : mic }).then((ok) => setRecording(!recording && ok));
  };

  return (
    <div className="memories" aria-label="Voice memories">
      <div className="row">
        {clips.map((name, i) => (
          <span key={name} className="memory">
            <button type="button" disabled={!ready || recording} onClick={() => play(name)}
              title={ready ? `Transmit ${name}${i < 9 ? ` (F${i + 1})` : ""}` : "Connect the radio first"}>
              <Icon name="play" />{i < 9 && <span className="muted">F{i + 1}</span>} {name}
            </button>
            {editing && (
              <button type="button" className="danger" aria-label={`Delete ${name}`}
                onClick={() => void run({ type: "delete_clip", name })}><Icon name="trash" /></button>
            )}
          </span>
        ))}
        {clips.length === 0 && <span className="muted">No voice memories yet.</span>}
      </div>
      <div className="row">
        {mic && (
          <button type="button" aria-pressed={recording} onClick={record}>
            <Icon name={recording ? "stop" : "mic"} />{recording ? "Stop and keep" : "Record a memory"}
          </button>
        )}
        <label className="check" title="The next memory you play is sent again and again until you stop it">
          <input type="checkbox" checked={repeating} onChange={(e) => setRepeating(e.target.checked)} /> Repeat every
        </label>
        <input type="number" aria-label="Seconds between repeats" min={5} max={14400} value={pause} onChange={(e) => setPause(+e.target.value)} />
        <span className="muted">s</span>
        {recording && <span className="warn" role="status">Recording, up to 60 seconds. Nothing is transmitted.</span>}
        <input aria-label="Voice message WAV path" placeholder="or path to a WAV file" value={path} onChange={(e) => setPath(e.target.value)} />
        <button type="button" disabled={!path.trim()} onClick={() => void run({ type: "import_clip", path }).then((ok) => ok && setPath(""))}>
          <Icon name="plus" />Add
        </button>
        {clips.length > 0 && <button type="button" aria-pressed={editing} onClick={() => setEditing(!editing)}>Edit</button>}
        {problem && <span className="warn" role="status">{problem}</span>}
      </div>
    </div>
  );
}
