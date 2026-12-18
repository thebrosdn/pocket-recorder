import { Component, ReactNode } from "react";
import { api } from "../api";

/** Shows what went wrong instead of a blank window, and logs it. */
export default class ErrorBoundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  state = { error: null as Error | null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: { componentStack?: string | null }) {
    api.logError(`${error.stack ?? error}\n${info.componentStack ?? ""}`).catch(() => {});
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return (
      <div className="mx-auto max-w-2xl p-12">
        <h1 className="text-xl font-semibold text-stone-900">Something went wrong on this screen</h1>
        <p className="mt-2 text-sm text-stone-600">
          Your library is safe. The details below are saved in the log file in your library folder.
        </p>
        <pre className="mt-4 max-h-80 overflow-auto rounded-lg bg-stone-100 p-3 text-xs text-stone-700 whitespace-pre-wrap">
          {String(error.stack ?? error)}
        </pre>
        <button className="btn mt-4" onClick={() => location.reload()}>
          Reload
        </button>
      </div>
    );
  }
}
