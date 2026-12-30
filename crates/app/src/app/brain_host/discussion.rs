use super::*;
use brain::session_store::{segments::SessionMessageRecord, StaffSessionMeta};
use norma::protocol::{KnowledgeMap, MessageIntent, Wish, WorkspaceProjectSummary};
use std::path::PathBuf;

type ContextData = (
    Vec<Wish>,
    Vec<KnowledgeMap>,
    Option<String>,
    Vec<PathBuf>,
    Vec<WorkspaceProjectSummary>,
    Vec<SessionMessageRecord>,
    bool,
);

impl crate::app::staff::workspace_state::WorkspaceStaffState {
    pub(super) fn explanation(&self) -> Option<&MessageIntent> {
        self.messages
            .iter()
            .rev()
            .find(|m| matches!(m.message, norma::protocol::TaskMessage::User { .. }))
            .and_then(|m| m.intent.as_ref())
            .filter(|i| {
                matches!(i, MessageIntent::ExplainNode { .. })
                    && i.wish_id() == self.active_turn_wish_id.as_deref()
            })
    }
}

impl MultisoulApp {
    pub(super) fn prepare_wish_draft(&mut self, wish: Wish, cx: &mut Context<Self>) {
        self.staff.ws.show_wish(wish.id.clone(), None);
        if wish.owner == norma::protocol::WishOwner::Agent {
            let prompt = ui::i18n::format("staff.map.chart_prompt", &[("title", wish.title)]);
            self.send_workspace_staff_message(
                prompt,
                Some(MessageIntent::ChartMap { wish_id: wish.id }),
                wish.area_id,
                cx,
            );
        }
    }

    pub(super) fn discussion_context(
        &self,
        ws_id: &str,
        meta: &mut StaffSessionMeta,
        cx: &mut Context<Self>,
    ) -> ContextData {
        let target = self.staff.ws.active_turn_wish_id.as_deref();
        let explanation = self.staff.ws.explanation().cloned();
        let wishes: Vec<_> = self
            .staff
            .ws
            .wishes
            .iter()
            .filter(|w| target.is_none_or(|id| w.id == id))
            .cloned()
            .collect();
        let maps: Vec<_> = self
            .staff
            .ws
            .maps
            .values()
            .filter(|m| {
                target.is_none_or(|id| {
                    m.wish_id == id && wishes.iter().any(|w| w.map_id.as_ref() == Some(&m.id))
                })
            })
            .cloned()
            .collect();
        let focused_map_id = maps
            .first()
            .filter(|_| target.is_some())
            .map(|m| m.id.clone());
        let area = wishes.first().and_then(|w| w.area_id.as_deref());
        let project_roots: Vec<_> = self
            .desktop_workspace
            .areas
            .iter()
            .filter(|a| {
                a.desktop_workspace_id == ws_id
                    && area == Some(a.id.as_str())
                    && target.is_some()
                    && explanation.is_none()
            })
            .map(|a| a.root.clone())
            .collect();
        let mut projects = self.workspace_projects_summary(cx);
        if target.is_some() {
            projects.retain(|p| {
                project_roots
                    .iter()
                    .any(|r| r == std::path::Path::new(&p.root))
            });
            meta.memory_summary.clear();
            meta.active_workers.clear();
            meta.active_proposals.clear();
            meta.active_questions.clear();
        }
        let recent_records: Vec<_> = self
            .staff
            .ws
            .messages
            .iter()
            .filter(|r| r.intent.as_ref().and_then(MessageIntent::wish_id) == target)
            .filter(|r| {
                r.intent
                    .as_ref()
                    .filter(|i| matches!(i, MessageIntent::ExplainNode { .. }))
                    == explanation.as_ref()
            })
            .cloned()
            .collect();

        (
            wishes,
            maps,
            focused_map_id,
            project_roots,
            projects,
            recent_records,
            explanation.is_some(),
        )
    }
}

pub(super) fn tool_free(options: &mut brain::acp::client::SessionOptions) -> Option<()> {
    use brain::backend::BackendKind;
    use serde_json::json;
    options.env.retain(|(k, _)| k == "PATH");
    options
        .env
        .push(("NORMA_BRAIN_TOKEN".into(), String::new()));
    options.deny_all_permissions = true;
    options.mode = None;
    options.meta = Some(match options.kind {
        BackendKind::ClaudeCode => {
            json!({"claudeCode":{"options":{"tools":[],"settingSources":[],"strictMcpConfig":true,"persistSession":false}}})
        }
        BackendKind::Codex => {
            json!({"norma":{"config":{"sandbox_mode":"read-only","approval_policy":"never","features":{"shell_tool":false},"mcp_servers":{},"web_search":"disabled"}}})
        }
        _ => return None,
    });
    Some(())
}
