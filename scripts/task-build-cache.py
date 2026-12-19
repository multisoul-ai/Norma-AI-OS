#!/usr/bin/env python3
"""管理外置 Cargo 任务缓存、多 worktree 串行共享槽与安全回收。"""
import argparse
from contextlib import contextmanager, ExitStack
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import signal
import stat
import subprocess
import sys
import time

DEFAULT_SHARED_SLOT_LIMIT = 2
ALLOWED_CARGO_SUBCOMMANDS = ("build", "check", "test", "clippy")
FORBIDDEN_LONG_FLAGS = ("--target-dir", "--build-dir", "--manifest-path", "--config")
FORBIDDEN_SHORT_FLAGS = frozenset(("m", "Z", "C"))
OPTIONS_TAKING_VALUE = frozenset((
    "-p", "--package", "-F", "--features", "-j", "--jobs", "--target", "--profile",
    "--bin", "--example", "--test", "--bench", "--color", "--message-format", "--timings",
    "--artifact-dir", "--lockfile-path",
))


class SignalInterrupted(Exception):
    def __init__(self, exit_code):
        super().__init__(f"命令被信号中断（退出码 {exit_code}）")
        self.exit_code = exit_code


def resolve_cache_root(workspace):
    raw = os.environ.get("NORMA_TASK_CACHE_ROOT")
    if raw is not None:
        if not raw.strip():
            raise ValueError("NORMA_TASK_CACHE_ROOT 不能为空字符串")
        cache = Path(raw).expanduser().resolve()
    else:
        cache = (Path.home() / ".cache/norma-build").expanduser().resolve()
    if cache.is_relative_to(workspace) or workspace.is_relative_to(cache):
        raise ValueError("任务缓存根目录必须位于工作树之外，不能覆盖仓库 target 或 E2E 目录")
    return cache


def task_directory(workspace, task_id):
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,79}", task_id):
        raise ValueError("任务 ID 必须以字母或数字开头，只包含字母、数字、点、下划线和短横线")
    cache = resolve_cache_root(workspace)
    namespace = hashlib.sha256(os.fsencode(workspace)).hexdigest()[:16]
    return cache / namespace / task_id


def parse_slot_limit(value=None):
    raw = str(value) if value is not None else os.environ.get("NORMA_SHARED_SLOT_LIMIT", str(DEFAULT_SHARED_SLOT_LIMIT))
    if not re.fullmatch(r"[1-9][0-9]*", raw):
        raise ValueError(f"共享槽上限必须是正整数：{raw}")
    return int(raw)


def validate_cargo_arguments(arguments):
    if arguments[:1] == ["--"]:
        arguments = arguments[1:]
    if not arguments or arguments[0] not in ALLOWED_CARGO_SUBCOMMANDS:
        raise ValueError("仅支持 Cargo build/check/test/clippy；桌面 E2E 使用原入口")
    cargo_options = arguments[:arguments.index("--")] if "--" in arguments else arguments
    skip_next = False
    for option in cargo_options[1:]:
        if skip_next:
            skip_next = False
            continue
        if any(option == flag or option.startswith(flag + "=") for flag in FORBIDDEN_LONG_FLAGS):
            raise ValueError("不允许覆盖 target/build-dir、manifest、Cargo 配置或不稳定参数")
        if option in OPTIONS_TAKING_VALUE:
            skip_next = True
            continue
        if option.startswith("-") and not option.startswith("--") and len(option) >= 2:
            # 扫描单个短参数及合并短参数簇，拦截 -m/-Z/-C 及 -qm/-qZ 等绕过。
            for ch in option[1:]:
                if ch in FORBIDDEN_SHORT_FLAGS:
                    raise ValueError("不允许覆盖 target/build-dir、manifest、Cargo 配置或不稳定参数")
                if f"-{ch}" in OPTIONS_TAKING_VALUE:
                    break
    return arguments


