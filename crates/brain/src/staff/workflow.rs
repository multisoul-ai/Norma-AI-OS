use super::{missing, TaskStore};
use norma::protocol::{StaffOp, StaffPart, StaffProposal, Task, TaskMessage, TaskPhase, Worker};
use std::io;

impl TaskStore {
    pub fn create_task(
        &self,
        workspace: &str,
        title: &str,
        read_desktop_id: Option<String>,
    ) -> io::Result<Task> {
        let id = format!(
            "task-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let mut task = Task::new(&id, workspace, workspace, title);
        task.read_desktop_id = read_desktop_id;
        self.create(task)
    }

    /// CLI 操作不包含用户批准入口；批准仅从真实用户动作进入 approve。
    pub fn execute(&self, workspace: &str, op: StaffOp) -> io::Result<Vec<Task>> {
        if matches!(op, StaffOp::List) {
            return self.list(workspace);
        }
        if let StaffOp::Create { title } = op {
            return self
                .create_task(workspace, &title, None)
                .map(|task| vec![task]);
        }
        let id = op.task_id().ok_or_else(missing)?.to_owned();
        self.update(workspace, &id, |task| {
            match op {
                StaffOp::Message { text, .. } => {
                    require_text(&text)?;
                    task.user_message(&text);
                }
                // 回复正文只来自幕僚的流式文字；`task reply` 不再写入对话，避免同一句话两个来源。
                StaffOp::Reply { .. } => {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "staff.reply_removed",
                    ))
                }
                StaffOp::Phase { phase, .. } => task.set_phase(phase, false),
                StaffOp::Propose {
                    agent,
                    title,
                    prompt,
                    why,
                    model,
                    ..
                } => {
                    require_text(&agent)?;
                    require_text(&prompt)?;
                    norma::protocol::validate_proposal_copy(&title, &why).map_err(|_| {
                        io::Error::new(io::ErrorKind::InvalidInput, "invalid proposal copy")
                    })?;
                    // 模型重复提交同一提议时保留原编号与用户决策。
                    // 需要你的 Worker 等用户在原卡重新投递，不再为同一 agent 与 prompt 新开一张卡。
                    let round = task.round;
                    let duplicate = task.proposals.iter_mut().fold(false, |found, proposal| {
                        let same = proposal.agent == agent
                            && proposal.prompt == prompt
                            && proposal.dispatch_id.is_none();
                        if same {
                            proposal.round = round;
                        }
                        found || same
                    });
                    let awaiting = task.workers.iter().any(|worker| {
                        matches!(
                            worker.phase,
                            norma::protocol::WorkerPhase::Failed(
                                norma::protocol::WorkerFailure::Unconfirmed
                            )
                        ) && worker.agent == agent
                            && task.proposals.iter().any(|proposal| {
                                proposal.agent == agent
                                    && proposal.prompt == prompt
                                    && proposal.dispatch_id.as_deref()
                                        == Some(worker.dispatch_id.as_str())
                            })
                    });
                    if duplicate || awaiting {
                        return Ok(());
                    }
                    let id = task.proposals.iter().map(|p| p.id).max().unwrap_or(0) + 1;
                    task.proposals.push(StaffProposal {
                        id,
                        agent,
                        title,
                        prompt,
                        why,
                        model: model.filter(|m| !m.trim().is_empty()),
                        approved: false,
                        ignored: false,
                        dispatch_id: None,
                        round,
                        auto: false,
                        downgrade: None,
                        superseded: false,
                        target_worker: None,
                    });
                    super::proposals::supersede_same_title(task, id);
                    task.attach_card(StaffPart::Proposal(id));
                }
                StaffOp::Adopt { .. } | StaffOp::Assign { .. } => {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "adoption requires host dispatch",
                    ))
                }
                StaffOp::RemoveWorker { worker, .. } => {
                    if !task.remove_worker(&worker) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "staff.worker_unknown",
                        ));
                    }
                }
                StaffOp::RestoreWorker { worker, .. } => {
                    if !task.restore_worker(&worker) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "staff.worker_unknown",
                        ));
                    }
                }
                StaffOp::Archive { archived, .. } => task.set_archived(archived),
                StaffOp::Create { .. } | StaffOp::List => {
                    unreachable!("handled before task lookup")
                }
            }
            task.updated_at = norma::protocol::timestamp();
            Ok(())
        })
        .map(|task| vec![task])
    }

    /// 幕僚每轮开始时调用；轮次用于轮末替换旧的待采用提议。
    pub fn begin_round(&self, workspace: &str, id: &str) -> io::Result<Task> {
        self.update(workspace, id, |task| {
            task.round += 1;
            Ok(())
        })
    }

    /// `agent`/`model` 是用户在采纳时的选择，与批准同一次事务写入。
    pub fn approve(
        &self,
        workspace: &str,
        id: &str,
        proposal_id: u64,
        agent: Option<String>,
        model: Option<String>,
    ) -> io::Result<Task> {
        self.update(workspace, id, |task| {
            let proposal = task
                .proposals
                .iter_mut()
                .find(|p| p.id == proposal_id)
                .ok_or_else(missing)?;
            if proposal.ignored || proposal.superseded || proposal.dispatch_id.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "staff.proposal_unavailable",
                ));
            }
            if let Some(agent) = agent.filter(|agent| !agent.trim().is_empty()) {
                proposal.agent = agent;
            }
            proposal.model = model.map(|m| m.trim().to_owned()).filter(|m| !m.is_empty());
            proposal.approved = true;
            Ok(())
        })
    }

    pub fn bind_worker(
        &self,
        workspace: &str,
        id: &str,
        proposal_id: u64,
        worker: Worker,
    ) -> io::Result<Task> {
        self.transact(workspace, true, |tasks| {
            if tasks.iter().any(|task| {
                task.workers.iter().any(|old| {
                    old.dispatch_id == worker.dispatch_id
                        || (old.card_id == worker.card_id
                            && super::worker_life::unfinished(old.phase))
                })
            }) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "worker already bound",
                ));
            }
            let task = tasks
                .iter_mut()
                .find(|task| task.id == id)
                .ok_or_else(missing)?;
            let proposal = task
                .proposals
                .iter_mut()
                .find(|p| p.id == proposal_id)
                .ok_or_else(missing)?;
            if proposal.ignored
                || !proposal.approved
                || proposal.dispatch_id.is_some()
                || !worker.is_agent(&proposal.agent)
            {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "proposal not approved or already dispatched",
                ));
            }
            require_text(&worker.dispatch_id)?;
            if worker.card_id.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "worker requires card",
                ));
            }
            proposal.dispatch_id = Some(worker.dispatch_id.clone());
            task.messages.push(TaskMessage::WorkerStarted {
                proposal_id,
                dispatch_id: worker.dispatch_id.clone(),
            });
            task.workers.push(worker);
            task.revision = task
                .revision
                .checked_add(1)
                .ok_or_else(|| io::Error::other("task revision overflow"))?;
            task.set_phase(TaskPhase::Active, false);
            task.updated_at = norma::protocol::timestamp();
            Ok(task.clone())
        })
    }

    /// 续派：已批准的提议绑定到它指向的已结束 Worker，卡片和 dispatch_id 都不变。
    /// 进程的环境变量里带着原 dispatch_id，换新会让它之后的 hook 全被拒收。
    pub fn rebind_worker(
        &self,
        workspace: &str,
        id: &str,
        proposal_id: u64,
        launch_prompt: &str,
    ) -> io::Result<Task> {
        self.update(workspace, id, |task| {
            let proposal = task
                .proposals
                .iter()
                .find(|p| p.id == proposal_id)
                .ok_or_else(missing)?;
            let Some(target) = proposal.target_worker.clone() else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "proposal has no target worker",
                ));
            };
            if proposal.ignored || !proposal.approved || proposal.dispatch_id.is_some() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "proposal not approved or already dispatched",
                ));
            }
            let worker = task
                .workers
                .iter_mut()
                .find(|w| w.dispatch_id == target && w.outcome().is_some())
                .ok_or_else(missing)?;
            if !worker.is_agent(&proposal.agent) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "staff.worker_agent_mismatch",
                ));
            }
            let completed_previous =
                worker.outcome() == Some(norma::protocol::WorkerOutcome::Succeeded);
            worker.phase = norma::protocol::WorkerPhase::Submitted { retried: false };
            worker.launch_prompt = launch_prompt.into();
            if completed_previous {
                task.record_worker_receipt(&target);
            }
            task.proposals
                .iter_mut()
                .find(|p| p.id == proposal_id)
                .ok_or_else(missing)?
                .dispatch_id = Some(target);
            task.set_phase(TaskPhase::Active, false);
            Ok(())
        })
    }

    pub fn summary_for(&self, workspace: &str) -> io::Result<Option<String>> {
        let tasks = self.list(workspace)?;
        Ok((!tasks.is_empty()).then(|| tasks.iter().map(|task| {
            let attention: Vec<_> = task
                .workers
                .iter()
                .filter(|worker| worker.needs_attention())
                .map(|worker| &worker.agent)
                .collect();
            serde_json::json!({"task":task.id,"title":task.title,"phase":task.phase,"status":task.display_status(),"needs_you":attention}).to_string()
        }).collect::<Vec<_>>().join("\n")))
    }
}

