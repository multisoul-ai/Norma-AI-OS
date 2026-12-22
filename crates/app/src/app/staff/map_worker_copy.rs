//! 旧版 ACP 轨迹以中文诊断文本落盘。只翻译宿主生成的固定部分，保留工具入参和模型输出。
use norma::protocol::{MapWorkerTraceEntry, MapWorkerTraceKind};
use ui::i18n::{message, text_for, Locale};

pub(super) fn permission_reason(reason: &str, locale: Locale) -> String {
    let (code, value) = reason.split_once('：').unwrap_or((reason, ""));
    let key = match code {
        "未提供可校验的写入路径" => "staff.map_worker.no_write_path",
        "写入路径超出本项目白名单目录" => "staff.map_worker.outside_write",
        "读取路径超出本项目白名单目录" => "staff.map_worker.outside_read",
        "当前工作目录超出项目白名单" => "staff.map_worker.outside_cwd",
        "命令请求额外权限或外部 URL" => "staff.map_worker.extra_access",
        "命令工作目录超出项目白名单" => "staff.map_worker.outside_command_cwd",
        "无法解析待执行命令内容" => "staff.map_worker.invalid_command",
        "命令涉及敏感目录" => "staff.map_worker.sensitive_dir",
        "未知高敏工具" => "staff.map_worker.unknown_tool",
        "命中高危命令模式" => "staff.map_worker.risky_command",
        "命令引用项目目录外路径" => "staff.map_worker.outside_argument",
        _ => return reason.to_owned(),
    };
    if value.is_empty() {
        text_for(locale, key).to_owned()
    } else {
        message(key, &[("value", value.to_owned())]).resolve_for(locale)
    }
}

pub(super) fn trace_copy(entry: &MapWorkerTraceEntry, locale: Locale) -> (String, String) {
    let label = |key| text_for(locale, key).to_owned();
    let keys: &[&'static str] = match entry.kind {
        MapWorkerTraceKind::Permission => &[
            "staff.map_worker.allowed",
            "staff.map_worker.full_allowed",
            "staff.map_worker.once_only",
            "staff.map_worker.permission_pending",
            "staff.map_worker.permission_declined",
        ],
        MapWorkerTraceKind::System => &[
            "staff.map_worker.continuing",
            "staff.map_worker.full_enabled",
            "staff.map_worker.full_revoked",
        ],
        _ => &[],
    };
    if let Some(key) = keys.iter().copied().find(|key| *key == entry.title) {
        return (label(key), entry.detail.clone());
    }
    match (entry.kind, entry.title.as_str()) {
        (MapWorkerTraceKind::Tool, "staff.map_worker.tool_activity") => (
            label(if entry.status.as_deref() == Some("completed") {
                "staff.map_worker.tool_finished"
            } else {
                "staff.map_worker.tool_record"
            }),
            String::new(),
        ),
        (MapWorkerTraceKind::TurnEnd, "本轮结束") => {
            let detail = entry
                .detail
                .strip_suffix(" 毫秒")
                .and_then(|s| s.rsplit_once("，用时 "))
                .map(|(reason, ms)| {
                    message(
                        "staff.map_worker.timing",
                        &[("reason", reason.into()), ("ms", ms.into())],
                    )
                    .resolve_for(locale)
                })
                .unwrap_or_else(|| entry.detail.clone());
            (label("staff.map_worker.turn_end"), detail)
        }
        (MapWorkerTraceKind::Permission, "权限请求：等待用户确认") => {
            let detail = entry
                .detail
                .rsplit_once("\n原因：")
                .map(|(input, reason)| format!("{input}\n{}", permission_reason(reason, locale)))
                .unwrap_or_else(|| entry.detail.clone());
            (label("staff.map_worker.awaiting_permission"), detail)
        }
        (MapWorkerTraceKind::Permission, "权限请求：放行") => {
            (label("staff.map_worker.allowed"), entry.detail.clone())
        }
        _ => (entry.title.clone(), entry.detail.clone()),
    }
}
