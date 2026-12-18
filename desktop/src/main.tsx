import React from "react";
import ReactDOM from "react-dom/client";
import "@blocknote/core/fonts/inter.css";
import "@blocknote/mantine/style.css";
import "./styles.css";
import App from "./App";
import ErrorBoundary from "./components/ErrorBoundary";
import { api } from "./api";
import { applyTheme, storedTheme } from "./theme";

applyTheme(storedTheme());

window.addEventListener("error", (e) => api.logError(`window error: ${e.error?.stack ?? e.message}`).catch(() => {}));
window.addEventListener("unhandledrejection", (e) =>
  api.logError(`unhandled rejection: ${e.reason?.stack ?? e.reason}`).catch(() => {}),
);

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </React.StrictMode>,
);
