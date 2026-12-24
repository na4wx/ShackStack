import { useEffect, useRef, useState } from "react";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { NetContent } from "../../../packages/contracts/generated/NetContent";
import type { NetMessage } from "../../../packages/contracts/generated/NetMessage";
import type { NetSettings } from "../../../packages/contracts/generated/NetSettings";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";
import { message, send } from "./api";
import Icon from "./icons";

const SAVED = "netSettings";
/** The most that one message carries. */
const MAX_BYTES = 32 * 1024;
const FRESH: NetSettings = { license: "", host: true, relay: true, repeater: false };
const LICENSES = ["novice", "technician", "general", "advanced", "extra"];
const STATES: Record<string, string> = {
  waiting: "waiting for a turn", sending: "sending", held: "with the relaying station", delivered: "delivered",
  sent: "sent", failed: "not delivered", receiving: "receiving", received: "", incomplete: "incomplete",
};

function saved(): NetSettings {
  try {
    return { ...FRESH, ...JSON.parse(localStorage.getItem(SAVED) ?? "{}") };
  } catch {
    return FRESH;
  }
}

function toBase64(bytes: Uint8Array): string {
  let binary = "";
  for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(binary);
}

/** A picture small enough to send in a reasonable time: at most 640 pixels and 16 KB. */
async function smallPicture(file: File): Promise<Uint8Array> {
  const image = await createImageBitmap(file);
  for (let width = 640; width >= 160; width = Math.round(width * 0.75)) {
    const scale = Math.min(1, width / Math.max(image.width, image.height));
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(image.width * scale));
    canvas.height = Math.max(1, Math.round(image.height * scale));
    canvas.getContext("2d")?.drawImage(image, 0, 0, canvas.width, canvas.height);
    for (const quality of [0.7, 0.5, 0.35]) {
      const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/jpeg", quality));
      if (blob && blob.size <= 16 * 1024) return new Uint8Array(await blob.arrayBuffer());
    }
  }
  throw new Error("That picture could not be made small enough.");
}

async function fileContent(file: File): Promise<NetContent> {
  if (file.type.startsWith("image/") && file.type !== "image/svg+xml") {
    const name = `${file.name.replace(/\.[^.]*$/, "")}.jpg`;
    return { kind: "image", text: "", name, data: toBase64(await smallPicture(file)) };
  }
  if (file.size === 0 || file.size > MAX_BYTES) throw new Error("A file must be between 1 byte and 32 KB.");
  const kind = file.type.startsWith("text/") ? "text_file" : "file";
  return { kind, text: "", name: file.name, data: toBase64(new Uint8Array(await file.arrayBuffer())) };
}

/** A file that was sent or received, fetched when asked for. */
function Attachment({ item }: { item: NetMessage }) {
  const [data, setData] = useState("");
  const [problem, setProblem] = useState("");
  const fetchFile = () => send({ type: "net_file", id: item.id }).then((reply) => {
    if (reply.type !== "net_file") throw new Error("The station did not send the file.");
    return reply.data;
  });
  const save = () => void fetchFile().then((file) => {
    const link = document.createElement("a");
    link.href = `data:application/octet-stream;base64,${file.data}`;
    link.download = file.name;
    link.click();
  }).catch((e) => setProblem(message(e)));
  return (
    <div className="attachment">
      <span className="mono">{item.name || "message.txt"}</span>
      <span className="muted">{(item.size / 1024).toFixed(1)} KB</span>
      {item.kind === "image" && !data && (
        <button type="button" onClick={() => void fetchFile().then((f) => setData(f.data)).catch((e) => setProblem(message(e)))}>
          <Icon name="eye" />Show
        </button>
      )}
      <button type="button" onClick={save}><Icon name="save" />Save</button>
      {data && <img src={`data:image/jpeg;base64,${data}`} alt={`Picture from ${item.from}`} />}
      {problem && <span className="warn">{problem}</span>}
    </div>
  );
}

