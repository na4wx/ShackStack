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

/** Resolves with the address once the service answered and took the token. */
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
function headers(): Record<string, string> {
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

export async function send(command: Command): Promise<Reply> {
  if (desktop) return invoke<Reply>("command", { command });
  const res = await fetch("/api/command", { method: "POST", headers: headers(), body: JSON.stringify(command) });
  if (res.ok) return res.json();
  if (res.status === 401) {
    const token = window.prompt("Access token for this station:");
    if (token) sessionStorage.setItem("shackstackToken", token.trim());
  }
  const error: StationError = await res
    .json()
    .catch(() => ({ code: "unreachable", message: "Station service is not reachable." }));
  throw error;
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
