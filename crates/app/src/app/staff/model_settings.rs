//! 工作空间常驻幕僚的模型与推理强度接口（供 UI 选择器调用）、按工作空间保存恢复与回合发送快照解析。

use super::*;
use crate::app::brain_host::{BackendCatalog, BrainSettings};
use brain::acp::client::{AcpError, SessionOptions};
use brain::acp::staff_shell::StaffSandboxPolicy;
use brain::model_config::{
    claude_fallback_catalog, normalize_option_id, resolve_effective_staff_config,
    validate_selection, BackendConfigCatalog, EffectiveSource, EffectiveStaffConfig,
    SelectionValidationError,
};
use brain::session_store::now_ms;
use brain::session_store::preferences::{WorkspaceModelOverride, WorkspaceStaffPreferences};
use brain::{Backend, BackendKind};
use gpui::Context;
use std::path::PathBuf;
use std::time::Duration;

/// 单个可选模型条目：`(model_id, model_name, Vec<(effort_id, effort_name)>)`。
pub(crate) type StaffModelOption = (String, String, Vec<(String, String)>);

impl MultisoulApp {
    /// 返回当前生效后端的真实可选模型列表：`(model_id, model_name, Vec<(effort_id, effort_name)>)`。
    /// 严格按后端真实能力返回；非 Claude 后端未探测就绪时返回空，不虚构模型或强度档位。
    pub(crate) fn staff_model_options(&self, cx: &gpui::App) -> Vec<StaffModelOption> {
        let Some(kind) = self.brain_active_backend(cx) else {
            return Vec::new();
        };
        let fallback;
        let catalog = match self.brain_backend_catalog(kind) {
            Some(BackendCatalog::Ready(cat)) if !cat.models.is_empty() => cat,
            _ if kind == BackendKind::ClaudeCode => {
                fallback = claude_fallback_catalog();
                &fallback
            }
            _ => return Vec::new(),
        };
        let candidate_default = self.brain_effective_settings(cx).and_then(|s| {
            s.models_for(kind)
                .main
                .or_else(|| brain::backend::models_for(kind, s.strategy).main)
        });
        let mut ordered: Vec<&brain::ModelCapability> = catalog.models.iter().collect();
        let default_pos = candidate_default
            .as_deref()
            .and_then(|id| ordered.iter().position(|m| m.id == id))
            .or_else(|| {
                catalog
                    .default_model_id
                    .as_deref()
                    .and_then(|id| ordered.iter().position(|m| m.id == id))
            });
        if let Some(pos) = default_pos {
            let first = ordered.remove(pos);
            ordered.insert(0, first);
        }
        ordered
            .into_iter()
            .map(|model| {
                let efforts = model
                    .efforts
                    .iter()
                    .map(|effort| {
                        (
                            effort.id.clone(),
                            localized_effort_name(&effort.id, &effort.name),
                        )
                    })
                    .collect();
                (model.id.clone(), model.name.clone(), efforts)
            })
            .collect()
    }

    /// 返回当前工作空间在当前后端下已保存的选择 `(model, effort)`；`None` 表示沿用默认/策略。
    pub(crate) fn staff_model_selection(&self, cx: &gpui::App) -> (Option<String>, Option<String>) {
        if self.desktop_workspace.active_id.is_none() {
            return (None, None);
        }
        let Some(kind) = self.brain_active_backend(cx) else {
            return (None, None);
        };
        let current = self.staff.ws.model_preferences.for_backend(kind);
        (current.model, current.effort)
    }

