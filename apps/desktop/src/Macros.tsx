import { useState } from "react";
import type { Macro } from "../../../packages/contracts/generated/Macro";
import { message, send } from "./api";
import Icon from "./icons";

/** Changes the text behind the macro buttons (F1 to F9). */
export default function MacroEditor({ macros, saved, close }: {
  macros: Macro[];
  saved: (macros: Macro[]) => void;
  close: () => void;
}) {
  const [list, setList] = useState(macros);
  const [problem, setProblem] = useState("");
  const change = (i: number, patch: Partial<Macro>) => setList(list.map((m, j) => (j === i ? { ...m, ...patch } : m)));
  return (
    <form className="macro-editor" onSubmit={(e) => {
      e.preventDefault();
      void send({ type: "save_macros", macros: list.filter((m) => m.label.trim() && m.template.trim()) })
        .then((r) => {
          if (r.type !== "macros") return;
          saved(r.data);
          close();
        })
        .catch((x) => setProblem(message(x)));
    }}>
      {list.map((m, i) => (
        <div className="row" key={i}>
          <input aria-label={`Name of macro ${i + 1}`} size={10} maxLength={20} value={m.label} onChange={(e) => change(i, { label: e.target.value })} />
          <input aria-label={`Text of macro ${i + 1}`} className="grow" maxLength={500} value={m.template} onChange={(e) => change(i, { template: e.target.value })} />
          <button type="button" aria-label={`Delete macro ${i + 1}`} onClick={() => setList(list.filter((_, j) => j !== i))}><Icon name="trash" /></button>
        </div>
      ))}
      <p className="muted">&lt;MYCALL&gt; &lt;MYGRID&gt; &lt;CALL&gt; &lt;RST&gt; &lt;SERIAL&gt; &lt;EXCH&gt; are filled in when you use the macro.</p>
      <div className="row">
        <button type="button" onClick={() => setList([...list, { label: "", template: "" }])}><Icon name="plus" />Add</button>
        <button type="submit" className="primary">Save</button>
        <button type="button" onClick={close}>Cancel</button>
        {problem && <span className="warn" role="status">{problem}</span>}
      </div>
    </form>
  );
}
