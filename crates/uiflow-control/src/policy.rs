use uiflow_core::{
    BoxFuture, CapabilityTier, CoreResult, OrgPolicy, OssDefaultPolicyEvaluator, PolicyDecision,
    PolicyEvaluator,
};

/// Stub signed org-policy evaluator to be expanded by Agent E (`wave1/agent-e-control`).
#[derive(Debug, Default, Clone)]
pub struct SignedPolicyEvaluator {
    pub active_policy: Option<OrgPolicy>,
}

impl SignedPolicyEvaluator {
    pub fn new(active_policy: Option<OrgPolicy>) -> Self {
        Self { active_policy }
    }
}

impl PolicyEvaluator for SignedPolicyEvaluator {
    fn evaluate(
        &self,
        action: &str,
        target: &str,
        tier: CapabilityTier,
    ) -> BoxFuture<'_, CoreResult<PolicyDecision>> {
        OssDefaultPolicyEvaluator.evaluate(action, target, tier)
    }
}
