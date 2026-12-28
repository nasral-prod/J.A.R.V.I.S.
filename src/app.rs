use crate::audio::{spawn_audio_thread, AudioCmd, MusicSnapshot, TrackLite};
use crate::config::Config;
use crate::events::EventSink;
use crate::music::{self, Track};
use crate::notes::{self, NotesData};
use crate::reminders::{self, Reminder};
use crate::voice::{self, Voice};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;

pub struct App {
    pub events: EventSink,
    pub cfg: Arc<Mutex<Config>>,
    pub active: AtomicBool,
    pub ai_mode: AtomicBool,
    pub listening: AtomicBool,
    pub speaking: Arc<AtomicBool>,
    pub ai_busy: AtomicBool,
    pub voice_enabled: Arc<AtomicBool>,
    pub mic_threshold: AtomicU32,
    pub audio_tx: Sender<AudioCmd>,
    pub music: Arc<Mutex<MusicSnapshot>>,
    pub library: Mutex<Vec<Track>>,
    pub voice: Arc<Voice>,
    pub reminders: Mutex<Vec<Reminder>>,
    pub notes: Mutex<NotesData>,
    pub ai_history: Mutex<Vec<(String, String)>>,
    pub command_lock: Mutex<()>,
    pub shutdown_cancel: Mutex<Option<Arc<AtomicBool>>>,
    pub scanning: AtomicBool,
    pub started: AtomicBool,
    /// HWND главного окна (для скрытия/показа из команд и трея).
    pub hwnd: AtomicIsize,
}

