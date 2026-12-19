#!/usr/bin/env python3
"""提示 Rust 行注释中的模板、署名和重复句。默认检查相对 HEAD 的新增行和未跟踪文件。"""

import argparse
import os
import re
import subprocess
from pathlib import Path

from rust_tokens import rust_tokens

RULES = [
    (r"(?:数据构造[（(]含关键数值(?:的推导过程|推导)[）)]|执行过程[（(]逐步说明系统如何处理[）)])\s*[:：]",
     "去掉括号里的写作提示，保留具体步骤、数据和推导。"),
    (r"预期结果\s*[:：]\s*见各?断言[。.]?[ \t\r]*$", "请写明预期行为，已说明时可省去这句占位语。"),
    (r"ponytail\s*[:：]", "只去掉署名前缀，保留设计理由与约束。"),
]
REPEATED = re.compile(
    r"^[ \t]*(//[ \t]+[a-zA-Z\u4e00-\u9fff][^:\n：]*[。.!?！？])[ \t]*\r?\n[ \t]*(\1)[ \t]*\r?$", re.M
)


def findings(source):
    duplicates = {m.start(2) for m in REPEATED.finditer(source)}
    if not duplicates and not any(re.search(pattern, source, re.I | re.M) for pattern, _ in RULES):
        return
    fence = None
    for offset, token in rust_tokens(source):
        doc = token.startswith(("///", "//!"))
        if not doc:
            fence = None
        if not token.startswith("//"):
            continue
        text = re.sub(r"^//[/!]?\s*", "", token).rstrip()
        if doc and text.startswith(("```", "~~~")):
            if fence is None or fence == text[:3]:
                fence = None if fence else text[:3]
            continue
        if fence:
            continue
        if offset in duplicates:
            yield source.count("\n", 0, offset) + 1, "相邻说明重复，请检查是否只需保留一份。"
        for pattern, hint in RULES:
            if re.match(pattern, text, re.I):
                yield source.count("\n", 0, offset) + 1, hint


def git(*args):
    return subprocess.check_output(["git", *args]).decode()


def sources(args, diff):
    if args.all:
        for path in git("ls-files", "-z", "--", "crates/*.rs").split("\0")[:-1]:
            yield path, None
    else:
        changes = git("diff", *diff, "--name-status", "-z", "--diff-filter=AMR", "--", "crates/*.rs")
        fields = iter(changes.split("\0")[:-1])
        for status in fields:
            old = next(fields)
            path = next(fields) if status.startswith("R") else old
            yield path, old
    if not args.staged:
        others = git("ls-files", "--others", "--exclude-standard", "-z", "--", "crates/*.rs")
        for path in others.split("\0")[:-1]:
            yield path, None


def added_lines(diff, old, path):
    # Git needs both paths to recognize a rename instead of a whole-file addition.
    patch = git("--literal-pathspecs", "diff", *diff, "--no-color", "--no-ext-diff",
                "--no-textconv", "-U0", "--", old, path)
    for start, count in re.findall(r"^@@ -[0-9,]+ \+(\d+)(?:,(\d+))? @@", patch, re.M):
        yield from range(int(start), int(start) + int(count or 1))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--staged", action="store_true", help="只检查暂存区的新增行")
    mode.add_argument("--all", action="store_true", help="检查整个工作区，包括已有注释")
    args = parser.parse_args()
    os.chdir(git("rev-parse", "--show-toplevel").rstrip("\n"))
    diff = ["--find-renames", "--cached" if args.staged else "HEAD"]
    for path, old in sources(args, diff):
        file = Path(path)
        if {"fixtures", "__fixtures__", "vendor", "generated"}.intersection(file.parts):
            continue
        if args.staged:
            source = git("show", ":" + path)
        elif file.is_file() and not file.is_symlink():
            source = file.read_text(encoding="utf-8")
        else:
            continue
        issues = list(findings(source))
        if issues and old is not None:
            added = set(added_lines(diff, old, path))
            issues = [(line, hint) for line, hint in issues if line in added]
        for line, hint in issues:
            print(f"{path}:{line}: {hint}")


if __name__ == "__main__":
    main()
