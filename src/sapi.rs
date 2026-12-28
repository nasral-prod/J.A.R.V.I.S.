//! Озвучка через Windows SAPI (WinRT SpeechSynthesizer): русский мужской голос Microsoft Pavel,
//! офлайн, без интернета. Возвращает WAV-байты, которые проигрывает наш аудиопоток.

use windows::Media::SpeechSynthesis::{SpeechSynthesizer, VoiceGender, VoiceInformation};
use windows::Storage::Streams::DataReader;
use windows::core::HSTRING;

fn all_voices() -> Vec<VoiceInformation> {
    let mut out = Vec::new();
    let Ok(voices) = SpeechSynthesizer::AllVoices() else {
        return out;
    };
    let Ok(size) = voices.Size() else {
        return out;
    };
    for i in 0..size {
        if let Ok(v) = voices.GetAt(i) {
            out.push(v);
        }
    }
    out
}

fn lang_of(v: &VoiceInformation) -> String {
    v.Language()
        .map(|s| s.to_string().to_lowercase())
        .unwrap_or_default()
}

fn name_of(v: &VoiceInformation) -> String {
    v.DisplayName()
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn is_male(v: &VoiceInformation) -> bool {
    matches!(v.Gender().ok(), Some(VoiceGender::Male))
}

/// Список голосов: (имя, язык, пол).
pub fn list_voices() -> Vec<(String, String, String)> {
    all_voices()
        .iter()
        .map(|v| {
            let gender = if is_male(v) {
                "male"
            } else {
                match v.Gender().ok() {
                    Some(VoiceGender::Female) => "female",
                    _ => "?",
                }
            };
            (name_of(v), lang_of(v), gender.to_string())
        })
        .collect()
}

/// Выбирает русский мужской голос (Pavel), иначе любой русский.
fn pick_voice(synth: &SpeechSynthesizer) -> Option<VoiceInformation> {
    let voices = all_voices();
    let best = voices
        .iter()
        .find(|v| lang_of(v).starts_with("ru") && is_male(v))
        .or_else(|| voices.iter().find(|v| lang_of(v).starts_with("ru")))
        .cloned()?;
    let _ = synth.SetVoice(&best);
    Some(best)
}

/// Синтезирует речь в WAV-байты. `rate` — 1.0 обычная скорость.
pub fn synthesize(text: &str, rate: f32) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("пустой текст".into());
    }
    let synth = SpeechSynthesizer::new().map_err(|e| format!("SAPI: {e}"))?;
    let voice = pick_voice(&synth).ok_or_else(|| "нет русского голоса SAPI".to_string())?;
    if let Ok(options) = synth.Options() {
        let _ = options.SetSpeakingRate(rate.clamp(0.5, 2.0) as f64);
        let _ = options.SetAudioVolume(1.0);
    }
    let _ = voice;
    let stream = synth
        .SynthesizeTextToStreamAsync(&HSTRING::from(text))
        .map_err(|e| format!("SAPI synth: {e}"))?
        .get()
        .map_err(|e| format!("SAPI wait: {e}"))?;
    let size = stream.Size().map_err(|e| format!("SAPI size: {e}"))? as u32;
    if size == 0 {
        return Err("SAPI вернул пустой поток".into());
    }
    let input = stream
        .GetInputStreamAt(0)
        .map_err(|e| format!("SAPI input: {e}"))?;
    let reader = DataReader::CreateDataReader(&input).map_err(|e| format!("SAPI reader: {e}"))?;
    reader
        .LoadAsync(size)
        .map_err(|e| format!("SAPI load: {e}"))?
        .get()
        .map_err(|e| format!("SAPI load wait: {e}"))?;
    let mut buf = vec![0u8; size as usize];
    reader
        .ReadBytes(&mut buf)
        .map_err(|e| format!("SAPI read: {e}"))?;
    Ok(buf)
}
