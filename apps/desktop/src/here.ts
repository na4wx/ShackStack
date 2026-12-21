// "This computer": the speakers and microphone of the machine in front of the operator, when the station
// (radio, sound card) is somewhere else: a browser at a station service, or the desktop app on another
// computer's station. A browser uses its own audio; the desktop app uses its own devices from Rust.
import { invoke } from "@tauri-apps/api/core";
import { desktop, send } from "./api";
import { canListen, canSpeak, startListening, startMic, stopListening, stopMic } from "./webAudio";
import type { AudioDevice } from "../../../packages/contracts/generated/AudioDevice";

/** What the station calls the connecting computer's headset and microphone. */
export const REMOTE_HEADSET = "remote:headset";
export const REMOTE_MIC = "remote:mic";
/** The one choice a browser has. */
export const THIS_COMPUTER = "this-computer";

export interface HereDevices {
  inputs: AudioDevice[];
  outputs: AudioDevice[];
}

export async function hereDevices(): Promise<HereDevices> {
  if (desktop) return invoke<HereDevices>("here_devices");
  return {
    inputs: canSpeak() ? [{ id: THIS_COMPUTER, name: "This computer's microphone", ambiguous: false }] : [],
    outputs: canListen() ? [{ id: THIS_COMPUTER, name: "This computer's speakers or headphones", ambiguous: false }] : [],
  };
}

/** Plays the station's received audio on `device` here, or stops. */
export async function hereListen(device: string | null, volume: number): Promise<void> {
  if (!device) {
    if (desktop) await invoke("here_listen", { device: null });
    else stopListening();
    await send({ type: "set_monitor", output_id: null, volume });
    return;
  }
  if (desktop) await invoke("here_listen", { device });
  else startListening();
  await send({ type: "set_monitor", output_id: REMOTE_HEADSET, volume });
}

/** Starts or stops sending the microphone `device` here to the station. */
export async function hereMic(device: string, on: boolean): Promise<void> {
  if (desktop) await invoke("here_mic", { device: on ? device : null });
  else if (on) await startMic();
  else stopMic();
}
