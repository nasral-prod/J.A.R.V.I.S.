//! Дополнительные движки озвучки: Microsoft Edge Neural TTS, Piper (офлайн), ElevenLabs.

use crate::config::data_dir;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36";
const PIPER_ZIP_URL: &str =
    "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_windows_amd64.zip";
const PIPER_VOICES_BASE: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/main";

fn http_client(timeout_secs: u64) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(UA)
        .build()
        .map_err(|e| e.to_string())
}

// ─────────────────────────── Microsoft Edge Neural TTS ───────────────────────────

/// Голоса Edge: "ru-RU-DmitryNeural" (мужской), "ru-RU-SvetlanaNeural" (женский).
pub fn edge_synth(text: &str, voice_short: &str) -> Result<Vec<u8>, String> {
    use edge_tts_rust::{EdgeTtsClient, SpeakOptions};
    use std::sync::OnceLock;

    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    let rt = RT.get_or_init(|| tokio::runtime::Runtime::new().expect("tokio runtime"));
    let voice = match voice_short {
        "ru-RU-SvetlanaNeural" => "ru-RU-SvetlanaNeural",
        _ => "ru-RU-DmitryNeural",
    };
    let result = rt
        .block_on(async {
            let client = EdgeTtsClient::new()?;
            client
                .synthesize(
                    text,
                    SpeakOptions {
                        voice: voice.to_string(),
                        output_format: "audio-24khz-48kbitrate-mono-mp3".to_string(),
                        ..SpeakOptions::default()
                    },
                )
                .await
        })
        .map_err(|e| format!("Edge TTS: {e}"))?;
    if result.audio.len() < 512 {
        return Err("Edge TTS: пустой ответ".into());
    }
    Ok(result.audio)
}

// ─────────────────────────── Piper (офлайн, CPU) ───────────────────────────

pub fn piper_voice_label(voice: &str) -> &'static str {
    match voice {
        "ru_RU-ruslan-medium" => "Ruslan",
        "ru_RU-denis-medium" => "Denis",
        "ru_RU-irina-medium" => "Irina",
        _ => "Dmitri",
    }
}

fn piper_dir() -> PathBuf {
    data_dir().join("piper")
}

fn piper_exe() -> PathBuf {
    piper_dir().join("piper.exe")
}

fn piper_voice_paths(voice: &str) -> (PathBuf, PathBuf) {
    let dir = piper_dir().join("voices");
    (
        dir.join(format!("{voice}.onnx")),
        dir.join(format!("{voice}.onnx.json")),
    )
}

fn download_to_file(
    client: &reqwest::blocking::Client,
    url: &str,
    dest: &Path,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut resp = client.get(url).send().map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let tmp = dest.with_extension("part");
    let mut file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
    std::io::copy(&mut resp, &mut file).map_err(|e| e.to_string())?;
    drop(file);
    std::fs::rename(&tmp, dest).map_err(|e| e.to_string())?;
    Ok(())
}

