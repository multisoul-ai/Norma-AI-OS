#!/usr/bin/env python3
"""通过 CLI 和真实小型 Cargo 项目验证任务缓存隔离与回收。"""
import fcntl
import json
import os
from pathlib import Path
import signal
import shutil
import subprocess
import sys
import tempfile
import time
import unittest


SCRIPT = Path(__file__).with_name("task-build-cache.py")


class TaskBuildCacheTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="norma-task-cache-test-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.workspace = self.root / "workspace with spaces"
        self.workspace.mkdir()
        (self.workspace / "src").mkdir()
        (self.workspace / "Cargo.toml").write_text(
            '[package]\nname = "cache-fixture"\nversion = "0.1.0"\nedition = "2021"\n')
        (self.workspace / "src/main.rs").write_text('fn main() { println!("fixture"); }\n')
        self.environment = dict(os.environ, NORMA_TASK_CACHE_ROOT=str(self.root / "cache"))
        self.protected = self.workspace / "target/desktop-workspace-e2e/NormaE2E.app/sentinel"
        self.protected.parent.mkdir(parents=True)
        self.protected.write_bytes(b"e2e-permission-bundle")
        self.sentinels = [self.protected]
        for relative in ("target/debug/norma-os", "target/desktop-e2e-spm/sentinel",
                "artifacts/desktop-workspace-e2e/owned.json", "artifacts/desktop-workspace-e2e/report.json"):
            path = self.workspace / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"protected-e2e-evidence")
            self.sentinels.append(path)

    def invoke(self, *arguments):
        return subprocess.run([sys.executable, str(SCRIPT), "--workspace", str(self.workspace),
            *arguments], env=self.environment, capture_output=True, text=True, timeout=30)

    def build_task(self):
        result = self.invoke("run", "demo", "--", "build", "--offline")
        self.assertEqual(result.returncode, 0, f"夹具构建必须成功：{result.stderr}")
        targets = list((self.root / "cache").glob("*/demo/target"))
        self.assertEqual(len(targets), 1, "任务必须登记唯一的专属 target")
        return targets[0]

    # 场景：临时任务构建不能覆盖桌面 E2E 的固定 target。
    # 构造含空格路径的小型 Cargo 项目和 E2E bundle 哨兵，经公开 CLI 真实构建；
    # 预期外置目录生成可运行程序，仓库 target 的授权 bundle 保持原样。
    def test_run_builds_in_owned_external_target_and_preserves_e2e(self):
        result = self.invoke("run", "demo", "--", "build", "--offline")
        self.assertEqual(result.returncode, 0, f"任务构建必须成功：{result.stderr}")
        binaries = list((self.root / "cache").glob("*/demo/target/debug/cache-fixture"))
        self.assertEqual(len(binaries), 1, "应只有该任务的外置二进制")
        output = subprocess.check_output([str(binaries[0])], text=True)
        self.assertEqual(output.strip(), "fixture", "必须运行任务本次编译的程序")
        self.assertFalse((self.workspace / "target/debug/cache-fixture").exists(), "不得写入 E2E 的默认构建目录")
        self.assertEqual(self.protected.read_bytes(), b"e2e-permission-bundle", "E2E bundle 必须保留")

    # 场景：构建完成后还需要验收，因此 finish 默认只能预览。
    # 真实构建后快照 Cargo 元数据与缓存，先预览再显式 apply；预期只有 apply 回收外置 target，
    # 任务登记和锁仍在，E2E 程序、SwiftPM 缓存、授权 bundle 与证据逐字节不变。
    def test_finish_previews_then_cleans_only_owned_target(self):
        target = self.build_task()
        record = target.parent / "task.json"
        original_record = record.read_bytes()
        evidence = {path: path.read_bytes() for path in self.sentinels}
        preview = self.invoke("finish", "demo")
        self.assertEqual(preview.returncode, 0, f"预览必须成功：{preview.stderr}")
        self.assertTrue((target / "debug/cache-fixture").exists(), "默认预览必须保留待验收程序")
        self.assertEqual(record.read_bytes(), original_record, "预览不能改变任务登记状态")
        applied = self.invoke("finish", "demo", "--apply")
        self.assertEqual(applied.returncode, 0, f"显式回收必须成功：{applied.stderr}")
        self.assertFalse(target.exists(), "应由 cargo clean 回收该任务的 target")
        self.assertTrue(record.exists(), "任务归属记录必须留在清理范围外")
        self.assertTrue((target.parent / "task.lock").exists(), "锁文件不能删除重建导致 inode 竞态")
        for path, content in evidence.items():
            self.assertEqual(path.read_bytes(), content, f"E2E 文件必须保持不变：{path}")

    # 场景：调用者参数可能把输出重定向到默认 target，破坏隔离。
    # 构造 target/build-dir、manifest 和 config 的两种参数形式，逐个调用公开 CLI；
    # 预期在启动 Cargo 前拒绝，E2E 哨兵不变，不产生可被误回收的任务缓存。
    def test_run_rejects_output_and_workspace_overrides(self):
        for flag, value in (("--target-dir", str(self.workspace / "target")),
                ("--build-dir", str(self.workspace / "target")),
                ("--manifest-path", str(self.workspace / "Cargo.toml")),
                ("--config", 'build.target-dir="target"')):
            for options in ([flag, value], [f"{flag}={value}"]):
                with self.subTest(options=options):
                    result = self.invoke("run", "escape", "--", "check", *options)
                    self.assertNotEqual(result.returncode, 0, "必须拒绝覆盖隔离边界的参数")
                    self.assertIn("不允许", result.stderr, "应明确说明是隔离参数被拒绝")
        self.assertFalse(list((self.root / "cache").glob("*/escape/target")), "拒绝请求不能启动构建")
        self.assertEqual(self.protected.read_bytes(), b"e2e-permission-bundle", "拒绝参数不能改动 E2E")

    # 场景：有人绕过 wrapper，在任务目录直接启动 Cargo。
    # 真实构建后持有该 profile 的 Cargo 锁，再请求回收；预期快速拒绝 busy，程序与 E2E 均保留。
    def test_finish_refuses_active_cargo_profile_lock(self):
        target = self.build_task()
        with (target / "debug/.cargo-lock").open("r+") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            result = self.invoke("finish", "demo", "--apply")
        self.assertNotEqual(result.returncode, 0, "不能删除 Cargo 正在使用的 target")
        self.assertTrue((target / "debug/cache-fixture").exists(), "忙碌构建的程序必须保留")
        self.assertEqual(self.protected.read_bytes(), b"e2e-permission-bundle", "忙碌检查不能影响 E2E")

    # 场景：调用环境和仓库 Cargo 配置都把缓存指向受保护目录。
    # 构造错误的 target/build-dir 与开启增量编译，真实构建并回收；预期两个输出位置均被隔离，
    # 默认 E2E 程序不变，不在继承目录生成任何中间产物。
    def test_inherited_output_settings_cannot_escape_task(self):
        wrong = self.workspace / "target/inherited"
        self.environment.update(CARGO_TARGET_DIR=str(wrong), CARGO_BUILD_BUILD_DIR=str(wrong),
            CARGO_INCREMENTAL="1")
        config = self.workspace / ".cargo/config.toml"
        config.parent.mkdir()
        config.write_text('[build]\ntarget-dir="target/configured"\nbuild-dir="target/configured"\n')
        target = self.build_task()
        self.assertFalse(wrong.exists(), "继承的外部 build-dir/target-dir 必须被覆盖")
        self.assertFalse((self.workspace / "target/configured").exists(), "Cargo 配置不能覆盖隔离输出")
        self.assertFalse(any((target / "debug/incremental").glob("*")), "短期任务必须关闭增量缓存")
        result = self.invoke("finish", "demo", "--apply")
        self.assertEqual(result.returncode, 0, f"清理也必须覆盖继承的 build-dir：{result.stderr}")
        self.assertEqual(self.protected.read_bytes(), b"e2e-permission-bundle", "环境变量不能让清理碰到 E2E")

    # 场景：Cargo test 的 -- 后面属于测试程序参数。
    # 构造一个有名测试，用 --exact 执行；预期任务 target 参数在分隔符前，实际运行一条测试。
    def test_test_arguments_keep_their_separator(self):
        with (self.workspace / "src/main.rs").open("a") as source:
            source.write('#[test] fn expected_test() { assert_eq!(2 + 2, 4, "fixture arithmetic"); }\n')
        result = self.invoke("run", "demo", "--", "test", "--offline", "--", "--exact", "expected_test")
        self.assertEqual(result.returncode, 0, f"测试参数必须正确透传：{result.stderr}")
        self.assertIn("running 1 test", result.stdout, "必须执行指定测试，不能把参数交给 Cargo")

    # 场景：尚未登记的目录和路径遍历不能触发删除。
    # 使用未知 ID、.. 与带斜杠的 ID 请求回收；预期全部拒绝，不创建缓存根目录，E2E 保留。
    def test_unknown_task_and_traversal_are_rejected_without_writes(self):
        for task in ("unknown", "..", "../target", "/tmp", "name/child"):
            with self.subTest(task=task):
                result = self.invoke("finish", task, "--apply")
                self.assertNotEqual(result.returncode, 0, "未知任务或路径遍历必须被拒绝")
        self.assertFalse((self.root / "cache").exists(), "拒绝回收不能创建任务元数据")
        self.assertEqual(self.protected.read_bytes(), b"e2e-permission-bundle", "未知任务不能影响 E2E")

    # 场景：归属记录被修改，或 target 被换成指向 E2E 的符号链接。
    # 构建后依次篡改 workspace、损坏 JSON、删除登记、替换 target；预期 run/finish 均拒绝。
    def test_owner_record_and_target_symlink_fail_closed(self):
        target = self.build_task()
        record = target.parent / "task.json"
        owner = record.read_text()
        for content in (json.dumps({"workspace": "/other", "task": "demo"}), "{broken"):
            record.write_text(content)
            self.assertNotEqual(self.invoke("finish", "demo", "--apply").returncode, 0, "无效归属不能回收")
            self.assertNotEqual(self.invoke("run", "demo", "--", "check").returncode, 0, "无效归属不能重用")
        record.unlink()
        self.assertNotEqual(self.invoke("run", "demo", "--", "check").returncode, 0, "不能接管无登记的已有 target")
        record.write_text(owner)
        target.rename(target.parent / "saved-target")
        target.symlink_to(self.workspace / "target", target_is_directory=True)
        self.assertNotEqual(self.invoke("finish", "demo", "--apply").returncode, 0, "不能回收符号链接 target")
        self.assertNotEqual(self.invoke("run", "demo", "--", "check").returncode, 0, "不能构建到符号链接 target")
        self.assertEqual(self.protected.read_bytes(), b"e2e-permission-bundle", "归属异常时 E2E 必须保留")

    # 场景：target 自身正常，但 profile 被符号链接重定向到 E2E 构建目录。
    # 将已构建的 debug 暂存，再链接到默认 target/debug；预期在 Cargo 执行前拒绝。
    def test_redirected_profile_is_rejected_before_build(self):
        target = self.build_task()
        (target / "debug").rename(target.parent / "saved-debug")
        (target / "debug").symlink_to(self.workspace / "target/debug", target_is_directory=True)
        result = self.invoke("run", "demo", "--", "build", "--offline")
        self.assertNotEqual(result.returncode, 0, "profile 符号链接不能绕过隔离边界")
        self.assertFalse((self.workspace / "target/debug/cache-fixture").exists(), "不能写入 E2E 构建目录")

    # 场景：显式 target triple 会让 deps/build 等结构比默认 profile 多一层。
    # 登记任务后把 <triple>/debug/deps 链到 E2E 目录，真实调用 check --target <host>；
    # 预期在 Cargo 启动前拒绝，不向默认 target 写入 rmeta 或 dep-info。
    def test_target_triple_cannot_redirect_deps_to_e2e(self):
        target = self.build_task()
        version = subprocess.check_output(["rustc", "-vV"], text=True)
        host = next(line.split(": ", 1)[1] for line in version.splitlines() if line.startswith("host: "))
        profile = target / host / "debug"
        profile.mkdir(parents=True)
        protected_deps = self.workspace / "target/debug/deps"
        protected_deps.mkdir()
        (profile / "deps").symlink_to(protected_deps, target_is_directory=True)
        result = self.invoke("run", "demo", "--", "check", "--offline", "--target", host)
        self.assertNotEqual(result.returncode, 0, "显式 target 的第三层目录也必须拒绝符号链接")
        self.assertEqual(list(protected_deps.iterdir()), [], "不能把 rmeta 或 dep-info 写入 E2E 目录")

    # 场景：正常 build.rs 只写 OUT_DIR，但其 out 结构被链接到 E2E 证据目录。
    # 先真实构建，再替换 build/<hash>/out 并修改 build.rs 触发重跑；预期 CLI 拒绝重定向，
    # 保留原有证据而非让正常生成逻辑覆盖它。
    def test_build_script_out_cannot_redirect_to_e2e_evidence(self):
        build_script = self.workspace / "build.rs"
        build_script.write_text('fn main() { let out = std::env::var("OUT_DIR").unwrap(); '
            'std::fs::write(std::path::Path::new(&out).join("generated.txt"), "generated").unwrap(); }\n')
        target = self.build_task()
        outputs = list((target / "debug/build").glob("*/out"))
        self.assertEqual(len(outputs), 1, "应定位本夹具唯一的 build-script 输出目录")
        out = outputs[0]
        out.rename(target.parent / "saved-out")
        evidence = self.workspace / "artifacts/desktop-workspace-e2e/generated.txt"
        evidence.write_text("original evidence")
        out.symlink_to(evidence.parent, target_is_directory=True)
        with build_script.open("a") as source:
            source.write("// trigger rebuild\n")
        result = self.invoke("run", "demo", "--", "build", "--offline")
        self.assertNotEqual(result.returncode, 0, "build-script 输出目录也必须拒绝符号链接")
        self.assertEqual(evidence.read_text(), "original evidence", "正常 OUT_DIR 写入不能覆盖 E2E 证据")

    # 场景：目录都正常，但 rustc 要重写的 dep-info 文件是指向 E2E 报告的链接。
    # 真实构建后替换 deps/*.d 并修改源码触发 check；预期拒绝 Cargo 元数据文件链接，报告不变。
    def test_dep_info_file_cannot_redirect_to_e2e_report(self):
        target = self.build_task()
        previous = set((target / "debug/deps").glob("*.d"))
        checked = self.invoke("run", "demo", "--", "check", "--offline")
        self.assertEqual(checked.returncode, 0, f"必须先生成 check 对应的 dep-info：{checked.stderr}")
        created = set((target / "debug/deps").glob("*.d")) - previous
        self.assertEqual(len(created), 1, "build/check 的不同编译单元应产生一份新的 dep-info")
        dep_info = created.pop()
        report = self.workspace / "artifacts/desktop-workspace-e2e/report.json"
        original = report.read_bytes()
        dep_info.unlink()
        dep_info.symlink_to(report)
        with (self.workspace / "src/main.rs").open("a") as source:
            source.write("// trigger dep-info update\n")
        result = self.invoke("run", "demo", "--", "check", "--offline")
        self.assertNotEqual(result.returncode, 0, "Cargo 元数据文件不能链接到 E2E 证据")
        self.assertEqual(report.read_bytes(), original, "不能把报告覆盖成 rustc dep-info")

    # 场景：native 库合法地在本任务内使用文件链接。
    # 在已登记 target 内创建一个 dylib 实体和相对链接，再运行 check；预期可以复用内部库链接，
    # 换成指向工作树证据的外部链接后必须拒绝，证据保持不变。
    def test_only_private_native_library_file_links_are_allowed(self):
        target = self.build_task()
        native = target / "debug/native"
        native.mkdir()
        (native / "libfixture.1.dylib").write_bytes(b"native fixture")
        link = native / "libfixture.dylib"
        link.symlink_to("libfixture.1.dylib")
        allowed = self.invoke("run", "demo", "--", "check", "--offline")
        self.assertEqual(allowed.returncode, 0, f"本任务内 native 文件链接应可保留：{allowed.stderr}")
        link.unlink()
        link.symlink_to(self.protected)
        refused = self.invoke("run", "demo", "--", "check", "--offline")
        self.assertNotEqual(refused.returncode, 0, "native 文件链接也不能越过任务边界")
        self.assertEqual(self.protected.read_bytes(), b"e2e-permission-bundle", "外链拒绝时 E2E 必须保留")

    # 场景：构建失败后需要保留现场。
    # 先成功构建，再写入无效 Rust 并重试；预期返回失败，已构建程序、登记与 E2E 都保留。
    def test_failed_build_preserves_cache_for_diagnosis(self):
        target = self.build_task()
        (self.workspace / "src/main.rs").write_text("not valid Rust\n")
        result = self.invoke("run", "demo", "--", "build", "--offline")
        self.assertNotEqual(result.returncode, 0, "编译错误必须透传失败")
        self.assertTrue((target / "debug/cache-fixture").exists(), "失败不能自动删除诊断现场")
        self.assertTrue((target.parent / "task.json").exists(), "失败任务仍需保留归属")
        self.assertEqual(self.protected.read_bytes(), b"e2e-permission-bundle", "失败构建不能触碰 E2E")

    # 场景：Cargo 已退出，但程序或其他验收进程仍打开缓存文件。
    # 构建后持有程序文件，申请回收；预期 lsof 拒绝删除，关闭文件后可以正常回收。
    def test_open_artifact_prevents_cleanup(self):
        target = self.build_task()
        with (target / "debug/cache-fixture").open("rb"):
            result = self.invoke("finish", "demo", "--apply")
            self.assertNotEqual(result.returncode, 0, "正在使用的验收产物不能被回收")
            self.assertTrue(target.exists(), "验收未结束必须保留 target")
        self.assertEqual(self.invoke("finish", "demo", "--apply").returncode, 0, "文件释放后应允许回收")

    # 场景：Cargo clean 返回失败，回收必须可重试而非假报完成。
    # 使用真实构建和返回 7 的假清理命令，随后恢复真实 Cargo；预期保留暂存目录、阻止新构建，
    # 重试只清理本任务，E2E 不受影响。
    def test_interrupted_cleanup_can_be_retried(self):
        target = self.build_task()
        tool = self.root / "tools/cargo"
        tool.parent.mkdir()
        tool.write_text("#!/bin/sh\nexit 7\n")
        tool.chmod(0o755)
        original_path = self.environment.get("PATH", "")
        self.environment["PATH"] = str(tool.parent) + os.pathsep + original_path
        result = self.invoke("finish", "demo", "--apply")
        self.assertEqual(result.returncode, 7, "必须透传失败的清理状态")
        self.assertTrue((target.parent / "cleaning").exists(), "失败回收应保留可重试目录")
        self.assertNotEqual(self.invoke("run", "demo", "--", "check").returncode, 0, "回收未完成不得新建同任务输出")
        self.environment["PATH"] = original_path
        self.assertEqual(self.invoke("finish", "demo", "--apply").returncode, 0, "应能重试原任务回收")
        self.assertFalse((target.parent / "cleaning").exists(), "重试成功后不应残留构建缓存")
        self.assertEqual(self.protected.read_bytes(), b"e2e-permission-bundle", "重试不能修改 E2E bundle")

    # 场景：完成空闲检查后、cargo clean 真正执行前，直接 Cargo 仍可能尝试同一目录。
    # 用代理在 clean 入口设置可控 barrier，在暂存目录尝试获取真实 profile 锁；
    # 预期删除期间锁仍忙，放行后清理成功，不能仅在检查时持锁。
    def test_profile_lock_is_held_until_clean_finishes(self):
        target = self.build_task()
        ready = self.root / "clean-ready"
        release = self.root / "clean-release"
        tool = self.root / "tools/cargo"
        tool.parent.mkdir()
        real_cargo = shutil.which("cargo")
        tool.write_text('#!/usr/bin/env python3\nimport os, sys, time\nfrom pathlib import Path\n'
            f'Path({str(ready)!r}).write_text("ready")\n'
            f'while not Path({str(release)!r}).exists(): time.sleep(0.01)\n'
            f'os.execv({real_cargo!r}, [{real_cargo!r}, *sys.argv[1:]])\n')
        tool.chmod(0o755)
        environment = dict(self.environment, PATH=str(tool.parent) + os.pathsep + self.environment.get("PATH", ""))
        process = subprocess.Popen([sys.executable, str(SCRIPT), "--workspace", str(self.workspace),
            "finish", "demo", "--apply"], env=environment, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, text=True)
        try:
            deadline = time.monotonic() + 10
            while not ready.exists() and process.poll() is None and time.monotonic() < deadline:
                time.sleep(0.02)
            self.assertTrue(ready.exists(), "清理必须已进入 barrier，不能提前断言锁状态")
            with (target.parent / "cleaning/debug/.cargo-lock").open("r+") as lock:
                locked = False
                try:
                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    locked = True
                self.assertTrue(locked, "profile 锁必须一直持有到 cargo clean 完成")
        finally:
            release.write_text("continue")
            stdout, stderr = process.communicate(timeout=20)
        self.assertEqual(process.returncode, 0, f"放行后真实 cargo clean 应成功：{stdout}\n{stderr}")
        self.assertFalse((target.parent / "cleaning").exists(), "真实清理完成后应移除暂存缓存")

    def slow_cargo(self, stubborn_child=False):
        tool = self.root / "tools/cargo"
        tool.parent.mkdir()
        ready = self.root / "cargo-ready"
        script = '#!/usr/bin/env python3\nimport os, signal, time, subprocess, sys\nfrom pathlib import Path\n'
        script += 'signal.signal(signal.SIGTERM, lambda *_: exit(0))\n'
        if stubborn_child:
            child_code = ('import os, signal, time\nfrom pathlib import Path\n'
                'signal.signal(signal.SIGTERM, signal.SIG_IGN)\n'
                'Path(os.environ["NORMA_CACHE_TEST_CHILD"]).write_text(str(os.getpid()))\n'
                'while True: time.sleep(0.1)\n')
            script += f'subprocess.Popen([sys.executable, "-c", {child_code!r}])\n'
            script += 'while not Path(os.environ["NORMA_CACHE_TEST_CHILD"]).exists(): time.sleep(0.01)\n'
        tool.write_text(script +
            'Path(os.environ["NORMA_CACHE_TEST_READY"]).write_text(str(os.getpid()))\n'
            'while True: time.sleep(0.1)\n')
        tool.chmod(0o755)
        environment = dict(self.environment, PATH=str(tool.parent) + os.pathsep + self.environment.get("PATH", ""),
            NORMA_CACHE_TEST_READY=str(ready), NORMA_CACHE_TEST_CHILD=str(self.root / "stubborn-pid"))
        process = subprocess.Popen([sys.executable, str(SCRIPT), "--workspace", str(self.workspace),
            "run", "demo", "--", "check"], env=environment, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, text=True)
        # 10 秒为进程启动与调度预算；等待 ready 文件避免依赖固定 sleep 的假阳性。
        deadline = time.monotonic() + 10
        while not ready.exists() and process.poll() is None and time.monotonic() < deadline:
            time.sleep(0.02)
        self.assertTrue(ready.exists(), "假 Cargo 必须已启动，才能验证并发和信号")
        return process, int(ready.read_text())

    # 场景：测试程序留下忽略 TERM 的孙进程，Cargo 自己先退出。
    # 用假 Cargo 在同一进程组启动该进程，向 wrapper 发送 TERM；预期 wrapper 完成后整个组已停止，
    # 不允许只等 Cargo 主进程而留下继续写缓存的测试进程。
    def test_term_stops_descendant_that_ignores_term(self):
        process, cargo_pid = self.slow_cargo(stubborn_child=True)
        try:
            process.terminate()
            process.wait(timeout=10)
            child_pid = int((self.root / "stubborn-pid").read_text())
            # 2 秒留给系统回收孤儿进程；ready 已证明忽略 TERM 的 handler 安装完毕。
            deadline = time.monotonic() + 2
            while time.monotonic() < deadline:
                try:
                    os.kill(child_pid, 0)
                except ProcessLookupError:
                    break
                time.sleep(0.02)
            with self.assertRaises(ProcessLookupError, msg="退出前必须停止忽略 TERM 的孙进程"):
                os.kill(child_pid, 0)
        finally:
            if process.poll() is None:
                process.kill()
            try:
                os.killpg(cargo_pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.communicate(timeout=10)

    # 场景：任务仍在运行时不能回收，TERM 必须停止 Cargo 后才释放租约。
    # 启动会持续等待的外部 Cargo 夹具，先尝试 finish，再向 wrapper 发 TERM；
    # 预期忙碌回收被拒绝，wrapper 返回 128+15=143，Cargo 已退出，任务记录与 E2E 保留。
    def test_busy_task_and_term_keep_lease_until_child_exits(self):
        process, cargo_pid = self.slow_cargo()
        try:
            busy = self.invoke("finish", "demo", "--apply")
            self.assertNotEqual(busy.returncode, 0, "运行中的任务必须拒绝回收")
            self.assertIn("仍在运行", busy.stderr, "应明确提示任务租约仍被持有")
            process.terminate()
            process.communicate(timeout=10)
            self.assertEqual(process.returncode, 143, "TERM 应透传为 128+15，而不是成功")
            with self.assertRaises(ProcessLookupError, msg="wrapper 退出前必须停止 Cargo"):
                os.kill(cargo_pid, 0)
            self.assertEqual(self.protected.read_bytes(), b"e2e-permission-bundle", "中断不能影响 E2E")
        finally:
            if process.poll() is None:
                process.kill()
            try:
                os.killpg(cargo_pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.communicate(timeout=10)

    # 场景：wrapper 被不可捕获的 SIGKILL 终止，Cargo 仍可能继续工作。
    # 让 Cargo 继承任务租约描述符，杀 wrapper 后请求 finish；预期租约仍忙，不误回收活跃任务。
    def test_killed_wrapper_does_not_release_live_cargo_lease(self):
        process, cargo_pid = self.slow_cargo()
        try:
            process.kill()
            process.wait(timeout=10)
            result = self.invoke("finish", "demo", "--apply")
            self.assertNotEqual(result.returncode, 0, "Cargo 存活时继承的租约必须阻止回收")
            self.assertIn("仍在运行", result.stderr, "不能把 wrapper 退出等同于任务完成")
        finally:
            try:
                os.killpg(cargo_pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.communicate(timeout=10)

    # 场景：两个工作树使用同一个任务 ID。
    # 为第二个路径构造独立 Cargo 项目并依次构建，只回收第一个；预期命名空间隔离，另一份缓存不变。
    def test_same_task_id_is_isolated_between_worktrees(self):
        first = self.build_task()
        second_workspace = self.root / "second-worktree"
        second_workspace.mkdir()
        (second_workspace / "src").mkdir()
        (second_workspace / "Cargo.toml").write_bytes((self.workspace / "Cargo.toml").read_bytes())
        (second_workspace / "src/main.rs").write_bytes((self.workspace / "src/main.rs").read_bytes())
        result = subprocess.run([sys.executable, str(SCRIPT), "--workspace", str(second_workspace),
            "run", "demo", "--", "build", "--offline"], env=self.environment,
            capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 0, f"第二工作树必须能独立构建：{result.stderr}")
        targets = list((self.root / "cache").glob("*/demo/target"))
        self.assertEqual(len(targets), 2, "同 ID 的两个工作树必须有两份缓存")
        second = next(path for path in targets if path != first)
        self.assertEqual(self.invoke("finish", "demo", "--apply").returncode, 0, "第一个工作树回收应成功")
        self.assertFalse(first.exists(), "第一个工作树缓存必须回收")
        self.assertTrue((second / "debug/cache-fixture").exists(), "另一工作树的缓存必须保留")

    # 场景：回收外置任务缓存前后，真实 desktop-e2e.sh 入口都必须仍使用固定 App 和驱动路径。
    # 复制现有 shell 入口，用 Swift/codesign/driver 夹具代替 GUI；先运行一次，再回收任务，再运行。
    # 预期两次均成功，driver 收到相同的默认二进制与 artifacts 路径；不宣称真实 GUI 验收。
    def test_desktop_e2e_entrypoint_survives_task_cleanup(self):
        self.build_task()
        scripts = self.workspace / "scripts"
        scripts.mkdir()
        entrypoint = scripts / "desktop-e2e.sh"
        shutil.copy2(SCRIPT.with_name("desktop-e2e.sh"), entrypoint)
        tools = self.root / "e2e-tools"
        tools.mkdir()
        swift = tools / "swift"
        driver_source = self.root / "fake-driver"
        driver_source.write_text('#!/usr/bin/env python3\nimport os, sys\nfrom pathlib import Path\n'
            'if sys.argv[1] == "list": print("workspace-lifecycle")\n'
            'else:\n'
            '    root = Path(os.environ["NORMA_CACHE_TEST_WORKSPACE"])\n'
            '    assert sys.argv[3] == str(root / "target/debug/norma-os"), "wrong E2E app"\n'
            '    assert sys.argv[4] == str(root / "artifacts/desktop-workspace-e2e"), "wrong evidence root"\n'
            '    assert Path(sys.argv[3]).read_bytes() == b"protected-e2e-evidence", "changed E2E app"\n'
            '    print("fixture E2E contract passed")\n')
        driver_source.chmod(0o755)
        swift.write_text('#!/usr/bin/env python3\nimport os, shutil, sys\nfrom pathlib import Path\n'
            'out = Path(sys.argv[sys.argv.index("--build-path") + 1]) / "debug/norma-e2e"\n'
            'out.parent.mkdir(parents=True, exist_ok=True)\n'
            'shutil.copy2(os.environ["NORMA_CACHE_TEST_DRIVER"], out)\n')
        swift.chmod(0o755)
        codesign = tools / "codesign"
        codesign.write_text("#!/bin/sh\nexit 0\n")
        codesign.chmod(0o755)
        (self.workspace / "target/debug/norma-os").chmod(0o755)
        environment = dict(self.environment, PATH=str(tools) + os.pathsep + self.environment.get("PATH", ""),
            NORMA_CACHE_TEST_WORKSPACE=str(self.workspace), NORMA_CACHE_TEST_DRIVER=str(driver_source))
        for iteration in range(2):
            result = subprocess.run(["bash", str(entrypoint), "workspace"], env=environment,
                capture_output=True, text=True, timeout=30)
            self.assertEqual(result.returncode, 0, f"第 {iteration + 1} 次 E2E 入口契约应通过：{result.stderr}")
            self.assertIn("通过率 1/1", result.stdout, "必须实际进入 driver，而非仅检查脚本静态内容")
            if iteration == 0:
                clean = self.invoke("finish", "demo", "--apply")
                self.assertEqual(clean.returncode, 0, f"E2E 两次运行之间回收外置缓存应成功：{clean.stderr}")
        self.assertEqual(self.protected.read_bytes(), b"e2e-permission-bundle", "固定授权 bundle 哨兵仍应存在")


class SharedBuildSlotTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="norma-shared-cache-test-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.cache_root = self.root / "cache"
        env = dict(os.environ)
        for key in (
            "NORMA_SHARED_SLOT_LIMIT", "CARGO_BUILD_TARGET", "GIT_DIR", "GIT_WORK_TREE",
            "GIT_COMMON_DIR", "NORMA_PRECOMMIT_LOCAL_TARGET",
        ):
            env.pop(key, None)
        env["NORMA_TASK_CACHE_ROOT"] = str(self.cache_root)
        self.environment = env
        self.repo = self.root / "repo-main"
        self.repo.mkdir()
        self.init_git_repo(self.repo)

    def git(self, cwd, *args):
        result = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, f"git {' '.join(args)} 失败：{result.stderr}")
        return result.stdout.strip()

    def init_git_repo(self, path):
        self.git(path, "init", "-b", "main")
        self.git(path, "config", "user.name", "Test")
        self.git(path, "config", "user.email", "test@example.com")
        (path / "crates/member_a/src").mkdir(parents=True)
        (path / "vendor/patched-dep/src").mkdir(parents=True)
        (path / "Cargo.toml").write_text(
            '[workspace]\nresolver = "2"\nmembers = ["crates/member_a"]\nexclude = ["vendor/patched-dep"]\n'
        )
        (path / "crates/member_a/Cargo.toml").write_text(
            '[package]\nname = "member_a"\nversion = "0.1.0"\nedition = "2021"\n\n'
            '[dependencies]\npatched-dep = { path = "../../vendor/patched-dep" }\n'
        )
        (path / "crates/member_a/src/lib.rs").write_text(
            'pub fn label() -> &\'static str { patched_dep::label() }\n'
            '#[cfg(test)]\nmod tests {\n'
            '    #[test]\n    fn base_test() { assert_eq!(super::label(), "base"); }\n'
            '}\n'
        )
        (path / "vendor/patched-dep/Cargo.toml").write_text(
            '[package]\nname = "patched-dep"\nversion = "0.1.0"\nedition = "2021"\n'
        )
        (path / "vendor/patched-dep/src/lib.rs").write_text('pub fn label() -> &\'static str { "base" }\n')
        subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=path, check=True, capture_output=True)
        self.git(path, "add", ".")
        self.git(path, "commit", "-m", "init fixture")

    def add_worktree(self, name):
        wt = self.root / name
        self.git(self.repo, "worktree", "add", "--detach", str(wt), "HEAD")
        return wt

    def invoke(self, workspace, *arguments, env=None):
        return subprocess.run(
            [sys.executable, str(SCRIPT), "--workspace", str(workspace), *arguments],
            env=env or self.environment,
            capture_output=True,
            text=True,
            timeout=60,
        )

    # 场景：多 worktree 复用共享槽时，若新切换 worktree 的源码 mtime 比前一次编译产物更旧，
    # Cargo 可能误判 fresh 导致静默假通过（Cargo #12516）。
    # 构造两个同基线 git worktree，将 wt_b 的源码 mtime 拨回 600 秒前并新增独有测试；
    # 先在 wt_a 运行 shared test，再切到 wt_b 运行 shared test；
    # 预期复用同一共享槽目录、强制清理 workspace 并真正编译执行 wt_b 的测试（1 passed，而非 0 passed）。
    def test_shared_cross_worktree_prevents_older_mtime_false_pass(self):
        wt_a = self.add_worktree("wt-a")
        wt_b = self.add_worktree("wt-b")
        lib_b = wt_b / "crates/member_a/src/lib.rs"
        lib_b.write_text(
            'pub fn label() -> &\'static str { patched_dep::label() }\n'
            '#[cfg(test)]\nmod tests {\n'
            '    #[test]\n    fn wt_b_only_test() { assert_eq!(super::label(), "base"); }\n'
            '}\n'
        )
        older = time.time() - 600
        os.utime(lib_b, (older, older))

        res_a = self.invoke(wt_a, "shared", "--", "test", "--offline", "-p", "member_a")
        self.assertEqual(res_a.returncode, 0, f"wt_a 共享构建必须成功：{res_a.stderr}")
        res_b = self.invoke(wt_b, "shared", "--", "test", "--offline", "-p", "member_a", "wt_b_only_test")
        self.assertEqual(res_b.returncode, 0, f"wt_b 共享构建必须成功：{res_b.stderr}")
        self.assertIn("running 1 test", res_b.stdout, "切换 worktree 必须重编并实际执行 wt_b 独有测试，防止假通过")
        self.assertIn("wt_b_only_test ... ok", res_b.stdout, "必须命中 wt_b 的新测试函数")
        slots = list((self.cache_root / "shared").glob("*/slot.json"))
        self.assertEqual(len(slots), 1, "同仓库同基线 worktree 应复用同一个共享槽")
        self.assertFalse((wt_a / "target").exists(), "wt_a 不得生成本地 target")
        self.assertFalse((wt_b / "target").exists(), "wt_b 不得生成本地 target")

    # 场景：项目通过 vendor/ 本地路径补丁覆盖依赖，仅清 workspace 无法覆盖 vendor 源码变更。
    # 构造 wt_a（vendor="base"）、wt_b（修改 vendor="from-b" 且 mtime 拨回 600 秒前）与 wt_c（同 wt_b）；
    # 依次运行 shared test；预期 wt_b 识别 vendor 指纹变更并重编 patched-dep 使断言通过，
    # 而 wt_c 在 vendor 内容不变时仅重编 workspace，不重复编译 patched-dep。
    def test_shared_cleans_changed_external_path_dep_and_reuses_unchanged(self):
        wt_a = self.add_worktree("wt-a")
        wt_b = self.add_worktree("wt-b")
        wt_c = self.add_worktree("wt-c")
        for wt in (wt_b, wt_c):
            dep_lib = wt / "vendor/patched-dep/src/lib.rs"
            dep_lib.write_text('pub fn label() -> &\'static str { "from-b" }\n')
            older = time.time() - 600
            os.utime(dep_lib, (older, older))
            mem_lib = wt / "crates/member_a/src/lib.rs"
            mem_lib.write_text(
                'pub fn label() -> &\'static str { patched_dep::label() }\n'
                '#[cfg(test)]\nmod tests {\n'
                '    #[test]\n    fn vendor_changed_test() { assert_eq!(super::label(), "from-b"); }\n'
                '}\n'
            )
            os.utime(mem_lib, (older, older))

        self.assertEqual(self.invoke(wt_a, "shared", "--", "test", "--offline", "-p", "member_a").returncode, 0,
            "wt_a 基线共享测试应通过")
        res_b = self.invoke(wt_b, "shared", "--", "test", "--offline", "-p", "member_a", "vendor_changed_test")
        self.assertEqual(res_b.returncode, 0, f"修改 vendor 且 mtime 更旧时必须自动重编并通过：{res_b.stdout}\n{res_b.stderr}")
        self.assertIn("running 1 test", res_b.stdout, "wt_b 必须执行断言新 vendor 值的测试")
        self.assertIn("Compiling patched-dep", res_b.stderr, "vendor 变更时应清理并重编 patched-dep")

        res_c = self.invoke(wt_c, "shared", "--", "test", "--offline", "-p", "member_a", "vendor_changed_test")
        self.assertEqual(res_c.returncode, 0, f"wt_c 共享测试应通过：{res_c.stderr}")
        self.assertIn("running 1 test", res_c.stdout, "wt_c 必须实际执行测试")
        self.assertIn("Compiling member_a", res_c.stderr, "wt_c 切换工作树必须重编 workspace member")
        self.assertNotIn("Compiling patched-dep", res_c.stderr, "vendor 内容未变时应直接复用缓存，不重编 patched-dep")

    # 场景：两个 worktree 同时触发 shared 构建，必须经全局锁严格串行排队，而非并发争抢或直接失败。
    # 用可控 barrier 假 Cargo 让 wt_a 持锁后启动 wt_b，并等待 proc_b 明确输出等待提示后才放行 wt_a；
    # 预期 wt_a 持锁期间 wt_b 未启动 Cargo，放行后 wt_b 自动获锁并成功完成。
    def test_shared_serializes_concurrent_worktrees_via_global_lock(self):
        wt_a = self.add_worktree("wt-a")
        wt_b = self.add_worktree("wt-b")
        tools = self.root / "serial-tools"
        tools.mkdir()
        real_cargo = shutil.which("cargo")
        ready_a = self.root / "ready-a"
        release_a = self.root / "release-a"
        started_b = self.root / "started-b"
        wrapper = tools / "cargo"
        wrapper.write_text(
            "#!/usr/bin/env python3\nimport os, sys, time\nfrom pathlib import Path\n"
            "args = sys.argv[1:]\n"
            "if args and args[0] == 'check':\n"
            "    tag = os.environ.get('NORMA_TEST_TAG', '')\n"
            f"    if tag == 'a':\n"
            f"        Path({str(ready_a)!r}).write_text('a')\n"
            f"        while not Path({str(release_a)!r}).exists(): time.sleep(0.02)\n"
            f"        sys.exit(0)\n"
            f"    if tag == 'b':\n"
            f"        Path({str(started_b)!r}).write_text('b')\n"
            f"        sys.exit(0)\n"
            f"os.execv({real_cargo!r}, [{real_cargo!r}, *args])\n"
        )
        wrapper.chmod(0o755)
        base_env = dict(self.environment, PATH=str(tools) + os.pathsep + self.environment.get("PATH", ""))
        proc_a = subprocess.Popen(
            [sys.executable, str(SCRIPT), "--workspace", str(wt_a), "shared", "--", "check", "--offline"],
            env=dict(base_env, NORMA_TEST_TAG="a"),
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
        )
        proc_b = None
        err_b_log = self.root / "err-b.log"
        err_b_handle = None
        try:
            deadline = time.monotonic() + 15
            while not ready_a.exists() and proc_a.poll() is None and time.monotonic() < deadline:
                time.sleep(0.02)
            self.assertTrue(ready_a.exists(), "wt_a 必须先进入共享构建并持有全局锁")
            err_b_handle = err_b_log.open("w+", encoding="utf-8")
            proc_b = subprocess.Popen(
                [sys.executable, str(SCRIPT), "--workspace", str(wt_b), "shared", "--", "check", "--offline"],
                env=dict(base_env, NORMA_TEST_TAG="b"),
                stdout=subprocess.PIPE, stderr=err_b_handle, text=True,
            )
            deadline_b = time.monotonic() + 15
            while proc_b.poll() is None and time.monotonic() < deadline_b:
                if err_b_log.exists() and "等待" in err_b_log.read_text(encoding="utf-8"):
                    break
                time.sleep(0.02)
            self.assertIn("等待", err_b_log.read_text(encoding="utf-8"), "wt_b 必须明确进入全局锁排队等待")
            self.assertFalse(started_b.exists(), "wt_a 持锁期间 wt_b 不得并发进入 Cargo check")
            self.assertIsNone(proc_b.poll(), "wt_b 应排队等待而非提前退出失败")
            release_a.write_text("go")
            out_a, err_a = proc_a.communicate(timeout=20)
            out_b, _ = proc_b.communicate(timeout=20)
            self.assertEqual(proc_a.returncode, 0, f"wt_a 应成功：{out_a}\n{err_a}")
            self.assertEqual(proc_b.returncode, 0, f"wt_b 排队后应成功：{out_b}\n{err_b_log.read_text()}")
            self.assertTrue(started_b.exists(), "wt_a 释放后 wt_b 必须执行")
        finally:
            release_a.write_text("go")
            for p in (proc_a, proc_b):
                if p and p.poll() is None:
                    p.kill()
                    p.communicate(timeout=10)
            if err_b_handle is not None:
                err_b_handle.close()

    # 场景：不同 Cargo.lock 应落入独立共享槽；超过 NORMA_SHARED_SLOT_LIMIT 后自动按 LRU 淘汰最旧槽，
    # 且 gc 默认仅预览、--apply 回收超额槽与已删 worktree 的孤儿任务缓存，精确保留最新槽与活跃任务。
    def test_shared_slot_separation_lru_and_gc_reclaim(self):
        wt_a = self.add_worktree("wt-a")
        wt_b = self.add_worktree("wt-b")
        wt_c = self.add_worktree("wt-c")
        wt_gone = self.add_worktree("wt-gone")
        # 改变不同 worktree 的包版本，使 cargo metadata/check 生成真实不同的 Cargo.lock。
        for wt, ver in ((wt_b, "0.2.0"), (wt_c, "0.3.0")):
            manifest = wt / "crates/member_a/Cargo.toml"
            manifest.write_text(manifest.read_text().replace('version = "0.1.0"', f'version = "{ver}"'))
            subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=wt, check=True, capture_output=True)
        self.assertEqual(self.invoke(wt_a, "run", "keep-task", "--", "check", "--offline").returncode, 0,
            "活跃 worktree 的独立任务应构建成功")
        self.assertEqual(self.invoke(wt_gone, "run", "orphan-task", "--", "check", "--offline").returncode, 0,
            "待删除 worktree 的独立任务应构建成功")
        self.git(self.repo, "worktree", "remove", "--force", str(wt_gone))

        env_two = dict(self.environment, NORMA_SHARED_SLOT_LIMIT="2")
        self.assertEqual(self.invoke(wt_a, "shared", "--", "check", "--offline", env=env_two).returncode, 0, "槽 1 应成功")
        slot_a = next((self.cache_root / "shared").glob("*/slot.json")).parent
        time.sleep(0.05)
        self.assertEqual(self.invoke(wt_b, "shared", "--", "check", "--offline", env=env_two).returncode, 0, "槽 2 应成功")
        slot_b = next(p.parent for p in (self.cache_root / "shared").glob("*/slot.json") if p.parent != slot_a)
        self.assertEqual(len(list((self.cache_root / "shared").glob("*/slot.json"))), 2, "前两槽应共存")

        # 构建第 3 个不同 lock 槽，验证 run_shared 自动 LRU 淘汰最旧的 slot_a 并保留 slot_b 和 slot_c。
        time.sleep(0.05)
        self.assertEqual(self.invoke(wt_c, "shared", "--", "check", "--offline", env=env_two).returncode, 0, "槽 3 应成功")
        remaining = {p.parent for p in (self.cache_root / "shared").glob("*/slot.json")}
        self.assertEqual(len(remaining), 2, "自动 LRU 必须将槽数维持在 NORMA_SHARED_SLOT_LIMIT=2")
        self.assertNotIn(slot_a, remaining, "最旧的槽 slot_a 必须被自动 LRU 淘汰")
        self.assertIn(slot_b, remaining, "较新的槽 slot_b 应被保留")
        slot_c = next(p for p in remaining if p != slot_b)

        preview = self.invoke(wt_a, "gc", "--max-slots", "1")
        self.assertEqual(preview.returncode, 0, f"gc 预览应成功：{preview.stderr}")
        self.assertEqual(len(list((self.cache_root / "shared").glob("*/slot.json"))), 2, "gc 默认预览不能删除共享槽")
        self.assertEqual(len(list(self.cache_root.glob("*/orphan-task/target"))), 1, "gc 默认预览不能删除孤儿任务")

        applied = self.invoke(wt_a, "gc", "--max-slots", "1", "--apply")
        self.assertEqual(applied.returncode, 0, f"gc --apply 应成功：{applied.stderr}")
        after_gc = {p.parent for p in (self.cache_root / "shared").glob("*/slot.json")}
        self.assertEqual(after_gc, {slot_c}, "gc --max-slots 1 必须精确保留最新的 slot_c 并淘汰较旧的 slot_b")
        self.assertEqual(len(list(self.cache_root.glob("*/orphan-task/target"))), 0, "已删除 worktree 的孤儿任务缓存必须回收")
        self.assertEqual(len(list(self.cache_root.glob("*/keep-task/target"))), 1, "仍存在的活跃 worktree 任务缓存必须保留")

    # 场景：旧分支仍使用 Cargo < 1.93（无 cargo clean --workspace），shared 不能直接传 --workspace 失败。
    # 用假 Cargo 伪装版本为 1.91.1 并拒绝 clean --workspace，测试跨 worktree 且旧 mtime 场景；
    # 预期自动降级为逐成员 cargo clean -p，同样防止静默假通过。
    def test_shared_pre_193_cargo_falls_back_to_member_clean(self):
        wt_a = self.add_worktree("wt-a")
        wt_b = self.add_worktree("wt-b")
        lib_b = wt_b / "crates/member_a/src/lib.rs"
        lib_b.write_text(
            'pub fn label() -> &\'static str { patched_dep::label() }\n'
            '#[cfg(test)]\nmod tests {\n'
            '    #[test]\n    fn fallback_191_test() { assert_eq!(super::label(), "base"); }\n'
            '}\n'
        )
        older = time.time() - 600
        os.utime(lib_b, (older, older))

        tools = self.root / "cargo-191"
        tools.mkdir()
        real_cargo = shutil.which("cargo")
        wrapper = tools / "cargo"
        wrapper.write_text(
            "#!/usr/bin/env python3\nimport os, sys\n"
            "args = sys.argv[1:]\n"
            "if args == ['--version']:\n"
            "    print('cargo 1.91.1 (fixture)')\n"
            "    sys.exit(0)\n"
            "if args and args[0] == 'clean' and '--workspace' in args:\n"
            "    sys.stderr.write('unexpected --workspace on Cargo 1.91\\n')\n"
            "    sys.exit(2)\n"
            f"os.execv({real_cargo!r}, [{real_cargo!r}, *args])\n"
        )
        wrapper.chmod(0o755)
        env_191 = dict(self.environment, PATH=str(tools) + os.pathsep + self.environment.get("PATH", ""))

        self.assertEqual(self.invoke(wt_a, "shared", "--", "test", "--offline", "-p", "member_a", env=env_191).returncode, 0,
            "Cargo 1.91 模拟环境下 wt_a 应通过")
        res_b = self.invoke(wt_b, "shared", "--", "test", "--offline", "-p", "member_a", "fallback_191_test", env=env_191)
        self.assertEqual(res_b.returncode, 0, f"Cargo 1.91 降级清理应通过且不传 --workspace：{res_b.stderr}")
        self.assertIn("running 1 test", res_b.stdout, "降级逐成员清理后也必须真正执行 wt_b 测试")

    # 场景：shared 必须同样拒绝越权参数与符号链接 target，守住 E2E 隔离边界。
    # 构造 --target-dir 覆盖以及将共享槽 target 换为指向 E2E 的符号链接；预期均 fail-closed。
    def test_shared_rejects_override_flags_and_symlink_target(self):
        wt_a = self.add_worktree("wt-a")
        res_flag = self.invoke(wt_a, "shared", "--", "check", "--target-dir", str(wt_a / "target"))
        self.assertNotEqual(res_flag.returncode, 0, "shared 必须拒绝 --target-dir 覆盖")
        self.assertIn("不允许", res_flag.stderr, "拒绝信息应明确")

        self.assertEqual(self.invoke(wt_a, "shared", "--", "check", "--offline").returncode, 0, "先建立合法共享槽")
        slot_target = next((self.cache_root / "shared").glob("*/target"))
        e2e_sentinel = wt_a / "target/desktop-workspace-e2e/NormaE2E.app/sentinel"
        e2e_sentinel.parent.mkdir(parents=True)
        e2e_sentinel.write_bytes(b"e2e-protected")
        slot_target.rename(slot_target.parent / "saved-target")
        slot_target.symlink_to(wt_a / "target", target_is_directory=True)
        res_link = self.invoke(wt_a, "shared", "--", "check", "--offline")
        self.assertNotEqual(res_link.returncode, 0, "共享槽 target 为符号链接时必须拒绝")
        self.assertEqual(e2e_sentinel.read_bytes(), b"e2e-protected", "E2E 哨兵必须保持不变")

    # 场景：.githooks/pre-commit 触发 staged Rust 检查时，默认经 task-build-cache.py shared 跑 clippy，
    # 避免每个 worktree 生成本地 target；设置 NORMA_PRECOMMIT_LOCAL_TARGET=1 时可回退直接 cargo clippy。
    # 构造含真实 pre-commit 副本与 staged .rs 的临时 git 仓库，用 stub 拦截检查与命令调用并真实执行 hook；
    # 预期默认走 task-build-cache.py shared -- clippy 且不直接调用 cargo clippy，开启回退后相反。
    def test_pre_commit_routes_clippy_through_shared_cache_by_default(self):
        hook_repo = self.root / "hook-repo"
        hook_repo.mkdir()
        self.git(hook_repo, "init", "-b", "main")
        self.git(hook_repo, "config", "user.name", "Test")
        self.git(hook_repo, "config", "user.email", "test@example.com")
        (hook_repo / ".githooks").mkdir()
        hook = hook_repo / ".githooks/pre-commit"
        shutil.copy2(SCRIPT.parents[1] / ".githooks/pre-commit", hook)
        hook.chmod(0o755)
        (hook_repo / "scripts").mkdir()
        for name in (
            "check-max-file-lines.sh", "check-no-allow.sh", "check-agent-guide-lines.sh",
            "check-performance-guardrails.sh", "check-codesign-readiness.sh",
            "check-video-wallpaper-performance.py", "check-resource-lifecycle.py",
            "test-check-resource-lifecycle.py", "check-staff-list-type.py",
        ):
            stub = hook_repo / "scripts" / name
            stub.write_text("#!/usr/bin/env python3\nimport sys\nsys.exit(0)\n" if name.endswith(".py") else "#!/bin/sh\nexit 0\n")
            stub.chmod(0o755)
        log_file = self.root / "hook-calls.log"
        # 复制真实 task-build-cache.py，验证 pre-commit 传递的真实参数可被解析并透传非 0 退出码。
        shutil.copy2(SCRIPT, hook_repo / "scripts/task-build-cache.py")
        tools = self.root / "hook-tools"
        tools.mkdir()
        real_cargo = shutil.which("cargo")
        fake_cargo = tools / "cargo"
        fake_cargo.write_text(
            "#!/usr/bin/env python3\nimport os, sys\nfrom pathlib import Path\n"
            "args = sys.argv[1:]\n"
            "if args and args[0] in ('clippy', 'fmt'):\n"
            "    with Path(os.environ['NORMA_HOOK_LOG']).open('a') as f:\n"
            "        f.write('cargo ' + ' '.join(args) + ' TARGET=' + os.environ.get('CARGO_TARGET_DIR', '') + '\\n')\n"
            "    if args[0] == 'clippy' and os.environ.get('NORMA_FAIL_CLIPPY') == '1':\n"
            "        sys.exit(101)\n"
            "    sys.exit(0)\n"
            f"os.execv({real_cargo!r}, [{real_cargo!r}, *args])\n"
        )
        fake_cargo.chmod(0o755)
        (hook_repo / "Cargo.toml").write_text('[package]\nname = "hook-demo"\nversion = "0.1.0"\nedition = "2021"\n')
        (hook_repo / "src").mkdir()
        (hook_repo / "src/lib.rs").write_text("pub fn ok() {}\n")
        self.git(hook_repo, "add", "Cargo.toml", "src/lib.rs")

        env_default = dict(
            self.environment,
            PATH=str(tools) + os.pathsep + self.environment.get("PATH", ""),
            NORMA_HOOK_LOG=str(log_file),
        )
        res_default = subprocess.run(["bash", str(hook)], cwd=hook_repo, env=env_default,
            capture_output=True, text=True, timeout=30)
        self.assertEqual(res_default.returncode, 0, f"默认 pre-commit 应成功：{res_default.stderr}")
        calls_default = log_file.read_text().splitlines()
        clippy_lines = [line for line in calls_default if line.startswith("cargo clippy ")]
        self.assertEqual(len(clippy_lines), 1, f"默认必须执行一次 clippy，实际：{calls_default}")
        self.assertIn(f"TARGET={self.cache_root.resolve()}/shared/", clippy_lines[0],
            f"默认必须经共享槽运行 clippy，实际：{clippy_lines[0]}")
        self.assertTrue(any(line.startswith("cargo fmt --check") for line in calls_default),
            f"cargo fmt --check 仍必须执行，实际：{calls_default}")

        # clippy 失败时，pre-commit 必须阻断提交并透传非 0 退出码。
        res_fail = subprocess.run(["bash", str(hook)], cwd=hook_repo,
            env=dict(env_default, NORMA_FAIL_CLIPPY="1"), capture_output=True, text=True, timeout=30)
        self.assertEqual(res_fail.returncode, 101, f"clippy 失败必须透传退出码 101：{res_fail.stderr}")

        log_file.unlink()
        env_local = dict(env_default, NORMA_PRECOMMIT_LOCAL_TARGET="1")
        res_local = subprocess.run(["bash", str(hook)], cwd=hook_repo, env=env_local,
            capture_output=True, text=True, timeout=30)
        self.assertEqual(res_local.returncode, 0, f"回退本地 target 的 pre-commit 应成功：{res_local.stderr}")
        calls_local = log_file.read_text().splitlines()
        local_clippy = [line for line in calls_local if line.startswith("cargo clippy ")]
        self.assertEqual(len(local_clippy), 1, f"回退模式应直接调用一次 cargo clippy：{calls_local}")
        self.assertTrue(local_clippy[0].endswith("TARGET="), f"回退模式不得注入共享槽 CARGO_TARGET_DIR：{local_clippy[0]}")

    # 场景：显式传入 --target <triple> 跨 worktree 构建且源码 mtime 更旧时，
    # 必须清理目标 triple 下的 workspace 产物并与无 --target 隔离分槽，防止静默假通过（C1）。
    def test_shared_explicit_target_triple_prevents_stale_false_pass(self):
        wt_a = self.add_worktree("wt-a")
        wt_b = self.add_worktree("wt-b")
        version = subprocess.check_output(["rustc", "-vV"], text=True)
        host = next(line.split(": ", 1)[1].strip() for line in version.splitlines() if line.startswith("host:"))
        lib_b = wt_b / "crates/member_a/src/lib.rs"
        lib_b.write_text(
            'pub fn label() -> &\'static str { patched_dep::label() }\n'
            '#[cfg(test)]\nmod tests {\n'
            '    #[test]\n    fn target_triple_only_test() { assert_eq!(super::label(), "base"); }\n'
            '}\n'
        )
        older = time.time() - 600
        os.utime(lib_b, (older, older))

        self.assertEqual(
            self.invoke(wt_a, "shared", "--", "test", "--offline", "--target", host, "-p", "member_a").returncode,
            0, "wt_a 显式 --target 构建应通过",
        )
        res_b = self.invoke(wt_b, "shared", "--", "test", "--offline", "--target", host,
            "-p", "member_a", "target_triple_only_test")
        self.assertEqual(res_b.returncode, 0, f"wt_b 显式 --target 必须成功：{res_b.stderr}")
        self.assertIn("running 1 test", res_b.stdout, "显式 --target 切换 worktree 必须重编并命中 wt_b 独有测试")
        # 再跑一次不带 --target 的检查，应与带 --target 隔离分槽（共 2 个槽）。
        self.assertEqual(self.invoke(wt_b, "shared", "--", "check", "--offline").returncode, 0, "无 --target 应成功")
        self.assertEqual(len(list((self.cache_root / "shared").glob("*/slot.json"))), 2,
            "显式 --target 与默认 host 布局必须隔离分槽")

    # 场景：共享槽回收中断残留 cleaning/ 目录且总槽数未超 max_slots 时，
    # gc --apply 必须无视槽数上限优先续清，解除死锁并让后续 shared 恢复可用（C2）。
    def test_gc_recovers_half_cleaned_shared_slot_regardless_of_slot_limit(self):
        wt_a = self.add_worktree("wt-a")
        self.assertEqual(self.invoke(wt_a, "shared", "--", "check", "--offline").returncode, 0, "先建立合法共享槽")
        slot_dir = next((self.cache_root / "shared").glob("*/slot.json")).parent
        (slot_dir / "target").rename(slot_dir / "cleaning")
        blocked = self.invoke(wt_a, "shared", "--", "check", "--offline")
        self.assertNotEqual(blocked.returncode, 0, "残留 cleaning/ 时 shared 必须 fail-closed 提示先 gc")
        self.assertIn("gc --apply", blocked.stderr, "错误提示应引导运行 gc --apply")

        recovered = self.invoke(wt_a, "gc", "--max-slots", "2", "--apply")
        self.assertEqual(recovered.returncode, 0, f"gc --apply 应续清半回收槽：{recovered.stderr}")
        self.assertFalse((slot_dir / "cleaning").exists(), "半回收 cleaning/ 必须已被彻底清理")
        self.assertEqual(self.invoke(wt_a, "shared", "--", "check", "--offline").returncode, 0,
            "gc 恢复后 shared 必须重新可用")

    # 场景：短参数 -m 及合并短参数簇 -qm/-qZ/-qC、缺失值的 --target 均必须拒绝（H1）。
    def test_shared_rejects_short_and_combined_override_flags(self):
        wt_a = self.add_worktree("wt-a")
        for bad_args in (
            ["check", "-m", str(wt_a / "Cargo.toml")],
            ["check", f"-m{wt_a / 'Cargo.toml'}"],
            ["check", "-qm", str(wt_a / "Cargo.toml")],
            ["check", "-qZ", "unstable-options"],
            ["check", "-qC", "opt-level=0"],
            ["check", "--target", "--offline"],
        ):
            with self.subTest(bad_args=bad_args):
                res = self.invoke(wt_a, "shared", "--", *bad_args)
                self.assertNotEqual(res.returncode, 0, f"必须拒绝越权或畸形参数：{bad_args}")
        # 正常带值选项（如 -p member_a、-q）不得误杀。
        ok = self.invoke(wt_a, "shared", "--", "check", "--offline", "-q", "-p", "member_a")
        self.assertEqual(ok.returncode, 0, f"正常参数不应被误拦截：{ok.stderr}")

    # 场景：用户传入 --locked 且 Cargo.lock 与 Cargo.toml 不同步时，
    # cargo metadata 不得先静默重写 Cargo.lock 导致假通过（H2）。
    def test_shared_locked_mode_does_not_rewrite_lockfile(self):
        wt_a = self.add_worktree("wt-a")
        lock_file = wt_a / "Cargo.lock"
        original_lock = lock_file.read_text()
        (wt_a / "crates/member_a/Cargo.toml").write_text(
            (wt_a / "crates/member_a/Cargo.toml").read_text().replace('version = "0.1.0"', 'version = "0.2.0"')
        )
        res = self.invoke(wt_a, "shared", "--", "check", "--offline", "--locked")
        self.assertNotEqual(res.returncode, 0, "--locked 在 lockfile 过期时必须失败")
        self.assertEqual(lock_file.read_text(), original_lock, "--locked 模式下绝不能静默改写 Cargo.lock")

    # 场景：已通过的 shared 构建在触发自动 LRU 回收旧槽时，若旧槽正被进程打开占用，
    # 必须跳过该忙碌旧槽并保持本次 shared 返回码 0（H3）。
    def test_shared_busy_old_slot_eviction_does_not_fail_passing_build(self):
        wt_a = self.add_worktree("wt-a")
        wt_b = self.add_worktree("wt-b")
        manifest_b = wt_b / "crates/member_a/Cargo.toml"
        manifest_b.write_text(manifest_b.read_text().replace('version = "0.1.0"', 'version = "0.2.0"'))
        subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=wt_b, check=True, capture_output=True)
        env_one = dict(self.environment, NORMA_SHARED_SLOT_LIMIT="1")
        self.assertEqual(self.invoke(wt_a, "shared", "--", "build", "--offline", env=env_one).returncode, 0,
            "槽 A 应构建成功")
        old_slot = next((self.cache_root / "shared").glob("*/slot.json")).parent
        lock_file = old_slot / "target/debug/.cargo-lock"
        with lock_file.open("r+") as cargo_lock:
            fcntl.flock(cargo_lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            res_b = self.invoke(wt_b, "shared", "--", "check", "--offline", env=env_one)
        self.assertEqual(res_b.returncode, 0, f"旧槽忙碌不得导致已通过的新构建失败：{res_b.stderr}")
        self.assertTrue((old_slot / "target").exists(), "被占用的旧槽应跳过保留，不能强删")
        self.assertIn("跳过", res_b.stdout, "跳过忙碌旧槽应输出明确提示")

    # 场景：同 worktree 切换 HEAD（旧 mtime）与 vendor/ 嵌套 src/target 源码变更均须触发清理（H5/H4）。
    def test_shared_same_worktree_head_switch_and_nested_vendor_target_dir(self):
        wt_a = self.add_worktree("wt-a")
        nested = wt_a / "vendor/patched-dep/src/target"
        nested.mkdir(parents=True)
        nested_mod = nested / "mod.rs"
        nested_mod.write_text('pub fn tag() -> &\'static str { "v1" }\n')
        (wt_a / "vendor/patched-dep/src/lib.rs").write_text(
            'mod target;\npub fn label() -> &\'static str { target::tag() }\n'
        )
        (wt_a / "crates/member_a/src/lib.rs").write_text(
            'pub fn label() -> &\'static str { patched_dep::label() }\n'
            '#[cfg(test)]\nmod tests {\n'
            '    #[test]\n    fn nested_test() { assert_eq!(super::label(), "v1"); }\n'
            '}\n'
        )
        self.assertEqual(self.invoke(wt_a, "shared", "--", "test", "--offline", "-p", "member_a", "nested_test").returncode,
            0, "首次含 vendor/src/target 测试应通过")

        # 仅修改 vendor/patched-dep/src/target/mod.rs 并回拨 mtime，确认不会被误过滤跳过。
        older = time.time() - 600
        nested_mod.write_text('pub fn tag() -> &\'static str { "v2" }\n')
        os.utime(nested_mod, (older, older))
        (wt_a / "crates/member_a/src/lib.rs").write_text(
            'pub fn label() -> &\'static str { patched_dep::label() }\n'
            '#[cfg(test)]\nmod tests {\n'
            '    #[test]\n    fn nested_test_v2() { assert_eq!(super::label(), "v2"); }\n'
            '}\n'
        )
        os.utime(wt_a / "crates/member_a/src/lib.rs", (older, older))
        res_v2 = self.invoke(wt_a, "shared", "--", "test", "--offline", "-p", "member_a", "nested_test_v2")
        self.assertEqual(res_v2.returncode, 0, f"vendor/src/target 变更必须被哈希检测并重编：{res_v2.stdout}\n{res_v2.stderr}")
        self.assertIn("running 1 test", res_v2.stdout, "必须执行新测试并断言 v2")


if __name__ == "__main__":
    unittest.main()
