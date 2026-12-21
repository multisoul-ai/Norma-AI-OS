//! 后端模型与按模型推理强度能力探测：在后台建一次 ACP 会话读出真实 `configOptions`，缓存在内存里。

use super::{config, owner};
use crate::app::MultisoulApp;
use brain::{Backend, BackendConfigCatalog, BackendKind, ModelChoice};
use gpui::Context;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ModelList {
    Loading,
    Ready(Vec<ModelChoice>),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BackendCatalog {
    Loading,
    Ready(BackendConfigCatalog),
    Failed(String),
}

impl MultisoulApp {
    /// 为还没读过（或上次失败）的后端各建一次会话读出真实模型与按模型强度档位。
    /// 设置页的 `model_lists` 保持只为非 Claude 后端填充；完整 `model_catalogs` 覆盖全部已安装后端。
    pub(super) fn discover_brain_models(&mut self, backends: Vec<Backend>, cx: &mut Context<Self>) {
        let Some(dir) = config::state_dir() else {
            return;
        };
        for backend in backends {
            let kind = backend.kind;
            let known = matches!(
                self.brain.model_catalogs.get(&kind),
                Some(BackendCatalog::Loading | BackendCatalog::Ready(_))
            );
            if known {
                continue;
            }
            self.brain
                .model_catalogs
                .insert(kind, BackendCatalog::Loading);
            if kind != BackendKind::ClaudeCode {
                self.brain.model_lists.insert(kind, ModelList::Loading);
            }
            let cwd = dir.clone();
            let work = cx.background_executor().spawn(async move {
                let path = std::env::join_paths(config::search_dirs())
                    .map(|joined| joined.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let env = vec![("PATH".to_string(), path)];
                brain::discover_backend_catalog(&backend, cwd, env)
                    .map_err(|error| error.to_string())
            });
            cx.spawn(async move |this, cx| {
                let result = work.await;
                let _ = this.update(cx, |app, cx| {
                    match result {
                        Ok(catalog) => {
                            if kind != BackendKind::ClaudeCode {
                                app.brain
                                    .model_lists
                                    .insert(kind, ModelList::Ready(catalog.model_choices()));
                            }
                            app.brain
                                .model_catalogs
                                .insert(kind, BackendCatalog::Ready(catalog));
                        }
                        Err(reason) => {
                            if kind != BackendKind::ClaudeCode {
                                app.brain
                                    .model_lists
                                    .insert(kind, ModelList::Failed(reason.clone()));
                            }
                            app.brain
                                .model_catalogs
                                .insert(kind, BackendCatalog::Failed(reason));
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// 进入工作空间幕僚时，若当前生效后端尚未探测能力目录，后台触发一次探测（无需先开设置页）。
    /// 使用独立 `catalog_probed` 门控避免子进程风暴，同时不抢占 `model_catalogs` 阻塞设置页安装后刷新。
    pub(crate) fn ensure_active_staff_model_catalog(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.brain_active_backend(cx) else {
            return;
        };
        if self.brain.model_catalogs.contains_key(&kind) || !self.brain.catalog_probed.insert(kind)
        {
            return;
        }
        let Some(dir) = config::state_dir() else {
            return;
        };
        let work = cx.background_executor().spawn(async move {
            brain::backend::detect(&dir.join("adapters"), &config::search_dirs())
        });
        cx.spawn(async move |this, cx| {
            let backends = work.await;
            let _ = this.update(cx, |app, cx| {
                app.brain.installed = backends.iter().map(|b| b.kind).collect();
                if matches!(
                    app.brain.model_catalogs.get(&kind),
                    Some(BackendCatalog::Loading | BackendCatalog::Ready(_))
                ) {
                    return;
                }
                let target: Vec<_> = backends.into_iter().filter(|b| b.kind == kind).collect();
                if target.is_empty() {
                    app.brain.model_catalogs.insert(
                        kind,
                        BackendCatalog::Failed("backend_not_installed".to_owned()),
                    );
                    cx.notify();
                    return;
                }
                app.discover_brain_models(target, cx);
            });
        })
        .detach();
    }

    /// 已读出的某后端模型 (id, 显示名)；还在读或失败时为空。
    pub(crate) fn brain_model_choices(&self, kind: BackendKind) -> Vec<(String, String)> {
        match self.brain.model_lists.get(&kind) {
            Some(ModelList::Ready(models)) => models
                .iter()
                .map(|model| (model.id.clone(), model.name.clone()))
                .collect(),
            _ => Vec::new(),
        }
    }

    pub(crate) fn brain_effective_settings(&self, cx: &gpui::App) -> Option<config::BrainSettings> {
        cx.try_global::<owner::SharedBrain>()
            .and_then(owner::SharedBrain::settings)
            .or_else(|| self.brain.settings.clone())
    }

    pub(crate) fn brain_active_backend(&self, cx: &gpui::App) -> Option<BackendKind> {
        let settings = self.brain_effective_settings(cx)?;
        settings
            .backend
            .or_else(|| self.brain.installed.first().copied())
    }

    pub(crate) fn brain_backend_catalog(&self, kind: BackendKind) -> Option<&BackendCatalog> {
        self.brain.model_catalogs.get(&kind)
    }

    pub(crate) fn brain_catalog_snapshots(&self) -> HashMap<BackendKind, BackendConfigCatalog> {
        self.brain
            .model_catalogs
            .iter()
            .filter_map(|(kind, state)| match state {
                BackendCatalog::Ready(catalog) => Some((*kind, catalog.clone())),
                _ => None,
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn set_brain_catalog_for_test(
        &mut self,
        kind: BackendKind,
        catalog: BackendCatalog,
    ) {
        if kind != BackendKind::ClaudeCode {
            match &catalog {
                BackendCatalog::Loading => {
                    self.brain.model_lists.insert(kind, ModelList::Loading);
                }
                BackendCatalog::Ready(cat) => {
                    self.brain
                        .model_lists
                        .insert(kind, ModelList::Ready(cat.model_choices()));
                }
                BackendCatalog::Failed(reason) => {
                    self.brain
                        .model_lists
                        .insert(kind, ModelList::Failed(reason.clone()));
                }
            }
        }
        self.brain.model_catalogs.insert(kind, catalog);
    }

    #[cfg(test)]
    pub(crate) fn set_brain_installed_for_test(&mut self, installed: Vec<BackendKind>) {
        self.brain.installed = installed;
    }
}
