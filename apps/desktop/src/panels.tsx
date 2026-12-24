import NetPanel from "./NetPanel";
import { useCallback, useEffect, useRef, useState } from "react";
import type { NetMessage } from "../../../packages/contracts/generated/NetMessage";
import type { NewContact } from "../../../packages/contracts/generated/NewContact";
import type { OutputEvent } from "../../../packages/contracts/generated/OutputEvent";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";
import { message, send } from "./api";
import Icon from "./icons";
import Pictures from "./Picture";
import { CALL, GRID } from "./calls";
import { useLookups } from "./lookups";
import { LOG_CHANGED } from "./StationPanel";
import TranscriptView from "./VoiceText";

export const BANDS = ["160m", "80m", "60m", "40m", "30m", "20m", "17m", "15m", "12m", "10m", "6m", "2m", "70cm"];
const EDGES = [2e6, 4e6, 5.45e6, 7.3e6, 10.15e6, 14.35e6, 18.168e6, 21.45e6, 24.99e6, 29.7e6, 54e6, 148e6, 450e6];
export const bandOf = (hz: number) => BANDS[EDGES.findIndex((e) => hz <= e)] ?? "20m";

/** Where to go when a mode is chosen: its usual frequency on the band you are on, else its nearest one.
 * `null` when the mode has none. */
export function usualDial(dials: number[], from: number): number | null {
  if (!dials.length) return null;
  if (dials.includes(from)) return from;
  const here = from ? dials.find((hz) => bandOf(hz) === bandOf(from)) : undefined;
  if (here) return here;
  const at = from || 14_074_000;
  const distance = (hz: number) => Math.abs(Math.log(hz / at));
  return dials.reduce((best, hz) => (distance(hz) < distance(best) ? hz : best));
}
const MODES = [
  "CW", "USB", "LSB", "AM", "FM", "FT8", "FT4", "JS8", "RTTY", "PSK31", "PSK63", "PSK125", "PSK250", "PSK500", "QPSK31", "QPSK63", "QPSK125", "QPSK250", "QPSK500", "PSK", "PKT", "MFSK4", "MFSK8", "MFSK11", "MFSK16", "MFSK22", "MFSK31", "MFSK32", "MFSK64", "MFSK128", "MFSK64L", "MFSK128L", "OLIVIA", "CONTESTIA", "DOMINOEX", "THOR", "MT63", "THROB", "JT65", "JT9", "Q65", "FST4", "FST4W", "MSK144", "WSPR", "ADRL",
];
/** Modes in which a report is readability and strength, without a tone. */
const VOICE = ["USB", "LSB", "AM", "FM"];
/** The log's name for what an operating mode sends. */
const LOG_MODE: Record<string, string> = {
  cw: "CW", ft8: "FT8", ft4: "FT4", psk31: "PSK31", psk63: "PSK63", psk125: "PSK125", psk250: "PSK250", psk500: "PSK500",
  rtty45: "RTTY", rtty50: "RTTY", rtty75: "RTTY", packet1200: "PKT",
  usb: "USB", lsb: "LSB", am: "AM", fm: "FM", adrl: "ADRL",
};
/** Mode families logged under one name; module ids look like "olivia-8-500". */
const LOG_FAMILY: [string, string][] = [
  ["olivia", "OLIVIA"], ["contestia", "CONTESTIA"], ["dominoex", "DOMINOEX"], ["thor", "THOR"],
  ["mt63", "MT63"], ["throb", "THROB"], ["jt65", "JT65"], ["q65", "Q65"], ["fst4w", "FST4W"], ["fst4", "FST4"],
  ["jt9", "JT9"], ["msk144", "MSK144"], ["wspr", "WSPR"],
];
function logMode(id: string): string | undefined {
  if (LOG_MODE[id]) return LOG_MODE[id];
  if (id.startsWith("mfsk") || id.startsWith("qpsk")) return id.toUpperCase();
  // 8PSK, PSK-R and the multi-carrier sets have no names of their own in ADIF.
  if (id.startsWith("8psk") || id.startsWith("psk")) return "PSK";
  return LOG_FAMILY.find(([prefix]) => id.startsWith(prefix))?.[1];
}

