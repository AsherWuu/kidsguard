use std::{
    collections::VecDeque,
    fs, io,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::config::MIN_STORAGE_BYTES;

#[derive(Debug, Clone)]
pub struct ClipboardItem {
    pub id: u64,
    pub text: String,
    pub bytes: usize,
    pub created_at: Instant,
    pub created_at_epoch_ms: u64,
}

#[derive(Debug)]
pub struct ClipboardHistory {
    items: VecDeque<ClipboardItem>,
    max_bytes: usize,
    total_bytes: usize,
    next_id: u64,
}

impl ClipboardHistory {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            items: VecDeque::new(),
            max_bytes: max_bytes.max(MIN_STORAGE_BYTES),
            total_bytes: 0,
            next_id: 1,
        }
    }

    pub fn load_from_file(path: &Path, max_bytes: usize) -> io::Result<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Self::new(max_bytes));
            }
            Err(error) => return Err(error),
        };

        let stored: StoredHistory = serde_json::from_str(&text).map_err(io::Error::other)?;
        Ok(Self::from_stored(stored, max_bytes))
    }

    pub fn save_to_file(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let stored = StoredHistory {
            version: 1,
            next_id: self.next_id,
            items: self
                .items
                .iter()
                .map(|item| StoredHistoryItem {
                    id: item.id,
                    text: item.text.clone(),
                    created_at_epoch_ms: item.created_at_epoch_ms,
                })
                .collect(),
        };
        let text = serde_json::to_string_pretty(&stored).map_err(io::Error::other)?;
        fs::write(path, text)
    }

    fn from_stored(stored: StoredHistory, max_bytes: usize) -> Self {
        let mut history = Self::new(max_bytes);
        let mut max_id = 0;

        for item in stored.items {
            if item.text.is_empty() {
                continue;
            }

            let bytes = item.text.len();
            if bytes > history.max_bytes {
                continue;
            }

            max_id = max_id.max(item.id);
            history.total_bytes += bytes;
            history.items.push_back(ClipboardItem {
                id: item.id,
                text: item.text,
                bytes,
                created_at: instant_from_epoch_ms(item.created_at_epoch_ms),
                created_at_epoch_ms: item.created_at_epoch_ms,
            });
        }

        history.next_id = stored.next_id.max(max_id.saturating_add(1)).max(1);
        history.trim_if_needed();
        history
    }

    pub fn push(&mut self, text: String) -> HistoryInsert {
        if text.is_empty() {
            return HistoryInsert::IgnoredEmpty;
        }

        if self.items.front().is_some_and(|item| item.text == text) {
            return HistoryInsert::IgnoredDuplicate;
        }

        let bytes = text.len();
        if bytes > self.max_bytes {
            return HistoryInsert::RejectedTooLarge { bytes };
        }

        let id = self.next_id;
        self.next_id += 1;
        self.total_bytes += bytes;
        self.items.push_front(ClipboardItem {
            id,
            text,
            bytes,
            created_at: Instant::now(),
            created_at_epoch_ms: current_epoch_ms(),
        });

        let removed = self.trim_if_needed();
        HistoryInsert::Inserted { id, removed }
    }

    pub fn set_max_bytes(&mut self, max_bytes: usize) -> usize {
        self.max_bytes = max_bytes.max(MIN_STORAGE_BYTES);
        self.trim_to(self.max_bytes)
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn items(&self) -> impl Iterator<Item = &ClipboardItem> {
        self.items.iter()
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let Some(index) = self.items.iter().position(|item| item.id == id) else {
            return false;
        };
        if let Some(item) = self.items.remove(index) {
            self.total_bytes = self.total_bytes.saturating_sub(item.bytes);
            true
        } else {
            false
        }
    }

    fn trim_if_needed(&mut self) -> usize {
        if self.total_bytes <= self.max_bytes {
            return 0;
        }

        // 超限后一次性释放 10% 缓冲，避免复制小文本时每条都触发淘汰。
        let target = self.max_bytes.saturating_sub(self.max_bytes / 10);
        self.trim_to(target)
    }

    fn trim_to(&mut self, target_bytes: usize) -> usize {
        let mut removed = 0;
        while self.total_bytes > target_bytes {
            let Some(oldest) = self.items.pop_back() else {
                break;
            };
            self.total_bytes = self.total_bytes.saturating_sub(oldest.bytes);
            removed += 1;
        }
        removed
    }
}

