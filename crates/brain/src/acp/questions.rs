//! Native ACP questions are durable cards; the original tool receives no user answers.
use super::{client::AcpError, wire::Rpc};
use crate::{
    event::{BrainStatus, BrainStatusKind},
    staff::TaskStore,
};
use norma::protocol::{
    BrainScope, QuestionItem, QuestionOption, StaffQuestion, StaffQuestionState,
};
use serde_json::{json, Value};
use std::{
    sync::{mpsc::Sender, Arc},
    time::Instant,
};

pub struct QuestionHost {
    store: Arc<TaskStore>,
    scope: BrainScope,
    task_id: String,
    turn: u64,
    status: Sender<BrainStatus>,
    pending: Vec<Waiting>,
}
struct Waiting {
    request: Value,
    question_id: String,
    deadline: Instant,
}

impl QuestionHost {
    pub fn new(
        store: Arc<TaskStore>,
        scope: BrainScope,
        task_id: String,
        turn: u64,
        status: Sender<BrainStatus>,
    ) -> Self {
        Self {
            store,
            scope,
            task_id,
            turn,
            status,
            pending: Vec::new(),
        }
    }

    pub(super) fn open(&mut self, request: &Value, params: &Value) -> Result<bool, AcpError> {
        let Some(items) = parse_form(params) else {
            return Ok(false);
        };
        let id = format!(
            "acp-{}-{}-{}",
            norma::protocol::timestamp(),
            self.turn,
            request
        );
        let question = StaffQuestion::new(id.clone(), items, None);
        let task = self
            .store
            .add_question(&self.scope.workspace_id, &self.task_id, question)
            .map_err(|error| AcpError::Remote(error.to_string()))?;
        self.publish(task);
        self.pending.push(Waiting {
            request: request.clone(),
            question_id: id,
            deadline: Instant::now() + norma::agent_hook::QUESTION_TIMEOUT,
        });
        Ok(true)
    }

    pub(super) fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(super) fn poll(&mut self, conn: &mut impl Rpc, expire: bool) -> Result<(), AcpError> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let task = self
            .store
            .get(&self.scope.workspace_id, &self.task_id)
            .map_err(|error| AcpError::Remote(error.to_string()))?;
        let mut index = 0;
        while index < self.pending.len() {
            let waiting = &self.pending[index];
            let is_pending = task.questions.iter().any(|question| {
                question.id == waiting.question_id && question.state == StaffQuestionState::Pending
            });
            if is_pending && !expire && Instant::now() < waiting.deadline {
                index += 1;
                continue;
            }
            if is_pending {
                let (task, _) = self
                    .store
                    .resolve_question(
                        &self.scope.workspace_id,
                        &self.task_id,
                        &waiting.question_id,
                        StaffQuestionState::TimedOut,
                        &[],
                    )
                    .map_err(|error| AcpError::Remote(error.to_string()))?;
                self.publish(task);
            }
            let waiting = self.pending.remove(index);
            // Cancellation still settles every card when the adapter has already exited.
            let _ = conn.respond(&waiting.request, json!({"action":"decline"}));
        }
        Ok(())
    }

    fn publish(&self, task: norma::protocol::Task) {
        let _ = self.status.send(BrainStatus {
            scope: self.scope.clone(),
            kind: BrainStatusKind::TaskChanged(task),
        });
    }
}

/// Recognize adapter-native AskUserQuestion/request_user_input/question forms, not generic MCP forms.
pub(super) fn parse_form(params: &Value) -> Option<Vec<QuestionItem>> {
    if params["mode"] != "form" || params["toolCallId"].as_str()?.is_empty() {
        return None;
    }
    let properties = params["requestedSchema"]["properties"].as_object()?;
    let mut fields: Vec<_> = properties
        .iter()
        .filter(|(key, value)| {
            value["_meta"]["codex"]["isOther"].is_boolean() || native_index(key).is_some()
        })
        .collect();
    // 拒绝含未知非伴随键的表单（例如同时含 q1 与 api_token 的普通 MCP 授权表单）。
    let known_question = |key: &str| fields.iter().any(|(q, _)| q.as_str() == key);
    if properties.iter().any(|(key, value)| {
        if known_question(key) {
            return false;
        }
        let codex_note = value["_meta"]["codex"]["role"].as_str() == Some("user_note");
        let companion = key
            .strip_suffix("_custom")
            .or_else(|| key.strip_suffix("_other"))
            .is_some_and(known_question);
        !codex_note && !companion
    }) {
        return None;
    }
    fields.sort_by_key(|(key, _)| native_index(key).unwrap_or(0));
    let count = fields.len();
    let items: Vec<_> = fields
        .into_iter()
        .map(|(key, field)| {
            let codex = field["_meta"]["codex"].is_object();
            let multiple = field["type"] == "array";
            let choices = if multiple {
                &field["items"]["anyOf"]
            } else {
                &field["oneOf"]
            };
            let free_text =
                field["type"] == "string" && choices.as_array().is_none_or(Vec::is_empty);
            let allow_custom = if codex {
                field["_meta"]["codex"]["isOther"]
                    .as_bool()
                    .unwrap_or(false)
                    || free_text
            } else {
                properties.contains_key(&format!("{key}_custom"))
                    || properties.contains_key(&format!("{key}_other"))
                    || free_text
            };
            let options = choices
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|choice| {
                    let value = choice["const"].as_str()?;
                    // Codex supplies this synthetic option only as a pointer to its note field.
                    if codex && allow_custom && value == "None of the above" {
                        return None;
                    }
                    Some(QuestionOption {
                        key: value.into(),
                        label: choice["title"].as_str().unwrap_or(value).into(),
                        description: choice["description"].as_str().map(str::to_owned),
                    })
                })
                .collect();
            let prompt = if codex {
                non_empty(&field["title"])
            } else if count == 1 && key.starts_with("question_") {
                non_empty(&params["message"])
            } else {
                non_empty(&field["description"]).or_else(|| non_empty(&field["title"]))
            };
            QuestionItem {
                key: key.clone(),
                provider_id: Some(key.clone()),
                prompt: prompt.unwrap_or_default().into(),
                options,
                multiple,
                allow_custom,
                secret: field["_meta"]["codex"]["isSecret"]
                    .as_bool()
                    .unwrap_or(false),
            }
        })
        .collect();
    norma::protocol::validate_question_items(&items).ok()?;
    Some(items)
}

fn non_empty(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.trim().is_empty())
}

fn native_index(key: &str) -> Option<usize> {
    let digits = key
        .strip_prefix("question_")
        .or_else(|| key.strip_prefix('q'))?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

#[cfg(test)]
#[path = "../../tests/unit/acp_questions_tests.rs"]
mod tests;
