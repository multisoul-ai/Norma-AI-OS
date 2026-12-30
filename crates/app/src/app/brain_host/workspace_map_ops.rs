//! 工作空间级幕僚 `wish` / `map` 命令后台原子落盘与实时 UI/胶囊推送。

use super::*;
use crate::app::staff::workspace_state::{StaffRightPaneMode, StaffRightTab};
use brain::knowledge_map::{compute_metrics, MapReceipt, NodeStatusUpdate};
use brain::session_store::maps::ExpandFogRequest;
use brain::session_store::now_ms;
use norma::protocol::{
    DecisionActor, DecisionKind, DecisionRecord, DecisionState, KnowledgeMap, MapNodeRef,
    MapUpdateSummary, StaffMapOp, StaffPart, StaffWishOp, WishStatus,
};
use serde_json::json;

impl MultisoulApp {
    pub(super) fn execute_workspace_wish_op(
        &mut self,
        ws_id: String,
        op: StaffWishOp,
        cx: &mut Context<Self>,
    ) -> Result<gpui::Task<Result<String, String>>, String> {
        let store = self
            .workspace_session_store()
            .ok_or_else(|| "island.staff_loading".to_owned())?;
        let parent = self.staff.ws.active_turn_wish_id.clone();
        if let Some(id) = &parent {
            match &op {
                StaffWishOp::List => {}
                StaffWishOp::Update {
                    wish_id,
                    area_id: None,
                    ..
                } if wish_id == id => {}
                _ => return Err("staff.invalid_source".into()),
            }
        }
        let catalog = self.workspace_area_catalog_for(&ws_id);
        let bg_ws = ws_id.clone();
        let work = cx.background_executor().spawn(async move {
            match op {
                StaffWishOp::List => {
                    let snap = store
                        .list_wishes_versioned(&bg_ws)
                        .map_err(|e| e.to_string())?;
                    let active: Vec<_> = snap
                        .wishes
                        .iter()
                        .filter(|w| {
                            w.status != WishStatus::Archived
                                && parent.as_ref().is_none_or(|id| &w.id == id)
                        })
                        .cloned()
                        .collect();
                    Ok::<_, String>((
                        json!({ "ok": true, "wishes": active }).to_string(),
                        Some(snap),
                    ))
                }
                StaffWishOp::Create {
                    owner,
                    title,
                    area_id,
                    note,
                } => {
                    let project_name = area_id
                        .as_deref()
                        .and_then(|id| catalog.name_of(id).map(str::to_owned));
                    let (wish, snap) = store
                        .staff_create_wish_versioned(
                            &bg_ws,
                            owner,
                            title,
                            area_id,
                            project_name,
                            note,
                        )
                        .map_err(|e| e.to_string())?;
                    Ok::<_, String>((
                        json!({ "ok": true, "wish_id": wish.id, "wish": wish }).to_string(),
                        Some(snap),
                    ))
                }
                StaffWishOp::Update {
                    wish_id,
                    title,
                    note,
                    area_id,
                } => match store
                    .staff_update_wish_versioned(&bg_ws, &wish_id, title, note, area_id, &catalog)
                {
                    Ok((wish, snap)) => Ok((
                        json!({ "ok": true, "wish_id": wish.id, "wish": wish }).to_string(),
                        Some(snap),
                    )),
                    Err(err) => Ok((err.to_receipt_json().to_string(), None)),
                },
            }
        });
        Ok(cx.spawn(async move |app, cx| {
            let (out, updated_snap) = work.await?;
            if let Some(snap) = updated_snap {
                let _ = app.update(cx, |app, cx| {
                    if app.desktop_workspace.active_id.as_deref() == Some(ws_id.as_str())
                        && app
                            .staff
                            .ws
                            .apply_wishes_snapshot(snap.wishes, snap.version)
                    {
                        cx.notify();
                    }
                });
            }
            Ok(out)
        }))
    }

