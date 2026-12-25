//! Agent-first MCP server (stdio + Streamable HTTP) exposing FormaDeck
//! resources and tools. Agents can never self-approve L3 shims or override an
//! active org policy.

pub mod leases;
pub mod protocol;
pub mod resources;
pub mod server;
pub mod skills;
pub mod state;
pub mod swarm;
pub mod tools;

pub use leases::{LeaseConflict, LeaseOutcome, PathLease, PathLeaseManager};
pub use protocol::{JsonRpcRequest, RpcError};
pub use resources::{
    RESOURCE_POLICY_ACTIVE, RESOURCE_SKILLS_INSTALLED, RESOURCE_SWARM_TOPOLOGY,
    RESOURCE_WORKSPACE_CONTEXT,
};
pub use server::{http_router, McpServer, MCP_HTTP_PATH, MCP_SESSION_HEADER};
pub use skills::{EquippedSkill, SkillRegistry, SkillSpec};
pub use state::{ControlPlane, VisualSignal, VisualSignalState};
pub use swarm::{AgentRegistration, RegisterSpec, SwarmRegistry, SwarmTopology};
pub use tools::{call_tool, tool_definitions, ToolResult, TOOL_NAMES};
