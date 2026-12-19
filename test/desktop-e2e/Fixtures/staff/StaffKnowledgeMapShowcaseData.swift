import CryptoKit
import E2EKit
import Foundation

/// 为全场景高保真展示与 MP4 录屏预置多项目、多状态知识地图、多类型消息流、永久决策账本与只读历史归档。
public enum StaffKnowledgeMapShowcaseData {
    public static func sha256Hex(_ value: String) -> String {
        SHA256.hash(data: Data(value.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    public static func installProjects(database: URL, workspaceName: String) throws -> [URL] {
        let names = ["Norma-AI-OS", "norma-ios", "agent-demo"]
        var dirs: [URL] = []
        for name in names {
            let dir = URL(fileURLWithPath: "/private/tmp", isDirectory: true)
                .appendingPathComponent("norma-showcase-\(name)-\(UUID().uuidString.prefix(8))", isDirectory: true)
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            try Data("# \(name)\nShowcase fixture repo.\n".utf8).write(to: dir.appendingPathComponent("README.md"))
            try Catalog.seedArea(database: database, workspaceName: workspaceName, root: dir, displayName: name)
            dirs.append(dir)
        }
        return dirs
    }

    public static func seedWorkspaceState(brainRoot: URL, workspaceID: String, areas: [AreaRow]) throws {
        let shortHash = String(sha256Hex(workspaceID).prefix(16))
        let wsDir = brainRoot.appendingPathComponent("workspaces/\(shortHash)", isDirectory: true)
        let mapsDir = wsDir.appendingPathComponent("maps", isDirectory: true)
        try FileManager.default.createDirectory(at: mapsDir, withIntermediateDirectories: true)

        let aMac = areas.first(where: { $0.displayName == "Norma-AI-OS" }) ?? areas[0]
        let aIos = areas.first(where: { $0.displayName == "norma-ios" }) ?? areas[0]
        let aDemo = areas.first(where: { $0.displayName == "agent-demo" }) ?? areas[0]
        let nowMs = Int64(Date().timeIntervalSince1970 * 1000)

        let sessionObj: [String: Any] = [
            "session_id": "ws-showcase-session",
            "desktop_workspace_id": workspaceID,
            "memory_summary": "当前工作空间统筹 Norma-AI-OS、norma-ios 与 agent-demo 三个项目；已拍板多端同步采用 JSONL 分段 + CAS 乐观锁，当前重点聚焦离线并发冲突策略与知识地图 V2 验收。",
            "summary_watermark_seq": 4,
            "prompt_cursor_seq": 6,
            "last_message_seq": 6,
            "segment_index": 0,
            "round": 3,
            "active_proposals": [],
            "active_workers": [],
            "active_questions": [],
            "policy_overrides": [],
            "updated_at_ms": nowMs,
        ]
        try writeJSON(sessionObj, to: wsDir.appendingPathComponent("session.json"))

        let wishes: [[String: Any]] = [
            [
                "id": "wish-sync",
                "title": "上线跨项目多端同步架构",
                "note": "统筹桌面端与 iOS 端增量同步协议、离线冲突处理与灰度发布",
                "owner": "agent",
                "created_by": "user",
                "area_id": aMac.id,
                "project_name_snapshot": aMac.displayName,
                "status": "open",
                "map_id": "map-sync",
                "created_at_ms": nowMs - 3_600_000,
                "updated_at_ms": nowMs - 300_000,
            ],
            [
                "id": "wish-v2",
                "title": "完成知识地图 V2 全流程验收",
                "note": "现场演示 AI 流式拆解、战争迷雾展开与关键路径追踪",
                "owner": "agent",
                "created_by": "user",
                "area_id": aMac.id,
                "project_name_snapshot": aMac.displayName,
                "status": "open",
                "created_at_ms": nowMs - 1_800_000,
                "updated_at_ms": nowMs - 200_000,
            ],
            [
                "id": "wish-checklist",
                "title": "发版前核对安全与权限清单",
                "note": "人工复核沙盒命令白名单与钥匙串凭据隔离",
                "owner": "me",
                "created_by": "user",
                "area_id": aIos.id,
                "project_name_snapshot": aIos.displayName,
                "status": "open",
                "created_at_ms": nowMs - 1_200_000,
                "updated_at_ms": nowMs - 180_000,
            ],
            [
                "id": "wish-theme",
                "title": "统一 6 套深色主题视觉色阶",
                "owner": "agent",
                "created_by": "user",
                "area_id": aDemo.id,
                "project_name_snapshot": aDemo.displayName,
                "status": "done",
                "created_at_ms": nowMs - 7_200_000,
                "updated_at_ms": nowMs - 900_000,
            ],
        ]
        try writeJSON(wishes, to: wsDir.appendingPathComponent("wishes.json"))

        let mapSync: [String: Any] = [
            "id": "map-sync",
            "wish_id": "wish-sync",
            "area_id": aMac.id,
            "destination_id": "dest_sync",
            "destination_summary": "多端同步架构稳定上线（桌面端 + iOS 零冲突交付）",
            "notes": "跨 Norma-AI-OS、norma-ios 与 agent-demo 三项目协同推进",
            "revision": 3,
            "updated_at_ms": nowMs - 120_000,
            "decisions_so_far": [
                [
                    "node_id": "n_audit",
                    "title": "调研存储与同步边界",
                    "summary": "确认零 SQLite 热路径阻塞，使用 JSONL 增量日志与独立目录隔离。",
                    "artifact_refs": ["docs/adr/sync-boundaries.md"],
                    "resolved_at_ms": nowMs - 2_400_000,
                    "anchor_message_seq": 2,
                ],
                [
                    "node_id": "n_proto",
                    "title": "拍板同步协议选型",
                    "summary": "采用分段 JSONL + 版本号 CAS 乐观锁，拒绝全量覆盖写。",
                    "artifact_refs": ["crates/brain/src/session_store/"],
                    "resolved_at_ms": nowMs - 1_500_000,
                    "anchor_message_seq": 2,
                ],
            ],
            "nodes": [
                [
                    "id": "n_audit",
                    "title": "调研存储与同步边界",
                    "question_or_goal": "梳理桌面端与 iOS 存储边界及零阻塞约束",
                    "category": "research",
                    "actor": "ai",
                    "status": "done",
                    "area_id": aMac.id,
                    "project_name_snapshot": aMac.displayName,
                    "blocked_by": [],
                    "resolution_summary": "已梳理全部读写路径，确认采用分段 JSONL + 原子替换写入。",
                    "artifact_refs": ["docs/adr/sync-boundaries.md"],
                    "anchor_message_seq": 2,
                    "updated_by": "staff",
                ],
                [
                    "id": "n_proto",
                    "title": "拍板同步协议选型",
                    "question_or_goal": "确认增量同步协议、版本号校验与断线重连策略",
                    "category": "grilling",
                    "actor": "hitl",
                    "status": "done",
                    "area_id": aMac.id,
                    "project_name_snapshot": aMac.displayName,
                    "blocked_by": ["n_audit"],
                    "resolution_summary": "已拍板：JSONL 分段追加 + revision CAS 乐观锁。",
                    "anchor_message_seq": 2,
                    "updated_by": "user",
                ],
                [
                    "id": "n_hitl",
                    "title": "确认离线冲突默认策略",
                    "question_or_goal": "离线编辑发生并发修改时，默认采用 LWW 自动合并并保留冲突副本，还是弹窗由用户二选一？",
                    "category": "grilling",
                    "actor": "hitl",
                    "status": "waiting_hitl",
                    "area_id": aIos.id,
                    "project_name_snapshot": aIos.displayName,
                    "blocked_by": ["n_proto"],
                    "anchor_message_seq": 5,
                    "updated_by": "staff",
                ],
                [
                    "id": "n_exec_mac",
                    "title": "实现桌面端增量同步",
                    "question_or_goal": "在 macOS 后台执行增量日志同步与断点续传",
                    "category": "execution",
                    "actor": "ai",
                    "status": "running",
                    "area_id": aMac.id,
                    "project_name_snapshot": aMac.displayName,
                    "blocked_by": ["n_proto"],
                    "dispatch_id": "worker-mac-sync",
                    "worker_state": "active",
                    "updated_by": "staff",
                ],
                [
                    "id": "n_fog_ios",
                    "title": "待定：iOS 后台保活配额",
                    "question_or_goal": "待实测 BGProcessingTask 配额与本地加密缓存淘汰策略后再展开子任务",
                    "category": "fog",
                    "actor": "ai",
                    "status": "ready",
                    "area_id": aIos.id,
                    "project_name_snapshot": aIos.displayName,
                    "blocked_by": ["n_proto"],
                    "updated_by": "staff",
                ],
                [
                    "id": "n_ready_qa",
                    "title": "搭建弱网回放模拟器",
                    "question_or_goal": "跨层验证弱网丢包与乱序重放，直连上线验收关卡",
                    "category": "prototype",
                    "actor": "ai",
                    "status": "ready",
                    "area_id": aDemo.id,
                    "project_name_snapshot": aDemo.displayName,
                    "blocked_by": ["n_audit"],
                    "updated_by": "staff",
                ],
                [
                    "id": "n_pending_rel",
                    "title": "灰度发布与延迟监控",
                    "question_or_goal": "前置全部就绪后切 10% 灰度流量并监控 P99 同步延迟",
                    "category": "execution",
                    "actor": "ai",
                    "status": "pending",
                    "area_id": aMac.id,
                    "project_name_snapshot": aMac.displayName,
                    "blocked_by": ["n_hitl", "n_exec_mac", "n_fog_ios"],
                    "updated_by": "staff",
                ],
                [
                    "id": "n_excluded",
                    "title": "WebRTC P2P 局域网直连",
                    "question_or_goal": "探索局域网无中心同步通道",
                    "category": "execution",
                    "actor": "ai",
                    "status": "excluded",
                    "area_id": aDemo.id,
                    "project_name_snapshot": aDemo.displayName,
                    "blocked_by": [],
                    "exclusion_reason": "本阶段先聚焦稳定的增量日志通道，P2P 直连延后至 V3 评估。",
                    "updated_by": "user",
                ],
                [
                    "id": "dest_sync",
                    "title": "多端同步稳定上线",
                    "question_or_goal": "全部关键路径验证通过并交付多端同步能力",
                    "category": "destination",
                    "actor": "hitl",
                    "status": "pending",
                    "area_id": aMac.id,
                    "project_name_snapshot": aMac.displayName,
                    "blocked_by": ["n_pending_rel", "n_ready_qa"],
                    "updated_by": "staff",
                ],
            ],
        ]
        try writeJSON(mapSync, to: mapsDir.appendingPathComponent("map-sync.json"))

        let messages: [[String: Any]] = [
            [
                "seq": 1,
                "at_ms": nowMs - 2_700_000,
                "area_id": aMac.id,
                "message": ["User": ["text": "帮我统筹规划「上线跨项目多端同步架构」，覆盖 Norma-AI-OS、norma-ios 和 agent-demo 三个项目。"]],
            ],
            [
                "seq": 2,
                "at_ms": nowMs - 2_650_000,
                "area_id": aMac.id,
                "message": [
                    "Staff": [
                        "round": 1,
                        "trigger": "User",
                        "status": "Done",
                        "elapsed_ms": 2480,
                        "parts": [
                            [
                                "Plan": [
                                    ["status": "completed", "text": "调研 Norma-AI-OS 与 norma-ios 存储边界"],
                                    ["status": "completed", "text": "拆解多端同步知识地图并标出战争迷雾与待拍板节点"],
                                ]
                            ],
                            [
                                "Step": [
                                    "id": "st-1",
                                    "title": ["ToolAt": ["Read", "crates/brain/src/session_store/mod.rs"]],
                                    "status": "Completed",
                                    "elapsed_ms": 420,
                                ]
                            ],
                            [
                                "Step": [
                                    "id": "st-2",
                                    "title": ["Norma": ["brain", "map", "create"]],
                                    "status": "Completed",
                                    "elapsed_ms": 185,
                                ]
                            ],
                            [
                                "Text": "已完成跨项目边界调研，并建立了 **多端同步架构知识地图（rev 3）**：\n\n- **已定夺**：采用分段 JSONL + 版本号 CAS 乐观锁，避免热路径阻塞。\n- **执行中**：`worker-mac-sync` 正在落地桌面端增量同步。\n- **需要你拍板**：`norma-ios` 离线并发冲突的默认处理策略（已在右侧地图标为暖色待拍板节点）。"
                            ],
                            [
                                "MapUpdate": [
                                    "wish_id": "wish-sync",
                                    "map_id": "map-sync",
                                    "api_cmd": "create",
                                    "rev": 3,
                                    "summary": "已建立 8 节点跨项目知识地图（含 1 处迷雾、1 项待拍板与跨层校验分支）",
                                    "node_ids": ["n_audit", "n_proto", "n_hitl", "n_exec_mac", "n_fog_ios"],
                                ]
                            ],
                        ],
                    ]
                ],
            ],
            [
                "seq": 3,
                "at_ms": nowMs - 1_900_000,
                "area_id": aIos.id,
                "message": [
                    "WorkerFinished": [
                        "node_id": 101,
                        "dispatch_id": "worker-ios-audit",
                        "outcome": "Succeeded",
                        "text": "**norma-ios 调研完成**：确认 SQLite 仅存轻量索引，大段对话采用分段文件缓存，后台拉起窗口平均 24 秒。",
                    ]
                ],
            ],
            [
                "seq": 4,
                "at_ms": nowMs - 1_400_000,
                "area_id": aDemo.id,
                "message": [
                    "WorkerFinished": [
                        "node_id": 102,
                        "dispatch_id": "worker-demo-qa",
                        "outcome": "Succeeded",
                        "text": "**agent-demo 弱网回放就绪**：已构建丢包与乱序回放夹具，待离线冲突策略拍板后即可并行跑回归。",
                    ]
                ],
            ],
            [
                "seq": 5,
                "at_ms": nowMs - 900_000,
                "area_id": aIos.id,
                "message": ["User": ["text": "iOS 端离线编辑如果遇到并发冲突，有哪些低风险方案？"]],
            ],
            [
                "seq": 6,
                "at_ms": nowMs - 860_000,
                "area_id": aIos.id,
                "message": [
                    "Staff": [
                        "round": 2,
                        "trigger": "User",
                        "status": "Done",
                        "elapsed_ms": 1340,
                        "parts": [
                            [
                                "Plan": [
                                    ["status": "completed", "text": "评估 iOS 离线并发编辑冲突模型"],
                                    ["status": "completed", "text": "对比自动合并与人工确认的丢数风险"],
                                ]
                            ],
                            [
                                "Step": [
                                    "id": "st-ios-1",
                                    "title": ["ToolAt": ["Read", "norma-ios/Sources/Sync/ConflictResolver.swift"]],
                                    "status": "Completed",
                                    "elapsed_ms": 310,
                                ]
                            ],
                            [
                                "Step": [
                                    "id": "st-ios-2",
                                    "title": ["Norma": ["brain", "map", "get"]],
                                    "status": "Completed",
                                    "elapsed_ms": 140,
                                ]
                            ],
                            [
                                "Text": "针对 **norma-ios** 离线并发冲突，已整理两套可选方案，待你拍板（对应右侧暖色待拍板节点）：\n\n1. **方案 A（推荐 · LWW + 保留冲突副本）**：普通字段自动合并，同节点冲突时旁路保留只读副本并在决策记录提醒复核；\n2. **方案 B（阻塞弹窗二选一）**：发现并发冲突立即暂停同步并弹出比对框由人工抉择。"
                            ]
                        ],
                    ]
                ],
            ],
        ]
        try writeJSONL(messages, to: wsDir.appendingPathComponent("messages-0000.jsonl"))

        let decisions: [[String: Any]] = [
            [
                "entry": "record",
                "id": "dec-hitl-conflict",
                "at_ms": nowMs - 850_000,
                "desktop_workspace_id": workspaceID,
                "kind": "question_asked",
                "actor": "user",
                "state": "pending",
                "title": "待拍板：iOS 离线并发冲突默认策略",
                "detail": "选择自动合并 + 冲突副本，还是阻塞弹窗人工二选一",
                "area_id": aIos.id,
                "project_name": aIos.displayName,
                "map_ref": ["map_id": "map-sync", "node_id": "n_hitl"],
                "anchor_message_seq": 5,
                "autonomous": false,
            ],
            [
                "entry": "record",
                "id": "dec-auto-dispatch",
                "at_ms": nowMs - 2_100_000,
                "desktop_workspace_id": workspaceID,
                "kind": "auto_dispatch",
                "actor": "staff",
                "state": "info",
                "title": "自动派发调研 Agent：梳理存储边界",
                "detail": "命中「只读调研自动放行」策略，已直接派发 worker-ios-audit 节省等待时间",
                "area_id": aIos.id,
                "project_name": aIos.displayName,
                "map_ref": ["map_id": "map-sync", "node_id": "n_audit"],
                "anchor_message_seq": 2,
                "autonomous": true,
                "policy_key": "auto_dispatch:read_only_research",
            ],
            [
                "entry": "record",
                "id": "dec-proto-approved",
                "at_ms": nowMs - 1_500_000,
                "desktop_workspace_id": workspaceID,
                "kind": "proposal_adopted",
                "actor": "user",
                "state": "resolved",
                "title": "拍板同步协议：分段 JSONL + CAS 乐观锁",
                "detail": "避免全量覆盖写并保持热路径零 SQLite 阻塞",
                "area_id": aMac.id,
                "project_name": aMac.displayName,
                "map_ref": ["map_id": "map-sync", "node_id": "n_proto"],
                "anchor_message_seq": 2,
                "autonomous": false,
            ],
            [
                "entry": "record",
                "id": "dec-approval-cli",
                "at_ms": nowMs - 2_640_000,
                "desktop_workspace_id": workspaceID,
                "kind": "approval_mirrored",
                "actor": "approval",
                "state": "resolved",
                "title": "自动放行 norma brain map 原子写命令",
                "detail": "命令位于沙盒白名单内且仅读写当前工作空间隔离目录",
                "area_id": aMac.id,
                "project_name": aMac.displayName,
                "map_ref": ["map_id": "map-sync", "node_id": "n_exec_mac"],
                "anchor_message_seq": 2,
                "autonomous": true,
                "policy_key": "approval:brain_map_cli",
            ],
            [
                "entry": "record",
                "id": "dec-mainbrain-note",
                "at_ms": nowMs - 600_000,
                "desktop_workspace_id": workspaceID,
                "kind": "main_brain_mirrored",
                "actor": "main_brain",
                "state": "info",
                "title": "主脑记录：agent-demo 弱网模拟器已就绪",
                "detail": "可与桌面端同步实现并行验证",
                "area_id": aDemo.id,
                "project_name": aDemo.displayName,
                "map_ref": ["map_id": "map-sync", "node_id": "n_ready_qa"],
                "autonomous": true,
            ],
        ]
        try writeJSONL(decisions, to: wsDir.appendingPathComponent("staff_decisions.jsonl"))

        // 预置旧版只读历史归档（不触碰任何真实 ~/.norma 数据）
        let legacyKey = sha256Hex("desktop:\(workspaceID):\(aMac.id)")
        let legacyDir = brainRoot.appendingPathComponent("projects/\(legacyKey)", isDirectory: true)
        try FileManager.default.createDirectory(at: legacyDir, withIntermediateDirectories: true)
        let legacySnapshot: [String: Any] = [
            "tasks": [
                [
                    "id": "legacy-task-01",
                    "title": "旧版单项目排查：终端 PTY 退出清理",
                    "created_at": UInt64((nowMs / 1000) - 86_400),
                    "updated_at": UInt64((nowMs / 1000) - 82_000),
                    "messages": [
                        ["User": ["text": "检查窗口关闭时 PTY 子进程回收情况"]],
                        ["Staff": ["parts": [["Text": "已核对 shutdown 链路，确认全部子进程均调用 kill + wait 回收。"]]]],
                    ],
                ],
                [
                    "id": "legacy-task-02",
                    "title": "旧版单项目调研：GPUI 0.3 圆角裁剪规则",
                    "created_at": UInt64((nowMs / 1000) - 172_800),
                    "updated_at": UInt64((nowMs / 1000) - 170_000),
                    "messages": [
                        ["User": ["text": "总结 GPUI 0.3 圆角容器子层裁剪注意事项"]],
                        ["Staff": ["parts": [["Text": "overflow_hidden() 仅做矩形裁剪，圆角内全尺寸不透明子层必须自身声明圆角。"]]]],
                    ],
                ],
            ]
        ]
        try writeJSON(legacySnapshot, to: legacyDir.appendingPathComponent("tasks.json"))
    }

    private static func writeJSON(_ obj: Any, to url: URL) throws {
        let data = try JSONSerialization.data(withJSONObject: obj, options: [.prettyPrinted, .sortedKeys])
        try data.write(to: url, options: .atomic)
    }

    private static func writeJSONL(_ rows: [[String: Any]], to url: URL) throws {
        var out = Data()
        for row in rows {
            out.append(try JSONSerialization.data(withJSONObject: row, options: [.sortedKeys]))
            out.append(0x0A)
        }
        try out.write(to: url, options: .atomic)
    }
}