#[derive(Debug)]
pub enum HistoryInsert {
    Inserted { id: u64, removed: usize },
    IgnoredEmpty,
    IgnoredDuplicate,
    RejectedTooLarge { bytes: usize },
}

pub fn compact_preview(text: &str, max_chars: usize) -> String {
    let mut preview = text.replace(['\r', '\n', '\t'], " ");
    if preview.chars().count() > max_chars {
        preview = preview.chars().take(max_chars).collect::<String>();
        preview.push_str("...");
    }
    preview
}

pub fn age_label(age: Duration) -> String {
    let seconds = age.as_secs();
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m", seconds / 60)
    } else if seconds < 86_400 {
        format!("{}h", seconds / 3600)
    } else {
        format!("{}d", seconds / 86_400)
    }
}

pub fn bytes_to_mb(bytes: usize) -> f64 {
    bytes as f64 / 1024.0 / 1024.0
}

pub fn mb_to_bytes(mb: f64) -> usize {
    ((mb.max(1.0)) * 1024.0 * 1024.0).round() as usize
}

pub fn format_bytes(bytes: usize) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let bytes = bytes as f64;
    if bytes >= MB {
        format!("{:.2} MB", bytes / MB)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes / KB)
    } else {
        format!("{bytes:.0} B")
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredHistory {
    version: u8,
    next_id: u64,
    items: Vec<StoredHistoryItem>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredHistoryItem {
    id: u64,
    text: String,
    created_at_epoch_ms: u64,
}

fn current_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u128::from(u64::MAX)) as u64
}

fn instant_from_epoch_ms(epoch_ms: u64) -> Instant {
    let now = Instant::now();
    let age = current_epoch_ms().saturating_sub(epoch_ms);
    now.checked_sub(Duration::from_millis(age)).unwrap_or(now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs};

    #[test]
    fn trims_to_release_ten_percent_after_limit_is_exceeded() {
        let mut history = ClipboardHistory::new(MIN_STORAGE_BYTES);
        history.push("a".repeat(MIN_STORAGE_BYTES / 2));
        history.push("b".repeat(MIN_STORAGE_BYTES / 2));
        history.push("c".to_owned());

        assert!(history.total_bytes() <= MIN_STORAGE_BYTES - MIN_STORAGE_BYTES / 10);
        assert_eq!(history.len(), 2);
    }

    #[test]
    fn rejects_single_item_larger_than_storage_limit() {
        let mut history = ClipboardHistory::new(MIN_STORAGE_BYTES);
        let result = history.push("x".repeat(MIN_STORAGE_BYTES + 1));

        assert!(matches!(result, HistoryInsert::RejectedTooLarge { .. }));
        assert_eq!(history.len(), 0);
    }

    #[test]
    fn persists_and_restores_history_items() {
        let path =
            env::temp_dir().join(format!("rustcopy-history-test-{}.json", current_epoch_ms()));
        let mut history = ClipboardHistory::new(MIN_STORAGE_BYTES);
        history.push("first".to_owned());
        history.push("second".to_owned());

        history.save_to_file(&path).unwrap();
        let restored = ClipboardHistory::load_from_file(&path, MIN_STORAGE_BYTES).unwrap();
        let texts = restored
            .items()
            .map(|item| item.text.as_str())
            .collect::<Vec<_>>();

        let _ = fs::remove_file(path);

        assert_eq!(texts, ["second", "first"]);
        assert_eq!(restored.len(), 2);
        assert_eq!(restored.next_id, 3);
    }
}
