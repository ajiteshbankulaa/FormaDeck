//! FormaDeck Application (`uiflow-app`).

use uiflow_adapters::AdapterBundle;

/// Return a concise status snapshot for CLI diagnostics.
pub fn workspace_status() -> serde_json::Value {
    let adapters = AdapterBundle::discover_all();
    serde_json::json!({
        "product": "FormaDeck",
        "crate_namespace": "uiflow-*",
        "version": env!("CARGO_PKG_VERSION"),
        "schema_version": uiflow_core::SCHEMA_VERSION_V1,
        "adapters_detected": adapters.total_count()
    })
}
