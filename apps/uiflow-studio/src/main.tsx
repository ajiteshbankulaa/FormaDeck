import { Component, StrictMode, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./index.css";
import { EdgeDrawerWindow } from "./overlays/EdgeDrawerWindow";
import { PetOverlayWindow } from "./overlays/PetOverlayWindow";
import { PopoutOrchestratorWindow } from "./overlays/PopoutOrchestratorWindow";
import { WindowSkinOverlayWindow } from "./overlays/WindowSkinOverlayWindow";

interface ErrorBoundaryState {
  error: Error | null;
}

class StudioErrorBoundary extends Component<{ children: ReactNode }, ErrorBoundaryState> {
  state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  render() {
    if (this.state.error) {
      return (
        <div className="flex min-h-screen items-center justify-center bg-[#0b0d11] p-6 text-[#e6edf3]">
          <div className="max-w-md space-y-3 rounded-2xl border border-white/10 bg-[#12151c] p-6 shadow-2xl">
            <h1 className="text-base font-semibold">FormaDeck Studio hit an error</h1>
            <p className="font-mono text-xs text-[#ff8f8f]">
              {this.state.error.message || "Unexpected rendering error."}
            </p>
            <button
              type="button"
              onClick={() => window.location.reload()}
              className="rounded-lg bg-[#7c8cff] px-3.5 py-1.5 text-xs font-semibold text-[#0b0d11] hover:brightness-110"
            >
              Reload Studio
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
  if (hash === "#overlay-pet") {
    return <PetOverlayWindow />;
  }
  if (hash === "#overlay-drawer") {
    return <EdgeDrawerWindow />;
  }
  if (hash === "#overlay-popout") {
    return <PopoutOrchestratorWindow />;
  }
  if (hash === "#overlay-window-skin") {
    return <WindowSkinOverlayWindow />;
  }
  return <App />;
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <StudioErrorBoundary>
      <Root />
    </StudioErrorBoundary>
  </StrictMode>,
);
