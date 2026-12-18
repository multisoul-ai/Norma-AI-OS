//! Mutations persist the selection. Callers must call `cx.notify()` to refresh the view.

use std::path::{Path, PathBuf};

use super::dirs::custom_wallpapers_dir;
use super::import::{non_colliding_dest, ImportResult};
use crate::app::wallpaper_resolvers::{
    builtin_wallpapers, canonical_builtin_wallpaper, resolve_builtin_asset, WallpaperKind,
};
use crate::assets::{DEFAULT_WALLPAPER_ASSET, DEFAULT_WALLPAPER_SELECTION};
use storage::SettingsStore;

/// Settings row key holding the selection kind: `"builtin"` or `"custom"`.
const KEY_WALLPAPER_KIND: &str = "wallpaper.kind";
/// Settings row key holding the selection value: builtin rel path
/// (e.g. `"wallpapers/1331865.webp"`) or custom filename (e.g. `"mine.png"`).
const KEY_WALLPAPER_VALUE: &str = "wallpaper.value";

const KIND_BUILTIN: &str = "builtin";
const KIND_CUSTOM: &str = "custom";

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum WallpaperSelection {
    /// 内置壁纸：相对资源路径（必须出现在 `builtin_wallpapers()` 清单中）。
    Builtin { rel: &'static str },
    /// 自定义壁纸：仅文件名（basename），位于数据目录 `wallpapers/` 下。
    Custom { filename: String },
}

/// `selection` is the authoritative in-memory state. `storage` is the
/// SettingsStore (None only if the db could not be opened, in which case
/// persistence becomes a no-op).
#[derive(Clone, Debug)]
pub(crate) struct WallpaperSettingsState {
    pub(crate) selection: WallpaperSelection,
    pub(super) transition: Option<super::transition::WallpaperTransition>,
    storage: Option<SettingsStore>,
    pub(crate) preferences: super::preferences::WallpaperPreferences,
}

impl WallpaperSettingsState {
    pub(crate) fn load_from_store(store: SettingsStore) -> Self {
        let mut state = Self::load_from(Some(store));
        state.preferences.customs = state.list_custom();
        state.preferences.global = state.selection.clone();
        state
    }

    /// Reconstruct state from an optional SettingsStore. When `store` is None
    /// (db unreachable) the default selection is used in memory only.
    fn load_from(store: Option<SettingsStore>) -> Self {
        let saved = store
            .as_ref()
            .and_then(|s| load_saved_selection(s).ok().flatten());

        match saved {
            Some(loaded) if selection_resolves(&loaded.selection) => {
                let mut state = Self {
                    preferences: super::preferences::WallpaperPreferences::new(
                        loaded.selection.clone(),
                        Vec::new(),
                    ),
                    selection: loaded.selection,
                    transition: None,
                    storage: store,
                };
                if loaded.needs_persist {
                    state.persist();
                }
                state
            }
            Some(bad) => {
                tracing::warn!(
                    selection = ?bad.selection,
                    "saved wallpaper selection did not resolve; falling back to default"
                );
                let mut state = Self::default_with(store);
                state.persist();
                state
            }
            None => Self::default_with(store),
        }
    }

    fn default_with(storage: Option<SettingsStore>) -> Self {
        Self {
            selection: WallpaperSelection::default(),
            transition: None,
            storage,
            preferences: super::preferences::WallpaperPreferences::new(
                WallpaperSelection::default(),
                Vec::new(),
            ),
        }
    }

    #[cfg(test)]
    pub(crate) fn select_builtin(&mut self, rel: &'static str) {
        self.selection = WallpaperSelection::Builtin { rel };
        self.persist();
    }

    #[cfg(test)]
    pub(crate) fn select_custom(&mut self, filename: String) {
        self.selection = WallpaperSelection::Custom { filename };
        self.persist();
    }

    pub(crate) fn current_kind(&self) -> WallpaperKind {
        selection_kind(&self.selection)
    }

    /// A source-specific ID prevents GPUI from reusing a GIF frame index for a static image.
    pub(crate) fn render_id_key(&self) -> String {
        self.selection.render_id_key()
    }

    pub(crate) fn is_selected_builtin(&self, rel: &str) -> bool {
        matches!(&self.selection, WallpaperSelection::Builtin { rel: r } if *r == rel)
    }

    pub(crate) fn is_selected_custom(&self, filename: &str) -> bool {
        matches!(&self.selection, WallpaperSelection::Custom { filename: f } if f == filename)
    }

    /// Resolve the selection to a runtime-readable absolute path.
    ///
    /// Builtin entries resolve via [`resolve_builtin_asset`]; custom entries
    /// resolve to `<data_root>/wallpapers/<filename>` only when the file
    /// exists. Returns None when resolution fails — callers should fall back
    /// to the default wallpaper.
    pub(crate) fn resolve_path(&self) -> Option<PathBuf> {
        resolve_selection_path(&self.selection)
    }

    /// Video frames use `surface()`. The image path falls back to the default still
    /// for video or missing files so the canvas always has a backdrop.
    pub(crate) fn image_source_for_render(&self) -> gpui::ImageSource {
        Self::image_source_for_selection(&self.selection)
    }

    pub(crate) fn image_source_for_selection(selection: &WallpaperSelection) -> gpui::ImageSource {
        match selection_kind(selection) {
            WallpaperKind::Video => default_wallpaper_image_source(),
            // 默认壁纸已内置：直接走内置资源，渲染时不访问文件系统。否则未打包构建会读取
            // 源码 checkout（位于“文稿”目录）触发授权弹窗，并在每帧多做一次 stat。
            WallpaperKind::Static | WallpaperKind::Gif if is_embedded_default(selection) => {
                default_wallpaper_image_source()
            }
            WallpaperKind::Static | WallpaperKind::Gif => resolve_selection_path(selection)
                .map(gpui::ImageSource::from)
                .unwrap_or_else(default_wallpaper_image_source),
        }
    }

    /// List custom wallpaper filenames (basenames) currently in the custom
    /// wallpapers dir. Filters by [`WallpaperKind::from_extension`]; unknown
    /// extensions are excluded. Sorted lexicographically for stable UI order.
    pub(crate) fn list_custom(&self) -> Vec<String> {
        let Some(dir) = custom_wallpapers_dir() else {
            return Vec::new();
        };
        let Ok(read) = std::fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut out: Vec<String> = read
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if !path.is_file() {
                    return None;
                }
                let ext = path.extension().and_then(|e| e.to_str())?;
                WallpaperKind::from_extension(ext)?;
                path.file_name().and_then(|n| n.to_str()).map(str::to_owned)
            })
            .collect();
        out.sort();
        out
    }

    /// Delete a custom wallpaper file from disk. If the deleted file was the
    /// current selection, reset to the default builtin and persist the change.
    #[cfg(test)]
    pub(crate) fn delete_custom(&mut self, filename: &str) {
        if let Some(dir) = custom_wallpapers_dir() {
            let path = dir.join(filename);
            if path.is_file() {
                if let Err(e) = std::fs::remove_file(&path) {
                    tracing::warn!(?path, error = %e, "failed to remove custom wallpaper");
                }
            }
        }
        let is_current =
            matches!(&self.selection, WallpaperSelection::Custom { filename: f } if f == filename);
        if is_current {
            self.selection = WallpaperSelection::default();
            self.persist();
        }
    }

    #[cfg(test)]
    pub(crate) fn import_custom(&mut self, src: &Path) -> ImportResult {
        let result = Self::copy_custom(src);
        if let ImportResult::Imported(filename) = &result {
            self.select_custom(filename.clone());
        }
        result
    }

    pub(crate) fn copy_custom(src: &Path) -> ImportResult {
        let Some(ext) = src.extension().and_then(|e| e.to_str()) else {
            return ImportResult::Rejected("file has no extension".into());
        };
        if WallpaperKind::from_extension(ext).is_none() {
            return ImportResult::Rejected(format!("unsupported extension: .{ext}"));
        }

        let Some(dir) = custom_wallpapers_dir() else {
            return ImportResult::Rejected("custom wallpaper data dir unavailable".into());
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return ImportResult::Rejected(format!("create_dir_all failed: {e}"));
        }

        let dest = non_colliding_dest(&dir, src);
        if let Err(e) = std::fs::copy(src, &dest) {
            // Best-effort cleanup of a partial copy so a failed import never
            // surfaces as a broken thumbnail in list_custom.
            let _ = std::fs::remove_file(&dest);
            return ImportResult::Rejected(format!("copy failed: {e}"));
        }

        let filename = dest
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| "imported".to_string());
        ImportResult::Imported(filename)
    }

    /// Write the current selection to the SettingsStore. No-op when the store
    /// is unavailable. Failures are logged but do not panic.
    fn persist(&mut self) {
        let Some(store) = self.storage.as_ref() else {
            return;
        };
        let (kind, value) = match &self.selection {
            WallpaperSelection::Builtin { rel } => (KIND_BUILTIN, (*rel).to_string()),
            WallpaperSelection::Custom { filename } => (KIND_CUSTOM, filename.clone()),
        };
        if let Err(e) = store.set_string(KEY_WALLPAPER_KIND, kind) {
            tracing::warn!(error = %e, "failed to persist wallpaper kind");
        }
        if let Err(e) = store.set_string(KEY_WALLPAPER_VALUE, &value) {
            tracing::warn!(error = %e, "failed to persist wallpaper value");
        }
    }
}

