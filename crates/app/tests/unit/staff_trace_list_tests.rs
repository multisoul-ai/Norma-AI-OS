use super::*;
use gpui::ListOffset;

/// 40 条倒序执行记录已满。首条为 120，读到第 5 行（116）时新增两条，
/// 116 应移动到第 7 行并保留 3px 偏移；回到顶端后再追加一条，应跟随最新记录。
#[test]
fn trace_list_preserves_reading_position_across_bursts() {
    let state = ListState::new(40, ListAlignment::Top, px(0.));
    state.scroll_to(ListOffset {
        item_ix: 4,
        offset_in_item: px(3.),
    });
    sync_trace_rows(&state, 40, Some(120), Some(122));
    assert_eq!(state.item_count(), 40, "头部新增两条同时淘汰尾部两条");
    assert_eq!(
        state.logical_scroll_top(),
        ListOffset {
            item_ix: 6,
            offset_in_item: px(3.)
        },
        "阅读旧记录不跳行"
    );
    state.scroll_to(ListOffset::default());
    sync_trace_rows(&state, 40, Some(122), Some(123));
    assert_eq!(
        state.logical_scroll_top(),
        ListOffset::default(),
        "顶部继续显示最新记录"
    );
}

/// 先显示有表格的回复并输入首字让发送按钮可用，再交错送入 3 次非空草稿和执行流通知。
/// 逐帧绘制时消息渲染次数应保持不变，最后清空草稿触发宿主刷新时消息缓存应正常失效。
#[test]
fn draft_edits_and_trace_notifications_reuse_message_layout() {
    use super::super::composer_model_picker_tests::{
        rich_codex_catalog, setup_staff_composer_window, ScopedTestBrainDir,
    };
    use crate::app::brain_host::BackendCatalog;
    use norma::protocol::{ReplyStatus, ReplyTrigger, StaffReply};

    let dir = tempfile::tempdir().expect("isolated dir");
    let _env = ScopedTestBrainDir::set(&dir.path().join("brain"));
    let mut test = gpui::TestAppContext::single();
    let (app, cx) = setup_staff_composer_window(
        &mut test,
        dir.path(),
        BackendCatalog::Ready(rich_codex_catalog()),
    );
    let input = app.update_in(cx, |app, window, cx| {
        let mut reply = StaffReply::new(1, ReplyTrigger::User);
        reply.push_text("| A | B |\n|---|---|\n| 1 | 2 |");
        reply.finish(ReplyStatus::Done, 100);
        app.staff.ws.streaming_reply = Some(reply);
        app.staff.ws.sync_list_count();
        app.staff.ws.map_worker_drawer_open = true;
        app.trace_view("map", cx);
        let input = app.staff.input.clone().expect("composer");
        input.update(cx, |field, cx| field.replace_all("a", window, cx));
        cx.notify();
        input
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let before = app.read_with(cx, |app, _| app.staff.ws.message_render_count);
    assert!(before > 0, "先完成一次真实的消息布局");
    for draft in ["ab", "abc", "abcd"] {
        input.update_in(cx, |field, window, cx| field.replace_all(draft, window, cx));
        app.update(cx, |app, cx| app.notify_worker_trace("map", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    assert_eq!(
        app.read_with(cx, |app, _| app.staff.ws.message_render_count),
        before,
        "输入和执行流的局部刷新都不应重排消息"
    );
    input.update_in(cx, |field, window, cx| field.replace_all("", window, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        app.read_with(cx, |app, _| app.staff.ws.message_render_count) > before,
        "宿主刷新后消息区能正常失效"
    );
}
