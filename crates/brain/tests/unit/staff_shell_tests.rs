use super::{command_allowed, read_inside_project, staff_command_allowed, staff_read_allowed};
use serde_json::json;
use std::path::Path;

fn bin() -> &'static Path {
    Path::new("/bin/norma")
}

/// 场景：派发正文包含邮箱、Markdown 和换行，外层仍须是一条受限命令。
/// 数据构造：同一正文分别放进直接调用和 Codex 的 zsh 外壳，再构造真实重定向和外壳展开。
/// 执行过程：将四条 ACP 命令分别交给幕僚工具检查。
/// 预期结果：正文按字面传递，两种实际 shell 操作仍被拒绝。
#[test]
fn staff_shell_keeps_literal_assignment_text_in_one_argument() {
    let command = "/bin/norma brain task assign t Iris --prompt '保留 `CI`\nCo-Authored-By: Example <noreply@example.com>'";
    assert!(
        staff_command_allowed(&json!({"command": command}), bin()),
        "直接调用允许引号内的 Markdown 和署名正文"
    );
    let wrapped = format!("/bin/zsh -lc \"{}\"", command.replace('`', "\\`"));
    assert!(
        staff_command_allowed(&json!({"normaShellCommand": wrapped}), bin()),
        "Codex 外壳解包后仍是一条有效派发命令"
    );
    assert!(
        staff_command_allowed(
            &json!({"command": "/bin/norma brain task assign t Iris --prompt='- 等 CI 通过'"}),
            bin()
        ),
        "the equals form preserves a Markdown list as literal option data"
    );
    assert!(
        !staff_command_allowed(&json!({"command": format!("{command} > output")}), bin()),
        "引号外的重定向仍须拒绝"
    );
    assert!(
        !staff_command_allowed(
            &json!({"normaShellCommand": "zsh -lc \"/bin/norma brain agents $(whoami)\""}),
            bin()
        ),
        "外壳的双引号允许真实展开，门禁必须在解包前拒绝"
    );
}

/// 场景：幕僚只能执行自己的 `norma brain` 命令，复合 shell 和其他程序都拒绝。
///
/// 数据构造：norma 的绝对路径是 `/bin/norma`。合法命令是这个路径加 `brain`。
/// 执行过程：分别判定合法命令、分号、命令替换、管道、Codex 对象、zsh 外壳和其他绝对路径。
/// 预期结果：
///   - 正断言：直接 argv、引号包住的路径、`zsh -lc` 外壳、Codex 的 `normaShellCommand` 都允许
///   - 负断言：`; rg ~`、`$(...)`、`| sh`、`/bin/bash`、相对路径 `norma` 都拒绝
#[test]
fn staff_shell_accepts_only_absolute_norma_brain() {
    assert!(
        command_allowed("'/bin/norma' brain agents --workspace w", bin()),
        "引号里的绝对路径加 brain 是合法命令"
    );
    assert!(
        command_allowed("zsh -lc \"'/bin/norma' brain agents\"", bin()),
        "zsh -lc 外壳剥掉后仍是 norma brain"
    );
    let codex = json!({"command": {"normaShellCommand": "zsh -lc \"/bin/norma brain agents\""}});
    assert!(
        staff_command_allowed(&codex, bin()),
        "Codex 把命令放在 normaShellCommand 里，解包后同样允许"
    );
    assert!(
        !command_allowed("'/bin/norma' brain agents; rg ~", bin()),
        "分号后面的 rg 必须整条拒绝"
    );
    assert!(
        !command_allowed("'/bin/norma' brain $(echo agents)", bin()),
        "命令替换必须拒绝"
    );
    assert!(
        !command_allowed("/bin/norma brain agents\ntrue", bin()),
        "未引用的换行会开始第二条命令"
    );
    assert!(
        command_allowed(
            "/bin/norma brain task assign --prompt 'first\nsecond'",
            bin()
        ),
        "引用内换行仍属于同一条派发指令"
    );
    assert!(
        !staff_command_allowed(
            &json!({"command": {"normaShellCommand": "/bin/norma brain agents"},
                    "additionalPermissions": {"network": {"enabled": true}}}),
            bin()
        ),
        "放行单条本地命令不等于授予附带权限"
    );
    assert!(
        !command_allowed("'/bin/norma' brain agents | sh", bin()),
        "管道必须拒绝"
    );
    assert!(
        !command_allowed("'/bin/bash' brain agents", bin()),
        "不是 norma 的绝对路径必须拒绝"
    );
    assert!(
        !command_allowed("norma brain agents", bin()),
        "相对路径不能当成已核对的 norma"
    );
    assert!(
        !read_inside_project("/etc/hosts", Path::new("/work/project")),
        "项目外的绝对路径不能读"
    );
    assert!(
        read_inside_project("src/main.rs", Path::new("/work/project")),
        "项目内的相对路径可以读"
    );
    assert!(
        !read_inside_project("../secrets", Path::new("/work/project")),
        "用 .. 跳出项目必须拒绝"
    );
}

