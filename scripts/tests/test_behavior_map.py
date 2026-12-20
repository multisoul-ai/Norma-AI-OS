#!/usr/bin/env python3
"""Unit tests for the E2E behavior mind map scanner, validator, locator, and renderer."""

from __future__ import annotations

import importlib.util
import json
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parents[1]
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))


def load_behavior_map_module():
    script_path = SCRIPTS_DIR / "behavior_map.py"
    spec = importlib.util.spec_from_file_location("behavior_map", script_path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load behavior_map from {script_path}")
    module = importlib.util.module_from_spec(spec)
    sys.modules["behavior_map"] = module
    spec.loader.exec_module(module)
    return module


def create_fixture_repo(root: Path) -> None:
    """Build a minimal isolated repo layout mirroring Catalog.swift, modules, docs, and maps."""
    (root / "crates/app/src/staff").mkdir(parents=True)
    (root / "crates/app/src/staff/archive.rs").write_text("// stub\n")
    (root / "crates/app/src/boot").mkdir(parents=True)
    (root / "crates/app/src/boot/splash.rs").write_text("// stub\n")
    (root / "docs/design-docs").mkdir(parents=True)
    (root / "docs/design-docs/staff.md").write_text("# Staff\n## Archive\n")

    scenarios = root / "test/desktop-e2e/Scenarios"
    (scenarios / "staff").mkdir(parents=True)
    (scenarios / "boot").mkdir(parents=True)
    checks = root / "test/desktop-e2e/checks"
    (checks / "staff").mkdir(parents=True)
    (checks / "boot").mkdir(parents=True)

    (scenarios / "Catalog.swift").write_text(
        """import E2EKit
public enum ScenarioCatalog {
    public static let modules: [DesktopModule] = [
        StaffModule.manifest,
        BootModule.manifest,
    ]
}
"""
    )

    (scenarios / "staff/StaffModule.swift").write_text(
        """import E2EKit
public enum StaffModule {
    public static let manifest = DesktopModule(
        name: "staff",
        scenarioNames: [StaffArchive.name, StaffWithdrawNewCard.name, StaffWithdrawReuse.name],
        visualScenarioNames: [StaffArchive.name, StaffWithdrawNewCard.name],
        run: { _, _ in false }
    )
}
"""
    )
    (scenarios / "staff/StaffArchive.swift").write_text(
        """/// 归档进行中的任务并撤销。
@MainActor
public enum StaffArchive {
    public nonisolated static let name = "staff-archive"
    public static func run(_ session: Session) async throws {
        try await session.step("归档任务并检查提示") {}
        try await session.step("新消息取消归档") {}
    }
}
"""
    )
    # Multi-enum Swift file like real StaffWithdraw.swift
    (scenarios / "staff/StaffWithdraw.swift").write_text(
        """enum StaffWithdrawHelper {
    static let ignored = "not-registered"
}
/// 撤回刚新建的卡片。
@MainActor
public enum StaffWithdrawNewCard {
    public nonisolated static let name = "staff-withdraw-new"
    public static func run(_ session: Session) async throws {
        try await session.step("撤回新卡并验证消失") {}
    }
}
/// 撤回复用卡片。
@MainActor
public enum StaffWithdrawReuse {
    public nonisolated static let name = "staff-withdraw-reuse"
    public static func run(_ session: Session) async throws {
        try await session.step("撤回复用卡并保留原卡") {}
    }
}
"""
    )
    (checks / "staff/staff-archive.checks.md").write_text(
        "# 幕僚归档\n\n运行 `bash scripts/desktop-e2e.sh staff-archive --visual`。\n"
    )
    (checks / "staff/staff-withdraw-new.checks.md").write_text("# 撤回新卡\n")

    (scenarios / "boot/BootModule.swift").write_text(
        """import E2EKit
public enum BootModule {
    public static let manifest = DesktopModule(
        name: "boot",
        scenarioNames: [BootSyncAnimation.name],
        run: { _, _ in false }
    )
}
"""
    )
    (scenarios / "boot/BootSyncAnimation.swift").write_text(
        """/// 启动同步动画。
@MainActor
public enum BootSyncAnimation {
    public nonisolated static let name = "boot-sync-animation"
    public static func run(_ session: Session) async throws {
        try await session.step("首屏同步展示") {}
    }
}
"""
    )
    (checks / "boot/boot-sync-animation.checks.md").write_text("# 启动动画\n")

    maps_dir = root / "docs/behavior-map/modules"
    maps_dir.mkdir(parents=True)
    # staff has 3/4 = 75% of scenarios (>= 12% threshold) -> split into 2 domains
    (maps_dir / "staff.json").write_text(
        json.dumps(
            {
                "module": "staff",
                "title": "幕僚工作流",
                "summary": "幕僚归档与撤回",
                "code_paths": ["crates/app/src/staff/"],
                "domains": [
                    {
                        "id": "staff-archive",
                        "title": "任务归档",
                        "behaviors": [
                            {
                                "id": "B-STAFF-ARCHIVE-01",
                                "title": "归档任务后支持撤销与新消息取消归档",
                                "phase": "phase1",
                                "priority": "P0",
                                "keywords": ["归档", "archive", "撤销"],
                                "docs": [
                                    {
                                        "path": "docs/design-docs/staff.md",
                                        "section": "Archive",
                                        "status": "current",
                                    }
                                ],
                                "scenarios": ["staff-archive"],
                            }
                        ],
                    },
                    {
                        "id": "staff-withdraw",
                        "title": "派发撤回",
                        "behaviors": [
                            {
                                "id": "B-STAFF-WITHDRAW-01",
                                "title": "撤回新派发或复用派发卡片",
                                "phase": "phase1",
                                "priority": "P1",
                                "keywords": ["撤回", "withdraw"],
                                "docs": [],
                                "scenarios": [
                                    "staff-withdraw-new",
                                    "staff-withdraw-reuse",
                                ],
                            },
                            {
                                "id": "B-STAFF-GAP-01",
                                "title": "批量归档待补 E2E 行为",
                                "phase": "phase2",
                                "priority": "P2",
                                "keywords": ["批量归档"],
                                "docs": [],
                                "scenarios": [],
                            },
                        ],
                    },
                ],
            },
            ensure_ascii=False,
            indent=2,
        )
    )
    (maps_dir / "boot.json").write_text(
        json.dumps(
            {
                "module": "boot",
                "title": "启动引导",
                "summary": "冷启动动画",
                "code_paths": ["crates/app/src/boot/"],
                "domains": [
                    {
                        "id": "boot-splash",
                        "title": "启动同步",
                        "behaviors": [
                            {
                                "id": "B-BOOT-01",
                                "title": "启动过渡动画与主窗同步",
                                "phase": "phase1",
                                "priority": "P1",
                                "keywords": ["启动", "splash"],
                                "docs": [],
                                "scenarios": ["boot-sync-animation"],
                            }
                        ],
                    }
                ],
            },
            ensure_ascii=False,
            indent=2,
        )
    )


class BehaviorMapTests(unittest.TestCase):
    def test_scan_parses_multiple_enums_visual_flags_and_checks(self) -> None:
        """场景：扫描 desktop-e2e 目录时正确解析单文件多 enum、--visual 名单、步骤摘要与 checks 文件。

        数据构造：构建 2 个模块（staff 3 条含同文件双 enum，boot 1 条），共 4 条场景，其中 2 条 visual。
        执行过程：调用 scan_e2e_catalog(root)。
        预期结果：正断言准确返回 2 模块、4 场景、staff-withdraw-new/reuse 独立解析并挂接 checks；
        负断言为未注册 helper 常量不混入结果、非 visual 场景 visual=False。
        """
        bm = load_behavior_map_module()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            create_fixture_repo(root)
            catalog = bm.scan_e2e_catalog(root)

            self.assertEqual(
                [m["module"] for m in catalog["modules"]],
                ["staff", "boot"],
                "应按 Catalog.swift 顺序解析出 staff 与 boot 两个模块",
            )
            scenarios = catalog["scenarios"]
            self.assertEqual(len(scenarios), 4, "总场景数应精确等于 4")
            self.assertNotIn("not-registered", scenarios, "未在 Module.swift 注册的 helper 常量不应进入目录")
            self.assertTrue(scenarios["staff-archive"]["visual"], "staff-archive 应标记为 visual")
            self.assertTrue(scenarios["staff-withdraw-new"]["visual"], "staff-withdraw-new 应标记为 visual")
            self.assertFalse(scenarios["staff-withdraw-reuse"]["visual"], "staff-withdraw-reuse 未列入 visual 应为 False")
            self.assertEqual(
                scenarios["staff-archive"]["steps"],
                ["归档任务并检查提示", "新消息取消归档"],
                "应按顺序提取 session.step 步骤摘要",
            )
            self.assertEqual(
                scenarios["staff-archive"]["checks"],
                ["test/desktop-e2e/checks/staff/staff-archive.checks.md"],
                "应自动匹配同名 checks 文件",
            )
            self.assertEqual(
                scenarios["staff-withdraw-new"]["source"],
                "test/desktop-e2e/Scenarios/staff/StaffWithdraw.swift",
                "多 enum 文件中的场景应关联到正确源码路径",
            )

    def test_validate_detects_orphan_scenario_dead_doc_and_heavy_unsplit(self) -> None:
        """场景：防漂移校验拦截孤儿 E2E、死链行为文档以及高占比模块未拆分子域三类违规。

        数据构造：基线夹具中 staff 占 3/4=75%（>=12% 阈值）且已拆 2 子域，应零错误通过；
        随后分别构造：(1) 移除 staff-withdraw-reuse 引用形成孤儿用例；(2) 引用不存在的文档路径；
        (3) 将占 75% 的 staff 合并回 1 个子域触发占比拆分告警。
        执行过程：依次修改夹具并运行 validate_behavior_map(root)。
        预期结果：基线 0 错误；三类破坏分别触发对应明确错误码/提示且不漏报。
        """
        bm = load_behavior_map_module()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            create_fixture_repo(root)

            baseline_errors = bm.validate_behavior_map(root)
            self.assertEqual(baseline_errors, [], f"基线合法映射不应有错误：{baseline_errors}")

            staff_path = root / "docs/behavior-map/modules/staff.json"
            data = json.loads(staff_path.read_text())

            # 1) 孤儿场景 + 2) 死链文档 + 3) 重模块只留 1 个子域
            merged_behavior = data["domains"][0]["behaviors"][0]
            merged_behavior["docs"].append({"path": "docs/nonexistent.md", "status": "current"})
            merged_behavior["scenarios"] = ["staff-archive", "staff-withdraw-new", "nonexistent-e2e"]
            data["domains"] = [{"id": "only-one", "title": "未拆分", "behaviors": [merged_behavior]}]
            staff_path.write_text(json.dumps(data, ensure_ascii=False, indent=2))

            errors = bm.validate_behavior_map(root)
            joined = "\n".join(errors)
            self.assertIn("staff-withdraw-reuse", joined, "必须拦截未登记到行为树的孤儿 E2E 场景")
            self.assertIn("nonexistent-e2e", joined, "必须拦截不存在的 E2E 场景引用")
            self.assertIn("docs/nonexistent.md", joined, "必须拦截不存在的行为文档死链")
            self.assertIn("split", joined.lower(), "高占比模块未拆分子域必须触发拆分规则错误")

    def test_stats_computes_proportion_and_three_layer_funnel(self) -> None:
        """场景：统计引擎准确计算模块占比、子域占比及产品行为/文档/E2E 三层覆盖漏斗。

        数据构造：夹具共 4 条 E2E（staff 3 条 = 75.0%，boot 1 条 = 25.0%）、4 条产品行为
        （phase1 3 条 = 75.0%，有 current 文档 1 条 = 25.0%，有 E2E 覆盖 3 条 = 75.0%，缺口 1 条）。
        执行过程：调用 compute_stats(root)。
        预期结果：正断言各层级计数、占比百分比与重模块标记严格匹配；负断言 boot 不被误标为 heavy。
        """
        bm = load_behavior_map_module()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            create_fixture_repo(root)
            stats = bm.compute_stats(root)

            summary = stats["summary"]
            self.assertEqual(summary["total_scenarios"], 4, "总 E2E 场景数应为 4")
            self.assertEqual(summary["visual_scenarios"], 2, "支持 --visual 的场景数应为 2")
            self.assertEqual(summary["total_behaviors"], 4, "总行为数应为 4")
            self.assertEqual(summary["phase1_behaviors"], 3, "一期行为数应为 3")
            self.assertEqual(summary["doc_covered_behaviors"], 1, "具备现行文档的行为数应为 1")
            self.assertEqual(summary["e2e_covered_behaviors"], 3, "具备 E2E 覆盖的行为数应为 3")
            self.assertEqual(summary["uncovered_behaviors"], 1, "缺 E2E 覆盖的行为数应为 1")
            self.assertAlmostEqual(summary["e2e_coverage_pct"], 75.0, places=1, msg="E2E 覆盖率应为 75.0%")
            self.assertAlmostEqual(summary["doc_coverage_pct"], 25.0, places=1, msg="文档覆盖率应为 25.0%")

            by_mod = {m["module"]: m for m in stats["modules"]}
            self.assertTrue(by_mod["staff"]["is_heavy"], "占比 75% 的 staff 应标记为 heavy 重模块")
            self.assertAlmostEqual(by_mod["staff"]["scenario_share_pct"], 75.0, places=1, msg="staff 场景占比应为 75%")
            self.assertFalse(by_mod["boot"]["is_heavy"], "在阈值为 30% 时不应误标，此处校验 boot 占比精确为 25%")
            self.assertEqual(len(by_mod["staff"]["domains"]), 2, "staff 应有 2 个子域占比明细")

    def test_locate_supports_code_paths_doc_reverse_and_keyword_query(self) -> None:
        """场景：快速定位工具分别支持按改动文件、行为文档反查和自然语言关键词精准输出回归命令。

        数据构造：同标准夹具，staff 关联 crates/app/src/staff/ 和 docs/design-docs/staff.md，
        其中 B-STAFF-GAP-01 无 E2E 覆盖。
        执行过程：分别执行 (1) files=["crates/app/src/staff/archive.rs"]；(2) doc="docs/design-docs/staff.md"；
        (3) query="归档 撤销"；(4) query="批量归档"。
        预期结果：正断言精准命中 staff 模块及对应 `--visual` 命令、checks 路径，且查询未覆盖行为时返回缺口提醒；
        负断言查询归档时不会误命中 boot 模块。
        """
        bm = load_behavior_map_module()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            create_fixture_repo(root)

            res_files = bm.locate(root, files=["crates/app/src/staff/archive.rs"])
            self.assertEqual(
                [m["module"] for m in res_files["matched_modules"]],
                ["staff"],
                "改动 staff 代码文件应精准定位到 staff 模块",
            )
            self.assertEqual(
                res_files["matched_behaviors"][0]["id"],
                "B-STAFF-ARCHIVE-01",
                "改动 archive.rs 时应通过文件名词干加权将归档行为排在首位",
            )
            cmds = [s["command"] for s in res_files["recommended_scenarios"]]
            self.assertIn(
                "bash scripts/desktop-e2e.sh staff-archive --visual",
                cmds,
                "visual 场景命令必须自动附加 --visual",
            )
            self.assertIn(
                "bash scripts/desktop-e2e.sh staff-withdraw-reuse",
                cmds,
                "非 visual 场景命令不得错误附加 --visual",
            )

            res_doc = bm.locate(root, doc="docs/design-docs/staff.md")
            self.assertEqual(
                [b["id"] for b in res_doc["matched_behaviors"]],
                ["B-STAFF-ARCHIVE-01"],
                "按行为文档反查应精确命中引用该文档的行为节点",
            )

            res_query = bm.locate(root, query="归档 撤销")
            self.assertEqual(
                [b["id"] for b in res_query["matched_behaviors"]],
                ["B-STAFF-ARCHIVE-01"],
                "关键词检索应精准命中归档行为",
            )
            self.assertNotIn(
                "boot",
                [m["module"] for m in res_query["matched_modules"]],
                "检索归档不应误命中无关模块 boot",
            )

            res_gap = bm.locate(root, query="批量归档")
            self.assertEqual(
                [b["id"] for b in res_gap["uncovered_behaviors"]],
                ["B-STAFF-GAP-01"],
                "命中无 E2E 覆盖的行为时必须显式列入 uncovered_behaviors 风险提醒",
            )

    def test_render_outputs_offline_non_mermaid_mindmap_and_readme(self) -> None:
        """场景：渲染器生成完全离线、不含 Mermaid 的交互式 HTML 思维导图与包含占比表的 README。

        数据构造：标准 2 模块夹具。
        执行过程：运行 render_artifacts(root, write=True)。
        预期结果：正断言生成 mindmap.html 与 README.md，包含 L0/L1 数据载荷与占比数字；
        负断言 HTML 不含 mermaid 及外链 CDN script，且校验 --check-rendered 通过。
        """
        bm = load_behavior_map_module()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            create_fixture_repo(root)
            bm.render_artifacts(root, write=True)

            html_path = root / "docs/behavior-map/mindmap.html"
            readme_path = root / "docs/behavior-map/README.md"
            self.assertTrue(html_path.exists(), "应生成本地可交互 mindmap.html")
            self.assertTrue(readme_path.exists(), "应生成总览 README.md")

            html = html_path.read_text()
            self.assertIn("B-STAFF-ARCHIVE-01", html, "HTML 内嵌载荷应包含产品行为节点")
            self.assertIn("staff-archive --visual", html, "HTML 应包含可直接复制的 E2E 回归命令")
            self.assertNotIn("mermaid", html.lower(), "必须遵守仓库禁令，不得包含 Mermaid")
            self.assertNotIn("https://", html, "本地交互式思维导图必须零外部 CDN 依赖")

            readme = readme_path.read_text()
            self.assertIn("75.0%", readme, "README 占比表应包含准确的模块占比数据")
            self.assertNotIn("```mermaid", readme.lower(), "README 不得使用 Mermaid 代码块")

            drift = bm.validate_behavior_map(root, check_rendered=True)
            self.assertEqual(drift, [], f"刚渲染完的产物经 --check-rendered 校验应零差异：{drift}")


if __name__ == "__main__":
    unittest.main()
