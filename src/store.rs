use anyhow::{Context, Result};
use kdl::KdlDocument;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tracing::{debug, info};

use crate::ast;
use crate::schema::{
    default_files_kdl, default_session_kdl, default_shell_kdl, default_terminal_kdl, default_wm_kdl,
};

pub const DEFAULT_SYSTEM_DEFAULTS_DIR: &str = "/usr/share/conchy/defaults";
pub const DEFAULT_SYSTEM_CONFIG_DIR: &str = "/etc/conchy";

#[derive(Default)]
pub(crate) struct Snapshot {
    pub(crate) channels: HashMap<String, HashMap<String, String>>,
}

impl Snapshot {
    pub(crate) fn record_signal(&mut self, channel: &str, key: &str, value: Option<String>) {
        let properties = self.channels.entry(channel.to_owned()).or_default();
        if let Some(value) = value {
            properties.insert(key.to_owned(), value);
        } else {
            properties.remove(key);
        }
    }
}

#[derive(Clone)]
pub struct ConfigStore {
    base_dir: PathBuf,
    defaults_dir: Option<PathBuf>,
    system_dir: Option<PathBuf>,
    pub(crate) snapshot: Arc<tokio::sync::Mutex<Snapshot>>,
    recent_writes: Arc<Mutex<HashMap<String, Instant>>>,
}

impl ConfigStore {
    pub fn new(custom_dir: Option<PathBuf>) -> Result<Self> {
        let system_dir = if custom_dir.is_none() {
            Some(resolve_system_dir())
        } else {
            None
        };
        let base_dir = custom_dir.unwrap_or_else(default_base_dir);

        if !base_dir.exists() {
            fs::create_dir_all(&base_dir)
                .with_context(|| format!("Failed to create config directory at {:?}", base_dir))?;
        }

        let store = Self {
            base_dir,
            defaults_dir: Some(resolve_defaults_dir()),
            system_dir,
            snapshot: Arc::default(),
            recent_writes: Arc::new(Mutex::new(HashMap::new())),
        };

        store.ensure_defaults()?;
        Ok(store)
    }

