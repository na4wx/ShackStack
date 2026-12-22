import { invoke, isTauri } from "@tauri-apps/api/core";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { Reply } from "../../../packages/contracts/generated/Reply";
import type { StationError } from "../../../packages/contracts/generated/StationError";

export const desktop = isTauri();

/** The other computer's station this desktop app is running, or null for this computer's own. */
let station: string | null = null;
export const remoteStation = () => station;
/** Whether this window works hardware on this computer: the desktop app on its own station. A browser
 * or a remote station has its radio and sound cards elsewhere. */
export const local = () => desktop && station === null;

export async function loadStation(): Promise<void> {
  if (desktop) station = await invoke<string | null>("remote_status");
}

/** Addresses of the stations connected to before. Their tokens stay in the desktop host. */
export const savedStations = () => invoke<string[]>("saved_stations");
export const forgetStation = (address: string) => invoke<void>("forget_station", { address });

/** An empty token uses the one saved for that address. Resolves with the address once the service answered and took the token. */
export async function connectStation(url: string, token: string): Promise<string> {
  station = await invoke<string>("remote_connect", { url, token });
  return station;
}

export async function useThisComputer(): Promise<void> {
  if (desktop) await invoke("remote_disconnect");
  station = null;
}

/**
 * A unique id for each request. `crypto.randomUUID` exists only on https or localhost, and the
 * station is reached over plain http from other computers, so fall back to random bytes.
 */
function requestId(): string {
  if (typeof crypto.randomUUID === "function") return crypto.randomUUID();
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

/** Set after sign-in when the service requires tokens; kept for this tab only. */
export function headers(): Record<string, string> {
  const token = sessionStorage.getItem("shackstackToken");
  return {
    "content-type": "application/json",
    "x-shackstack-client": "web",
    // Lets the service reject a request that is delivered twice.
    "x-shackstack-request-id": requestId(),
    ...(token ? { authorization: `Bearer ${token}` } : {}),
  };
}

export async function lease(take: boolean): Promise<string | null> {
  const res = await fetch("/api/lease", { method: "POST", headers: headers(), body: JSON.stringify(take) });
  if (!res.ok) throw await res.json();
  return res.json();
}

let lastAsked = 0;

/**
 * Ask for the token after a 401. The page sends several requests at once, so every one of them
 * gets a 401 before anyone has answered: only the first asks, and the rest use its answer.
 * Returns true when the request is worth sending again.
 */
function signIn(used: string | null): boolean {
  const now = sessionStorage.getItem("shackstackToken");
  if (now && now !== used) return true;
  if (Date.now() - lastAsked < 2000) return false;
  const token = window.prompt("Access token for this station:");
  lastAsked = Date.now();
  if (!token) return false;
  sessionStorage.setItem("shackstackToken", token.trim());
  return true;
}

/**
 * Takes the transmit lease: one operator at a time may send from a station that is somewhere else.
 * It lapses by itself when this window goes away.
 */
export async function takeControl(): Promise<void> {
  if (desktop) await invoke("remote_lease", { take: true });
  else await lease(true);
}

/** Sends a command; a screen that is not at the station takes transmit control first when asked to. */
export async function send(command: Command): Promise<Reply> {
  try {
    return await sendOnce(command);
  } catch (e) {
    const code = (e as Partial<StationError> | null)?.code;
    if (code !== "lease_required" || local() || command.type === "stop_tx") throw e;
    await takeControl();
    return sendOnce(command);
  }
}

async function sendOnce(command: Command): Promise<Reply> {
  if (desktop) return invoke<Reply>("command", { command });
  for (let again = true; ; again = false) {
    const used = sessionStorage.getItem("shackstackToken");
    const res = await fetch("/api/command", { method: "POST", headers: headers(), body: JSON.stringify(command) });
    if (res.ok) return res.json();
    if (res.status === 401 && again && signIn(used)) continue;
    throw await res.json().catch(() => ({ code: "unreachable", message: "Station service is not reachable." }) as StationError);
  }
}

export interface SpectrumFrame {
  generation: number;
  bins: number;
  first: number;
  rows: Float32Array[];
}

export async function spectrum(from: number): Promise<SpectrumFrame> {
  let data: ArrayBuffer;
  if (desktop) {
    data = await invoke<ArrayBuffer>("spectrum", { from });
  } else {
    const res = await fetch(`/api/spectrum?from=${from}`, { headers: headers() });
    if (!res.ok) throw new Error("spectrum unavailable");
    data = await res.arrayBuffer();
  }
  const [generation, bins, count, first] = new Uint32Array(data, 0, 4);
  const rows = Array.from({ length: count }, (_, i) => new Float32Array(data, 16 + i * bins * 4, bins));
  return { generation, bins, first, rows };
}

export const message = (e: unknown) =>
  typeof e === "object" && e && "message" in e ? String((e as { message: unknown }).message) : String(e);
