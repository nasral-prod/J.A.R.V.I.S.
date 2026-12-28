use serde_json::{json, Value};
use std::sync::Arc;
use tao::event_loop::EventLoopProxy;

pub enum UserEvent {
    /// Выполнить JS в основном окне.
    Js(String),
    /// Состояние изменилось — обновить трей и оверлей.
    StateChanged,
    /// Текст текущей реплики ассистента для маленького всплывающего ответа.
    Subtitle(String),
    TrayShow,
    TrayToggleListen,
    TrayStopSpeak,
    TrayQuit,
}

/// Потокобезопасный мост из Rust в JavaScript (WebView) и в главный поток.
#[derive(Clone)]
pub struct EventSink {
    proxy: Arc<EventLoopProxy<UserEvent>>,
}

impl EventSink {
    pub fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        Self {
            proxy: Arc::new(proxy),
        }
    }

    fn eval(&self, js: String) {
        let _ = self.proxy.send_event(UserEvent::Js(js));
    }

    pub fn event(&self, kind: &str, data: Value) {
        let payload = json!({ "type": kind, "data": data }).to_string();
        if let Ok(lit) = serde_json::to_string(&payload) {
            self.eval(format!(
                "window.__jarvisEvent && window.__jarvisEvent({lit});"
            ));
        }
    }

    pub fn log(&self, sender: &str, text: &str) {
        self.event("log", json!({ "sender": sender, "text": text }));
    }

    pub fn status(&self, text: &str) {
        self.event("status", json!({ "text": text }));
    }

    pub fn reply(&self, id: u64, payload: &Value) {
        let payload_str = payload.to_string();
        if let Ok(lit) = serde_json::to_string(&payload_str) {
            self.eval(format!(
                "window.__jarvisReply && window.__jarvisReply({id}, {lit});"
            ));
        }
    }

    /// Уведомить главный поток об изменении состояния (трей, оверлей).
    pub fn notify_state(&self) {
        let _ = self.proxy.send_event(UserEvent::StateChanged);
    }

    /// Показать текст реплики в маленьком всплывающем ответе (пустая строка — скрыть).
    pub fn subtitle(&self, text: &str) {
        let _ = self
            .proxy
            .send_event(UserEvent::Subtitle(text.to_string()));
    }
}
