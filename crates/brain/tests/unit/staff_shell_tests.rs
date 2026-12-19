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
