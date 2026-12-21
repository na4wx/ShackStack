import { createRoot } from "react-dom/client";
import { desktop, loadStation, remoteStation } from "./api";
import App from "./App";
import { rememberWindow } from "./geometry";
import { PREF, pref } from "./prefs";
import { StationChooser } from "./StationChooser";
import "./styles.css";

// The status bar already says when the station service cannot be reached; screens
// that asked in the meantime ask again, so there is nothing more to report.
window.addEventListener("unhandledrejection", (e) => {
  if ((e.reason as { code?: string } | null)?.code === "unreachable") e.preventDefault();
});

const root = createRoot(document.getElementById("root")!);

// The desktop app asks which station to run when the last session ran another computer's.
void (async () => {
  await loadStation().catch(() => {});
  const ask = desktop && remoteStation() === null && ["remote", "ask"].includes(pref(PREF.station));
  root.render(ask ? <StationChooser onDone={() => root.render(<App />)} /> : <App />);
})();

if (desktop) void rememberWindow();
