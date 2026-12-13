import { useEffect, useState } from "react";
import type { Command } from "../../../packages/contracts/generated/Command";
import type { SavedFrequency } from "../../../packages/contracts/generated/SavedFrequency";
import type { Snapshot } from "../../../packages/contracts/generated/Snapshot";
import { message, send } from "./api";
import Icon from "./icons";

const CTCSS = [
  670, 693, 719, 744, 770, 797, 825, 854, 885, 915, 948, 974, 1000, 1035, 1072, 1109, 1148, 1188, 1230, 1273,
  1318, 1365, 1413, 1462, 1514, 1567, 1598, 1622, 1655, 1679, 1713, 1738, 1773, 1799, 1835, 1862, 1899, 1928,
  1966, 1995, 2035, 2065, 2107, 2181, 2257, 2291, 2336, 2418, 2503, 2541,
];
const DCS = [
  23, 25, 26, 31, 32, 36, 43, 47, 51, 53, 54, 65, 71, 72, 73, 74, 114, 115, 116, 122, 125, 131, 132, 134, 143, 145,
  152, 155, 156, 162, 165, 172, 174, 205, 212, 223, 225, 226, 243, 244, 245, 246, 251, 252, 255, 261, 263, 265, 266,
  271, 274, 306, 311, 315, 325, 331, 332, 343, 346, 351, 356, 364, 365, 371, 411, 412, 413, 423, 431, 432, 445, 446,
  452, 454, 455, 462, 464, 465, 466, 503, 506, 516, 523, 526, 532, 546, 565, 606, 612, 624, 627, 631, 632, 654, 662,
  664, 703, 712, 723, 731, 732, 734, 743, 754,
];
const MODES = ["fm", "usb", "lsb", "am"];
/** The usual repeater offset in MHz where a frequency is. */
const usualOffset = (hz: number) => (hz >= 420e6 ? 5 : hz >= 144e6 ? 0.6 : hz >= 50e6 ? 1 : 0.1);
const mhz = (hz: number) => (hz / 1e6).toFixed(hz % 1000 ? 5 : 3);

interface Form {
  id: number;
  name: string;
  rx: string;
  mode: string;
  duplex: "simplex" | "plus" | "minus" | "split";
  offset: string;
  tx: string;
  tone: string;
  tone_dhz: number;
  dcs_code: number;
  notes: string;
}

function toForm(f: SavedFrequency): Form {
  const diff = f.tx_hz === null ? 0 : f.tx_hz - f.rx_hz;
  // A usual offset reads as plus or minus; anything else as a split.
  const usual = Math.abs(diff) === Math.round(usualOffset(f.rx_hz) * 1e6);
  return {
    id: f.id, name: f.name, rx: mhz(f.rx_hz), mode: f.mode,
    duplex: f.tx_hz === null ? "simplex" : usual ? (diff > 0 ? "plus" : "minus") : "split",
    offset: f.tx_hz === null ? "" : String(Math.abs(diff) / 1e6),
    tx: f.tx_hz === null ? "" : mhz(f.tx_hz),
    tone: f.tone, tone_dhz: f.tone_dhz || 1000, dcs_code: f.dcs_code || 23, notes: f.notes,
  };
}

function fromForm(f: Form): SavedFrequency {
  const rx_hz = Math.round(Number(f.rx) * 1e6) || 0;
  const offset = Math.round((Number(f.offset) || usualOffset(rx_hz)) * 1e6);
  const fm = f.mode === "fm";
  const tx_hz = !fm || f.duplex === "simplex" ? null
    : f.duplex === "split" ? Math.round(Number(f.tx) * 1e6) || 0
    : rx_hz + (f.duplex === "plus" ? offset : -offset);
  return {
    id: f.id, name: f.name, rx_hz, mode: f.mode, tx_hz,
    tone: fm ? f.tone : "off", tone_dhz: f.tone_dhz, dcs_code: f.dcs_code, notes: f.notes,
  };
}

const describe = (f: SavedFrequency) => {
  const parts = [f.mode.toUpperCase()];
  if (f.tx_hz !== null) {
    const diff = f.tx_hz - f.rx_hz;
    parts.push(`${diff > 0 ? "+" : "−"}${(Math.abs(diff) / 1e6).toFixed(3).replace(/\.?0+$/, "")}`);
  }
  if (f.tone === "encode") parts.push(`T ${(f.tone_dhz / 10).toFixed(1)}`);
  if (f.tone === "squelch") parts.push(`TSQL ${(f.tone_dhz / 10).toFixed(1)}`);
  if (f.tone.startsWith("dcs")) parts.push(`DCS ${String(f.dcs_code).padStart(3, "0")}`);
  return parts.join(" · ");
};