def extract_target_triples(cargo_options, host):
    triples = []
    index = 1
    while index < len(cargo_options):
        option = cargo_options[index]
        if option == "--target":
            if index + 1 >= len(cargo_options) or cargo_options[index + 1].startswith("-"):
                raise ValueError("--target 缺少有效的目标三元组参数")
            triples.append(cargo_options[index + 1])
            index += 2
            continue
        if option.startswith("--target="):
            value = option.split("=", 1)[1]
            if not value or value.startswith("-"):
                raise ValueError("--target 缺少有效的目标三元组参数")
            triples.append(value)
        index += 1
    if not triples:
        env_target = os.environ.get("CARGO_BUILD_TARGET", "").strip()
        if env_target:
            triples.append(env_target)
    normalized = []
    for triple in triples:
        resolved = host if triple == "host-tuple" else triple
        if resolved not in normalized:
            normalized.append(resolved)
    return normalized


def lock_flags_from_options(cargo_options):
    return [flag for flag in ("--offline", "--frozen", "--locked") if flag in cargo_options]


@contextmanager
def owned_task(workspace, directory, create=False):
    if directory.resolve() != directory:
        raise ValueError("任务目录不能通过符号链接指向其他位置")
    if create:
        directory.mkdir(parents=True, exist_ok=True)
    if not directory.is_dir():
        raise ValueError("任务未登记，不能回收未知目录")
    record = directory / "task.json"
    target = directory / "target"
    lock_path = directory / "task.lock"
    if record.is_symlink() or target.is_symlink() or lock_path.is_symlink():
        raise ValueError("任务登记、锁和 target 都不能是符号链接")
    if not create and not lock_path.is_file():
        raise ValueError("任务缺少登记锁，拒绝回收")
    with lock_path.open("a" if create else "r+") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise ValueError("任务仍在运行或回收，稍后重试") from None
        owner = {"workspace": str(workspace), "task": directory.name}
        if record.exists():
            if json.loads(record.read_text()) != owner:
                raise ValueError("任务缓存归属与当前工作树不一致")
        elif create and not target.exists():
            record.write_text(json.dumps(owner, ensure_ascii=False, indent=2) + "\n")
        else:
            raise ValueError("任务未登记，拒绝接管已有 target")
        yield target, lock.fileno()


def cargo_environment(target):
    return dict(os.environ, CARGO_TARGET_DIR=str(target), CARGO_BUILD_BUILD_DIR=str(target),
        CARGO_INCREMENTAL="0")


def validate_output_layout(target):
    if target.is_symlink():
        raise ValueError(f"Cargo target 目录不能是符号链接：{target}")
    if not target.exists():
        return
    target_root = target.resolve()

    # 同时覆盖 triple/profile 和 OUT_DIR，只有 target 目录内的 native 库允许文件链接。
    def failed(error):
        raise error

    for parent, directories, files in os.walk(target, followlinks=False, onerror=failed):
        for name in directories:
            child = Path(parent) / name
            if child.is_symlink():
                raise ValueError(f"Cargo 输出目录不能是符号链接：{child}")
        for name in files:
            child = Path(parent) / name
            if not child.is_symlink():
                continue
            try:
                private = child.resolve().is_relative_to(target_root)
            except RuntimeError:
                private = False
            if not private or not re.fullmatch(r".+\.(?:a|dylib|so(?:\.\d+)*)", name):
                raise ValueError(f"仅允许本 target 目录内的 native 库文件链接：{child}")


