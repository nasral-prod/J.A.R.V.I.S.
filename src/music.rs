use lofty::prelude::*;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Serialize, Debug)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub duration: f64,
    pub path: String,
}

const AUDIO_EXTENSIONS: &[&str] = &["mp3", "flac", "wav", "ogg", "m4a", "aac", "opus"];
const MAX_DEPTH: usize = 8;
const MAX_FILES: usize = 20_000;

/// Рекурсивно сканирует папки и читает метаданные треков.
pub fn scan_library(folders: &[String]) -> Vec<Track> {
    let mut files: Vec<PathBuf> = Vec::new();
    for folder in folders {
        let path = PathBuf::from(folder);
        if path.is_dir() {
            collect_files(&path, 0, &mut files);
        }
    }
    files.sort();
    files.dedup();
    files.truncate(MAX_FILES);

    let mut tracks: Vec<Track> = files.into_iter().filter_map(|p| read_track(&p)).collect();
    tracks.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.artist.to_lowercase().cmp(&b.artist.to_lowercase()))
    });
    tracks
}

fn collect_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH || out.len() >= MAX_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, depth + 1, out);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if AUDIO_EXTENSIONS.contains(&ext.to_lowercase().as_str()) {
                out.push(path);
            }
        }
    }
}

fn read_track(path: &Path) -> Option<Track> {
    let path_str = path.to_string_lossy().to_string();
    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Без названия")
        .to_string();

    match lofty::read_from_path(path) {
        Ok(tagged) => {
            let mut title = fallback_title.clone();
            let mut artist = String::new();
            if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
                if let Some(t) = tag.title() {
                    let t = t.trim();
                    if !t.is_empty() {
                        title = t.to_string();
                    }
                }
                if let Some(a) = tag.artist() {
                    artist = a.trim().to_string();
                }
            }
            let duration = tagged.properties().duration().as_secs_f64();
            Some(Track {
                title,
                artist,
                duration,
                path: path_str,
            })
        }
        Err(_) => Some(Track {
            title: fallback_title,
            artist: String::new(),
            duration: 0.0,
            path: path_str,
        }),
    }
}

/// Поиск трека по названию/исполнителю/имени файла (без учёта регистра).
pub fn find_track<'a>(tracks: &'a [Track], query: &str) -> Option<&'a Track> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let words: Vec<&str> = q.split_whitespace().collect();

    // 1. Точное совпадение по названию или "исполнитель - название".
    for t in tracks {
        let hay = format!(
            "{} {} {}",
            t.title.to_lowercase(),
            t.artist.to_lowercase(),
            file_stem(&t.path)
        );
        if hay.contains(&q) {
            return Some(t);
        }
    }
    // 2. Все слова запроса встречаются в метаданных.
    for t in tracks {
        let hay = format!(
            "{} {} {}",
            t.title.to_lowercase(),
            t.artist.to_lowercase(),
            file_stem(&t.path)
        );
        if words.iter().all(|w| hay.contains(w)) {
            return Some(t);
        }
    }
    None
}

fn file_stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_track_matches_words_in_any_order() {
        let tracks = vec![Track {
            title: "Back in Black".into(),
            artist: "AC/DC".into(),
            duration: 255.0,
            path: "C:/Music/acdc_back_in_black.mp3".into(),
        }];
        assert!(find_track(&tracks, "black back").is_some());
        assert!(find_track(&tracks, "ac/dc").is_some());
        assert!(find_track(&tracks, "metallica").is_none());
    }
}
