//! runtime — 域层（零 gpui）：节点生命周期、焦点、输入路由。
mod agent_descendants;
pub mod agent_hooks;
mod agent_install_hint;
mod agent_session_bindings;
mod agent_session_gate;
mod agent_task_label;
pub mod command;
pub mod desktop_drawers;
pub mod desktop_navigation;
pub mod ego;
pub mod events;
pub mod focus;
pub mod island;
pub mod live;
pub(crate) mod macos_proc;
pub use agent_descendants::{agent_process_alive, has_agent_turn_descendant};
pub mod nodes;
mod pi_launch;
mod preview;
pub mod route;
pub mod runtime;
mod runtime_support;
pub(crate) mod session_restore;
pub mod session_snapshot;
pub mod snapshot;
pub mod split_flow;
pub mod startup_watch;
mod zcode_launch;

pub use agent_hooks::{
    clear_inherited_agent_identity, path_convention_enabled, set_path_convention_enabled,
    AgentHookRuntimeConfig, INHERITED_AGENT_IDENTITY_ENV,
};
pub use agent_session_bindings::AgentSessionHydrationReport;
pub use agent_session_gate::HookSessionGate;
pub use ego::{EgoOwnership, EgoTaskCommand, EgoTaskError, EgoTaskState};
pub use events::{
    AgentTaskState, AgentTaskUpdate, AgentTaskUpdateOutcome, CardAttentionKind, CardAttentionState,
    NodeRunState, RuntimeEvent,
};
pub use focus::{FocusState, InputMode};
pub use live::{Caps, LiveNode, NodeError, NodeInput, NodeResize, NodeScroll, NodeView};
pub use nodes::term::PtyFactory;
pub use preview::PreviewSpawnError;
pub use route::{route, InputEvent, Route};
pub use runtime::{Runtime, TerminalInputLease, DEFAULT_TERMINAL_SHELL};
pub use session_restore::merge_session_checkpoints;
pub use split_flow::{
    PendingSplitMode, PendingSplitSession, SplitAvailability, SplitCardKind, SplitFlowOutcome,
    SplitFlowState, SplitRejection, SplitRequest,
};