fn default_wallpaper_image_source() -> gpui::ImageSource {
    gpui::ImageSource::from(DEFAULT_WALLPAPER_ASSET)
}

pub(crate) fn is_embedded_default(selection: &WallpaperSelection) -> bool {
    matches!(selection, WallpaperSelection::Builtin { rel } if *rel == DEFAULT_WALLPAPER_ASSET)
}

/// Read both keys and reconstruct a selection. Returns None when either
/// key is missing, the kind is unknown, the builtin rel is not in the
/// registry, or the custom filename is malformed (empty / contains a path
/// separator). The caller decides whether to fall back to default.
#[derive(Debug)]
struct LoadedSelection {
    selection: WallpaperSelection,
    needs_persist: bool,
}

fn load_saved_selection(store: &SettingsStore) -> storage::StorageResult<Option<LoadedSelection>> {
    super::migration::finish(store)?;
    let kind: Option<String> = store.get_string(KEY_WALLPAPER_KIND)?;
    let value: Option<String> = store.get_string(KEY_WALLPAPER_VALUE)?;
    let (Some(kind), Some(value)) = (kind, value) else {
        return Ok(None);
    };
    let value_str = value.as_str();
    let (selection, needs_persist) = match kind.as_str() {
        KIND_BUILTIN => {
            let rel = canonical_builtin_wallpaper(value_str);
            match rel {
                Some(r) => (WallpaperSelection::Builtin { rel: r }, r != value_str),
                None => return Ok(None),
            }
        }
        KIND_CUSTOM => {
            let trimmed = value.trim();
            if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains('\\') {
                return Ok(None);
            }
            (
                WallpaperSelection::Custom {
                    filename: trimmed.to_string(),
                },
                false,
            )
        }
        _ => return Ok(None),
    };
    Ok(Some(LoadedSelection {
        selection,
        needs_persist,
    }))
}

