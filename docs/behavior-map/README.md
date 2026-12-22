# Norma OS 产品行为、行为文档与 E2E 用例思维导图

本目录维护 Norma OS 桌面端的 **三层用例关系单一事实源（SSOT）**，供人类查阅思维导图与 `norma-regression-locate` 技能秒级定位最小 E2E 回归集合。

- **可视化脑图**：直接用浏览器打开离线文件 [`mindmap.html`](mindmap.html)（支持 L0 占比总览、L1 模块三层钻取、按层折叠、全局搜索与一键复制 E2E 命令）。
- **数据源目录**：[`modules/`](modules/) 按 10 个桌面 E2E 模块拆分为独立 JSON，由 `scripts/behavior_map.py` 校验防漂移。

## 三层关系模型

```text
Norma OS 行为与用例总图 (L0 按模块占比分层)
└── 模块 (workspace / canvas / content / settings / voice / brain / staff / agent / boot / island)
    └── 子能力域 (占比 ≥ 12% 的重模块强制按功能域二次拆分)
        └── [第 1 层 · 产品行为] B-<MOD>-* (phase1/phase2 · P0/P1/P2 · 关键词)
            ├── [第 2 层 · 行为文档] docs/... 或 CONTEXT.md 章节指针 (current / outdated / missing)
            └── [第 3 层 · E2E 测试用例] scenario_id 引用 (自动关联 --visual、Swift 步骤与 checks 清单)
```

## 全局三层覆盖与占比概览

- **模块规模**：共 `10` 个模块；占比 ≥ `12.0%` 的重模块（`staff`, `settings`, `island`）合占全仓 E2E 的 **`60.9%`**，已强制按子域分层拆分。
- **第 1 层（产品行为）**：共 `75` 条（一期行为 `75` 条，占 `100.0%`）。
- **第 2 层（行为文档）**：现行文档覆盖 `70/75` 条（**`93.3%`**），待补/缺文档 `5` 条，待更新 `0` 条。
- **第 3 层（E2E 测试用例）**：共 `133` 条桌面 E2E（其中 `--visual` 模型看图 `79` 条，占 **`59.4%`**）；行为层 E2E 覆盖 `75/75` 条（**`100.0%`**），待补 E2E 缺口 `0` 条。

## 按模块占比与分层拆分总表

| 模块 | 名称 | 占比分级 | 子域数 | E2E 数 (占比) | --visual | 行为数 | 一期行为 | 文档覆盖 | E2E 覆盖 | 映射文件 |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `staff` | 幕僚任务工作台、派发与渲染 | 重模块 (≥12%) | 4 | 39 (29.3%) | 39 (100.0%) | 19 | 19 | 17/19 (89.5%) | 19/19 (100.0%) | [`staff.json`](modules/staff.json) |
| `settings` | 全局设置中心（外观/语音/快捷键/编排/特效） | 重模块 (≥12%) | 5 | 25 (18.8%) | 13 (52.0%) | 10 | 10 | 10/10 (100.0%) | 10/10 (100.0%) | [`settings.json`](modules/settings.json) |
| `island` | 系统级灵动岛（悬浮审批、问答、成果与幕僚） | 重模块 (≥12%) | 4 | 17 (12.8%) | 17 (100.0%) | 8 | 8 | 8/8 (100.0%) | 8/8 (100.0%) | [`island.json`](modules/island.json) |
| `brain` | 后台大脑（ACP 汇报、自主动作与降噪） | 常规模块 | 3 | 11 (8.3%) | 0 (0.0%) | 6 | 6 | 6/6 (100.0%) | 6/6 (100.0%) | [`brain.json`](modules/brain.json) |
| `canvas` | 无限画布、卡片布局与抽屉 | 常规模块 | 2 | 9 (6.8%) | 3 (33.3%) | 8 | 8 | 7/8 (87.5%) | 8/8 (100.0%) | [`canvas.json`](modules/canvas.json) |
| `content` | 右侧内容工作台、文件预览与浏览器 | 常规模块 | 3 | 9 (6.8%) | 4 (44.4%) | 6 | 6 | 6/6 (100.0%) | 6/6 (100.0%) | [`content.json`](modules/content.json) |
| `agent` | Agent 卡片运行时与 CLI 生命周期 | 常规模块 | 2 | 8 (6.0%) | 1 (12.5%) | 5 | 5 | 5/5 (100.0%) | 5/5 (100.0%) | [`agent.json`](modules/agent.json) |
| `workspace` | 工作空间首页与切换 | 常规模块 | 3 | 8 (6.0%) | 0 (0.0%) | 8 | 8 | 7/8 (87.5%) | 8/8 (100.0%) | [`workspace.json`](modules/workspace.json) |
| `voice` | 语音指令、豆包直呼与实时通话 | 常规模块 | 3 | 6 (4.5%) | 2 (33.3%) | 4 | 4 | 4/4 (100.0%) | 4/4 (100.0%) | [`voice.json`](modules/voice.json) |
| `boot` | 冷启动神经同步动画 | 常规模块 | 1 | 1 (0.8%) | 0 (0.0%) | 1 | 1 | 0/1 (0.0%) | 1/1 (100.0%) | [`boot.json`](modules/boot.json) |