    /// Открывает каталог настроек, ничего не создавая.
    ///
    /// Для программ, которым нужен только свой канал: `new` записывает файлы по
    /// умолчанию для всех каналов, а приложение не должно создавать чужие конфиги.
    pub fn open(custom_dir: Option<PathBuf>) -> Self {
        let system_dir = if custom_dir.is_none() {
            Some(resolve_system_dir())
        } else {
            None
        };
        Self {
            base_dir: custom_dir.unwrap_or_else(default_base_dir),
            defaults_dir: Some(resolve_defaults_dir()),
            system_dir,
            snapshot: Arc::default(),
            recent_writes: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Создаёт хранилище с явными каталогами заводских и пользовательских конфигов
    /// (без обращения к `/etc/conchy`), удобно для изолированных тестов.
    pub fn with_dirs(defaults_dir: Option<PathBuf>, user_dir: Option<PathBuf>) -> Self {
        Self {
            base_dir: user_dir.unwrap_or_else(default_base_dir),
            defaults_dir,
            system_dir: None,
            snapshot: Arc::default(),
            recent_writes: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Записывает файл канала по умолчанию, если его ещё нет. Возвращает `true`, если создан.
    pub fn ensure_channel(&self, channel: &str, content: &str) -> Result<bool> {
        let path = self.channel_path(channel);
        if path.exists() {
            return Ok(false);
        }
        fs::create_dir_all(&self.base_dir)
            .with_context(|| format!("Failed to create config directory at {:?}", self.base_dir))?;
        fs::write(&path, content)
            .with_context(|| format!("Failed to write default config to {:?}", path))?;
        info!("Creating default configuration: {:?}", path);
        Ok(true)
    }

    pub fn base_dir(&self) -> &Path {
        &self.base_dir
    }

    pub fn defaults_dir(&self) -> Option<&Path> {
        self.defaults_dir.as_deref()
    }

    /// Resolves the file path for a channel name (e.g. "session" -> ".../session.kdl")
    pub fn channel_path(&self, channel: &str) -> PathBuf {
        self.base_dir.join(format!("{}.kdl", channel))
    }

    /// Resolves the factory default file path for a channel, if `defaults_dir` is set.
    pub fn defaults_channel_path(&self, channel: &str) -> Option<PathBuf> {
        self.defaults_dir
            .as_ref()
            .map(|d| d.join(format!("{}.kdl", channel)))
    }

    /// Ensures standard default KDL files exist
    pub fn ensure_defaults(&self) -> Result<()> {
        let defaults = [
            ("session", default_session_kdl()),
            ("wm", default_wm_kdl()),
            ("shell", default_shell_kdl()),
            ("files", default_files_kdl()),
            ("terminal", default_terminal_kdl()),
        ];

        for (channel, content) in defaults {
            let path = self.channel_path(channel);
            if !path.exists() {
                info!("Creating default configuration: {:?}", path);
                fs::write(&path, content)
                    .with_context(|| format!("Failed to write default config to {:?}", path))?;
            }
        }

        Ok(())
    }

    /// Loads and parses the user KdlDocument for a channel (without merging defaults)
    pub fn load_document(&self, channel: &str) -> Result<KdlDocument> {
        let path = self.channel_path(channel);
        if !path.exists() {
            return Ok(KdlDocument::new());
        }

        let raw = fs::read_to_string(&path)
            .with_context(|| format!("Failed to read config file {:?}", path))?;
        let doc: KdlDocument = raw
            .parse()
            .with_context(|| format!("Failed to parse KDL syntax in {:?}", path))?;

        Ok(doc)
    }

    /// Загружает объединённый KDL: заводские настройки (`defaults_dir` или `builtin_fallback`),
    /// затем системный оверрайд (`/etc/conchy`) и поверх — пользовательский файл (`~/.config/conchy`).
    pub fn load_layered_document(
        &self,
        channel: &str,
        builtin_fallback: Option<&str>,
    ) -> Result<KdlDocument> {
        let mut doc = if let Some(def_path) = self.defaults_channel_path(channel) {
            if def_path.exists() {
                let raw = fs::read_to_string(&def_path)
                    .with_context(|| format!("Failed to read default config {:?}", def_path))?;
                raw.parse()
                    .with_context(|| format!("Failed to parse KDL syntax in {:?}", def_path))?
            } else if let Some(fallback) = builtin_fallback {
                fallback
                    .parse()
                    .context("Failed to parse built-in fallback KDL")?
            } else {
                KdlDocument::new()
            }
        } else if let Some(fallback) = builtin_fallback {
            fallback
                .parse()
                .context("Failed to parse built-in fallback KDL")?
        } else {
            KdlDocument::new()
        };

        if let Some(sys_dir) = &self.system_dir {
            let sys_path = sys_dir.join(format!("{}.kdl", channel));
            if sys_path.exists() {
                let raw = fs::read_to_string(&sys_path)
                    .with_context(|| format!("Failed to read system config {:?}", sys_path))?;
                let sys_doc: KdlDocument = raw
                    .parse()
                    .with_context(|| format!("Failed to parse KDL syntax in {:?}", sys_path))?;
                ast::merge_documents_mut(&mut doc, &sys_doc);
            }
        }

        let user_path = self.channel_path(channel);
        if user_path.exists() {
            let raw = fs::read_to_string(&user_path)
                .with_context(|| format!("Failed to read config file {:?}", user_path))?;
            let user_doc: KdlDocument = raw
                .parse()
                .with_context(|| format!("Failed to parse KDL syntax in {:?}", user_path))?;
            ast::merge_documents_mut(&mut doc, &user_doc);
        }

        Ok(doc)
    }

    /// Загружает эффективный документ канала с учётом встроенного фолбэка для стандартных каналов.
    pub fn load_effective_document(&self, channel: &str) -> Result<KdlDocument> {
        self.load_layered_document(channel, builtin_default_kdl(channel))
    }

    /// Saves a KdlDocument atomically to disk
    pub fn save_document(&self, channel: &str, doc: &KdlDocument) -> Result<()> {
        let path = self.channel_path(channel);
        let content = doc.to_string();

        // Record the timestamp for callers of is_recent_programmatic_write
        {
            let mut writes = self.recent_writes.lock().unwrap();
            writes.insert(channel.to_string(), Instant::now());
        }

        fs::create_dir_all(&self.base_dir)
            .with_context(|| format!("Failed to create config directory at {:?}", self.base_dir))?;

        // Write to temporary file first in the same directory, then rename (atomic)
        let temp_path = self.base_dir.join(format!(".{}.tmp", channel));
        fs::write(&temp_path, content)
            .with_context(|| format!("Failed to write temp file {:?}", temp_path))?;
        fs::rename(&temp_path, &path).with_context(|| {
            format!("Failed to atomically rename {:?} to {:?}", temp_path, path)
        })?;

        debug!("Saved updated configuration for channel '{}'", channel);
        Ok(())
    }

    /// Reads a single effective property via dot-path (defaults + user overrides)
    pub fn get(&self, channel: &str, key: &str) -> Result<Option<String>> {
        let doc = self.load_effective_document(channel)?;
        Ok(ast::get_value(&doc, key))
    }

    /// Sets a property via dot-path in the user override file only and persists it atomically
    pub fn set(&self, channel: &str, key: &str, value: &str) -> Result<()> {
        let mut doc = self.load_document(channel)?;
        ast::set_value(&mut doc, key, value)?;
        self.save_document(channel, &doc)?;
        info!("Updated [{}] {} = {}", channel, key, value);
        Ok(())
    }

    /// Удаляет ключ из пользовательского файла, возвращая значение к заводскому.
    pub fn reset(&self, channel: &str, key: &str) -> Result<bool> {
        let mut doc = self.load_document(channel)?;
        if !ast::remove_value(&mut doc, key) {
            return Ok(false);
        }

        let path = self.channel_path(channel);
        let rendered = doc.to_string();
        if rendered.trim().is_empty() {
            {
                let mut writes = self.recent_writes.lock().unwrap();
                writes.insert(channel.to_string(), Instant::now());
            }
            if path.exists() {
                fs::remove_file(&path)
                    .with_context(|| format!("Failed to remove empty config file {:?}", path))?;
            }
        } else {
            self.save_document(channel, &doc)?;
        }
        info!("Reset [{}] {} to default", channel, key);
        Ok(true)
    }

    /// Lists all effective properties for a channel (defaults + user overrides)
    pub fn list(&self, channel: &str) -> Result<Vec<(String, String)>> {
        let doc = self.load_effective_document(channel)?;
        Ok(ast::list_values(&doc))
    }

    /// Checks if a file modification was programmatic (within last 400ms)
    pub fn is_recent_programmatic_write(&self, channel: &str) -> bool {
        let mut writes = self.recent_writes.lock().unwrap();
        if let Some(&time) = writes.get(channel) {
            if time.elapsed().as_millis() < 400 {
                return true;
            }
        }
        writes.remove(channel);
        false
    }
}

/// Built-in fallback KDL text for standard Conchy channels when factory files are absent.
pub fn builtin_default_kdl(channel: &str) -> Option<&'static str> {
    match channel {
        "session" => Some(default_session_kdl()),
        "wm" => Some(default_wm_kdl()),
        "shell" => Some(default_shell_kdl()),
        "files" => Some(default_files_kdl()),
        "terminal" => Some(default_terminal_kdl()),
        _ => None,
    }
}

/// `$CONCHY_DEFAULTS_DIR` или `/usr/share/conchy/defaults`.
pub fn resolve_defaults_dir() -> PathBuf {
    if let Some(dir) = env::var_os("CONCHY_DEFAULTS_DIR").filter(|s| !s.is_empty()) {
        PathBuf::from(dir)
    } else {
        PathBuf::from(DEFAULT_SYSTEM_DEFAULTS_DIR)
    }
}

/// `$CONCHY_SYSTEM_CONFIG_DIR` или `/etc/conchy`.
pub fn resolve_system_dir() -> PathBuf {
    if let Some(dir) = env::var_os("CONCHY_SYSTEM_CONFIG_DIR").filter(|s| !s.is_empty()) {
        PathBuf::from(dir)
    } else {
        PathBuf::from(DEFAULT_SYSTEM_CONFIG_DIR)
    }
}

/// `$XDG_CONFIG_HOME/conchy`, иначе `~/.config/conchy`, иначе `/etc/conchy`.
fn default_base_dir() -> PathBuf {
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME").filter(|s| !s.is_empty()) {
        PathBuf::from(xdg).join("conchy")
    } else if let Some(home) = env::var_os("HOME").filter(|s| !s.is_empty()) {
        PathBuf::from(home).join(".config").join("conchy")
    } else {
        PathBuf::from("/etc/conchy")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_store_lifecycle() {
        let tmp = tempdir().unwrap();
        let store = ConfigStore::new(Some(tmp.path().to_path_buf())).unwrap();

        // Defaults should be created
        assert!(store.channel_path("session").exists());
        assert!(store.channel_path("wm").exists());
        assert!(store.channel_path("shell").exists());
        assert!(store.channel_path("files").exists());
        assert!(store.channel_path("terminal").exists());

        // Read default property
        let val = store.get("session", "session.socket-wait-timeout").unwrap();
        assert_eq!(val, Some("10".to_string()));

        // Mutate property
        store
            .set("session", "session.socket-wait-timeout", "25")
            .unwrap();
        let updated = store.get("session", "session.socket-wait-timeout").unwrap();
        assert_eq!(updated, Some("25".to_string()));

        // Check file on disk
        let raw = fs::read_to_string(store.channel_path("session")).unwrap();
        assert!(raw.contains("25"));
    }

    #[test]
    fn open_creates_only_requested_channel() {
        let tmp = tempdir().unwrap();
        let dir = tmp.path().join("conchy");
        let store = ConfigStore::open(Some(dir.clone()));
        assert!(!dir.exists(), "open ничего не создаёт");

        assert!(store.ensure_channel("files", default_files_kdl()).unwrap());
        assert!(
            !store.ensure_channel("files", "other").unwrap(),
            "существующий файл не трогаем"
        );
        assert!(store.channel_path("files").exists());
        assert!(
            !store.channel_path("session").exists(),
            "чужие каналы не создаются"
        );

        store.set("files", "view.show-hidden", "true").unwrap();
        assert_eq!(
            store.get("files", "view.show-hidden").unwrap(),
            Some("true".into())
        );
        let raw = fs::read_to_string(store.channel_path("files")).unwrap();
        assert!(
            raw.contains("// Ctrl+H"),
            "комментарии пользователя сохраняются"
        );
    }

    #[test]
    fn layered_defaults_and_reset_keep_user_overrides_minimal() {
        let tmp = tempdir().unwrap();
        let defaults = tmp.path().join("defaults");
        let user = tmp.path().join("user");
        fs::create_dir_all(&defaults).unwrap();
        fs::write(
            defaults.join("shell.kdl"),
            "bar {\n    position \"top\"\n    size 32.0\n}\n",
        )
        .unwrap();

        let store = ConfigStore::with_dirs(Some(defaults.clone()), Some(user.clone()));
        assert!(!user.exists(), "open/with_dirs не должен создавать файлы");
        assert_eq!(
            store.get("shell", "bar.position").unwrap(),
            Some("top".into())
        );
        assert_eq!(store.get("shell", "bar.size").unwrap(), Some("32".into()));

        // User overrides only bar.size; bar.position tracks factory updates.
        store.set("shell", "bar.size", "40").unwrap();
        let user_raw = fs::read_to_string(user.join("shell.kdl")).unwrap();
        assert!(!user_raw.contains("position"), "{user_raw}");
        assert!(user_raw.contains("size 40"), "{user_raw}");

        // Updating factory default reaches the user for non-overridden keys,
        // while keeping the user's override on bar.size.
        fs::write(
            defaults.join("shell.kdl"),
            "bar {\n    position \"bottom\"\n    size 36.0\n}\n",
        )
        .unwrap();
        assert_eq!(
            store.get("shell", "bar.position").unwrap(),
            Some("bottom".into())
        );
        assert_eq!(store.get("shell", "bar.size").unwrap(), Some("40".into()));

        // Resetting bar.size removes it from the user file and reveals the new factory default (36).
        assert!(store.reset("shell", "bar.size").unwrap());
        assert!(!user.join("shell.kdl").exists());
        assert_eq!(store.get("shell", "bar.size").unwrap(), Some("36".into()));
    }
}