pub fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl App {
    pub fn new(events: EventSink) -> Arc<Self> {
        let cfg = Arc::new(Mutex::new(Config::load()));
        let music = Arc::new(Mutex::new(MusicSnapshot::default()));
        let audio_tx = spawn_audio_thread(events.clone(), music.clone());
        let speaking = Arc::new(AtomicBool::new(false));
        let voice_enabled = Arc::new(AtomicBool::new(lock(&cfg).voice_enabled));
        let voice = Arc::new(Voice::new(
            events.clone(),
            audio_tx.clone(),
            speaking.clone(),
            voice_enabled.clone(),
            cfg.clone(),
        ));
        let reminders_list = reminders::load();
        let notes_data = notes::load();

        Arc::new(Self {
            events,
            cfg,
            active: AtomicBool::new(false),
            ai_mode: AtomicBool::new(false),
            listening: AtomicBool::new(false),
            speaking,
            ai_busy: AtomicBool::new(false),
            voice_enabled,
            mic_threshold: AtomicU32::new(0),
            audio_tx,
            music,
            library: Mutex::new(Vec::new()),
            voice,
            reminders: Mutex::new(reminders_list),
            notes: Mutex::new(notes_data),
            ai_history: Mutex::new(Vec::new()),
            command_lock: Mutex::new(()),
            shutdown_cancel: Mutex::new(None),
            scanning: AtomicBool::new(false),
            started: AtomicBool::new(false),
            hwnd: AtomicIsize::new(0),
        })
    }

    pub fn state_json(&self) -> Value {
        json!({
            "active": self.active.load(Ordering::SeqCst),
            "ai_mode": self.ai_mode.load(Ordering::SeqCst),
            "listening": self.listening.load(Ordering::SeqCst),
            "speaking": self.speaking.load(Ordering::SeqCst),
            "voice_enabled": self.voice_enabled.load(Ordering::SeqCst),
            "ai_busy": self.ai_busy.load(Ordering::SeqCst)
        })
    }

    pub fn emit_state(&self) {
        self.events.event("state", self.state_json());
        self.events.notify_state();
    }

    pub fn config_json(&self) -> Value {
        serde_json::to_value(&*lock(&self.cfg)).unwrap_or_default()
    }

    pub fn emit_config(&self) {
        self.events.event("config", self.config_json());
    }

    pub fn music_json(&self) -> Value {
        serde_json::to_value(&*lock(&self.music)).unwrap_or_default()
    }

    pub fn notes_json(&self) -> Value {
        serde_json::to_value(&*lock(&self.notes)).unwrap_or_default()
    }

    pub fn library_lite(&self) -> Vec<Value> {
        let lib = lock(&self.library);
        lib.iter()
            .enumerate()
            .map(|(i, t)| {
                json!({
                    "i": i,
                    "title": t.title,
                    "artist": t.artist,
                    "duration": t.duration
                })
            })
            .collect()
    }

    pub fn emit_library(&self) {
        self.events.event(
            "library",
            json!({
                "tracks": self.library_lite(),
                "scanning": self.scanning.load(Ordering::SeqCst)
            }),
        );
    }

    pub fn rescan_music(self: &Arc<Self>) {
        if self.scanning.swap(true, Ordering::SeqCst) {
            return;
        }
        self.events.event("library_scan", json!({ "scanning": true }));
        let folders = lock(&self.cfg).music_folders.clone();
        let tracks = music::scan_library(&folders);
        let count = tracks.len();
        let lite: Vec<TrackLite> = tracks
            .iter()
            .map(|t| TrackLite {
                title: t.title.clone(),
                artist: t.artist.clone(),
                duration: t.duration,
                path: t.path.clone(),
            })
            .collect();
        *lock(&self.library) = tracks;
        let _ = self.audio_tx.send(AudioCmd::SetLibrary(lite));
        self.scanning.store(false, Ordering::SeqCst);
        self.emit_library();
        self.events.event("library_scan", json!({ "scanning": false }));
        let word = match (count % 10, count % 100) {
            (1, n) if n != 11 => "трек",
            (2..=4, n) if !(12..=14).contains(&n) => "трека",
            _ => "треков",
        };
        self.events
            .log("system", &format!("Музыкальная библиотека: {count} {word}."));
    }

    pub fn start_background(self: &Arc<Self>) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let a = self.clone();
        thread::spawn(move || {
            voice::spawn_listener(a.clone());
            reminders::spawn_scheduler(a.clone());
            crate::discord::spawn_discord(a.clone());
            crate::system::spawn_system_ticker(a.events.clone());
            let auto = lock(&a.cfg).auto_start_listening;
            if auto {
                a.listening.store(true, Ordering::SeqCst);
                a.emit_state();
            }
            a.rescan_music();
        });
    }

    pub fn handle_request(self: &Arc<Self>, cmd: &str, args: &Value) -> Value {
        match cmd {
            "init" => {
                self.start_background();
                json!({
                    "ok": true,
                    "version": env!("CARGO_PKG_VERSION"),
                    "state": self.state_json(),
                    "config": self.config_json(),
                    "music": self.music_json(),
                    "library": self.library_lite(),
                    "notes": self.notes_json()
                })
            }
            "execute" => {
                let text = args
                    .get("text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if text.is_empty() {
                    return json!({ "ok": false });
                }
                self.events.log("user", &text);
                crate::commands::execute_command(self, &text, true);
                json!({ "ok": true })
            }
            "start_listening" => {
                self.listening.store(true, Ordering::SeqCst);
                self.emit_state();
                json!({ "ok": true })
            }
            "stop_listening" => {
                self.listening.store(false, Ordering::SeqCst);
                self.emit_state();
                json!({ "ok": true })
            }
            "stop_speaking" => {
                self.voice.stop_speaking();
                json!({ "ok": true })
            }
            "hide_window" => {
                crate::system::hide_window(self.hwnd.load(Ordering::SeqCst));
                self.events.notify_state();
                json!({ "ok": true })
            }
            "show_window" => {
                crate::system::show_window(self.hwnd.load(Ordering::SeqCst));
                self.events.notify_state();
                json!({ "ok": true })
            }
            "set_voice" => {
                let enabled = args
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                {
                    let mut cfg = lock(&self.cfg);
                    cfg.voice_enabled = enabled;
                    cfg.save();
                }
                self.voice_enabled.store(enabled, Ordering::SeqCst);
                self.emit_config();
                self.emit_state();
                json!({ "ok": true })
            }
            "music_play" => {
                if let Some(i) = args.get("index").and_then(|v| v.as_u64()) {
                    let _ = self.audio_tx.send(AudioCmd::PlayIndex(i as usize));
                }
                json!({ "ok": true })
            }
            "music_toggle" => {
                let _ = self.audio_tx.send(AudioCmd::TogglePause);
                json!({ "ok": true })
            }
            "music_next" => {
                let _ = self.audio_tx.send(AudioCmd::Next);
                json!({ "ok": true })
            }
            "music_prev" => {
                let _ = self.audio_tx.send(AudioCmd::Prev);
                json!({ "ok": true })
            }
            "music_stop" => {
                let _ = self.audio_tx.send(AudioCmd::Stop);
                json!({ "ok": true })
            }
            "music_resume" => {
                let _ = self.audio_tx.send(AudioCmd::Resume);
                json!({ "ok": true })
            }
            "music_seek" => {
                let secs = args
                    .get("seconds")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0);
                let _ = self.audio_tx.send(AudioCmd::Seek(secs));
                json!({ "ok": true })
            }
            "music_volume" => {
                let vol = args.get("volume").and_then(|v| v.as_u64()).unwrap_or(70);
                let _ = self.audio_tx.send(AudioCmd::SetVolume(vol.min(100) as u8));
                json!({ "ok": true })
            }
            "music_shuffle" => {
                let enabled = args
                    .get("enabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let _ = self.audio_tx.send(AudioCmd::SetShuffle(enabled));
                json!({ "ok": true })
            }
            "music_rescan" => {
                self.rescan_music();
                json!({ "ok": true, "library": self.library_lite() })
            }
            "music_add_folder" => {
                let path = args
                    .get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if path.is_empty() {
                    return json!({ "ok": false, "error": "Путь не указан" });
                }
                let p = std::path::Path::new(&path);
                if !p.is_dir() {
                    return json!({ "ok": false, "error": "Папка не найдена" });
                }
                let canonical = std::fs::canonicalize(p)
                    .map(|c| {
                        let s = c.to_string_lossy().to_string();
                        s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
                    })
                    .unwrap_or(path);
                {
                    let mut cfg = lock(&self.cfg);
                    if !cfg.music_folders.iter().any(|f| f == &canonical) {
                        cfg.music_folders.push(canonical.clone());
                        cfg.save();
                    }
                }
                self.emit_config();
                self.rescan_music();
                json!({ "ok": true, "config": self.config_json() })
            }
            "music_remove_folder" => {
                let path = args
                    .get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                {
                    let mut cfg = lock(&self.cfg);
                    cfg.music_folders.retain(|f| f != &path);
                    cfg.save();
                }
                self.emit_config();
                self.rescan_music();
                json!({ "ok": true, "config": self.config_json() })
            }
            "notes_add" => {
                let kind = args.get("kind").and_then(|v| v.as_str()).unwrap_or("note");
                let text = args
                    .get("text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if text.is_empty() {
                    return json!({ "ok": false, "error": "Пустой текст" });
                }
                if kind == "todo" {
                    notes::add_todo(self, &text);
                } else {
                    notes::add_note(self, &text);
                }
                json!({ "ok": true, "notes": self.notes_json() })
            }
            "notes_delete" => {
                let kind = args.get("kind").and_then(|v| v.as_str()).unwrap_or("note");
                let id = args.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
                notes::delete(self, kind, id);
                json!({ "ok": true, "notes": self.notes_json() })
            }
            "todo_toggle" => {
                let id = args.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
                notes::toggle_todo(self, id);
                json!({ "ok": true, "notes": self.notes_json() })
            }
            "notes_clear" => {
                let kind = args.get("kind").and_then(|v| v.as_str()).unwrap_or("note");
                if kind == "todo" {
                    notes::clear_todos(self);
                } else {
                    notes::clear_notes(self);
                }
                json!({ "ok": true, "notes": self.notes_json() })
            }
            "save_settings" => {
                let prev_autostart = lock(&self.cfg).autostart;
                {
                    let mut cfg = lock(&self.cfg);
                    if let Some(v) = args.get("city").and_then(|v| v.as_str()) {
                        let v = v.trim();
                        if !v.is_empty() {
                            cfg.city = v.to_string();
                        }
                    }
                    if let Some(v) = args.get("discord_client_id").and_then(|v| v.as_str()) {
                        cfg.discord_client_id = v.trim().to_string();
                    }
                    if let Some(v) = args.get("voice_enabled").and_then(|v| v.as_bool()) {
                        cfg.voice_enabled = v;
                    }
                    if let Some(v) = args
                        .get("auto_start_listening")
                        .and_then(|v| v.as_bool())
                    {
                        cfg.auto_start_listening = v;
                    }
                    if let Some(v) = args.get("minimize_to_tray").and_then(|v| v.as_bool()) {
                        cfg.minimize_to_tray = v;
                    }
                    if let Some(v) = args.get("autostart").and_then(|v| v.as_bool()) {
                        cfg.autostart = v;
                    }
                    if let Some(v) = args.get("voice_engine").and_then(|v| v.as_str()) {
                        cfg.voice_engine = v.to_string();
                    }
                    if let Some(v) = args.get("speech_rate").and_then(|v| v.as_f64()) {
                        cfg.speech_rate = (v as f32).clamp(0.5, 2.0);
                    }
                    if let Some(v) = args.get("edge_voice").and_then(|v| v.as_str()) {
                        cfg.edge_voice = v.to_string();
                    }
                    if let Some(v) = args.get("piper_voice").and_then(|v| v.as_str()) {
                        cfg.piper_voice = v.to_string();
                    }
                    if let Some(v) = args.get("elevenlabs_api_key").and_then(|v| v.as_str()) {
                        cfg.elevenlabs_api_key = v.trim().to_string();
                    }
                    if let Some(v) = args.get("elevenlabs_voice_id").and_then(|v| v.as_str()) {
                        cfg.elevenlabs_voice_id = v.trim().to_string();
                    }
                    if let Some(v) = args.get("elevenlabs_model").and_then(|v| v.as_str()) {
                        cfg.elevenlabs_model = v.to_string();
                    }
                    if let Some(v) = args.get("ai_provider").and_then(|v| v.as_str()) {
                        cfg.ai_provider = v.to_string();
                    }
                    if let Some(v) = args.get("ollama_url").and_then(|v| v.as_str()) {
                        let v = v.trim();
                        if !v.is_empty() {
                            cfg.ollama_url = v.to_string();
                        }
                    }
                    if let Some(v) = args.get("ollama_model").and_then(|v| v.as_str()) {
                        let v = v.trim();
                        if !v.is_empty() {
                            cfg.ollama_model = v.to_string();
                        }
                    }
                    cfg.save();
                }
                let (voice_on, autostart) = {
                    let cfg = lock(&self.cfg);
                    (cfg.voice_enabled, cfg.autostart)
                };
                self.voice_enabled.store(voice_on, Ordering::SeqCst);
                if autostart != prev_autostart {
                    crate::system::set_autostart(autostart);
                }
                self.emit_config();
                self.emit_state();
                json!({ "ok": true, "config": self.config_json() })
            }
            "piper_prepare" => {
                let voice = args
                    .get("voice")
                    .and_then(|v| v.as_str())
                    .unwrap_or("ru_RU-dmitri-medium")
                    .to_string();
                let events = self.events.clone();
                let log = move |msg: &str| events.log("system", msg);
                match crate::engines::ensure_piper(&voice, &log) {
                    Ok(_) => json!({ "ok": true }),
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
            "eleven_voices" => {
                let key = args
                    .get("api_key")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                match crate::engines::eleven_voices(key) {
                    Ok(list) => json!({
                        "ok": true,
                        "voices": list
                            .iter()
                            .map(|(id, name)| json!({ "id": id, "name": name }))
                            .collect::<Vec<_>>()
                    }),
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
            "get_library" => json!({ "ok": true, "tracks": self.library_lite() }),
            other => json!({ "ok": false, "error": format!("Неизвестная команда: {other}") }),
        }
    }
}
