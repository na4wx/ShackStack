import { useEffect, useState } from "react";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { UploadAccount } from "../../../packages/contracts/generated/UploadAccount";
import { message, send } from "./api";
import Icon from "./icons";

const CONTESTS = [
  "CQ-WW-CW", "CQ-WW-SSB", "CQ-WW-RTTY", "CQ-WPX-CW", "CQ-WPX-SSB", "CQ-WPX-RTTY", "ARRL-DX-CW", "ARRL-DX-SSB",
  "ARRL-SS-CW", "ARRL-SS-SSB", "ARRL-10", "ARRL-160", "IARU-HF", "NAQP-CW", "NAQP-SSB", "NAQP-RTTY",
  "ARRL-FIELD-DAY", "ARRL-VHF-JAN", "ARRL-VHF-JUN", "ARRL-VHF-SEP",
];
const SERVICES = { eqsl: "eQSL", qrz: "QRZ Logbook", clublog: "Club Log" } as const;

/** Activations, contest files and uploads for the log on screen. */
export default function LogTools({ practice, notice }: { practice: boolean; notice: string | null }) {
  const [status, setStatus] = useState("");
  const [programme, setProgramme] = useState("pota");
  const [reference, setReference] = useState("");
  const [progress, setProgress] = useState("");
  const [contest, setContest] = useState(CONTESTS[0]);
  const [since, setSince] = useState(() => `${new Date().toISOString().slice(0, 10)}T00:00`);
  const [exchange, setExchange] = useState("");
  const [operator, setOperator] = useState("SINGLE-OP");
  const [power, setPower] = useState("LOW");
  const [band, setBand] = useState("ALL");
  const [service, setService] = useState<keyof typeof SERVICES>("eqsl");
  const [fields, setFields] = useState({ user: "", password: "", key: "", api_key: "" });

  const run = (command: Command, done = "") =>
    send(command)
      .then((r) => {
        if (r.type === "text") setProgress(r.data);
        setStatus(r.type === "export" ? `Written to ${r.data.path}` : done);
      })
      .catch((e) => setStatus(message(e)));
  const refresh = () => void send({ type: "activation_status", practice }).then((r) => r.type === "text" && setProgress(r.data));
  useEffect(refresh, [practice]);
  const account = (): UploadAccount =>
    service === "eqsl" ? { service, user: fields.user, password: fields.password }
    : service === "qrz" ? { service, key: fields.key }
    : { service, email: fields.user, password: fields.password, api_key: fields.api_key };
  const input = (name: keyof typeof fields, label: string, type = "text") => (
    <input type={type} aria-label={label} placeholder={label} autoComplete="off" value={fields[name]}
      onChange={(e) => setFields({ ...fields, [name]: e.target.value })} />
  );

  return (
    <details className="logtools">
      <summary>Activations, contest log and uploads</summary>
      <p role="status" className="warn">{status || notice}</p>

      <h3>Park or summit activation</h3>
      <div className="row wrap">
        <select aria-label="Program" value={programme} onChange={(e) => setProgramme(e.target.value)}>
          <option value="pota">POTA</option><option value="sota">SOTA</option>
        </select>
        <input aria-label="Reference" placeholder={programme === "pota" ? "US-0001" : "W7W/LC-001"} value={reference}
          onChange={(e) => setReference(e.target.value)} />
        <button disabled={!reference.trim()} onClick={() => void run({ type: "set_activation", programme, reference },
          "Contacts logged from now carry this reference.").then(refresh)}>Start activating</button>
        <button disabled={!progress} onClick={() => void run({ type: "set_activation", programme: "", reference: "" }, "Activation ended.")
          .then(() => setProgress(""))}>End</button>
        <span className="muted">{progress || "No activation running."}</span>
      </div>

      <h3>Contest log (Cabrillo)</h3>
      <div className="row wrap">
        <select aria-label="Contest" value={contest} onChange={(e) => setContest(e.target.value)}>
          {CONTESTS.map((c) => <option key={c}>{c}</option>)}
        </select>
        <label>From (UTC) <input value={since} onChange={(e) => setSince(e.target.value)} /></label>
        <label title="What you sent, after the signal report. # is the serial number.">My exchange <input placeholder="e.g. 05 or #"
          value={exchange} onChange={(e) => setExchange(e.target.value)} /></label>
        <select aria-label="Operator category" value={operator} onChange={(e) => setOperator(e.target.value)}>
          {["SINGLE-OP", "MULTI-OP", "CHECKLOG"].map((v) => <option key={v}>{v}</option>)}
        </select>
        <select aria-label="Power category" value={power} onChange={(e) => setPower(e.target.value)}>
          {["HIGH", "LOW", "QRP"].map((v) => <option key={v}>{v}</option>)}
        </select>
        <select aria-label="Band category" value={band} onChange={(e) => setBand(e.target.value)}>
          {["ALL", "160M", "80M", "40M", "20M", "15M", "10M", "6M", "2M", "VHF-3-BAND"].map((v) => <option key={v}>{v}</option>)}
        </select>
        <button onClick={() => void run({
          type: "export_cabrillo", contest, since, my_exchange: exchange, practice,
          tags: [["CATEGORY-OPERATOR", operator], ["CATEGORY-POWER", power], ["CATEGORY-BAND", band]],
        })}><Icon name="download" />Write Cabrillo file</button>
      </div>
      <p className="muted">The received exchange is taken from each contact's Notes (or an imported SRX_STRING).</p>

      <h3>Upload the live log</h3>
      <div className="row wrap">
        <select aria-label="Service" value={service} onChange={(e) => setService(e.target.value as keyof typeof SERVICES)}>
          {Object.entries(SERVICES).map(([id, name]) => <option key={id} value={id}>{name}</option>)}
        </select>
        {service === "qrz" ? input("key", "API key", "password") : (<>
          {input("user", service === "eqsl" ? "eQSL user" : "Club Log email")}
          {input("password", "Password", "password")}
          {service === "clublog" && input("api_key", "Club Log API key", "password")}
        </>)}
        <button disabled={practice} title={practice ? "Practice contacts are never uploaded" : "Sends contacts from the date above"}
          onClick={() => void run({ type: "upload_log", account: account(), since }, "Uploading…")}>
          <Icon name="upload" />Upload contacts since that date
        </button>
      </div>
      <p className="muted">Passwords and keys are used for this upload only and are not saved. For LoTW, export ADIF and sign it with TQSL.</p>
    </details>
  );
}
