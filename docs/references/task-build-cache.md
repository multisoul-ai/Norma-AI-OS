# 多 Worktree 串行共享缓存与临时任务构建缓存

`scripts/task-build-cache.py` 统一管理外置 Cargo 构建缓存，避免多个 Git worktree 各自生成数 GB 本地 `target/` 耗尽磁盘。主开发需要运行真实桌面 E2E 时，继续使用该工作树的固定 `target/`。脚本依赖 Python 3、Cargo 和系统 `lsof`，支持 macOS/Linux 文件锁。

## 推荐工作模式（多 Worktree 并行开发）

多个 worktree（或多个 Coding Agent）并行开发时，按“轻重分层 + 重型串行共享”的节奏推进，既遵守 TDD 又不产生多份重复依赖产物：

1. **编辑与零产物静态检查（可并发）**：在各自 worktree 完成代码修改，先跑不产生 `target/` 的检查（`cargo fmt --check`、`scripts/check-max-file-lines.sh`、`scripts/check-no-allow.sh`、`scripts/check-i18n.py`、`scripts/check-resource-lifecycle.py` 等）。
2. **域层纯 Rust TDD（按需聚焦）**：零 GPUI 域层 crate（如 `canvas`、`terminal`、`runtime`、`storage`、`norma`、`asr`、`tts`）可随时通过 `shared` 跑聚焦单测，快速完成红灯→绿灯闭环：
   ```bash
   python3 scripts/task-build-cache.py shared -- test -p runtime --lib <用例名>
   ```
3. **重型检查、构建与提交验证（经 `shared` 串行复用）**：`app`、`ui` 检查/构建及全仓 `clippy` 统一通过 `shared` 排队执行：
   ```bash
   python3 scripts/task-build-cache.py shared -- check -p app
   python3 scripts/task-build-cache.py shared -- test -p ui
   python3 scripts/task-build-cache.py shared -- clippy --workspace --lib --bins -- -D clippy::zombie_processes -D clippy::mem_forget
   ```
4. **定期回收**：用 `gc` 预览并回收超额共享槽（支持 `--max-slots N` 覆盖默认保留数 2）、中断残留的半回收槽与已删除 worktree 的孤儿任务缓存：
   ```bash
   python3 scripts/task-build-cache.py gc
   python3 scripts/task-build-cache.py gc --max-slots 1 --apply
   ```

## `shared` 串行共享槽机制与防假通过护栏

`shared` 将外置共享槽放在 `~/.cache/norma-build/shared/<slot-key>/`（可通过 `NORMA_TASK_CACHE_ROOT` 迁移，必须位于工作树之外且不能是工作树祖先）。

- **按环境隔离分槽**：`slot-key` 由 `git-common-dir`（非 Git 目录回退为当前工作树路径）、`rustc -vV`、`Cargo.lock`（无 lockfile 时取 `Cargo.toml`）与目标三元组（`--target` / `CARGO_BUILD_TARGET`）哈希共同决定。同一仓库、同一工具链、同一依赖锁与目标平台的多个 worktree 共享同一槽位；不同仓库、工具链、依赖锁或目标平台自动分槽，互不污染。
- **全局串行排队**：执行前先获取 `shared/global.lock`，再获取槽位 `slot.lock`。多个 worktree 同时触发 `shared` 时按锁自动串行等待（向 stderr 输出等待提示），避免并发争抢 CPU、锁冲突或磁盘峰值倍增。
- **关闭增量编译**：固定注入 `CARGO_TARGET_DIR`、`CARGO_BUILD_BUILD_DIR` 与 `CARGO_INCREMENTAL=0`，避免 `incremental/` 膨胀。
- **切换工作树防假通过（解决 Cargo #12516）**：
  - 检测到切换 worktree、同一 worktree 切换 `HEAD` 或上次清理中断标脏时，构建前强制清理 workspace 产物（Cargo ≥ 1.93 使用 `cargo clean --workspace`，Cargo < 1.93 自动降级按 `cargo metadata` 逐成员 `cargo clean -p`），只清本项目 crate，保留第三方 crates.io 依赖缓存。
  - 同时对工作区外本地路径依赖（如 `vendor/gpui-*`、`vendor/gpui-component-*`、`vendor/sherpa-onnx-sys-*`）计算源码内容哈希；仅当内容变化时执行 `cargo clean -p <pkg>`，既防止旧 `mtime` 静默假通过，又在未改动 `vendor/` 时保持极速命中。
  - 清理前先将 `slot.json` 标记为 `in_progress = true`，清理失败直接报错中止（fail-closed），绝不带脏产物继续编测。
