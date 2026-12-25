import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { App } from "./App";

describe("FormaDeck Studio Wave 0 Shell", () => {
  it("renders title and all three capability tiers", () => {
    const html = renderToStaticMarkup(<App />);
    expect(html).toContain("FormaDeck Studio");
    expect(html).toContain("L1_THEME");
    expect(html).toContain("L2_WORKFLOW");
    expect(html).toContain("L3_SHIM");
  });
});