fn ensure_piper_binary(
    client: &reqwest::blocking::Client,
    log: &dyn Fn(&str),
) -> Result<PathBuf, String> {
    let exe = piper_exe();
    if exe.is_file() {
        return Ok(exe);
    }
    log("Скачиваю офлайн-движок Piper (~21 МБ)…");
    let zip_path = data_dir().join("piper_windows_amd64.zip");
    download_to_file(client, PIPER_ZIP_URL, &zip_path)?;
    log("Распаковываю Piper…");
    let file = std::fs::File::open(&zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let base = data_dir();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let out_path = base.join(&rel);
        if entry.is_dir() {
            let _ = std::fs::create_dir_all(&out_path);
            continue;
        }
        if let Some(parent) = out_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut out = std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(&zip_path);
    if exe.is_file() {
        Ok(exe)
    } else {
        Err("Piper: piper.exe не найден после распаковки".into())
    }
}

/// Скачивает движок и голос Piper при необходимости. Возвращает путь к piper.exe.
pub fn ensure_piper(voice: &str, log: &dyn Fn(&str)) -> Result<PathBuf, String> {
    let client = http_client(600)?;
    let exe = ensure_piper_binary(&client, log)?;
    let (onnx, json) = piper_voice_paths(voice);
    if !onnx.is_file() || !json.is_file() {
        let (lang_region, name, quality) = parse_piper_voice(voice)?;
        let lang = lang_region.split('_').next().unwrap_or("ru");
        let base = format!("{PIPER_VOICES_BASE}/{lang}/{lang_region}/{name}/{quality}/{voice}");
        log(&format!(
            "Скачиваю голос Piper «{}» (~60 МБ)…",
            piper_voice_label(voice)
        ));
        if !json.is_file() {
            download_to_file(&client, &format!("{base}.onnx.json"), &json)?;
        }
        if !onnx.is_file() {
            download_to_file(&client, &format!("{base}.onnx"), &onnx)?;
        }
    }
    patch_piper_config(&json);
    Ok(exe)
}

/// Старый C++ Piper не умеет загружать конфиги, где в phoneme_id_map есть
/// многокодовые фонемы (дифтонги вида "aɪ"). Удаляем такие ключи — они всё равно
/// раскладываются espeak на последовательность простых фонем.
fn patch_piper_config(json_path: &Path) {
    let Ok(text) = std::fs::read_to_string(json_path) else {
        return;
    };
    let Ok(mut value) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    let mut changed = false;
    for key in ["phoneme_id_map", "phoneme_map"] {
        if let Some(map) = value.get_mut(key).and_then(|v| v.as_object_mut()) {
            let bad: Vec<String> = map
                .keys()
                .filter(|k| k.chars().count() != 1)
                .cloned()
                .collect();
            for k in bad {
                map.remove(&k);
                changed = true;
            }
        }
    }
    if changed {
        if let Ok(out) = serde_json::to_string(&value) {
            let _ = std::fs::write(json_path, out);
        }
    }
}

fn parse_piper_voice(voice: &str) -> Result<(String, String, String), String> {
    let parts: Vec<&str> = voice.split('-').collect();
    if parts.len() != 3 {
        return Err(format!("Piper: неверный идентификатор голоса «{voice}»"));
    }
    Ok((parts[0].to_string(), parts[1].to_string(), parts[2].to_string()))
}

pub fn piper_synth(text: &str, voice: &str, log: &dyn Fn(&str)) -> Result<Vec<u8>, String> {
    let exe = ensure_piper(voice, log)?;
    let (onnx, _json) = piper_voice_paths(voice);
    let tmp_dir = piper_dir().join("tmp");
    let _ = std::fs::create_dir_all(&tmp_dir);
    let wav = tmp_dir.join(format!(
        "tts_{}_{}.wav",
        std::process::id(),
        chrono::Local::now().timestamp_millis()
    ));

    let mut child = Command::new(&exe)
        .arg("--model")
        .arg(&onnx)
        .arg("--espeak_data")
        .arg(piper_dir().join("espeak-ng-data"))
        .arg("--output_file")
        .arg(&wav)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Piper: не запустить piper.exe: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("Piper: {e}"))?;
    let bytes = std::fs::read(&wav).unwrap_or_default();
    let _ = std::fs::remove_file(&wav);
    if !output.status.success() || bytes.len() < 512 {
        let err = String::from_utf8_lossy(&output.stderr);
        let msg = err
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("неизвестная ошибка");
        return Err(format!("Piper: {}", msg.trim()));
    }
    Ok(bytes)
}

// ─────────────────────────── ElevenLabs ───────────────────────────

