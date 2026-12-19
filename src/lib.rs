pub mod ast;
pub mod bus;
pub mod cli;
pub mod daemon;
pub mod gpu;
pub mod schema;
pub mod store;
pub mod watcher;

pub use ast::{
    get_value, list_values, merge_documents, merge_documents_mut, remove_value, set_value,
};
pub use bus::{ConfigClient, ConfigProxy, ConfigServer, DBUS_OBJECT_PATH, DBUS_SERVICE_NAME};
pub use daemon::Daemon;
pub use schema::appearance::{appearance_from_theme_kdl, Appearance, ColorScheme};
pub use schema::files::{parse_files_config, FilesConfig};
pub use schema::session::{
    parse_session_config, IdleConfig, SessionConfig, SessionRestoreConfig, SessionRestoreMode,
    SupervisedService,
};
pub use schema::terminal::{
    parse_terminal_config, render_starship_toml, render_terminal_kdl, FetchMode, PromptPreset,
    TerminalConfig,
};
pub use store::ConfigStore;
pub use watcher::FileWatcher;