    pub(super) fn execute_workspace_map_op(
        &mut self,
        ws_id: String,
        op: StaffMapOp,
        worker_run: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<gpui::Task<Result<String, String>>, String> {
        let is_map_worker = worker_run.is_some();
        if !is_map_worker {
            if let Some(parent) = &self.staff.ws.active_turn_wish_id {
                let owns = |id: &str| {
                    self.staff
                        .ws
                        .maps
                        .get(id)
                        .is_some_and(|m| &m.wish_id == parent)
                };
                let allowed = match &op {
                    StaffMapOp::Get { id } => id == parent || owns(id),
                    StaffMapOp::Create { wish_id, .. } => wish_id == parent,
                    StaffMapOp::Patch { map_id, .. } | StaffMapOp::ExpandFog { map_id, .. } => {
                        owns(map_id)
                            && self
                                .staff
                                .ws
                                .maps
                                .get(map_id)
                                .is_some_and(|m| !m.execution_approved)
                    }
                    StaffMapOp::SetNodeStatus { .. } => false,
                    StaffMapOp::Worker { action } => owns(action.map_id()),
                };
                if !allowed {
                    return Err("map.not_found".into());
                }
            }
        }
        if let StaffMapOp::Worker { action } = op {
            return self.execute_workspace_map_worker_action(action, cx);
        }
        let store = self
            .workspace_session_store()
            .ok_or_else(|| "island.staff_loading".to_owned())?;
        let catalog = self.workspace_area_catalog_for(&ws_id);
        let anchor_seq = self
            .staff
            .ws
            .session_meta
            .as_ref()
            .filter(|_| self.staff.ws.loaded_workspace_id.as_deref() == Some(ws_id.as_str()))
            .map(|m| m.last_message_seq.saturating_add(1));
        let bg_ws = ws_id.clone();
        let work = cx.background_executor().spawn(async move {
            match op {
                StaffMapOp::Get { id } => match store.load_active_map(&bg_ws, &id) {
                    Ok(map) => {
                        let metrics = compute_metrics(&map);
                        Ok::<_, String>((
                            json!({ "ok": true, "map": map, "metrics": {
                                "remaining_count": metrics.remaining_count,
                                "done_count": metrics.done_count,
                                "fog_count": metrics.fog_count,
                                "frontier": metrics.frontier,
                                "layers": metrics.layers,
                            } })
                            .to_string(),
                            None,
                        ))
                    }
                    Err(err) => Ok((err.to_receipt_json().to_string(), None)),
                },
                StaffMapOp::Create { wish_id, payload } => {
                    match store.create_knowledge_map_versioned(
                        &bg_ws, &wish_id, payload, &catalog, anchor_seq,
                    ) {
                        Ok((map, receipt, wishes_snap)) => {
                            let milestone = build_map_milestone(
                                &bg_ws,
                                &map,
                                "milestone:create",
                                format!("nodes={}", map.nodes.len()),
                                anchor_seq,
                            );
                            let _ = store.append_decision(&milestone);
                            Ok((
                                serde_json::to_string(&receipt).unwrap_or_default(),
                                Some((
                                    map,
                                    receipt,
                                    "create".to_owned(),
                                    Some(wishes_snap),
                                    Some(milestone),
                                )),
                            ))
                        }
                        Err(err) => Ok((err.to_receipt_json().to_string(), None)),
                    }
                }
                StaffMapOp::Patch {
                    map_id,
                    expected_revision,
                    ops,
                } => match store.patch_knowledge_map(
                    &bg_ws,
                    &map_id,
                    expected_revision,
                    ops,
                    &catalog,
                    anchor_seq,
                ) {
                    Ok((map, receipt)) => Ok((
                        serde_json::to_string(&receipt).unwrap_or_default(),
                        Some((map, receipt, "patch".to_owned(), None, None)),
                    )),
                    Err(err) => Ok((err.to_receipt_json().to_string(), None)),
                },
                StaffMapOp::ExpandFog {
                    map_id,
                    expected_revision,
                    fog_node_id,
                    payload,
                } => match store.expand_knowledge_map_fog(ExpandFogRequest {
                    desktop_workspace_id: &bg_ws,
                    map_id: &map_id,
                    expected_revision,
                    fog_node_id: &fog_node_id,
                    payload,
                    catalog: &catalog,
                    anchor_seq,
                }) {
                    Ok((map, receipt)) => {
                        let milestone = build_map_milestone(
                            &bg_ws,
                            &map,
                            "milestone:expand_fog",
                            format!("rev={}", map.revision),
                            anchor_seq,
                        );
                        let _ = store.append_decision(&milestone);
                        Ok((
                            serde_json::to_string(&receipt).unwrap_or_default(),
                            Some((map, receipt, "expand-fog".to_owned(), None, Some(milestone))),
                        ))
                    }
                    Err(err) => Ok((err.to_receipt_json().to_string(), None)),
                },
                StaffMapOp::SetNodeStatus {
                    map_id,
                    expected_revision,
                    node_id,
                    status,
                    summary,
                    artifact_refs,
                    reason,
                } => {
                    let update = NodeStatusUpdate {
                        expected_revision,
                        node_id,
                        status,
                        summary,
                        artifact_refs,
                        reason,
                        now_ms: now_ms(),
                        anchor_seq,
                    };
                    let res = if let Some(run) = worker_run {
                        store.apply_worker_receipt(&bg_ws, &map_id, update, &run, || {
                            super::map_worker_runtime::active_run_id(&bg_ws, &map_id).as_ref()
                                == Some(&run)
                        })
                    } else {
                        store.ai_set_node_status(&bg_ws, &map_id, update)
                    };
                    match res {
                        Ok((map, receipt)) => Ok((
                            serde_json::to_string(&receipt).unwrap_or_default(),
                            Some((map, receipt, "set-node-status".to_owned(), None, None)),
                        )),
                        Err(err) => Ok((err.to_receipt_json().to_string(), None)),
                    }
                }
                StaffMapOp::Worker { .. } => unreachable!("handled before background spawn"),
            }
        });
        Ok(cx.spawn(async move |app, cx| {
            let (out, updated) = work.await?;
            if let Some((map, receipt, api_cmd, wishes, milestone)) = updated {
                let _ = app.update(cx, |app, cx| {
                    if app.desktop_workspace.active_id.as_deref() != Some(ws_id.as_str()) {
                        return;
                    }
                    if app
                        .staff
                        .ws
                        .maps
                        .get(&map.id)
                        .is_some_and(|m| m.revision > map.revision)
                    {
                        return;
                    }
                    // 独立 Worker 的更新只属于它的推进图。建图时可能尚未绑定前台愿望。
                    let ws = &mut app.staff.ws;
                    let belongs = ws
                        .active_turn_wish_id
                        .as_deref()
                        .map_or(api_cmd == "create", |id| id == map.wish_id);
                    if !is_map_worker && belongs {
                        if let Some(reply) = ws.streaming_reply.as_mut() {
                            reply.push_card(StaffPart::MapUpdate(map_update_capsule(
                                &map, &receipt, &api_cmd,
                            )));
                            ws.remeasure_last_item();
                        }
                    }
                    if let Some(snap) = wishes {
                        app.staff
                            .ws
                            .apply_wishes_snapshot(snap.wishes, snap.version);
                    }
                    if let Some(milestone) = milestone {
                        app.staff.ws.decisions.insert(0, milestone);
                    }
                    let should_auto_focus = app.staff.ws.wishes.iter().any(|wish| {
                        wish.id == map.wish_id
                            && wish.status != norma::protocol::WishStatus::Archived
                            && wish.map_id.as_deref() == Some(map.id.as_str())
                    }) && !is_map_worker
                        && app
                            .staff
                            .ws
                            .chat_wish()
                            .is_some_and(|w| w.id == map.wish_id);
                    app.staff
                        .ws
                        .mark_nodes_highlighted(&map.id, &receipt.changed_node_ids);
                    cx.spawn(async move |app, cx| {
                        cx.background_executor()
                            .timer(crate::app::staff::workspace_state::MAP_HIGHLIGHT_DURATION)
                            .await;
                        let _ = app.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                    let map_wish = map.wish_id.clone();
                    let map_id = map.id.clone();
                    app.staff.ws.maps.insert(map_id.clone(), map);
                    // 地图写入后再重测末条高度，确保紧随建图出现的推进决策卡完整滚入可视区域不被底部裁切。
                    app.staff.ws.remeasure_last_item();
                    if should_auto_focus {
                        app.staff.ws.focused_wish_id = Some(map_wish);
                        app.staff.ws.focused_map_id = Some(map_id.clone());
                        app.switch_staff_right_mode(StaffRightPaneMode::Staff, cx);
                        app.staff.ws.right_tab = StaffRightTab::KnowledgeMap;
                    }
                    cx.notify();
                });
            }
            Ok(out)
        }))
    }
}

pub(super) fn map_update_capsule(
    map: &KnowledgeMap,
    receipt: &MapReceipt,
    api_cmd: &str,
) -> MapUpdateSummary {
    MapUpdateSummary {
        wish_id: map.wish_id.clone(),
        map_id: map.id.clone(),
        api_cmd: api_cmd.to_owned(),
        rev: map.revision,
        summary: receipt.remaining_count.to_string(),
        node_ids: receipt.changed_node_ids.clone(),
    }
}

pub(super) fn build_map_milestone(
    desktop_workspace_id: &str,
    map: &KnowledgeMap,
    title: &str,
    detail: String,
    anchor_seq: Option<u64>,
) -> DecisionRecord {
    DecisionRecord {
        id: format!("dec-{}", uuid::Uuid::new_v4().simple()),
        at_ms: now_ms(),
        desktop_workspace_id: desktop_workspace_id.to_owned(),
        kind: DecisionKind::MapMilestone,
        actor: DecisionActor::Staff,
        state: DecisionState::Info,
        area_id: map.area_id.clone(),
        project_name: map
            .nodes
            .iter()
            .find_map(|n| n.project_name_snapshot.clone())
            .unwrap_or_default(),
        title: title.to_owned(),
        detail,
        card_id: None,
        dispatch_id: None,
        map_ref: Some(MapNodeRef {
            map_id: map.id.clone(),
            node_id: map.destination_id.clone(),
        }),
        target_ref: None,
        anchor_message_seq: anchor_seq,
        autonomous: true,
        policy_key: None,
    }
}
