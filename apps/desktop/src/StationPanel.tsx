import { useCallback, useEffect, useState, type ReactNode } from "react";
import type { CallInfo } from "../../../packages/contracts/generated/CallInfo";
import type { Contact } from "../../../packages/contracts/generated/Contact";
import type { OutputEvent } from "../../../packages/contracts/generated/OutputEvent";
import { send } from "./api";
import { CALL, GRID } from "./calls";

/** Raised after a contact is saved here, so the lists refresh at once. */
export const LOG_CHANGED = "log-changed";

/** The log on screen, newest first. */
export function useContacts(practice: boolean): Contact[] {
  const [contacts, setContacts] = useState<Contact[]>([]);
  const load = useCallback(() => {
    void send({ type: "list_contacts", query: "", practice })
      .then((r) => r.type === "contacts" && setContacts(r.data))
      .catch(() => {});
  }, [practice]);
  useEffect(() => {
    load();
    // Contacts also arrive from automatic logging and imports.
    const id = setInterval(load, 15_000);
    window.addEventListener(LOG_CHANGED, load);
    return () => {
      clearInterval(id);
      window.removeEventListener(LOG_CHANGED, load);
    };
  }, [load]);
  return contacts;
}

interface Heard {
  call: string;
  grid: string;
  cq: boolean;
}

/** Stations in what has been received, most recent first. */
function stationsHeard(events: OutputEvent[]): Heard[] {
  const found = new Map<string, Heard>();
  const add = (call: string, grid: string, cq: boolean) => {
    const before = found.get(call);
    found.delete(call);
    found.set(call, { call, grid: grid || before?.grid || "", cq });
  };
  let text = "";
  for (const { output } of events) {
    if (output.kind === "text") text += output.text;
    else if (output.kind === "decode") {
      const call = output.caller ?? output.message.split(/\s+/)[1]?.match(CALL)?.[1];
      if (call) add(call, output.message.match(GRID)?.[1] ?? "", output.caller !== null);
    }
  }
  for (const match of text.matchAll(new RegExp(CALL, "g"))) add(match[1], "", false);
  return [...found.values()].reverse().slice(0, 40);
}

const when = (utc: string) => `${utc.slice(5, 10)} ${utc.slice(11, 16)}`;

/** What is known about the station being worked, who else is on, and what was logged. */
export default function StationPanel({ call, practice, contacts, events, myCall, onPick, channels }: {
  call: string;
  practice: boolean;
  contacts: Contact[];
  events: OutputEvent[];
  myCall: string;
  onPick: (call: string, grid: string) => void;
  /** The saved frequencies, in voice modes. */
  channels?: ReactNode;
}) {
  const [info, setInfo] = useState<CallInfo | null>(null);
  const wanted = call.trim().toUpperCase();
  useEffect(() => {
    setInfo(null);
    if (wanted.length < 3) return;
    const id = setTimeout(() => void send({ type: "lookup", call: wanted, practice })
      .then((r) => r.type === "lookup" && setInfo(r.data)).catch(() => {}), 250);
    return () => clearTimeout(id);
  }, [wanted, practice]);
  const before = wanted ? contacts.filter((c) => c.contact.call === wanted) : [];
  const worked = new Set(contacts.map((c) => c.contact.call));
  const heard = stationsHeard(events).filter((h) => h.call !== myCall);
  const grid = before.find((c) => c.contact.grid)?.contact.grid;

  return (
    <aside className="station" aria-label="Station and recent contacts">
      {channels}
      <section>
        <h3>{wanted || "Station"}</h3>
        {!wanted && <p className="muted">Click a callsign or a decode, or type one in the log, to see who it is.</p>}
        {info?.entity && (
          <p title="From the callsign prefix; a grid or zone received on air is better.">
            {info.entity} · {info.continent} · CQ {info.cq_zone} · ITU {info.itu_zone}
            {info.bearing_deg !== null && info.distance_km !== null && (
              <><br /><strong className="mono">{info.bearing_deg.toFixed(0)}°</strong> · {info.distance_km.toFixed(0)} km</>
            )}
          </p>
        )}
        {wanted.length >= 3 && (before.length === 0 ? <p className="muted">Not in this log yet.</p> : (<>
          <p><strong>Worked {before.length}×</strong>{grid && (
            <> · <button type="button" className="link" title="Put this grid in the log form" onClick={() => onPick(wanted, grid)}>{grid}</button></>
          )}</p>
          <table className="mono">
            <tbody>
              {before.slice(0, 5).map((c) => (
                <tr key={c.id}>
                  <td>{c.contact.start_utc.slice(0, 10)}</td><td>{c.contact.band}</td><td>{c.contact.mode}</td>
                  <td title={c.contact.notes}>{c.contact.notes}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </>))}
      </section>

      {heard.length > 0 && (
        <section>
          <h3>Heard here <span className="muted">{heard.length}</span></h3>
          <div className="chips">
            {heard.map((h) => (
              <button key={h.call} type="button" className={worked.has(h.call) ? "worked" : h.cq ? "cq" : ""}
                title={worked.has(h.call) ? "Worked before" : h.cq ? "Calling CQ" : "Not in the log"}
                aria-pressed={h.call === wanted} onClick={() => onPick(h.call, h.grid)}>
                {h.call}{worked.has(h.call) && " ✓"}
              </button>
            ))}
          </div>
        </section>
      )}

      <section className="recent">
        <h3>{practice ? "Recent practice contacts" : "Recent contacts"}</h3>
        {contacts.length === 0 ? <p className="muted">Nothing logged yet.</p> : (
          <table className="mono">
            <tbody>
              {contacts.slice(0, 30).map((c) => (
                <tr key={c.id}>
                  <td>{when(c.contact.start_utc)}</td>
                  <td><button type="button" className="link" onClick={() => onPick(c.contact.call, c.contact.grid)}>{c.contact.call}</button></td>
                  <td>{c.contact.band}</td><td>{c.contact.mode}</td><td>{c.contact.rst_sent}/{c.contact.rst_rcvd}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
    </aside>
  );
}
