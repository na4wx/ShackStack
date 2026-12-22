import Icon from "./icons";
import LogTools from "./LogTools";
import Confirmations from "./Confirmations";
import QslCards from "./QslCards";
import { useCallback, useEffect, useState } from "react";
import type { Award } from "../../../packages/contracts/generated/Award";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { Contact } from "../../../packages/contracts/generated/Contact";
import type { ImportReport } from "../../../packages/contracts/generated/ImportReport";
import type { NewContact } from "../../../packages/contracts/generated/NewContact";
import type { Reply } from "../../../packages/contracts/generated/Reply";
import { message, send } from "./api";

const EDITABLE: (keyof NewContact)[] = ["start_utc", "call", "band", "freq_hz", "mode", "rst_sent", "rst_rcvd", "grid", "notes"];
const HEADINGS = ["UTC", "Call", "Band", "Hz", "Mode", "Sent", "Rcvd", "Grid", "Notes"];

export default function Logbook({ startPractice, notice }: { startPractice: boolean; notice: string | null }) {
  const [practice, setPractice] = useState(startPractice);
  const [query, setQuery] = useState("");
  const [rows, setRows] = useState<Contact[]>([]);
  const [status, setStatus] = useState("");
  const [adif, setAdif] = useState("");
  const [editing, setEditing] = useState<{ id: number; contact: NewContact } | null>(null);
  const [incoming, setIncoming] = useState<{ text: string; report: ImportReport } | null>(null);
  const [awards, setAwards] = useState<Award[] | null>(null);
  const [backups, setBackups] = useState<string[]>([]);

  const refresh = useCallback(() => {
    void send({ type: "list_contacts", query, practice }).then((r) => r.type === "contacts" && setRows(r.data));
    void send({ type: "list_backups" }).then((r) => r.type === "backups" && setBackups(r.data));
  }, [query, practice]);
  useEffect(refresh, [refresh]);

  const act = (command: Command, done: (r: Reply) => void) =>
    send(command)
      .then((r) => {
        done(r);
        refresh();
      })
      .catch((e) => setStatus(message(e)));

  return (
    <section className="panel page">
      <h2>
        Logbook {practice ? <span className="badge">PRACTICE</span> : <span className="live">LIVE LOG</span>}
      </h2>
      <p className="muted">Practice contacts are stored separately and never count towards the live log.</p>
      <div className="row wrap toolbar">
        <label><input type="checkbox" checked={practice} onChange={(e) => {
          setPractice(e.target.checked);
          setAwards(null);
          setIncoming(null);
        }} /> Practice log</label>
        <input aria-label="Search callsign" placeholder="Search callsign" value={query} onChange={(e) => setQuery(e.target.value)} />
        <button onClick={() => act({ type: "export_adif", practice }, (r) => {
          if (r.type !== "export") return;
          setStatus(`Exported to ${r.data.path}`);
          setAdif(r.data.text);
        })}><Icon name="download" />Export ADIF</button>
        <label className="file"><Icon name="upload" />Import ADIF<input aria-label="Import ADIF" type="file" accept=".adi,.adif,.txt" onChange={(e) => {
          const file = e.target.files?.[0];
          e.target.value = "";
          void file?.text().then((text) => act({ type: "import_adif", text, practice, commit: false }, (r) => {
            if (r.type === "import") setIncoming({ text, report: r.data });
          }));
        }} /></label>
        <button onClick={() => act({ type: "awards", practice }, (r) => r.type === "awards" && setAwards(r.data))}><Icon name="award" />Awards</button>
        <button onClick={() => act({ type: "backup_logs" }, () => setStatus("Backed up both logs."))}><Icon name="save" />Back up</button>
        {backups.length > 0 && (
          <select aria-label="Restore a backup" value="" onChange={(e) => act({ type: "restore_backup", name: e.target.value }, (r) => {
            if (r.type === "import") setStatus(`Restored ${r.data.new}; ${r.data.duplicates} already present.`);
          })}>
            <option value="">Restore…</option>
            {backups.map((b) => <option key={b}>{b}</option>)}
          </select>
        )}
      </div>
      <p role="status">{status}</p>
      {incoming && (
        <div className="notice">
          <p>{incoming.report.new} new, {incoming.report.duplicates} duplicates, {incoming.report.errors.length} rejected.</p>
          {incoming.report.errors.slice(0, 20).map((e) => <p key={e} className="warn">{e}</p>)}
          {incoming.report.batch === null ? (
            <button disabled={incoming.report.new === 0} onClick={() => act(
              { type: "import_adif", text: incoming.text, practice, commit: true },
              (r) => r.type === "import" && setIncoming({ text: incoming.text, report: r.data }),
            )}>Import {incoming.report.new}</button>
          ) : (
            <button onClick={() => act({ type: "rollback_import", batch: incoming.report.batch!, practice }, () => {
              setStatus("Import undone.");
              setIncoming(null);
            })}>Undo this import</button>
          )}
          <button onClick={() => setIncoming(null)}>Close</button>
        </div>
      )}
      {awards && (
        <div className="notice">
          <p className="muted">Local estimates from logged fields, not official credit.</p>
          {awards.map((a) => (
            <p key={a.name} title={a.detail}>{a.name}: {a.worked} worked, {a.confirmed} confirmed (target {a.target})</p>
          ))}
          <button onClick={() => setAwards(null)}>Close</button>
        </div>
      )}
      <div className="card scroll">
        <table>
          <thead>
            <tr>{[...HEADINGS, ""].map((h) => <th key={h}>{h}</th>)}</tr>
          </thead>
          <tbody>
            {rows.map((row) => editing?.id === row.id ? (
              <tr key={row.id}>
                {EDITABLE.map((k) => (
                  <td key={k}>
                    <input aria-label={k} size={k === "start_utc" ? 19 : 8} value={String(editing.contact[k])}
                      onChange={(e) => setEditing({ id: row.id, contact: { ...editing.contact, [k]: k === "freq_hz" ? Number(e.target.value) || 0 : e.target.value } })} />
                  </td>
                ))}
                <td>
                  <button onClick={() => act({ type: "update_contact", id: row.id, contact: editing.contact, practice }, () => {
                    setEditing(null);
                    setStatus("Saved. The previous version is kept in history.");
                  })}>Save</button>
                  <button onClick={() => setEditing(null)}>Cancel</button>
                </td>
              </tr>
            ) : (
              <tr key={row.id}>
                {EDITABLE.map((k) => (
                  <td key={k}>{k === "start_utc" ? row.contact.start_utc.replace("T", " ").replace("Z", "") : String(row.contact[k] || "")}</td>
                ))}
                <td>
                  <button title="Write a printable QSL card (SVG)" onClick={() => act({ type: "export_qsl", id: row.id, message: "", practice }, (r) => {
                    if (r.type === "export") setStatus(`QSL card written to ${r.data.path}`);
                  })}>QSL</button>
                  <button onClick={() => setEditing({ id: row.id, contact: row.contact })}><Icon name="edit" />Edit</button>
                  <button onClick={() => {
                    if (confirm(`Delete the contact with ${row.contact.call}?`)) act({ type: "delete_contact", id: row.id, practice }, () => setStatus("Deleted."));
                  }}><Icon name="trash" />Delete</button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {rows.length === 0 && (
          <p className="empty-note">
            {query ? "No contacts match." : "No contacts yet. Log one on the Operate screen, or import an ADIF file from another logger."}
          </p>
        )}
      </div>
      {/* Occasional jobs sit below the log itself. */}
      <div className="card">
        <h2>Activations, confirmations and QSL cards</h2>
        <LogTools practice={practice} notice={notice} />
        <Confirmations practice={practice} applied={refresh} />
        <QslCards key={String(practice)} practice={practice} ids={rows.map((r) => r.id)} />
      </div>
      {adif && <pre className="adif" tabIndex={0}>{adif}</pre>}
    </section>
  );
}
