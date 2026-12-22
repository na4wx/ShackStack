import { useEffect, useState } from "react";
import type { CallInfo } from "../../../packages/contracts/generated/CallInfo";
import { send } from "./api";

const cache = new Map<string, CallInfo | null>();

/** Country, distance and whether worked, for the callsigns on screen. Each is asked for once. */
export function useLookups(calls: string[], practice: boolean): (call: string) => CallInfo | null {
  const [, setCount] = useState(0);
  const wanted = [...new Set(calls)].filter((c) => !cache.has(`${practice}:${c}`));
  useEffect(() => {
    for (const call of wanted) {
      const key = `${practice}:${call}`;
      cache.set(key, null);
      void send({ type: "lookup", call, practice })
        .then((r) => {
          if (r.type !== "lookup") return;
          cache.set(key, r.data);
          setCount((n) => n + 1);
        })
        .catch(() => cache.delete(key));
    }
  }, [wanted.join(" "), practice]);
  return (call) => cache.get(`${practice}:${call}`) ?? null;
}