- **LRU 槽位上限**：默认最多保留最近 **2** 个共享槽（可通过 `NORMA_SHARED_SLOT_LIMIT` 调整），构建完成后自动安全回收超额的空闲旧槽。

### `.githooks/pre-commit` 默认接入

运行 `bash scripts/install-git-hooks.sh` 后，`.githooks/pre-commit` 在提交包含 Rust 改动时默认经 `python3 scripts/task-build-cache.py shared -- clippy ...` 执行检查，不再在每个 worktree 根目录生成数 GB 本地 `target/`。如需临时在当前 worktree 的默认 `target/` 直接运行，可设置：

```bash
NORMA_PRECOMMIT_LOCAL_TARGET=1 git commit ...
```

## 独立临时任务模式（`run` / `finish`）

当某个任务需要**长期保留专属产物或二进制**供多轮人工验收、不希望被其他 worktree 的 `shared` 切槽清理时，使用按任务 ID 隔离的 `run` / `finish`：

```bash
python3 scripts/task-build-cache.py run settings-20261018 -- check -p app
python3 scripts/task-build-cache.py run settings-20261018 -- test -p runtime
```

`run` 和 `shared` 仅接受 `build/check/test/clippy`，并拒绝 `--target-dir`、`--build-dir`、`--manifest-path`（含 `-m`）、`--config`、`-Z`、`-C` 越权覆盖。同一工作树、同一任务 ID 复用缓存；不同工作树的同名任务分开存放于 `~/.cache/norma-build/<工作树路径哈希>/<任务ID>/`（含 `task.json`、`task.lock`、`target/`、`cleaning/`）。

将需要长期保留的程序、日志、截图和报告存到 `target/` 之外（如 `artifacts/<任务ID>/`）。确认验收全部结束后显式回收：

```bash
# 只预览，不删除缓存或改变登记内容。
python3 scripts/task-build-cache.py finish settings-20261018

# 显式声明任务收尾，调用 Cargo 删除该任务的构建产物。
python3 scripts/task-build-cache.py finish settings-20261018 --apply
```

## 安全约束与回收保护

- 无论 `run`、`finish`、`shared` 还是 `gc`，均拒绝任何目录符号链接以及指向缓存目录外的 Cargo 输出/元数据文件链接，仅允许解析后仍在当前缓存目录内的 native 库文件链接（`.a/.dylib/.so`）。
- 回收前会取得对应锁、非阻塞校验 Cargo profile 锁，并用 `lsof` 确认无进程打开缓存文件；无法证明空闲时拒绝删除或跳过。执行删除时先改名为 `cleaning/` 再清理，避免竞态。
- `INT/TERM` 转发给 Cargo 进程组并等待全部孙进程退出；任务锁和共享锁均传递给 Cargo，即使 wrapper 被 `SIGKILL`，存活中的 Cargo 仍持有锁，不会被误判空闲。
- `gc --apply` 仅回收超额的空闲共享槽，以及 `task.json` 所登记原工作树路径已不存在的孤儿任务缓存；不会删除仍存在工作树的活跃任务缓存。

## 真实桌面 E2E 边界

完成 `shared` 或 `run` 校验后，若需要运行真实 macOS 桌面 E2E，先在对应单个工作树中更新其固定使用的程序：

```bash
CARGO_TARGET_DIR="$PWD/target" CARGO_BUILD_BUILD_DIR="$PWD/target" \
  cargo build -p app --target-dir "$PWD/target"
bash scripts/desktop-e2e.sh workspace
```

使用默认开发 features（`production-data` 不接受 E2E 的隔离数据根目录）。以下路径由现有 E2E 入口维护，`task-build-cache.py` 不会接管或清理：

| 内容 | 路径 |
|---|---|
| 被测 App | `target/debug/norma-os` |
| SwiftPM 驱动缓存 | `target/desktop-e2e-spm/` |
| TCC 授权关联的固定 bundle | `target/desktop-workspace-e2e/NormaE2E.app` |
| 日志、截图、SQLite、owned.json | `artifacts/desktop-workspace-e2e/` |

真实 GUI 前置检查、键鼠锁和失败分诊仍按 [desktop-e2e.md](../quality/desktop-e2e.md) 执行。

## 验证脚本

```bash
python3 scripts/test-task-build-cache.py
```

测试使用临时项目与真实 Cargo/Git worktree，覆盖独立任务隔离、回收与中断恢复、共享槽跨 worktree 旧 `mtime` 防假通过、`vendor/` 变更自动重编、全局串行排队、Cargo < 1.93 降级清理、LRU 与 `gc`、`.githooks/pre-commit` 路由及 E2E 路径契约。
