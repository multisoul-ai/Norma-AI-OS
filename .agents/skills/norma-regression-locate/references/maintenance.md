# 三层行为映射维护与占比分层规范

## 唯一事实源（SSOT）

- 映射按 10 个桌面 E2E 模块存放在 `docs/behavior-map/modules/<module>.json`。
- `docs/behavior-map/README.md` 与 `docs/behavior-map/mindmap.html` 均由脚本自动派生，禁止手改。

## 三层字段约定

```json
{
  "id": "B-STAFF-ARCHIVE-01",
  "title": "用一句用户可观察、可判对错的话描述产品行为",
  "phase": "phase1",
  "priority": "P0",
  "keywords": ["归档", "archive", "撤销"],
  "docs": [
    {
      "path": "docs/exec-plans/2026-11-12-norma-staff-tasks.md",
      "section": "任务归档与恢复",
      "status": "current"
    }
  ],
  "scenarios": ["staff-archive", "staff-archive-en"]
}
```

- **第 1 层（产品行为）**：`phase` 取 `phase1` / `phase2` / `future`；`priority` 取 `P0` / `P1` / `P2`。允许登记尚无 E2E 的预期行为（`scenarios: []`），系统会自动在导图和统计中标出 E2E 缺口。
- **第 2 层（行为文档）**：`status` 取 `current` / `outdated` / `missing`。填写 `path` 时文件必须真实存在；暂无行为文档时留 `docs: []`，不要伪造链接。
- **第 3 层（E2E 测试用例）**：只写场景名引用；`--visual`、Swift 步骤摘要和 `checks/` 清单由 `scripts/behavior_map.py` 实时从 `test/desktop-e2e/` 提取。

## 按占比分层拆分规则

- 全仓 E2E 占比 **≥ 12.0%**（且场景数 ≥ 2）的模块自动判定为 **重模块**（当前为 `settings`、`staff`、`island`）。
- 重模块在 `domains` 中**必须拆分为 ≥ 2 个功能子域**，否则 `behavior_map.py check` 直接报错。
- 建议单个子域控制在 2~10 条 E2E 之间；增长超标时继续按子能力域拆出新 `domain`。

## 变更后的必跑收口命令

```bash
python3 scripts/behavior_map.py render
python3 scripts/behavior_map.py check --check-rendered
python3 -m unittest scripts.tests.test_behavior_map
```