/** A text value persisted by the station, so it survives restarts and mode changes. */
export function useDraft(key: string): [string, (v: string) => void] {
  const [state, setState] = useState({ key, value: "" });
  const touched = useRef(false);
  useEffect(() => {
    touched.current = false;
    setState({ key, value: "" });
    void send({ type: "load_draft", key }).then((r) => {
      if (!touched.current && r.type === "draft") setState({ key, value: r.data ?? "" });
    });
  }, [key]);
  const set = useCallback(
    (value: string) => {
      touched.current = true;
      setState({ key, value });
      void send({ type: "save_draft", key, value });
    },
    [key],
  );
  return [state.key === key ? state.value : "", set];
}

const SHOW = ["All", "CQ", "For me", "Not worked"] as const;

function Decodes({ practice, events, toneHz, onSelect, onAnswer, onQueue, onPick, worked, myCall }: {
  practice: boolean;
  events: OutputEvent[];
  toneHz: number;
  onSelect: (hz: number) => void;
  onAnswer?: (call: string) => void;
  onQueue?: (call: string) => void;
  onPick: (call: string, grid: string) => void;
  /** Callsigns already in the log. */
  worked: Set<string>;
  myCall: string;
}) {
  const [show, setShow] = useState<(typeof SHOW)[number]>("All");
  const sender = (r: { caller: string | null; message: string }) => r.caller ?? r.message.split(/\s+/)[1]?.match(CALL)?.[1] ?? null;
  const mine = (message: string) => !!myCall && message.split(/\s+/).includes(myCall);
  const all = events.flatMap((e) => (e.output.kind === "decode" ? [{ seq: e.seq, ...e.output }] : []));
  const rows = all.filter((r) => show === "All" || (show === "CQ" ? r.caller !== null
    : show === "For me" ? mine(r.message) : !worked.has(sender(r) ?? "")));
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [rows.length, show]);
  const info = useLookups(all.flatMap((r) => sender(r) ?? []), practice);
  return (
    <>
      <div className="row filters" role="group" aria-label="Show decodes">
        {SHOW.map((f) => (
          <button key={f} type="button" aria-pressed={show === f} onClick={() => setShow(f)}>{f}</button>
        ))}
        <span className="muted">{rows.length === all.length ? `${all.length} decodes` : `${rows.length} of ${all.length}`}</span>
      </div>
      <div className="decodes mono" ref={box}>
        <table>
          <thead>
            <tr>
              <th>UTC</th>
              <th title="Estimated SNR in 2500 Hz. Typically within 3 dB of WSJT-X.">SNR est</th>
              <th>DT</th>
              <th>Hz</th>
              <th>Message</th>
              <th>Country</th>
              <th title="From your grid to the middle of the country">km</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r) => {
              const call = sender(r);
              const done = !!call && worked.has(call);
              const where = call ? info(call) : null;
              return (
                <tr key={r.seq} aria-selected={Math.abs(r.freq_hz - toneHz) < 1}
                  className={mine(r.message) ? "mine" : done ? "worked" : r.caller ? "cq" : ""}>
                  <td>{r.utc ?? "—"}</td>
                  <td>{r.snr_db === null ? "—" : Math.round(r.snr_db)}</td>
                  <td>{r.dt_s.toFixed(1)}</td>
                  <td>{Math.round(r.freq_hz)}</td>
                  <td>
                    <button title="Mark this frequency and put the station in the log form. Does not transmit."
                      onClick={() => {
                        onSelect(r.freq_hz);
                        if (call) onPick(call, r.message.match(GRID)?.[1] ?? "");
                      }}>{r.message}</button>
                    {done && <span className="muted" title="Worked before">✓</span>}
                    {onAnswer && call && (r.caller || mine(r.message)) && (
                      <button className="answer" onClick={() => onAnswer(call)}>Answer</button>
                    )}
                    {onQueue && call && (r.caller || mine(r.message)) && (
                      <button className="answer" title={`Add ${call} to the queue`} aria-label={`Add ${call} to the queue`}
                        onClick={() => onQueue(call)}>+</button>
                    )}
                  </td>
                  <td className="place">{where?.entity ?? ""}</td>
                  <td>{where?.distance_km == null ? "" : Math.round(where.distance_km)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
        {all.length === 0 && <p className="muted">Decodes appear when a time slot ends.</p>}
      </div>
    </>
  );
}

export function ModulePanel({ chat, practice, snap, events, onSelect, onAnswer, onQueue, onCall, onPick, worked, radioReady }: {
  chat: { messages: NetMessage[]; to: string; setTo: (call: string) => void };
  radioReady: boolean;
  practice: boolean;
  snap: Snapshot;
  events: OutputEvent[];
  onSelect: (hz: number) => void;
  onAnswer?: (call: string) => void;
  onQueue?: (call: string) => void;
  /** A callsign in the received text was clicked. */
  onCall: (call: string) => void;
  onPick: (call: string, grid: string) => void;
  worked: Set<string>;
}) {
  const module = snap.modules.find((m) => m.manifest.id === snap.active_module);
  const [notes, setNotes] = useDraft(`notes.${snap.active_module ?? "none"}`);
  const log = useRef<HTMLDivElement>(null);
  const text = events.map((e) => (e.output.kind === "text" ? e.output.text : "")).join("");
  useEffect(() => {
    if (log.current) log.current.scrollTop = log.current.scrollHeight;
  }, [text]);

  if (!module) return <section className="panel empty">No module running. Receive and spectrum continue.</section>;
  return (
    <section className="panel" aria-label={module.manifest.name}>
      {module.manifest.view === "net" ? (
        <NetPanel snap={snap} ready={radioReady} {...chat} />
      ) : module.manifest.view === "decodes" ? (
        <Decodes practice={practice} events={events} toneHz={snap.analysis_hz} onSelect={onSelect} onAnswer={onAnswer}
          onQueue={onQueue} onPick={onPick} worked={worked} myCall={snap.profile.callsign} />
      ) : module.manifest.view === "picture" ? (
        <Pictures events={events} session={snap.generation}
          empty={`${module.manifest.name}: no picture received yet. ${module.manifest.description}`} />
      ) : module.manifest.view === "transcript" ? (<>
        <div className="transcript mono" role="log" ref={log}>
          {text
            ? text.split(CALL).map((part, i) => (i % 2 ? (
              <button key={i} className="call" title="Use this callsign" onClick={() => onCall(part)}>{part}</button>
            ) : part))
            : <span className="muted">{module.manifest.name}: nothing received at {Math.round(snap.analysis_hz)} Hz yet. {module.manifest.description}</span>}
        </div>
        {/* MFSK, THOR and FSQ can also carry pictures and a second line of text. */}
        {events.some((e) => e.output.kind === "image_row") && <Pictures events={events} session={snap.generation} empty="" />}
        {snap.measurements.map((f) => <p key={f.label} className="muted mono">{f.label}: {f.value}</p>)}
      </>
      ) : (
        <>
        {module.manifest.capabilities.includes("voice_clips") && <TranscriptView onCall={onCall} />}
        <dl className="measurements">
          {snap.measurements.length === 0 && (
            <dd className="muted">{module.manifest.name}: {snap.source ? "play to measure." : "choose an input or a recording above."}</dd>
          )}
          {snap.measurements.map((f) => (
            <div key={f.label}>
              <dt>{f.label}</dt>
              <dd className="mono">{f.value}</dd>
            </div>
          ))}
        </dl>
        </>
      )}
      <details className="notes">
        <summary>Notes for {module.manifest.name}{notes && " •"}</summary>
        <textarea rows={2} value={notes} onChange={(e) => setNotes(e.target.value)} />
      </details>
    </section>
  );
}

export function readDraft(draft: string): Partial<NewContact> {
  try {
    return draft ? JSON.parse(draft) : {};
  } catch {
    return {};
  }
}

const blank: NewContact = {
  call: "", start_utc: "", band: "20m", freq_hz: 0, mode: "CW",
  rst_sent: "", rst_rcvd: "", grid: "", notes: "",
};

export function ContactForm({ snap, replayUtc, dialHz, draft, setDraft, wantPractice, setWantPractice }: {
  snap: Snapshot;
  replayUtc: string | null;
  dialHz: number;
  draft: string;
  setDraft: (v: string) => void;
  wantPractice: boolean;
  setWantPractice: (v: boolean) => void;
}) {
  // A recording is never a live contact.
  const practice = wantPractice || (!!snap.source && !snap.source.live);
  const [status, setStatus] = useState("");
  const mode = logMode(snap.active_module?.split(".").pop() ?? "");
  const defaults = { ...blank, ...(dialHz ? { freq_hz: dialHz, band: bandOf(dialHz) } : {}), ...(mode ? { mode } : {}) };
  // Only what the operator typed is kept, so the rest follows the radio.
  const typed = readDraft(draft);
  const report = VOICE.includes(typed.mode ?? defaults.mode) ? "59" : "599";
  const c: NewContact = { ...defaults, rst_sent: report, rst_rcvd: report, ...typed };
  const [mhz, setMhz] = useState<string | null>(null);
  const contest = snap.operating.contest;
  const [received, setReceived] = useState("");
  const update = (patch: Partial<NewContact>) => setDraft(JSON.stringify({ ...typed, ...patch }));

  const field = (label: string, key: "call" | "rst_sent" | "rst_rcvd" | "grid" | "notes", extra = "") => (
    <label className={extra}>
      {label}
      <input name={key} value={c[key]} autoComplete="off" onChange={(e) => update({ [key]: e.target.value })} />
    </label>
  );

  return (
    <form
      className="panel contact"
      aria-label="Log contact"
      onSubmit={(e) => {
        e.preventDefault();
        // A start time left empty means now.
        const start_utc = c.start_utc || (replayUtc ?? new Date().toISOString()).slice(0, 19);
        send(contest.contest
          ? { type: "log_contest_contact", contact: { ...c, start_utc }, received, practice }
          : { type: "save_contact", contact: { ...c, start_utc }, practice })
          .then((r) => {
            if (r.type !== "contact") return;
            setStatus(`Saved ${practice ? "practice " : ""}contact ${r.data.contact.call}.`);
            setDraft("");
            setMhz(null);
            setReceived("");
            window.dispatchEvent(new Event(LOG_CHANGED));
          })
          .catch((err) => setStatus(message(err)));
      }}
    >
      <div className="heading">
        <h2>Log contact</h2>
        {practice ? <span className="badge">PRACTICE</span> : <span className="live">LIVE LOG</span>}
        {(!snap.source || snap.source.live) && (
          <label className="check">
            <input type="checkbox" checked={wantPractice} onChange={(e) => setWantPractice(e.target.checked)} /> Practice
          </label>
        )}
      </div>
      <div className="grid">
        {field("Callsign", "call", "half callsign")}
        {field("Grid", "grid", "half")}
        {field("RST sent", "rst_sent")}
        {field("RST received", "rst_rcvd")}
        <label className="wide">
          MHz
          <input inputMode="decimal" value={mhz ?? (c.freq_hz ? (c.freq_hz / 1e6).toFixed(6) : "")}
            onChange={(e) => {
              setMhz(e.target.value);
              update({ freq_hz: Math.max(0, Math.round((Number(e.target.value) || 0) * 1e6)) });
            }} />
        </label>
        <label className="half">
          Mode
          <select value={c.mode} onChange={(e) => update({ mode: e.target.value })}>
            {MODES.map((m) => <option key={m}>{m}</option>)}
          </select>
        </label>
        <label className="half">
          Band
          <select value={c.band} onChange={(e) => update({ band: e.target.value })}>
            {BANDS.map((b) => <option key={b}>{b}</option>)}
          </select>
        </label>
        <label className="full">
          Start (UTC)
          <span className="row">
            <input name="start_utc" placeholder="now" value={c.start_utc}
              onChange={(e) => update({ start_utc: e.target.value })} />
            <button type="button" onClick={() => update({ start_utc: (replayUtc ?? new Date().toISOString()).slice(0, 19) })}>
              {replayUtc ? "Replay time" : "Now"}
            </button>
          </span>
        </label>
        {contest.contest && (
          <label className="full" title="What the other station sent after the signal report">
            {contest.contest} exchange received (you send {contest.exchange.replace("#", String(contest.next_serial).padStart(3, "0"))})
            <input name="exchange_received" value={received} autoComplete="off" onChange={(e) => setReceived(e.target.value.toUpperCase())} />
          </label>
        )}
        {field("Notes", "notes", "full")}
      </div>
      <div className="row actions">
        <button className="primary" type="submit"><Icon name="check" />{practice ? "Save practice contact" : "Save contact"}</button>
        <button type="button" disabled={!draft} onClick={() => {
          setDraft("");
          setMhz(null);
          setReceived("");
          setStatus("");
        }}>Clear</button>
      </div>
      <p role="status">{status}</p>
    </form>
  );
}

