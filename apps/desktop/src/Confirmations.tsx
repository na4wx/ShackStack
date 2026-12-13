import { useEffect, useState } from "react";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { ConfirmAccount } from "../../../packages/contracts/generated/ConfirmAccount";
import type { ConfirmationPreview } from "../../../packages/contracts/generated/ConfirmationPreview";
import { message, send } from "./api";
import Icon from "./icons";

const SERVICES = { lotw: "LoTW", eqsl: "eQSL", qrz: "QRZ Logbook" } as const;
type Service = keyof typeof SERVICES;

/** Downloads or loads QSL confirmations, shows what would change, then applies it. */
export default function Confirmations({ practice, applied }: { practice: boolean; applied: () => void }) {
  const [open, setOpen] = useState(false);
  const [preview, setPreview] = useState<ConfirmationPreview | null>(null);
  const [status, setStatus] = useState("");
  const [service, setService] = useState<Service>("lotw");
  const [since, setSince] = useState("2000-01-01");
  const [fields, setFields] = useState({ user: "", password: "", key: "" });

  const refresh = () =>
    send({ type: "confirmation_status", practice }).then((r) => r.type === "confirmations" && setPreview(r.data));
  const downloading = preview?.downloading ?? false;
  useEffect(() => {
    if (!open) return;
    void refresh();
    if (!downloading) return;
    const id = setInterval(() => void refresh(), 1000);
    return () => clearInterval(id);
  }, [open, practice, downloading]);
  const run = (command: Command) =>
    send(command)
      .then((r) => setStatus(r.type === "text" ? r.data : ""))
      .catch((e) => setStatus(message(e)))
      .then(refresh);
  const account = (): ConfirmAccount =>
    service === "qrz" ? { service, key: fields.key } : { service, user: fields.user, password: fields.password };
  const input = (name: keyof typeof fields, label: string, type = "text") => (
    <input type={type} aria-label={label} placeholder={label} autoComplete="off" value={fields[name]}
      onChange={(e) => setFields({ ...fields, [name]: e.target.value })} />
  );
  const source = preview?.source as Service | "" | undefined;

  return (
    <details className="logtools" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>QSL confirmations</summary>
      <p role="status" className="warn">{status || preview?.error}</p>
      <div className="row wrap">
        <select aria-label="Confirmation service" value={service} onChange={(e) => setService(e.target.value as Service)}>
          {Object.entries(SERVICES).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
        </select>
        {service === "qrz" ? input("key", "API key", "password") : (<>
          {input("user", `${SERVICES[service]} user`)}
          {input("password", "Password", "password")}
          <label>Since <input size={11} value={since} onChange={(e) => setSince(e.target.value)} /></label>
        </>)}
        <button disabled={practice || downloading} title={practice ? "Switch to the live log to download" : "Contacts the service now"}
          onClick={() => void run({ type: "download_confirmations", account: account(), since: `${since}T00:00` })}>
          <Icon name="download" />Download
        </button>
        <label className="file"><Icon name="upload" />Load a saved report<input aria-label="Load a confirmation report" type="file" accept=".adi,.adif,.txt"
          onChange={(e) => {
            const file = e.target.files?.[0];
            e.target.value = "";
            void file?.text().then((text) => run({ type: "preview_confirmations", source: service, text }));
          }} /></label>
      </div>
      <p className="muted">Passwords and keys are used for this download only and are not saved. A saved report is read as coming from the service chosen here.</p>
      {downloading && <p>Downloading…</p>}
      {source && !downloading && !preview?.error && (
        <div className="notice">
          <p>
            {SERVICES[source]}: {preview!.matched.length} contacts to mark, {preview!.already} already marked,{" "}
            {preview!.unmatched.length} not found in this log.
          </p>
          {preview!.matched.length > 0 && (
            <div className="scroll spots">
              <table>
                <thead><tr><th>UTC</th><th>Call</th><th>Band</th><th>Mode</th><th>Adds</th></tr></thead>
                <tbody>
                  {preview!.matched.map((m) => (
                    <tr key={m.id}>
                      <td>{m.start_utc.slice(0, 16).replace("T", " ")}</td>
                      <td>{m.call}</td><td>{m.band}</td><td>{m.mode}</td><td>{m.adds.join(", ")}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {preview!.unmatched.slice(0, 20).map((u, i) => <p key={i} className="muted">Not found: {u}</p>)}
          <button disabled={!preview!.matched.length} onClick={() => void run({ type: "apply_confirmations", practice }).then(applied)}>
            Mark {preview!.matched.length} confirmed
          </button>
          <button onClick={() => void run({ type: "discard_confirmations" })}>Discard</button>
        </div>
      )}
    </details>
  );
}