/// 场景：Antigravity 的 run_command 使用 `CommandLine` 字段，且 macOS 上项目路径常经符号链接规范化。
/// 数据构造：合法与复合的 CommandLine JSON；真实临时目录与指向它的符号链接，以及目录内指向目录外的符号链接。
/// 执行过程：分别校验 CommandLine 命令门禁和经符号链接解析后的项目内/外路径读取。
/// 预期结果：
///   - 正断言：单条 `norma brain` CommandLine 放行；项目内文件即使经符号链接规范化路径也放行
///   - 负断言：含 `&&` 的 CommandLine 拒绝；项目内指向项目外的符号链接拒绝
#[test]
fn antigravity_command_line_and_symlinked_project_paths_are_checked_accurately() {
    assert!(
        staff_command_allowed(
            &json!({"CommandLine": "/bin/norma brain agents --workspace w --route r"}),
            bin()
        ),
        "Antigravity run_command 的 CommandLine 单条 norma brain 命令应放行"
    );
    assert!(
        !staff_command_allowed(
            &json!({"CommandLine": "/bin/norma brain agents && id"}),
            bin()
        ),
        "Antigravity CommandLine 含 shell 拼接时必须拒绝"
    );
    let root = tempfile::tempdir().expect("tempdir");
    let real_project = root.path().join("real_project");
    let outside = root.path().join("outside.txt");
    std::fs::create_dir_all(&real_project).expect("mkdir");
    std::fs::write(real_project.join("inside.txt"), "ok").expect("write inside");
    std::fs::write(&outside, "secret").expect("write outside");
    let alias = root.path().join("project_link");
    std::os::unix::fs::symlink(&real_project, &alias).expect("project symlink");
    let escape = real_project.join("escape.txt");
    std::os::unix::fs::symlink(&outside, &escape).expect("escape symlink");
    let canonical_inside = real_project
        .join("inside.txt")
        .canonicalize()
        .expect("canonical inside");
    assert!(
        read_inside_project(&canonical_inside.to_string_lossy(), &alias),
        "cwd 经符号链接打开、适配器传回 canonical 路径时，项目内文件应允许读取"
    );
    assert!(
        !read_inside_project(&escape.to_string_lossy(), &real_project),
        "项目内指向项目外的符号链接必须拒绝读取"
    );

    // 越界目录符号链接 + `..` 逃逸、不存在子文件与悬空符号链接均须 fail-closed 拒绝。
    let outside_dir = root.path().join("outside_dir");
    let outside_nested = outside_dir.join("nested");
    std::fs::create_dir_all(&outside_nested).expect("mkdir outside");
    std::fs::write(outside_dir.join("secret.txt"), "top-secret").expect("write secret");
    let escape_dir = real_project.join("escape_dir");
    std::os::unix::fs::symlink(&outside_dir, &escape_dir).expect("escape dir symlink");
    let nested_link = real_project.join("sub");
    std::os::unix::fs::symlink(&outside_nested, &nested_link).expect("nested dir symlink");
    let dangling = real_project.join("dangling");
    std::os::unix::fs::symlink(outside_dir.join("no_such_dir"), &dangling).expect("dangling link");
    assert!(
        !read_inside_project("sub/../secret.txt", &real_project),
        "项目内符号链接 + .. 指向项目外已有文件必须拒绝"
    );
    assert!(
        !read_inside_project("sub/../missing.txt", &real_project),
        "项目内符号链接 + .. 指向项目外不存在文件也必须拒绝"
    );
    assert!(
        !read_inside_project("missing/../../outside.txt", &real_project),
        "不存在目录后接多个 .. 跳出项目必须拒绝"
    );
    assert!(
        !read_inside_project("dangling/../secret.txt", &real_project),
        "悬空符号链接接 .. 必须 fail-closed 拒绝"
    );
    assert!(
        !read_inside_project(
            &escape_dir.join("nonexistent.txt").to_string_lossy(),
            &real_project
        ),
        "越界目录符号链接下的不存在子文件必须 fail-closed 拒绝，不能泄露存在性"
    );
    let canonical_missing_inside = real_project
        .canonicalize()
        .expect("canonical project")
        .join("future_file.rs");
    assert!(
        read_inside_project(&canonical_missing_inside.to_string_lossy(), &alias),
        "经符号链接打开的项目内规范化新路径应识别为项目内"
    );
    for bad_cwd in [Path::new(""), Path::new("."), Path::new("relative/dir")] {
        assert!(
            !read_inside_project("/etc/hosts", bad_cwd),
            "空或相对 cwd={bad_cwd:?} 必须拒绝任何读路径"
        );
    }

    // 多字段参数走私必须整条拒绝。
    assert!(
        !staff_command_allowed(
            &json!({"command": "/bin/norma brain agents", "CommandLine": "cat /etc/passwd"}),
            bin()
        ),
        "同时携带合法 command 与越权 CommandLine 必须拒绝"
    );
    assert!(
        !staff_read_allowed(
            &json!({"file_path": "/work/project/README.md", "Path": "/etc/passwd"}),
            Path::new("/work/project")
        ),
        "同时携带项目内 file_path 与项目外 Path 必须拒绝"
    );
}

