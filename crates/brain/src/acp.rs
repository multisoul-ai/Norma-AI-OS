//! 最小 ACP client：只用到 initialize、session/new、session/set_mode、session/prompt、
//! session/request_permission。手写是为了少一层依赖，权限请求一律放行。

mod antigravity_config;
mod claude_auth;
pub mod client;
mod client_types;
mod codex_compat;
mod content;
pub mod discover;
mod handshake;
pub mod hub;
mod permission;
pub mod questions;
mod route;
mod staff_path_guard;
mod staff_readonly_cmd;
pub mod staff_shell;
pub mod trace;
pub mod wire;
pub mod worker_hosts;
pub mod worker_policy;
pub mod worker_scope;
mod worker_shell;
mod worker_shell_lex;

pub use content::PromptImage;
