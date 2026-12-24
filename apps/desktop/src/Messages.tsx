import Icon from "./icons";
import { useEffect, useState } from "react";
import type { AttachmentInfo } from "../../../packages/contracts/generated/AttachmentInfo";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { Message } from "../../../packages/contracts/generated/Message";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";
import { message, send } from "./api";
import type { NetMessage } from "../../../packages/contracts/generated/NetMessage";
import { progress, unfinished } from "./net";
import { Attachment } from "./NetPanel";

/** Everything kept from the ADRL chat, newest first. */
function ChatHistory({ revision }: { revision: number }) {
  const [list, setList] = useState<NetMessage[]>([]);
  const [problem, setProblem] = useState("");
  const [round, setRound] = useState(0);
  useEffect(() => {
    void send({ type: "list_net_messages", all: true })
      .then((r) => r.type === "net_messages" && setList(r.data))
      .catch((e) => setProblem(message(e)));
  }, [revision, round]);
  return (
    <div className="card">
      <h2>ADRL chat and files</h2>
      <p className="muted">What was sent and received on the ADRL network. To write, choose the ADRL mode on the Operate screen.</p>
      {list.length > 0 && (
        <>
          <div className="scroll history">
            <table>
              <thead><tr><th>UTC</th><th>From</th><th>To</th><th>Message</th><th>State</th></tr></thead>
              <tbody>
                {[...list].reverse().map((m) => (
                  <tr key={m.id}>
                    <td>{new Date(m.at * 1000).toISOString().slice(5, 16).replace("T", " ")}</td>
                    <td className="mono">{m.from}</td><td className="mono">{m.to || "everyone"}</td>
                    <td><div className="body">{m.text}</div>{m.file && <Attachment item={m} />}</td>
                    <td className={unfinished(m) ? "warn" : undefined}>{progress(m) || m.state}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <button className="danger" onClick={() => {
            if (!confirm("Delete all ADRL messages and files kept by this station?")) return;
            void send({ type: "clear_net_messages" }).then(() => setRound((n) => n + 1)).catch((e) => setProblem(message(e)));
          }}><Icon name="trash" />Delete all</button>
        </>
      )}
      {list.length === 0 && <p className="empty-note">Nothing yet.</p>}
      {problem && <p role="status" className="warn">{problem}</p>}
    </div>
  );
}

export default function Messages({ snap }: { snap: Snapshot | null }) {
  const tnc = snap?.tnc ?? null;
  const notice = snap?.notice ?? null;
  // Acknowledging transmits, so it needs a packet mode and a radio.
  const canAck = (!!snap?.radio_ready || snap?.tx.state === "armed") && !!snap.modules.find((m) => m.manifest.id === snap.active_module)?.manifest.capabilities.includes("aprs");
  const [list, setList] = useState<Message[]>([]);
  const [to, setTo] = useState("");
  const [body, setBody] = useState("");
  const [address, setAddress] = useState("127.0.0.1:8001");
  const [status, setStatus] = useState("");
  const [via, setVia] = useState("APRS");
  const [server, setServer] = useState(() => localStorage.getItem("winlinkServer") ?? "");
  const [telnetPassword, setTelnetPassword] = useState("");
  const [password, setPassword] = useState("");
  const [files, setFiles] = useState<AttachmentInfo[]>([]);

  const run = (command: Command) =>
    send(command)
      .then((r) => {
        if (r.type === "messages") setList(r.data);
        if (r.type === "attachments") setFiles(r.data);
        setStatus("");
      })
      .catch((e) => setStatus(message(e)));
  useEffect(() => {
    const poll = () => {
      void send({ type: "list_messages" }).then((r) => r.type === "messages" && setList(r.data)).catch(() => {});
      void send({ type: "list_attachments" }).then((r) => r.type === "attachments" && setFiles(r.data)).catch(() => {});
    };
    poll();
    const id = setInterval(poll, 3000);
    return () => clearInterval(id);
  }, []);
  const attach = (message_id: number, file: File) => {
    if (file.size > 1024 * 1024) return setStatus("A message takes up to 1 MB of files.");
    const reader = new FileReader();
    reader.onload = () => void run({ type: "attach_file", message_id, name: file.name, data: String(reader.result).split(",")[1] ?? "" });
    reader.readAsDataURL(file);
  };
  const attachments = (m: Message) => {
    const draft = m.state === "draft" && m.transport === "Winlink";
    return (
      <>
        {files.filter((f) => f.message_id === m.id).map((f) => (
          <div key={f.name} className="attachment">
            <span title={f.path}>{f.name} ({Math.ceil(f.bytes / 1024)} KB)</span>
            {draft ? (
              <button aria-label={`Remove ${f.name}`} onClick={() => void run({ type: "remove_attachment", message_id: m.id, name: f.name })}>
                <Icon name="close" />
              </button>
            ) : <small className="muted"> saved in {f.path.slice(0, -f.name.length - 1)}</small>}
          </div>
        ))}
        {draft && (
          <label className="file"><Icon name="upload" />Attach a file<input aria-label={`Attach a file to the message to ${m.to}`} type="file" onChange={(e) => {
            const file = e.target.files?.[0];
            e.target.value = "";
            if (file) attach(m.id, file);
          }} /></label>
        )}
      </>
    );
  };

  return (
    <section className="panel page">
      <h2>Messages</h2>
      <p className="muted">Messages addressed to your callsign. Drafts stay here until you send them yourself from the Operate screen.</p>
      <p role="status" className="warn">{status}</p>
      <div className="card">
      <div className="scroll">
        <table>
          <thead><tr><th>UTC</th><th>Via</th><th>From</th><th>To</th><th>Message</th><th>State</th><th></th></tr></thead>
          <tbody>
            {[...list].reverse().map((m) => (
              <tr key={m.id}>
                <td>{new Date(m.time_unix_s * 1000).toISOString().slice(5, 16).replace("T", " ")}</td>
                <td>{m.transport}</td><td>{m.from}</td><td>{m.to}</td><td><div className="body">{m.body}</div>{attachments(m)}</td>
                <td>{m.state}{m.replayed && " (replay)"}</td>
                <td>{snap && m.state === "received" && m.transport === "APRS" && m.number && !m.replayed && (
                  <button disabled={!canAck} title={canAck ? "Transmits the acknowledgement" : "Choose a packet mode and connect the radio"}
                    onClick={() => void run({ type: "acknowledge_message", id: m.id, audio_hz: 1700, generation: snap.generation })}>
                    <Icon name="send" />Acknowledge
                  </button>
                )}<button onClick={() => void run({ type: "delete_message", id: m.id })}><Icon name="trash" />Delete</button></td>
              </tr>
            ))}
          </tbody>
        </table>
        {list.length === 0 && <p className="empty-note">No messages yet. Write one below; it stays a draft until you send it.</p>}
      </div>
      <form className="row wrap" onSubmit={(e) => {
        e.preventDefault();
        void run({ type: "draft_message", to, body, transport: via }).then(() => setBody(""));
      }}>
        <select aria-label="Send via" value={via} onChange={(e) => setVia(e.target.value)}>
          <option>APRS</option>
          <option>Winlink</option>
        </select>
        <input aria-label="To" placeholder="To" value={to} onChange={(e) => setTo(e.target.value)} />
        <input aria-label="Message" placeholder={`Message (${via})`} size={40} value={body} onChange={(e) => setBody(e.target.value)} />
        <button type="submit" disabled={!to.trim() || !body.trim()}><Icon name="save" />Save draft</button>
      </form>
      </div>
      <ChatHistory revision={snap?.operating.net?.revision ?? 0} />
      <div className="card">
      <h2>Winlink mail (over the internet)</h2>
      <p className="muted">Sends your Winlink drafts and fetches mail when you press Connect. Passwords are not saved. Received files are saved to a folder and never opened by this app; open them only if you trust the sender.</p>
      <div className="row wrap">
        <input aria-label="Winlink server" placeholder="server:port" value={server} onChange={(e) => {
          setServer(e.target.value);
          localStorage.setItem("winlinkServer", e.target.value);
        }} />
        <input aria-label="Telnet password" type="password" placeholder="Telnet password" value={telnetPassword} onChange={(e) => setTelnetPassword(e.target.value)} />
        <input aria-label="Winlink account password" type="password" placeholder="Account password" value={password} onChange={(e) => setPassword(e.target.value)} />
        <button disabled={!server.trim()} onClick={() => void run({ type: "winlink", address: server, telnet_password: telnetPassword, password })}>
          <Icon name="link" />Connect
        </button>
      </div>
      <p role="status">{notice?.startsWith("Winlink") ? notice : ""}</p>
      </div>
      <div className="card">
      <h2>Packet TNC (KISS over TCP, receive only)</h2>
      <div className="row wrap">
        <input aria-label="TNC address" value={address} onChange={(e) => setAddress(e.target.value)} />
        <button onClick={() => void run({ type: "connect_tnc", address })}><Icon name="link" />Connect</button>
        <button disabled={!tnc} onClick={() => void run({ type: "disconnect_tnc" })}><Icon name="unlink" />Disconnect</button>
        <span className="muted">{tnc ?? "not connected"}</span>
      </div>
      </div>
    </section>
  );
}