/** The stored list, and a way to change it. */
function useFrequencies() {
  const [list, setList] = useState<SavedFrequency[]>([]);
  const [problem, setProblem] = useState("");
  const run = (command: Command) =>
    send(command)
      .then((r) => {
        if (r.type === "frequencies") setList(r.data);
        setProblem("");
        return true;
      })
      .catch((e) => {
        setProblem(message(e));
        return false;
      });
  useEffect(() => void run({ type: "list_frequencies" }), []);
  return { list, problem, setProblem, run };
}

const matches = (f: SavedFrequency, query: string) =>
  `${f.name} ${mhz(f.rx_hz)} ${f.notes}`.toLowerCase().includes(query.toLowerCase());

/** On the voice screens: one click tunes. Adding and editing are in Settings. */
export default function SavedFrequencies({ snap, dialHz, onPickWithoutRadio, onManage }: {
  snap: Snapshot;
  dialHz: number;
  /** With no radio to tune, the app's own frequency and mode follow. */
  onPickWithoutRadio: (hz: number, mode: string) => void;
  onManage: () => void;
}) {
  const { list, problem, run } = useFrequencies();
  const [query, setQuery] = useState("");
  const rig = !!snap.rig?.connected;
  const recall = (f: SavedFrequency) => {
    if (rig) void run({ type: "recall_frequency", id: f.id });
    else onPickWithoutRadio(f.rx_hz, f.mode);
  };
  const shown = list.filter((f) => matches(f, query));
  return (
    <section className="saved" aria-label="Saved frequencies">
      <div className="row head">
        <h3>Saved frequencies</h3>
        {list.length > 8 && <input aria-label="Find a saved frequency" placeholder="Find" value={query} onChange={(e) => setQuery(e.target.value)} />}
        <button type="button" onClick={onManage}><Icon name="edit" />Add or edit…</button>
      </div>
      {problem && <p className="warn" role="status">{problem}</p>}
      {shown.length > 0 ? (
        <ul>
          {shown.map((f) => (
            <li key={f.id} className={f.rx_hz === dialHz ? "on" : ""}>
              <button type="button" className="recall" title={`${rig ? "Tune the radio" : "Set the frequency"}${f.notes ? `: ${f.notes}` : ""}`} onClick={() => recall(f)}>
                <strong>{f.name}</strong>
                <span className="mono">{mhz(f.rx_hz)}</span>
                <span className="muted">{describe(f)}</span>
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="muted">{list.length ? "Nothing matches." : "None saved yet."}</p>
      )}
    </section>
  );
}

/** In Settings: add, edit and delete. */
export function FrequencySettings({ dialHz }: {
  /** Where the station is tuned, to start a new entry from. */
  dialHz: number;
}) {
  const { list, problem, setProblem, run } = useFrequencies();
  const [form, setForm] = useState<Form | null>(null);
  const [query, setQuery] = useState("");

  const add = (hz: number) => {
    setProblem("");
    setForm({
      id: 0, name: "", rx: hz ? mhz(hz) : "", mode: !hz || hz >= 29.5e6 ? "fm" : "usb", duplex: "simplex", offset: "", tx: "",
      tone: "off", tone_dhz: 1000, dcs_code: 23, notes: "",
    });
  };
  const set = (patch: Partial<Form>) => form && setForm({ ...form, ...patch });
  const shown = list.filter((f) => matches(f, query));
  const preview = form ? fromForm(form) : null;

  return (
    <div className="card saved">
      <h2><Icon name="radio" size={20} />Saved frequencies</h2>
      <p className="hint">Channels and repeaters. They appear on the Voice screens, where one click tunes the radio.</p>
      <div className="row head">
        <button type="button" onClick={() => add(0)}><Icon name="plus" />Add</button>
        {dialHz > 0 && <button type="button" onClick={() => add(dialHz)}><Icon name="plus" />Add current ({mhz(dialHz)})</button>}
        {list.length > 8 && <input aria-label="Find a saved frequency" placeholder="Find" value={query} onChange={(e) => setQuery(e.target.value)} />}
      </div>
      {form && (
        <form className="savedform" onSubmit={(e) => {
          e.preventDefault();
          void run({ type: "save_frequency", entry: fromForm(form) }).then((ok) => ok && setForm(null));
        }}>
          <label className="wide">Name <input value={form.name} maxLength={60} autoFocus placeholder="e.g. Club repeater" onChange={(e) => set({ name: e.target.value })} /></label>
          <label>Receive MHz <input inputMode="decimal" value={form.rx} onChange={(e) => {
            // Typing a VHF or UHF frequency into a new entry means FM.
            const above = Number(e.target.value) >= 29.5 && Number(form.rx || 0) < 29.5;
            set({ rx: e.target.value, ...(form.id === 0 && above ? { mode: "fm" } : {}) });
          }} /></label>
          <label>Mode <select value={form.mode} onChange={(e) => set({ mode: e.target.value })}>
            {MODES.map((m) => <option key={m} value={m}>{m.toUpperCase()}</option>)}
          </select></label>
          {form.mode === "fm" && (<>
            <label>Repeater <select value={form.duplex} onChange={(e) => set({ duplex: e.target.value as Form["duplex"] })}>
              <option value="simplex">Simplex</option>
              <option value="minus">Minus (−)</option>
              <option value="plus">Plus (+)</option>
              <option value="split">Split (enter transmit)</option>
            </select></label>
            {(form.duplex === "plus" || form.duplex === "minus") && (
              <label>Offset MHz <input inputMode="decimal" value={form.offset}
                placeholder={String(usualOffset(Number(form.rx) * 1e6 || 0))} onChange={(e) => set({ offset: e.target.value })} /></label>
            )}
            {form.duplex === "split" && (
              <label>Transmit MHz <input inputMode="decimal" value={form.tx} onChange={(e) => set({ tx: e.target.value })} /></label>
            )}
            <label>Tone <select value={form.tone} onChange={(e) => set({ tone: e.target.value })}>
              <option value="off">Off</option>
              <option value="encode">CTCSS, send</option>
              <option value="squelch">CTCSS, send and receive</option>
              <option value="dcs-squelch">DCS, send and receive</option>
              <option value="dcs-encode">DCS, send only</option>
            </select></label>
            {(form.tone === "encode" || form.tone === "squelch") && (
              <label>CTCSS Hz <select value={form.tone_dhz} onChange={(e) => set({ tone_dhz: +e.target.value })}>
                {CTCSS.map((t) => <option key={t} value={t}>{(t / 10).toFixed(1)}</option>)}
              </select></label>
            )}
            {form.tone.startsWith("dcs") && (
              <label>DCS code <select value={form.dcs_code} onChange={(e) => set({ dcs_code: +e.target.value })}>
                {DCS.map((c) => <option key={c} value={c}>{String(c).padStart(3, "0")}</option>)}
              </select></label>
            )}
          </>)}
          <label className="wide">Notes <input value={form.notes} maxLength={200} onChange={(e) => set({ notes: e.target.value })} /></label>
          <div className="row wide">
            <button type="submit" className="primary" disabled={!form.name.trim() || !(Number(form.rx) > 0)}><Icon name="check" />Save</button>
            <button type="button" onClick={() => setForm(null)}>Cancel</button>
            {preview?.tx_hz != null && preview.tx_hz > 0 && <span className="muted mono">Transmits on {mhz(preview.tx_hz)}</span>}
          </div>
        </form>
      )}

      {problem && <p className="warn" role="status">{problem}</p>}
      {shown.length > 0 ? (
        <table>
          <thead><tr><th>Name</th><th>Receive</th><th>Settings</th><th>Notes</th><th></th></tr></thead>
          <tbody>
            {shown.map((f) => (
              <tr key={f.id}>
                <td>{f.name}</td>
                <td className="mono">{mhz(f.rx_hz)}</td>
                <td>{describe(f)}</td>
                <td className="muted">{f.notes}</td>
                <td>
                  <button type="button" aria-label={`Edit ${f.name}`} onClick={() => {
                    setProblem("");
                    setForm(toForm(f));
                  }}><Icon name="edit" /></button>
                  <button type="button" className="danger" aria-label={`Delete ${f.name}`} onClick={() => {
                    if (confirm(`Delete ${f.name}?`)) void run({ type: "delete_frequency", id: f.id });
                  }}><Icon name="trash" /></button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : (
        !form && <p className="muted">{list.length ? "Nothing matches." : "None yet."}</p>
      )}
    </div>
  );
}
