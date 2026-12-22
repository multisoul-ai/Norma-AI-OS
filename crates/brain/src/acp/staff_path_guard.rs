//! 幕僚工作空间路径规范化与沙盒边界检查（fail-closed 符号链接解析）。

use super::staff_shell::StaffSandboxPolicy;
use std::path::{Component, Path, PathBuf};

/// 校验路径是否严格位于 `policy.project_roots` 之一，且未落入 `brain_state_root`。
pub(super) fn path_allowed_in_roots(
    path: &str,
    base_dir: &Path,
    policy: &StaffSandboxPolicy,
) -> bool {
    path_allowed_inner(path, base_dir, policy, false)
}

/// 校验写/改路径：在 `path_allowed_in_roots` 基础上禁止触碰 `.git` 内部文件（防止修改 `.git/config` 或 hooks 配合 `git` 触发命令执行）。
pub(super) fn path_allowed_for_write(
    path: &str,
    base_dir: &Path,
    policy: &StaffSandboxPolicy,
) -> bool {
    path_allowed_inner(path, base_dir, policy, true)
}

fn path_allowed_inner(
    path: &str,
    base_dir: &Path,
    policy: &StaffSandboxPolicy,
    for_write: bool,
) -> bool {
    if path.is_empty() || path.contains('\0') {
        return false;
    }
    let Some(resolved) = resolve_candidate(path, base_dir) else {
        return false;
    };
    if for_write
        && resolved
            .components()
            .any(|c| matches!(c, Component::Normal(name) if name == ".git"))
    {
        return false;
    }
    if let Some(brain_root) = &policy.brain_state_root {
        if let Some(real_brain) = canonical_or_lexical(brain_root) {
            if resolved.starts_with(&real_brain) {
                return false;
            }
        }
    }
    let in_project = policy.project_roots.iter().any(|root| {
        if !root.is_absolute() {
            return false;
        }
        canonical_or_lexical(root).is_some_and(|real_root| resolved.starts_with(&real_root))
    });
    if in_project {
        return true;
    }
    !for_write
        && policy.extra_readonly_roots.iter().any(|root| {
            if !root.is_absolute() {
                return false;
            }
            canonical_or_lexical(root).is_some_and(|real_root| resolved.starts_with(&real_root))
        })
}

/// 校验路径是否为 `sandbox_dir/.tmp-*.json` 直接子文件（禁止子目录、符号链接与 `..` 逃逸）。
pub fn is_sandbox_tmp_json(path: &str, base_dir: &Path, sandbox_dir: &Path) -> bool {
    if path.is_empty() || path.contains('\0') || !sandbox_dir.is_absolute() {
        return false;
    }
    let Some(resolved) = resolve_candidate(path, base_dir) else {
        return false;
    };
    let Some(real_sandbox) = canonical_or_lexical(sandbox_dir) else {
        return false;
    };
    let Ok(rel) = resolved.strip_prefix(&real_sandbox) else {
        return false;
    };
    let mut comps = rel.components();
    let Some(Component::Normal(name)) = comps.next() else {
        return false;
    };
    if comps.next().is_some() {
        return false;
    }
    let Some(name) = name.to_str() else {
        return false;
    };
    name.starts_with(".tmp-") && name.ends_with(".json") && name.len() > ".tmp-.json".len()
}

pub(super) fn inside_single_dir(path: &str, base_dir: &Path, target_dir: &Path) -> bool {
    if path.is_empty() || path.contains('\0') || !target_dir.is_absolute() {
        return false;
    }
    let Some(resolved) = resolve_candidate(path, base_dir) else {
        return false;
    };
    canonical_or_lexical(target_dir).is_some_and(|real_dir| resolved.starts_with(&real_dir))
}

fn resolve_candidate(path: &str, base_dir: &Path) -> Option<PathBuf> {
    let joined = if Path::new(path).is_absolute() {
        PathBuf::from(path)
    } else {
        if !base_dir.is_absolute() {
            return None;
        }
        base_dir.join(path)
    };
    if base_dir.is_absolute() && base_dir.canonicalize().is_ok() {
        return resolve_real_path(&joined);
    }
    if joined.exists() || joined.parent().is_some_and(Path::exists) {
        return resolve_real_path(&joined);
    }
    Some(lexical(&joined))
}

fn canonical_or_lexical(dir: &Path) -> Option<PathBuf> {
    if !dir.is_absolute() {
        return None;
    }
    match dir.canonicalize() {
        Ok(real) => Some(real),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(lexical(dir)),
        Err(_) => None,
    }
}

/// 逐段解析真实路径：先展开已存在的符号链接，再在真实路径上应用 `..`。
/// 遇到悬空符号链接或无权限目录一律返回 `None`（fail-closed）。
pub(super) fn resolve_real_path(path: &Path) -> Option<PathBuf> {
    if let Ok(real) = path.canonicalize() {
        return Some(real);
    }
    let mut resolved = PathBuf::new();
    let mut missing = false;
    for part in path.components() {
        match part {
            Component::Prefix(prefix) => resolved.push(prefix.as_os_str()),
            Component::RootDir => resolved.push(part.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !missing {
                    let meta = std::fs::symlink_metadata(&resolved).ok()?;
                    if meta.file_type().is_symlink() {
                        return None;
                    }
                }
                resolved.pop();
                if missing && std::fs::symlink_metadata(&resolved).is_ok() {
                    resolved = resolved.canonicalize().ok()?;
                    missing = false;
                }
            }
            Component::Normal(name) => {
                resolved.push(name);
                if missing {
                    continue;
                }
                match resolved.canonicalize() {
                    Ok(real) => resolved = real,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        if std::fs::symlink_metadata(&resolved)
                            .is_ok_and(|meta| meta.file_type().is_symlink())
                        {
                            return None;
                        }
                        missing = true;
                    }
                    Err(_) => return None,
                }
            }
        }
    }
    Some(resolved)
}

pub(super) fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}
