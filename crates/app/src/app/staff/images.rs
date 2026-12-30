//! 幕僚图片走既有聊天上传：PNG/JPEG、2 MiB、边长 2048、每条最多 4 张，写入 `.mobile-images`。
use super::*;
use gpui::{div, img, prelude::*, px, Context, Focusable, ObjectFit};
use std::{fs, path::PathBuf};
use ui::component::{
    button::{Button, ButtonVariants},
    Disableable, IconName, Sizable,
};
use ui::i18n::text as t;

mod codec;
pub(super) use codec::{
    prepare_staff_clipboard_image, staff_can_send, staff_image_from_clipboard, staff_outgoing,
    store_picked_image,
};

fn draft_preview(path: PathBuf) -> gpui::Img {
    // GPUI 默认以原图宽高比参与布局，Cover 只影响绘制。
    img(path)
        .size_full()
        .aspect_square()
        .rounded(px(10.))
        .object_fit(ObjectFit::Cover)
}

impl MultisoulApp {
    pub(super) fn current_staff_image_key(&self) -> Option<StaffImageDraftKey> {
        Some(StaffImageDraftKey {
            workspace: self.staff_attachment_workspace()?,
            task: self
                .staff
                .ws
                .chat_wish()
                .map(|w| format!("wish:{}", w.id))
                .or_else(|| self.staff.selected.clone())
                .unwrap_or_default(),
        })
    }

    pub(super) fn current_staff_images(&self) -> &[String] {
        if self.staff.images_key == self.current_staff_image_key() {
            &self.staff.images
        } else {
            &[]
        }
    }

    fn staff_image_upload_count(&self, workspace: &str) -> usize {
        usize::from(
            self.staff
                .image_uploads
                .get(workspace)
                .copied()
                .unwrap_or(0),
        )
    }

    pub(super) fn staff_image_uploads_active(&self) -> usize {
        self.staff_attachment_workspace()
            .as_deref()
            .map_or(0, |workspace| self.staff_image_upload_count(workspace))
    }

    fn increment_staff_image_upload(&mut self, workspace: &str) {
        self.staff
            .image_uploads
            .entry(workspace.to_owned())
            .and_modify(|count| *count = count.saturating_add(1))
            .or_insert(1);
    }

