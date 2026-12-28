use crate::app::App;
use crate::audio::AudioCmd;
use crate::config::Config;
use crate::events::EventSink;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};
use serde_json::json;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const TTS_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";

fn http() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent(TTS_UA)
            .build()
            .expect("http client")
    })
}

// ─────────────────────────── Озвучка (gTTS-совместимый запрос) ───────────────────────────

/// Режет длинный текст на куски <= `max` символов по предложениям/словам.
pub fn split_tts_with_limit(text: &str, max: usize) -> Vec<String> {
    let mut sentences: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        current.push(ch);
        if matches!(ch, '.' | '!' | '?' | '\n' | ';') {
            let trimmed = current.trim().to_string();
            if !trimmed.is_empty() {
                sentences.push(trimmed);
            }
            current.clear();
        }
    }
    let trimmed = current.trim().to_string();
    if !trimmed.is_empty() {
        sentences.push(trimmed);
    }

    let mut chunks: Vec<String> = Vec::new();
    let mut buf = String::new();
    for sentence in sentences {
        if sentence.chars().count() <= max {
            if !buf.is_empty() && buf.chars().count() + sentence.chars().count() + 1 > max {
                chunks.push(buf.trim().to_string());
                buf.clear();
            }
            if !buf.is_empty() {
                buf.push(' ');
            }
            buf.push_str(&sentence);
        } else {
            if !buf.is_empty() {
                chunks.push(buf.trim().to_string());
                buf.clear();
            }
            for word in sentence.split_whitespace() {
                if !buf.is_empty() && buf.chars().count() + word.chars().count() + 1 > max {
                    chunks.push(buf.trim().to_string());
                    buf.clear();
                }
                if !buf.is_empty() {
                    buf.push(' ');
                }
                buf.push_str(word);
            }
            if !buf.is_empty() {
                chunks.push(buf.trim().to_string());
                buf.clear();
            }
        }
    }
    if !buf.trim().is_empty() {
        chunks.push(buf.trim().to_string());
    }
    chunks
}

pub fn split_tts(text: &str) -> Vec<String> {
    split_tts_with_limit(text, 180)
}

fn limit_text(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max).collect();
    if let Some(pos) = cut.rfind(['.', '!', '?', '\n']) {
        if pos > max / 3 {
            return cut[..=pos].to_string();
        }
    }
    if let Some(pos) = cut.rfind(' ') {
        return format!("{}…", &cut[..pos]);
    }
    format!("{cut}…")
}

pub fn fetch_tts(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("пустой текст".into());
    }
    let url = format!(
        "https://translate.google.com/translate_tts?ie=UTF-8&client=tw-ob&tl=ru&ttsspeed=1&total=1&idx=0&textlen={}&q={}",
        text.chars().count(),
        urlencoding::encode(text)
    );
    let resp = http().get(&url).send().map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().map_err(|e| e.to_string())?.to_vec();
    if bytes.len() < 512 {
        return Err("пустой ответ сервера озвучки".into());
    }
    Ok(bytes)
}

// ─────────────────────────── Голосовой движок ───────────────────────────

pub struct Voice {
    pub events: EventSink,
    pub audio_tx: Sender<AudioCmd>,
    pub speaking: Arc<AtomicBool>,
    pub enabled: Arc<AtomicBool>,
    pub cfg: Arc<Mutex<Config>>,
    tts_lock: Mutex<()>,
    cancel: AtomicBool,
}

impl Voice {
    pub fn new(
        events: EventSink,
        audio_tx: Sender<AudioCmd>,
        speaking: Arc<AtomicBool>,
        enabled: Arc<AtomicBool>,
        cfg: Arc<Mutex<Config>>,
    ) -> Self {
        Self {
            events,
            audio_tx,
            speaking,
            enabled,
            cfg,
            tts_lock: Mutex::new(()),
            cancel: AtomicBool::new(false),
        }
    }

