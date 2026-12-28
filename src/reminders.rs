use crate::app::App;
use crate::config::data_dir;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Reminder {
    pub id: u64,
    pub text: String,
    /// Unix-время (секунды), когда напомнить.
    pub due: i64,
    #[serde(default)]
    pub done: bool,
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn path() -> std::path::PathBuf {
    data_dir().join("reminders.json")
}

pub fn load() -> Vec<Reminder> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(list: &[Reminder]) {
    if let Ok(text) = serde_json::to_string_pretty(list) {
        let _ = std::fs::write(path(), text);
    }
}

/// Добавляет напоминание и возвращает его.
pub fn add(app: &App, text: &str, due: i64) -> Reminder {
    let mut list = app.reminders.lock().unwrap_or_else(|e| e.into_inner());
    let id = list.iter().map(|r| r.id).max().unwrap_or(0) + 1;
    let reminder = Reminder {
        id,
        text: text.to_string(),
        due,
        done: false,
    };
    list.push(reminder.clone());
    // Чистим старые выполненные записи, чтобы файл не рос бесконечно.
    list.retain(|r| !r.done || r.due > now_unix() - 7 * 24 * 3600);
    save(&list);
    reminder
}

pub fn spawn_scheduler(app: Arc<App>) {
    thread::spawn(move || loop {
        let now = now_unix();
        let due_texts: Vec<String> = {
            let mut list = app.reminders.lock().unwrap_or_else(|e| e.into_inner());
            let mut due = Vec::new();
            for r in list.iter_mut() {
                if !r.done && r.due <= now {
                    r.done = true;
                    due.push(r.text.clone());
                }
            }
            if !due.is_empty() {
                save(&list);
            }
            due
        };
        for text in due_texts {
            app.voice.say(&format!("Напоминаю, сэр: {text}"));
        }
        thread::sleep(Duration::from_secs(1));
    });
}
