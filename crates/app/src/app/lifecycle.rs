use crate::app::MultisoulApp;

impl MultisoulApp {
    pub(crate) fn stop_project(&mut self, cx: &mut gpui::Context<Self>) {
        self.stop_doubao_voice(cx);
        self.stop_gpt_live_voice(cx);
        crate::workspace::sessions::remove(cx.entity_id(), cx);
        self.unregister_workspace_window_if_needed(cx);
        self.release_brain_client();
        let prev_workspace = self.workspace_id.take();
        self.workspace_route_id = None;
        if let Some(workspace) = prev_workspace {
            self.discard_staff_images_for_workspace(&workspace, cx);
        }
        self.sync_staff_images_slot();
        self.workspace_state.current_root = None;
        self.project_window = None;
        self.background_project = false;
        self.background_restore = None;
        self.pending_agent_submissions.clear();
        let _ = self.session_reply_queue.interrupt_all();
        self.agent_task_coordinator = None;
        self.agent_runtime = None;
        self.dialogue.on_window_closed();
        self.voice.cancel_speech_task();
        self.voice.cancel_speech_session();
        self.flush_persistence_now();
        self.runtime.kill_all();
    }
}

impl Drop for MultisoulApp {
    fn drop(&mut self) {
        self.doubao.stop();
        self.gpt_live.stop();
        self.dialogue.on_window_closed();
        self.voice.cancel_speech_task();
        self.voice.cancel_speech_session();
        self.flush_persistence_now();
        self.runtime.kill_all();
    }
}
