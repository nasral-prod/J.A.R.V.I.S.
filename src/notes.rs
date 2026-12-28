use crate::app::App;
use crate::config::data_dir;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct NoteItem {
    pub id: u64,
    pub text: String,
    #[serde(default)]
    pub created: i64,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct TodoItem {
    pub id: u64,
    pub text: String,
    #[serde(default)]
    pub done: bool,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct NotesData {
    #[serde(default)]
    pub notes: Vec<NoteItem>,
    #[serde(default)]
    pub todos: Vec<TodoItem>,
}

fn path() -> PathBuf {
    data_dir().join("notes.json")
}

pub fn load() -> NotesData {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(data: &NotesData) {
    if let Ok(text) = serde_json::to_string_pretty(data) {
        let _ = std::fs::write(path(), text);
    }
}

fn next_id(data: &NotesData) -> u64 {
    let a = data.notes.iter().map(|n| n.id).max().unwrap_or(0);
    let b = data.todos.iter().map(|t| t.id).max().unwrap_or(0);
    a.max(b) + 1
}

pub fn emit(app: &App) {
    let data = app.notes.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Ok(v) = serde_json::to_value(&data) {
        app.events.event("notes", v);
    }
}

pub fn add_note(app: &App, text: &str) -> NoteItem {
    let item = {
        let mut data = app.notes.lock().unwrap_or_else(|e| e.into_inner());
        let item = NoteItem {
            id: next_id(&data),
            text: text.trim().to_string(),
            created: chrono::Local::now().timestamp(),
        };
        data.notes.push(item.clone());
        save(&data);
        item
    };
    emit(app);
    item
}

pub fn add_todo(app: &App, text: &str) -> TodoItem {
    let item = {
        let mut data = app.notes.lock().unwrap_or_else(|e| e.into_inner());
        let item = TodoItem {
            id: next_id(&data),
            text: text.trim().to_string(),
            done: false,
        };
        data.todos.push(item.clone());
        save(&data);
        item
    };
    emit(app);
    item
}

pub fn delete(app: &App, kind: &str, id: u64) -> bool {
    let removed = {
        let mut data = app.notes.lock().unwrap_or_else(|e| e.into_inner());
        let before = data.notes.len() + data.todos.len();
        if kind == "todo" {
            data.todos.retain(|t| t.id != id);
        } else {
            data.notes.retain(|n| n.id != id);
        }
        let after = data.notes.len() + data.todos.len();
        if after != before {
            save(&data);
        }
        after != before
    };
    if removed {
        emit(app);
    }
    removed
}

pub fn toggle_todo(app: &App, id: u64) -> Option<bool> {
    let res = {
        let mut data = app.notes.lock().unwrap_or_else(|e| e.into_inner());
        let mut result = None;
        for t in data.todos.iter_mut() {
            if t.id == id {
                t.done = !t.done;
                result = Some(t.done);
                break;
            }
        }
        if result.is_some() {
            save(&data);
        }
        result
    };
    if res.is_some() {
        emit(app);
    }
    res
}

/// Отмечает выполненным первый незавершённый пункт списка, содержащий запрос.
pub fn complete_todo_by_text(app: &App, query: &str) -> Option<String> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let found = {
        let mut data = app.notes.lock().unwrap_or_else(|e| e.into_inner());
        let mut text = None;
        for t in data.todos.iter_mut() {
            if !t.done && t.text.to_lowercase().contains(&q) {
                t.done = true;
                text = Some(t.text.clone());
                break;
            }
        }
        if text.is_some() {
            save(&data);
        }
        text
    };
    if found.is_some() {
        emit(app);
    }
    found
}

pub fn clear_notes(app: &App) {
    {
        let mut data = app.notes.lock().unwrap_or_else(|e| e.into_inner());
        data.notes.clear();
        save(&data);
    }
    emit(app);
}

pub fn clear_todos(app: &App) {
    {
        let mut data = app.notes.lock().unwrap_or_else(|e| e.into_inner());
        data.todos.clear();
        save(&data);
    }
    emit(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_data_roundtrip() {
        let data = NotesData {
            notes: vec![NoteItem {
                id: 1,
                text: "идея".into(),
                created: 0,
            }],
            todos: vec![TodoItem {
                id: 2,
                text: "купить хлеб".into(),
                done: false,
            }],
        };
        let json = serde_json::to_string(&data).unwrap();
        let back: NotesData = serde_json::from_str(&json).unwrap();
        assert_eq!(back.notes[0].text, "идея");
        assert_eq!(back.todos[0].text, "купить хлеб");
    }
}
