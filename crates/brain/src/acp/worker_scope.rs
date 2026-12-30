//! 只有宿主传入的已确认目标能产生外部授权。复合 Shell 始终走普通项目策略。
use super::worker_shell_lex::parse_shell;
use std::path::Path;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorkerScope {
    pub read_only: bool,
    pub(crate) rework: Option<super::worker_policy::rework::Rework>,
    branch: String,
    pub repository: Option<String>,
    base: Option<String>,
    pr: bool,
    release: Option<String>,
    force: bool,
    document: Option<String>,
    delete: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum External {
    Query,
    Once(String),
}

impl WorkerScope {
    pub fn for_map(map: &norma::protocol::KnowledgeMap) -> Self {
        let mut scope = match map
            .worker_config
            .as_ref()
            .and_then(|cfg| cfg.grant.as_ref())
        {
            Some(grant) if map.execution_approved => Self {
                repository: grant.repository.clone(),
                ..Self::confirmed(&map.id, &grant.confirmed_goal)
            },
            _ => Self {
                read_only: Self::confirmed(&map.id, &map.destination_summary).read_only,
                ..Self::default()
            },
        };
        scope.rework = super::worker_policy::rework::Rework::for_map(map);
        if Self::allows_full_autonomy(map) {
            scope.read_only = false;
        }
        scope
    }
    /// 新派发只认宿主冻结的授权。旧记录缺少标记时，保留原有只读与撤权约束。
    pub fn allows_full_autonomy(map: &norma::protocol::KnowledgeMap) -> bool {
        if !map.execution_approved || map.host_schedule.is_some() || map.delivery.target.is_some() {
            return false;
        }
        let grant = map
            .worker_config
            .as_ref()
            .and_then(|cfg| cfg.grant.as_ref());
        grant.is_none_or(|g| {
            !g.restricted.unwrap_or_else(|| {
                Self::confirmed(&map.id, &g.confirmed_goal).read_only
                    || Self::revokes(&g.confirmed_goal)
            })
        })
    }

    pub fn confirmed(map_id: &str, goal: &str) -> Self {
        let text = goal.trim().trim_end_matches(['。', '.', '！', '!']);
        let lower = text.to_ascii_lowercase();
        let compact = lower.split_whitespace().collect::<String>();
        let has = |words: &[&str]| words.iter().any(|word| compact.contains(word));
        let read_only = text.is_empty()
            || has(&[
                "分析修复方案",
                "查看方案",
                "只看",
                "仅分析",
                "仅查看",
                "只排查",
                "只调研",
                "仅调研",
                "只读",
                "只查",
                "只分析",
                "仅排查",
                "不要改",
                "不要再改",
                "不要再修改",
                "不允许修改",
                "禁止写",
                "不再改",
                "别改",
                "停止修改",
                "不要修改",
                "禁止修改",
                "不改代码",
                "readonly",
                "read-only",
                "donotmodify",
                "donotedit",
                "donotwrite",
                "stopediting",
            ])
            || (has(&[
                "查一下",
                "检查一下",
                "查原因",
                "帮我查",
                "看看",
                "看一下",
                "看下",
                "怎么",
                "解释",
                "howto",
                "explain",
                "查看",
                "分析",
                "排查",
                "调研",
                "为什么",
                "investigate",
                "diagnose",
                "review",
            ]) && !has(&["修复", "修改", "实现", "fix", "implement"]));
        let mut scope = Self {
            read_only,
            ..Default::default()
        };
        if !valid_name(map_id)
            || Self::revokes(text)
            || has(&[
                "禁止",
                "不要",
                "不",
                "不可",
                "勿",
                "拒绝",
                "仅",
                "只",
                "无需",
                "不允许",
                "取消",
                "撤销",
                "暂不",
                "不提交",
                "不推",
                "不发",
                "不提",
                "别",
                "示例",
                "例如",
                "假设",
                "讨论",
                "是否",
                "如何",
                "怎么",
                "讲解",
                "说明如何",
                "解释",
                "评估",
                "介绍",
                "howto",
                "howdo",
                "explain",
                "documenthow",
                "canwe",
                "计划",
                "方案",
                "?",
                "？",
                "don't",
                "not",
                "never",
                "example",
                "without",
                "avoid",
                "instead",
                "如果",
            ])
        {
            return scope;
        }
        scope.branch = format!("norma/{map_id}");
        if has(&["读取", "查看", "read", "fetch"]) {
            scope.document = text
                .split_whitespace()
                .find(|s| is_document(s))
                .map(str::to_owned);
        }
        if read_only {
            return scope;
        }
        let (action, base) = ["到", "至", " into ", " targeting "]
            .iter()
            .find_map(|sep| {
                let (action, base) = text.rsplit_once(sep)?;
                (action.trim_end().to_ascii_lowercase().ends_with("pr") && valid_name(base.trim()))
                    .then_some((action, Some(base.trim().to_owned())))
            })
            .unwrap_or((text, None));
        let action = action
            .split_whitespace()
            .collect::<String>()
            .to_ascii_lowercase();
        scope.pr = [
            "提pr",
            "提交pr",
            "创建pr",
            "发起pr",
            "开pr",
            "openapr",
            "createapr",
            "submitapr",
            "openapullrequest",
            "createapullrequest",
        ]
        .iter()
        .any(|suffix| action.ends_with(suffix));
        scope.base = base.or_else(|| {
            let (_, tail) = text.rsplit_once("向")?;
            let target = tail
                .trim_start()
                .split(|c: char| !c.is_ascii() || c.is_whitespace())
                .next()?;
            valid_name(target).then(|| target.to_owned())
        });
        scope.release = ["发布版本 ", "发布 ", "release "]
            .iter()
            .find_map(|prefix| text.strip_prefix(prefix))
            .filter(|v| valid_version(v))
            .map(str::to_owned);
        scope.force = text == format!("强推分支 {}", scope.branch);
        scope.delete = text
            .strip_prefix("删除文件 ")
            .filter(|p| {
                !p.starts_with(['-', '/', '~'])
                    && !p.is_empty()
                    && !p.contains("..")
                    && p.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"/_-.".contains(&c))
            })
            .map(str::to_owned);
        scope
    }

    pub fn has_explicit_action(&self) -> bool {
        self.pr
            || self.force
            || self.document.is_some()
            || self.release.is_some()
            || self.delete.is_some()
    }

    pub fn revokes(text: &str) -> bool {
        let text = text.to_ascii_lowercase();
        [
            "不要",
            "别再",
            "先别",
            "不许",
            "不准",
            "不用",
            "不需要",
            "不再",
            "不允许",
            "不提交",
            "不推",
            "不发",
            "不改",
            "撤销",
            "撤回",
            "取消",
            "禁止",
            "停止",
            "仅限",
            "只读",
            "只查",
            "只看",
            "只排查",
            "只分析",
            "stop ",
            "cancel ",
            "revoke",
            "never ",
            "don't ",
            "do not ",
            "read only",
            "read-only",
        ]
        .iter()
        .any(|key| text.contains(key))
    }

    pub fn bind(mut self, root: &Path) -> Self {
        if self.pr || self.force || self.release.is_some() {
            self.repository = repository(root);
        }
        self
    }
    pub fn guidance(&self) -> String {
        let mut hints = vec!["权限仅限当前派发。外部写入前先核实是否已完成，结果不明先查询，禁止重复创建或发布。一次只提交一个外部操作。"];
        if self.read_only {
            hints.push("仅限只读排查，禁止修改项目。");
        }
        if self.pr {
            hints.push("使用任务分支，先执行 gh pr view <分支> 核实，已有 PR 则复用。推送用 git push -u origin <分支>，创建用 gh pr create --head <分支>，如指定目标则带 --base。");
        }
        let mut result = hints.join("\n");
        if let Some(repo) = &self.repository {
            result.push_str(&format!("\n所有 gh 操作显式追加 -R {repo}。"));
        }
        if self.pr || self.force {
            result.push_str(&format!(
                "\n任务分支 {}，目标 {}",
                self.branch,
                self.base.as_deref().unwrap_or("仓库默认分支")
            ));
        }
        result
    }

    pub(super) fn external(
        &self,
        command: &str,
        cwd: &Path,
        roots: &[std::path::PathBuf],
    ) -> Option<External> {
        if self.branch.is_empty()
            || command.len() > 16384
            || command.contains([
                '\r', '\0', '$', '\u{60}', '\n', ';', '&', '|', '<', '>', '\\',
            ])
        {
            return None;
        }
        let statements = parse_shell(command).ok()?;
        let [stmt] = statements.as_slice() else {
            return None;
        };
        if !stmt.env_assignments.is_empty()
            || !stmt.for_items.is_empty()
            || stmt.subshell_enter != 0
            || stmt.subshell_exit != 0
        {
            return None;
        }
        let mut args = stmt
            .argv
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>();
        if let ["/bin/zsh" | "/bin/bash" | "/bin/sh" | "sh" | "bash" | "zsh", "-lc" | "-c", body] =
            args.as_slice()
        {
            if body.len() >= command.len() || body.contains(['\'', '"']) {
                return None;
            }
            return self.external(body, cwd, roots);
        }
        if let ["lark-cli", "docs", "+fetch", "--doc", doc] = args.as_slice() {
            return (self.document.as_deref() == Some(*doc)).then_some(External::Query);
        }
        // 外部动作必须绑定唯一获批仓库根。拒绝子仓库、额外 remote 和隐式当前分支。
        if roots.len() != 1 || cwd != roots[0] {
            return None;
        }
        if !matches!(
            args.as_slice(),
            ["git", "push", ..] | ["gh", ..] | ["rm", ..]
        ) {
            return None;
        }
        if args.first().is_some_and(|a| matches!(*a, "git" | "gh")) {
            let target = self.repository.as_ref()?;
            if repository(cwd).as_ref() != Some(target) {
                return None;
            }
            if args[0] == "gh" {
                let i = args.iter().position(|a| matches!(*a, "-R" | "--repo"))?;
                if args.get(i + 1).copied() != Some(target.as_str()) {
                    return None;
                }
                args.drain(i..=i + 1);
            }
        }
        let branch = self.branch.as_str();
        match args.as_slice() {
            ["git", "push", "origin", b]
            | ["git", "push", "-u" | "--set-upstream", "origin", b]
                if self.pr && *b == branch =>
            {
                // 同一分支新提交仍可推送，崩溃后不自动重复同一对象的推送。
                let output = std::process::Command::new("/usr/bin/git")
                    .current_dir(cwd)
                    .args(["rev-parse", "--verify", &format!("refs/heads/{branch}")])
                    .output()
                    .ok()?;
                let commit = std::str::from_utf8(&output.stdout).ok()?.trim();
                if !output.status.success()
                    || !matches!(commit.len(), 40 | 64)
                    || !commit.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return None;
                }
                Some(External::Once(format!("push:{branch}:{commit}")))
            }
            ["git", "push", "--force-with-lease", "origin", b] if self.force && *b == branch => {
                Some(External::Once(format!("force:{branch}")))
            }
            ["gh", "pr", "view", b] if self.pr && *b == branch => Some(External::Query),
            ["gh", "pr", "create", options @ ..] if self.pr && self.pr_flags(options, true) => {
                Some(External::Once(format!("pr:{branch}")))
            }
            ["gh", "pr", "edit", b, options @ ..]
                if self.pr && *b == branch && self.pr_flags(options, false) =>
            {
                Some(External::Once(format!("edit:{branch}:{options:?}")))
            }
            ["gh", "release", "view", version] if self.release.as_deref() == Some(*version) => {
                Some(External::Query)
            }
            ["gh", "release", "create", version] if self.release.as_deref() == Some(*version) => {
                Some(External::Once(format!("release:{version}")))
            }
            ["rm", file] | ["rm", "--", file] if self.delete.as_deref() == Some(*file) => {
                Some(External::Once(format!("delete:{file}")))
            }
            _ => None,
        }
    }

    fn pr_flags(&self, args: &[&str], create: bool) -> bool {
        let (mut head, mut base) = (false, false);
        if args.is_empty() || !args.len().is_multiple_of(2) {
            return false;
        }
        for pair in args.as_chunks::<2>().0 {
            if pair[1].starts_with('-') || pair[1].contains(['*', '?', '[', '{']) {
                return false;
            }
            match pair[0] {
                "--head" if create && !head && pair[1] == self.branch => head = true,
                "--base" if create && !base && Some(pair[1]) == self.base.as_deref() => base = true,
                "--title" | "--body" => {}
                _ => return false,
            }
        }
        !create || (head && base == self.base.is_some())
    }
}

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['-', '.'])
        && !s.contains("..")
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
}
fn valid_version(v: &str) -> bool {
    valid_name(v)
        && v.trim_start_matches('v').split('.').count() >= 2
        && v.trim_start_matches('v')
            .split('.')
            .all(|s| s.parse::<u32>().is_ok())
}
fn is_document(url: &str) -> bool {
    let Some((host, path)) = url.strip_prefix("https://").and_then(|s| s.split_once('/')) else {
        return false;
    };
    (host.ends_with(".feishu.cn") || host.ends_with(".larksuite.com"))
        && valid_name(host)
        && path
            .split_once('/')
            .is_some_and(|(kind, id)| matches!(kind, "docx" | "wiki" | "docs") && valid_name(id))
}

/// 仅在后台派发及外部操作前核实 origin 的唯一推送地址。只保存仓库名，不保留凭据。
fn repository(root: &Path) -> Option<String> {
    if !root.join(".git").exists() {
        return None;
    }
    let output = std::process::Command::new("/usr/bin/git")
        .current_dir(root)
        .args(["remote", "get-url", "--push", "--all", "origin"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let url = std::str::from_utf8(&output.stdout).ok()?.trim();
    let repo = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("git@github.com:"))?;
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    let (owner, name) = repo.split_once('/')?;
    (valid_name(owner) && valid_name(name)).then(|| repo.to_owned())
}
