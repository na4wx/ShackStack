import { useRef, useState } from "react";
import { message, send } from "./api";

/** A print preview of QSL cards for the contacts listed. */
export default function QslCards({ ids, practice }: { ids: number[]; practice: boolean }) {
  const [page, setPage] = useState<{ path: string; text: string } | null>(null);
  const [text, setText] = useState("Thanks for the contact");
  const [status, setStatus] = useState("");
  const frame = useRef<HTMLIFrameElement>(null);

  const make = () =>
    send({ type: "export_qsl_cards", ids, message: text, practice })
      .then((r) => {
        if (r.type !== "export") return;
        setPage(r.data);
        setStatus(`Also written to ${r.data.path}; a browser can print that file.`);
      })
      .catch((e) => setStatus(message(e)));

  return (
    <details className="logtools">
      <summary>Print QSL cards</summary>
      <div className="row wrap">
        <input aria-label="Card message" size={32} maxLength={80} value={text} onChange={(e) => setText(e.target.value)} />
        <button disabled={!ids.length || ids.length > 200} title="One card for each contact listed below (search to narrow them)"
          onClick={() => void make()}>
          Make {ids.length} cards
        </button>
        {page && <button onClick={() => frame.current?.contentWindow?.print()}>Print</button>}
        {page && <button onClick={() => { setPage(null); setStatus(""); }}>Close preview</button>}
      </div>
      <p role="status" className="muted">{status}</p>
      {page && <iframe ref={frame} title="QSL card preview" className="qslpreview" sandbox="allow-same-origin allow-modals" srcDoc={page.text} />}
    </details>
  );
}