/// Unknown builtins and custom extensions fall back to Static.
pub(super) fn selection_kind(sel: &WallpaperSelection) -> WallpaperKind {
    match sel {
        WallpaperSelection::Builtin { rel } => builtin_wallpapers()
            .iter()
            .find(|(r, _, _)| *r == *rel)
            .map(|(_, _, k)| *k)
            .unwrap_or(WallpaperKind::Static),
        WallpaperSelection::Custom { filename } => {
            let ext = Path::new(filename)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("");
            WallpaperKind::from_extension(ext).unwrap_or(WallpaperKind::Static)
        }
    }
}

pub(crate) fn resolve_selection_path(selection: &WallpaperSelection) -> Option<PathBuf> {
    match selection {
        WallpaperSelection::Builtin { rel } => resolve_builtin_asset(rel),
        WallpaperSelection::Custom { filename } => {
            let path = custom_wallpapers_dir()?.join(filename);
            path.is_file().then_some(path)
        }
    }
}

/// Registered builtin choices remain valid while optional media is offline;
/// custom entries need the file present in the custom dir. Used at load time to discard
/// stale persisted selections (e.g. user deleted a custom file out of band).
pub(super) fn selection_resolves(sel: &WallpaperSelection) -> bool {
    match sel {
        WallpaperSelection::Builtin { rel } => canonical_builtin_wallpaper(rel).is_some(),
        WallpaperSelection::Custom { filename } => custom_wallpapers_dir()
            .map(|d| d.join(filename).is_file())
            .unwrap_or(false),
    }
}

impl Default for WallpaperSelection {
    fn default() -> Self {
        Self::Builtin {
            rel: DEFAULT_WALLPAPER_SELECTION,
        }
    }
}

impl WallpaperSelection {
    pub(crate) fn render_id_key(&self) -> String {
        match self {
            Self::Builtin { rel } => format!("builtin:{rel}"),
            Self::Custom { filename } => format!("custom:{filename}"),
        }
    }

    pub(crate) fn reference(&self) -> storage::WallpaperReference {
        match self {
            Self::Builtin { rel } => storage::WallpaperReference::Builtin { rel: (*rel).into() },
            Self::Custom { filename } => storage::WallpaperReference::Custom {
                filename: filename.clone(),
            },
        }
    }
}
