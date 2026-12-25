export const CAPABILITY_TIERS = [
  {
    id: "L1_THEME",
    label: "Visual Layer",
    summary: "Semantic tokens, shaders, wallpapers, ergonomics, and companion placement.",
  },
  {
    id: "L2_WORKFLOW",
    label: "Declarative Automation",
    summary: "Workspace modes and event-to-action rules compiled into native agent skills.",
  },
  {
    id: "L3_SHIM",
    label: "Opt-In Shims",
    summary: "Sandboxed local commands gated by explicit opt-in and HOOTL policy.",
  },
] as const;

export function App() {
  return (
    <main className="min-h-screen bg-[#0b0f14] px-6 py-12 text-[#e6edf3]">
      <div className="mx-auto max-w-4xl space-y-8">
        <header className="space-y-3 border-b border-[#263041] pb-6">
          <div className="inline-flex items-center gap-2 rounded-full border border-[#263041] bg-[#121821] px-3 py-1 text-xs font-medium text-[#58a6ff]">
            Wave 0 &middot; Contracts Frozen &middot; v1.0.0
          </div>
          <h1 className="text-3xl font-semibold tracking-tight">FormaDeck Studio</h1>
          <p className="max-w-2xl text-sm text-[#8b949e]">
            Unified workspace theming, Avatar Model Hub companion overlays, declarative agent
            workflows, and Ed25519-signed HOOTL governance.
          </p>
        </header>

        <section className="grid gap-4 md:grid-cols-3">
          {CAPABILITY_TIERS.map((tier) => (
            <article
              key={tier.id}
              className="rounded-lg border border-[#263041] bg-[#121821] p-4"
            >
              <code className="text-xs font-semibold text-[#58a6ff]">{tier.id}</code>
              <h2 className="mt-2 text-base font-medium">{tier.label}</h2>
              <p className="mt-1 text-xs leading-relaxed text-[#8b949e]">{tier.summary}</p>
            </article>
          ))}
        </section>
      </div>
    </main>
  );
}
