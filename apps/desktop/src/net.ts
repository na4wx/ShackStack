import { useEffect, useState } from "react";
import type { NetMessage } from "../../../packages/contracts/generated/NetMessage";
import type { NetStatus } from "../../../packages/contracts/generated/NetStatus";
import { send } from "./api";
import { radioKey } from "./prefs";

const STATES: Record<string, string> = {
  waiting: "waiting for a turn", sending: "sending", held: "with the relaying station", delivered: "delivered",
  sent: "sent", failed: "not delivered", receiving: "receiving", received: "", incomplete: "incomplete",
};

/** What became of a message, in words; empty when there is nothing to say. */
export function progress(m: NetMessage): string {
  const words = STATES[m.state] ?? m.state;
  const partial = (m.state === "receiving" || m.state === "incomplete") && m.total > 0;
  return partial ? `${words} ${Math.round((100 * m.have) / m.total)}%` : words;
}

export const unfinished = (m: NetMessage) => m.state === "failed" || m.state === "incomplete";

/** One line that says what a message is. */
export const summary = (m: NetMessage) => m.text || m.name || (m.kind === "image" ? "a picture" : "a file");

/** The latest messages, and those that arrived while the chat was not on screen. */
export function useNetMessages(net: NetStatus | null, showing: boolean): { messages: NetMessage[]; unread: NetMessage[] } {
  const [messages, setMessages] = useState<NetMessage[]>([]);
  const [visible, setVisible] = useState(!document.hidden);
  const [read, setRead] = useState(() => Number(localStorage.getItem(radioKey("netRead"))) || 0);
  const revision = net?.revision;
  useEffect(() => {
    const seen = () => setVisible(!document.hidden);
    document.addEventListener("visibilitychange", seen);
    return () => document.removeEventListener("visibilitychange", seen);
  }, []);
  useEffect(() => {
    if (revision === undefined) return;
    let current = true;
    void send({ type: "list_net_messages", all: false })
      .then((r) => current && r.type === "net_messages" && setMessages(r.data))
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [revision]);
  const last = messages.at(-1)?.id ?? 0;
  useEffect(() => {
    // Numbering starts again after every message has been deleted.
    if (!last || (last > read && !(showing && visible)) || last === read) return;
    setRead(last);
    localStorage.setItem(radioKey("netRead"), String(last));
  }, [last, read, showing, visible]);
  const unread = net ? messages.filter((m) => !m.outgoing && m.id > read && m.state === "received") : [];
  return { messages, unread };
}
