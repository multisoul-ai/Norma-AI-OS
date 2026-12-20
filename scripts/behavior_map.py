#!/usr/bin/env python3
"""E2E behavior mind map scanner, proportion stats, anti-drift check, and regression locator."""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path
from typing import Any

DEFAULT_SPLIT_THRESHOLD_PCT = 12.0
MIN_HEAVY_SCENARIOS = 2
VALID_PHASES = {"phase1", "phase2", "future"}
VALID_PRIORITIES = {"P0", "P1", "P2"}
VALID_DOC_STATUSES = {"current", "outdated", "missing"}


def repo_root(explicit: str | None = None) -> Path:
    if explicit:
        return Path(explicit).resolve()
    try:
        out = subprocess.check_output(
            ["git", "rev-parse", "--show-toplevel"],
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
        if out:
            return Path(out).resolve()
    except Exception:
        pass
    return Path(__file__).resolve().parents[1]


def _norm_key(text: str) -> str:
    return re.sub(r"[^a-z0-9]", "", text.lower())


def _parse_swift_types(source_text: str) -> dict[str, dict[str, Any]]:
    decl_re = re.compile(
        r"^((?:[ \t]*///.*\n)*)(?:@MainActor\s+)?(?:public\s+|internal\s+|private\s+)?(?:enum|struct)\s+(\w+)\b",
        re.M,
    )
    matches = list(decl_re.finditer(source_text))
    parsed: dict[str, dict[str, Any]] = {}
    for index, match in enumerate(matches):
        start = match.start()
        end = matches[index + 1].start() if index + 1 < len(matches) else len(source_text)
        body = source_text[start:end]
        doc = " ".join(
            line.strip().lstrip("/").strip()
            for line in match.group(1).splitlines()
            if line.strip()
        )
        type_name = match.group(2)
        consts = dict(re.findall(r'static\s+let\s+(\w+)\s*=\s*"([^"]+)"', body))
        steps = re.findall(r'session\.step\(\s*"([^"]+)"', body)
        parsed[type_name] = {"doc": doc, "consts": consts, "steps": steps}
    return parsed


def _parse_swift_array(text: str, field: str, const_map: dict[str, str]) -> list[str]:
    match = re.search(rf"{re.escape(field)}\s*:\s*\[([^\]]*)\]", text, re.S)
    if not match:
        return []
    tokens = re.findall(r'([A-Za-z_]\w*\.[A-Za-z_]\w*|"[^"]+")', match.group(1))
    resolved: list[str] = []
    for token in tokens:
        if token.startswith('"'):
            resolved.append(token.strip('"'))
        else:
            resolved.append(const_map.get(token, f"UNRESOLVED:{token}"))
    return resolved


def scan_e2e_catalog(root: Path) -> dict[str, Any]:
    """Scan test/desktop-e2e/Scenarios and checks to build the authoritative E2E registry."""
    scenarios_dir = root / "test/desktop-e2e/Scenarios"
    checks_dir = root / "test/desktop-e2e/checks"
    catalog_path = scenarios_dir / "Catalog.swift"
    if not catalog_path.exists():
        raise FileNotFoundError(f"missing Catalog.swift at {catalog_path}")

    checks_by_module: dict[str, list[dict[str, str]]] = {}
    if checks_dir.exists():
        for check_path in sorted(checks_dir.glob("*/*.checks.md")):
            mod = check_path.parent.name
            content = check_path.read_text(encoding="utf-8", errors="replace")
            title = ""
            for line in content.splitlines():
                stripped = line.strip()
                if stripped.startswith("#"):
                    title = stripped.lstrip("#").strip()
                    break
            checks_by_module.setdefault(mod, []).append(
                {
                    "path": check_path.relative_to(root).as_posix(),
                    "stem": check_path.name[: -len(".checks.md")],
                    "title": title,
                    "text": content,
                }
            )

    module_symbols = re.findall(r"(\w+Module)\.manifest", catalog_path.read_text(encoding="utf-8"))
    modules_list: list[dict[str, Any]] = []
    scenarios_map: dict[str, dict[str, Any]] = {}

    for mod_symbol in module_symbols:
        mod_files = sorted(scenarios_dir.glob(f"*/{mod_symbol}.swift"))
        if not mod_files:
            raise FileNotFoundError(f"cannot locate {mod_symbol}.swift under {scenarios_dir}")
        mod_file = mod_files[0]
        mod_name = mod_file.parent.name
        mod_text = mod_file.read_text(encoding="utf-8")

        const_map: dict[str, str] = {}
        type_info: dict[str, dict[str, Any]] = {}
        for swift_file in sorted(mod_file.parent.glob("*.swift")):
            if swift_file.name.endswith("Module.swift"):
                continue
            parsed = _parse_swift_types(swift_file.read_text(encoding="utf-8"))
            rel_source = swift_file.relative_to(root).as_posix()
            for type_name, info in parsed.items():
                for prop, val in info["consts"].items():
                    const_map[f"{type_name}.{prop}"] = val
                    type_info[val] = {
                        "type": type_name,
                        "source": rel_source,
                        "doc": info["doc"],
                        "steps": info["steps"],
                    }

        scenario_names = _parse_swift_array(mod_text, "scenarioNames", const_map)
        visual_names = set(_parse_swift_array(mod_text, "visualScenarioNames", const_map))
        mod_checks = checks_by_module.get(mod_name, [])

        mod_scenarios: list[str] = []
        for s_name in scenario_names:
            meta = type_info.get(s_name, {"type": "", "source": "", "doc": "", "steps": []})
            is_visual = s_name in visual_names
            s_norm = _norm_key(s_name)
            t_norm = _norm_key(meta["type"])
            matched_checks: list[str] = []
            for check_item in mod_checks:
                c_norm = _norm_key(check_item["stem"])
                if c_norm == s_norm or (t_norm and c_norm == t_norm) or (s_name in check_item["text"]):
                    matched_checks.append(check_item["path"])
            command = (
                f"bash scripts/desktop-e2e.sh {s_name} --visual"
                if is_visual
                else f"bash scripts/desktop-e2e.sh {s_name}"
            )
            scenarios_map[s_name] = {
                "name": s_name,
                "module": mod_name,
                "visual": is_visual,
                "command": command,
                "source": meta["source"],
                "type": meta["type"],
                "doc": meta["doc"],
                "steps": meta["steps"],
                "checks": matched_checks,
            }
            mod_scenarios.append(s_name)

        modules_list.append(
            {
                "module": mod_name,
                "manifest": mod_file.relative_to(root).as_posix(),
                "scenarios": mod_scenarios,
                "scenario_count": len(mod_scenarios),
                "visual_count": sum(1 for name in mod_scenarios if scenarios_map[name]["visual"]),
            }
        )

    return {"modules": modules_list, "scenarios": scenarios_map}


def load_behavior_maps(root: Path) -> dict[str, dict[str, Any]]:
    maps_dir = root / "docs/behavior-map/modules"
    if not maps_dir.exists():
        return {}
    maps: dict[str, dict[str, Any]] = {}
    for path in sorted(maps_dir.glob("*.json")):
        data = json.loads(path.read_text(encoding="utf-8"))
        mod_name = data.get("module") or path.stem
        maps[mod_name] = data
    return maps


def _pct(part: int, whole: int) -> float:
    return round((part / whole) * 100.0, 1) if whole > 0 else 0.0


def compute_stats(
    root: Path,
    split_threshold_pct: float = DEFAULT_SPLIT_THRESHOLD_PCT,
    catalog: dict[str, Any] | None = None,
    maps: dict[str, dict[str, Any]] | None = None,
) -> dict[str, Any]:
    catalog = catalog if catalog is not None else scan_e2e_catalog(root)
    maps = maps if maps is not None else load_behavior_maps(root)
    all_scenarios = catalog["scenarios"]
    total_scenarios = len(all_scenarios)
    visual_scenarios = sum(1 for item in all_scenarios.values() if item["visual"])

    total_behaviors = 0
    for mod_entry in catalog["modules"]:
        mod_map = maps.get(mod_entry["module"], {})
        for domain in mod_map.get("domains", []):
            total_behaviors += len(domain.get("behaviors", []))

    module_stats: list[dict[str, Any]] = []
    phase1_behaviors = 0
    doc_covered_behaviors = 0
    outdated_doc_behaviors = 0
    missing_doc_behaviors = 0
    e2e_covered_behaviors = 0
    visual_covered_behaviors = 0
    uncovered_behaviors = 0

    for mod_entry in catalog["modules"]:
        mod_name = mod_entry["module"]
        mod_map = maps.get(mod_name, {})
        mod_scenarios = mod_entry["scenarios"]
        mod_scenario_count = len(mod_scenarios)
        mod_visual_count = mod_entry["visual_count"]
        scenario_share = _pct(mod_scenario_count, total_scenarios)
        threshold = float(mod_map.get("split_threshold_pct", split_threshold_pct))
        is_heavy = scenario_share >= threshold and mod_scenario_count >= MIN_HEAVY_SCENARIOS

        mod_behaviors = 0
        mod_phase1 = 0
        mod_doc_current = 0
        mod_doc_outdated = 0
        mod_doc_missing = 0
        mod_e2e_covered = 0
        mod_visual_covered = 0
        mod_uncovered = 0
        domain_stats: list[dict[str, Any]] = []

        for domain in mod_map.get("domains", []):
            behaviors = domain.get("behaviors", [])
            d_behaviors = len(behaviors)
            d_scenarios: set[str] = set()
            d_doc_current = 0
            d_e2e_covered = 0
            d_phase1 = 0
            for behavior in behaviors:
                mod_behaviors += 1
                if behavior.get("phase") == "phase1":
                    mod_phase1 += 1
                    d_phase1 += 1
                docs = behavior.get("docs", [])
                has_current = any(doc.get("status") == "current" for doc in docs)
                has_outdated = any(doc.get("status") == "outdated" for doc in docs)
                if has_current:
                    mod_doc_current += 1
                    d_doc_current += 1
                elif has_outdated:
                    mod_doc_outdated += 1
                else:
                    mod_doc_missing += 1

                b_scenarios = [s for s in behavior.get("scenarios", []) if s in all_scenarios]
                d_scenarios.update(b_scenarios)
                if b_scenarios:
                    mod_e2e_covered += 1
                    d_e2e_covered += 1
                    if any(all_scenarios[s]["visual"] for s in b_scenarios):
                        mod_visual_covered += 1
                else:
                    mod_uncovered += 1

            domain_stats.append(
                {
                    "id": domain.get("id", ""),
                    "title": domain.get("title", ""),
                    "behavior_count": d_behaviors,
                    "phase1_count": d_phase1,
                    "scenario_count": len(d_scenarios),
                    "scenario_share_in_module_pct": _pct(len(d_scenarios), mod_scenario_count),
                    "doc_covered": d_doc_current,
                    "e2e_covered": d_e2e_covered,
                }
            )

        phase1_behaviors += mod_phase1
        doc_covered_behaviors += mod_doc_current
        outdated_doc_behaviors += mod_doc_outdated
        missing_doc_behaviors += mod_doc_missing
        e2e_covered_behaviors += mod_e2e_covered
        visual_covered_behaviors += mod_visual_covered
        uncovered_behaviors += mod_uncovered

        module_stats.append(
            {
                "module": mod_name,
                "title": mod_map.get("title", mod_name),
                "summary": mod_map.get("summary", ""),
                "code_paths": mod_map.get("code_paths", []),
                "scenario_count": mod_scenario_count,
                "visual_count": mod_visual_count,
                "scenario_share_pct": scenario_share,
                "behavior_count": mod_behaviors,
                "behavior_share_pct": _pct(mod_behaviors, total_behaviors),
                "phase1_behaviors": mod_phase1,
                "doc_covered_behaviors": mod_doc_current,
                "doc_outdated_behaviors": mod_doc_outdated,
                "doc_missing_behaviors": mod_doc_missing,
                "doc_coverage_pct": _pct(mod_doc_current, mod_behaviors),
                "e2e_covered_behaviors": mod_e2e_covered,
                "visual_covered_behaviors": mod_visual_covered,
                "uncovered_behaviors": mod_uncovered,
                "e2e_coverage_pct": _pct(mod_e2e_covered, mod_behaviors),
                "visual_scenario_pct": _pct(mod_visual_count, mod_scenario_count),
                "split_threshold_pct": threshold,
                "is_heavy": is_heavy,
                "domain_count": len(domain_stats),
                "domains": domain_stats,
            }
        )

    module_stats_sorted = sorted(
        module_stats,
        key=lambda item: (-item["scenario_count"], item["module"]),
    )
    heavy_modules = [m["module"] for m in module_stats_sorted if m["is_heavy"]]
    heavy_share = _pct(
        sum(m["scenario_count"] for m in module_stats_sorted if m["is_heavy"]),
        total_scenarios,
    )

    return {
        "split_threshold_pct": split_threshold_pct,
        "summary": {
            "total_modules": len(module_stats),
            "heavy_modules": heavy_modules,
            "heavy_scenario_share_pct": heavy_share,
            "total_scenarios": total_scenarios,
            "visual_scenarios": visual_scenarios,
            "visual_scenario_pct": _pct(visual_scenarios, total_scenarios),
            "total_behaviors": total_behaviors,
            "phase1_behaviors": phase1_behaviors,
            "phase1_share_pct": _pct(phase1_behaviors, total_behaviors),
            "doc_covered_behaviors": doc_covered_behaviors,
            "outdated_doc_behaviors": outdated_doc_behaviors,
            "missing_doc_behaviors": missing_doc_behaviors,
            "doc_coverage_pct": _pct(doc_covered_behaviors, total_behaviors),
            "e2e_covered_behaviors": e2e_covered_behaviors,
            "visual_covered_behaviors": visual_covered_behaviors,
            "uncovered_behaviors": uncovered_behaviors,
            "e2e_coverage_pct": _pct(e2e_covered_behaviors, total_behaviors),
        },
        "modules": module_stats_sorted,
    }


def validate_behavior_map(
    root: Path,
    check_rendered: bool = False,
    split_threshold_pct: float = DEFAULT_SPLIT_THRESHOLD_PCT,
) -> list[str]:
    """Validate SSOT maps against desktop-e2e catalog, docs on disk, split rules, and rendered artifacts."""
    errors: list[str] = []
    catalog = scan_e2e_catalog(root)
    maps = load_behavior_maps(root)
    catalog_modules = {m["module"] for m in catalog["modules"]}
    map_modules = set(maps.keys())

    for missing in sorted(catalog_modules - map_modules):
        errors.append(f"missing module map: docs/behavior-map/modules/{missing}.json")
    for extra in sorted(map_modules - catalog_modules):
        errors.append(f"unknown module map not registered in Catalog.swift: {extra}")

    unresolved = [name for name in catalog["scenarios"] if name.startswith("UNRESOLVED:")]
    for bad in unresolved:
        errors.append(f"unresolved Swift scenario symbol in catalog: {bad}")

    seen_behavior_ids: dict[str, str] = {}
    covered_scenarios: set[str] = set()
    all_scenarios = catalog["scenarios"]

    for mod_name, mod_map in sorted(maps.items()):
        for req in ("module", "title", "summary", "code_paths", "domains"):
            if req not in mod_map:
                errors.append(f"{mod_name}.json: missing required field `{req}`")
        if mod_map.get("module") != mod_name:
            errors.append(f"{mod_name}.json: `module` field must match filename")

        for code_path in mod_map.get("code_paths", []):
            if not (root / code_path).exists():
                errors.append(f"{mod_name}.json: dead code_path `{code_path}`")

        domains = mod_map.get("domains", [])
        if not domains:
            errors.append(f"{mod_name}.json: must declare at least 1 domain")

        for domain in domains:
            d_id = domain.get("id", "<missing-domain-id>")
            if not domain.get("title"):
                errors.append(f"{mod_name}.json/{d_id}: missing domain title")
            for behavior in domain.get("behaviors", []):
                b_id = behavior.get("id", "")
                if not b_id:
                    errors.append(f"{mod_name}.json/{d_id}: behavior missing `id`")
                    continue
                if b_id in seen_behavior_ids:
                    errors.append(f"duplicate behavior id `{b_id}` in {mod_name} and {seen_behavior_ids[b_id]}")
                seen_behavior_ids[b_id] = mod_name

                if not behavior.get("title"):
                    errors.append(f"{b_id}: missing behavior title")
                if behavior.get("phase") not in VALID_PHASES:
                    errors.append(f"{b_id}: invalid phase `{behavior.get('phase')}`")
                if behavior.get("priority") not in VALID_PRIORITIES:
                    errors.append(f"{b_id}: invalid priority `{behavior.get('priority')}`")

                for doc in behavior.get("docs", []):
                    status = doc.get("status", "current")
                    doc_path = doc.get("path", "")
                    if status not in VALID_DOC_STATUSES:
                        errors.append(f"{b_id}: invalid doc status `{status}`")
                    if doc_path and not (root / doc_path).exists():
                        errors.append(f"{b_id}: dead behavior doc link `{doc_path}`")

                for s_name in behavior.get("scenarios", []):
                    if s_name not in all_scenarios:
                        errors.append(f"{b_id}: unknown E2E scenario `{s_name}`")
                    else:
                        covered_scenarios.add(s_name)

    for orphan in sorted(set(all_scenarios.keys()) - covered_scenarios):
        mod = all_scenarios[orphan]["module"]
        errors.append(
            f"orphan E2E scenario `{orphan}` (module `{mod}`) is not mapped in docs/behavior-map/modules/{mod}.json"
        )

    stats = compute_stats(root, split_threshold_pct=split_threshold_pct, catalog=catalog, maps=maps)
    for mod_stat in stats["modules"]:
        if mod_stat["is_heavy"] and mod_stat["domain_count"] < 2:
            errors.append(
                f"heavy module `{mod_stat['module']}` ({mod_stat['scenario_share_pct']}% >= "
                f"{mod_stat['split_threshold_pct']}%) must split into at least 2 sub-domains"
            )

    if check_rendered:
        rendered = render_artifacts(root, write=False, split_threshold_pct=split_threshold_pct)
        for rel_path, expected_content in rendered.items():
            actual_path = root / rel_path
            if not actual_path.exists():
                errors.append(f"missing rendered artifact `{rel_path}`; run `python3 scripts/behavior_map.py render`")
            elif actual_path.read_text(encoding="utf-8") != expected_content:
                errors.append(f"stale rendered artifact `{rel_path}`; run `python3 scripts/behavior_map.py render`")

    return errors


def _tokenize(text: str) -> list[str]:
    lowered = text.lower()
    ascii_tokens = re.findall(r"[a-z0-9][a-z0-9_\-\./]*", lowered)
    cjk_runs = re.findall(r"[\u4e00-\u9fff]+", lowered)
    tokens: list[str] = list(ascii_tokens)
    for run in cjk_runs:
        tokens.append(run)
        if len(run) >= 2:
            for idx in range(len(run) - 1):
                tokens.append(run[idx : idx + 2])
    dedup: list[str] = []
    seen: set[str] = set()
    for tok in tokens:
        if tok and tok not in seen:
            seen.add(tok)
            dedup.append(tok)
    return dedup


def _git_changed_files(root: Path, diff_spec: str) -> list[str]:
    if diff_spec == "staged":
        cmd = ["git", "diff", "--cached", "--name-only"]
    elif diff_spec == "working":
        cmd = ["git", "status", "--porcelain"]
    else:
        cmd = ["git", "diff", "--name-only", diff_spec]
    out = subprocess.check_output(cmd, cwd=root, text=True)
    files: list[str] = []
    for raw in out.splitlines():
        line = raw.strip()
        if not line:
            continue
        if diff_spec == "working":
            line = raw[3:].strip()
            if " -> " in line:
                line = line.split(" -> ", 1)[1].strip()
        files.append(line)
    return files


def locate(
    root: Path,
    files: list[str] | None = None,
    git_diff: str | None = None,
    query: str | None = None,
    doc: str | None = None,
    module: str | None = None,
    scenario: str | None = None,
    phase: str | None = None,
    limit: int = 12,
) -> dict[str, Any]:
    """Locate impacted modules, behaviors, behavior docs, and minimal E2E regression commands."""
    catalog = scan_e2e_catalog(root)
    maps = load_behavior_maps(root)
    stats = compute_stats(root, catalog=catalog, maps=maps)
    stats_by_mod = {m["module"]: m for m in stats["modules"]}
    all_scenarios = catalog["scenarios"]

    input_files: list[str] = [f.strip().lstrip("./") for f in (files or []) if f.strip()]
    if git_diff:
        input_files.extend(_git_changed_files(root, git_diff))
    input_files = sorted(set(input_files))

    query_groups = [g.strip().lower() for g in re.split(r"\s+", (query or "").strip()) if g.strip()]
    query_tokens = _tokenize(query) if query else []
    query_lower = (query or "").strip().lower()
    doc_filter = (doc or "").strip().lstrip("./")
    scenario_filter = (scenario or "").strip().lower()

    matched_modules: dict[str, dict[str, Any]] = {}
    matched_behaviors: list[dict[str, Any]] = []

    for mod_name, mod_map in sorted(maps.items()):
        if module and mod_name != module:
            continue

        mod_stat = stats_by_mod.get(mod_name, {})
        mod_score = 0
        mod_reasons: list[str] = []
        direct_file_scenarios: set[str] = set()
        direct_doc_files: set[str] = set()

        if module and mod_name == module:
            mod_score += 20
            mod_reasons.append(f"指定模块 {mod_name}")

        for changed in input_files:
            # 1) Direct E2E scenario/checks file match
            for s_name, s_meta in all_scenarios.items():
                if s_meta["module"] != mod_name:
                    continue
                if changed == s_meta["source"] or changed in s_meta["checks"]:
                    direct_file_scenarios.add(s_name)
                    mod_score += 18
                    mod_reasons.append(f"直接改动 E2E 文件 {changed}")
            # 2) Direct behavior doc match
            if changed.startswith("docs/") or changed == "CONTEXT.md":
                direct_doc_files.add(changed)
            # 3) Code path prefix match
            best_prefix = ""
            for prefix in mod_map.get("code_paths", []):
                norm_prefix = prefix.lstrip("./")
                if changed == norm_prefix.rstrip("/") or changed.startswith(norm_prefix):
                    if len(norm_prefix) > len(best_prefix):
                        best_prefix = norm_prefix
            if best_prefix:
                mod_score += 12 + min(len(best_prefix) // 10, 6)
                mod_reasons.append(f"路径命中 {best_prefix}")

        for domain in mod_map.get("domains", []):
            for behavior in domain.get("behaviors", []):
                if phase and behavior.get("phase") != phase:
                    continue

                b_score = 0
                b_reasons: list[str] = []
                b_scenarios = [s for s in behavior.get("scenarios", []) if s in all_scenarios]
                b_docs = behavior.get("docs", [])
                matched_all_groups = True

                # Direct scenario match from changed files
                hit_file_scenarios = [s for s in b_scenarios if s in direct_file_scenarios]
                if hit_file_scenarios:
                    b_score += 30
                    b_reasons.append(f"改动对应 E2E 文件: {', '.join(hit_file_scenarios)}")

                # Direct doc match from --doc or changed docs
                doc_targets = [doc_filter] if doc_filter else []
                doc_targets.extend(sorted(direct_doc_files))
                for target_doc in doc_targets:
                    if not target_doc:
                        continue
                    for d_item in b_docs:
                        d_path = d_item.get("path", "")
                        if d_path == target_doc or target_doc in d_path:
                            b_score += 28
                            b_reasons.append(f"关联行为文档 {d_path}")

                # Explicit --scenario filter
                if scenario_filter:
                    for s_name in b_scenarios:
                        if s_name.lower() == scenario_filter:
                            b_score += 40
                            b_reasons.append(f"精确匹配场景 {s_name}")
                        elif scenario_filter in s_name.lower():
                            b_score += 20
                            b_reasons.append(f"模糊匹配场景 {s_name}")

                # Query text matching across all 3 layers
                if query_tokens:
                    hay_title = f"{behavior.get('title', '')} {domain.get('title', '')} {mod_map.get('title', '')}".lower()
                    hay_kw = " ".join(behavior.get("keywords", [])).lower()
                    hay_docs = " ".join(f"{d.get('path', '')} {d.get('section', '')}" for d in b_docs).lower()
                    hay_e2e = " ".join(
                        f"{s} {all_scenarios[s]['doc']} {' '.join(all_scenarios[s]['steps'])}"
                        for s in b_scenarios
                    ).lower()
                    hay_all = f"{hay_title} {hay_kw} {hay_docs} {hay_e2e}"
                    matched_all_groups = all(group in hay_all for group in query_groups)
                    q_hits: list[str] = []
                    if query_lower and (query_lower in hay_title or query_lower in hay_kw):
                        b_score += 22
                        q_hits.append(query_lower)
                    if matched_all_groups and len(query_groups) > 1:
                        b_score += 18
                    for tok in query_tokens:
                        if tok in hay_kw:
                            b_score += 8
                            q_hits.append(tok)
                        elif tok in hay_title:
                            b_score += 6
                            q_hits.append(tok)
                        elif tok in hay_e2e:
                            b_score += 4
                            q_hits.append(tok)
                        elif tok in hay_docs:
                            b_score += 3
                            q_hits.append(tok)
                    if q_hits:
                        b_reasons.append(f"语义命中: {', '.join(q_hits[:5])}")

                # Code path / module selection fallback when no narrower query/doc/scenario filter is given
                narrowing = bool(query_tokens or doc_filter or scenario_filter)
                if not narrowing and mod_score > 0 and b_score == 0:
                    b_score = mod_score
                    b_reasons.append(f"属于命中模块 {mod_name}")
                    # Boost behaviors whose keywords/scenarios match changed filename stems
                    stem_hay = " ".join(
                        [
                            domain.get("id", ""),
                            behavior.get("title", ""),
                            " ".join(behavior.get("keywords", [])),
                            " ".join(b_scenarios),
                        ]
                    ).lower()
                    generic_stems = {"mod", "lib", "main", "index", "tests", "test", "state", "types", "view"}
                    matched_stems: list[str] = []
                    for changed in input_files:
                        stem = Path(changed).stem.lower()
                        for part in re.split(r"[_\-.]+", stem):
                            if len(part) >= 3 and part not in generic_stems and part in stem_hay:
                                matched_stems.append(part)
                    if matched_stems:
                        uniq_stems = list(dict.fromkeys(matched_stems))
                        b_score += 6
                        b_reasons.append(f"文件名词干命中: {', '.join(uniq_stems[:3])}")
                elif narrowing and mod_score > 0 and b_score > 0:
                    b_score += 6

                if b_score > 0:
                    enriched_scenarios = [
                        {
                            "name": s_name,
                            "module": all_scenarios[s_name]["module"],
                            "visual": all_scenarios[s_name]["visual"],
                            "command": all_scenarios[s_name]["command"],
                            "source": all_scenarios[s_name]["source"],
                            "checks": all_scenarios[s_name]["checks"],
                        }
                        for s_name in b_scenarios
                    ]
                    matched_behaviors.append(
                        {
                            "id": behavior["id"],
                            "module": mod_name,
                            "module_title": mod_map.get("title", mod_name),
                            "domain_id": domain.get("id", ""),
                            "domain_title": domain.get("title", ""),
                            "title": behavior.get("title", ""),
                            "phase": behavior.get("phase", ""),
                            "priority": behavior.get("priority", ""),
                            "score": b_score,
                            "_all_groups": matched_all_groups,
                            "reasons": list(dict.fromkeys(b_reasons)),
                            "docs": b_docs,
                            "scenarios": enriched_scenarios,
                        }
                    )
                    entry = matched_modules.setdefault(
                        mod_name,
                        {
                            "module": mod_name,
                            "title": mod_map.get("title", mod_name),
                            "score": mod_score,
                            "scenario_share_pct": mod_stat.get("scenario_share_pct", 0.0),
                            "is_heavy": mod_stat.get("is_heavy", False),
                            "reasons": list(dict.fromkeys(mod_reasons)),
                        },
                    )
                    entry["score"] = max(entry["score"], b_score)

    if len(query_groups) > 1 and any(b["_all_groups"] for b in matched_behaviors):
        matched_behaviors = [b for b in matched_behaviors if b["_all_groups"]]
    for b in matched_behaviors:
        b.pop("_all_groups", None)
    kept_modules = {b["module"] for b in matched_behaviors}
    matched_modules = {k: v for k, v in matched_modules.items() if k in kept_modules}

    matched_behaviors.sort(key=lambda item: (-item["score"], item["priority"], item["id"]))
    top_behaviors = matched_behaviors[:limit] if limit > 0 else matched_behaviors
    ranked_modules = sorted(matched_modules.values(), key=lambda item: (-item["score"], item["module"]))

    rec_scenarios_map: dict[str, dict[str, Any]] = {}
    rec_docs_map: dict[str, dict[str, Any]] = {}
    uncovered: list[dict[str, Any]] = []

    for b in top_behaviors:
        if not b["scenarios"]:
            uncovered.append(
                {
                    "id": b["id"],
                    "module": b["module"],
                    "title": b["title"],
                    "phase": b["phase"],
                    "priority": b["priority"],
                }
            )
        for s in b["scenarios"]:
            item = rec_scenarios_map.setdefault(
                s["name"],
                {
                    "name": s["name"],
                    "module": s["module"],
                    "visual": s["visual"],
                    "command": s["command"],
                    "source": s["source"],
                    "checks": s["checks"],
                    "behaviors": [],
                },
            )
            if b["id"] not in item["behaviors"]:
                item["behaviors"].append(b["id"])
        for d in b["docs"]:
            d_key = f"{d.get('path', '')}#{d.get('section', '')}"
            d_item = rec_docs_map.setdefault(
                d_key,
                {
                    "path": d.get("path", ""),
                    "section": d.get("section", ""),
                    "status": d.get("status", "current"),
                    "behaviors": [],
                },
            )
            if b["id"] not in d_item["behaviors"]:
                d_item["behaviors"].append(b["id"])

    return {
        "inputs": {
            "files": input_files,
            "query": query or "",
            "doc": doc_filter,
            "module": module or "",
            "scenario": scenario_filter,
            "phase": phase or "",
        },
        "matched_modules": ranked_modules,
        "matched_behaviors": top_behaviors,
        "recommended_scenarios": list(rec_scenarios_map.values()),
        "recommended_docs": list(rec_docs_map.values()),
        "uncovered_behaviors": uncovered,
    }


def render_artifacts(
    root: Path,
    write: bool = True,
    split_threshold_pct: float = DEFAULT_SPLIT_THRESHOLD_PCT,
) -> dict[str, str]:
    import behavior_map_render  # local sibling module

    catalog = scan_e2e_catalog(root)
    maps = load_behavior_maps(root)
    stats = compute_stats(root, split_threshold_pct=split_threshold_pct, catalog=catalog, maps=maps)

    readme_content = behavior_map_render.render_readme(stats, maps, catalog)
    html_content = behavior_map_render.render_mindmap_html(stats, maps, catalog)
    outputs = {
        "docs/behavior-map/README.md": readme_content,
        "docs/behavior-map/mindmap.html": html_content,
    }
    if write:
        for rel_path, content in outputs.items():
            target = root / rel_path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(content, encoding="utf-8")
    return outputs


def _format_locate_markdown(result: dict[str, Any]) -> str:
    lines: list[str] = ["# 回归定位结果", ""]
    if not result["matched_behaviors"]:
        lines.append("未命中任何行为或 E2E 用例；请尝试缩小关键词、指定 `--module` 或检查 `docs/behavior-map/modules/`。")
        return "\n".join(lines)

    mods = ", ".join(
        f"`{m['module']}` ({m['title']}, 占比 {m['scenario_share_pct']}%)"
        for m in result["matched_modules"]
    )
    lines.append(f"- **命中模块**：{mods}")
    lines.append(
        f"- **命中行为**：{len(result['matched_behaviors'])} 条 | "
        f"**最小 E2E 场景**：{len(result['recommended_scenarios'])} 条 | "
        f"**行为文档**：{len(result['recommended_docs'])} 份 | "
        f"**无 E2E 缺口**：{len(result['uncovered_behaviors'])} 条"
    )
    lines.append("")

    if result["recommended_scenarios"]:
        lines.append("## 建议执行的最小 E2E 回归命令")
        for s in result["recommended_scenarios"]:
            checks_note = f" | checks: `{', '.join(s['checks'])}`" if s["checks"] else ""
            lines.append(f"- `{s['command']}`（覆盖 {', '.join(s['behaviors'])}{checks_note}）")
        lines.append("")

    if result["recommended_docs"]:
        lines.append("## 需核对的行为文档")
        for d in result["recommended_docs"]:
            sec = f" #{d['section']}" if d["section"] else ""
            lines.append(f"- `{d['path']}`{sec} [{d['status']}]（对应 {', '.join(d['behaviors'])}）")
        lines.append("")

    lines.append("## 命中的产品行为明细")
    for b in result["matched_behaviors"]:
        e2e_names = ", ".join(s["name"] for s in b["scenarios"]) if b["scenarios"] else "无 E2E 覆盖"
        lines.append(
            f"- **{b['id']}** [{b['phase']}/{b['priority']}] {b['module']} / {b['domain_title']} — "
            f"{b['title']}（E2E: {e2e_names}；依据: {'; '.join(b['reasons'])}）"
        )

    if result["uncovered_behaviors"]:
        lines.append("")
        lines.append("## 风险提醒：以下命中行为尚无 E2E 覆盖")
        for u in result["uncovered_behaviors"]:
            lines.append(f"- **{u['id']}** [{u['phase']}/{u['priority']}] `{u['module']}`: {u['title']}")

    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Norma OS 三层行为与 E2E 思维导图工具")
    parser.add_argument("--root", help="仓库根目录（默认自动探测 git root）")
    sub = parser.add_subparsers(dest="cmd", required=True)

    sub.add_parser("scan", help="扫描 test/desktop-e2e 输出全量场景 JSON")

    p_stats = sub.add_parser("stats", help="按模块占比与三层覆盖漏斗输出统计")
    p_stats.add_argument("--json", action="store_true", help="输出 JSON 格式")

    p_check = sub.add_parser("check", help="防漂移校验：孤儿 E2E、死链文档、重模块拆分与渲染同步")
    p_check.add_argument("--check-rendered", action="store_true", help="同时校验 README.md 与 mindmap.html 未过期")

    p_loc = sub.add_parser("locate", help="按改动文件、关键词、行为文档或模块快速定位最小回归 E2E")
    p_loc.add_argument("--files", nargs="*", default=[], help="改动文件路径列表")
    p_loc.add_argument("--git-diff", help="读取 git 差异文件（如 dev、HEAD、staged、working）")
    p_loc.add_argument("--query", help="自然语言或关键词查询")
    p_loc.add_argument("--doc", help="按行为文档路径反查关联行为与 E2E")
    p_loc.add_argument("--module", help="限定单个模块名")
    p_loc.add_argument("--scenario", help="按 E2E 场景名反查产品行为与行为文档")
    p_loc.add_argument("--phase", choices=sorted(VALID_PHASES), help="按阶段筛选（如 phase1）")
    p_loc.add_argument("--limit", type=int, default=12, help="最多返回行为条数（0 表示不限）")
    p_loc.add_argument("--json", action="store_true", help="输出 JSON 格式")

    sub.add_parser("render", help="重新生成 docs/behavior-map/README.md 与 mindmap.html")

    args = parser.parse_args(argv)
    root = repo_root(args.root)

    if args.cmd == "scan":
        print(json.dumps(scan_e2e_catalog(root), ensure_ascii=False, indent=2))
        return 0

    if args.cmd == "stats":
        stats = compute_stats(root)
        if args.json:
            print(json.dumps(stats, ensure_ascii=False, indent=2))
        else:
            s = stats["summary"]
            print(
                f"模块: {s['total_modules']}（重模块 ≥{stats['split_threshold_pct']}%: {', '.join(s['heavy_modules']) or '无'}，合计占比 {s['heavy_scenario_share_pct']}%）"
            )
            print(
                f"三层漏斗: 行为 {s['total_behaviors']}（一期 {s['phase1_behaviors']}/{s['phase1_share_pct']}%）"
                f" -> 文档覆盖 {s['doc_covered_behaviors']}（{s['doc_coverage_pct']}%）"
                f" -> E2E覆盖 {s['e2e_covered_behaviors']}（{s['e2e_coverage_pct']}%）"
                f" | 总E2E {s['total_scenarios']}（--visual {s['visual_scenarios']}/{s['visual_scenario_pct']}%）"
            )
            for m in stats["modules"]:
                tier = "重模块·已拆子域" if m["is_heavy"] else "常规模块"
                print(
                    f"  - {m['module']:10s} {m['scenario_count']:2d} 条 ({m['scenario_share_pct']:4.1f}%) | "
                    f"{tier}({m['domain_count']}子域) | 行为 {m['behavior_count']:2d} | "
                    f"文档 {m['doc_coverage_pct']:5.1f}% | E2E {m['e2e_coverage_pct']:5.1f}%"
                )
        return 0

    if args.cmd == "check":
        errors = validate_behavior_map(root, check_rendered=args.check_rendered)
        if errors:
            for err in errors:
                print(f"ERROR: {err}", file=sys.stderr)
            return 1
        stats = compute_stats(root)
        s = stats["summary"]
        print(
            f"OK: {s['total_modules']} modules, {s['total_behaviors']} behaviors, "
            f"{s['total_scenarios']} E2E scenarios verified (0 orphans, 0 dead links)."
        )
        return 0

    if args.cmd == "locate":
        result = locate(
            root,
            files=args.files,
            git_diff=args.git_diff,
            query=args.query,
            doc=args.doc,
            module=args.module,
            scenario=args.scenario,
            phase=args.phase,
            limit=args.limit,
        )
        if args.json:
            print(json.dumps(result, ensure_ascii=False, indent=2))
        else:
            print(_format_locate_markdown(result))
        return 0

    if args.cmd == "render":
        outputs = render_artifacts(root, write=True)
        for path in outputs:
            print(f"Generated {path}")
        return 0

    return 1


if __name__ == "__main__":
    raise SystemExit(main())
