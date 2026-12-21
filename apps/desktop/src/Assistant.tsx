import { useCallback, useEffect, useState } from "react";
import type { LocalAiRequest } from "../../../packages/contracts/generated/LocalAiRequest";
import type { LocalAiSettings } from "../../../packages/contracts/generated/LocalAiSettings";
import type { LocalAiStatus } from "../../../packages/contracts/generated/LocalAiStatus";
import { message, send } from "./api";
import Icon from "./icons";

export default function Assistant() {
  const [status, setStatus] = useState<LocalAiStatus | null>(null);
  const [draft, setDraft] = useState<LocalAiSettings | null>(null);
  const [question, setQuestion] = useState("");
  const [practice, setPractice] = useState(false);
  const [problem, setProblem] = useState("");
  const ask = useCallback(async (request: LocalAiRequest) => {
    try {
      const r = await send({ type: "local_ai", request });
      if (r.type === "local_ai") setStatus(r.data);
      return true;
    } catch (e) {
      setProblem(message(e));
      return false;
    }
  }, []);
  const act = (request: LocalAiRequest) => {
    setProblem("");
    return ask(request);
  };
  useEffect(() => void ask({ do: "status" }), [ask]);
  const busy = !!status?.busy;
  useEffect(() => {
    if (!busy) return;
    const id = setInterval(() => void ask({ do: "status" }), 500);
    return () => clearInterval(id);
  }, [busy, ask]);
  if (!status) return <p role="status" className="warn">{problem || "Loading…"}</p>;
  const settings = draft ?? status.settings;
  const on = status.settings.enabled;
  const ready = on && !!status.settings.model && !busy;
  const configure = async (next: LocalAiSettings) => {
    if (await act({ do: "configure", settings: next })) setDraft(null);
    else setDraft(next);
  };
  return (
    <>
      <p role="status" className="warn">{problem || status.error}</p>
      <div className="card">
        <h2>Local assistant</h2>
        <p className="hint">
          Optional. Uses your own Ollama server, on this computer or your network, and nothing else. It reads the installed documents and,
          when you ask, log totals (no notes or names). It cannot operate the radio or anything else.
        </p>
        <div className="switches">
          <label>Assistant on<input type="checkbox" checked={on}
            onChange={(e) => void configure({ ...settings, enabled: e.target.checked })} /></label>
        </div>
        <form onSubmit={(e) => {
          e.preventDefault();
          void configure(settings);
        }}>
          <div className="fields">
            <label>Ollama address (this computer or your network)
              <input value={settings.address} onChange={(e) => setDraft({ ...settings, address: e.target.value })} /></label>
            <label>Model
              <input list="ai-models" value={settings.model} placeholder="A model you have installed"
                onChange={(e) => setDraft({ ...settings, model: e.target.value })} /></label>
            <datalist id="ai-models">{status.models.map((m) => <option key={m} value={m} />)}</datalist>
          </div>
          <div className="actions">
            <button className="primary" type="submit" disabled={!draft}><Icon name="save" />Save assistant settings</button>
            <button type="button" disabled={!on || busy} onClick={() => void act({ do: "list_models" })}>
              <Icon name="refresh" />List installed models
            </button>
            {status.models.length > 0 && <span className="muted">{status.models.join(", ")}</span>}
          </div>
        </form>
      </div>
      <div className="card">
        <h2>Ask the manuals</h2>
        <form className="row wrap" onSubmit={(e) => {
          e.preventDefault();
          void act({ do: "ask", question });
        }}>
          <input aria-label="Question about the manuals" placeholder="Question" maxLength={500} value={question}
            onChange={(e) => setQuestion(e.target.value)} />
          <button type="button" disabled={!question.trim() || busy} onClick={() => void act({ do: "search", query: question })}>
            Search documents
          </button>
          <button type="submit" disabled={!ready || !question.trim()}>Ask the model</button>
        </form>
        <div className="actions">
          <select aria-label="Logbook to summarize" value={practice ? "practice" : "live"}
            onChange={(e) => setPractice(e.target.value === "practice")}>
            <option value="live">Live log</option>
            <option value="practice">Practice log</option>
          </select>
          <button disabled={!ready} onClick={() => void act({ do: "summarise_log", practice })}>Summarize log</button>
          {busy && <><span className="muted" role="status">Waiting for the model…</span>
            <button onClick={() => void act({ do: "cancel" })}><Icon name="close" />Cancel</button></>}
        </div>
        {status.answer && (<>
          <h3>Answer to: {status.question}</h3>
          <p className="hint">Written by a model and may be wrong. Check it against the passages or totals below.</p>
          <p style={{ whiteSpace: "pre-wrap" }}>{status.answer}</p>
        </>)}
        {status.log_totals && <pre>{status.log_totals}</pre>}
        {status.citations.length > 0 && (<>
          <h3>Passages from the documents</h3>
          <ol>
            {status.citations.map((c, i) => (
              <li key={i}>
                <details>
                  <summary>{c.document}, {c.heading || "introduction"}</summary>
                  <p style={{ whiteSpace: "pre-wrap" }}>{c.excerpt}</p>
                </details>
              </li>
            ))}
          </ol>
        </>)}
      </div>
    </>
  );
}
