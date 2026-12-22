# 幕僚推进图宿主调度 · 交叉评审记录

**2026-12-21 · 规格复审通过 · 记录于实施前**

评审对象为[实施规格](../exec-plans/2026-12-21-staff-host-scheduler.md)。对照 Norma OS 基线 `e3ca6d1daaf6f32a9c78a47f1abfa9a4d21ef549`。两位独立只读评审者分别检查状态一致性、权限与恢复（`state_review`），以及产品流程、兼容与验收假阳性（`product_review`）。起草者核对基线后修订。下列版本号是当时本地规格的 Git blob 标识。公开版本已移除现场标识并附首批实施范围，行号均对应当时版本。

| 轮次 | 文件版本 | 两位评审者的结论 |
|---|---|---|
| 初审 | `96cff16ba9dfcaff2539e8dcaf751b0393705dc4` | 各 5 条，排除与暂停各重复一次。合并为 8 项，阻塞 |
| 第一次复审 | `fcd82a416b6d8b43f2731824cc82f5f2ffda02ff` | 失败节点可恢复，仍漏掉 A 已提交、B 未派发时暂停。阻塞 |
| 第二次复审 | `4c88825946d90a8e47633efe82ebf68eb2819bd6` | 两次派发之间可恢复，仍漏掉恢复前置后下游保留 Failed。阻塞 |
| 最终复审 | `ddf76a7eed2c82aa08efe21d0fb0c984f63344bd` | 双方核对第 79、146、191 行，确认剩余反例已覆盖。无未关闭的规格阻塞项 |

## 初审发现与处理

严重度 P0 指可能产生越权或重复外部写入，P1 指可能卡住、跳过前置或错误验收。严重度与实施批次独立。下列触发路径来自静态审查，不能据此断言线上发生过越权或重复写入。

| 严重度与发现者 | 触发条件、影响和基线依据 | 最终要求与验收 |
|---|---|---|
| P0 · 状态 | 允许已进队列，撤权或到期先于实际发送。旧轮询可先取答复再查取消，自动允许另有发送口。见 `crates/brain/src/acp/client.rs:282`、`crates/brain/src/acp/worker_hosts.rs:145`、`crates/brain/src/acp/permission.rs:76` | §5.1 在最终出口统一校验。停止、到期或并发拒绝先到时，收到的允许数为 0。T3、T6 |
| P0 · 状态 | 许可后崩溃，重派可能重做外部操作。原有占位仅覆盖部分动作，拒绝记录在内存。见 `crates/brain/src/session_store/map_worker_store.rs:55`、`crates/brain/src/acp/worker_policy.rs:185`、`crates/brain/src/acp/worker_hosts.rs:167` | §3、§5.1 按图保留占位、未核实动作和拒绝原因。先查现场，禁止自动重放。T5 |
| P1 · 状态 | 同一派发先 continue 再 submitted，仅用派发号去重会错杀第二轮，旧回复也可能串入。见 `crates/brain/src/acp/client.rs:325` | §3、§4.1–4.4 对候选、复核、结案分开去重。会话无法区分轮次时冷启。T2、T4 |
| P1 · 双方 | A → B → C 排除 B 后只查直接依赖，可能在 A 失败时派出 C。见 `crates/brain/src/knowledge_map/dag.rs:143` | §4.1、§5.3 保留边，按全链只选首个未解决节点。A 未完成且未排除时禁止派后继。T7 |
| P1 · 双方 | 暂停把节点置 Failed，重算跳过 Failed，单纯继续找 Ready 会卡死。旧孤儿恢复还可能重做。见 `crates/brain/src/knowledge_map/dag.rs:151`、`crates/brain/src/knowledge_map/runtime_sync.rs:356` | §5.2 先判图、再判当前节点。未知停住，已执行只复核，确认安全才重派。T5–T7 |
| P1 · 产品 | 建图时尚无授权，若按授权挑选模式，试点永远不会启用。见 `crates/brain/src/knowledge_map/ops.rs:32`、`crates/app/src/app/brain_host/workspace_user_ops.rs:243`、`crates/app/src/app/brain_host/map_worker_host.rs:178` | §2 按拓扑选定未授权托管图，批准落盘后启动。T9 必须从真实入口开始 |
| P1 · 产品 | A 回包前切换工作空间，原有幕僚唤醒检查当前前台，可能永远不复核 A。见 `crates/app/src/app/brain_host/map_worker_events.rs:241`、`crates/app/src/app/brain_host/workspace_turn.rs:150` | §4.4 后台按工作空间和图独立申请复核，超时有界。T8 要求切回前已进入待验收 |
| P1 · 产品 | 工具完成没有证明测试通过，普通 Super 配置可写。见 `crates/brain/src/acp/trace.rs:38`、`crates/brain/src/acp/client.rs:350`、`crates/app/src/app/staff/model_settings.rs:365` | §4.3–4.4 采集匹配的原始命令和退出事件，结合产物变化，独立只读复核。T2、T4、T8 |

## 两轮追加反例

1. **A 已提交，B 尚未派发**。暂停后没有 Failed，仍需允许用户继续。§5.2 规定按已持久化控制状态恢复，重启后连点继续只发一次 B。T6 必须同时检查 A 没有重做。另将续跑和返工预算耗尽统一归入中断结算，T4 检查无残留运行标记。
2. **恢复 A 时 B 已失败**。先排除 A，B 明确受阻且已关闭派发。暂停并恢复 A 后，A 就绪且 B 失败。仅检查全图有没有 Failed 仍会卡住。§4.1 和 §5.2 只检查首个未解决节点。T7 要求仅派 A，保留 B 的证据，轮到 B 时再核实。

## 已做的检查与限制

- 对照本机 `@agentclientprotocol/codex-acp@2.2.2` 的 `standardMeta`、`commandEndRawOutput`、`commandEndMeta` 和 `commandActionFacts`。终端与非终端退出字段有区别。仓库版本校验见 `crates/brain/src/acp/codex_compat.rs:30`。真实引擎的事件顺序、回合隔离与权限覆盖仍需实测。
- 核对规格中的本地链接、源码路径、表格、结果 JSON、T1–T10 编号、Cargo 目标与测试过滤器、现有 4 个桌面场景及看图注册。新增场景尚待实现。
- 下列 Python 片段仅检查**无活跃派发、允许继续、无未决阻塞**时的分支覆盖。D 为完成，X 为排除，P 合并普通待办和就绪，F 为失败。排除跳过未完成前置却已有 Done 的组合。首个未解决节点决定派发或核实，无剩余任务则分为送验与全排除。共枚举 2,054 种组合，上一版有 645 种未命中，修订后每种恰好命中一个分支。组合数量不代表真实发生概率或生产可达性。

```python
from itertools import product

total = old_misses = 0
for n in range(2, 7):
    for chain in product("DXPF", repeat=n):
        live = [s for s in chain if s != "X"]
        if "D" in "".join(live).lstrip("D"):
            continue
        total += 1
        first = next((s for s in chain if s in "PF"), "end")
        old_misses += "F" in chain and first != "F"
        routes = [first == "P", first == "F",
                  first == "end" and "D" in chain, all(s == "X" for s in chain)]
        assert sum(routes) == 1, chain
print(total, old_misses)
```

本次只评审规格。未改 Rust 或界面，未调用真实 Worker、跑产品测试或桌面 E2E，未做截图验收。首版每个节点增加一次幕僚复核请求，耗时、成本和失败率需在隔离试点测量。投用前还须验证授权出口竞争、崩溃恢复和 §8 的真实桌面场景。
