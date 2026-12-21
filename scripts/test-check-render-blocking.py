"""Regression tests for the GPUI render guard. Run from any worktree."""
import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("check-render-blocking.py").resolve()
SPEC = importlib.util.spec_from_file_location("render_blocking", SCRIPT)
guard = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(guard)


class RenderGuardTests(unittest.TestCase):
    def test_trace_drawer_requires_lazy_rows(self):
        """执行流在历史表中保留 200 条，渲染只能借用可见行，复制与遍历整批都要失败。"""
        for expr in ("map_worker_traces.clone()", "map_worker_traces.get(id).cloned()",
                     "map_worker_traces.get(id).unwrap().iter().rev().take(40)"):
            with self.subTest(expr=expr):
                code = f"fn render_trace() {{ self.ws.{expr}; }}"
                self.assertTrue(guard.check({"a.rs": code}), "渲染不得批量复制或遍历执行流")
        eager = """fn render_trace() {
            let rows = self.ws.map_worker_traces.get(id).map(Vec::as_slice).unwrap_or_default();
            for row in rows.iter().rev().take(40) { draw(row); }
        }"""
        self.assertTrue(guard.check({"a.rs": eager}), "借用切片也不能逐条预建行")
        code = "fn render_trace() { self.ws.map_worker_traces.get(id)?.get(ix); }"
        self.assertFalse(guard.check({"a.rs": code}), "按可见索引借用允许通过")

    def test_cross_file_probe(self):
        """模拟状态栏与选择器共用两层助手，检查两条调用链均能定位到探测行。"""
        errors = guard.check({
            "bar.rs": "fn render_bar(&self) { self.available(); }",
            "picker.rs": "fn render_picker(&self) { self.available(); }",
            "host.rs": """fn available(&self) { self.scan(); }
                          fn scan(&self) {
                              brain::backend::detect(dir, paths);
                          }""",
        })
        self.assertEqual(len(errors), 2, "共享助手不能掩盖第二个渲染入口")
        for root in ("render_bar", "render_picker"):
            self.assertTrue(any(root in err and "host.rs:3" in err and "available" in err
                                and "scan" in err for err in errors), "须列出入口、助手及阻塞行")

    def test_foreground(self):
        """在布局与前台任务中插入进程、睡眠及导入的探测函数，逐个确认被拒绝。"""
        for call in ("std::process::Command::new(tool).output()", "thread::sleep(delay)",
                     "cx.spawn(async move |_, _| { probe(dir, paths) })",
                     "cx.listener(|this, _, _, cx| this.refresh(cx))"):
            with self.subTest(call=call):
                code = f"""use brain::backend::detect as probe;
                        fn prepaint() {{ {call}; }}
                        fn refresh() {{ Command::new(tool).status(); }}"""
                self.assertTrue(guard.check({"a.rs": code}), "GPUI 前台任务也会卡住界面")

    def test_async_timer_and_qualified_calls(self):
        """异步定时器与其他模块的同名函数不应被判定为线程休眠或 ACP 探测。"""
        code = """
            use tokio::time::sleep;
            use brain::backend::detect;
            fn render() {
                cx.spawn(async move |_, _| { sleep(delay).await; });
                text::detect(language);
            }
        """
        self.assertEqual(guard.check({"a.rs": code}), [], "应区分同名函数的来源")

    def test_renamed_imports(self):
        """改名导入进程类型、探测模块或休眠函数时，仍需拒绝跨行调用。"""
        for path, call in (("std::process::Command", "alias::new(tool)"),
                           ("brain::backend", "alias::detect(dir, paths)"),
                           ("std::thread::sleep", "alias(delay)")):
            code = f"use {path} as alias; fn paint() {{ {call}; }}"
            self.assertTrue(guard.check({"a.rs": code}), f"改名不能绕过 {path} 检查")

    def test_background_and_literals(self):
        """构造后台探测、同名无关函数和注释示例，检查缓存读取及后台任务不误报。"""
        sources = {
            "view.rs": '''fn render() {
                // Command::new(tool)
                /* thread::sleep(delay) */
                let sample = r#"brain::backend::detect(dir, paths)"#;
                cx.background_executor().spawn(async move { slow() });
                cx.background_spawn(async { slow() });
                std::thread::spawn(move || slow());
                std::thread::Builder::new().name(name()).spawn(move || slow());
                self.cached()
            }
            fn cached() { self.cached() }
            fn slow() { Command::new(tool).output(); }''',
            "unrelated.rs": "fn cached() { thread::sleep(delay) }",
        }
        self.assertEqual(guard.check(sources), [], "不能把后台执行、文字或同名函数算成前台阻塞")

    def test_spawn_argument_evaluated_before_dispatch(self):
        """只有传给后台的闭包或异步块能豁免，构建 future 之前的同步探测仍在前台。"""
        code = "fn render() { cx.background_executor().spawn(make(backend::detect(d, p))) }"
        self.assertTrue(guard.check({"view.rs": code}), "spawn 的普通参数由调用者求值")

    def test_staged_graph(self):
        """临时仓库仅暂存危险助手，再修好工作树。索引检查必须失败，工作树检查必须通过。"""
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        with tempfile.TemporaryDirectory() as tmp:
            def run(*args):
                return subprocess.run(args, cwd=tmp, env=env, capture_output=True, text=True)
            src = Path(tmp) / "crates/app/src"
            src.mkdir(parents=True)
            (src / "view.rs").write_text("fn render() { cache() }")
            helper = src / "host.rs"
            helper.write_text("fn cache() { Command::new(tool).output() }")
            run("git", "init", "-q").check_returncode()
            run("git", "add", ".").check_returncode()
            helper.write_text("fn cache() { state.current() }")
            staged = run("python3", str(SCRIPT), "--staged")
            self.assertEqual(staged.returncode, 1, "未暂存的修复不能掩盖索引中的违规")
            self.assertIn("host.rs:1", staged.stderr, "需定位到暂存的助手")
            run("python3", str(SCRIPT)).check_returncode()


if __name__ == "__main__":
    unittest.main()