    fn set_speaking(&self, value: bool) {
        self.speaking.store(value, Ordering::SeqCst);
        self.events.event("speaking", json!({ "speaking": value }));
        self.events.notify_state();
    }

    /// Немедленно замолчать (кнопка «Замолчать», меню трея).
    pub fn stop_speaking(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        let _ = self.audio_tx.send(AudioCmd::StopSpeaking);
        self.events.subtitle("");
        if self.speaking.swap(false, Ordering::SeqCst) {
            self.events.event("speaking", json!({ "speaking": false }));
            self.events.notify_state();
        }
    }

    /// Печатает реплику в лог и озвучивает её (длинный текст обрезается для речи).
    pub fn say(&self, text: &str) {
        self.say_with_limit(text, 700);
    }

    pub fn say_with_limit(&self, text: &str, max_speak: usize) {
        println!("J.A.R.V.I.S.: {text}");
        self.events.log("jarvis", text);
        if !self.enabled.load(Ordering::SeqCst) {
            return;
        }
        let _guard = self.tts_lock.lock().unwrap_or_else(|e| e.into_inner());
        self.cancel.store(false, Ordering::SeqCst);
        self.set_speaking(true);

        // Маленький всплывающий ответ на рабочем столе (до 2 строк).
        self.events.subtitle(&limit_text(text, 220));

        let cfg = self.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let spoken = limit_text(text, max_speak);
        match cfg.voice_engine.as_str() {
            "gtts" => self.speak_gtts(&spoken),
            "sapi" => {
                if !self.speak_sapi(&spoken, cfg.speech_rate) {
                    self.speak_gtts(&spoken);
                }
            }
            "edge" => {
                if !self.speak_edge(&spoken, &cfg.edge_voice, true) {
                    self.fallback_voice(&spoken, &cfg, "Edge TTS");
                }
            }
            "piper" => {
                if !self.speak_piper(&spoken, &cfg.piper_voice) {
                    self.fallback_voice(&spoken, &cfg, "Piper");
                }
            }
            "elevenlabs" => {
                if !self.speak_eleven(&spoken, &cfg) {
                    self.fallback_voice(&spoken, &cfg, "ElevenLabs");
                }
            }
            _ => {
                // Авто: Edge Neural (онлайн) → SAPI Pavel (офлайн) → Google TTS.
                if !self.speak_edge(&spoken, &cfg.edge_voice, false) {
                    if !self.speak_sapi(&spoken, cfg.speech_rate) {
                        self.speak_gtts(&spoken);
                    }
                }
            }
        }

        self.events.subtitle("");
        self.cancel.store(false, Ordering::SeqCst);
        self.set_speaking(false);
    }

    fn fallback_voice(&self, text: &str, cfg: &Config, engine_name: &str) {
        if self.cancel.load(Ordering::SeqCst) {
            return;
        }
        self.events.log(
            "system",
            &format!("{engine_name} недоступен — переключаюсь на резервный голос (SAPI)."),
        );
        if !self.speak_sapi(text, cfg.speech_rate) {
            self.speak_gtts(text);
        }
    }

    fn speak_edge(&self, text: &str, voice: &str, report: bool) -> bool {
        for chunk in split_tts_with_limit(text, 500) {
            if self.cancel.load(Ordering::SeqCst) {
                return true;
            }
            match crate::engines::edge_synth(&chunk, voice) {
                Ok(mp3) => {
                    if !self.wait_chunk(mp3, Duration::from_secs(120)) {
                        return true;
                    }
                }
                Err(e) => {
                    if report {
                        self.events.log("error", &format!("Edge TTS недоступен: {e}"));
                    }
                    return false;
                }
            }
        }
        true
    }

