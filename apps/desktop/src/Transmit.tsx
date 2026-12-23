import { useEffect, useRef, useState } from "react";
import { local, message, send, takeControl } from "./api";
import { hereMic, REMOTE_MIC } from "./here";
import MicMeter from "./MicMeter";
import { PREF, pref } from "./prefs";
import { onControl, ordered, stopTx, typing, useControl } from "./controls";
import HandKey from "./HandKey";
import Icon from "./icons";
import { readPicture } from "./Picture";
import VoiceMemories from "./VoiceMemories";
import MacroEditor from "./Macros";
import StandardMessages from "./StandardMessages";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { Macro } from "../../../packages/contracts/generated/Macro";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";

export interface TxSettings {
  dialMhz: string;
  audioHz: number;
  parity: number;
}

interface Props {
  snap: Snapshot;
  settings: TxSettings;
  change: (s: TxSettings) => void;
  run: (c: Command) => Promise<unknown>;
  /** The station being worked, shared with the contact log. */
  theirs: string;
  theirSnr: number | null;
  setTheirs: (call: string) => void;
  setUpAudio: () => void;
}

/** The sending side of the operating screen, below what is received. */
/** Key-down and key-up for a microphone that is not at the station must not overtake each other. */
let talkJobs: Promise<unknown> = Promise.resolve();

