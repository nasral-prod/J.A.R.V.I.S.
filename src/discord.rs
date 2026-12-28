use crate::app::App;
use discord_rich_presence::activity::Activity;
use discord_rich_presence::{DiscordIpc, DiscordIpcClient};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        text.chars().take(max.saturating_sub(1)).collect::<String>() + "…"
    }
}

fn current_activity(app: &App) -> Option<(String, String)> {
    let music = app.music.lock().ok()?.clone();
    if music.playing && music.has_track {
        let mut state = if music.artist.is_empty() {
            music.title.clone()
        } else {
            format!("{} — {}", music.title, music.artist)
        };
        state = truncate_chars(&state, 128);
        if state.chars().count() < 2 {
            state.push(' ');
        }
        return Some(("Слушает музыку".into(), state));
    }
    if app.speaking.load(Ordering::Relaxed) {
        return Some(("J.A.R.V.I.S.".into(), "Говорит".into()));
    }
    if app.ai_busy.load(Ordering::Relaxed) {
        return Some(("J.A.R.V.I.S.".into(), "Думает над ответом".into()));
    }
    if app.listening.load(Ordering::Relaxed) {
        return Some(("J.A.R.V.I.S.".into(), "Слушает микрофон".into()));
    }
    if app.ai_mode.load(Ordering::Relaxed) {
        return Some(("J.A.R.V.I.S.".into(), "ИИ-режим".into()));
    }
    None
}

/// Фоновый поток Discord Rich Presence: показывает в статусе Discord,
/// что делает ассистент (слушает, говорит, какую музыку играет).
pub fn spawn_discord(app: Arc<App>) {
    thread::spawn(move || {
        let mut client: Option<DiscordIpcClient> = None;
        let mut connected_id = String::new();
        let mut last_try = Instant::now() - Duration::from_secs(30);
        let mut last_activity: Option<(String, String)> = None;
        let mut last_status = String::new();

        loop {
            let wanted_id = {
                let cfg = app.cfg.lock().unwrap_or_else(|e| e.into_inner());
                cfg.discord_client_id.trim().to_string()
            };

            let status = if wanted_id.is_empty() {
                "disabled"
            } else if client.is_some() {
                "connected"
            } else {
                "waiting"
            };
            if status != last_status {
                last_status = status.to_string();
                app.events.event("discord", json!({ "status": status }));
            }

            if wanted_id.is_empty() {
                if let Some(mut c) = client.take() {
                    let _ = c.close();
                }
                connected_id.clear();
                last_activity = None;
                thread::sleep(Duration::from_secs(1));
                continue;
            }

            if client.is_none() || connected_id != wanted_id {
                if let Some(mut c) = client.take() {
                    let _ = c.close();
                }
                connected_id.clear();
                last_activity = None;
                if last_try.elapsed() >= Duration::from_secs(8) {
                    last_try = Instant::now();
                    let mut c = DiscordIpcClient::new(&wanted_id);
                    match c.connect() {
                        Ok(()) => {
                            client = Some(c);
                            connected_id = wanted_id.clone();
                            app.events.log(
                                "system",
                                "Discord Rich Presence подключён — статус виден в Discord.",
                            );
                        }
                        Err(_) => {
                            // Discord не запущен или неверный Client ID — попробуем позже.
                        }
                    }
                }
            }

            if let Some(c) = client.as_mut() {
                let desired = current_activity(&app);
                if desired != last_activity {
                    let result = match &desired {
                        Some((details, state)) => c.set_activity(
                            Activity::new()
                                .details(details.clone())
                                .state(state.clone()),
                        ),
                        None => c.clear_activity(),
                    };
                    match result {
                        Ok(()) => last_activity = desired,
                        Err(_) => {
                            client = None;
                            connected_id.clear();
                            last_activity = None;
                        }
                    }
                }
            }

            thread::sleep(Duration::from_millis(1200));
        }
    });
}
