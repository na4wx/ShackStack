// The browser's half of "use this computer's speakers and microphone": it plays what the station
// hears and sends what the microphone picks up, over the same plain-HTTP connection as everything else.
import { headers } from "./api";
import type { MicReading } from "./here";

const JITTER_S = 0.2;
const MAX_AHEAD_S = 1;
const POLL_MS = 120;

let context: AudioContext | null = null;
let listening = false;
let next = 0;
let playAt = 0;

/** Browsers only allow a microphone on https or localhost; the station speaks plain http. */
export const canSpeak = () => window.isSecureContext && !!navigator.mediaDevices?.getUserMedia;
export const canListen = () => typeof AudioContext !== "undefined";

function play(buf: ArrayBuffer, ctx: AudioContext) {
  if (buf.byteLength < 16) return;
  const head = new DataView(buf);
  const rate = head.getUint32(0, true);
  const count = Math.min(head.getUint32(4, true), (buf.byteLength - 16) >> 1);
  const first = Number(head.getBigUint64(8, true));
  next = first;
  if (!count || !rate) return;
  const pcm = new Int16Array(buf, 16, count);
  const now = ctx.currentTime;
  // After an underrun, wait for a little to build up again instead of crackling.
  if (playAt < now + 0.03) playAt = now + JITTER_S;
  next = first + count;
  // Too far behind real time (the clocks differ): drop this piece rather than lag more.
  if (playAt > now + MAX_AHEAD_S) return;
  const audio = ctx.createBuffer(1, count, rate);
  const out = audio.getChannelData(0);
  for (let i = 0; i < count; i++) out[i] = pcm[i] / 32768;
  const source = ctx.createBufferSource();
  source.buffer = audio;
  source.connect(ctx.destination);
  source.start(playAt);
  playAt += count / rate;
}

async function loop() {
  while (listening && context) {
    try {
      const res = await fetch(`/api/audio?from=${next}`, { headers: headers() });
      if (res.ok) play(await res.arrayBuffer(), context);
    } catch {
      // The station is not reachable for now; the status bar says so.
    }
    await new Promise((r) => setTimeout(r, POLL_MS));
  }
}

/** Plays the station's received audio here. Call it from a click, or the browser keeps it silent. */
export function startListening() {
  if (listening) return;
  context ??= new AudioContext();
  const ctx = context;
  void ctx.resume();
  if (ctx.state !== "running") {
    // A page that was reloaded has had no click yet; the first one starts the sound.
    window.addEventListener("pointerdown", () => void ctx.resume(), { once: true });
  }
  listening = true;
  next = 0;
  playAt = 0;
  void loop();
}

export function stopListening() {
  listening = false;
}

let mic: { stop: () => void } | null = null;
let meter: Omit<MicReading, "ms"> & { started: number } | null = null;

/** The same reading the desktop app gives: level, and whether the station is taking the audio. */
export function micLevel() {
  if (!meter) return null;
  const reading = { ...meter, ms: Date.now() - meter.started };
  meter.now = 0;
  return reading;
}

/** Sends this computer's microphone to the station until [`stopMic`]. */
export async function startMic() {
  if (mic) return;
  if (!canSpeak()) {
    throw new Error(
      "This browser only allows the microphone on https or localhost. Reach the station through an SSH tunnel (see docs/remote.md), or use the desktop app.",
    );
  }
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { echoCancellation: true, noiseSuppression: true, channelCount: 1 },
  });
  const ctx = new AudioContext();
  const source = ctx.createMediaStreamSource(stream);
  const reading = (meter = { started: Date.now(), now: 0, best: 0, captured: false as boolean, reached: 0, problem: null as string | null });
  const node = ctx.createScriptProcessor(2048, 1, 1);
  let sending: Promise<unknown> = Promise.resolve();
  let waiting = 0;
  node.onaudioprocess = (e) => {
    const input = e.inputBuffer.getChannelData(0);
    const pcm = new Int16Array(input.length);
    for (let i = 0; i < input.length; i++) {
      pcm[i] = Math.max(-1, Math.min(1, input[i])) * 32767;
      reading.now = Math.max(reading.now, Math.abs(input[i]));
    }
    reading.best = Math.max(reading.best, reading.now);
    reading.captured = true;
    // In order, and never a long queue: late speech is worse than missing speech.
    if (waiting > 20) return;
    waiting++;
    sending = sending
      .then(() => fetch(`/api/mic?rate=${Math.round(ctx.sampleRate)}`, { method: "POST", headers: headers(), body: pcm }))
      .then(async (res) => {
        if (!res.ok) reading.problem = `The station refused the audio (${res.status}).`;
        else if (await res.json()) {
          reading.reached++;
          reading.problem = null;
        }
      })
      .catch(() => {
        reading.problem = "The station is not reachable.";
      })
      .finally(() => waiting--);
  };
  source.connect(node);
  node.connect(ctx.destination);
  mic = {
    stop: () => {
      node.onaudioprocess = null;
      node.disconnect();
      source.disconnect();
      stream.getTracks().forEach((t) => t.stop());
      void ctx.close();
    },
  };
}

export function stopMic() {
  mic?.stop();
  mic = null;
}