    fn decrement_staff_image_upload(&mut self, workspace: &str) {
        if let Some(count) = self.staff.image_uploads.get_mut(workspace) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.staff.image_uploads.remove(workspace);
            }
        }
    }

    pub(crate) fn sync_staff_images_slot(&mut self) {
        let next_key = self.current_staff_image_key();
        self.switch_staff_image_slot(next_key);
    }

    fn switch_staff_image_slot(&mut self, next_key: Option<StaffImageDraftKey>) {
        if self.staff.images_key == next_key {
            return;
        }
        let prev_key = self.staff.images_key.take();
        let prev_images = std::mem::take(&mut self.staff.images);
        if let Some(key) = prev_key {
            if !prev_images.is_empty()
                && !self
                    .staff
                    .discarded_image_workspaces
                    .contains(&key.workspace)
            {
                self.staff.image_drafts.insert(key, prev_images);
            }
        }
        self.staff.images = next_key
            .as_ref()
            .and_then(|key| self.staff.image_drafts.remove(key))
            .unwrap_or_default();
        self.staff.images_key = next_key;
    }

    pub(super) fn stash_staff_images(&mut self, next: Option<String>) {
        self.sync_staff_images_slot();
        let next_key = self
            .staff_attachment_workspace()
            .map(|workspace| StaffImageDraftKey {
                workspace,
                task: next.unwrap_or_default(),
            });
        self.switch_staff_image_slot(next_key);
    }

    pub(super) fn clear_sent_staff_images(&mut self, key: Option<&StaffImageDraftKey>) {
        self.sync_staff_images_slot();
        match key {
            Some(key) if self.staff.images_key.as_ref() == Some(key) => {
                self.staff.images.clear();
            }
            Some(key) => {
                self.staff.image_drafts.remove(key);
            }
            None => {
                self.staff.images.clear();
            }
        }
    }

    pub(crate) fn discard_staff_images_for_workspace(
        &mut self,
        workspace: &str,
        cx: &mut Context<Self>,
    ) {
        self.staff
            .discarded_image_workspaces
            .insert(workspace.to_owned());
        let mut removed = Vec::new();
        if self
            .staff
            .images_key
            .as_ref()
            .is_some_and(|key| key.workspace == workspace)
        {
            self.staff.images_key = None;
            removed.extend(std::mem::take(&mut self.staff.images));
        }
        let keys: Vec<_> = self
            .staff
            .image_drafts
            .keys()
            .filter(|key| key.workspace == workspace)
            .cloned()
            .collect();
        for key in keys {
            if let Some(items) = self.staff.image_drafts.remove(&key) {
                removed.extend(items);
            }
        }
        for path in removed {
            self.delete_unreferenced_staff_image(path, cx);
        }
    }

    pub(super) fn staff_image_chips(
        &self,
        chat_width: Option<f32>,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let images = self.current_staff_images();
        // 矮窗的七行草稿与两排预览会把发送栏推出窗口。扣除两侧各 2px 边框、
        // 20px 外边距及 8+4px 内边距，剩余宽度在图片与 10px 间隙间均分。
        let side = match chat_width {
            Some(width) if window.viewport_size().height < px(720.) => {
                let count = images.len().max(1) as f32;
                let available = (width - 68. - (count - 1.) * 10.) / count;
                // 520px 高度下，筛选条、愿望标签和换行的工具栏还需要约三行正文的空间。
                let has_context = self.staff.ws.project_pulse_filter.is_some()
                    || self.staff.ws.attached_wish_id.is_some();
                let max_side = if has_context && window.viewport_size().height < px(600.) {
                    60.
                } else {
                    120.
                };
                px(available.floor().min(max_side))
            }
            _ => px(120.),
        };
        let mut row = div().flex().flex_none().flex_wrap().gap(px(10.)).px(px(4.));
        let disabled = self.staff.busy || self.staff_image_uploads_active() > 0;
        for (index, path) in images.iter().enumerate() {
            let group = format!("staff-preview-{index}");
            let path = PathBuf::from(path);
            let remove = Button::new(("staff-image-remove", index))
                .debug_selector(move || format!("staff-image-remove-{index}"))
                .custom(self.staff_image_remove_style(cx))
                .with_size(px(18.))
                .size(px(22.))
                .rounded_full()
                .opacity(0.)
                .group_hover(group.clone(), |style| style.opacity(1.))
                .focus(|style| style.opacity(1.))
                .icon(IconName::Close)
                .map(self.composer_hint(t("staff.remove_image")))
                .disabled(disabled)
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.remove_staff_image(index, cx);
                    if let Some(input) = &app.staff.input {
                        input.focus_handle(cx).focus(window, cx);
                    }
                }));
            row = row.child(
                div()
                    .id(("staff-image", index))
                    .debug_selector(move || format!("staff-image-{index}"))
                    .group(group)
                    .size(side)
                    .flex_none()
                    .child(
                        draft_preview(path)
                            .debug_selector(move || format!("staff-preview-content-{index}")),
                    )
                    .child(div().absolute().top(px(5.)).right(px(5.)).child(remove)),
            );
        }
        row
    }

    fn prepare_staff_image_upload(
        &mut self,
        cx: &gpui::App,
    ) -> Result<StaffImageDraftKey, &'static str> {
        self.sync_staff_images_slot();
        self.staff_ready_with_cx(cx)?;
        let workspace = self
            .staff_attachment_workspace()
            .ok_or("island.staff_no_workspace")?;
        self.staff.discarded_image_workspaces.remove(&workspace);
        if self.staff.images.len() + self.staff_image_upload_count(&workspace)
            >= norma::protocol::MAX_CHAT_IMAGES
        {
            return Err("too_many_images");
        }
        Ok(StaffImageDraftKey {
            workspace,
            task: self
                .staff
                .ws
                .chat_wish()
                .map(|w| format!("wish:{}", w.id))
                .or_else(|| self.staff.selected.clone())
                .unwrap_or_default(),
        })
    }

    /// 有图片时吃掉粘贴，缩进既有上传限制后收成附件。没有图片时返回 false，文字照常进输入框。
    pub(super) fn paste_staff_clipboard_image(&mut self, cx: &mut Context<Self>) -> bool {
        let item = cx.read_from_clipboard();
        let Some(image) = staff_image_from_clipboard(
            crate::app::clipboard_image::read_clipboard_image_first(None),
            item.as_ref(),
        ) else {
            return false;
        };
        self.paste_staff_image_value(image, cx);
        true
    }

    pub(super) fn paste_staff_image_value(&mut self, image: gpui::Image, cx: &mut Context<Self>) {
        if self.staff.busy {
            return;
        }
        let key = match self.prepare_staff_image_upload(cx) {
            Ok(key) => key,
            Err(reason) => {
                self.staff.error = Some(super::error_message(reason.to_owned()));
                self.notify_staff(cx);
                return;
            }
        };
        let database = self.database_paths.app_db_path().to_path_buf();
        let workspace = key.workspace.clone();
        self.increment_staff_image_upload(&workspace);
        self.staff.error = None;
        self.notify_staff(cx);
        cx.spawn(async move |app, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move {
                    let bytes = prepare_staff_clipboard_image(&image)?;
                    crate::mobile::accept_chat_image(&database, &workspace, &bytes)
                })
                .await;
            let _ = app.update(cx, |app, cx| app.finish_staff_image_upload(key, saved, cx));
        })
        .detach();
    }

    pub(super) fn pick_staff_image(&mut self, cx: &mut Context<Self>) {
        let title = t("staff.attach_image").to_owned();
        self.pick_staff_image_with(
            async move { crate::app::file_picker::pick_chat_image(&title).await },
            cx,
        );
    }

    pub(super) fn pick_staff_image_with(
        &mut self,
        picker: impl std::future::Future<Output = Option<PathBuf>> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.sync_staff_images_slot();
        if self.staff.busy || self.staff_image_uploads_active() > 0 {
            return;
        }
        let key = match self.prepare_staff_image_upload(cx) {
            Ok(key) => key,
            Err(reason) => {
                self.staff.error = Some(super::error_message(reason.to_owned()));
                self.notify_staff(cx);
                return;
            }
        };
        let database = self.database_paths.app_db_path().to_path_buf();
        let workspace = key.workspace.clone();
        self.increment_staff_image_upload(&workspace);
        self.staff.error = None;
        self.notify_staff(cx);
        cx.spawn(async move |app, cx| {
            let picked = picker.await;
            let saved = match picked {
                Some(path) => {
                    cx.background_executor()
                        .spawn(async move { store_picked_image(&database, &workspace, &path) })
                        .await
                }
                None => Err("cancelled"),
            };
            let _ = app.update(cx, |app, cx| app.finish_staff_image_upload(key, saved, cx));
        })
        .detach();
    }

    fn finish_staff_image_upload(
        &mut self,
        key: StaffImageDraftKey,
        saved: Result<String, &'static str>,
        cx: &mut Context<Self>,
    ) {
        self.sync_staff_images_slot();
        self.decrement_staff_image_upload(&key.workspace);
        let same_workspace =
            self.staff_attachment_workspace().as_deref() == Some(key.workspace.as_str());
        match saved {
            Ok(path) => {
                if self
                    .staff
                    .discarded_image_workspaces
                    .contains(&key.workspace)
                {
                    self.delete_unreferenced_staff_image(path, cx);
                } else {
                    self.attach_staff_image(key, path, same_workspace, cx);
                }
            }
            Err("cancelled") => {}
            Err(error) if same_workspace => {
                self.staff.error = Some(super::error_message(error.to_owned()));
            }
            Err(_) => {}
        }
        self.notify_staff(cx);
    }

    fn attach_staff_image(
        &mut self,
        key: StaffImageDraftKey,
        path: String,
        same_workspace: bool,
        cx: &mut Context<Self>,
    ) {
        let exceeded = {
            let slot = if self.staff.images_key.as_ref() == Some(&key) {
                &mut self.staff.images
            } else {
                self.staff.image_drafts.entry(key).or_default()
            };
            if slot.len() >= norma::protocol::MAX_CHAT_IMAGES {
                true
            } else {
                if slot.iter().all(|old| old != &path) {
                    slot.push(path.clone());
                }
                false
            }
        };
        self.persist_inputs(cx);
        if exceeded {
            if same_workspace {
                self.staff.error = Some(super::error_message("too_many_images".into()));
            }
            self.delete_unreferenced_staff_image(path, cx);
        }
    }

    pub(super) fn remove_staff_image(&mut self, index: usize, cx: &mut Context<Self>) {
        self.sync_staff_images_slot();
        if index >= self.staff.images.len() {
            return;
        }
        let path = self.staff.images.remove(index);
        self.persist_inputs(cx);
        self.delete_unreferenced_staff_image(path, cx);
        self.notify_staff(cx);
    }

    fn delete_unreferenced_staff_image(&self, path: String, cx: &mut Context<Self>) {
        if !self.staff_image_referenced(&path) {
            cx.background_executor()
                .spawn(async move {
                    let _ = fs::remove_file(path);
                })
                .detach();
        }
    }

    fn staff_image_referenced(&self, path: &str) -> bool {
        self.staff.images.iter().any(|item| item == path)
            || self
                .staff
                .image_drafts
                .values()
                .any(|items| items.iter().any(|item| item == path))
            || self.staff.tasks.values().any(|task| {
                task.messages.iter().any(|message| match message {
                    norma::protocol::TaskMessage::User { text } => text.contains(path),
                    _ => false,
                })
            })
            || self
                .staff
                .ws
                .messages
                .iter()
                .any(|record| match &record.message {
                    norma::protocol::TaskMessage::User { text } => text.contains(path),
                    _ => false,
                })
            || self.staff.ws.pending_wake.contains_text(path)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/staff_image_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/unit/staff_image_workspace_tests.rs"]
mod workspace_tests;
