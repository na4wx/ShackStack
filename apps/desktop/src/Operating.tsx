import { useEffect, useState } from "react";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";
import { message, send } from "./api";
import Icon from "./icons";

const CONTESTS = [
  "CQ-WW-CW", "CQ-WW-SSB", "CQ-WW-RTTY", "CQ-WPX-CW", "CQ-WPX-SSB", "CQ-WPX-RTTY", "ARRL-DX-CW", "ARRL-DX-SSB",
  "ARRL-SS-CW", "ARRL-SS-SSB", "ARRL-10", "ARRL-160", "IARU-HF", "NAQP-CW", "NAQP-SSB", "NAQP-RTTY",
  "ARRL-FIELD-DAY", "ARRL-VHF-JAN", "ARRL-VHF-JUN", "ARRL-VHF-SEP",
];

type Run = (command: Command) => Promise<void>;

function useRun(): [string, Run] {
  const [problem, setProblem] = useState("");
  const run: Run = (command) => send(command).then(() => setProblem("")).catch((e) => setProblem(message(e)));
  return [problem, run];
}

function Contest({ snap }: { snap: Snapshot }) {
  const saved = snap.operating.contest;
  const [setting, setSetting] = useState(saved);
  const [problem, run] = useRun();
  useEffect(() => setSetting(saved), [saved.contest, saved.exchange, saved.next_serial]);
  return (
    <details>
      <summary>Contest{saved.contest && `: ${saved.contest}, sending ${saved.exchange.replace("#", String(saved.next_serial).padStart(3, "0"))}`}</summary>
      <form className="row wrap" onSubmit={(e) => {
        e.preventDefault();
        void run({ type: "set_contest", setting });
      }}>
        <select aria-label="Contest being operated" value={setting.contest} onChange={(e) => setSetting({ ...setting, contest: e.target.value })}>
          <option value="">No contest</option>
          {CONTESTS.map((c) => <option key={c}>{c}</option>)}
        </select>
        <label title="What you send after the signal report; # is the serial number. Grid contests: your grid.">My exchange{" "}
          <input value={setting.exchange} placeholder="e.g. # or 05" onChange={(e) => setSetting({ ...setting, exchange: e.target.value })} /></label>
        <label>Next serial <input type="number" min={1} value={setting.next_serial || 1}
          onChange={(e) => setSetting({ ...setting, next_serial: +e.target.value })} /></label>
        <button type="submit"><Icon name="check" />Apply</button>
      </form>
      <p className="muted">Macros can use &lt;EXCH&gt; and &lt;SERIAL&gt;. FT8 and FT4 sequence the ARRL VHF grid contests only.</p>
      <p role="status" className="warn">{problem}</p>
    </details>
  );
}

function Assistant({ snap, audioHz }: { snap: Snapshot; audioHz: number }) {
  const saved = snap.operating.assistant;
  const [form, setForm] = useState(saved);
  const [allow, setAllow] = useState(saved.allow.join(" "));
  const [block, setBlock] = useState(saved.block.join(" "));
  const [problem, run] = useRun();
  // The station switches these off itself on STOP TX.
  const key = JSON.stringify(saved);
  useEffect(() => {
    setForm(saved);
    setAllow(saved.allow.join(" "));
    setBlock(saved.block.join(" "));
  }, [key]);
  const calls = (text: string) => text.split(/[\s,]+/).filter(Boolean);
  const on = [saved.auto_reply && "replies", saved.store_forward && "store and forward", saved.relay && "relay",
    saved.heartbeat_minutes > 0 && `heartbeat ${saved.heartbeat_minutes} min`].filter(Boolean).join(", ");
  return (
    <details>
      <summary>Automatic replies and message store: {on || "off"}{snap.operating.queued && ` · waiting: ${snap.operating.queued}`}</summary>
      <form className="row wrap" onSubmit={(e) => {
        e.preventDefault();
        void run({ type: "set_assistant", settings: { ...form, allow: calls(allow), block: calls(block), audio_hz: audioHz } });
      }}>
        <label className="check"><input type="checkbox" checked={form.auto_reply}
          onChange={(e) => setForm({ ...form, auto_reply: e.target.checked })} /> Reply automatically</label>
        <label className="check"><input type="checkbox" checked={form.store_forward}
          onChange={(e) => setForm({ ...form, store_forward: e.target.checked })} /> Hold messages for other stations</label>
        <label className="check" title="JS8 and FSQ: transmit other stations' words when they ask. Needs automatic replies on."><input type="checkbox" checked={form.relay}
          onChange={(e) => setForm({ ...form, relay: e.target.checked })} /> Relay for other stations</label>
        <label>Heartbeat every <input type="number" min={0} max={240} value={form.heartbeat_minutes}
          onChange={(e) => setForm({ ...form, heartbeat_minutes: +e.target.value })} /> min (0 = none)</label>
        <input aria-label="INFO reply" placeholder="INFO reply" value={form.info} onChange={(e) => setForm({ ...form, info: e.target.value })} />
        <input aria-label="STATUS reply" placeholder="STATUS reply" value={form.status} onChange={(e) => setForm({ ...form, status: e.target.value })} />
        <input aria-label="Only answer these calls" placeholder="Only these calls (empty = any)" value={allow} onChange={(e) => setAllow(e.target.value)} />
        <input aria-label="Never answer these calls" placeholder="Never these calls" value={block} onChange={(e) => setBlock(e.target.value)} />
        <button type="submit"><Icon name="check" />Apply</button>
      </form>
      <p className="muted">Replies and heartbeats go out only while the radio is connected, at the audio frequency set above when applied. STOP TX switches them off. JS8 acknowledges other stations' heartbeats only while you are sending your own.</p>
      <p role="status" className="warn">{problem}</p>
    </details>
  );
}

