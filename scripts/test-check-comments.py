#!/usr/bin/env python3
"""Exercise the comment checker against isolated Git snapshots."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("check-comments.py").resolve()
ENV = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}


class CommentTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.source = self.root / "crates/demo/src/lib.rs"
        self.source.parent.mkdir(parents=True)
        self.git("init", "-q")

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.root, env=ENV, check=True)

    def baseline(self, source):
        self.source.write_text(source)
        self.git("add", ".")
        self.git("-c", "user.email=test@example.invalid", "-c", "user.name=Fixture",
                 "commit", "-qm", "fixture")

    def check(self, *args):
        result = subprocess.run([sys.executable, SCRIPT, *args], cwd=self.source.parent,
                                env=ENV, text=True, capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr or result.stdout)
        return result.stdout

    def test_suggestions_preserve_content(self):
        """把带推导的模板、空预期和署名交给全量检查，应逐行提示且原文不变。"""
        source = """/// 数据构造（含关键数值的推导过程）：24 kHz × 20 ms = 480 帧。
/// 执行过程（逐步说明系统如何处理）：送入静音。
/// 预期结果：见断言。
fn check() {
    // ponytail: 等待回收，避免僵尸进程。
}
"""
        self.source.write_text(source)
        result = self.check("--all")
        for line, hint in [(1, "保留"), (2, "保留"), (3, "预期"), (5, "署名")]:
            self.assertRegex(result, rf"crates/demo/src/lib\.rs:{line}:.*{hint}",
                             "提示应定位到具体行并说明需要精简的部分")
        self.assertEqual(self.source.read_text(), source, "检查不能重写文件")

    def test_repeated_prose(self):
        """连续写两次相同说明并重复两条工具指令，从子目录扫描应只提示第二句说明。"""
        self.source.write_text("""// 释放锁后再通知。
// 释放锁后再通知。
// SAFETY: 仍持有锁。
// SAFETY: 仍持有锁。
// rustfmt::skip
// rustfmt::skip
""")
        result = self.check("--all")
        self.assertRegex(result, r"lib\.rs:2:.*重复", "应定位相邻的重复说明")
        self.assertEqual(len(result.splitlines()), 1, "安全说明和工具指令不能误报为重复说明")

    def test_protected_text(self):
        """检查嵌套注释、跨行字面量和完整测试说明，示例、约束与数值推导应全部保留。"""
        self.source.write_text(r'''//! # Safety
//! 调用者必须持有锁。
//! ```text
//! 预期结果：见断言。
//! ```
/* 外层 /* 内层 */
// ponytail: 样本
*/
const A: &str = r##"
"#
 // ponytail: 样本
// 释放锁后再通知。
// 释放锁后再通知。
"##;
const B: &[u8] = br#"
/// 预期结果：见断言。
"#;
const C: &CStr = cr##"
"#
 // ponytail: 样本
"##;
const D: &str = "\
// ponytail: 样本
";
/// 场景：单声道脉冲不会截断。
/// 数据构造：24 kHz × 20 ms = 480 帧。
///
/// 执行过程：分两次写入后读取。
/// 预期结果：见各断言，尾帧必须完整。
#[test]
fn read() {
    // SAFETY: 缓冲区在回调结束前有效。
    // TODO: 等上游修复零长度读取后移除兼容分支。
}
''')
        self.assertEqual(self.check("--all"), "", "不得误报字面量和有实际内容的说明")

    def test_only_new_lines_and_index_isolation(self):
        """同文件保留旧模板，暂存新占位语后在工作区修复，应只提示索引中的新增行。"""
        original = "/// 预期结果：见断言。\nfn old() {}\n"
        self.baseline(original)
        self.source.write_text(original + "/// 预期结果：见各断言。\nfn new() {}\n")
        self.git("add", ".")
        self.source.write_text(original + "/// 预期结果：只回收一次。\nfn new() {}\n")
        staged = self.check("--staged")
        self.assertIn("lib.rs:3:", staged, "工作区修复不能隐藏已暂存问题")
        self.assertNotIn("lib.rs:1:", staged, "旧行不应重复提示")
        self.assertEqual(self.check(), "", "工作区只检查相对 HEAD 新增的行")
        extra = self.source.with_name("new file.rs")
        extra.write_text("// ponytail: retain the lock\n")
        self.assertIn("new file.rs:1:", self.check(), "默认需覆盖未跟踪源码")

    def test_rename_keeps_old_findings_out(self):
        """把含旧署名的文件改名后暂存，增量检查应忽略未改动的说明。"""
        self.baseline("// ponytail: 此锁覆盖整个事务。\nfn run() {}\n")
        self.git("mv", str(self.source), str(self.source.with_name("moved.rs")))
        self.assertEqual(self.check("--staged"), "", "改名不能把既有说明当作新增")

    def test_excluded_sources(self):
        """在第三方、夹具和 Markdown 写入同一标记，全量检查应跳过这些文件。"""
        for path in ("vendor/src/demo.rs", "crates/demo/fixtures/doc.rs", "crates/demo/README.md"):
            target = self.root / path
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text("// ponytail: 样本\n")
        self.assertEqual(self.check("--all"), "", "检查范围应限于自研 Rust 源码")


if __name__ == "__main__":
    unittest.main()
