use anyhow::{Context, Result};
use notify::{
    Config as NotifyConfig, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher,
};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::sleep;
use tracing::{debug, info, warn};
use zbus::Connection;

use crate::bus::{ConfigServer, DBUS_OBJECT_PATH};
use crate::store::ConfigStore;

const WINDOW: Duration = Duration::from_millis(100);
const QUEUE_CAPACITY: usize = 256;

pub struct FileWatcher {
    store: ConfigStore,
    dbus_conn: Connection,
}

impl FileWatcher {
    pub fn new(store: ConfigStore, dbus_conn: Connection) -> Self {
        Self { store, dbus_conn }
    }

    /// Initializes in-memory snapshot of all existing channels
    pub async fn initialize_snapshot(&self) {
        let mut channels = ["session", "wm", "shell", "files", "terminal"]
            .map(str::to_owned)
            .to_vec();
        for dir in std::iter::once(self.store.base_dir()).chain(self.store.defaults_dir()) {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    if let Some(channel) = channel_name(&entry.path()) {
                        if !channels.contains(&channel) {
                            channels.push(channel);
                        }
                    }
                }
            }
        }
        let mut cache = self.store.snapshot.lock().await;

        for ch in channels {
            if let Ok(entries) = self.store.list(&ch) {
                let map: HashMap<String, String> = entries.into_iter().collect();
                cache.channels.insert(ch, map);
            }
        }
    }

    /// Starts watching base_dir for *.kdl changes in a background tokio task
    pub async fn start(self: Arc<Self>) -> Result<()> {
        let base_dir = self.store.base_dir().to_path_buf();
        std::fs::create_dir_all(&base_dir)
            .with_context(|| format!("Failed to create config directory {:?}", base_dir))?;
        let (tx, rx) = mpsc::channel(QUEUE_CAPACITY);

        let mut watcher = RecommendedWatcher::new(
            move |res| {
                // notify runs this callback on its backend thread. Apply backpressure
                // there when the queue is full so the last edit cannot be lost.
                match res {
                    Ok(event) => {
                        for channel in event_channels(event) {
                            if tx.blocking_send(channel).is_err() {
                                break;
                            }
                        }
                    }
                    Err(e) => warn!("Notify watcher error: {}", e),
                }
            },
            NotifyConfig::default().with_poll_interval(Duration::from_millis(200)),
        )
        .context("Failed to initialize notify watcher")?;

        watcher
            .watch(&base_dir, RecursiveMode::NonRecursive)
            .with_context(|| format!("Failed to watch directory {:?}", base_dir))?;

        if let Some(defaults_dir) = self.store.defaults_dir() {
            if defaults_dir.is_dir() {
                let _ = watcher.watch(defaults_dir, RecursiveMode::NonRecursive);
            }
        }

        self.initialize_snapshot().await;
        info!("Inotify watcher active on {:?}", base_dir);

        tokio::spawn(async move {
            // Drop the receiver first on cancellation to unblock a full queue.
            let _watcher = watcher;
            let mut receiver = rx;
            while let Some(channels) = next_batch(&mut receiver).await {
                for channel in channels {
                    self.diff_and_notify(&channel).await;
                }
            }
        });

        Ok(())
    }

    async fn diff_and_notify(&self, channel: &str) {
        let mut cache = self.store.snapshot.lock().await;
        let changed_keys = match cache.diff(&self.store, channel) {
            Ok(entries) => entries,
            Err(e) => {
                debug!("Could not read entries for channel [{}]: {}", channel, e);
                return;
            }
        };

        if changed_keys.is_empty() {
            return;
        }

        info!(
            "Detected manual file edit in [{}.kdl]: {} properties changed",
            channel,
            changed_keys.len()
        );

        // Broadcast PropertyChanged signal for each modified property
        if let Ok(object_server) = self
            .dbus_conn
            .object_server()
            .interface::<_, ConfigServer>(DBUS_OBJECT_PATH)
            .await
        {
            let emitter = object_server.signal_emitter();
            for (k, v) in changed_keys {
                info!(
                    "Broadcasting manual change via D-Bus: [{}] {} = {}",
                    channel, k, v
                );
                let _ = ConfigServer::property_changed(emitter, channel, &k, &v).await;
            }
        }
    }
}

impl crate::store::Snapshot {
    fn diff(&mut self, store: &ConfigStore, channel: &str) -> Result<Vec<(String, String)>> {
        let current_entries = store.list(channel)?;
        let current_map: HashMap<String, String> = current_entries.into_iter().collect();

        let previous_map = self.channels.entry(channel.to_string()).or_default();

        let mut changed_keys = Vec::new();

        // Detect changed or added keys
        for (k, new_val) in &current_map {
            if previous_map.get(k) != Some(new_val) {
                changed_keys.push((k.clone(), new_val.clone()));
            }
        }
        // Detect removed keys that had no factory fallback
        for k in previous_map.keys() {
            if !current_map.contains_key(k) {
                changed_keys.push((k.clone(), String::new()));
            }
        }

        // Update cache
        *previous_map = current_map;

        Ok(changed_keys)
    }
}

