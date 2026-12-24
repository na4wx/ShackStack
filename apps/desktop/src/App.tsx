import { getCurrentWindow } from "@tauri-apps/api/window";
import { type ReactNode, useCallback, useEffect, useRef, useState } from "react";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { OutputEvent } from "../../../packages/contracts/generated/OutputEvent";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";
import { desktop, local, message, remoteStation, send } from "./api";
import { connectRadio, reconnects } from "./radio";
import Welcome from "./Welcome";
import Queue from "./Queue";
import Meters from "./Meters";
import { hereListen, REMOTE_HEADSET } from "./here";
import { BRAND } from "./brand";
import Icon from "./icons";
import Logbook from "./Logbook";
import MapView from "./MapView";
import Network from "./Network";
import { AntennaPicker } from "./Accessories";
import { SdrPanel } from "./SdrBar";
import Messages from "./Messages";
import Operating from "./Operating";
import Recorder from "./Recorder";
import { NetMembers } from "./NetPanel";
import { summary, useNetMessages } from "./net";
import { ContactForm, ModulePanel, readDraft, useDraft, usualDial } from "./panels";
import StationPanel, { useContacts } from "./StationPanel";
import SavedFrequencies from "./SavedFrequencies";
import Settings, { type SettingsTab } from "./Settings";
import Spectrum from "./Spectrum";
import { PREF, pref, setPref, radioKey, setVolume } from "./prefs";
import Volume from "./Volume";
import { stopTx, typing, useControl, useMidi } from "./controls";
import TuneBar from "./TuneBar";
import Transmit, { type TxSettings } from "./Transmit";

type View = "operate" | "map" | "logbook" | "messages" | "network" | "settings";
const VIEWS: [View, string][] = [
  ["operate", "Operate"], ["map", "Map"], ["logbook", "Logbook"], ["messages", "Messages"], ["network", "Online"], ["settings", "Settings"],
];

/** How long to wait between asking for the station's state, in ms. */
const REFRESH = { full: 200, lowPower: 500 };

function useStation(lowPower: boolean) {
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const [events, setEvents] = useState<OutputEvent[]>([]);
  const [error, setError] = useState("");
  const [online, setOnline] = useState(true);
  const cursor = useRef({ generation: 0, seq: 0 });
  const modules = useRef<{ rev: number; list: Snapshot["modules"] }>({ rev: 0, list: [] });
  const pace = useRef(REFRESH.full);
  pace.current = lowPower ? REFRESH.lowPower : REFRESH.full;
  /** The state last drawn, so that an unchanged one costs no redraw. */
  const shown = useRef("");

  useEffect(() => {
    let stopped = false;
    const poll = async () => {
      try {
        const reply = await send({ type: "snapshot", after: cursor.current.seq, modules_rev: modules.current.rev });
        if (stopped) return;
        if (reply.type === "snapshot") {
          const s = reply.data;
          // The list is only sent when it has changed.
          if (s.modules.length) modules.current = { rev: s.modules_rev, list: s.modules };
          else s.modules = modules.current.list;
          const changed = s.generation !== cursor.current.generation;
          cursor.current = { generation: s.generation, seq: s.events.at(-1)?.seq ?? cursor.current.seq };
          if (changed) setEvents(s.events);
          else if (s.events.length) setEvents((old) => [...old, ...s.events].slice(-2000));
          // Events are kept above; the module list is covered by its revision.
          const state = JSON.stringify({ ...s, events: undefined, modules: undefined });
          if (state !== shown.current) {
            shown.current = state;
            setSnap(s);
          }
          setOnline(true);
        }
      } catch {
        setOnline(false);
      }
      if (!stopped) setTimeout(poll, pace.current);
    };
    void poll();
    return () => {
      stopped = true;
    };
  }, []);

  const run = useCallback((command: Command) => {
    setError("");
    return send(command).catch((e) => setError(message(e)));
  }, []);
  return { snap, events, error, online, run };
}

function Clock({ snap }: { snap: Snapshot | null }) {
  const [now, setNow] = useState(new Date());
  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 500);
    return () => clearInterval(id);
  }, []);
  return (
    <span className="clock mono" title="System clock, never adjusted by this app. Check it under Settings.">
      {now.toISOString().slice(11, 19)} UTC{" "}
      {snap?.clock ? (
        <small className={Math.abs(snap.clock.offset_s) > 0.5 ? "warn" : ""}>
          off {snap.clock.offset_s >= 0 ? "-" : "+"}
          {Math.abs(snap.clock.offset_s).toFixed(2)} s
        </small>
      ) : (
        <small>unverified</small>
      )}
    </span>
  );
}