    /// 按当前工作空间保存或恢复默认模型与推理强度，下条生效；
    /// 保留历史、草稿、附件、关联愿望和当前流式回复，不重启全局大脑，不影响审批、其他工作空间和 Worker。
    pub(crate) fn set_staff_model_selection(
        &mut self,
        model: Option<String>,
        effort: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(ws_id) = self.desktop_workspace.active_id.clone() else {
            self.staff.error = Some(error_message("island.staff_no_workspace".into()));
            cx.notify();
            return;
        };
        let Some(settings) = self.brain_effective_settings(cx) else {
            self.staff.error = Some(error_message("island.staff_loading".into()));
            cx.notify();
            return;
        };
        if !settings.enabled {
            self.staff.error = Some(error_message("island.staff_disabled".into()));
            cx.notify();
            return;
        }
        let Some(kind) = self.brain_active_backend(cx) else {
            self.staff.error = Some(ui::i18n::message("staff.model.no_backend", &[]));
            cx.notify();
            return;
        };

        let candidate = WorkspaceModelOverride {
            model: normalize_option_id(model),
            effort: normalize_option_id(effort),
        };
        let (catalog_ref, failed_reason) = match self.brain_backend_catalog(kind) {
            Some(BackendCatalog::Ready(cat)) => (Some(cat), None),
            Some(BackendCatalog::Failed(reason)) => (None, Some(reason.as_str())),
            _ => (None, None),
        };
        let global_main = settings.models_for(kind).main;
        if let Err(err) = validate_selection(
            kind,
            settings.strategy,
            global_main.as_deref(),
            catalog_ref,
            &candidate,
        ) {
            self.staff.error = Some(validation_error_text(err, failed_reason));
            cx.notify();
            return;
        }

        let Some(store) = self.workspace_session_store() else {
            self.staff.error = Some(ui::i18n::message(
                "staff.model.save_failed",
                &[(
                    "reason",
                    ui::i18n::text("staff.model.state_dir_missing").to_owned(),
                )],
            ));
            cx.notify();
            return;
        };

        let changed = self.staff.ws.model_preferences.for_backend(kind) != candidate;
        self.staff
            .ws
            .model_preferences
            .set_for_backend(kind, candidate.clone(), now_ms());
        self.staff
            .ws
            .model_preferences_touched
            .insert(WorkspaceStaffPreferences::backend_key(kind));
        self.staff.error = None;

        if changed && self.staff.ws.generating {
            self.show_staff_toast(
                ui::i18n::message("staff.model.next_turn_toast", &[]),
                None,
                cx,
            );
        }

        // 按 (ws_id, kind) 合并排队并跨工作空间串行排空，避免连点乱序、切窗丢写或失败时抹掉其他后端。
        let epoch = self.staff.ws.workspace_epoch;
        if let Some(existing) = self
            .staff
            .ws
            .model_preferences_pending_saves
            .iter_mut()
            .find(|job| job.ws_id == ws_id && job.kind == kind)
        {
            existing.epoch = epoch;
            existing.selection = candidate;
            existing.store = store;
        } else {
            self.staff.ws.model_preferences_pending_saves.push_back(
                workspace_state::PendingModelPreferenceSave {
                    ws_id,
                    epoch,
                    kind,
                    selection: candidate,
                    store,
                },
            );
        }
        self.flush_workspace_model_preferences_save(cx);
        cx.notify();
    }

    fn flush_workspace_model_preferences_save(&mut self, cx: &mut Context<Self>) {
        if self.staff.ws.model_preferences_saving.is_some() {
            return;
        }
        let Some(job) = self.staff.ws.model_preferences_pending_saves.pop_front() else {
            return;
        };
        let guard = std::sync::Arc::new(());
        self.staff.ws.model_preferences_saving = Some(guard.clone());
        let bg_job = job.clone();
        let work = cx.background_executor().spawn(async move {
            bg_job.store.update_backend_preference(
                &bg_job.ws_id,
                bg_job.kind,
                bg_job.selection,
                now_ms(),
            )
        });
        cx.spawn(async move |app, cx| {
            let result = work.await;
            let _ = app.update(cx, |app, cx| {
                if app
                    .staff
                    .ws
                    .model_preferences_saving
                    .as_ref()
                    .is_some_and(|cur| std::sync::Arc::ptr_eq(cur, &guard))
                {
                    app.staff.ws.model_preferences_saving = None;
                }
                let same_ws = app.desktop_workspace.active_id.as_deref()
                    == Some(job.ws_id.as_str())
                    && app.staff.ws.workspace_epoch == job.epoch;
                let has_newer = app
                    .staff
                    .ws
                    .model_preferences_pending_saves
                    .iter()
                    .any(|pending| pending.ws_id == job.ws_id && pending.kind == job.kind);
                if same_ws {
                    match result {
                        Ok(()) => {
                            app.staff.ws.model_preferences_persisted.set_for_backend(
                                job.kind,
                                job.selection,
                                now_ms(),
                            );
                        }
                        Err(error) if !has_newer => {
                            let baseline = app
                                .staff
                                .ws
                                .model_preferences_persisted
                                .for_backend(job.kind);
                            app.staff.ws.model_preferences.set_for_backend(
                                job.kind,
                                baseline,
                                now_ms(),
                            );
                            app.staff.error = Some(ui::i18n::message(
                                "staff.model.save_failed",
                                &[("reason", error.to_string())],
                            ));
                            cx.notify();
                        }
                        Err(_) => {}
                    }
                }
                app.flush_workspace_model_preferences_save(cx);
            });
        })
        .detach();
    }

