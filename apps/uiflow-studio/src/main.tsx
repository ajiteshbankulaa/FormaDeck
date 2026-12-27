import { Component, StrictMode, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./index.css";
import { PopoutOrchestratorWindow } from "./overlays/PopoutOrchestratorWindow";

interface ErrorBoundaryState {
  error: Error | null;
}

class RailErrorBoundary extends Component<{ children: ReactNode }, ErrorBoundaryState> {
  state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  render() {
    if (this.state.error) {
      return (
        <div className="flex h-screen items-center justify-center bg-[#0c0f15] p-4 text-[#e6edf3]">
          <div className="w-full max-w-xs space-y-2 rounded-lg border border-white/10 bg-[#12161f] p-4 text-xs">
            <div className="font-semibold">FormaDeck hit an error</div>
            <p className="font-mono text-[11px] text-[#ff8f8f]">
              {this.state.error.message || "Unexpected rendering error."}
            </p>
            <button
              type="button"
              onClick={() => window.location.reload()}
              className="rounded bg-[#7c8cff] px-2.5 py-1 text-[11px] font-medium text-[#0b0d11]"
            >
              Reload
            </button>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}

function Root() {
  const hash = typeof window !== "undefined" ? window.location.hash : "";
  if (hash === "#popout") {
    return <PopoutOrchestratorWindow />;
  }
  return <App />;
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <RailErrorBoundary>
      <Root />
    </RailErrorBoundary>
  </StrictMode>,
);
