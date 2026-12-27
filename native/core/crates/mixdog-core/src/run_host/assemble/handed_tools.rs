//! A session's tools as an agent that runs its turns outside Mixdog's loop is listed them: the
//! definitions a request of the session would send. A call of one runs in the turn that made it
//! ([`crate::run_host::factory::OutsideTurn::calls`]).

use mixdog_core_agents::agents::AgentDefinitions;
use mixdog_core_api::domain::provider::ToolDefinition;
use mixdog_store::agent_mode::is_agent_owner;
use mixdog_store::agent_mode::session_mode_of;

use super::*;
use crate::run_host::next_request_source::NextRequestSource;
use crate::run_host::workflow_surface::catalog::sub_agent_roles;

pub struct HandedTools {
    next: Arc<NextRequestSource>,
}

fn closed(thread: &ThreadId) -> String {
    format!("session {} is not running", thread.as_str())
}

impl HandedTools {
    /// `next` is the turn path's own source (bound to the directory and the assembly).
    pub fn new(next: Arc<NextRequestSource>) -> Self {
        Self { next }
    }

    /// The tool definitions a request of `thread` would send now, on its live header and surface. A session whose
    /// provider has no deferred loading of its own is a bridge session: its directly defined tools, `load_tool` and
    /// `call_tool`.
    pub async fn definitions(&self, thread: &ThreadId) -> Result<Vec<ToolDefinition>, String> {
        let (directory, parts) = self.next.bound().ok_or_else(|| closed(thread))?;
        let handle = directory.upgrade().and_then(|directory| directory.handle(thread)).ok_or_else(|| closed(thread))?;
        let header = handle.live_header().header();
        let surface = handle.surface().borrow().clone();
        parts.tool_definitions(thread, &header, &surface).await
    }

    /// [`Self::definitions`] for a session that is handed the delegation tool alone: none for a session that may not
    /// delegate, which is a bot session and a session an agent owns. The tool names the roles of `agents`.
    pub async fn delegation_definitions(&self, thread: &ThreadId, agents: &AgentDefinitions) -> Result<Vec<ToolDefinition>, String> {
        let (directory, _) = self.next.bound().ok_or_else(|| closed(thread))?;
        let handle = directory.upgrade().and_then(|directory| directory.handle(thread)).ok_or_else(|| closed(thread))?;
        let header = handle.live_header().header();
        if !may_delegate(&header) {
            return Ok(Vec::new());
        }
        let tools = self.definitions(thread).await?;
        Ok(with_roles(tools, &sub_agent_roles(agents).await.map_err(|error| error.0)?))
    }
}

/// Whether the session of `header` may be handed the delegation tool: not a bot session and not a session an agent owns.
fn may_delegate(header: &serde_json::Map<String, serde_json::Value>) -> bool {
    !is_agent_owner(header) && session_mode_of(header) != "agent"
}

/// `tools` with the role ids listed on the delegation tool: an agent that is not sent the Lead's prompt learns them nowhere else.
fn with_roles(mut tools: Vec<ToolDefinition>, roles: &str) -> Vec<ToolDefinition> {
    if !roles.is_empty() {
        for tool in tools.iter_mut().filter(|tool| tool.name == "agent") {
            tool.description.push_str("\n\nRole ids for `agent`:\n");
            tool.description.push_str(roles);
        }
    }
    tools
}

#[cfg(test)]
mod delegation_tests {
    use serde_json::json;

    use super::ToolDefinition;
    use super::may_delegate;
    use super::with_roles;

    #[test]
    fn the_delegation_tool_names_the_roles_a_spawn_takes() {
        let tool = |name: &str| ToolDefinition { name: name.to_owned(), description: "Does it.".to_owned(), input_schema: json!({}), defer_loading: false, freeform: None };
        let listed = with_roles(vec![tool("agent"), tool("read")], "- Reviewer (reviewer): checks");
        assert!(listed[0].description.starts_with("Does it."), "{}", listed[0].description);
        assert!(listed[0].description.ends_with("- Reviewer (reviewer): checks"), "{}", listed[0].description);
        assert_eq!(listed[1].description, "Does it.");
        assert_eq!(with_roles(vec![tool("agent")], "")[0].description, "Does it.");
    }

    #[test]
    fn only_a_session_that_is_no_bots_and_no_agents_own_may_delegate() {
        for (header, may) in [
            (json!({ "id": "sess_1" }), true),
            (json!({ "id": "sess_1", "sessionMode": "coding" }), true),
            (json!({ "id": "sess_1", "sessionMode": "agent" }), false),
            (json!({ "id": "sess_1", "owner": "agent" }), false),
            (json!({ "id": "sess_home_claude" }), false),
            (json!({ "id": "sess_rmem_abcdef_claude" }), false),
        ] {
            assert_eq!(may_delegate(header.as_object().expect("a header")), may, "{header}");
        }
    }
}
