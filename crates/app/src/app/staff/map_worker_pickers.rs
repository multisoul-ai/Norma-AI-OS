//! 推进决策卡与提案卡共用的 ACP Worker 引擎（Claude Code / Codex / Antigravity）、模型与思考强度选择器。

use super::*;
use gpui::{div, prelude::*, px, rgba, Div};
use ui::component::{
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
    Disableable, Sizable,
};
use ui::i18n::text as t;

impl MultisoulApp {
    /// D3 一期仅开放强风控 ACP 引擎（Claude Code / Codex / Antigravity），联动模型与思考强度选择器。
    pub(super) fn render_agent_choice_pills(
        &self,
        draft_key: String,
        selected: &str,
        id_prefix: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.staff_theme();
        let avail = self.map_worker_backend_availability();
        let mut row = div().flex().items_center().flex_wrap().gap(px(5.)).child(
            div()
                .text_size(px(11.))
                .text_color(rgba(theme.text_secondary))
                .child(t("staff.card.agent_picker")),
        );
        let hosted = self
            .staff
            .ws
            .maps
            .get(&draft_key)
            .is_some_and(|m| m.host_schedule.is_some());
        for (kind, installed) in avail {
            if hosted && kind.slug() != "claude" {
                continue;
            }
            let slug = kind.slug().to_owned();
            let is_selected = slug.eq_ignore_ascii_case(selected);
            let key = draft_key.clone();
            let chosen = slug.clone();
            let btn_id = format!("{id_prefix}-agent-{slug}");
            let sel = btn_id.clone();
            let label = if installed {
                kind.label().to_owned()
            } else {
                format!("{} ({})", kind.label(), t("staff.map_worker.not_installed"))
            };
            row = row.child(
                Button::new(gpui::SharedString::from(btn_id))
                    .debug_selector(move || sel.clone())
                    .custom(self.staff_button_style(is_selected, cx))
                    .xsmall()
                    .h(px(23.))
                    .px(px(8.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(if is_selected {
                        self.staff_selected_line()
                    } else {
                        self.staff_line()
                    }))
                    .disabled(!installed)
                    .label(label)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.staff
                            .ws
                            .approval_agent_draft
                            .insert(key.clone(), chosen.clone());
                        app.staff.ws.approval_model_draft.remove(&key);
                        app.staff.ws.approval_effort_draft.remove(&key);
                        cx.notify();
                    })),
            );
        }
        if let Some(kind) = brain::BackendKind::from_slug(selected) {
            let models = self.map_worker_model_options_for(kind);
            if !models.is_empty() {
                row = self.append_model_and_effort_menus(row, draft_key, id_prefix, &models, cx);
            }
        }
        row
    }

    fn append_model_and_effort_menus(
        &self,
        mut row: Div,
        draft_key: String,
        id_prefix: &str,
        models: &[super::map_worker_bar::MapWorkerModelOption],
        cx: &mut Context<Self>,
    ) -> Div {
        let cur_model = self
            .staff
            .ws
            .approval_model_draft
            .get(&draft_key)
            .cloned()
            .flatten();
        let model_label = cur_model
            .as_deref()
            .and_then(|id| {
                models
                    .iter()
                    .find(|(m, _, _)| m == id)
                    .map(|(_, n, _)| n.clone())
            })
            .unwrap_or_else(|| t("staff.map_worker.model_default").to_owned());
        let m_key = draft_key.clone();
        let m_app = cx.weak_entity();
        let m_list: Vec<(String, String)> = models
            .iter()
            .map(|(id, name, _)| (id.clone(), name.clone()))
            .collect();
        let cur_model_chk = cur_model.clone();
        row = row.child(
            Button::new(gpui::SharedString::from(format!("{id_prefix}-model")))
                .custom(self.staff_neutral_style(cx))
                .xsmall()
                .h(px(23.))
                .px(px(8.))
                .rounded_full()
                .label(model_label)
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    let app_d = m_app.clone();
                    let k_d = m_key.clone();
                    menu = menu.item(
                        PopupMenuItem::new(t("staff.map_worker.model_default"))
                            .checked(cur_model_chk.is_none())
                            .on_click(move |_, _, cx| {
                                let k = k_d.clone();
                                let _ = app_d.update(cx, |app, cx| {
                                    app.staff.ws.approval_model_draft.insert(k.clone(), None);
                                    app.staff.ws.approval_effort_draft.remove(&k);
                                    cx.notify();
                                });
                            }),
                    );
                    for (mid, mname) in &m_list {
                        let app = m_app.clone();
                        let k = m_key.clone();
                        let pick = mid.clone();
                        menu = menu.item(
                            PopupMenuItem::new(mname.clone())
                                .checked(cur_model_chk.as_deref() == Some(mid.as_str()))
                                .on_click(move |_, _, cx| {
                                    let k = k.clone();
                                    let pick = pick.clone();
                                    let _ = app.update(cx, |app, cx| {
                                        app.staff
                                            .ws
                                            .approval_model_draft
                                            .insert(k.clone(), Some(pick));
                                        app.staff.ws.approval_effort_draft.remove(&k);
                                        cx.notify();
                                    });
                                }),
                        );
                    }
                    menu
                }),
        );

        let efforts: Vec<(String, String)> = cur_model
            .as_deref()
            .and_then(|id| {
                models
                    .iter()
                    .find(|(m, _, _)| m == id)
                    .map(|(_, _, e)| e.clone())
            })
            .or_else(|| models.first().map(|(_, _, e)| e.clone()))
            .unwrap_or_default();
        if !efforts.is_empty() {
            let cur_effort = self
                .staff
                .ws
                .approval_effort_draft
                .get(&draft_key)
                .cloned()
                .flatten();
            let effort_label = cur_effort
                .as_deref()
                .and_then(|id| {
                    efforts
                        .iter()
                        .find(|(e, _)| e == id)
                        .map(|(_, n)| n.clone())
                })
                .unwrap_or_else(|| t("staff.map_worker.effort_default").to_owned());
            let e_key = draft_key;
            let e_app = cx.weak_entity();
            let cur_eff_chk = cur_effort;
            row = row.child(
                Button::new(gpui::SharedString::from(format!("{id_prefix}-effort")))
                    .custom(self.staff_neutral_style(cx))
                    .xsmall()
                    .h(px(23.))
                    .px(px(8.))
                    .rounded_full()
                    .label(effort_label)
                    .dropdown_caret(true)
                    .dropdown_menu(move |mut menu, _, _| {
                        let app_d = e_app.clone();
                        let k_d = e_key.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t("staff.map_worker.effort_default"))
                                .checked(cur_eff_chk.is_none())
                                .on_click(move |_, _, cx| {
                                    let k = k_d.clone();
                                    let _ = app_d.update(cx, |app, cx| {
                                        app.staff.ws.approval_effort_draft.insert(k, None);
                                        cx.notify();
                                    });
                                }),
                        );
                        for (eid, ename) in &efforts {
                            let app = e_app.clone();
                            let k = e_key.clone();
                            let pick = eid.clone();
                            menu = menu.item(
                                PopupMenuItem::new(ename.clone())
                                    .checked(cur_eff_chk.as_deref() == Some(eid.as_str()))
                                    .on_click(move |_, _, cx| {
                                        let k = k.clone();
                                        let pick = pick.clone();
                                        let _ = app.update(cx, |app, cx| {
                                            app.staff
                                                .ws
                                                .approval_effort_draft
                                                .insert(k, Some(pick));
                                            cx.notify();
                                        });
                                    }),
                            );
                        }
                        menu
                    }),
            );
        }
        row
    }
}