pub fn eleven_synth(
    text: &str,
    api_key: &str,
    voice_id: &str,
    model: &str,
) -> Result<Vec<u8>, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("не указан API-ключ ElevenLabs".into());
    }
    let voice = voice_id.trim();
    if voice.is_empty() {
        return Err("не указан Voice ID ElevenLabs".into());
    }
    let client = http_client(45)?;
    let url = format!(
        "https://api.elevenlabs.io/v1/text-to-speech/{}?output_format=mp3_44100_128",
        urlencoding::encode(voice)
    );
    let body = json!({
        "text": text,
        "model_id": model,
        "voice_settings": {
            "stability": 0.45,
            "similarity_boost": 0.75,
            "style": 0.15,
            "speed": 1.0,
            "use_speaker_boost": true
        }
    });
    let resp = client
        .post(&url)
        .header("xi-api-key", key)
        .json(&body)
        .send()
        .map_err(|e| format!("ElevenLabs: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        let text_body = resp.text().unwrap_or_default();
        let detail = serde_json::from_str::<Value>(&text_body)
            .ok()
            .and_then(|v| {
                v["detail"]["message"]
                    .as_str()
                    .or_else(|| v["detail"].as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_else(|| text_body.chars().take(160).collect());
        let hint = match status.as_u16() {
            401 => "проверьте API-ключ",
            402 => "закончились кредиты тарифа",
            422 => "проверьте Voice ID и модель",
            429 => "превышен лимит запросов",
            _ => "",
        };
        let hint = if hint.is_empty() {
            String::new()
        } else {
            format!(" ({hint})")
        };
        return Err(format!("ElevenLabs HTTP {status}{hint}: {detail}"));
    }
    let bytes = resp
        .bytes()
        .map_err(|e| format!("ElevenLabs: {e}"))?
        .to_vec();
    if bytes.len() < 512 {
        return Err("ElevenLabs: пустой ответ".into());
    }
    Ok(bytes)
}

/// Список голосов пользователя ElevenLabs (для кнопки «Загрузить голоса» в настройках).
pub fn eleven_voices(api_key: &str) -> Result<Vec<(String, String)>, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("не указан API-ключ ElevenLabs".into());
    }
    let client = http_client(20)?;
    let resp = client
        .get("https://api.elevenlabs.io/v2/voices?page_size=100")
        .header("xi-api-key", key)
        .send()
        .map_err(|e| format!("ElevenLabs: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(match status.as_u16() {
            401 => "Неверный API-ключ ElevenLabs".to_string(),
            429 => "Слишком много запросов, попробуйте позже".to_string(),
            _ => format!("ElevenLabs HTTP {status}"),
        });
    }
    let v: Value = resp.json().map_err(|e| format!("ElevenLabs: {e}"))?;
    let mut out = Vec::new();
    if let Some(list) = v["voices"].as_array() {
        for item in list {
            let id = item["voice_id"].as_str().unwrap_or("");
            let name = item["name"].as_str().unwrap_or("Без названия");
            if !id.is_empty() {
                out.push((id.to_string(), name.to_string()));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn piper_voice_ids_are_parsed() {
        assert_eq!(
            parse_piper_voice("ru_RU-dmitri-medium").unwrap(),
            ("ru_RU".into(), "dmitri".into(), "medium".into())
        );
        assert!(parse_piper_voice("dmitri").is_err());
        assert_eq!(piper_voice_label("ru_RU-irina-medium"), "Irina");
        assert_eq!(piper_voice_label("ru_RU-dmitri-medium"), "Dmitri");
    }

    #[test]
    fn piper_config_drops_multicodepoint_phonemes() {
        let path = std::env::temp_dir().join(format!(
            "jarvis_piper_cfg_{}.json",
            std::process::id()
        ));
        std::fs::write(
            &path,
            r#"{"phoneme_id_map":{"a":[1],"aɪ":[2],"b":[3],"tʃ":[4]},"phoneme_map":{"a":[1],"aɪ":[2]}}"#,
        )
        .unwrap();
        patch_piper_config(&path);
        let patched: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let ids = patched["phoneme_id_map"].as_object().unwrap();
        assert!(ids.contains_key("a"));
        assert!(ids.contains_key("b"));
        assert!(!ids.contains_key("aɪ"));
        assert!(!ids.contains_key("tʃ"));
        let map = patched["phoneme_map"].as_object().unwrap();
        assert!(map.contains_key("a"));
        assert!(!map.contains_key("aɪ"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn elevenlabs_validates_credentials_before_network() {
        let err = eleven_synth("привет", "  ", "voice", "eleven_flash_v2_5").unwrap_err();
        assert!(err.contains("API-ключ"), "{err}");
        let err = eleven_synth("привет", "key", " ", "eleven_flash_v2_5").unwrap_err();
        assert!(err.contains("Voice ID"), "{err}");
        let err = eleven_voices("").unwrap_err();
        assert!(err.contains("API-ключ"), "{err}");
    }
}

