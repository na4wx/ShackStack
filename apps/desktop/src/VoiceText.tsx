import { useEffect, useRef, useState } from "react";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { Transcription } from "../../../packages/contracts/generated/Transcription";
import { message, send } from "./api";
import Icon from "./icons";

/** Keeps asking while shown, more often while something is happening. */
function useTranscription() {
  const [state, setState] = useState<Transcription | null>(null);
  const [problem, setProblem] = useState("");
  const run = (command: Command) =>
    send(command)
      .then((r) => {
        if (r.type === "transcription") setState(r.data);
        else void send({ type: "transcription" }).then((n) => n.type === "transcription" && setState(n.data));
        setProblem("");
      })
      .catch((e) => setProblem(message(e)));
  useEffect(() => {
    let stopped = false;
    const poll = async () => {
      const r = await send({ type: "transcription" }).catch(() => null);
      if (stopped) return;
      if (r?.type === "transcription") setState(r.data);
      const busy = r?.type === "transcription" && (r.data.download || r.data.working || r.data.enabled);
      setTimeout(poll, busy ? 700 : 3000);
    };
    void poll();
    return () => {
      stopped = true;
    };
  }, []);
  return { state, problem, run };
}

const megabytes = (bytes: number) => `${Math.round(bytes / 1e6)} MB`;

/** The speech model: optional, downloaded only when asked. */
export function VoiceTextSettings() {
  const { state, problem, run } = useTranscription();
  if (!state) return null;
  const { download } = state;
  return (
    <div className="card">
      <h2><Icon name="messages" size={20} />Voice to text</h2>
      <p className="hint">Writes out what is said on FM, AM and SSB, on this computer. It needs a speech model, downloaded once
        from Hugging Face; your audio is never sent anywhere. Expect mistakes, especially with weak signals and callsigns.</p>
      {state.models.map((m) => (
        <div className="row wrap model" key={m.id}>
          <span className="model-name">{m.label}</span>
          <span className="muted">{megabytes(m.bytes)}</span>
          {m.installed ? (<>
            {state.enabled && state.model === m.id ? <span className="pill good">In use</span>
              : <button type="button" onClick={() => void run({ type: "set_transcription", enabled: true, model: m.id })}>Use this</button>}
            <button type="button" className="danger" onClick={() => void run({ type: "delete_speech_model", id: m.id })}><Icon name="trash" />Delete</button>
          </>) : download?.id === m.id ? (<>
            <progress max={download.total} value={download.done} aria-label={`Downloading ${m.label}`} />
            <span className="muted">{download.done >= download.total ? "Checking…" : `${megabytes(download.done)} of ${megabytes(download.total)}`}</span>
            <button type="button" onClick={() => void run({ type: "cancel_speech_download" })}>Cancel</button>
          </>) : (
            <button type="button" disabled={!!download} onClick={() => void run({ type: "download_speech_model", id: m.id })}>
              <Icon name="download" />Download speech model
            </button>
          )}
        </div>
      ))}
      {state.enabled && (
        <div className="actions">
          <button type="button" onClick={() => void run({ type: "set_transcription", enabled: false, model: state.model })}>Turn voice to text off</button>
        </div>
      )}
      {(problem || state.error) && <p className="warn" role="status">{problem || state.error}</p>}
    </div>
  );
}

const SPOKEN: Record<string, string> = {
  alpha: "A", alfa: "A", bravo: "B", charlie: "C", delta: "D", echo: "E", foxtrot: "F", golf: "G", hotel: "H",
  india: "I", juliet: "J", juliett: "J", kilo: "K", lima: "L", mike: "M", november: "N", oscar: "O", papa: "P",
  quebec: "Q", romeo: "R", sierra: "S", tango: "T", uniform: "U", victor: "V", whiskey: "W", whisky: "W",
  xray: "X", yankee: "Y", zulu: "Z",
  zero: "0", one: "1", two: "2", three: "3", four: "4", five: "5", six: "6", seven: "7", eight: "8", nine: "9", niner: "9",
};
const CALLSIGN = /^[A-Z0-9]{1,3}[0-9][A-Z]{1,4}$/;

/** Callsigns written out, or spelled in phonetics, in a transcript line. Suggestions only. */
export function callsigns(text: string): string[] {
  const found = new Set<string>();
  let spelled = "";
  const finish = () => {
    if (CALLSIGN.test(spelled)) found.add(spelled);
    spelled = "";
  };
  for (const raw of text.toLowerCase().replace(/x-ray/g, "xray").split(/[\s,.;:!?-]+/)) {
    const plain = raw.toUpperCase();
    const letter = SPOKEN[raw] ?? (/^[a-z0-9]$/.test(raw) ? plain : undefined);
    if (letter !== undefined) spelled += letter;
    else {
      finish();
      if (CALLSIGN.test(plain)) found.add(plain);
    }
  }
  finish();
  return [...found];
}

/** What the recognizer heard, under the voice mode's meters. */
export default function TranscriptView({ onCall }: { onCall: (call: string) => void }) {
  const { state } = useTranscription();
  const box = useRef<HTMLDivElement>(null);
  const lines = state?.lines ?? [];
  const last = lines.at(-1)?.seq;
  useEffect(() => {
    if (box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [last]);
  if (!state) return null;
  if (!state.enabled) {
    return <p className="muted">Voice to text is off. A speech model can be downloaded under Settings &gt; Audio.</p>;
  }
  return (
    <div className="voicetext" ref={box} role="log" aria-label="Voice transcript">
      <p className="muted">Machine transcript; check it against what you hear.{state.working && " Listening…"}</p>
      {lines.map((l) => (
        <p key={l.seq}>
          <span className="muted mono">{l.time}</span> {l.text}
          {callsigns(l.text).map((c) => (
            <button key={c} type="button" className="answer" title="Put this callsign in the log form" onClick={() => onCall(c)}>{c}</button>
          ))}
        </p>
      ))}
      {lines.length === 0 && <p className="muted">Nothing heard yet.</p>}
      {state.error && <p className="warn">{state.error}</p>}
    </div>
  );
}
