//! FormaDeck Control Plane (`uiflow-control`) — owned by Agent E in Wave 1.
//!
//! Enforces Ed25519-signed HOOTL org policies, SHA-256 hash-chained audit logs,
//! escalation transports, and the local `axum` control API.

pub mod api;
pub mod audit;
pub mod escalation;
pub mod policy;

pub use api::build_router;
pub use audit::AuditService;
pub use escalation::LocalEscalationStub;
pub use policy::SignedPolicyEvaluator;
