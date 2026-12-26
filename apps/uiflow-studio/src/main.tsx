import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./index.css";
import { EdgeDrawerWindow } from "./overlays/EdgeDrawerWindow";
import { PetOverlayWindow } from "./overlays/PetOverlayWindow";

function Root() {
  const hash = typeof window !== "undefined" ? window.location.hash : "";
  if (hash === "#overlay-pet") {
    return <PetOverlayWindow />;
  }
  if (hash === "#overlay-drawer") {
    return <EdgeDrawerWindow />;
  }
  return <App />;
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Root />
  </StrictMode>,
);
