import { describe, expect, it } from "vitest";
import { createInitialState } from "../lib/packs";
import { studioReducer } from "./reducer";

describe("studioReducer", () => {
  it("switches aesthetics and navigation layouts", () => {
    let state = createInitialState();
    state = studioReducer(state, { type: "setAesthetic", aesthetic: "paper" });
    state = studioReducer(state, { type: "setNavLayout", navLayout: "topbar" });
    expect(state.aesthetic).toBe("paper");
    expect(state.navLayout).toBe("topbar");
  });

  it("applies a pack and undoes back to the previous pack", () => {
    let state = createInitialState();
    expect(state.activePackId).toBe("cyberdeck-kuro");

    state = studioReducer(state, { type: "applyPack", packId: "cozy-matcha" });
    expect(state.activePackId).toBe("cozy-matcha");
    expect(state.history.length).toBe(1);

    state = studioReducer(state, { type: "undoApply" });
    expect(state.activePackId).toBe("cyberdeck-kuro");
    expect(state.history.length).toBe(0);
  });

  it("saves edited draft as a custom pack", () => {
    let state = createInitialState();
    state = studioReducer(state, { type: "updateDraftToken", key: "accent", value: "#ff00aa" });
    state = studioReducer(state, { type: "saveDraftAsPack", name: "Neon Test" });
    const created = state.packs.find((p) => p.id === "neon-test");
    expect(created).toBeDefined();
    expect(created?.tokens.accent).toBe("#ff00aa");
  });

  it("supports companion presets and independent toggles", () => {
    let state = createInitialState();
    expect(state.companion.characterEnabled).toBe(false);
    expect(state.companion.edgeDrawerEnabled).toBe(true);

    state = studioReducer(state, { type: "setCompanionPreset", preset: "character" });
    expect(state.companion.characterEnabled).toBe(true);
    expect(state.companion.edgeDrawerEnabled).toBe(false);

    state = studioReducer(state, { type: "setCompanionPreset", preset: "both" });
    expect(state.companion.characterEnabled).toBe(true);
    expect(state.companion.edgeDrawerEnabled).toBe(true);

    state = studioReducer(state, { type: "setCompanionPreset", preset: "off" });
    expect(state.companion.characterEnabled).toBe(false);
    expect(state.companion.edgeDrawerEnabled).toBe(false);
  });

  it("adds, tests, and deletes customizable companion behaviors", () => {
    let state = createInitialState();
    const initialCount = state.companion.behaviors.length;
    state = studioReducer(state, {
      type: "addBehavior",
      behavior: {
        id: "beh-custom",
        enabled: true,
        source: "terminals",
        trigger: "Lint clean",
        targetState: "success",
        bubbleText: "Zero lint issues!",
        chime: true,
        notifyDrawer: true,
      },
    });
    expect(state.companion.behaviors.length).toBe(initialCount + 1);

    state = studioReducer(state, { type: "testBehavior", id: "beh-custom" });
    expect(state.companion.state).toBe("success");
    expect(state.companion.statusText).toBe("Zero lint issues!");
    expect(state.notifications[0]?.message).toBe("Zero lint issues!");

    state = studioReducer(state, { type: "deleteBehavior", id: "beh-custom" });
    expect(state.companion.behaviors.length).toBe(initialCount);
  });

  it("resolves agent escalations inside the edge drawer", () => {
    let state = createInitialState();
    const esc = state.escalations[0]!;
    state = studioReducer(state, { type: "resolveEscalation", id: esc.id, approved: true });
    expect(state.escalations.length).toBe(0);
    expect(state.companion.state).toBe("working");
    expect(state.notifications[0]?.message).toContain("Approved:");
  });

  it("customizes edge drawer style, width, trigger, and visible modules", () => {
    let state = createInitialState();
    state = studioReducer(state, {
      type: "patchCompanion",
      patch: {
        edgeStyle: "strip",
        edgeWidth: 420,
        edgeExpandMode: "click",
        edgeModules: { ...state.companion.edgeModules, docker: false },
      },
    });
    expect(state.companion.edgeStyle).toBe("strip");
    expect(state.companion.edgeWidth).toBe(420);
    expect(state.companion.edgeExpandMode).toBe("click");
    expect(state.companion.edgeModules.docker).toBe(false);
    expect(state.companion.edgeModules.antigravity).toBe(true);
  });

  it("manages live skin preview and aesthetic skin override", () => {
    let state = createInitialState();
    expect(state.linkStudioSkin).toBe(true);
    expect(state.previewSkinPackId).toBeNull();

    state = studioReducer(state, { type: "setPreviewSkin", packId: "night-city-hud" });
    expect(state.previewSkinPackId).toBe("night-city-hud");

    state = studioReducer(state, { type: "setAesthetic", aesthetic: "paper" });
    expect(state.aesthetic).toBe("paper");
    expect(state.linkStudioSkin).toBe(false);
    expect(state.previewSkinPackId).toBeNull();

    state = studioReducer(state, { type: "applyPack", packId: "underground-8bit" });
    expect(state.activePackId).toBe("underground-8bit");
    expect(state.linkStudioSkin).toBe(true);
    expect(state.previewSkinPackId).toBeNull();
  });
});