    /// 将后台异步读出的工作空间偏好合入内存；跳过用户已手动改动的后端（含恢复默认），读盘失败显式提示但不覆盖已有选择。
    pub(crate) fn apply_loaded_workspace_model_preferences(
        &mut self,
        loaded: std::io::Result<WorkspaceStaffPreferences>,
    ) {
        match loaded {
            Ok(prefs) => {
                let ws = &mut self.staff.ws;
                for (key, sel) in prefs.by_backend {
                    if ws.model_preferences_touched.contains(key.as_str()) {
                        continue;
                    }
                    ws.model_preferences_persisted
                        .by_backend
                        .insert(key.clone(), sel.clone());
                    ws.model_preferences.by_backend.insert(key, sel);
                }
            }
            Err(error) => {
                self.staff.error = Some(ui::i18n::message(
                    "staff.model.load_failed",
                    &[("reason", error.to_string())],
                ));
            }
        }
    }

    /// 发送消息或启动回合时冻结工作空间偏好快照，避免回合执行中切选污染本轮配置。
    pub(crate) fn snapshot_workspace_model_preferences(&self) -> WorkspaceStaffPreferences {
        self.staff.ws.model_preferences.clone()
    }
}

/// 在后台线程根据发送时快照与真实目录解析本轮实际下发的模型和强度；
/// 若显式覆写与当前后端能力冲突则立即报错，避免静默回退误导用户。
pub(crate) fn resolve_workspace_turn_model_options(
    kind: BackendKind,
    settings: &BrainSettings,
    prefs_snapshot: &WorkspaceStaffPreferences,
    catalog: Option<&BackendConfigCatalog>,
) -> Result<EffectiveStaffConfig, ui::i18n::LocalizedText> {
    let override_sel = prefs_snapshot.for_backend(kind);
    let global_main = settings.models_for(kind).main;
    if !override_sel.is_default() && catalog.is_some_and(|c| !c.models.is_empty()) {
        validate_selection(
            kind,
            settings.strategy,
            global_main.as_deref(),
            catalog,
            &override_sel,
        )
        .map_err(|err| validation_error_text(err, None))?;
    }
    Ok(resolve_effective_staff_config(
        kind,
        settings.strategy,
        global_main.as_deref(),
        Some(&override_sel),
        catalog,
    ))
}

pub(crate) struct WorkspaceTurnSessionSpec<'a> {
    pub workspace_id: &'a str,
    pub backend: &'a Backend,
    pub settings: &'a BrainSettings,
    pub prefs_snapshot: &'a WorkspaceStaffPreferences,
    pub catalog: Option<&'a BackendConfigCatalog>,
    pub sandbox_dir: PathBuf,
    pub norma_bin: PathBuf,
    pub project_roots: &'a [PathBuf],
    pub extra_readonly_roots: &'a [PathBuf],
    pub state_dir: PathBuf,
    pub base_env: &'a [(String, String)],
    pub staff_token: &'a str,
}