async function toggleFullscreen() {
  if (desktop) {
    const w = getCurrentWindow();
    await w.setFullscreen(!(await w.isFullscreen()));
  } else if (document.fullscreenElement) {
    await document.exitFullscreen();
  } else {
    await document.documentElement.requestFullscreen();
  }
}

/** The log form and station details, folded away where something else needs the room. */
function LogSide({ folded, children }: { folded: boolean; children: ReactNode }) {
  return folded ? <details className="foldlog"><summary>Log a contact</summary>{children}</details> : <>{children}</>;
}

const time = (s: number) => `${Math.floor(s / 60)}:${(s % 60).toFixed(1).padStart(4, "0")}`;

export default function App() {
  const [lowPower, setLowPower] = useState(() => pref(PREF.lowPower) === "1");
  useEffect(() => setPref(PREF.lowPower, lowPower ? "1" : ""), [lowPower]);
  const { snap, events, error, online, run } = useStation(lowPower);
  const [view, setView] = useState<View>("operate");
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("station");
  const [contact, setContact] = useDraft("logbook.entry");
  const [tab, setTab] = useState<"activity" | "contact">("activity");
  const [collapsed, setCollapsed] = useState(false);
  const [slot, setSlot] = useState<HTMLElement | null>(null);
  // Text modes need their room for reading, so the spectrum starts shorter there
  // and each kind of mode remembers its own split.
  const [heights, setHeights] = useState(() => ({
    wide: Number(localStorage.getItem("spectrumHeight")) || 30,
    text: Number(localStorage.getItem("spectrumHeight.text")) || 22,
  }));
  const [theme, setTheme] = useState(() => localStorage.getItem("theme") ?? "midnight");
  const [saved, setSaved] = useState("");
  const [txSettings, setTxSettings] = useState<TxSettings>({ dialMhz: "14.074", audioHz: 1500, parity: 0 });

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem("theme", theme);
  }, [theme]);
  useEffect(() => {
    localStorage.setItem("spectrumHeight", String(heights.wide));
    localStorage.setItem("spectrumHeight.text", String(heights.text));
  }, [heights]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // F14 is the footswitch's second pedal.
      if ((e.key === "." && (e.ctrlKey || e.metaKey)) || e.key === "F14" || e.code === "F14") void stopTx().catch(() => {});
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [run]);

  const source = snap?.source ?? null;
  const resumed = useRef(false);
  useEffect(() => {
    if (!snap || resumed.current) return;
    resumed.current = true;
    // Saved before the app was renamed from Relay.
    const mode = localStorage.getItem(PREF.mode)?.replace(/^relay\./, "shackstack.");
    const known = snap.modules.some((m) => m.enabled && m.manifest.id === mode);
    if (mode && known && mode !== snap.active_module) void run({ type: "select_module", id: mode });
    const last = localStorage.getItem(PREF.input);
    if (local() && last && !snap.source) void run({ type: "start_live", device_id: last });
    const p = snap.profile;
    const serialPtt = p.ptt_method === "rts" || p.ptt_method === "dtr";
    if (desktop && !snap.rig && reconnects() && p.rig_model && p.rig_address && !serialPtt) {
      void connectRadio(p).catch(() => {});
    }
    const headset = pref(PREF.headset);
    if (local() && headset) void run({ type: "set_monitor", output_id: headset, volume: Number(pref(PREF.volume, "50")) / 100 });
  }, [snap, run]);
  // Tell the station which sound card feeds its radio, as chosen before for that station. One that
  // already has a choice keeps it; one that was restarted has none and is told again.
  const radioUnset = !!snap?.radio_allowed && !snap.radio_output;
  useEffect(() => {
    const radio = pref(radioKey("radioOutput"));
    if (radioUnset && radio) void run({ type: "set_radio_output", output_id: radio, level: Number(pref(radioKey("radioLevel"), "10")) / 100 });
  }, [radioUnset, run]);
  // The player on this computer starts with this window, even if the station still remembers an earlier
  // listener. A station that was restarted forgets who was listening; then ask for the sound again.
  const hearing = snap?.monitor_id;
  const playing = useRef(false);
  useEffect(() => {
    if (!snap || local()) return;
    const headset = pref(PREF.headset);
    if (!headset || (playing.current && hearing === REMOTE_HEADSET)) return;
    playing.current = true;
    void hereListen(headset, Number(pref(PREF.volume, "50")) / 100)
      .catch(() => {
        playing.current = false;
      });
  }, [!!snap, hearing]);
  const chooseMode = (c: Command) => {
    if (c.type === "select_module") localStorage.setItem(PREF.mode, c.id);
    void run(c);
  };
  /** The operator choosing a mode also sets the radio to it and to where that mode is used. */
  const operate = async (id: string) => {
    const wanted = snap?.modules.find((m) => m.manifest.id === id)?.manifest;
    localStorage.setItem(PREF.mode, id);
    await run({ type: "select_module", id });
    // A recording has its own frequency, and the radio is left alone while one is open.
    if (!wanted || (source && !source.live)) return;
    // Above 50 MHz some modes go over FM, on whatever channel the radio is on.
    const fm = wanted.capabilities.includes("fm_above_50mhz") && dial >= 50e6;
    const hz = fm ? dial : usualDial(wanted.frequencies, dial);
    const radioMode = fm ? "data-fm" : wanted.radio_mode;
    if (snap?.rig?.connected) {
      if (hz || radioMode) await run({ type: "tune_radio", dial_hz: hz, mode: radioMode || null });
    } else if (hz) {
      setTxSettings((t) => ({ ...t, dialMhz: (hz / 1e6).toFixed(6) }));
    }
  };
  /** Each practice recording is of one mode, so choose it too and start playing. */
  const startPractice = async (id: string) => {
    const mode = { "practice-receive": "cw", "ft8-offair": "ft8", "rtty-2125": "rtty", "packet-1200": "packet" }[id];
    const module = snap?.modules.find((m) => m.enabled && m.manifest.id === `shackstack.mode.${mode}`);
    if (module) await run({ type: "select_module", id: module.manifest.id });
    await run({ type: "load_recording", id });
    await run({ type: "play" });
  };
  const origin = source?.utc_origin ? Date.parse(source.utc_origin) : null;
  const replayUtc = origin === null || !snap ? null : new Date(origin + snap.position_s * 1000).toISOString();
  const active = snap?.modules.find((m) => m.manifest.id === snap.active_module);
  // Voice has a transcript to read, so it splits like the text modes.
  const split = active?.manifest.view === "transcript" || active?.manifest.capabilities.includes("voice_clips") ? "text" : "wide";
  const height = heights[split];
  // A chat takes the main column, with the spectrum small above the list of stations.
  const chat = active?.manifest.view === "net";
  const [chatTo, setChatTo] = useState("");
  const { messages: chatMessages, unread } = useNetMessages(snap?.operating.net ?? null, view === "operate" && chat);
  // There is nothing to pick off a voice signal, so voice modes keep only a thin trace.
  const thin = !!active?.manifest.capabilities.includes("voice_clips");
  const setHeight = (next: number | ((h: number) => number)) =>
    setHeights((all) => ({ ...all, [split]: typeof next === "function" ? next(all[split]) : next }));
  const manualHz = Math.round(Number(txSettings.dialMhz) * 1e6) || 0;
  const dial = source && !source.live ? (source.dial_hz ?? 0) : snap?.rig?.connected ? (snap.rig.dial_hz ?? 0) : manualHz;
  const openSettings = (t: SettingsTab) => {
    setSettingsTab(t);
    setView("settings");
  };
  const theirs = readDraft(contact).call ?? "";
  const [wantPractice, setWantPractice] = useState(false);
  // A recording is never a live contact.
  const practice = wantPractice || (!!source && !source.live);
  const contacts = useContacts(practice);
  const worked = new Set(contacts.map((c) => c.contact.call));
  const exchanges = !!active?.manifest.capabilities.includes("exchange");
  /** The estimate from the latest decode sent by that station: the report to give it. */
  const snrOf = (call: string) => {
    const last = call ? [...events].reverse().find((e) => e.output.kind === "decode" && e.output.message.split(/\s+/)[1] === call) : undefined;
    return last?.output.kind === "decode" ? last.output.snr_db : null;
  };
  const radioReady = !!snap && (snap.radio_ready || ["armed", "scheduled", "transmitting"].includes(snap.tx.state));
  const pick = (call: string, grid: string) =>
    setContact(JSON.stringify({ ...readDraft(contact), call, ...(grid ? { grid } : {}) }));
  const setTheirs = (call: string) => setContact(JSON.stringify({ ...readDraft(contact), call }));

  const stepMode = (by: number) => {
    if (!snap || snap.tx.state === "scheduled" || snap.tx.state === "transmitting") return;
    const list = snap.modules.filter((m) => m.enabled).map((m) => m.manifest.id);
    const at = list.indexOf(snap.active_module ?? "");
    const next = list[(at + by + list.length) % list.length];
    if (next) void operate(next);
  };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.altKey || e.ctrlKey || e.metaKey || typing(e.target) || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
      e.preventDefault();
      stepMode(e.key === "ArrowUp" ? -1 : 1);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });
  useMidi();
  const muted = useRef(false);
  const listen = (volume: number) => {
    const headset = pref(PREF.headset);
    if (headset) void run({ type: "set_monitor", output_id: local() ? headset : REMOTE_HEADSET, volume: volume / 100 });
  };
  useControl(({ action, amount }) => {
    if (action === "next_mode") stepMode(1);
    if (action === "previous_mode") stepMode(-1);
    if (action === "volume") {
      muted.current = false;
      setVolume(amount);
      listen(amount);
    }
    if (action === "mute") {
      muted.current = !muted.current;
      listen(muted.current ? 0 : Number(pref(PREF.volume, "50")));
    }
    if (action === "tune" && amount && (!source || source.live)) {
      const hz = dial + amount * Number(pref(PREF.step, "1000"));
      if (snap?.rig?.connected) void run({ type: "tune_radio", dial_hz: hz, mode: null });
      else if (hz > 0) setTxSettings((t) => ({ ...t, dialMhz: (hz / 1e6).toFixed(6) }));
    }
  });

  const spectrum = source && snap && (
    <Spectrum bar={slot} traceOnly={thin} theme={theme} lowPower={lowPower} sampleRate={source.sample_rate}
      selectedHz={chat ? null : snap.analysis_hz} widthHz={active?.manifest.scope_hz}
      busy={snap.tx.state === "scheduled" || snap.tx.state === "transmitting"}
      onTune={!chat && source.live && snap.rig?.connected
        ? (hz) => void run({ type: "tune_audio", hz, generation: snap.generation }) : null}
      onSelect={(hz) => void run({ type: "select_audio_frequency", hz, generation: snap.generation })} />
  );

  return (
    <div className="app">
      <header className="topbar">
        <span className="brand">
          <svg width="22" height="14" viewBox="0 0 22 14" aria-hidden="true">
            <path d="M1 7h3l2-5 3 10 3-12 3 12 2-5h4" fill="none" stroke="currentColor" strokeWidth="1.6" />
          </svg>
          {BRAND}
        </span>
        <nav aria-label="Workspaces">
          {VIEWS.map(([v, name]) => (
            <button key={v} aria-current={view === v ? "page" : undefined} onClick={() => setView(v)}>
              <Icon name={v} />{name}
              {v === "operate" && unread.length > 0 && <span className="count" title="Unread chat messages">{unread.length}</span>}
            </button>
          ))}
        </nav>
        <span className="spacer" />
        <Clock snap={snap} />
        <button className="stop" title="Ctrl/Cmd + ." onClick={() => void stopTx().catch(() => {})}>
          <Icon name="stop" />STOP TX
        </button>
      </header>

      {view === "operate" && (
        <div className="radio-face">
          {snap && <Meters snap={snap} run={run} />}
        <TuneBar snap={snap} manualHz={manualHz} chooseMode={(id) => void operate(id)}
          setManualHz={(hz) => setTxSettings((t) => ({ ...t, dialMhz: (hz / 1e6).toFixed(6) }))}
          connectRadio={() => openSettings("radio")} />
        </div>
      )}

      <main>
        {view === "map" && <MapView startPractice={!!source && !source.live} theme={theme} />}
        {view === "messages" && <Messages snap={snap} />}
        {view === "logbook" && <Logbook startPractice={!!source && !source.live} notice={snap?.notice ?? null} />}
        {view === "network" && <Network snap={snap} tune={(hz) => {
          if (snap?.rig?.connected) void run({ type: "tune_radio", dial_hz: hz, mode: null });
          else setTxSettings((t) => ({ ...t, dialMhz: (hz / 1e6).toFixed(6) }));
        }} />}
        {view === "settings" && (
          <Settings snap={snap} dialHz={dial} tab={settingsTab} setTab={setSettingsTab} theme={theme} setTheme={setTheme}
            lowPower={lowPower} setLowPower={setLowPower} resetLayout={() => {
            setHeights({ wide: 30, text: 22 });
            setCollapsed(false);
          }} />
        )}
        {view === "operate" && snap && (
          <>
            {source && (
            <div className="transport">
              {source.live ? (
                <>
                  <strong className="live" title={`${source.sample_rate / 1000} kHz audio`}>● LIVE RX</strong>
                  <button onClick={() => void send({ type: "save_recording", seconds: 60 })
                    .then((r) => r.type === "saved" && setSaved(r.data.path))
                    .catch((e) => setSaved(message(e)))}>
                    <Icon name="save" />Save last 60 s
                  </button>
                  {saved && <span className="saved muted" title={saved}>{saved}</span>}
                </>
              ) : (
                <>
                  <button className="primary" onClick={() => void run({ type: snap.playing ? "pause" : "play" })}>
                    <Icon name={snap.playing ? "pause" : "play"} />{snap.playing ? "Pause" : "Play"}
                  </button>
                  <input type="range" aria-label="Timeline" min={0} max={source.duration_s} step={0.1} value={snap.position_s}
                    onChange={(e) => void run({ type: "seek", seconds: +e.target.value })} />
                  <span className="mono">{`${time(snap.position_s)} / ${time(source.duration_s)}`}</span>
                  <span className="mono utc">{replayUtc ? `${replayUtc.slice(0, 19).replace("T", " ")}Z` : "UTC unknown"}</span>
                  <span className="mono rate">{source.sample_rate / 1000} kHz</span>
                </>
              )}
              <Recorder />
              {/* The spectrum puts its own controls here, so there is one row and not three. */}
              <div className="spectrum-slot" ref={setSlot} />
              <button className="scope-toggle" aria-pressed={!collapsed} title={collapsed ? "Show spectrum" : "Hide spectrum"}
                aria-label={collapsed ? "Show spectrum" : "Hide spectrum"} onClick={() => setCollapsed(!collapsed)}>
                <Icon name="eye" />
              </button>
              <button onClick={() => {
                setSaved("");
                void run({ type: "close_source" });
              }}><Icon name="close" />Close</button>
            </div>
            )}
            <AntennaPicker />
            <SdrPanel />
            {!source && <Recorder />}
            <div className={`workspace show-${tab}${chat ? " chat" : ""}`}>
              <div className="tabs" role="tablist">
                {(["activity", "contact"] as const).map((t) => (
                  <button key={t} role="tab" aria-selected={tab === t} onClick={() => setTab(t)}>
                    {chat ? (t === "activity" ? "Chat" : "Stations") : t === "activity" ? "Activity" : "Log contact"}
                  </button>
                ))}
              </div>
              <div className="activity">
              {source && !collapsed && !chat && (
                <>
                  <div className={thin ? "spectrum-wrap thin" : "spectrum-wrap"} style={thin ? undefined : { flexBasis: `${height}%` }}>
                    {spectrum}
                  </div>
                  {!thin && (
                    <div className="divider" role="separator" aria-orientation="horizontal" aria-label="Resize spectrum" tabIndex={0}
                      onKeyDown={(e) => {
                        if (e.key === "ArrowUp") setHeight((h) => Math.max(16, h - 4));
                        if (e.key === "ArrowDown") setHeight((h) => Math.min(65, h + 4));
                      }}
                      onPointerDown={(e) => e.currentTarget.setPointerCapture(e.pointerId)}
                      onPointerMove={(e) => {
                        if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
                        const box = e.currentTarget.parentElement!.getBoundingClientRect();
                        setHeight(Math.min(65, Math.max(16, ((e.clientY - box.top) / box.height) * 100)));
                      }} />
                  )}
                </>
              )}
                {!source ? (
                  <Welcome snap={snap} run={run} setUp={openSettings} practice={startPractice} />
                ) : <ModulePanel chat={{ messages: chatMessages, to: chatTo, setTo: setChatTo }} radioReady={radioReady} practice={practice} snap={snap} events={events} onCall={setTheirs} onPick={pick} worked={worked}
                  onSelect={(hz) => void run({ type: "select_audio_frequency", hz: Math.round(hz), generation: snap.generation })}
                  onAnswer={exchanges && radioReady ? (call) => {
                    setTheirs(call);
                    void run({ type: "work_caller", call, audio_hz: txSettings.audioHz, generation: snap.generation });
                  } : undefined}
                  onQueue={exchanges ? (call) => void run({ type: "queue_caller", call }) : undefined} />}
                {exchanges && (source || snap.radio_ready) && <Queue snap={snap} audioHz={txSettings.audioHz} ready={radioReady} run={run} />}
                {/* The net screen has its own controls; there is nothing to type and key by hand. */}
                {(source || snap.radio_ready) && active?.manifest.view !== "net" && active?.manifest.capabilities.some((c) => ["transmit", "image_send", "digital_voice"].includes(c)) && (
                  <Transmit snap={snap} settings={txSettings} change={setTxSettings} run={run}
                    theirs={theirs} theirSnr={snrOf(theirs)} setTheirs={setTheirs} setUpAudio={() => openSettings("audio")} />
                )}
                {source && active?.manifest.view !== "net" && active?.manifest.capabilities.includes("transmit") && <Operating snap={snap} audioHz={txSettings.audioHz} />}
              </div>
              <div className="logside">
                {chat && source && !collapsed && <div className="spectrum-wrap">{spectrum}</div>}
                {chat && <NetMembers snap={snap} to={chatTo} setTo={setChatTo} />}
                <LogSide folded={chat}>
                <ContactForm snap={snap} replayUtc={replayUtc} dialHz={dial} draft={contact} setDraft={setContact}
                  wantPractice={wantPractice} setWantPractice={setWantPractice} />
                <StationPanel call={theirs} practice={practice} contacts={contacts} events={events}
                  myCall={snap.profile.callsign} onPick={pick}
                  channels={active?.manifest.capabilities.includes("voice_clips") && (
                    <SavedFrequencies snap={snap} dialHz={dial} onManage={() => openSettings("frequencies")}
                      onPickWithoutRadio={(hz, mode) => {
                        setTxSettings((t) => ({ ...t, dialMhz: (hz / 1e6).toFixed(6) }));
                        chooseMode({ type: "select_module", id: `shackstack.mode.${mode}` });
                      }} />
                  )} />
                </LogSide>
              </div>
            </div>
          </>
        )}
      </main>

      <footer className="statusbar" role="status">
        <strong>
          {!source ? "IDLE" : source.live ? (source.fault ? "✖ INPUT LOST" : "● RX live") : snap?.playing ? "⟲ REPLAY · playing" : "⟲ REPLAY · paused"}
        </strong>
        <span className="source">
          <span className="source-name" title={source?.name}>{source?.name}</span>
        </span>
        <button className={`chip ${snap?.rig?.connected ? "good" : ""}`} onClick={() => openSettings("radio")}
          title={snap?.rig?.connected ? "Radio connected" : snap?.rig?.error ?? "No radio connected. Click to set one up."}>
          <span className="dot" />{snap?.rig?.connected ? "Radio" : "No radio"}
        </button>
        {desktop && (
          <button className={`chip ${online ? "good" : "bad"}`} onClick={() => openSettings("station")}
            title={remoteStation() ? `Running the station at ${remoteStation()}` : "Running this computer’s station"}>
            <span className="dot" />{remoteStation() ?? "This computer"}
          </button>
        )}
        <button className="chip identity" title="Your station" onClick={() => openSettings("station")}>
          {snap?.profile.callsign || "Set callsign"}
        </button>
        {pref(PREF.headset) && (
          <Volume onChange={(percent) => {
            muted.current = false;
            listen(percent);
          }} />
        )}
        {source?.fault && <span className="warn">⚠ {source.fault}</span>}
        {!!source?.dropped_samples && <span className="warn">{source.dropped_samples} samples lost</span>}
        <span>TX {!snap ? "unknown" : snap.tx.state === "scheduled" || snap.tx.state === "transmitting" || snap.tx.state === "fault"
          ? `${snap.tx.state}: ${snap.tx.detail}` : snap.radio_ready ? "ready" : `off: ${snap.tx.detail}`}</span>
        {source && source.clipped_samples > 0 && <span className="warn">{source.clipped_samples} clipped samples</span>}
        {!!snap?.dropped_outputs && <span>{snap.dropped_outputs} late results discarded</span>}
        {!!snap?.alerts.length && <span className="alert" title={snap.alerts.join("\n")}>🔔 {snap.alerts[snap.alerts.length - 1]}</span>}
        {unread.length > 0 && (
          <button className="chip alert unread" title={`${unread.length} unread`} onClick={() => setView("operate")}>
            <span>{unread[unread.length - 1].from}: {summary(unread[unread.length - 1])}</span>
          </button>
        )}
        {error && <span className="warn">⚠ {error}</span>}
        {!online && <span className="warn">⚠ Station service unreachable — state shown may be stale</span>}
        <button className="full" title="Full screen" aria-label="Full screen" onClick={() => void toggleFullscreen()}>
          <Icon name="fullscreen" />
        </button>
      </footer>

    </div>
  );
}
