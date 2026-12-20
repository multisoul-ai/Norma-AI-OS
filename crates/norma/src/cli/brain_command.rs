use super::operation::non_blank_task;
use crate::protocol::{
    BrainDecision, BrainOp, BrainScope, CardCommand, ContextRef, ProjectQueryKind, ReportKind,
    ReportPriority,
};
use crate::protocol::{QuestionAnswer, QuestionRef};
use clap::{Args, Subcommand, ValueEnum};

#[derive(Debug, Args)]
pub(super) struct BrainArgs {
    /// App 为大脑进程下发的一次性 token；缺省读环境变量 NORMA_BRAIN_TOKEN。
    #[arg(long)]
    token: Option<String>,
    /// 事件所属工作空间；必须与当前 route 一起传入。
    #[arg(long, global = true, value_parser = non_blank_identity)]
    workspace: Option<String>,
    /// 事件所属项目宿主的活跃 route，不能只凭项目名重新选择。
    #[arg(long, global = true, value_parser = non_blank_identity)]
    route: Option<String>,
    #[command(subcommand)]
    command: BrainCliCommand,
}

#[derive(Debug, Subcommand)]
enum BrainCliCommand {
    /// 列出当前桌面工作空间的全部项目画布（含休眠未加载项目）。
    Projects,
    /// 愿望清单读写。
    Wish(super::map_command::WishArgs),
    /// 知识地图读写与演进。
    Map(super::map_command::MapArgs),
    /// 幕僚任务：对话、阶段与需要用户采用的提议。
    Task(super::staff_command::StaffArgs),
    /// 列出当前工作空间或指定项目的待答问题。
    Questions {
        #[arg(long)]
        project: Option<String>,
    },
    /// 提出答案建议；用户采用后才提交。
    ProposeAnswer {
        #[arg(long, value_parser = parse_question_ref)]
        target: QuestionRef,
        #[arg(long, value_parser = parse_answers)]
        answers_json: ParsedAnswers,
        #[arg(long, value_parser = non_blank_task)]
        reason: String,
    },
    /// 回答当前问题；仍需宿主对本题、本答案的有效授权。
    Answer {
        #[arg(long, value_parser = parse_question_ref)]
        target: QuestionRef,
        #[arg(long, value_parser = parse_answers)]
        answers_json: ParsedAnswers,
    },
    /// 按宿主提供的 JSON 引用补读共享上下文，不执行动作。
    Context {
        #[arg(long = "ref", value_parser = parse_context_ref)]
        reference: ContextRef,
    },
    /// 请求播报一段话。
    Report {
        #[arg(long)]
        text: String,
        #[arg(long, value_enum, default_value_t = PriorityValue::Normal)]
        priority: PriorityValue,
        /// reply：对用户请求的回复，岛内对话必显；status（默认）：主动进展播报。
        #[arg(long, value_enum, default_value_t = KindValue::Status)]
        kind: KindValue,
        /// 汇报请求里给出的请求编号；带上它，这条回复才会被朗读。
        #[arg(long)]
        reply_to: Option<u64>,
        /// 宿主返回的来源 JSON 引用，可重复指定；不填表示来源关联不可用。
        #[arg(long = "context-ref", value_parser = parse_context_ref)]
        sources: Vec<ContextRef>,
    },
    /// 列出等待处理的审批。
    Approvals {
        #[arg(long)]
        project: Option<String>,
    },
    /// 对一条审批给出结论。
    Decide {
        approval_id: String,
        #[arg(value_enum)]
        decision: DecisionValue,
        #[arg(long)]
        reason: String,
    },
    /// 列出当前工作空间或指定项目的 Agent。
    Agents {
        #[arg(long)]
        project: Option<String>,
    },
    /// 给一个空闲的 Agent 派任务。
    Assign {
        #[arg(required_unless_present = "proposal", conflicts_with = "proposal")]
        agent: Option<String>,
        #[arg(long, value_parser = non_blank_task)]
        task: String,
        /// 与 --task <任务ID> 一起使用，只采用用户已确认的提议。
        #[arg(long)]
        proposal: Option<u64>,
    },
    /// 提议下一步，用户在概览里确认后才派发。
    Propose {
        agent: String,
        /// 一行标题，概览里收起时显示。
        #[arg(long, value_parser = non_blank_task)]
        title: String,
        /// 派发时原样发给 Agent 的完整指令，写清怎样算完成。
        #[arg(long, value_parser = non_blank_task)]
        task: String,
        /// 为什么建议做这件事。
        #[arg(long, value_parser = non_blank_task)]
        why: String,
    },
    /// 读某个 Agent 或指定 dispatch_id Worker 最近的完整对话。
    History {
        #[arg(required_unless_present = "worker")]
        agent: Option<String>,
        #[arg(long)]
        worker: Option<String>,
        #[arg(long)]
        project: Option<String>,
        /// 最近几轮，默认 6，最多 20。
        #[arg(long)]
        last: Option<u32>,
        /// 只看含这个词的轮次，不区分大小写。
        #[arg(long)]
        grep: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum PriorityValue {
    Normal,
    Now,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum KindValue {
    Status,
    Reply,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum DecisionValue {
    Allow,
    Deny,
    Escalate,
}

impl BrainArgs {
    pub(super) fn validate_scope(&self) -> Result<(), clap::Error> {
        // clap validates `requires` at each subcommand level before global args merge.
        // Check the assembled pair so arguments on either side of the subcommand work.
        if self.workspace.is_some() != self.route.is_some() {
            return Err(clap::Error::raw(
                clap::error::ErrorKind::MissingRequiredArgument,
                "--workspace and --route must be provided together",
            ));
        }
        Ok(())
    }

    pub(super) fn into_command(self) -> Result<(CardCommand, Option<BrainScope>), clap::Error> {
        let scope = self
            .workspace
            .zip(self.route)
            .map(|(workspace_id, route_id)| BrainScope {
                workspace_id,
                route_id,
            });
        let op = match self.command {
            BrainCliCommand::Projects => BrainOp::Projects,
            BrainCliCommand::Wish(args) => BrainOp::Wish { op: args.into_op() },
            BrainCliCommand::Map(args) => BrainOp::Map {
                op: args.into_op().map_err(|error| {
                    clap::Error::raw(clap::error::ErrorKind::ValueValidation, error)
                })?,
            },
            BrainCliCommand::Task(args) => BrainOp::Task {
                op: args.into_op().map_err(|error| {
                    clap::Error::raw(clap::error::ErrorKind::ValueValidation, error)
                })?,
            },
            BrainCliCommand::Questions { project } => match project {
                Some(area_id) => BrainOp::ProjectQuery {
                    area_id,
                    kind: ProjectQueryKind::Questions,
                },
                None => BrainOp::Questions,
            },
            BrainCliCommand::ProposeAnswer {
                target,
                answers_json,
                reason,
            } => BrainOp::ProposeAnswer {
                target,
                answers: answers_json.0,
                reason,
            },
            BrainCliCommand::Answer {
                target,
                answers_json,
            } => BrainOp::Answer {
                target,
                answers: answers_json.0,
            },
            BrainCliCommand::Context { reference } => BrainOp::Context { reference },
            BrainCliCommand::Report {
                text,
                priority,
                kind,
                reply_to,
                sources,
            } => BrainOp::Report {
                reply_to,
                text,
                sources,
                kind: match kind {
                    KindValue::Status => ReportKind::Status,
                    KindValue::Reply => ReportKind::Reply,
                },
                priority: match priority {
                    PriorityValue::Normal => ReportPriority::Normal,
                    PriorityValue::Now => ReportPriority::Now,
                },
            },
            BrainCliCommand::Approvals { project } => match project {
                Some(area_id) => BrainOp::ProjectQuery {
                    area_id,
                    kind: ProjectQueryKind::Approvals,
                },
                None => BrainOp::Approvals,
            },
            BrainCliCommand::Decide {
                approval_id,
                decision,
                reason,
            } => BrainOp::Decide {
                approval_id,
                decision: match decision {
                    DecisionValue::Allow => BrainDecision::Allow,
                    DecisionValue::Deny => BrainDecision::Deny,
                    DecisionValue::Escalate => BrainDecision::Escalate,
                },
                reason,
            },
            BrainCliCommand::Agents { project } => match project {
                Some(area_id) => BrainOp::ProjectQuery {
                    area_id,
                    kind: ProjectQueryKind::Agents,
                },
                None => BrainOp::Agents,
            },
            BrainCliCommand::Assign {
                agent,
                task,
                proposal,
            } => match proposal {
                Some(proposal_id) => BrainOp::Task {
                    op: crate::protocol::StaffOp::Adopt {
                        task_id: task,
                        proposal_id,
                    },
                },
                None => BrainOp::Assign {
                    agent: agent.expect("clap requires agent without proposal"),
                    task,
                },
            },
            BrainCliCommand::Propose {
                agent,
                title,
                task,
                why,
            } => BrainOp::Propose {
                agent,
                title,
                task,
                why,
            },
            BrainCliCommand::History {
                agent,
                worker,
                project,
                last,
                grep,
            } => BrainOp::History {
                agent: agent.unwrap_or_default(),
                worker,
                area_id: project,
                last,
                grep,
            },
        };
        let token = self
            .token
            .or_else(|| std::env::var("NORMA_BRAIN_TOKEN").ok())
            .unwrap_or_default();
        Ok((
            CardCommand::Brain {
                token,
                op: Box::new(op),
            },
            scope,
        ))
    }
}

fn non_blank_identity(value: &str) -> Result<String, String> {
    if value.trim().is_empty() {
        Err("workspace and route identities must not be blank".into())
    } else {
        Ok(value.to_owned())
    }
}

fn parse_context_ref(value: &str) -> Result<ContextRef, String> {
    let reference: ContextRef =
        serde_json::from_str(value).map_err(|_| "无效的上下文引用 JSON".to_owned())?;
    if reference.event_id.trim().is_empty()
        || reference.revision == 0
        || !reference.scope.is_valid()
    {
        return Err("上下文引用缺少有效身份或版本".into());
    }
    Ok(reference)
}

fn parse_question_ref(value: &str) -> Result<QuestionRef, String> {
    let target: QuestionRef =
        serde_json::from_str(value).map_err(|_| "无效的问题引用 JSON".to_owned())?;
    target.validate().map_err(str::to_owned)?;
    Ok(target)
}

#[derive(Clone, Debug)]
struct ParsedAnswers(Vec<QuestionAnswer>);

fn parse_answers(value: &str) -> Result<ParsedAnswers, String> {
    serde_json::from_str(value)
        .map(ParsedAnswers)
        .map_err(|_| "无效的答案 JSON".to_owned())
}