fn require_text(text: &str) -> io::Result<()> {
    if text.trim().is_empty() {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "empty staff message",
        ))
    } else {
        Ok(())
    }
}

impl TaskStore {
    pub(super) fn record_attention(
        &self,
        workspace: &str,
        node: u64,
        dispatch: &str,
        waiting: bool,
    ) -> io::Result<super::TaskEventResult> {
        use super::TaskEventResult;
        let tasks = self.list(workspace)?;
        let task_id = match super::locate_worker(&tasks, node, Some(dispatch)) {
            super::WorkerLocate::Found(id) => id,
            super::WorkerLocate::Unowned => return Ok(TaskEventResult::Unowned),
            super::WorkerLocate::Ignored => return Ok(TaskEventResult::Ignored),
        };
        let Some(worker) = tasks.iter().find_map(|task| {
            task.workers
                .iter()
                .find(|worker| worker.card_id == Some(node) && worker.dispatch_id == dispatch)
        }) else {
            return Ok(TaskEventResult::Unowned);
        };
        let is_waiting = matches!(worker.phase, norma::protocol::WorkerPhase::Waiting);
        if worker.outcome().is_some() || is_waiting == waiting {
            return Ok(TaskEventResult::Ignored);
        }
        self.update(workspace, &task_id, |task| {
            if let Some(worker) = task.workers.iter_mut().find(|worker| {
                worker.card_id == Some(node)
                    && worker.dispatch_id == dispatch
                    && worker.outcome().is_none()
            }) {
                worker.phase = if waiting {
                    norma::protocol::WorkerPhase::Waiting
                } else {
                    norma::protocol::WorkerPhase::Running
                };
            }
            Ok(())
        })?;
        Ok(TaskEventResult::Recorded {
            task_id,
            wake: false,
        })
    }
}