fn channel_name(path: &std::path::Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    if name.starts_with('.') {
        return None;
    }
    name.strip_suffix(".kdl").map(str::to_owned)
}

fn event_channels(event: Event) -> impl Iterator<Item = String> {
    let relevant = matches!(
        event.kind,
        EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_)
    );
    event.paths.into_iter().filter_map(
        move |path| {
            if relevant {
                channel_name(&path)
            } else {
                None
            }
        },
    )
}

async fn next_batch(receiver: &mut mpsc::Receiver<String>) -> Option<Vec<String>> {
    let mut channels = vec![receiver.recv().await?];
    let deadline = sleep(WINDOW);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            biased;
            _ = &mut deadline => break,
            next = receiver.recv() => {
                let Some(channel) = next else { break };
                if !channels.contains(&channel) {
                    channels.push(channel);
                    if channels.len() == QUEUE_CAPACITY {
                        break;
                    }
                }
            }
        }
    }
    Some(channels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Snapshot;
    use notify::event::{AccessKind, ModifyKind, RenameMode};
    use std::path::PathBuf;
    use tokio::time::Instant;

    #[test]
    fn filters_temporary_paths_and_keeps_both_rename_endpoints() {
        let event = Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
            .add_path(PathBuf::from(".probe.kdl"))
            .add_path(PathBuf::from(".probe.tmp"))
            .add_path(PathBuf::from("first.kdl"))
            .add_path(PathBuf::from("second.kdl"));
        assert_eq!(
            event_channels(event).collect::<Vec<_>>(),
            ["first", "second"]
        );
        let access = Event::new(EventKind::Access(AccessKind::Any)).add_path("probe.kdl".into());
        assert_eq!(event_channels(access).count(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn repeated_events_do_not_extend_the_window_or_reorder_channels() {
        let (tx, mut rx) = mpsc::channel(QUEUE_CAPACITY);
        let start = Instant::now();
        tx.send("probe".into()).await.unwrap();
        let writer = tokio::spawn(async move {
            for _ in 0..15 {
                sleep(Duration::from_millis(10)).await;
                tx.send("probe".into()).await.unwrap();
                tx.send("final".into()).await.unwrap();
            }
        });
        assert_eq!(next_batch(&mut rx).await.unwrap(), ["probe", "final"]);
        assert_eq!(start.elapsed(), WINDOW);
        assert_eq!(next_batch(&mut rx).await.unwrap(), ["probe", "final"]);
        writer.await.unwrap();
        assert!(next_batch(&mut rx).await.is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn saturated_queue_preserves_last_event_and_flushes_on_close() {
        let (tx, mut rx) = mpsc::channel(QUEUE_CAPACITY);
        let writer = tokio::spawn(async move {
            for _ in 0..QUEUE_CAPACITY * 2 {
                tx.send("probe".into()).await.unwrap();
            }
            tx.send("final".into()).await.unwrap();
        });
        assert_eq!(next_batch(&mut rx).await.unwrap(), ["probe", "final"]);
        writer.await.unwrap();
        assert!(next_batch(&mut rx).await.is_none());
    }

    #[test]
    fn invalid_edit_preserves_snapshot_and_removal_restores_defaults() {
        let defaults = tempfile::tempdir().unwrap();
        let user = tempfile::tempdir().unwrap();
        let store = ConfigStore::with_dirs(Some(defaults.path().into()), Some(user.path().into()));
        let path = store.channel_path("probe");
        std::fs::write(defaults.path().join("probe.kdl"), "value 1\n").unwrap();
        let mut snapshot = Snapshot::default();
        snapshot.diff(&store, "probe").unwrap();
        std::fs::write(&path, "value {").unwrap();
        assert!(snapshot.diff(&store, "probe").is_err());
        std::fs::write(&path, "value 2\n").unwrap();
        assert_eq!(
            snapshot.diff(&store, "probe").unwrap(),
            [("value".into(), "2".into())]
        );
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            snapshot.diff(&store, "probe").unwrap(),
            [("value".into(), "1".into())]
        );
    }

    #[test]
    fn direct_signal_only_updates_its_key_and_manual_edits_remain_visible() {
        let user = tempfile::tempdir().unwrap();
        let store = ConfigStore::with_dirs(None, Some(user.path().into()));
        let path = store.channel_path("probe");
        let mut snapshot = Snapshot::default();
        std::fs::write(&path, "value 1\nother 1\n").unwrap();
        snapshot.diff(&store, "probe").unwrap();
        std::fs::write(&path, "value 1\nother 2\n").unwrap();
        store.set("probe", "value", "3").unwrap();
        snapshot.record_signal("probe", "value", Some("3".into()));
        assert_eq!(
            snapshot.diff(&store, "probe").unwrap(),
            [("other".into(), "2".into())]
        );
        std::fs::write(&path, "value 4\nother 2\n").unwrap();
        assert_eq!(
            snapshot.diff(&store, "probe").unwrap(),
            [("value".into(), "4".into())]
        );
        store.reset("probe", "value").unwrap();
        snapshot.record_signal("probe", "value", None);
        assert!(snapshot.diff(&store, "probe").unwrap().is_empty());
    }
}
