use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Config {
    /// Город по умолчанию для команды «погода».
    pub city: String,
    /// Озвучивать ответы ассистента.
    pub voice_enabled: bool,
    /// Движок озвучки: "auto" (Edge → SAPI → gTTS), "edge", "piper", "sapi", "gtts", "elevenlabs".
    pub voice_engine: String,
    /// Скорость речи SAPI (0.5–2.0, 1.0 — обычная).
    pub speech_rate: f32,
    /// Голос Microsoft Edge Neural TTS: ru-RU-DmitryNeural / ru-RU-SvetlanaNeural.
    pub edge_voice: String,
    /// Голос Piper (офлайн): ru_RU-dmitri-medium / ruslan / denis / irina.
    pub piper_voice: String,
    /// API-ключ ElevenLabs (пусто — движок недоступен).
    pub elevenlabs_api_key: String,
    /// Voice ID ElevenLabs.
    pub elevenlabs_voice_id: String,
    /// Модель ElevenLabs: eleven_flash_v2_5 / eleven_turbo_v2_5 / eleven_multilingual_v2.
    pub elevenlabs_model: String,
    /// Папки, в которых ищется локальная музыка.
    pub music_folders: Vec<String>,
    /// Client ID приложения Discord для Rich Presence (пусто — выключено).
    pub discord_client_id: String,
    /// Автоматически включать прослушивание микрофона при запуске.
    pub auto_start_listening: bool,
    /// Сворачивать окно в трей при закрытии (выход — через меню трея).
    pub minimize_to_tray: bool,
    /// Запускать J.A.R.V.I.S. при входе в Windows.
    pub autostart: bool,
    /// Провайдер ИИ: "pollinations" или "ollama".
    pub ai_provider: String,
    /// Адрес локального сервера Ollama.
    pub ollama_url: String,
    /// Модель Ollama.
    pub ollama_model: String,
}

impl Default for Config {
    fn default() -> Self {
        let mut folders = Vec::new();
        if let Some(music) = dirs::audio_dir() {
            folders.push(music.to_string_lossy().to_string());
        }
        Self {
            city: "Балашов".into(),
            voice_enabled: true,
            voice_engine: "auto".into(),
            speech_rate: 0.95,
            edge_voice: "ru-RU-DmitryNeural".into(),
            piper_voice: "ru_RU-dmitri-medium".into(),
            elevenlabs_api_key: String::new(),
            elevenlabs_voice_id: String::new(),
            elevenlabs_model: "eleven_flash_v2_5".into(),
            music_folders: folders,
            discord_client_id: String::new(),
            auto_start_listening: false,
            minimize_to_tray: true,
            autostart: false,
            ai_provider: "pollinations".into(),
            ollama_url: "http://localhost:11434".into(),
            ollama_model: "llama3.1".into(),
        }
    }
}

pub fn data_dir() -> PathBuf {
    let dir = dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("JARVIS");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

pub fn screenshots_dir() -> PathBuf {
    let dir = dirs::picture_dir()
        .unwrap_or_else(|| data_dir())
        .join("JARVIS");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

impl Config {
    pub fn load() -> Self {
        match std::fs::read_to_string(config_path()) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                eprintln!("config.json повреждён ({e}), используются настройки по умолчанию");
                Config::default()
            }),
            Err(_) => {
                let cfg = Config::default();
                cfg.save();
                cfg
            }
        }
    }

    pub fn save(&self) {
        match serde_json::to_string_pretty(self) {
            Ok(text) => {
                if let Err(e) = std::fs::write(config_path(), text) {
                    eprintln!("Не удалось сохранить конфигурацию: {e}");
                }
            }
            Err(e) => eprintln!("Не удалось сериализовать конфигурацию: {e}"),
        }
    }
}