    fn speak_piper(&self, text: &str, voice: &str) -> bool {
        let events = self.events.clone();
        let log = move |msg: &str| events.log("system", msg);
        for chunk in split_tts_with_limit(text, 500) {
            if self.cancel.load(Ordering::SeqCst) {
                return true;
            }
            match crate::engines::piper_synth(&chunk, voice, &log) {
                Ok(wav) => {
                    if !self.wait_chunk(wav, Duration::from_secs(120)) {
                        return true;
                    }
                }
                Err(e) => {
                    self.events.log("error", &format!("Piper недоступен: {e}"));
                    return false;
                }
            }
        }
        true
    }

    fn speak_eleven(&self, text: &str, cfg: &Config) -> bool {
        for chunk in split_tts_with_limit(text, 500) {
            if self.cancel.load(Ordering::SeqCst) {
                return true;
            }
            match crate::engines::eleven_synth(
                &chunk,
                &cfg.elevenlabs_api_key,
                &cfg.elevenlabs_voice_id,
                &cfg.elevenlabs_model,
            ) {
                Ok(mp3) => {
                    if !self.wait_chunk(mp3, Duration::from_secs(120)) {
                        return true;
                    }
                }
                Err(e) => {
                    self.events.log("error", &format!("ElevenLabs: {e}"));
                    return false;
                }
            }
        }
        true
    }

    fn wait_chunk(&self, bytes: Vec<u8>, timeout: Duration) -> bool {
        let (ack_tx, ack_rx) = mpsc::channel();
        if self
            .audio_tx
            .send(AudioCmd::Speak {
                mp3: bytes,
                ack: ack_tx,
            })
            .is_err()
        {
            return false;
        }
        let _ = ack_rx.recv_timeout(timeout);
        !self.cancel.load(Ordering::SeqCst)
    }

    fn speak_sapi(&self, text: &str, rate: f32) -> bool {
        for chunk in split_tts_with_limit(text, 500) {
            if self.cancel.load(Ordering::SeqCst) {
                return true;
            }
            match crate::sapi::synthesize(&chunk, rate) {
                Ok(wav) => {
                    if !self.wait_chunk(wav, Duration::from_secs(180)) {
                        return true;
                    }
                }
                Err(e) => {
                    self.events.log("error", &format!("SAPI-озвучка недоступна: {e}"));
                    return false;
                }
            }
        }
        true
    }

    fn speak_gtts(&self, text: &str) {
        for chunk in split_tts(text) {
            if self.cancel.load(Ordering::SeqCst) {
                break;
            }
            match fetch_tts(&chunk) {
                Ok(mp3) => {
                    if !self.wait_chunk(mp3, Duration::from_secs(120)) {
                        break;
                    }
                }
                Err(e) => {
                    self.events
                        .log("error", &format!("Озвучка недоступна: {e}"));
                    break;
                }
            }
        }
    }
}

// ─────────────────────────── Распознавание речи ───────────────────────────

const GOOGLE_STT_KEY: &str = "AIzaSyBOti4mM-6x9WDnZIjIeyEU21OpBXqWBgw";

fn resample_to_16k(samples: &[f32], sample_rate: u32) -> Vec<i16> {
    if samples.is_empty() {
        return Vec::new();
    }
    let target = 16_000u32;
    if sample_rate == target {
        return samples
            .iter()
            .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0) as i16)
            .collect();
    }
    let ratio = sample_rate as f64 / target as f64;
    let out_len = (samples.len() as f64 / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = (pos - idx as f64) as f32;
        let a = samples.get(idx).copied().unwrap_or(0.0);
        let b = samples.get(idx + 1).copied().unwrap_or(a);
        let v = (a + (b - a) * frac).clamp(-1.0, 1.0);
        out.push((v * 32767.0) as i16);
    }
    out
}

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f32 = samples.iter().map(|s| s * s).sum();
    (sum / samples.len() as f32).sqrt()
}

