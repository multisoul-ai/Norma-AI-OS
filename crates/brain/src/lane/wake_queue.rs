use norma::protocol::{MessageIntent, ReplyTrigger};
/// 思考中排队的用户输入（保留 `MessageIntent` 与 `area_id`）。
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QueuedUserInput {
    #[serde(default = "request_id")]
    pub request_id: String,
    pub text: String,
    pub intent: Option<MessageIntent>,
    pub area_id: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PendingWakeQueue {
    pending_event: bool,
    pub queued_inputs: Vec<QueuedUserInput>,
}

fn request_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl PendingWakeQueue {
    pub fn record_wake(&mut self, trigger: ReplyTrigger) {
        if trigger == ReplyTrigger::Event {
            self.pending_event = true;
        }
    }

    pub fn push_user_input(&mut self, text: String) {
        self.push_user_request(text, None, None);
    }

    pub fn push_user_request(
        &mut self,
        text: String,
        intent: Option<MessageIntent>,
        area_id: Option<String>,
    ) {
        self.queued_inputs.push(QueuedUserInput {
            request_id: request_id(),
            text,
            intent,
            area_id,
        });
    }

    /// 取出下一次合并唤醒；只要存在未消费用户消息或排队输入即优先 `ReplyTrigger::User`。
    pub fn take_next(&mut self, has_unconsumed_user_msg: bool) -> Option<ReplyTrigger> {
        let had_event = std::mem::take(&mut self.pending_event);
        if has_unconsumed_user_msg || !self.queued_inputs.is_empty() {
            return Some(ReplyTrigger::User);
        }
        had_event.then_some(ReplyTrigger::Event)
    }

    /// 用户点击「停止生成」或本轮结束时取出排队用户输入，但保留 `pending_event` 不吞后台唤醒。
    pub fn drain_queued_inputs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.queued_inputs)
            .into_iter()
            .map(|item| item.text)
            .collect()
    }

    pub fn pop_request(&mut self) -> Option<QueuedUserInput> {
        (!self.queued_inputs.is_empty()).then(|| self.queued_inputs.remove(0))
    }

    pub fn drain_queued_requests(&mut self) -> Vec<QueuedUserInput> {
        std::mem::take(&mut self.queued_inputs)
    }

    pub fn queued_count(&self) -> usize {
        self.queued_inputs.len()
    }

    pub fn contains_wish(&self, id: &str) -> bool {
        self.queued_inputs.iter().any(|item| {
            item.intent
                .as_ref()
                .and_then(MessageIntent::wish_id)
                .is_some_and(|wid| wid == id)
        })
    }

    pub fn contains_text(&self, needle: &str) -> bool {
        self.queued_inputs
            .iter()
            .any(|item| item.text.contains(needle))
    }

    pub fn clear(&mut self) {
        self.pending_event = false;
        self.queued_inputs.clear();
    }
}
