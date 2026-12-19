use super::operation::non_blank_task;
use crate::protocol::{MapNodeRef, StaffOp, TaskPhase};
use clap::{Args, Subcommand, ValueEnum};

#[derive(Debug, Args)]
pub(super) struct StaffArgs {
    #[command(subcommand)]
    command: StaffCommand,
}

#[derive(Debug, Subcommand)]
enum StaffCommand {
    Create {
        #[arg(long, value_parser = non_blank_task)]
        title: String,
    },
    List,
    Reply {
        task_id: String,
        #[arg(long, value_parser = non_blank_task)]
        text: String,
    },
    Phase {
        task_id: String,
        #[arg(value_enum)]
        phase: Phase,
    },
    Propose {
        /// 兼容旧双位置参数 `<task_id> <agent>`；单会话下可只传 `<agent>`。
        first: String,
        second: Option<String>,
        #[arg(long, value_parser = non_blank_task)]
        title: String,
        #[arg(long, value_parser = non_blank_task)]
        prompt: String,
        #[arg(long, value_parser = non_blank_task)]
        why: String,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        map: Option<String>,
        #[arg(long)]
        node: Option<String>,
        #[arg(long)]
        replaces: Option<u64>,
    },
    Assign {
        /// 兼容旧双位置参数 `<task_id> <agent>`；单会话下可只传 `<agent>`。
        first: String,
        second: Option<String>,
        #[arg(long, value_parser = non_blank_task)]
        title: String,
        #[arg(long, value_parser = non_blank_task)]
        prompt: String,
        #[arg(long, value_parser = non_blank_task)]
        why: String,
        /// 通过同任务中已送达的提议标题核对原负责人。
        #[arg(long, value_parser = non_blank_task)]
        owner_of: Option<String>,
        /// 通过原提议 ID 精确核对跨项目原负责人。
        #[arg(long = "owner-of-proposal")]
        owner_of_proposal: Option<u64>,
        /// 续派给这个 dispatch_id 的已有 Worker（同一张卡片），不新建。
        #[arg(long)]
        worker: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        map: Option<String>,
        #[arg(long)]
        node: Option<String>,
        #[arg(long)]
        replaces: Option<u64>,
    },
    /// 只能归档；取消归档只在面板里由用户操作。
    Archive {
        task_id: String,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum Phase {
    Active,
    Merging,
    Done,
}

impl StaffArgs {
    pub(super) fn into_op(self) -> Result<StaffOp, String> {
        Ok(match self.command {
            StaffCommand::Create { title } => StaffOp::Create { title },
            StaffCommand::List => StaffOp::List,
            StaffCommand::Reply { task_id, text } => StaffOp::Reply { task_id, text },
            StaffCommand::Propose {
                first,
                second,
                title,
                prompt,
                why,
                model,
                project,
                map,
                node,
                replaces,
            } => {
                let (task_id, agent) = split_task_and_agent(first, second);
                let map_ref = parse_map_ref(map, node)?;
                StaffOp::Propose {
                    task_id,
                    agent,
                    title,
                    prompt,
                    why,
                    model,
                    area_id: project,
                    map_ref,
                    replaces,
                }
            }
            StaffCommand::Assign {
                first,
                second,
                title,
                prompt,
                why,
                owner_of,
                owner_of_proposal,
                worker,
                model,
                project,
                map,
                node,
                replaces,
            } => {
                let (task_id, agent) = split_task_and_agent(first, second);
                let map_ref = parse_map_ref(map, node)?;
                StaffOp::Assign {
                    task_id,
                    agent,
                    title,
                    prompt,
                    why,
                    owner_of,
                    owner_of_proposal,
                    worker,
                    model,
                    area_id: project,
                    map_ref,
                    replaces,
                }
            }
            StaffCommand::Archive { task_id } => StaffOp::Archive {
                task_id,
                archived: true,
            },
            StaffCommand::Phase { task_id, phase } => StaffOp::Phase {
                task_id,
                phase: match phase {
                    Phase::Active => TaskPhase::Active,
                    Phase::Merging => TaskPhase::Merging,
                    Phase::Done => TaskPhase::Done,
                },
            },
        })
    }
}

fn split_task_and_agent(first: String, second: Option<String>) -> (String, String) {
    match second {
        Some(agent) => (first, agent),
        None => (String::new(), first),
    }
}

fn parse_map_ref(map: Option<String>, node: Option<String>) -> Result<Option<MapNodeRef>, String> {
    match (map, node) {
        (Some(map_id), Some(node_id)) => Ok(Some(MapNodeRef { map_id, node_id })),
        (None, None) => Ok(None),
        _ => Err("--map 和 --node 必须同时提供".to_owned()),
    }
}
