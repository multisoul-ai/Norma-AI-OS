#!/usr/bin/env python3
"""Render docs/behavior-map/README.md and offline interactive mindmap.html from SSOT."""

from __future__ import annotations

import json
from typing import Any


def render_readme(
    stats: dict[str, Any],
    maps: dict[str, dict[str, Any]],
    catalog: dict[str, Any],
) -> str:
    """Render deterministic Markdown overview and proportion/coverage tables."""
    s = stats["summary"]
    threshold = stats["split_threshold_pct"]
    heavy_label = ", ".join(f"`{m}`" for m in s["heavy_modules"]) if s["heavy_modules"] else "无"

    lines: list[str] = [
        "# Norma OS 产品行为、行为文档与 E2E 用例思维导图",
        "",
        "本目录维护 Norma OS 桌面端的 **三层用例关系单一事实源（SSOT）**，供人类查阅思维导图与 `norma-regression-locate` 技能秒级定位最小 E2E 回归集合。",
        "",
        "- **可视化脑图**：直接用浏览器打开离线文件 [`mindmap.html`](mindmap.html)（支持 L0 占比总览、L1 模块三层钻取、按层折叠、全局搜索与一键复制 E2E 命令）。",
        "- **数据源目录**：[`modules/`](modules/) 按 10 个桌面 E2E 模块拆分为独立 JSON，由 `scripts/behavior_map.py` 校验防漂移。",
        "",
        "## 三层关系模型",
        "",
        "```text",
        "Norma OS 行为与用例总图 (L0 按模块占比分层)",
        "└── 模块 (workspace / canvas / content / settings / voice / brain / staff / agent / boot / island)",
        "    └── 子能力域 (占比 ≥ 12% 的重模块强制按功能域二次拆分)",
        "        └── [第 1 层 · 产品行为] B-<MOD>-* (phase1/phase2 · P0/P1/P2 · 关键词)",
        "            ├── [第 2 层 · 行为文档] docs/... 或 CONTEXT.md 章节指针 (current / outdated / missing)",
        "            └── [第 3 层 · E2E 测试用例] scenario_id 引用 (自动关联 --visual、Swift 步骤与 checks 清单)",
        "```",
        "",
        "## 全局三层覆盖与占比概览",
        "",
        f"- **模块规模**：共 `{s['total_modules']}` 个模块；占比 ≥ `{threshold}%` 的重模块（{heavy_label}）合占全仓 E2E 的 **`{s['heavy_scenario_share_pct']}%`**，已强制按子域分层拆分。",
        f"- **第 1 层（产品行为）**：共 `{s['total_behaviors']}` 条（一期行为 `{s['phase1_behaviors']}` 条，占 `{s['phase1_share_pct']}%`）。",
        f"- **第 2 层（行为文档）**：现行文档覆盖 `{s['doc_covered_behaviors']}/{s['total_behaviors']}` 条（**`{s['doc_coverage_pct']}%`**），待补/缺文档 `{s['missing_doc_behaviors']}` 条，待更新 `{s['outdated_doc_behaviors']}` 条。",
        f"- **第 3 层（E2E 测试用例）**：共 `{s['total_scenarios']}` 条桌面 E2E（其中 `--visual` 模型看图 `{s['visual_scenarios']}` 条，占 **`{s['visual_scenario_pct']}%`**）；行为层 E2E 覆盖 `{s['e2e_covered_behaviors']}/{s['total_behaviors']}` 条（**`{s['e2e_coverage_pct']}%`**），待补 E2E 缺口 `{s['uncovered_behaviors']}` 条。",
        "",
        "## 按模块占比与分层拆分总表",
        "",
        "| 模块 | 名称 | 占比分级 | 子域数 | E2E 数 (占比) | --visual | 行为数 | 一期行为 | 文档覆盖 | E2E 覆盖 | 映射文件 |",
        "| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |",
    ]

    for m in stats["modules"]:
        tier = "重模块 (≥12%)" if m["is_heavy"] else "常规模块"
        lines.append(
            f"| `{m['module']}` | {m['title']} | {tier} | {m['domain_count']} "
            f"| {m['scenario_count']} ({m['scenario_share_pct']:.1f}%) "
            f"| {m['visual_count']} ({m['visual_scenario_pct']:.1f}%) "
            f"| {m['behavior_count']} | {m['phase1_behaviors']} "
            f"| {m['doc_covered_behaviors']}/{m['behavior_count']} ({m['doc_coverage_pct']:.1f}%) "
            f"| {m['e2e_covered_behaviors']}/{m['behavior_count']} ({m['e2e_coverage_pct']:.1f}%) "
            f"| [`{m['module']}.json`](modules/{m['module']}.json) |"
        )

    heavy_mods = [m for m in stats["modules"] if m["is_heavy"]]
    if heavy_mods:
        lines.extend(["", "## 重模块子域拆分明细", ""])
        for m in heavy_mods:
            lines.append(
                f"### `{m['module']}` · {m['title']}（{m['scenario_count']} 条 E2E，占全仓 {m['scenario_share_pct']:.1f}%）"
            )
            lines.append("")
            lines.append("| 子域 | 行为数 | E2E 场景数 | 模块内场景占比 | 文档覆盖 | E2E 覆盖 |")
            lines.append("| --- | ---: | ---: | ---: | ---: | ---: |")
            for d in m["domains"]:
                lines.append(
                    f"| {d['title']} (`{d['id']}`) | {d['behavior_count']} | {d['scenario_count']} "
                    f"| {d['scenario_share_in_module_pct']:.1f}% "
                    f"| {d['doc_covered']}/{d['behavior_count']} "
                    f"| {d['e2e_covered']}/{d['behavior_count']} |"
                )
            lines.append("")

    lines.extend(
        [
            "## 常用命令",
            "",
            "```bash",
            "# 1. 根据当前改动自动定位受影响模块、行为文档与最小 E2E 回归命令",
            "python3 scripts/behavior_map.py locate --git-diff dev",
            "",
            "# 2. 按自然语言关键词、代码文件或行为文档反查最小 E2E",
            "python3 scripts/behavior_map.py locate --query \"归档 撤销\"",
            "python3 scripts/behavior_map.py locate --files crates/app/src/island/bloub_view.rs",
            "python3 scripts/behavior_map.py locate --doc docs/design-docs/2026-10-23-norma-brain-acp.md",
            "",
            "# 3. 查看占比与三层覆盖漏斗",
            "python3 scripts/behavior_map.py stats",
            "",
            "# 4. 修改映射或新增 E2E 后重新生成思维导图并做防漂移校验",
            "python3 scripts/behavior_map.py render",
            "python3 scripts/behavior_map.py check --check-rendered",
            "```",
            "",
        ]
    )
    return "\n".join(lines)