function ArqLink({ snap }: { snap: Snapshot }) {
  const [target, setTarget] = useState("");
  const [bandwidth, setBandwidth] = useState(500);
  const [winlink, setWinlink] = useState(false);
  const [password, setPassword] = useState("");
  const [text, setText] = useState("");
  const [problem, run] = useRun();
  const link = snap.operating.link;
  const armed = snap.radio_ready || snap.tx.state === "armed";
  const start = (listen: boolean) => void run({
    type: "link_start", target: listen ? null : target, bandwidth_hz: bandwidth, listen,
    winlink: !listen && winlink, password: !listen && winlink ? password : "", generation: snap.generation,
  });
  return (
    <details open={!!link}>
      <summary>Connected session (ARQ){link && `: ${link.state}`}</summary>
      {!link ? (
        <form className="row wrap" onSubmit={(e) => {
          e.preventDefault();
          start(false);
        }}>
          <input aria-label="Station to connect to" placeholder="Station to call" size={10} value={target}
            onChange={(e) => setTarget(e.target.value.toUpperCase())} />
          <label>Bandwidth <select value={bandwidth} onChange={(e) => setBandwidth(+e.target.value)}>
            {[200, 500, 1000, 2000].map((b) => <option key={b} value={b}>{b} Hz</option>)}
          </select></label>
          <label className="check"><input type="checkbox" checked={winlink} onChange={(e) => setWinlink(e.target.checked)} /> Exchange Winlink mail</label>
          {winlink && <input type="password" aria-label="Winlink account password for this session" placeholder="Winlink password"
            value={password} onChange={(e) => setPassword(e.target.value)} />}
          <button type="submit" disabled={!armed || !target.trim()} title={armed ? "Keys the transmitter for each burst" : "Connect the radio first"}>
            <Icon name="link" />Connect
          </button>
          <button type="button" disabled={!armed} title={armed ? "Answers calls to your callsign" : "Connect the radio first"}
            onClick={() => start(true)}>Listen for calls</button>
        </form>
      ) : (
        <div className="row wrap">
          {link.connected && !link.winlink && (
            <form className="row" onSubmit={(e) => {
              e.preventDefault();
              void run({ type: "link_send", text }).then(() => setText(""));
            }}>
              <input aria-label="Text to send over the connection" value={text} onChange={(e) => setText(e.target.value)} />
              <button type="submit" disabled={!text}><Icon name="send" />Send</button>
            </form>
          )}
          <button type="button" onClick={() => void run({ type: "link_disconnect" })}><Icon name="unlink" />Disconnect</button>
          <button type="button" onClick={() => void run({ type: "link_abort" })}><Icon name="close" />Abort</button>
        </div>
      )}
      <p className="muted">The session ends on STOP TX. Untested against other ARDOP software or on the air.</p>
      <p role="status" className="warn">{problem}</p>
    </details>
  );
}

/** Contest, automatic operation and connected sessions, by what the mode can do. */
export default function Operating({ snap, audioHz }: { snap: Snapshot; audioHz: number }) {
  const module = snap.modules.find((m) => m.manifest.id === snap.active_module)?.manifest;
  const can = (capability: string) => module?.capabilities.includes(capability) ?? false;
  return (
    <div className="operating">
      {can("link") && <ArqLink snap={snap} />}
      {can("auto_reply") && <Assistant snap={snap} audioHz={audioHz} />}
      <Contest snap={snap} />
    </div>
  );
}
