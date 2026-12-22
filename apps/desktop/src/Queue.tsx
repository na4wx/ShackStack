import type { Command } from "../../../packages/contracts/generated/Command";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";
import Icon from "./icons";

/** The stations waiting to be worked, in the modes with a guided exchange. */
export default function Queue({ snap, audioHz, ready, run }: {
  snap: Snapshot;
  audioHz: number;
  /** Pressing call would transmit. */
  ready: boolean;
  run: (command: Command) => void;
}) {
  const { callers, queue_auto, exchange, generation } = snap;
  const working = exchange && !exchange.complete && !exchange.gave_up ? exchange.partner : null;
  return (
    <section className={callers.length || queue_auto ? "queue" : "queue empty"} aria-label="Calling queue">
      <div className="row">
        <strong>Queue</strong>
        <span className="muted">
          {working ? `Working ${working}` : exchange && !exchange.gave_up && !exchange.complete ? "Calling CQ" : ""}
          {!working && callers.length === 0 && " Stations that call you appear here. Add others with + on a decode."}
        </span>
        <label className="check" title="When a contact ends, call the next station. STOP TX switches this off.">
          <input type="checkbox" role="switch" checked={queue_auto} disabled={!ready && !queue_auto}
            onChange={(e) => run({ type: "set_queue_auto", on: e.target.checked, audio_hz: audioHz })} />
          Work the queue automatically
        </label>
        {callers.length > 0 && <button type="button" onClick={() => run({ type: "remove_caller", call: null })}>Clear</button>}
      </div>
      {callers.length > 0 && (
        <ol>
          {callers.map((c) => (
            <li key={c.call}>
              <strong className="mono">{c.call}</strong>
              <span className="mono muted">{c.grid ?? "—"}</span>
              <span className="mono muted" title="Estimated SNR">{c.snr_db === null ? "—" : `${Math.round(c.snr_db)} dB`}</span>
              <span className="mono muted said" title={c.message}>{c.message}</span>
              <button type="button" className="answer" disabled={!ready} title={ready ? `Call ${c.call} now` : "Connect the radio first"}
                onClick={() => run({ type: "work_caller", call: c.call, audio_hz: audioHz, generation })}>Work</button>
              <button type="button" aria-label={`Remove ${c.call} from the queue`}
                onClick={() => run({ type: "remove_caller", call: c.call })}><Icon name="close" /></button>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}