def _build_embedded_payload(
    stats: dict[str, Any],
    maps: dict[str, dict[str, Any]],
    catalog: dict[str, Any],
) -> dict[str, Any]:
    all_scenarios = catalog["scenarios"]
    modules_payload: list[dict[str, Any]] = []
    for mod_stat in stats["modules"]:
        mod_name = mod_stat["module"]
        mod_map = maps.get(mod_name, {})
        domain_stats_by_id = {d["id"]: d for d in mod_stat["domains"]}
        domains_out: list[dict[str, Any]] = []
        for domain in mod_map.get("domains", []):
            d_stat = domain_stats_by_id.get(domain.get("id", ""), {})
            behaviors_out: list[dict[str, Any]] = []
            for b in domain.get("behaviors", []):
                b_scenarios = []
                for s_name in b.get("scenarios", []):
                    meta = all_scenarios.get(s_name)
                    if meta:
                        b_scenarios.append(
                            {
                                "name": meta["name"],
                                "visual": meta["visual"],
                                "command": meta["command"],
                                "source": meta["source"],
                                "doc": meta["doc"],
                                "steps": meta["steps"],
                                "checks": meta["checks"],
                            }
                        )
                behaviors_out.append(
                    {
                        "id": b.get("id", ""),
                        "title": b.get("title", ""),
                        "phase": b.get("phase", "phase1"),
                        "priority": b.get("priority", "P1"),
                        "keywords": b.get("keywords", []),
                        "docs": b.get("docs", []),
                        "scenarios": b_scenarios,
                    }
                )
            domains_out.append(
                {
                    "id": domain.get("id", ""),
                    "title": domain.get("title", ""),
                    "scenario_count": d_stat.get("scenario_count", 0),
                    "scenario_share_in_module_pct": d_stat.get("scenario_share_in_module_pct", 0.0),
                    "behavior_count": len(behaviors_out),
                    "doc_covered": d_stat.get("doc_covered", 0),
                    "e2e_covered": d_stat.get("e2e_covered", 0),
                    "behaviors": behaviors_out,
                }
            )
        modules_payload.append(
            {
                "module": mod_name,
                "title": mod_stat["title"],
                "summary": mod_stat["summary"],
                "code_paths": mod_stat["code_paths"],
                "scenario_count": mod_stat["scenario_count"],
                "visual_count": mod_stat["visual_count"],
                "scenario_share_pct": mod_stat["scenario_share_pct"],
                "behavior_count": mod_stat["behavior_count"],
                "phase1_behaviors": mod_stat["phase1_behaviors"],
                "doc_covered_behaviors": mod_stat["doc_covered_behaviors"],
                "doc_coverage_pct": mod_stat["doc_coverage_pct"],
                "e2e_covered_behaviors": mod_stat["e2e_covered_behaviors"],
                "e2e_coverage_pct": mod_stat["e2e_coverage_pct"],
                "is_heavy": mod_stat["is_heavy"],
                "domains": domains_out,
            }
        )
    return {
        "split_threshold_pct": stats["split_threshold_pct"],
        "summary": stats["summary"],
        "modules": modules_payload,
    }


def render_mindmap_html(
    stats: dict[str, Any],
    maps: dict[str, dict[str, Any]],
    catalog: dict[str, Any],
) -> str:
    """Render a self-contained offline interactive mindmap HTML (zero external URLs, zero diagram DSL)."""
    payload = _build_embedded_payload(stats, maps, catalog)
    payload_json = json.dumps(payload, ensure_ascii=False, separators=(",", ":")).replace(
        "</", "<\\/"
    )
    return _HTML_TEMPLATE.replace("__BEHAVIOR_MAP_PAYLOAD__", payload_json)