def cargo_process(command, workspace, target, leases):
    pass_fds = (leases,) if isinstance(leases, int) else tuple(leases)
    child = None

    def interrupted(signum, _frame):
        raise KeyboardInterrupt(signum)

    # 先注册信号处理再启动子进程，消除 Popen 后未安装处理器期间的孤儿窗口。
    previous = {number: signal.signal(number, interrupted) for number in (signal.SIGINT, signal.SIGTERM)}
    try:
        child = subprocess.Popen(command, cwd=workspace, env=cargo_environment(target),
            start_new_session=True, pass_fds=pass_fds)
        return child.wait()
    except KeyboardInterrupt as error:
        for number in previous:
            signal.signal(number, signal.SIG_IGN)
        if child is not None:
            try:
                os.killpg(child.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                pass
            # Cargo 可能先退出，但同组的测试孙进程仍忽略 TERM。
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            child.wait()
        return 128 + (error.args[0] if error.args else signal.SIGINT)
    finally:
        for number, handler in previous.items():
            signal.signal(number, handler)


def run_task(workspace, directory, arguments):
    arguments = validate_cargo_arguments(arguments)
    with owned_task(workspace, directory, create=True) as (target, lease):
        if (directory / "cleaning").exists() or (directory / "cleaning").is_symlink():
            raise ValueError("上次回收尚未结束，请先重试 finish")
        validate_output_layout(target)
        print(f"任务缓存：{target}", flush=True)
        return cargo_process(["cargo", arguments[0], "--target-dir", str(target), *arguments[1:]],
            workspace, target, lease)


@contextmanager
def quiet_target(target):
    with ExitStack() as locks:
        paths = set(target.glob("*/.cargo-lock")) | set(target.glob("*/*/.cargo-lock"))
        for path in sorted(paths):
            if path.is_symlink():
                raise ValueError("Cargo 锁不能是符号链接")
            lock = locks.enter_context(path.open("r+"))
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise ValueError(f"Cargo 仍在使用该缓存：{path}") from None
        # Cargo 锁不覆盖已经启动的程序；同时拒绝仍有进程打开缓存文件的目录。
        result = subprocess.run(["lsof", "-nP", "-a", "-p", f"^{os.getpid()}",
            "+D", str(target), "-F", "pn"], capture_output=True, text=True, timeout=20)
        if result.stdout or result.stderr or result.returncode not in (0, 1):
            raise ValueError("缓存仍被进程使用或无法确认空闲；未清理：" + result.stdout + result.stderr)
        yield


def finish_task(workspace, directory, apply):
    with owned_task(workspace, directory) as (target, lease):
        cleaning = directory / "cleaning"
        if cleaning.is_symlink() or (cleaning.exists() and target.exists()):
            raise ValueError("回收暂存目录异常，拒绝清理")
        if cleaning.exists():
            target = cleaning
        if not target.exists():
            print("该任务已经没有构建缓存")
            return 0
        validate_output_layout(target)
        with quiet_target(target):
            if apply and target != cleaning:
                # 私有改名后再调用 Cargo，避免新构建与删除同一个路径发生竞态。
                target.rename(cleaning)
                target = cleaning
            command = ["cargo", "clean", "--manifest-path", str(workspace / "Cargo.toml"),
                "--target-dir", str(target)]
            if not apply:
                command.append("--dry-run")
            print(f"{'回收' if apply else '仅预览'}任务缓存：{target}", flush=True)
            return cargo_process(command, workspace, target, lease)


def git_output(workspace, *args):
    try:
        result = subprocess.run(["git", *args], cwd=workspace, capture_output=True, text=True)
    except FileNotFoundError:
        return None
    if result.returncode != 0:
        return None
    return result.stdout.strip() or None


def rustc_info(workspace):
    result = subprocess.run(["rustc", "-vV"], cwd=workspace, capture_output=True, text=True)
    if result.returncode != 0:
        raise ValueError(f"无法读取 rustc 版本：{result.stderr.strip()}")
    version_text = result.stdout.strip()
    host = next((line.split(": ", 1)[1].strip() for line in version_text.splitlines()
        if line.startswith("host:")), None)
    if not host:
        raise ValueError("rustc -vV 输出缺少 host 信息")
    return version_text, host


def cargo_version_tuple(workspace):
    result = subprocess.run(["cargo", "--version"], cwd=workspace, capture_output=True, text=True)
    if result.returncode != 0:
        raise ValueError(f"无法读取 cargo 版本：{result.stderr.strip()}")
    match = re.search(r"cargo\s+(\d+)\.(\d+)", result.stdout)
    return (int(match.group(1)), int(match.group(2))) if match else (0, 0)


def sha256_regular_file(path):
    st = path.stat()
    if not stat.S_ISREG(st.st_mode):
        raise ValueError(f"本地依赖目录包含非普通文件，无法安全计算哈希：{path}")
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def directory_content_hash(root):
    digest = hashlib.sha256()
    root_path = Path(root)
    if not root_path.is_dir():
        return "missing"

    def walk_tree(current, prefix, visited_dirs):
        try:
            st_dir = current.stat()
        except OSError:
            digest.update(b"X" + prefix.encode("utf-8", errors="surrogateescape") + b"\0")
            return
        dir_key = (st_dir.st_dev, st_dir.st_ino)
        if dir_key in visited_dirs:
            digest.update(b"C" + prefix.encode("utf-8", errors="surrogateescape") + b"\0")
            return
        next_visited = visited_dirs | {dir_key}
        for entry in sorted(os.scandir(current), key=lambda item: item.name):
            name = entry.name
            if not prefix and name in ("target", ".git"):
                continue
            rel = name if not prefix else f"{prefix}/{name}"
            child = Path(entry.path)
            digest.update(rel.encode("utf-8", errors="surrogateescape") + b"\0")
            if entry.is_symlink():
                digest.update(b"L" + os.fsencode(os.readlink(child)) + b"\0")
                if child.is_dir():
                    walk_tree(child, rel, next_visited)
                elif child.exists():
                    digest.update(b"T" + sha256_regular_file(child).encode("ascii") + b"\0")
                else:
                    digest.update(b"B\0")
            elif entry.is_dir(follow_symlinks=False):
                digest.update(b"D\0")
                walk_tree(child, rel, next_visited)
            else:
                digest.update(b"F" + sha256_regular_file(child).encode("ascii") + b"\0")

    walk_tree(root_path, "", frozenset())
    return digest.hexdigest()


def workspace_package_layout(workspace, platform, lock_flags):
    base = ["cargo", "metadata", "--format-version", "1", "--filter-platform", platform, *lock_flags]
    has_offline = "--offline" in lock_flags or "--frozen" in lock_flags
    attempts = [base] if has_offline else [base + ["--offline"], base]
    last_error = ""
    for command in attempts:
        result = subprocess.run(command, cwd=workspace, capture_output=True, text=True)
        if result.returncode == 0:
            meta = json.loads(result.stdout)
            ws_ids = set(meta.get("workspace_members", []))
            members = sorted({
                f"{pkg['name']}@{pkg['version']}"
                for pkg in meta.get("packages", [])
                if pkg["id"] in ws_ids
            })
            external_paths = {}
            for pkg in meta.get("packages", []):
                if pkg.get("source") is None and pkg["id"] not in ws_ids:
                    key = f"{pkg['name']}@{pkg['version']}"
                    external_paths[key] = str(Path(pkg["manifest_path"]).parent)
            return members, external_paths
        last_error = result.stderr.strip()
        if "--locked" in lock_flags and "lock file" in last_error.lower():
            break
    raise ValueError(f"无法解析 Cargo workspace 元数据：{last_error}")


def shared_slot_identity(workspace, rustc_text, host, target_triples):
    repo_id = git_output(workspace, "rev-parse", "--path-format=absolute", "--git-common-dir") or str(workspace)
    lock_file = workspace / "Cargo.lock"
    manifest_hash = sha256_regular_file(lock_file) if lock_file.is_file() else sha256_regular_file(workspace / "Cargo.toml")
    payload = json.dumps([repo_id, rustc_text, manifest_hash, target_triples], separators=(",", ":")).encode("utf-8")
    slot_key = hashlib.sha256(payload).hexdigest()[:20]
    return {
        "slot_key": slot_key,
        "repo_id": repo_id,
        "rustc": rustc_text.splitlines()[0],
        "host": host,
        "lock_sha256": manifest_hash,
        "target_triples": target_triples,
    }


def load_slot_state(record_path):
    if record_path.is_symlink() or not record_path.is_file():
        return {}
    try:
        data = json.loads(record_path.read_text())
        return data if isinstance(data, dict) else {}
    except (OSError, json.JSONDecodeError):
        return {}


def write_slot_state(record_path, state):
    tmp = record_path.with_suffix(".json.tmp")
    if tmp.is_symlink():
        raise ValueError(f"共享槽临时元数据不能是符号链接：{tmp}")
    flags = os.O_WRONLY | os.O_CREAT | os.O_TRUNC | getattr(os, "O_NOFOLLOW", 0)
    fd = os.open(tmp, flags, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as stream:
        stream.write(json.dumps(state, ensure_ascii=False, indent=2) + "\n")
    tmp.replace(record_path)


@contextmanager
def acquire_global_shared_lock(shared_root, blocking=True):
    if shared_root.is_symlink():
        raise ValueError(f"共享缓存根目录不能是符号链接：{shared_root}")
    shared_root.mkdir(parents=True, exist_ok=True)
    if shared_root.resolve() != shared_root:
        raise ValueError("共享缓存根目录不能通过符号链接指向其他位置")
    lock_path = shared_root / "global.lock"
    if lock_path.is_symlink():
        raise ValueError("全局构建锁不能是符号链接")
    with lock_path.open("a+") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            if not blocking:
                raise ValueError("当前有其他共享构建正在运行，稍后重试") from None
            print(f"等待其他 worktree 的共享构建完成：{lock_path}", file=sys.stderr, flush=True)
            fcntl.flock(lock, fcntl.LOCK_EX)
        yield lock.fileno()


def discover_clean_targets(target, explicit_triples):
    # 同时覆盖 host 布局、显式 --target 及 .cargo/config.toml 等在 target/ 下实际生成的 <triple> 目录。
    triples = list(explicit_triples)
    if target.is_dir():
        for lock_file in sorted(target.glob("*/*/.cargo-lock")):
            triple = lock_file.parent.parent.name
            if triple not in triples:
                triples.append(triple)
    return [None, *triples] if not explicit_triples else triples


def run_clean_cmd(cmd, workspace, target, leases, error_label):
    code = cargo_process(cmd, workspace, target, leases)
    if code >= 128:
        raise SignalInterrupted(code)
    if code != 0:
        raise ValueError(f"{error_label}（退出码 {code}）")


def clean_shared_packages(workspace, target, leases, clean_workspace, workspace_members,
        dirty_ext_deps, explicit_triples, lock_flags):
    cargo_ver = cargo_version_tuple(workspace)
    manifest = str(workspace / "Cargo.toml")
    target_scopes = discover_clean_targets(target, explicit_triples)
    for triple in target_scopes:
        extra = [*lock_flags, *(["--target", triple] if triple else [])]
        if clean_workspace:
            if cargo_ver >= (1, 93):
                cmd = ["cargo", "clean", "--workspace", "--manifest-path", manifest,
                    "--target-dir", str(target), *extra]
                run_clean_cmd(cmd, workspace, target, leases, "切换 worktree 清理 workspace 产物失败")
            elif workspace_members:
                cmd = ["cargo", "clean", "--manifest-path", manifest, "--target-dir", str(target), *extra]
                for spec in workspace_members:
                    cmd.extend(["-p", spec])
                run_clean_cmd(cmd, workspace, target, leases, "切换 worktree 逐成员清理产物失败")
        if dirty_ext_deps:
            cmd = ["cargo", "clean", "--manifest-path", manifest, "--target-dir", str(target), *extra]
            for spec in sorted(dirty_ext_deps):
                cmd.extend(["-p", spec])
            run_clean_cmd(cmd, workspace, target, leases, "清理变更的本地路径依赖失败")


def directory_size_bytes(path):
    total = 0
    if not path.exists():
        return 0
    for parent, _, files in os.walk(path, followlinks=False):
        for name in files:
            child = Path(parent) / name
            try:
                total += child.lstat().st_size
            except OSError:
                pass
    return total


def format_size(num_bytes):
    units = ("B", "KiB", "MiB", "GiB", "TiB")
    value = float(num_bytes)
    for unit in units:
        if value < 1024.0 or unit == units[-1]:
            return f"{value:.2f} {unit}" if unit != "B" else f"{int(value)} B"
        value /= 1024.0
    return f"{num_bytes} B"


def remove_slot_directory(slot_dir, apply):
    lock_path = slot_dir / "slot.lock"
    target = slot_dir / "target"
    cleaning = slot_dir / "cleaning"
    record = slot_dir / "slot.json"
    record_tmp = slot_dir / "slot.json.tmp"
    if any(p.is_symlink() for p in (slot_dir, lock_path, target, cleaning, record, record_tmp)):
        return False, f"跳过符号链接异常槽位 {slot_dir.name}"
    size = directory_size_bytes(target) + directory_size_bytes(cleaning)
    if not apply:
        kind = "半回收共享槽" if cleaning.exists() and not target.exists() else "共享槽"
        return True, f"可回收{kind} {slot_dir.name}（约 {format_size(size)}）"
    try:
        lock_path.touch(exist_ok=True)
        with lock_path.open("r+") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                return False, f"跳过忙碌共享槽 {slot_dir.name}"
            if cleaning.exists() and target.exists():
                return False, f"跳过暂存异常共享槽 {slot_dir.name}"
            active_target = cleaning if cleaning.exists() else target
            if active_target.exists():
                validate_output_layout(active_target)
                with quiet_target(active_target):
                    if active_target != cleaning:
                        active_target.rename(cleaning)
                    shutil.rmtree(cleaning)
            for meta in (record, record_tmp):
                if meta.exists() or meta.is_symlink():
                    meta.unlink()
        try:
            lock_path.unlink(missing_ok=True)
            slot_dir.rmdir()
        except OSError:
            pass
    except (ValueError, OSError, subprocess.TimeoutExpired) as error:
        return False, f"跳过无法安全回收的共享槽 {slot_dir.name}（{error}）"
    return True, f"已回收共享槽 {slot_dir.name}（释放约 {format_size(size)}）"


def list_shared_slots(shared_root):
    if not shared_root.is_dir():
        return [], []
    active = []
    half_cleaned = []
    for entry in sorted(shared_root.iterdir()):
        if not entry.is_dir() or entry.is_symlink():
            continue
        record = entry / "slot.json"
        target = entry / "target"
        cleaning = entry / "cleaning"
        if record.is_symlink():
            continue
        if cleaning.exists() and not target.exists():
            half_cleaned.append(entry)
            continue
        if not record.is_file() and not target.exists() and not cleaning.exists():
            continue
        state = load_slot_state(record)
        last_used = state.get("last_used_at")
        if not isinstance(last_used, (int, float)):
            try:
                last_used = entry.stat().st_mtime
            except OSError:
                last_used = 0.0
        active.append((float(last_used), entry))
    active.sort(key=lambda item: item[0], reverse=True)
    return active, half_cleaned


def evict_excess_shared_slots(shared_root, max_slots, protected_slot=None, apply=True):
    active, half_cleaned = list_shared_slots(shared_root)
    messages = []
    # 半回收残槽无视 max_slots 优先续清，避免槽位陷入无法恢复的 cleaning 死锁。
    for slot_dir in half_cleaned:
        _, message = remove_slot_directory(slot_dir, apply=apply)
        messages.append(message)
    candidates = [slot_dir for _, slot_dir in active if slot_dir != protected_slot]
    remaining_budget = max(0, max_slots - (1 if protected_slot else 0))
    for slot_dir in candidates[remaining_budget:]:
        _, message = remove_slot_directory(slot_dir, apply=apply)
        messages.append(message)
    return messages


def run_shared(workspace, arguments):
    arguments = validate_cargo_arguments(arguments)
    cargo_options = arguments[:arguments.index("--")] if "--" in arguments else arguments
    cache = resolve_cache_root(workspace)
    shared_root = cache / "shared"
    max_slots = parse_slot_limit()
    lock_flags = lock_flags_from_options(cargo_options)

    with acquire_global_shared_lock(shared_root, blocking=True) as global_lease:
        rustc_text, host = rustc_info(workspace)
        target_triples = extract_target_triples(cargo_options, host)
        platform = target_triples[0] if target_triples else host
        workspace_members, external_paths = workspace_package_layout(workspace, platform, lock_flags)
        identity = shared_slot_identity(workspace, rustc_text, host, target_triples)
        vendor_hashes = {key: directory_content_hash(path) for key, path in sorted(external_paths.items())}
        current_head = git_output(workspace, "rev-parse", "HEAD")

        slot_dir = shared_root / identity["slot_key"]
        if slot_dir.is_symlink():
            raise ValueError(f"共享槽目录不能是符号链接：{slot_dir}")
        slot_dir.mkdir(parents=True, exist_ok=True)
        if slot_dir.resolve() != slot_dir:
            raise ValueError("共享槽目录不能通过符号链接指向其他位置")
        record_path = slot_dir / "slot.json"
        record_tmp = slot_dir / "slot.json.tmp"
        target = slot_dir / "target"
        cleaning = slot_dir / "cleaning"
        lock_path = slot_dir / "slot.lock"
        if any(p.is_symlink() for p in (record_path, record_tmp, target, cleaning, lock_path)):
            raise ValueError("共享槽元数据、锁和 target 都不能是符号链接")
        if cleaning.exists():
            raise ValueError("该共享槽上次回收尚未结束，请先运行 gc --apply")

        with lock_path.open("a+") as slot_lock:
            try:
                fcntl.flock(slot_lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise ValueError("该共享槽仍有残留构建进程占用，请等待其退出后重试") from None

            validate_output_layout(target)
            state = load_slot_state(record_path)
            has_existing_target = target.exists()
            same_workspace = state.get("last_workspace") == str(workspace)
            same_head = state.get("last_head") == current_head
            prior_dirty = bool(state.get("in_progress")) or not state
            needs_ws_clean = has_existing_target and (prior_dirty or not same_workspace or not same_head)

            prev_vendor_hashes = state.get("vendor_hashes") if isinstance(state.get("vendor_hashes"), dict) else {}
            dirty_ext_deps = []
            if has_existing_target:
                for key, digest in vendor_hashes.items():
                    if prior_dirty or prev_vendor_hashes.get(key) != digest:
                        dirty_ext_deps.append(key)

            leases = (global_lease, slot_lock.fileno())
            if needs_ws_clean or dirty_ext_deps:
                # 清理前先标脏，避免中断后残留半清理产物导致下次假通过。
                dirty_state = {
                    "slot_key": identity["slot_key"],
                    "repo_id": identity["repo_id"],
                    "rustc": identity["rustc"],
                    "lock_sha256": identity["lock_sha256"],
                    "target_triples": target_triples,
                    "in_progress": True,
                    "last_used_at": time.time(),
                }
                write_slot_state(record_path, dirty_state)
                try:
                    clean_shared_packages(workspace, target, leases, needs_ws_clean, workspace_members,
                        dirty_ext_deps, target_triples, lock_flags)
                except SignalInterrupted as interrupted:
                    return interrupted.exit_code

            ready_state = {
                "slot_key": identity["slot_key"],
                "repo_id": identity["repo_id"],
                "rustc": identity["rustc"],
                "lock_sha256": identity["lock_sha256"],
                "target_triples": target_triples,
                "last_workspace": str(workspace),
                "last_head": current_head,
                "vendor_hashes": vendor_hashes,
                "in_progress": False,
                "last_used_at": time.time(),
            }
            write_slot_state(record_path, ready_state)

            print(f"共享构建槽：{target}", flush=True)
            exit_code = cargo_process(
                ["cargo", arguments[0], "--target-dir", str(target), *arguments[1:]],
                workspace,
                target,
                leases,
            )
            if exit_code >= 128:
                return exit_code
            ready_state["last_used_at"] = time.time()
            write_slot_state(record_path, ready_state)

        for msg in evict_excess_shared_slots(shared_root, max_slots, protected_slot=slot_dir, apply=True):
            print(msg, flush=True)
        return exit_code


def gc_orphan_tasks(cache, apply):
    messages = []
    if not cache.is_dir():
        return messages
    for namespace_dir in sorted(cache.iterdir()):
        if not namespace_dir.is_dir() or namespace_dir.is_symlink() or namespace_dir.name == "shared":
            continue
        for task_dir in sorted(namespace_dir.iterdir()):
            if not task_dir.is_dir() or task_dir.is_symlink():
                continue
            record = task_dir / "task.json"
            target = task_dir / "target"
            cleaning = task_dir / "cleaning"
            lock_path = task_dir / "task.lock"
            if any(p.is_symlink() for p in (record, target, cleaning, lock_path)):
                continue
            if not record.is_file() or not lock_path.is_file() or (not target.exists() and not cleaning.exists()):
                continue
            if cleaning.exists() and target.exists():
                messages.append(f"跳过暂存异常孤儿任务 {task_dir.name}")
                continue
            try:
                owner = json.loads(record.read_text())
            except (OSError, json.JSONDecodeError):
                continue
            if not isinstance(owner, dict):
                continue
            owner_ws = owner.get("workspace")
            owner_task = owner.get("task")
            if not isinstance(owner_ws, str) or owner_task != task_dir.name:
                continue
            owner_path = Path(owner_ws)
            expected_ns = hashlib.sha256(os.fsencode(owner_ws)).hexdigest()[:16]
            if not owner_path.is_absolute() or expected_ns != namespace_dir.name or owner_path.exists():
                continue
            size = directory_size_bytes(target) + directory_size_bytes(cleaning)
            if not apply:
                messages.append(f"可回收孤儿任务缓存 {task_dir.name}（原工作树已删除：{owner_ws}，约 {format_size(size)}）")
                continue
            try:
                with lock_path.open("r+") as lock:
                    try:
                        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    except BlockingIOError:
                        messages.append(f"跳过忙碌孤儿任务 {task_dir.name}")
                        continue
                    active = cleaning if cleaning.exists() else target
                    if active.exists():
                        validate_output_layout(active)
                        with quiet_target(active):
                            if active != cleaning:
                                active.rename(cleaning)
                            shutil.rmtree(cleaning)
                        messages.append(f"已回收孤儿任务缓存 {task_dir.name}（释放约 {format_size(size)}）")
            except (ValueError, OSError, subprocess.TimeoutExpired) as error:
                messages.append(f"跳过无法安全回收的孤儿任务 {task_dir.name}（{error}）")
    return messages


def run_gc(workspace, max_slots, apply):
    cache = resolve_cache_root(workspace)
    shared_root = cache / "shared"
    limit = parse_slot_limit(max_slots)
    messages = []
    if shared_root.exists() or shared_root.is_symlink():
        if shared_root.is_symlink():
            raise ValueError(f"共享缓存根目录不能是符号链接：{shared_root}")
        try:
            with acquire_global_shared_lock(shared_root, blocking=False):
                messages.extend(evict_excess_shared_slots(shared_root, limit, protected_slot=None, apply=apply))
        except ValueError as error:
            if apply:
                raise
            messages.append(f"共享构建进行中，暂跳过共享槽预览（{error}）")
    messages.extend(gc_orphan_tasks(cache, apply=apply))
    if not messages:
        print("没有需要回收的超额共享槽或孤儿任务缓存")
    else:
        prefix = "已执行回收" if apply else "仅预览（加 --apply 执行回收）"
        print(prefix)
        for line in messages:
            print(f"- {line}")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workspace", type=Path, default=Path(__file__).resolve().parents[1])
    commands = parser.add_subparsers(dest="command", required=True)
    run_cmd = commands.add_parser("run", help="在专属外置 target 中运行 Cargo，不自动清理")
    run_cmd.add_argument("task")
    run_cmd.add_argument("arguments", nargs=argparse.REMAINDER)
    finish_cmd = commands.add_parser("finish", help="任务验收结束后回收；默认仅预览")
    finish_cmd.add_argument("task")
    finish_cmd.add_argument("--apply", action="store_true", help="显式调用 cargo clean 删除该任务缓存")
    shared_cmd = commands.add_parser("shared", help="在串行共享构建槽中运行 Cargo（切 worktree 自动清 workspace 防假通过）")
    shared_cmd.add_argument("arguments", nargs=argparse.REMAINDER)
    gc_cmd = commands.add_parser("gc", help="回收超额共享槽及已删 worktree 的孤儿任务缓存；默认仅预览")
    gc_cmd.add_argument("--max-slots", type=int, default=None, help="最多保留的共享槽数量（默认 2）")
    gc_cmd.add_argument("--apply", action="store_true", help="显式执行回收")
    args = parser.parse_args()
    try:
        workspace = args.workspace.resolve(strict=True)
        if not (workspace / "Cargo.toml").is_file():
            raise ValueError("工作树根目录缺少 Cargo.toml")
        if args.command == "run":
            return run_task(workspace, task_directory(workspace, args.task), args.arguments)
        if args.command == "finish":
            return finish_task(workspace, task_directory(workspace, args.task), args.apply)
        if args.command == "shared":
            return run_shared(workspace, args.arguments)
        return run_gc(workspace, args.max_slots, args.apply)
    except (ValueError, OSError, subprocess.TimeoutExpired) as error:
        print(f"任务缓存操作失败：{error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