/** The chat and file network: switching it on, who is there, and the messages. */
export default function NetPanel({ snap, ready }: { snap: Snapshot; ready: boolean }) {
  const net = snap.operating.net;
  const [settings, setSettings] = useState(saved);
  const [to, setTo] = useState("");
  const [text, setText] = useState("");
  const [bulletin, setBulletin] = useState(false);
  const [problem, setProblem] = useState("");
  const log = useRef<HTMLDivElement>(null);
  const picker = useRef<HTMLInputElement>(null);
  const run = (command: Command) => send(command).then(() => (setProblem(""), true)).catch((e) => (setProblem(message(e)), false));
  const on = !!net?.on;
  const count = net?.messages.length ?? 0;
  const others = (net?.members ?? []).filter((m) => !m.me && m.call);

  useEffect(() => {
    if (log.current) log.current.scrollTop = log.current.scrollHeight;
  }, [count]);
  // Using the app is being at the controls, which some frequencies require.
  useEffect(() => {
    if (!on) return;
    let last = 0;
    const here = () => {
      if (Date.now() - last < 60_000) return;
      last = Date.now();
      void send({ type: "net_present" }).catch(() => {});
    };
    window.addEventListener("pointerdown", here);
    window.addEventListener("keydown", here);
    return () => {
      window.removeEventListener("pointerdown", here);
      window.removeEventListener("keydown", here);
    };
  }, [on]);
  useEffect(() => {
    if (to && !others.some((m) => m.call === to)) setTo("");
  });

  if (!net) return null;
  const change = (next: Partial<NetSettings>) => {
    const all = { ...settings, ...next };
    setSettings(all);
    localStorage.setItem(SAVED, JSON.stringify(all));
  };
  const post = async (content: NetContent) => run({ type: "net_send", to: to || null, content });

  return (
    <div className="net">
      <div className="row wrap">
        <strong role="status">{net.state}</strong>
        {on && net.minutes_left !== null && (
          <>
            <span className="muted" title="Automatic control is not allowed on this frequency (47 CFR 97.221)">
              Needs you present · switches off in {net.minutes_left} min
            </span>
            <button type="button" onClick={() => void run({ type: "net_present" })}>I am here</button>
          </>
        )}
        {on && <button type="button" onClick={() => void run({ type: "net_stop" })}><Icon name="close" />Leave the net</button>}
      </div>
      {on && net.blocked && <p className="warn" role="alert">Not transmitting: {net.blocked}</p>}

      {!on && (
        <form className="row wrap" onSubmit={(e) => {
          e.preventDefault();
          void run({ type: "net_start", settings, generation: snap.generation });
        }}>
          <label>License <select value={settings.license} onChange={(e) => change({ license: e.target.value })}>
            <option value="">Choose…</option>
            {LICENSES.map((l) => <option key={l} value={l}>{l[0].toUpperCase() + l.slice(1)}</option>)}
          </select></label>
          <label className="check" title="Start a net when there is none, or take one over when its host disappears">
            <input type="checkbox" checked={settings.host} onChange={(e) => change({ host: e.target.checked })} /> May host</label>
          <label className="check" title="Pass messages between stations that cannot hear each other">
            <input type="checkbox" checked={settings.relay} onChange={(e) => change({ relay: e.target.checked })} /> May relay</label>
          <label className="check"><input type="checkbox" checked={settings.repeater}
            onChange={(e) => change({ repeater: e.target.checked })} /> On a repeater</label>
          <button type="submit" className="primary" disabled={!ready || !settings.license}
            title={ready ? "Transmits by itself until switched off" : "Connect the radio and listen to it first"}>
            <Icon name="link" />Switch the net on
          </button>
          <p className="muted">
            While on, your station transmits by itself, and you remain its control operator. Use data USB on HF, or FM on
            VHF and UHF, with little or no ALC and reduced power. Every message is public. STOP TX ends it at once. United States rules only.
          </p>
        </form>
      )}

      {others.length > 0 && (
        <ul className="net-members" aria-label="Stations on the net">
          {(net.members ?? []).filter((m) => m.call).map((m) => (
            <li key={m.call}>
              <button type="button" disabled={m.me} aria-pressed={to === m.call} onClick={() => setTo(to === m.call ? "" : m.call)}
                title={m.me ? "You" : `Write to ${m.call} only`}>
                <span className="mono">{m.call}</span>
                <span className="muted">
                  {[m.me && "you", m.host && "host", m.behind && "via a member", m.snr_db !== null && !m.me && `${Math.round(m.snr_db)} dB`]
                    .filter(Boolean).join(" · ")}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}

      <div className="net-log" role="log" aria-label="Messages" ref={log}>
        {net.messages.length === 0 && <span className="muted">No messages yet.</span>}
        {net.messages.map((m) => (
          <article key={m.id} className={m.outgoing ? "mine" : undefined}>
            <header>
              <strong className="mono">{m.from}</strong>
              <span className="muted">
                {m.to ? `to ${m.to} only` : "to everyone"} · {new Date(m.at * 1000).toISOString().slice(11, 16)}Z
                {m.kind === "bulletin" && " · bulletin"}
              </span>
              <span className={m.state === "failed" || m.state === "incomplete" ? "warn" : "muted"}>
                {STATES[m.state] ?? m.state}
                {(m.state === "receiving" || m.state === "incomplete") && m.total > 0 && ` ${Math.round((100 * m.have) / m.total)}%`}
              </span>
            </header>
            {m.text && <p>{m.text}</p>}
            {m.file && <Attachment item={m} />}
          </article>
        ))}
      </div>

      {on && (
        <form className="row" onSubmit={(e) => {
          e.preventDefault();
          void post({ kind: bulletin ? "bulletin" : "text", text, name: "", data: "" }).then((ok) => ok && setText(""));
        }}>
          <select aria-label="Send to" value={to} onChange={(e) => setTo(e.target.value)}>
            <option value="">Everyone</option>
            {others.map((m) => <option key={m.call} value={m.call}>{m.call} only</option>)}
          </select>
          <input aria-label="Message" placeholder="Message" maxLength={4000} value={text} onChange={(e) => setText(e.target.value)} />
          <label className="check" title="Marked as a bulletin for all amateurs">
            <input type="checkbox" checked={bulletin} onChange={(e) => setBulletin(e.target.checked)} /> Bulletin</label>
          <button type="submit" disabled={!text.trim()}><Icon name="send" />Send</button>
          <button type="button" onClick={() => picker.current?.click()}>Send file…</button>
          <input ref={picker} type="file" hidden onChange={(e) => {
            const file = e.target.files?.[0];
            e.target.value = "";
            if (file) void fileContent(file).then(post).catch((error) => setProblem(message(error)));
          }} />
        </form>
      )}
      <p role="status" className="warn">{problem}</p>
    </div>
  );
}
