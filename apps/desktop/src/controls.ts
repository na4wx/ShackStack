import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef } from "react";
import { desktop, send } from "./api";
import { PREF, pref } from "./prefs";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { MidiBinding } from "../../../packages/contracts/generated/MidiBinding";
import type { Reply } from "../../../packages/contracts/generated/Reply";

/** STOP. The desktop app also releases by a way that does not wait for the station. */
export function stopTx(): Promise<Reply> {
  if (desktop) void invoke("stop_now").catch(() => {});
  return send({ type: "stop_tx" });
}

let queue: Promise<unknown> = Promise.resolve();
/** Sends commands whose order matters (key down, key up) one after another. */
export function ordered(command: Command): Promise<Reply> {
  const next = queue.catch(() => {}).then(() => send(command));
  queue = next;
  return next;
}

/** Whether a key press belongs to the control it was made in. */
export const typing = (target: EventTarget | null) =>
  target instanceof HTMLElement && !!target.closest("input, textarea, select, [contenteditable=true]");
export const onControl = (target: EventTarget | null) =>
  typing(target) || (target instanceof HTMLElement && !!target.closest("button, summary, a, [role=slider], [role=separator]"));

/** What a controller asked for, carried to whichever part of the screen does it. */
export interface Control {
  action: string;
  amount: number;
}
const CONTROL = "shack-control";
const MOVED = "shack-midi-moved";
const BINDINGS = "shack-midi-bindings";
const ENABLED = "shack-midi-enabled";

export function useControl(handle: (c: Control) => void) {
  const latest = useRef(handle);
  latest.current = handle;
  useEffect(() => {
    const listen = (e: Event) => latest.current((e as CustomEvent<Control>).detail);
    window.addEventListener(CONTROL, listen);
    return () => window.removeEventListener(CONTROL, listen);
  }, []);
}

const emit = (action: string, amount: number) =>
  window.dispatchEvent(new CustomEvent<Control>(CONTROL, { detail: { action, amount } }));

/** The macOS webview has no Web MIDI; the desktop app listens through CoreMIDI. */
const nativeMidi = () => desktop && navigator.userAgent.includes("Mac");
export const midiSupported = () => nativeMidi() || (typeof navigator !== "undefined" && "requestMIDIAccess" in navigator);
export const bindingsChanged = () => window.dispatchEvent(new Event(BINDINGS));
export const midiSettingChanged = () => window.dispatchEvent(new Event(ENABLED));

let learning = false;
/** While on, controls are only reported, not acted on (STOP still works). */
export function setLearning(on: boolean) {
  learning = on;
}
export function onMidiMoved(handle: (control: string) => void) {
  const listen = (e: Event) => handle((e as CustomEvent<string>).detail);
  window.addEventListener(MOVED, listen);
  return () => window.removeEventListener(MOVED, listen);
}

/** The name the station gives the control behind a message. */
function controlOf([status, number]: number[]): string {
  const channel = status & 0x0f;
  const kind = status & 0xf0;
  if (kind === 0xe0) return `${channel}/bend/0`;
  return `${channel}/${kind === 0xb0 ? "cc" : "note"}/${number}`;
}

/** Listens to MIDI controllers once the operator has turned that on. */
export function useMidi() {
  useEffect(() => {
    if (!midiSupported()) return;
    let access: MIDIAccess | null = null;
    let closed = false;
    let bindings: MidiBinding[] = [];
    let steps = 0;
    let flushing = 0;
    const load = () =>
      void send({ type: "get_midi_bindings" })
        .then((r) => r.type === "midi_bindings" && (bindings = r.data))
        .catch(() => {});
    let unlisten: (() => void)[] = [];
    const message = (data: number[]) => {
      if (data.length !== 3 || data[0] < 0x80 || data[0] >= 0xf0) return;
      const control = controlOf(data);
      const bound = bindings.find((b) => b.control === control)?.action;
      const released = (data[0] & 0xf0) === 0x80 || data[2] === 0;
      if (bound === "stop_tx" && !released) void stopTx().catch(() => {});
      void ordered({ type: "midi_event", data })
        .then((r) => {
          if (r.type !== "midi" || !r.data.control) return;
          window.dispatchEvent(new CustomEvent(MOVED, { detail: r.data.control }));
          const { action, amount } = r.data;
          if (learning || !action || action === "stop_tx") return;
          if (action !== "tune") return emit(action, amount);
          // A spinning knob becomes one move every tenth of a second.
          steps += amount;
          if (!flushing) {
            flushing = window.setTimeout(() => {
              emit("tune", steps);
              steps = flushing = 0;
            }, 100);
          }
        })
        .catch(() => {});
    };
    const attach = () => access?.inputs.forEach((input) => (input.onmidimessage = (e) => message(Array.from(e.data ?? []))));
    // A pedal that was unplugged cannot report that it was let go.
    const release = () => emit("talk", 0);
    const openNative = async () => {
      if (unlisten.length) return;
      unlisten = await Promise.all([
        listen<number[]>("midi", (e) => message(e.payload)),
        listen("midi-unplugged", release),
      ]);
      if (closed) return close();
      await invoke("midi_listen", { on: true });
    };
    const open = async () => {
      if (pref(PREF.midi) !== "on") return;
      if (nativeMidi()) return openNative().catch((e) => console.error(e));
      if (access) return;
      const granted = await navigator.requestMIDIAccess().catch(() => null);
      if (!granted || closed) return;
      access = granted;
      access.onstatechange = () => {
        release();
        attach();
      };
      attach();
    };
    const close = () => {
      release();
      if (nativeMidi()) {
        unlisten.forEach((off) => off());
        unlisten = [];
        void invoke("midi_listen", { on: false }).catch(() => {});
      }
      access?.inputs.forEach((input) => (input.onmidimessage = null));
      if (access) access.onstatechange = null;
      access = null;
    };
    const toggled = () => (pref(PREF.midi) === "on" ? void open() : close());
    load();
    void open();
    window.addEventListener(BINDINGS, load);
    window.addEventListener(ENABLED, toggled);
    window.addEventListener("blur", release);
    return () => {
      closed = true;
      close();
      window.removeEventListener(BINDINGS, load);
      window.removeEventListener(ENABLED, toggled);
      window.removeEventListener("blur", release);
    };
  }, []);
}