fn recognize_google(pcm: &[i16]) -> Result<Option<String>, String> {
    let mut body = Vec::with_capacity(pcm.len() * 2);
    for s in pcm {
        let _ = body.write_all(&s.to_le_bytes());
    }
    let url = format!(
        "https://www.google.com/speech-api/v2/recognize?client=chromium&lang=ru-RU&output=json&key={GOOGLE_STT_KEY}"
    );
    let resp = http()
        .post(&url)
        .header("Content-Type", "audio/l16; rate=16000")
        .body(body)
        .send()
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let text = resp.text().map_err(|e| e.to_string())?;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if let Some(transcript) = v["result"][0]["alternative"][0]["transcript"].as_str() {
            if !transcript.trim().is_empty() {
                return Ok(Some(transcript.trim().to_string()));
            }
        }
    }
    Ok(None)
}

fn build_input_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: SampleFormat,
    channels: usize,
    buffer: Arc<Mutex<Vec<f32>>>,
) -> Result<cpal::Stream, String> {
    fn run<T>(
        device: &cpal::Device,
        config: &cpal::StreamConfig,
        channels: usize,
        buffer: Arc<Mutex<Vec<f32>>>,
    ) -> Result<cpal::Stream, cpal::Error>
    where
        T: SizedSample + Send + 'static,
        f32: FromSample<T>,
    {
        let ch = channels.max(1);
        device.build_input_stream(
            config.clone(),
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                if let Ok(mut guard) = buffer.lock() {
                    for frame in data.chunks(ch) {
                        let mut sum = 0.0f32;
                        for s in frame {
                            sum += f32::from_sample(*s);
                        }
                        guard.push(sum / frame.len() as f32);
                    }
                    let max_len = 48_000 * 15;
                    if guard.len() > max_len {
                        let drain = guard.len() - max_len;
                        guard.drain(..drain);
                    }
                }
            },
            |err| eprintln!("Ошибка входа микрофона: {err}"),
            None,
        )
    }

    match format {
        SampleFormat::F32 => run::<f32>(device, config, channels, buffer),
        SampleFormat::I16 => run::<i16>(device, config, channels, buffer),
        SampleFormat::I32 => run::<i32>(device, config, channels, buffer),
        SampleFormat::U16 => run::<u16>(device, config, channels, buffer),
        SampleFormat::I8 => run::<i8>(device, config, channels, buffer),
        SampleFormat::U8 => run::<u8>(device, config, channels, buffer),
        other => return Err(format!("формат микрофона {other:?} не поддерживается")),
    }
    .map_err(|e| e.to_string())
}

/// Записывает одну фразу с микрофона и распознаёт её.
fn capture_phrase(app: &Arc<App>) -> Result<Option<String>, String> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| "устройство не найдено".to_string())?;
    let supported = device
        .default_input_config()
        .map_err(|e| format!("нет доступа к микрофону: {e}"))?;
    let sample_rate = supported.sample_rate();
    let channels = supported.channels() as usize;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();

    let buffer: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
    let stream = build_input_stream(&device, &config, format, channels, buffer.clone())?;
    stream.play().map_err(|e| e.to_string())?;

    let mut threshold = f32::from_bits(app.mic_threshold.load(Ordering::Relaxed));
    if threshold <= 0.0 {
        app.events.status("Калибровка микрофона...");
        thread::sleep(Duration::from_millis(600));
        let noise = {
            let guard = buffer.lock().unwrap_or_else(|e| e.into_inner());
            rms(&guard)
        };
        threshold = (noise * 4.0).clamp(0.008, 0.2);
        app.mic_threshold
            .store(threshold.to_bits(), Ordering::Relaxed);
        app.events.status("Микрофон готов");
    }
    app.events.status("Слушаю...");

    let started = Instant::now();
    let mut speech_started = false;
    let mut speech_start_idx = 0usize;
    let mut last_voice = Instant::now();
    let mut processed = 0usize;

    loop {
        thread::sleep(Duration::from_millis(40));
        if !app.listening.load(Ordering::SeqCst) || app.speaking.load(Ordering::SeqCst) {
            return Ok(None);
        }
        let (chunk_rms, total_len) = {
            let guard = buffer.lock().unwrap_or_else(|e| e.into_inner());
            let len = guard.len();
            if len > processed {
                (rms(&guard[processed..len]), len)
            } else {
                (0.0, len)
            }
        };
        if total_len > processed {
            processed = total_len;
        }

        if !speech_started {
            if chunk_rms > threshold {
                speech_started = true;
                speech_start_idx = processed.saturating_sub((sample_rate as usize) / 5);
                last_voice = Instant::now();
            } else if started.elapsed() > Duration::from_millis(2500) {
                return Ok(None);
            }
        } else {
            if chunk_rms > threshold {
                last_voice = Instant::now();
            }
            if last_voice.elapsed() > Duration::from_millis(750)
                || started.elapsed() > Duration::from_secs(8)
            {
                break;
            }
        }
    }

    drop(stream);
    let samples: Vec<f32> = {
        let guard = buffer.lock().unwrap_or_else(|e| e.into_inner());
        if speech_start_idx >= guard.len() {
            Vec::new()
        } else {
            guard[speech_start_idx..].to_vec()
        }
    };
    if samples.len() < (sample_rate as usize) / 4 {
        return Ok(None);
    }
    let pcm = resample_to_16k(&samples, sample_rate);
    app.events.status("Распознаю...");
    recognize_google(&pcm).map(|opt| opt.map(|t| t.to_lowercase()))
}