## 重模块子域拆分明细

### `staff` · 幕僚任务工作台、派发与渲染（39 条 E2E，占全仓 29.3%）

| 子域 | 行为数 | E2E 场景数 | 模块内场景占比 | 文档覆盖 | E2E 覆盖 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 任务列表、输入区、流式回复与复制 (`staff-chat-layout`) | 8 | 19 | 48.7% | 7/8 | 8/8 |
| 端到端派工、自动派发与撤回 (`staff-workflow-dispatch`) | 5 | 10 | 25.6% | 4/5 | 5/5 |
| 富文本外链、工具步骤路径与长回复 (`staff-rich-rendering`) | 3 | 4 | 10.3% | 3/3 | 3/3 |
| 任务归档与协议错误自愈 (`staff-archive-recovery`) | 3 | 5 | 12.8% | 3/3 | 3/3 |

### `settings` · 全局设置中心（外观/语音/快捷键/编排/特效）（25 条 E2E，占全仓 18.8%）

| 子域 | 行为数 | E2E 场景数 | 模块内场景占比 | 文档覆盖 | E2E 覆盖 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 导航框架、基础偏好与全局外观 (`settings-shell-appearance`) | 3 | 6 | 24.0% | 3/3 | 3/3 |
| 语音模式、GPT-Live 与本地 A1/Jev 配置 (`settings-voice-asr-live`) | 3 | 11 | 44.0% | 3/3 | 3/3 |
| 快捷键录制与默认映射 (`settings-shortcuts`) | 1 | 2 | 8.0% | 1/1 | 1/1 |
| 智能体库与编排安装 (`settings-agents-orchestration`) | 2 | 3 | 12.0% | 2/2 | 2/2 |
| 派发、运行与语音光晕特效配置 (`settings-effects`) | 1 | 3 | 12.0% | 1/1 | 1/1 |

### `island` · 系统级灵动岛（悬浮审批、问答、成果与幕僚）（17 条 E2E，占全仓 12.8%）

| 子域 | 行为数 | E2E 场景数 | 模块内场景占比 | 文档覆盖 | E2E 覆盖 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 独立窗口形态、系统热键、设置与全局迁移 (`island-shell-preferences`) | 3 | 5 | 29.4% | 3/3 | 3/3 |
| 岛内审批与多供应商 Hook 问答 (`island-approvals-questions`) | 2 | 6 | 35.3% | 2/2 | 2/2 |
| 跨空间成果消费与无窗项目重开定位 (`island-artifacts-navigation`) | 1 | 2 | 11.8% | 1/1 | 1/1 |
| 岛内幕僚对话、汇报与提议处理 (`island-staff-proposals`) | 2 | 4 | 23.5% | 2/2 | 2/2 |

## 常用命令

```bash
# 1. 根据当前改动自动定位受影响模块、行为文档与最小 E2E 回归命令
python3 scripts/behavior_map.py locate --git-diff dev

# 2. 按自然语言关键词、代码文件或行为文档反查最小 E2E
python3 scripts/behavior_map.py locate --query "归档 撤销"
python3 scripts/behavior_map.py locate --files crates/app/src/island/bloub_view.rs
python3 scripts/behavior_map.py locate --doc docs/design-docs/2026-10-23-norma-brain-acp.md

# 3. 查看占比与三层覆盖漏斗
python3 scripts/behavior_map.py stats

# 4. 修改映射或新增 E2E 后重新生成思维导图并做防漂移校验
python3 scripts/behavior_map.py render
python3 scripts/behavior_map.py check --check-rendered
```