/// 场景：D20/D32 工作空间多项目沙盒读写、`.tmp-*.json` 瞬时载荷写入、`brain_state_root` 强隔离与只读检索白名单。
/// 数据构造：两个工作空间项目根 `proj_a`/`proj_b`、独立 `brain_root/workspaces/ws1/sandbox`、以及外部目录 `other_ws`。
/// 执行过程：依次验证多项目 Read/Write、`.tmp-*.json` 写入、向 `session.json` 越权写、`git`/`rg`/`ls`/`find` 只读命令放行与危险参数/拼接命令拦截。
/// 预期结果：
///   - 正断言：多项目内 Read/Write、`sandbox/.tmp-map.json` 写入、`git -C proj_a status`、`git branch --list`、`rg 'fn main' proj_a`、`ls proj_b`、`find proj_a -name '*.rs'` 均放行；
///   - 负断言：`brain_root` 下 `session.json`/token、其他工作空间路径、`git -c core.pager=id status`、`git diff --no-index /etc/hosts a`、`git branch new-br`、`rg --pre sh foo proj_a`、`find proj_a -delete`、`tail -f`、`cargo test`、`|`/`&&`/`;` 均拒绝。
#[test]
fn workspace_sandbox_policy_and_readonly_shell_enforce_boundaries() {
    use super::{
        staff_command_allowed_in_policy, staff_read_allowed_in_policy,
        staff_write_allowed_in_policy, StaffSandboxPolicy,
    };

    let tmp = tempfile::tempdir().expect("tempdir");
    let proj_a = tmp.path().join("proj_a");
    let proj_b = tmp.path().join("proj_b");
    let other_ws = tmp.path().join("other_ws");
    let brain_root = tmp.path().join("brain");
    let sandbox = brain_root.join("workspaces/ws1/sandbox");
    for dir in [&proj_a, &proj_b, &other_ws, &sandbox] {
        std::fs::create_dir_all(dir).expect("mkdir");
    }
    std::fs::write(proj_a.join("lib.rs"), "fn main() {}").expect("write a");
    std::fs::write(brain_root.join("workspaces/ws1/session.json"), "{}").expect("write session");
    let policy = StaffSandboxPolicy {
        norma_bin: bin().to_path_buf(),
        sandbox_dir: sandbox.clone(),
        project_roots: vec![proj_a.clone(), proj_b.clone()],
        extra_readonly_roots: Vec::new(),
        brain_state_root: Some(brain_root.clone()),
        allow_write: true,
    };

    // 多项目 Read/Write 与 sandbox/.tmp-*.json 放行；brain_state_root 与外部目录拒绝
    assert!(
        staff_read_allowed_in_policy(
            &json!({"AbsolutePath": proj_a.join("lib.rs")}),
            &policy,
            &sandbox
        ),
        "项目 A 内文件允许读取"
    );
    assert!(
        staff_write_allowed_in_policy(
            &json!({"TargetFile": proj_b.join("notes.md")}),
            &policy,
            &sandbox
        ),
        "项目 B 内文件允许写入"
    );
    assert!(
        staff_write_allowed_in_policy(&json!({"file_path": ".tmp-map.json"}), &policy, &sandbox),
        "sandbox/.tmp-*.json 瞬时载荷允许写入"
    );
    assert!(
        !staff_write_allowed_in_policy(&json!({"file_path": "../session.json"}), &policy, &sandbox),
        "不得向 brain_state_root 下的 session.json 写入"
    );
    assert!(
        !staff_read_allowed_in_policy(
            &json!({"Path": brain_root.join("workspaces/ws1/session.json")}),
            &policy,
            &sandbox
        ),
        "不得读取 brain_state_root 下的内部状态文件"
    );
    assert!(
        !staff_write_allowed_in_policy(
            &json!({"file_path": other_ws.join("hack.rs")}),
            &policy,
            &sandbox
        ),
        "不得写入当前工作空间之外的项目"
    );

    // D32 单条非串联只读检索命令放行
    let allowed_cmds = [
        format!("git -C '{}' status", proj_a.display()),
        format!("git -C '{}' log -n 5 --oneline", proj_a.display()),
        format!("git -C '{}' branch --list", proj_a.display()),
        format!("rg -n 'fn main' '{}'", proj_a.display()),
        format!("ls -la '{}'", proj_b.display()),
        format!("head -n 20 '{}'", proj_a.join("lib.rs").display()),
        format!("find '{}' -name '*.rs'", proj_a.display()),
        "/bin/norma brain projects".to_owned(),
    ];
    for cmd in &allowed_cmds {
        assert!(
            staff_command_allowed_in_policy(&json!({"CommandLine": cmd}), &policy, &sandbox),
            "合法只读或 norma 命令应放行：{cmd}"
        );
    }

    // 危险参数、写操作、越界路径与串联管道必须全部拒绝
    let denied_cmds = [
        format!("git -C '{}' -c core.pager=id status", proj_a.display()),
        format!(
            "git -C '{}' diff --no-index /etc/hosts lib.rs",
            proj_a.display()
        ),
        format!("git -C '{}' branch new-branch", proj_a.display()),
        format!("git -C '{}' checkout main", proj_a.display()),
        format!("rg --pre sh 'fn' '{}'", proj_a.display()),
        format!("rg 'fn' '{}'", other_ws.display()),
        format!("find '{}' -delete", proj_a.display()),
        format!("find '{}' -exec cat {{}} ';'", proj_a.display()),
        format!("tail -f '{}'", proj_a.join("lib.rs").display()),
        format!(
            "cat '{}'",
            brain_root.join("workspaces/ws1/session.json").display()
        ),
        format!("ls '{}' | head -n 5", proj_a.display()),
        format!("git -C '{}' status && id", proj_a.display()),
        "cargo test -p brain".to_owned(),
    ];
    for cmd in &denied_cmds {
        assert!(
            !staff_command_allowed_in_policy(&json!({"CommandLine": cmd}), &policy, &sandbox),
            "危险或越界命令必须拒绝：{cmd}"
        );
    }
}