_HTML_TEMPLATE = """<!doctype html>
<html lang="zh-Hans" data-theme="dark">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Norma OS · 产品行为 / 行为文档 / E2E 思维导图</title>
<style>
:root {
  --bg: #0d1016;
  --surface: #151923;
  --surface-2: #1c2230;
  --surface-hover: #242b3d;
  --border: rgba(255, 255, 255, 0.09);
  --border-strong: rgba(255, 255, 255, 0.18);
  --text: #eef1f7;
  --text-muted: #98a2b3;
  --text-dim: #6f7a8c;
  --accent: #818cf8;
  --accent-soft: rgba(129, 140, 248, 0.16);
  --layer1: #f59e0b;
  --layer1-soft: rgba(245, 158, 11, 0.14);
  --layer2: #10b981;
  --layer2-soft: rgba(16, 185, 129, 0.14);
  --layer3: #38bdf8;
  --layer3-soft: rgba(56, 189, 248, 0.14);
  --visual: #c084fc;
  --visual-soft: rgba(192, 132, 252, 0.16);
  --warn: #fb7185;
  --warn-soft: rgba(251, 113, 133, 0.14);
  --line: rgba(148, 163, 184, 0.34);
  --line-active: rgba(129, 140, 248, 0.85);
  --shadow: 0 12px 32px rgba(0, 0, 0, 0.38);
  --font-sans: -apple-system, BlinkMacSystemFont, "SF Pro Text", "PingFang SC", "Helvetica Neue", sans-serif;
  --font-mono: "SF Mono", ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
}
html[data-theme="light"] {
  --bg: #f5f6fa;
  --surface: #ffffff;
  --surface-2: #f0f2f7;
  --surface-hover: #e6eaf3;
  --border: rgba(15, 23, 42, 0.1);
  --border-strong: rgba(15, 23, 42, 0.2);
  --text: #111827;
  --text-muted: #4b5563;
  --text-dim: #6b7280;
  --accent: #4f46e5;
  --accent-soft: rgba(79, 70, 229, 0.1);
  --layer1: #b45309;
  --layer1-soft: rgba(245, 158, 11, 0.14);
  --layer2: #047857;
  --layer2-soft: rgba(16, 185, 129, 0.12);
  --layer3: #0369a1;
  --layer3-soft: rgba(14, 165, 233, 0.12);
  --visual: #7e22ce;
  --visual-soft: rgba(147, 51, 234, 0.12);
  --warn: #be123c;
  --warn-soft: rgba(225, 29, 72, 0.1);
  --line: rgba(100, 116, 139, 0.35);
  --line-active: rgba(79, 70, 229, 0.85);
  --shadow: 0 10px 26px rgba(15, 23, 42, 0.08);
}
* { box-sizing: border-box; }
html, body {
  margin: 0;
  height: 100%;
  background: var(--bg);
  color: var(--text);
  font-family: var(--font-sans);
  font-size: 13px;
  line-height: 1.45;
  overflow: hidden;
  -webkit-font-smoothing: antialiased;
}
.app {
  display: grid;
  grid-template-rows: auto auto 1fr;
  height: 100vh;
}
.topbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  padding: 10px 16px;
  background: var(--surface);
  border-bottom: 1px solid var(--border);
}
.brand {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}
.brand-dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: linear-gradient(135deg, var(--accent), var(--layer3));
  box-shadow: 0 0 12px var(--accent);
}
.brand h1 {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
  letter-spacing: -0.01em;
  white-space: nowrap;
}
.brand-sub {
  color: var(--text-muted);
  font-size: 12px;
  white-space: nowrap;
}
.controls {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.search-box {
  position: relative;
  width: 240px;
}
.search-box input {
  width: 100%;
  padding: 6px 28px 6px 10px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--surface-2);
  color: var(--text);
  font-size: 12px;
  outline: none;
}
.search-box input:focus {
  border-color: var(--accent);
}
.search-clear {
  position: absolute;
  right: 6px;
  top: 50%;
  transform: translateY(-50%);
  border: none;
  background: transparent;
  color: var(--text-muted);
  cursor: pointer;
  font-size: 13px;
  display: none;
}
.btn-group {
  display: inline-flex;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 2px;
  gap: 2px;
}
button.chip, button.icon-btn {
  border: 1px solid transparent;
  background: transparent;
  color: var(--text-muted);
  padding: 4px 9px;
  border-radius: 6px;
  font-size: 12px;
  cursor: pointer;
  transition: background 120ms ease, color 120ms ease, border-color 120ms ease;
  white-space: nowrap;
}
button.chip:hover, button.icon-btn:hover {
  background: var(--surface-hover);
  color: var(--text);
}
button.chip.active {
  background: var(--accent-soft);
  color: var(--accent);
  border-color: rgba(129, 140, 248, 0.35);
  font-weight: 500;
}
button.icon-btn {
  background: var(--surface-2);
  border-color: var(--border);
  color: var(--text);
}
.kpi-strip {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 8px 16px;
  background: var(--surface);
  border-bottom: 1px solid var(--border);
  flex-wrap: wrap;
}
.kpi-items {
  display: flex;
  align-items: center;
  gap: 16px;
  flex-wrap: wrap;
}
.kpi {
  display: flex;
  align-items: baseline;
  gap: 6px;
}
.kpi-label {
  font-size: 11px;
  color: var(--text-muted);
}
.kpi-val {
  font-size: 13px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}
.kpi-val.l1 { color: var(--layer1); }
.kpi-val.l2 { color: var(--layer2); }
.kpi-val.l3 { color: var(--layer3); }
.kpi-val.vis { color: var(--visual); }
.legend {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 11px;
  color: var(--text-muted);
}
.legend-item {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}
.dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
}
.main {
  display: grid;
  grid-template-columns: 248px 1fr 330px;
  min-height: 0;
}
.sidebar {
  background: var(--surface);
  border-right: 1px solid var(--border);
  overflow-y: auto;
  padding: 12px 10px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.nav-section-title {
  font-size: 11px;
  font-weight: 600;
  color: var(--text-dim);
  padding: 6px 8px 2px;
  text-transform: uppercase;
  letter-spacing: 0.04em;
}
.nav-item {
  width: 100%;
  text-align: left;
  border: 1px solid transparent;
  background: transparent;
  color: var(--text);
  padding: 8px 10px;
  border-radius: 9px;
  cursor: pointer;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.nav-item:hover {
  background: var(--surface-hover);
}
.nav-item.active {
  background: var(--accent-soft);
  border-color: rgba(129, 140, 248, 0.38);
}
.nav-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}
.nav-name {
  font-weight: 600;
  font-size: 12.5px;
  display: flex;
  align-items: center;
  gap: 5px;
}
.nav-share {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-muted);
}
.nav-sub {
  font-size: 11px;
  color: var(--text-muted);
  display: flex;
  justify-content: space-between;
}
.share-track {
  height: 4px;
  border-radius: 99px;
  background: var(--surface-2);
  overflow: hidden;
}
.share-fill {
  height: 100%;
  border-radius: 99px;
  background: linear-gradient(90deg, var(--accent), var(--layer3));
}
.share-fill.heavy {
  background: linear-gradient(90deg, var(--layer1), var(--warn));
}
.badge {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  padding: 1px 6px;
  border-radius: 999px;
  font-size: 10.5px;
  font-weight: 500;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}
.badge.heavy { background: var(--layer1-soft); color: var(--layer1); }
.badge.l1 { background: var(--layer1-soft); color: var(--layer1); }
.badge.l2 { background: var(--layer2-soft); color: var(--layer2); }
.badge.l3 { background: var(--layer3-soft); color: var(--layer3); }
.badge.vis { background: var(--visual-soft); color: var(--visual); }
.badge.warn { background: var(--warn-soft); color: var(--warn); }
.badge.muted { background: var(--surface-2); color: var(--text-muted); }

.canvas-wrap {
  position: relative;
  overflow: hidden;
  background:
    radial-gradient(circle at 1px 1px, var(--border) 1px, transparent 0) 0 0 / 24px 24px,
    var(--bg);
  cursor: grab;
  user-select: none;
}
.canvas-wrap.dragging { cursor: grabbing; }
.viewport {
  position: absolute;
  top: 0;
  left: 0;
  transform-origin: 0 0;
  padding: 48px 80px;
}
.links-layer {
  position: absolute;
  top: 0;
  left: 0;
  pointer-events: none;
  overflow: visible;
}
.links-layer path {
  fill: none;
  stroke: var(--line);
  stroke-width: 1.6;
  transition: stroke 140ms ease;
}
.links-layer path.highlight {
  stroke: var(--line-active);
  stroke-width: 2.3;
}
.tree-root {
  position: relative;
  display: inline-flex;
  align-items: center;
}
.branch {
  display: flex;
  align-items: center;
  gap: 44px;
}
.children {
  display: flex;
  flex-direction: column;
  gap: 12px;
  position: relative;
}
.node-card {
  position: relative;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 11px;
  padding: 9px 12px;
  min-width: 170px;
  max-width: 310px;
  box-shadow: var(--shadow);
  cursor: pointer;
  transition: border-color 140ms ease, transform 140ms ease, background 140ms ease;
}
.node-card:hover {
  border-color: var(--border-strong);
  background: var(--surface-hover);
}
.node-card.selected {
  border-color: var(--accent);
  box-shadow: 0 0 0 2px var(--accent-soft), var(--shadow);
}
.node-card.kind-root {
  background: linear-gradient(145deg, var(--surface-2), var(--surface));
  border-color: rgba(129, 140, 248, 0.45);
  min-width: 220px;
}
.node-card.kind-module { border-left: 3px solid var(--accent); }
.node-card.kind-domain { border-left: 3px solid var(--text-muted); }
.node-card.kind-behavior { border-left: 3px solid var(--layer1); max-width: 330px; }
.node-card.kind-doc { border-left: 3px solid var(--layer2); max-width: 310px; }
.node-card.kind-e2e { border-left: 3px solid var(--layer3); max-width: 320px; }
.node-card.kind-gap { border-left: 3px solid var(--warn); border-style: dashed; }
.node-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 3px;
}
.node-title {
  font-weight: 600;
  font-size: 12.5px;
  color: var(--text);
  word-break: break-word;
}
.node-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  margin-top: 5px;
}
.node-sub {
  font-size: 11px;
  color: var(--text-muted);
  word-break: break-all;
}
.collapse-pill {
  font-size: 10.5px;
  font-family: var(--font-mono);
  padding: 1px 6px;
  border-radius: 99px;
  border: 1px solid var(--border);
  background: var(--surface-2);
  color: var(--text-muted);
  cursor: pointer;
}
.collapse-pill:hover {
  border-color: var(--accent);
  color: var(--accent);
}
.zoom-hud {
  position: absolute;
  right: 14px;
  bottom: 14px;
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 5px 8px;
  border-radius: 10px;
  background: var(--surface);
  border: 1px solid var(--border);
  box-shadow: var(--shadow);
}
.zoom-val {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-muted);
  min-width: 38px;
  text-align: center;
}
.inspector {
  background: var(--surface);
  border-left: 1px solid var(--border);
  overflow-y: auto;
  padding: 14px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.inspector h2 {
  margin: 0;
  font-size: 14px;
  line-height: 1.35;
}
.insp-card {
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 10px;
  padding: 10px 11px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.insp-label {
  font-size: 11px;
  font-weight: 600;
  color: var(--text-dim);
  text-transform: uppercase;
  letter-spacing: 0.04em;
}
.code-cmd {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  background: var(--bg);
  border: 1px solid var(--border);
  border-radius: 7px;
  padding: 6px 8px;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--layer3);
  word-break: break-all;
}
.copy-btn {
  flex-shrink: 0;
  border: 1px solid var(--border);
  background: var(--surface-2);
  color: var(--text);
  border-radius: 6px;
  padding: 3px 7px;
  font-size: 11px;
  cursor: pointer;
}
.copy-btn:hover {
  border-color: var(--accent);
  color: var(--accent);
}
.step-list {
  margin: 0;
  padding-left: 18px;
  font-size: 12px;
  color: var(--text-muted);
}
.step-list li { margin-bottom: 3px; }
.mono-path {
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--text-muted);
  word-break: break-all;
}
.empty-state {
  padding: 40px;
  color: var(--text-muted);
  font-size: 13px;
}
.toast {
  position: fixed;
  left: 50%;
  bottom: 20px;
  transform: translateX(-50%) translateY(12px);
  background: var(--surface-2);
  color: var(--text);
  border: 1px solid var(--accent);
  padding: 7px 14px;
  border-radius: 999px;
  font-size: 12px;
  opacity: 0;
  pointer-events: none;
  transition: opacity 150ms ease, transform 150ms ease;
  box-shadow: var(--shadow);
}
.toast.show {
  opacity: 1;
  transform: translateX(-50%) translateY(0);
}
@media (max-width: 1080px) {
  .main { grid-template-columns: 200px 1fr; }
  .inspector { display: none; }
}
</style>
</head>
<body>
<div class="app">
  <header class="topbar">
    <div class="brand">
      <span class="brand-dot"></span>
      <h1>Norma OS 行为与 E2E 思维导图</h1>
      <span class="brand-sub" id="viewCaption">L0 按模块占比分层总览</span>
    </div>
    <div class="controls">
      <div class="search-box">
        <input id="searchInput" type="search" placeholder="搜索行为 / 文档 / E2E 场景 / 关键词..." />
        <button id="searchClear" class="search-clear" title="清除">×</button>
      </div>
      <div class="btn-group" id="depthGroup" title="按层展开深度">
        <button class="chip" data-depth="1">子域</button>
        <button class="chip" data-depth="2">层1·行为</button>
        <button class="chip" data-depth="3">层2·文档</button>
        <button class="chip active" data-depth="4">层3·E2E</button>
      </div>
      <div class="btn-group" id="filterGroup" title="按状态筛选">
        <button class="chip active" data-filter="all">全部</button>
        <button class="chip" data-filter="phase1">一期</button>
        <button class="chip" data-filter="visual">--visual</button>
        <button class="chip" data-filter="missing-doc">缺文档</button>
        <button class="chip" data-filter="missing-e2e">缺E2E</button>
      </div>
      <button id="themeToggle" class="icon-btn" title="切换浅色/深色主题">浅色</button>
    </div>
  </header>

  <section class="kpi-strip">
    <div class="kpi-items" id="kpiItems"></div>
    <div class="legend">
      <span class="legend-item"><span class="dot" style="background:var(--accent)"></span>模块 / 子域</span>
      <span class="legend-item"><span class="dot" style="background:var(--layer1)"></span>层1 · 产品行为</span>
      <span class="legend-item"><span class="dot" style="background:var(--layer2)"></span>层2 · 行为文档</span>
      <span class="legend-item"><span class="dot" style="background:var(--layer3)"></span>层3 · E2E 用例</span>
      <span class="legend-item"><span class="dot" style="background:var(--warn)"></span>覆盖缺口</span>
    </div>
  </section>

  <div class="main">
    <aside class="sidebar" id="sidebar"></aside>
    <main class="canvas-wrap" id="canvasWrap">
      <div class="viewport" id="viewport">
        <svg class="links-layer" id="linksSvg"></svg>
        <div class="tree-root" id="treeRoot"></div>
      </div>
      <div class="zoom-hud">
        <button class="icon-btn" id="zoomOut">−</button>
        <span class="zoom-val" id="zoomVal">100%</span>
        <button class="icon-btn" id="zoomIn">+</button>
        <button class="icon-btn" id="zoomFit">适配</button>
      </div>
    </main>
    <aside class="inspector" id="inspector"></aside>
  </div>
</div>
<div class="toast" id="toast">已复制</div>

<script>
const DATA = __BEHAVIOR_MAP_PAYLOAD__;

const state = {
  activeView: "overview",
  depth: 4,
  filter: "all",
  query: "",
  collapsed: new Set(),
  selectedNode: null,
  scale: 1,
  tx: 24,
  ty: 24,
  dragging: false,
  dragStartX: 0,
  dragStartY: 0,
  originX: 0,
  originY: 0,
};

const els = {
  kpiItems: document.getElementById("kpiItems"),
  sidebar: document.getElementById("sidebar"),
  canvasWrap: document.getElementById("canvasWrap"),
  viewport: document.getElementById("viewport"),
  linksSvg: document.getElementById("linksSvg"),
  treeRoot: document.getElementById("treeRoot"),
  inspector: document.getElementById("inspector"),
  viewCaption: document.getElementById("viewCaption"),
  searchInput: document.getElementById("searchInput"),
  searchClear: document.getElementById("searchClear"),
  zoomVal: document.getElementById("zoomVal"),
  toast: document.getElementById("toast"),
  themeToggle: document.getElementById("themeToggle"),
};

function esc(str) {
  return String(str == null ? "" : str)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function showToast(msg) {
  els.toast.textContent = msg;
  els.toast.classList.add("show");
  clearTimeout(showToast._t);
  showToast._t = setTimeout(() => els.toast.classList.remove("show"), 1600);
}

function copyText(text) {
  if (navigator.clipboard && navigator.clipboard.writeText) {
    navigator.clipboard.writeText(text).then(() => showToast("已复制: " + text));
  } else {
    const ta = document.createElement("textarea");
    ta.value = text;
    document.body.appendChild(ta);
    ta.select();
    document.execCommand("copy");
    ta.remove();
    showToast("已复制: " + text);
  }
}

function behaviorMatches(b, mod, dom) {
  if (state.filter === "phase1" && b.phase !== "phase1") return false;
  if (state.filter === "visual" && !b.scenarios.some((s) => s.visual)) return false;
  if (state.filter === "missing-doc" && b.docs.some((d) => d.status === "current")) return false;
  if (state.filter === "missing-e2e" && b.scenarios.length > 0) return false;

  const q = state.query.trim().toLowerCase();
  if (!q) return true;
  const tokens = q.split(/\\s+/).filter(Boolean);
  const hay = [
    mod.module, mod.title, dom.title,
    b.id, b.title, ...(b.keywords || []),
    ...(b.docs || []).map((d) => (d.path || "") + " " + (d.section || "")),
    ...(b.scenarios || []).map((s) => s.name + " " + (s.doc || "") + " " + (s.steps || []).join(" ")),
  ].join(" ").toLowerCase();
  return tokens.every((t) => hay.includes(t));
}

function countModuleMatches(mod) {
  let n = 0;
  for (const dom of mod.domains) {
    for (const b of dom.behaviors) {
      if (behaviorMatches(b, mod, dom)) n += 1;
    }
  }
  return n;
}

function renderKpis() {
  const s = DATA.summary;
  els.kpiItems.innerHTML = [
    `<div class="kpi"><span class="kpi-label">模块 / 重模块(≥${DATA.split_threshold_pct}%)</span><span class="kpi-val">${s.total_modules} / ${s.heavy_modules.length} (${s.heavy_scenario_share_pct}%)</span></div>`,
    `<div class="kpi"><span class="kpi-label">层1 · 产品行为</span><span class="kpi-val l1">${s.total_behaviors} (一期 ${s.phase1_behaviors})</span></div>`,
    `<div class="kpi"><span class="kpi-label">层2 · 行为文档覆盖</span><span class="kpi-val l2">${s.doc_covered_behaviors}/${s.total_behaviors} (${s.doc_coverage_pct}%)</span></div>`,
    `<div class="kpi"><span class="kpi-label">层3 · E2E 场景</span><span class="kpi-val l3">${s.total_scenarios} (行为覆盖 ${s.e2e_coverage_pct}%)</span></div>`,
    `<div class="kpi"><span class="kpi-label">--visual 占比</span><span class="kpi-val vis">${s.visual_scenarios}/${s.total_scenarios} (${s.visual_scenario_pct}%)</span></div>`,
  ].join("");
}

function renderSidebar() {
  const heavy = DATA.modules.filter((m) => m.is_heavy);
  const std = DATA.modules.filter((m) => !m.is_heavy);
  const hasFilter = state.filter !== "all" || state.query.trim().length > 0;

  let html = `
    <div class="nav-section-title">分层视图</div>
    <button class="nav-item ${state.activeView === "overview" ? "active" : ""}" data-view="overview">
      <div class="nav-row">
        <span class="nav-name">L0 · 全仓占比总览</span>
        <span class="nav-share">100%</span>
      </div>
      <div class="nav-sub">
        <span>${DATA.summary.total_modules} 模块 · ${DATA.summary.total_behaviors} 行为</span>
        <span>${DATA.summary.total_scenarios} E2E</span>
      </div>
    </button>
  `;

  function sectionHtml(title, list) {
    if (!list.length) return "";
    let out = `<div class="nav-section-title">${title}</div>`;
    for (const m of list) {
      const hits = countModuleMatches(m);
      const hitTag = hasFilter ? `<span class="badge ${hits ? "l3" : "muted"}">命中 ${hits}</span>` : "";
      out += `
        <button class="nav-item ${state.activeView === m.module ? "active" : ""}" data-view="${m.module}">
          <div class="nav-row">
            <span class="nav-name">${m.module} ${hitTag}</span>
            <span class="nav-share">${m.scenario_share_pct.toFixed(1)}%</span>
          </div>
          <div class="share-track"><div class="share-fill ${m.is_heavy ? "heavy" : ""}" style="width:${Math.min(100, m.scenario_share_pct * 3.8)}%"></div></div>
          <div class="nav-sub">
            <span>${m.title}</span>
            <span>${m.domains.length}子域 · ${m.scenario_count}E2E</span>
          </div>
        </button>
      `;
    }
    return out;
  }

  html += sectionHtml(`L1 · 重模块 (≥${DATA.split_threshold_pct}% 已拆子域)`, heavy);
  html += sectionHtml("L1 · 常规模块", std);
  els.sidebar.innerHTML = html;

  els.sidebar.querySelectorAll(".nav-item").forEach((btn) => {
    btn.addEventListener("click", () => {
      state.activeView = btn.dataset.view;
      state.selectedNode = null;
      renderAll(true);
    });
  });
}

function buildOverviewTree() {
  const s = DATA.summary;
  const children = [];
  for (const mod of DATA.modules) {
    const domNodes = [];
    for (const dom of mod.domains) {
      const matched = dom.behaviors.filter((b) => behaviorMatches(b, mod, dom));
      if ((state.query.trim() || state.filter !== "all") && matched.length === 0) continue;
      domNodes.push({
        id: `ov-dom-${mod.module}-${dom.id}`,
        kind: "domain",
        title: dom.title,
        subtitle: `模块内占 ${dom.scenario_share_in_module_pct.toFixed(1)}%`,
        badges: [
          { cls: "l1", text: `${matched.length} 行为` },
          { cls: "l3", text: `${dom.scenario_count} E2E` },
        ],
        meta: { type: "domain", module: mod, domain: dom },
        children: [],
      });
    }
    if ((state.query.trim() || state.filter !== "all") && domNodes.length === 0) continue;
    children.push({
      id: `ov-mod-${mod.module}`,
      kind: "module",
      title: `${mod.module} · ${mod.title}`,
      subtitle: mod.summary,
      badges: [
        { cls: mod.is_heavy ? "heavy" : "muted", text: `占比 ${mod.scenario_share_pct.toFixed(1)}%` },
        { cls: "l1", text: `行为 ${mod.behavior_count}` },
        { cls: "l2", text: `文档 ${mod.doc_coverage_pct.toFixed(0)}%` },
        { cls: "l3", text: `E2E ${mod.scenario_count}` },
      ],
      meta: { type: "module", module: mod },
      children: state.depth >= 1 ? domNodes : [],
    });
  }
  return {
    id: "root-overview",
    kind: "root",
    title: "Norma OS 三层用例关系总图",
    subtitle: `${s.total_modules} 模块 · ${s.total_behaviors} 行为 · ${s.total_scenarios} E2E`,
    badges: [
      { cls: "heavy", text: `重模块占 ${s.heavy_scenario_share_pct}%` },
      { cls: "vis", text: `--visual ${s.visual_scenarios}` },
    ],
    meta: { type: "overview" },
    children,
  };
}

function buildModuleTree(mod) {
  const domNodes = [];
  for (const dom of mod.domains) {
    const behaviorNodes = [];
    for (const b of dom.behaviors) {
      if (!behaviorMatches(b, mod, dom)) continue;
      const leafNodes = [];
      if (state.depth >= 3) {
        if (b.docs && b.docs.length) {
          for (const d of b.docs) {
            leafNodes.push({
              id: `doc-${b.id}-${d.path}-${d.section || ""}`,
              kind: d.status === "current" ? "doc" : "gap",
              title: d.section ? `${d.path.split("/").pop()} · ${d.section}` : d.path.split("/").pop(),
              subtitle: d.path,
              badges: [
                { cls: d.status === "current" ? "l2" : "warn", text: `层2·${d.status}` },
              ],
              meta: { type: "doc", doc: d, behavior: b, module: mod },
              children: [],
            });
          }
        } else {
          leafNodes.push({
            id: `doc-gap-${b.id}`,
            kind: "gap",
            title: "暂无现行行为文档",
            subtitle: "可在 modules JSON 中补充 docs 锚点",
            badges: [{ cls: "warn", text: "层2·缺文档" }],
            meta: { type: "behavior", behavior: b, module: mod, domain: dom },
            children: [],
          });
        }
      }
      if (state.depth >= 4) {
        if (b.scenarios && b.scenarios.length) {
          for (const sc of b.scenarios) {
            leafNodes.push({
              id: `e2e-${b.id}-${sc.name}`,
              kind: "e2e",
              title: sc.name,
              subtitle: sc.doc || sc.source,
              badges: [
                { cls: "l3", text: "层3·E2E" },
                ...(sc.visual ? [{ cls: "vis", text: "--visual" }] : []),
                ...(sc.checks && sc.checks.length ? [{ cls: "muted", text: `${sc.checks.length} checks` }] : []),
              ],
              meta: { type: "e2e", scenario: sc, behavior: b, module: mod },
              children: [],
            });
          }
        } else {
          leafNodes.push({
            id: `e2e-gap-${b.id}`,
            kind: "gap",
            title: "待补 E2E 场景",
            subtitle: "按 norma-desktop-e2e/add-scenario.md 补齐",
            badges: [{ cls: "warn", text: "层3·缺E2E" }],
            meta: { type: "behavior", behavior: b, module: mod, domain: dom },
            children: [],
          });
        }
      }
      behaviorNodes.push({
        id: `beh-${b.id}`,
        kind: "behavior",
        title: `${b.id} · ${b.title}`,
        subtitle: (b.keywords || []).slice(0, 5).join(" / "),
        badges: [
          { cls: "l1", text: b.phase },
          { cls: "muted", text: b.priority },
          { cls: b.docs.some((d) => d.status === "current") ? "l2" : "warn", text: `文档 ${b.docs.length}` },
          { cls: b.scenarios.length ? "l3" : "warn", text: `E2E ${b.scenarios.length}` },
        ],
        meta: { type: "behavior", behavior: b, module: mod, domain: dom },
        children: state.depth >= 3 ? leafNodes : [],
      });
    }
    if ((state.query.trim() || state.filter !== "all") && behaviorNodes.length === 0) continue;
    domNodes.push({
      id: `dom-${mod.module}-${dom.id}`,
      kind: "domain",
      title: dom.title,
      subtitle: `子域占比 ${dom.scenario_share_in_module_pct.toFixed(1)}% · ${dom.scenario_count} E2E`,
      badges: [
        { cls: "l1", text: `${behaviorNodes.length} 行为` },
        { cls: "l2", text: `文档 ${dom.doc_covered}/${dom.behavior_count}` },
      ],
      meta: { type: "domain", module: mod, domain: dom },
      children: state.depth >= 2 ? behaviorNodes : [],
    });
  }
  return {
    id: `mod-${mod.module}`,
    kind: "root",
    title: `${mod.module} · ${mod.title}`,
    subtitle: mod.summary,
    badges: [
      { cls: mod.is_heavy ? "heavy" : "muted", text: `全仓占比 ${mod.scenario_share_pct.toFixed(1)}%` },
      { cls: "l2", text: `文档 ${mod.doc_coverage_pct.toFixed(0)}%` },
      { cls: "l3", text: `E2E ${mod.scenario_count}` },
    ],
    meta: { type: "module", module: mod },
    children: domNodes,
  };
}

function renderNodeDom(node) {
  const branch = document.createElement("div");
  branch.className = "branch";

  const card = document.createElement("div");
  card.className = `node-card kind-${node.kind}`;
  card.dataset.nodeId = node.id;
  if (state.selectedNode && state.selectedNode.id === node.id) {
    card.classList.add("selected");
  }

  const head = document.createElement("div");
  head.className = "node-head";
  const title = document.createElement("div");
  title.className = "node-title";
  title.textContent = node.title;
  head.appendChild(title);

  const hasChildren = node.children && node.children.length > 0;
  const isCollapsed = state.collapsed.has(node.id);
  if (hasChildren) {
    const toggle = document.createElement("button");
    toggle.className = "collapse-pill";
    toggle.textContent = isCollapsed ? `+${node.children.length}` : `−`;
    toggle.title = isCollapsed ? "展开子节点" : "折叠子节点";
    toggle.addEventListener("click", (e) => {
      e.stopPropagation();
      if (state.collapsed.has(node.id)) state.collapsed.delete(node.id);
      else state.collapsed.add(node.id);
      renderCanvas(false);
    });
    head.appendChild(toggle);
  }
  card.appendChild(head);

  if (node.subtitle) {
    const sub = document.createElement("div");
    sub.className = "node-sub";
    sub.textContent = node.subtitle;
    card.appendChild(sub);
  }

  if (node.badges && node.badges.length) {
    const meta = document.createElement("div");
    meta.className = "node-meta";
    for (const b of node.badges) {
      const span = document.createElement("span");
      span.className = `badge ${b.cls}`;
      span.textContent = b.text;
      meta.appendChild(span);
    }
    card.appendChild(meta);
  }

  card.addEventListener("click", (e) => {
    e.stopPropagation();
    if (state.activeView === "overview" && node.meta && (node.meta.type === "module" || node.meta.type === "domain")) {
      state.activeView = node.meta.module.module;
      state.selectedNode = node;
      renderAll(true);
      return;
    }
    state.selectedNode = node;
    document.querySelectorAll(".node-card.selected").forEach((el) => el.classList.remove("selected"));
    card.classList.add("selected");
    renderInspector();
    drawConnectors();
  });

  branch.appendChild(card);

  if (hasChildren && !isCollapsed) {
    const wrap = document.createElement("div");
    wrap.className = "children";
    for (const child of node.children) {
      wrap.appendChild(renderNodeDom(child));
    }
    branch.appendChild(wrap);
  }
  return branch;
}

function drawConnectors() {
  const svg = els.linksSvg;
  const vpRect = els.viewport.getBoundingClientRect();
  const s = state.scale || 1;
  svg.innerHTML = "";

  const branches = els.treeRoot.querySelectorAll(".branch");
  let maxX = 0;
  let maxY = 0;
  branches.forEach((branch) => {
    const parentCard = branch.firstElementChild;
    const childWrap = branch.children[1];
    if (!parentCard || !childWrap) return;
    const pRect = parentCard.getBoundingClientRect();
    const x1 = (pRect.right - vpRect.left) / s;
    const y1 = (pRect.top + pRect.height / 2 - vpRect.top) / s;
    const isParentSelected = parentCard.classList.contains("selected");

    Array.from(childWrap.children).forEach((childBranch) => {
      const childCard = childBranch.firstElementChild;
      if (!childCard) return;
      const cRect = childCard.getBoundingClientRect();
      const x2 = (cRect.left - vpRect.left) / s;
      const y2 = (cRect.top + cRect.height / 2 - vpRect.top) / s;
      const dx = Math.max(24, (x2 - x1) * 0.48);
      const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
      path.setAttribute("d", `M ${x1} ${y1} C ${x1 + dx} ${y1}, ${x2 - dx} ${y2}, ${x2} ${y2}`);
      if (isParentSelected || childCard.classList.contains("selected")) {
        path.classList.add("highlight");
      }
      svg.appendChild(path);
      maxX = Math.max(maxX, x2 + 40);
      maxY = Math.max(maxY, y1 + 40, y2 + 40);
    });
  });
  svg.setAttribute("width", Math.max(maxX, els.treeRoot.scrollWidth + 120));
  svg.setAttribute("height", Math.max(maxY, els.treeRoot.scrollHeight + 120));
}

function applyTransform() {
  els.viewport.style.transform = `translate(${state.tx}px, ${state.ty}px) scale(${state.scale})`;
  els.zoomVal.textContent = `${Math.round(state.scale * 100)}%`;
}

function fitToView() {
  const wrapRect = els.canvasWrap.getBoundingClientRect();
  const contentW = Math.max(1, els.treeRoot.scrollWidth + 120);
  const contentH = Math.max(1, els.treeRoot.scrollHeight + 96);
  const scaleX = (wrapRect.width - 32) / contentW;
  const scaleY = (wrapRect.height - 32) / contentH;
  state.scale = Math.max(0.45, Math.min(1.0, Math.min(scaleX, scaleY)));
  state.tx = 20;
  state.ty = Math.max(16, (wrapRect.height - contentH * state.scale) / 2);
  applyTransform();
  requestAnimationFrame(drawConnectors);
}

function renderInspector() {
  const node = state.selectedNode;
  if (!node || !node.meta) {
    const activeMod = DATA.modules.find((m) => m.module === state.activeView);
    if (activeMod) {
      els.inspector.innerHTML = `
        <h2>${activeMod.module} · ${activeMod.title}</h2>
        <div class="insp-card">
          <div class="insp-label">模块定位与占比</div>
          <div>${activeMod.summary}</div>
          <div class="node-meta">
            <span class="badge ${activeMod.is_heavy ? "heavy" : "muted"}">全仓占比 ${activeMod.scenario_share_pct.toFixed(1)}%</span>
            <span class="badge l1">行为 ${activeMod.behavior_count}</span>
            <span class="badge l2">文档 ${activeMod.doc_coverage_pct.toFixed(0)}%</span>
            <span class="badge l3">E2E ${activeMod.scenario_count}</span>
          </div>
        </div>
        <div class="insp-card">
          <div class="insp-label">关联代码路径</div>
          ${(activeMod.code_paths || []).map((p) => `<div class="mono-path">${p}</div>`).join("")}
        </div>
        <div class="insp-card">
          <div class="insp-label">整模块回归命令</div>
          <div class="code-cmd"><span>bash scripts/desktop-e2e.sh ${activeMod.module}</span><button class="copy-btn" data-copy="bash scripts/desktop-e2e.sh ${activeMod.module}">复制</button></div>
          <div class="code-cmd"><span>python3 scripts/behavior_map.py locate --module ${activeMod.module}</span><button class="copy-btn" data-copy="python3 scripts/behavior_map.py locate --module ${activeMod.module}">复制</button></div>
        </div>
      `;
    } else {
      els.inspector.innerHTML = `
        <h2>L0 全仓占比总览</h2>
        <div class="insp-card">
          <div class="insp-label">使用说明</div>
          <div>点击左侧或画布中的任意模块即可进入 <b>L1 三层思维导图</b>，点击行为或 E2E 节点可查看文档锚点、Swift 验收步骤并一键复制最小回归命令。</div>
        </div>
        <div class="insp-card">
          <div class="insp-label">快速回归定位命令</div>
          <div class="code-cmd"><span>python3 scripts/behavior_map.py locate --git-diff dev</span><button class="copy-btn" data-copy="python3 scripts/behavior_map.py locate --git-diff dev">复制</button></div>
          <div class="code-cmd"><span>python3 scripts/behavior_map.py check --check-rendered</span><button class="copy-btn" data-copy="python3 scripts/behavior_map.py check --check-rendered">复制</button></div>
        </div>
      `;
    }
    bindCopyButtons();
    return;
  }

  const m = node.meta;
  if (m.type === "e2e") {
    const sc = m.scenario;
    els.inspector.innerHTML = `
      <h2>${esc(sc.name)}</h2>
      <div class="insp-card">
        <div class="insp-label">第 3 层 · 回归命令</div>
        <div class="code-cmd"><span>${esc(sc.command)}</span><button class="copy-btn" data-copy="${esc(sc.command)}">复制</button></div>
        <div class="node-meta">
          <span class="badge l3">模块 ${esc(m.module.module)}</span>
          ${sc.visual ? `<span class="badge vis">--visual 模型看图</span>` : `<span class="badge muted">OCR / 脚本断言</span>`}
        </div>
      </div>
      <div class="insp-card">
        <div class="insp-label">源码与视觉检查清单</div>
        <div class="mono-path">源码: ${esc(sc.source)}</div>
        ${(sc.checks || []).length ? sc.checks.map((c) => `<div class="mono-path">checks: ${esc(c)}</div>`).join("") : `<div class="mono-path">checks: 无独立检查清单</div>`}
      </div>
      ${(sc.steps || []).length ? `
        <div class="insp-card">
          <div class="insp-label">Swift 场景步骤 (${sc.steps.length})</div>
          <ol class="step-list">${sc.steps.map((st) => `<li>${esc(st)}</li>`).join("")}</ol>
        </div>` : ""}
      <div class="insp-card">
        <div class="insp-label">所属产品行为 (层 1)</div>
        <div><b>${esc(m.behavior.id)}</b> · ${esc(m.behavior.title)}</div>
      </div>
    `;
  } else if (m.type === "behavior") {
    const b = m.behavior;
    els.inspector.innerHTML = `
      <h2>${esc(b.id)} · ${esc(b.title)}</h2>
      <div class="insp-card">
        <div class="insp-label">第 1 层 · 产品行为属性</div>
        <div class="node-meta">
          <span class="badge l1">${esc(b.phase)}</span>
          <span class="badge muted">${esc(b.priority)}</span>
          <span class="badge muted">${esc(m.module.module)} / ${esc(m.domain.title)}</span>
        </div>
        <div class="mono-path">关键词: ${esc((b.keywords || []).join(" · "))}</div>
      </div>
      <div class="insp-card">
        <div class="insp-label">第 2 层 · 行为文档 (${b.docs.length})</div>
        ${b.docs.length ? b.docs.map((d) => `<div class="mono-path">[${esc(d.status)}] ${esc(d.path)}${d.section ? " #" + esc(d.section) : ""}</div>`).join("") : `<div class="mono-path">暂无现行文档（已计入文档覆盖缺口）</div>`}
      </div>
      <div class="insp-card">
        <div class="insp-label">第 3 层 · 对应 E2E 回归命令 (${b.scenarios.length})</div>
        ${b.scenarios.length ? b.scenarios.map((sc) => `<div class="code-cmd"><span>${esc(sc.command)}</span><button class="copy-btn" data-copy="${esc(sc.command)}">复制</button></div>`).join("") : `<div class="mono-path">暂无 E2E 覆盖，建议按 norma-desktop-e2e 补齐</div>`}
      </div>
    `;
  } else if (m.type === "doc") {
    const d = m.doc;
    const revCmd = `python3 scripts/behavior_map.py locate --doc ${d.path}`;
    els.inspector.innerHTML = `
      <h2>行为文档节点</h2>
      <div class="insp-card">
        <div class="insp-label">第 2 层 · 文档路径与章节</div>
        <div class="mono-path">${esc(d.path)}${d.section ? " #" + esc(d.section) : ""}</div>
        <div class="node-meta"><span class="badge ${d.status === "current" ? "l2" : "warn"}">${esc(d.status)}</span></div>
      </div>
      <div class="insp-card">
        <div class="insp-label">按此文档反查受影响 E2E</div>
        <div class="code-cmd"><span>${esc(revCmd)}</span><button class="copy-btn" data-copy="${esc(revCmd)}">复制</button></div>
      </div>
    `;
  } else {
    state.selectedNode = null;
    renderInspector();
    return;
  }
  bindCopyButtons();
}

function bindCopyButtons() {
  els.inspector.querySelectorAll(".copy-btn").forEach((btn) => {
    btn.addEventListener("click", () => copyText(btn.dataset.copy));
  });
}

function renderCanvas(autoFit) {
  let tree;
  if (state.activeView === "overview") {
    els.viewCaption.textContent = "L0 全仓占比分层总览（点击任意模块钻取三层导图）";
    tree = buildOverviewTree();
  } else {
    const mod = DATA.modules.find((m) => m.module === state.activeView) || DATA.modules[0];
    els.viewCaption.textContent = `L1 模块子图 · ${mod.module} (${mod.title} · 占全仓 ${mod.scenario_share_pct.toFixed(1)}%)`;
    tree = buildModuleTree(mod);
  }
  els.treeRoot.innerHTML = "";
  if (tree.children.length === 0) {
    els.treeRoot.innerHTML = `<div class="empty-state">当前筛选条件下无匹配节点，可切换左侧模块或清空搜索词。</div>`;
    els.linksSvg.innerHTML = "";
  } else {
    els.treeRoot.appendChild(renderNodeDom(tree));
    requestAnimationFrame(() => {
      if (autoFit) fitToView();
      else drawConnectors();
    });
  }
  renderInspector();
}

function renderAll(autoFit) {
  renderKpis();
  renderSidebar();
  renderCanvas(autoFit);
}

// Controls
document.getElementById("depthGroup").addEventListener("click", (e) => {
  const btn = e.target.closest("button[data-depth]");
  if (!btn) return;
  state.depth = Number(btn.dataset.depth);
  document.querySelectorAll("#depthGroup .chip").forEach((c) => c.classList.toggle("active", c === btn));
  renderCanvas(false);
});

document.getElementById("filterGroup").addEventListener("click", (e) => {
  const btn = e.target.closest("button[data-filter]");
  if (!btn) return;
  state.filter = btn.dataset.filter;
  document.querySelectorAll("#filterGroup .chip").forEach((c) => c.classList.toggle("active", c === btn));
  renderAll(true);
});

els.searchInput.addEventListener("input", () => {
  state.query = els.searchInput.value;
  els.searchClear.style.display = state.query ? "block" : "none";
  renderAll(false);
});
els.searchClear.addEventListener("click", () => {
  els.searchInput.value = "";
  state.query = "";
  els.searchClear.style.display = "none";
  renderAll(true);
});

els.themeToggle.addEventListener("click", () => {
  const next = document.documentElement.dataset.theme === "dark" ? "light" : "dark";
  document.documentElement.dataset.theme = next;
  els.themeToggle.textContent = next === "dark" ? "浅色" : "深色";
});

// Pan & Zoom
els.canvasWrap.addEventListener("mousedown", (e) => {
  if (e.target.closest(".node-card") || e.target.closest(".zoom-hud")) return;
  state.dragging = true;
  state.dragStartX = e.clientX;
  state.dragStartY = e.clientY;
  state.originX = state.tx;
  state.originY = state.ty;
  els.canvasWrap.classList.add("dragging");
});
window.addEventListener("mousemove", (e) => {
  if (!state.dragging) return;
  state.tx = state.originX + (e.clientX - state.dragStartX);
  state.ty = state.originY + (e.clientY - state.dragStartY);
  applyTransform();
});
window.addEventListener("mouseup", () => {
  state.dragging = false;
  els.canvasWrap.classList.remove("dragging");
});
els.canvasWrap.addEventListener("wheel", (e) => {
  e.preventDefault();
  if (e.ctrlKey || e.metaKey) {
    const factor = e.deltaY < 0 ? 1.08 : 0.92;
    state.scale = Math.max(0.35, Math.min(1.6, state.scale * factor));
  } else {
    state.tx -= e.deltaX;
    state.ty -= e.deltaY;
  }
  applyTransform();
}, { passive: false });

document.getElementById("zoomIn").addEventListener("click", () => {
  state.scale = Math.min(1.6, state.scale * 1.15);
  applyTransform();
});
document.getElementById("zoomOut").addEventListener("click", () => {
  state.scale = Math.max(0.35, state.scale / 1.15);
  applyTransform();
});
document.getElementById("zoomFit").addEventListener("click", fitToView);
window.addEventListener("resize", () => requestAnimationFrame(drawConnectors));

renderAll(true);
</script>
</body>
</html>
"""