export default function Transmit({ snap, settings, change, run, theirs, theirSnr, setTheirs, setUpAudio }: Props) {
  const [text, setText] = useState("");
  const [macros, setMacros] = useState<Macro[]>([]);
  const [editingMacros, setEditingMacros] = useState(false);
  const [pause, setPause] = useState(() => Number(localStorage.getItem("repeatPause")) || 15);
  const [problem, setProblem] = useState("");
  const module = snap.modules.find((m) => m.manifest.id === snap.active_module)?.manifest;
  const capabilities = module?.capabilities ?? [];
  const slotted = capabilities.includes("slotted");
  const exchanges = capabilities.includes("exchange");
  const voice = capabilities.includes("voice_clips");
  /** Live speech only: a digital voice mode sends no text or recordings. */
  const digital = capabilities.includes("digital_voice");
  const images = capabilities.includes("image_send");
  /** Fax and SSTV send pictures only; MFSK and friends send text as well. */
  const picturesOnly = images && module?.view === "picture";
  const [picture, setPicture] = useState<Awaited<ReturnType<typeof readPicture>> | null>(null);
  const [holding, setHolding] = useState(false);
  const mic = pref(PREF.mic);
  const fail = (e: unknown) => setProblem(message(e));

  const talk = (on: boolean) => {
    setHolding(on);
    if (local()) {
      void ordered(on ? { type: "talk_start", mic_id: mic } : { type: "talk_stop" }).catch(fail);
      return;
    }
    // The microphone is on this computer, the radio is not: start sending it, then key; and the reverse.
    const job = on
      ? async () => {
          await takeControl();
          await hereMic(mic, true);
          await send({ type: "talk_start", mic_id: REMOTE_MIC }).catch(async (e) => {
            await hereMic(mic, false);
            throw e;
          });
        }
      : async () => {
          await send({ type: "talk_stop" }).finally(() => hereMic(mic, false));
        };
    const next = talkJobs.catch(() => {}).then(job);
    talkJobs = next;
    next.catch(fail);
  };
  // The station releases the radio if these stop, so a frozen window cannot leave it keyed.
  useEffect(() => {
    if (!holding) return;
    const id = setInterval(() => void send({ type: "talk_hold" }).catch(() => {}), 250);
    const release = () => talk(false);
    window.addEventListener("pointerup", release);
    window.addEventListener("blur", release);
    return () => {
      clearInterval(id);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("blur", release);
    };
  }, [holding]);
  useEffect(() => {
    setText("");
    setProblem("");
    setPicture(null);
  }, [snap.active_module]);
  useEffect(() => {
    void send({ type: "list_macros" }).then((r) => r.type === "macros" && setMacros(r.data));
  }, []);
  const macro = (template: string) =>
    send({ type: "expand_macro", template, call: theirs.toUpperCase(), rst: "599" })
      .then((r) => {
        if (r.type === "text") setText(r.data);
        setProblem("");
      })
      .catch(fail);
  // Keyboard and controller: hold to talk, and macros into the message box.
  const speaks = voice || digital;
  const canTalk = speaks && !!mic && (snap.radio_ready || snap.tx.state === "armed");
  const takesMacros = !speaks && !slotted && !picturesOnly;
  const fillMacro = (n: number) => {
    if (takesMacros && macros[n - 1]) void macro(macros[n - 1].template);
  };
  /** The footswitch (tools/ptt-footswitch) sends F13, which no control uses, so focus does not matter. */
  const pedal = useRef(false);
  const isPedal = (e: KeyboardEvent) => e.key === "F13" || e.code === "F13";
  useEffect(() => {
    const press = (e: KeyboardEvent) => {
      if (isPedal(e)) {
        e.preventDefault();
        if (!e.repeat && canTalk && !holding) {
          pedal.current = true;
          talk(true);
        }
        return;
      }
      const fn = /^F([1-9])$/.exec(e.key);
      if (fn && takesMacros && macros[+fn[1] - 1]) {
        e.preventDefault();
        fillMacro(+fn[1]);
      }
      if (e.key !== " " || e.repeat || !canTalk || holding || onControl(e.target) || e.ctrlKey || e.metaKey || e.altKey) return;
      e.preventDefault();
      talk(true);
    };
    const lift = (e: KeyboardEvent) => {
      if (isPedal(e) && pedal.current) {
        pedal.current = false;
        talk(false);
      }
      if (e.key === " " && holding && !typing(e.target)) talk(false);
    };
    window.addEventListener("keydown", press);
    window.addEventListener("keyup", lift);
    return () => {
      window.removeEventListener("keydown", press);
      window.removeEventListener("keyup", lift);
    };
  });
  useControl(({ action, amount }) => {
    if (action === "talk") {
      if (amount && canTalk && !holding) talk(true);
      if (!amount && holding) talk(false);
    }
    const n = /^macro_([1-9])$/.exec(action);
    if (n) fillMacro(+n[1]);
  });
  const [now, setNow] = useState(Date.now() / 1000);
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now() / 1000), 250);
    return () => clearInterval(id);
  }, []);
  const { tx, generation, exchange, exchange_next } = snap;
  const busy = tx.state === "scheduled" || tx.state === "transmitting";
  /** Sending to a file instead of the radio, chosen by the operator. */
  const testing = !tx.radiates && (tx.state === "armed" || busy);
  /** Pressing send or talk will transmit. */
  const ready = testing || snap.radio_ready;
  const replay = !!snap.source && !snap.source.live;
  // A connected radio is the authority on where it is.
  const rigDial = snap.rig?.connected ? snap.rig.dial_hz : null;
  const dial = rigDial ?? (Math.round(Number(settings.dialMhz) * 1e6) || 0);
  const base = { audio_hz: settings.audioHz, parity: settings.parity, generation };
  const wait = tx.starts_at === null ? null : Math.max(0, tx.starts_at - (now + (snap.clock?.offset_s ?? 0)));
  const status = tx.state === "fault" ? "FAULT"
    : busy ? tx.state.toUpperCase()
    : testing ? "TEST FILE"
    : snap.radio_ready ? "RADIO READY" : "NO RADIO";
  /** A timed mode still sends with the clock off, but may not be decoded. */
  const clockWarning = !slotted ? "" : !snap.clock ? "Clock not checked: others may not decode you."
    : Math.abs(snap.clock.offset_s) > 0.5 ? `Clock is off by ${Math.abs(snap.clock.offset_s).toFixed(1)} s; others may not decode you.` : "";

  return (
    <div className={`transmit ${tx.state}`} aria-label="Transmit">
      {(tx.pending || exchange) && (
        <p className="mono" role="status">
          {tx.pending && <>Next: {tx.pending}{wait !== null && tx.state === "scheduled" && ` in ${wait.toFixed(0)} s`} </>}
          {exchange && (
            <>· QSO {exchange.partner ?? "(calling)"}{" "}
              {exchange.complete ? "complete" : exchange.gave_up ? "no reply, stopped" : (exchange_next ?? "")}{" "}
              <button onClick={() => void run({ type: "stop_exchange" })}>End</button></>
          )}
        </p>
      )}
      {snap.notice && <p className="warn">{snap.notice}</p>}
      {snap.sent.length > 0 && (
        <p className="mono muted sent">{tx.radiates ? "Sent: " : "Written to test file: "}{snap.sent[snap.sent.length - 1]}</p>
      )}

      {voice || digital ? (
        <div className="row">
          <button type="button" className="talk" disabled={!mic || !ready} aria-pressed={snap.talking}
            title={!mic ? "Choose a microphone in Settings > Audio" : ready ? "Hold to transmit" : "Connect the radio first"}
            onPointerDown={() => talk(true)}
            onKeyDown={(e) => e.key === " " && !e.repeat && talk(true)}
            onKeyUp={(e) => e.key === " " && talk(false)}>
            <Icon name="mic" size={20} />{snap.talking ? (tx.radiates ? "ON THE AIR" : "Recording to test file") : "Hold to talk"}
          </button>
          {mic && !local() && <MicMeter holding={holding} />}
          {!mic && <button type="button" onClick={setUpAudio}><Icon name="mic" />Choose a microphone…</button>}
        </div>
      ) : !slotted && !picturesOnly && (
        <div className="row macros">
          <input aria-label="Their callsign" placeholder="Their call" size={10} value={theirs}
            onChange={(e) => setTheirs(e.target.value.toUpperCase())} />
          {macros.map((m, i) => (
            <button key={m.label} type="button" title={i < 9 ? `F${i + 1}: ${m.template}` : m.template} onClick={() => void macro(m.template)}>{m.label}</button>
          ))}
          <button type="button" className="quiet" onClick={() => setEditingMacros(!editingMacros)}>Edit macros</button>
        </div>
      )}
      {editingMacros && <MacroEditor macros={macros} saved={setMacros} close={() => setEditingMacros(false)} />}
      {exchanges && <StandardMessages mine={snap.profile.callsign} grid={snap.profile.grid} theirs={theirs}
        setTheirs={setTheirs} snr={theirSnr} fill={setText} />}

      {images && (
        <div className="row compose">
          <input type="file" accept="image/*" aria-label="Picture to send" onChange={(e) => {
            const file = e.target.files?.[0];
            if (file) void readPicture(file).then(setPicture).then(() => setProblem("")).catch(() => setProblem("That file is not a picture this app can read."));
          }} />
          {picture && <img className="preview" src={picture.preview} alt="Picture to be sent" />}
          <button type="button" className="primary" disabled={!ready || !picture}
            onClick={() => picture && void send({ type: "transmit_picture", width: picture.width, height: picture.height, rgb: picture.rgb, generation })
              .then(() => setProblem(""))
              .catch(fail)}>
            <Icon name="send" />Send picture
          </button>
        </div>
      )}

      {voice && <VoiceMemories ready={ready} mic={local() ? mic : ""} generation={generation} />}

      {!picturesOnly && !digital && !voice && (
        <form className="row compose" onSubmit={(e) => {
          e.preventDefault();
          void send({ type: "transmit_message", text, ...base })
            .then(() => {
              setProblem("");
              setText("");
            })
            .catch(fail);
        }}>
          <input aria-label="Message to send" placeholder={ready ? "Type a message, press Enter to send" : "Type a message (connect the radio to send)"}
            autoComplete="off" value={text} onChange={(e) => setText(e.target.value)} />
          <button type="submit" className="primary" disabled={!ready || !text.trim()}><Icon name="send" />{slotted ? "Send once" : "Send"}</button>
          {!snap.repeat && (
            <button type="button" disabled={!ready || !text.trim()} title="Send this again and again, listening in between, until you stop it"
              onClick={() => void send({ type: "set_repeat", repeat: { message: text, audio_hz: settings.audioHz, pause_s: pause }, generation })
                .then(() => setProblem(""))
                .catch(fail)}><Icon name="play" />Repeat</button>
          )}
          <label title="Seconds of listening between repeats">every <input type="number" min={5} max={14400} value={pause}
            onChange={(e) => {
              setPause(+e.target.value);
              localStorage.setItem("repeatPause", e.target.value);
            }} /> s</label>
          {exchanges && (
            <button type="button" disabled={!ready} onClick={() => void run({ type: "start_exchange", partner: null, ...base })}><Icon name="antenna" />Call CQ</button>
          )}
        </form>
      )}


      {snap.repeat && (
        <p className="repeating" role="status">
          <span>Repeating <strong className="mono">{snap.repeat.message}</strong> with {snap.repeat.pause_s} s between</span>
          <button type="button" onClick={() => void run({ type: "set_repeat", repeat: null, generation })}><Icon name="close" />Stop repeating</button>
        </p>
      )}

      {clockWarning && (
        <p className="warn clockline">
          {clockWarning}
          <button type="button" onClick={() => void send({ type: "check_clock", server: snap.profile.ntp_server || "pool.ntp.org" }).catch(fail)}
            title={`Asks ${snap.profile.ntp_server || "pool.ntp.org"} for the time`}>
            <Icon name="clock" />Check clock
          </button>
        </p>
      )}
      <div className="row armline">
        <span className={`state ${snap.radio_ready && !testing ? "warn" : ""}`}>{status}</span>
        {capabilities.includes("hand_key") && (
          <HandKey armed={ready} wpm={snap.settings.wpm ?? module?.settings.find((s) => s.key === "wpm")?.default ?? 20}
            toneHz={settings.audioHz} generation={generation} />
        )}
        {snap.radio_allowed === false && !local() && snap.rig?.connected && <span className="muted">This station is not set to transmit.</span>}
        {!snap.radio_ready && snap.radio_allowed && !snap.radio_output && (
          <button type="button" onClick={setUpAudio}><Icon name="radio" />Set up radio audio…</button>
        )}
        {testing ? (
          <button type="button" onClick={() => void stopTx().catch(fail)}><Icon name="close" />Stop test</button>
        ) : !snap.radio_ready && (
          <button type="button" disabled={replay || !dial} title={replay ? "Close the recording to use the test file" : "Writes audio to a file; nothing is keyed"}
            onClick={() => void run({ type: "arm_test_transmit", dial_hz: dial, minutes: 10 })}>
            <Icon name="save" />Test to file
          </button>
        )}
        {!voice && !digital && !picturesOnly && (
          <label>Audio Hz <input type="number" min={200} max={2900} value={settings.audioHz}
            onChange={(e) => change({ ...settings, audioHz: +e.target.value })} /></label>
        )}
        {slotted && (
          <label>Slot <select value={settings.parity} onChange={(e) => change({ ...settings, parity: +e.target.value })}>
            <option value={0}>1st / even</option>
            <option value={1}>2nd / odd</option>
          </select></label>
        )}
        {module?.settings.map((s) => (
          <label key={s.key}>{s.label} <input type="number" min={s.min} max={s.max} step="any" value={snap.settings[s.key] ?? s.default}
            onChange={(e) => e.target.value !== "" &&
              void send({ type: "set_module_setting", id: module.id, key: s.key, value: +e.target.value }).catch(() => {})} /></label>
        ))}
        {problem ? <span className="warn" role="status">{problem}</span>
          : <span className="muted detail">{tx.state === "receive_only" || !snap.rig ? "" : tx.detail}</span>}
      </div>
    </div>
  );
}
