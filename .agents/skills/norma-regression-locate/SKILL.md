---
name: norma-regression-locate
description: 基于产品行为、行为文档与 E2E 用例三层思维导图快速定位受影响模块、需核对的行为文档和最小桌面 E2E 回归命令，并衔接 norma-desktop-e2e 执行回归；也用于维护三层映射、按占比分层拆分及防漂移校验。适用于“这次改动该跑哪些 E2E”“按导图定位模块和用例”“反查文档对应的 E2E”“更新行为思维导图”等任务。
---

# 回归定位（基于三层行为思维导图）

用最小成本从代码改动、缺陷描述或行为文档定位到受影响模块和最小 E2E 回归集合，避免盲跑整模块或靠 grep 漏测。规则与验收口径以 [`docs/quality/agent-execution-policy.md`](../../../docs/quality/agent-execution-policy.md) 为准。

## 定位步骤

1. **按输入类型运行定位脚本**（先跑脚本，不要整仓通读 10 份 JSON）：
   - 按当前分支改动定位：
     `python3 scripts/behavior_map.py locate --git-diff dev`
   - 按指定代码/测试文件定位：
     `python3 scripts/behavior_map.py locate --files <path1> <path2>`
   - 按缺陷/功能描述关键词定位（空格分词优先全命中）：
     `python3 scripts/behavior_map.py locate --query "<关键词1> <关键词2>"`
   - 按行为文档反查受影响行为与 E2E：
     `python3 scripts/behavior_map.py locate --doc <docs/...md>`
   - 按单个 E2E 场景反查所属行为与文档：
     `python3 scripts/behavior_map.py locate --scenario <scenario-name>`
   - 需要程序化消费时追加 `--json`；只看一期核心行为追加 `--phase phase1`。

2. **重模块二次收敛（按占比分层）**：
   - `settings`、`staff`、`island` 三个模块单模块占比均 ≥ 12%（合计超全仓一半）。
   - 当 `--git-diff` / `--files` 命中重模块返回过多行为时，必须结合实际改动点追加 `--query "<子域或行为关键词>"`，或只读该模块单文件 `docs/behavior-map/modules/<module>.json` 的对应子域，把回归集收敛到真正受影响的最小场景。

3. **先核对第 2 层行为文档，再跑第 3 层 E2E**：
   - 检查定位结果里的「需核对的行为文档」，确认改动没有破坏既有契约。
   - 直接按定位结果给出的「建议执行的最小 E2E 回归命令」（已自动标注是否需 `--visual` 与对应 `checks/<模块>/*.checks.md`），切换至 `norma-desktop-e2e` 技能在真实 App 执行回归。

4. **显式报告覆盖缺口**：
   - 若定位结果的 `uncovered_behaviors` 非空，必须向用户说明哪些受影响行为目前尚无 E2E 覆盖，补充受影响 crate 单测或按 `norma-desktop-e2e` 补齐场景，不得宣称全覆盖。

## 维护与防漂移

- 查阅可视化脑图：打开 [`docs/behavior-map/mindmap.html`](../../../docs/behavior-map/mindmap.html)（支持 L0 全仓占比总览与 L1 模块三层钻取）。
- 查看模块占比与三层漏斗统计：`python3 scripts/behavior_map.py stats`。
- 新增产品行为、补充行为文档或新增/删除 E2E 场景后，按 [`references/maintenance.md`](references/maintenance.md) 更新对应模块 JSON，并执行：
  ```bash
  python3 scripts/behavior_map.py render
  python3 scripts/behavior_map.py check --check-rendered
  ```

## 红线

- 不把外部脑图文件当作主数据源；所有关系以 `docs/behavior-map/modules/*.json` 为唯一事实源。
- 不因改动单个函数就盲跑整模块 E2E；优先按定位出的最小场景回归，仅在差异影响面扩大时按 `agent-execution-policy.md` 升级范围。
- 定位结果不能替代真实执行；未实际运行 `scripts/desktop-e2e.sh` 不得宣称回归通过。
