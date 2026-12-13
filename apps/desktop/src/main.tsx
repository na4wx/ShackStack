import { createRoot } from "react-dom/client";
import { desktop } from "./api";
import App from "./App";
import { rememberWindow } from "./geometry";
import "./styles.css";

// The status bar already says when the station service cannot be reached; screens
// that asked in the meantime ask again, so there is nothing more to report.
window.addEventListener("unhandledrejection", (e) => {
  if ((e.reason as { code?: string } | null)?.code === "unreachable") e.preventDefault();
});

createRoot(document.getElementById("root")!).render(<App />);

if (desktop) void rememberWindow();
