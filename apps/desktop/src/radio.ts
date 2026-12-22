import type { Profile } from "../../../packages/contracts/generated/Profile";
import { send } from "./api";
import { pref, setPref } from "./prefs";
import { remoteStation } from "./api";

/** Whether to connect the radio again by itself, per station: set by connecting, cleared by disconnecting. */
const key = () => `rigAuto@${remoteStation() ?? ""}`;
export const reconnects = () => pref(key()) === "1";

export async function connectRadio(p: Profile): Promise<void> {
  const rtsPtt = p.ptt_method === "rts";
  await send({
    type: "connect_rig", model: p.rig_model, address: p.rig_address, baud: p.rig_baud || 9600,
    ptt_method: p.ptt_method || "cat", ptt_port: p.ptt_port,
    rts_high: p.rts_high && !rtsPtt && !p.rig_address.startsWith("tcp://"),
  });
  setPref(key(), "1");
}

export async function disconnectRadio(): Promise<void> {
  setPref(key(), "");
  await send({ type: "disconnect_rig" });
}