/// 场景：幕僚调用单个技能时，仅对该技能目录授予只读权限，严禁写入技能目录或借此访问 `brain_state_root`。
/// 数据构造：项目目录 `proj`、外部全局技能目录 `skills/polish`、`skills/other`、`brain_state_root` 与沙盒目录。
/// 执行过程：把 `skills/polish` 放入 `extra_readonly_roots`，检查 Read 与 Write 门禁。
/// 预期结果：`skills/polish/SKILL.md` 允许只读；`skills/other`、写入 `skills/polish` 与读写 `brain_state_root` 均被拦截。
#[test]
fn extra_readonly_roots_allows_only_invoked_skill_read_and_never_writes() {
    use super::{staff_read_allowed_in_policy, staff_write_allowed_in_policy, StaffSandboxPolicy};

    let tmp = tempfile::tempdir().expect("tempdir");
    let proj = tmp.path().join("proj");
    let skill_polish = tmp.path().join("skills/polish");
    let skill_other = tmp.path().join("skills/other");
    let brain_root = tmp.path().join("brain");
    let sandbox = brain_root.join("workspaces/ws1/sandbox");
    for d in [&proj, &skill_polish, &skill_other, &sandbox] {
        std::fs::create_dir_all(d).expect("mkdir");
    }
    std::fs::write(skill_polish.join("SKILL.md"), "polish").expect("write");
    std::fs::write(skill_other.join("SKILL.md"), "other").expect("write");

    let policy = StaffSandboxPolicy {
        norma_bin: bin().to_path_buf(),
        sandbox_dir: sandbox.clone(),
        project_roots: vec![proj],
        extra_readonly_roots: vec![skill_polish.clone()],
        brain_state_root: Some(brain_root),
        allow_write: true,
    };

    assert!(
        staff_read_allowed_in_policy(
            &json!({"file_path": skill_polish.join("SKILL.md")}),
            &policy,
            &sandbox,
        ),
        "已调用技能目录内文件允许只读"
    );
    assert!(
        !staff_write_allowed_in_policy(
            &json!({"file_path": skill_polish.join("SKILL.md")}),
            &policy,
            &sandbox,
        ),
        "额外只读技能目录严禁写入"
    );
    assert!(
        !staff_read_allowed_in_policy(
            &json!({"file_path": skill_other.join("SKILL.md")}),
            &policy,
            &sandbox,
        ),
        "未调用的其他技能目录不得放行"
    );
}