/// 基于发送时快照构造工作空间常驻幕僚本轮的 ACP `SessionOptions`。
pub(crate) fn build_workspace_staff_session_options(
    spec: WorkspaceTurnSessionSpec<'_>,
) -> Result<SessionOptions, ui::i18n::LocalizedText> {
    let effective = resolve_workspace_turn_model_options(
        spec.backend.kind,
        spec.settings,
        spec.prefs_snapshot,
        spec.catalog,
    )?;
    tracing::info!(
        workspace = spec.workspace_id,
        backend = ?spec.backend.kind,
        model = ?effective.model,
        effort = ?effective.effort,
        model_source = ?effective.model_source,
        effort_source = ?effective.effort_source,
        "工作空间幕僚回合生效模型配置"
    );
    let policy = StaffSandboxPolicy {
        norma_bin: spec.norma_bin.clone(),
        sandbox_dir: spec.sandbox_dir.clone(),
        project_roots: spec.project_roots.to_vec(),
        extra_readonly_roots: spec.extra_readonly_roots.to_vec(),
        brain_state_root: Some(spec.state_dir),
        allow_write: true,
    };
    Ok(SessionOptions {
        kind: spec.backend.kind,
        program: spec.backend.program.clone(),
        args: spec.backend.args.clone(),
        cwd: spec.sandbox_dir,
        env: brain::staff::gate::staff_env(spec.base_env, Some(spec.staff_token)),
        meta: brain::backend::session_meta_with_roots(
            spec.backend.kind,
            effective.model.as_deref(),
            true,
            Some(spec.project_roots),
        ),
        mode: brain::backend::session_mode(spec.backend.kind).map(str::to_string),
        model: effective.model,
        effort: effective.effort,
        effort_config_id: effective.effort_config_id,
        strict_model: effective.model_source == EffectiveSource::WorkspaceOverride,
        strict_effort: effective.effort_source == EffectiveSource::WorkspaceOverride,
        handshake_timeout: Duration::from_secs(60),
        staff_shell: Some(spec.norma_bin),
        staff_sandbox: Some(policy),
        deny_all_permissions: false,
    })
}

/// 将回合 ACP 错误转换为用户可读的国际化文本；对显式配置被拒绝给出精确提示。
pub(crate) fn localize_workspace_turn_error(err: &AcpError) -> ui::i18n::LocalizedText {
    match err {
        AcpError::ConfigRejected {
            config_id,
            value,
            reason,
        } => ui::i18n::message(
            "staff.model.apply_failed",
            &[
                ("config", config_id.clone()),
                ("value", value.clone()),
                ("reason", reason.clone()),
            ],
        ),
        other => error_message(other.to_string()),
    }
}

fn validation_error_text(
    err: SelectionValidationError,
    failed_reason: Option<&str>,
) -> ui::i18n::LocalizedText {
    match err {
        SelectionValidationError::CatalogUnavailable => match failed_reason {
            Some("backend_not_installed") => ui::i18n::message("staff.model.no_backend", &[]),
            Some(reason) => ui::i18n::message(
                "staff.model.catalog_failed",
                &[("reason", reason.to_owned())],
            ),
            None => ui::i18n::message("staff.model.catalog_unavailable", &[]),
        },
        SelectionValidationError::UnknownModel(model) => {
            ui::i18n::message("staff.model.invalid_model", &[("model", model)])
        }
        SelectionValidationError::EffortUnsupported => {
            ui::i18n::message("staff.model.effort_unsupported", &[])
        }
        SelectionValidationError::InvalidEffort { effort, .. } => {
            ui::i18n::message("staff.model.invalid_effort", &[("effort", effort)])
        }
    }
}

fn localized_effort_name(id: &str, raw_name: &str) -> String {
    let key = match id.to_ascii_lowercase().as_str() {
        "none" => Some("staff.model.effort_none"),
        "minimal" => Some("staff.model.effort_minimal"),
        "low" => Some("staff.model.effort_low"),
        "medium" => Some("staff.model.effort_medium"),
        "high" => Some("staff.model.effort_high"),
        "xhigh" => Some("staff.model.effort_xhigh"),
        "max" => Some("staff.model.effort_max"),
        "ultra" => Some("staff.model.effort_ultra"),
        _ => None,
    };
    match key {
        Some(i18n_key) if is_standard_effort_label(id, raw_name) => {
            ui::i18n::text(i18n_key).to_owned()
        }
        _ => raw_name.to_owned(),
    }
}

fn is_standard_effort_label(id: &str, raw_name: &str) -> bool {
    const STANDARD: &[&str] = &[
        "off",
        "none",
        "minimal",
        "light",
        "low",
        "medium",
        "high",
        "extra high",
        "xhigh",
        "max",
        "ultra",
    ];
    let trimmed = raw_name.trim();
    trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case(id)
        || STANDARD.contains(&trimmed.to_ascii_lowercase().as_str())
}

#[cfg(test)]
#[path = "../../../tests/unit/staff_model_settings_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/unit/staff_model_settings_error_tests.rs"]
mod error_tests;

#[cfg(test)]
#[path = "../../../tests/unit/staff_model_continuity_tests.rs"]
mod continuity_tests;