fn listener_loop(app: Arc<App>) {
    loop {
        if !app.listening.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        if app.speaking.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        match capture_phrase(&app) {
            Ok(Some(text)) => {
                let text = text.trim().to_string();
                if text.is_empty() {
                    continue;
                }
                app.events.status(&format!("Вы: {text}"));
                app.events.log("user", &text);
                crate::commands::execute_command(&app, &text, false);
            }
            Ok(None) => {}
            Err(e) => {
                app.events.status("Микрофон не найден");
                app.events.log("error", &format!("Микрофон: {e}"));
                app.listening.store(false, Ordering::SeqCst);
                app.emit_state();
                thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

pub fn spawn_listener(app: Arc<App>) {
    thread::spawn(move || listener_loop(app));
}

/// Диагностика микрофона для `--selftest`.
pub fn mic_selftest() -> String {
    let host = cpal::default_host();
    let Some(device) = host.default_input_device() else {
        return "микрофон не найден".into();
    };
    let name = device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| "?".into());
    let Ok(supported) = device.default_input_config() else {
        return format!("{name}: нет конфигурации входа");
    };
    let sr = supported.sample_rate();
    let channels = supported.channels() as usize;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let buffer: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
    let stream = match build_input_stream(&device, &config, format, channels, buffer.clone()) {
        Ok(s) => s,
        Err(e) => return format!("{name}: ошибка потока: {e}"),
    };
    if let Err(e) = stream.play() {
        return format!("{name}: не удалось запустить поток: {e}");
    }
    thread::sleep(Duration::from_millis(700));
    let level = {
        let guard = buffer.lock().unwrap_or_else(|e| e.into_inner());
        rms(&guard)
    };
    drop(stream);
    format!("{name}: {sr} Гц, каналов {channels}, {format:?}, RMS={level:.4}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_tts_respects_limit() {
        let long = "Привет, сэр! ".repeat(60);
        let chunks = split_tts(&long);
        assert!(chunks.len() > 1);
        assert!(chunks.iter().all(|c| c.chars().count() <= 180));
        assert!(!chunks.iter().any(|c| c.is_empty()));
    }

    #[test]
    fn limit_text_cuts_on_sentence() {
        let text = "Первое предложение. Второе очень длинное предложение, которое не поместится.";
        let cut = limit_text(text, 30);
        assert!(cut.chars().count() <= 31);
        assert!(cut.starts_with("Первое"));
    }
}
