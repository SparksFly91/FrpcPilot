//! 偏好设置：沿用 `data/preferences.json` 与 `frpcpilot:*` 键名。
//!
//! 写入策略与 v1 一致：内存快照 + 串行落盘，退出/更新前调用 [`Preferences::flush`]。

use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::error::Result;
use crate::storage::{StoragePaths, write_json};

/// 偏好设置键名（与 v1 完全一致）。
pub mod keys {
    pub const LANGUAGE: &str = "frpcpilot:language";
    pub const THEME: &str = "frpcpilot:theme";
    pub const BACKGROUND: &str = "frpcpilot:background";
    pub const CARD_TRANSPARENCY: &str = "frpcpilot:card-transparency";
    pub const MODAL_TRANSPARENCY: &str = "frpcpilot:modal-transparency";
    pub const OVERLAY_TRANSPARENCY: &str = "frpcpilot:background-overlay-transparency";
    pub const SIDEBAR_COLLAPSED: &str = "frpcpilot:sidebar-collapsed";
    pub const CLOSE_CHOICE: &str = "frpcpilot:close-choice";
    pub const CLOSE_BEHAVIOR: &str = "frpcpilot:close-behavior";
    pub const ONBOARDING_DISMISSED: &str = "frpcpilot:onboarding-dismissed";
    pub const IGNORED_UPDATE: &str = "frpcpilot:ignored-update";
}

const MAX_ENTRIES: usize = 100;
const MAX_ENTRY_SIZE: usize = 65536;

/// 内存中的偏好设置快照，所有写入串行化并原子落盘。
pub struct Preferences {
    path: PathBuf,
    data: Mutex<BTreeMap<String, String>>,
    _write_lock: Mutex<()>,
}

impl Preferences {
    /// 空偏好集合（不读取文件，损坏兜底时使用）。
    pub fn empty(paths: &StoragePaths) -> Self {
        Self {
            path: paths.preferences(),
            data: Mutex::new(BTreeMap::new()),
            _write_lock: Mutex::new(()),
        }
    }

    /// 从数据目录加载偏好设置；文件不存在时返回空集合。
    pub fn load(paths: &StoragePaths) -> Result<Self> {
        let path = paths.preferences();
        let data = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self {
            path,
            data: Mutex::new(data),
            _write_lock: Mutex::new(()),
        })
    }

    /// 只读读取单个键。
    pub fn get(&self, key: &str) -> Option<String> {
        self.data.lock().get(key).cloned()
    }

    /// 当前全部键值快照。
    pub fn snapshot(&self) -> BTreeMap<String, String> {
        self.data.lock().clone()
    }

    /// 写入单个键并落盘。
    pub fn set(&self, key: impl Into<String>, value: impl Into<String>) -> Result<()> {
        let mut map = BTreeMap::new();
        map.insert(key.into(), value.into());
        self.set_many(map)
    }

    /// 批量写入并落盘；校验规则与 v1 一致。
    pub fn set_many(&self, updates: BTreeMap<String, String>) -> Result<()> {
        if updates.iter().any(|(key, value)| {
            !key.starts_with("frpcpilot:") || key.len() + value.len() > MAX_ENTRY_SIZE
        }) {
            return Err(crate::CoreError::Validation("设置数据无效或过大".into()));
        }
        let _guard = self._write_lock.lock();
        let mut data = self.data.lock();
        let mut next = data.clone();
        next.extend(updates);
        if next.len() > MAX_ENTRIES {
            return Err(crate::CoreError::Validation("设置数据无效或过大".into()));
        }
        if next == *data {
            return Ok(());
        }
        write_json(&self.path, &next)
            .map_err(|e| crate::CoreError::Message(format!("保存偏好设置失败：{e}")))?;
        *data = next;
        Ok(())
    }

    /// 将当前内存快照强制落盘（退出/更新前调用）。
    pub fn flush(&self) -> Result<()> {
        let _guard = self._write_lock.lock();
        write_json(&self.path, &*self.data.lock())
            .map_err(|e| crate::CoreError::Message(format!("保存偏好设置失败：{e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_and_validates_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let paths = StoragePaths::from_root(dir.path());
        std::fs::create_dir_all(paths.data()).unwrap();

        let prefs = Preferences::load(&paths).unwrap();
        assert!(prefs.get(keys::LANGUAGE).is_none());
        prefs.set(keys::LANGUAGE, "zh-CN").unwrap();
        prefs.set(keys::CARD_TRANSPARENCY, "45").unwrap();

        let reloaded = Preferences::load(&paths).unwrap();
        assert_eq!(reloaded.get(keys::LANGUAGE).as_deref(), Some("zh-CN"));
        assert_eq!(reloaded.get(keys::CARD_TRANSPARENCY).as_deref(), Some("45"));

        assert!(prefs.set("invalid-key", "x").is_err());
        assert!(prefs.set(keys::LANGUAGE, "x".repeat(70000)).is_err());
    }

    #[test]
    fn failed_write_leaves_the_saved_choice_in_memory() {
        let dir = tempfile::tempdir().unwrap();
        let paths = StoragePaths::from_root(dir.path());
        let prefs = Preferences::empty(&paths);
        assert!(prefs.set(keys::CLOSE_CHOICE, "exit").is_err());
        assert_eq!(prefs.get(keys::CLOSE_CHOICE), None);
    }
}
