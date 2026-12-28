use crate::events::EventSink;
use rodio::{Decoder, MixerDeviceSink, Player};
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct TrackLite {
    pub title: String,
    pub artist: String,
    pub duration: f64,
    pub path: String,
}

#[derive(Clone, Serialize, Debug)]
pub struct MusicSnapshot {
    pub has_track: bool,
    pub playing: bool,
    pub paused: bool,
    pub title: String,
    pub artist: String,
    pub duration: f64,
    pub position: f64,
    pub volume: u8,
    pub shuffle: bool,
    pub index: i64,
    pub library_len: usize,
}

impl Default for MusicSnapshot {
    fn default() -> Self {
        Self {
            has_track: false,
            playing: false,
            paused: false,
            title: String::new(),
            artist: String::new(),
            duration: 0.0,
            position: 0.0,
            volume: 70,
            shuffle: false,
            index: -1,
            library_len: 0,
        }
    }
}

pub enum AudioCmd {
    SetLibrary(Vec<TrackLite>),
    PlayIndex(usize),
    PlayFile(TrackLite),
    PlayRandom,
    TogglePause,
    Pause,
    Resume,
    Stop,
    Next,
    Prev,
    Seek(f64),
    SetVolume(u8),
    SetShuffle(bool),
    Speak { mp3: Vec<u8>, ack: Sender<()> },
    StopSpeaking,
}

pub fn spawn_audio_thread(events: EventSink, shared: Arc<Mutex<MusicSnapshot>>) -> Sender<AudioCmd> {
    let (tx, rx) = mpsc::channel::<AudioCmd>();
    thread::spawn(move || audio_loop(rx, events, shared));
    tx
}

fn start_player(device: &MixerDeviceSink, track: &TrackLite, volume: u8) -> Result<Player, String> {
    let file = std::fs::File::open(&track.path).map_err(|e| format!("не открыть файл: {e}"))?;
    let decoder = Decoder::try_from(file).map_err(|e| format!("формат не поддерживается: {e}"))?;
    let player = Player::connect_new(device.mixer());
    player.set_volume(volume as f32 / 100.0);
    player.append(decoder);
    player.play();
    Ok(player)
}

fn pick_next(current: Option<usize>, len: usize, shuffle: bool, forward: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    if shuffle && len > 1 {
        let cur = current.unwrap_or(0);
        let mut next = rand::random_range(0..len);
        if next == cur {
            next = (next + 1) % len;
        }
        return Some(next);
    }
    match current {
        Some(i) if forward => Some((i + 1) % len),
        Some(i) => Some((i + len - 1) % len),
        None => Some(0),
    }
}

fn publish(shared: &Arc<Mutex<MusicSnapshot>>, events: &EventSink, snap: &MusicSnapshot) {
    if let Ok(mut guard) = shared.lock() {
        *guard = snap.clone();
    }
    let value = serde_json::to_value(snap).unwrap_or_default();
    events.event("music", value);
}

fn audio_loop(rx: mpsc::Receiver<AudioCmd>, events: EventSink, shared: Arc<Mutex<MusicSnapshot>>) {
    let device: Option<MixerDeviceSink> = match rodio::DeviceSinkBuilder::open_default_sink() {
        Ok(d) => Some(d),
        Err(e) => {
            events.log("error", &format!("Аудиовыход недоступен: {e}"));
            None
        }
    };

    let mut player: Option<Player> = None;
    let mut tts_player: Option<Player> = None;
    let mut tts_ack: Option<Sender<()>> = None;
    let mut tts_ducking = false;

    let mut playlist: Vec<TrackLite> = Vec::new();
    let mut index: Option<usize> = None;
    let mut shuffle = false;
    let mut volume: u8 = 70;
    let mut paused = false;
    let mut current = TrackLite::default();
    let mut has_track = false;

    let mut last_sig = String::new();
    let mut last_emit = Instant::now() - Duration::from_secs(5);

    let build_snapshot = |player: &Option<Player>,
                          paused: bool,
                          current: &TrackLite,
                          has_track: bool,
                          volume: u8,
                          shuffle: bool,
                          index: Option<usize>,
                          library_len: usize|
     -> MusicSnapshot {
        let position = player
            .as_ref()
            .map(|p| p.get_pos().as_secs_f64())
            .unwrap_or(0.0);
        MusicSnapshot {
            has_track,
            playing: player.is_some() && !paused,
            paused: player.is_some() && paused,
            title: current.title.clone(),
            artist: current.artist.clone(),
            duration: current.duration,
            position,
            volume,
            shuffle,
            index: index.map(|i| i as i64).unwrap_or(-1),
            library_len,
        }
    };

    loop {
        // 1. Обработка команд
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(cmd) => match cmd {
                AudioCmd::SetLibrary(tracks) => {
                    let cur_path = if has_track {
                        Some(current.path.clone())
                    } else {
                        None
                    };
                    playlist = tracks;
                    index = cur_path.and_then(|p| playlist.iter().position(|t| t.path == p));
                }
                AudioCmd::PlayIndex(i) => {
                    if let (Some(dev), Some(track)) = (&device, playlist.get(i).cloned()) {
                        match start_player(dev, &track, volume) {
                            Ok(p) => {
                                if let Some(old) = player.take() {
                                    old.stop();
                                }
                                player = Some(p);
                                index = Some(i);
                                current = track;
                                has_track = true;
                                paused = false;
                            }
                            Err(e) => events.log(
                                "error",
                                &format!("Не удалось воспроизвести «{}»: {e}", track.title),
                            ),
                        }
                    } else if device.is_none() {
                        events.log("error", "Аудиовыход недоступен");
                    }
                }
                AudioCmd::PlayFile(track) => {
                    if let Some(dev) = &device {
                        match start_player(dev, &track, volume) {
                            Ok(p) => {
                                if let Some(old) = player.take() {
                                    old.stop();
                                }
                                player = Some(p);
                                playlist = vec![track.clone()];
                                index = Some(0);
                                current = track;
                                has_track = true;
                                paused = false;
                            }
                            Err(e) => events.log(
                                "error",
                                &format!("Не удалось воспроизвести «{}»: {e}", track.title),
                            ),
                        }
                    } else {
                        events.log("error", "Аудиовыход недоступен");
                    }
                }
                AudioCmd::PlayRandom => {
                    if !playlist.is_empty() {
                        let i = if shuffle {
                            rand::random_range(0..playlist.len())
                        } else {
                            0
                        };
                        if let (Some(dev), Some(track)) = (&device, playlist.get(i).cloned()) {
                            match start_player(dev, &track, volume) {
                                Ok(p) => {
                                    if let Some(old) = player.take() {
                                        old.stop();
                                    }
                                    player = Some(p);
                                    index = Some(i);
                                    current = track;
                                    has_track = true;
                                    paused = false;
                                }
                                Err(e) => events.log(
                                    "error",
                                    &format!("Не удалось воспроизвести «{}»: {e}", track.title),
                                ),
                            }
                        }
                    }
                }
                AudioCmd::TogglePause => {
                    if let Some(p) = &player {
                        if p.is_paused() {
                            p.play();
                            paused = false;
                        } else {
                            p.pause();
                            paused = true;
                        }
                    }
                }
                AudioCmd::Pause => {
                    if let Some(p) = &player {
                        if !p.is_paused() {
                            p.pause();
                        }
                        paused = true;
                    }
                }
                AudioCmd::Resume => {
                    if let Some(p) = &player {
                        if p.is_paused() {
                            p.play();
                        }
                        paused = false;
                    } else if let Some(dev) = &device {
                        // Ничего не играло — запускаем первый/случайный трек из библиотеки.
                        if !playlist.is_empty() {
                            let i = if shuffle {
                                rand::random_range(0..playlist.len())
                            } else {
                                0
                            };
                            if let Some(track) = playlist.get(i).cloned() {
                                if let Ok(p) = start_player(dev, &track, volume) {
                                    player = Some(p);
                                    index = Some(i);
                                    current = track;
                                    has_track = true;
                                    paused = false;
                                }
                            }
                        }
                    }
                }
                AudioCmd::Stop => {
                    if let Some(p) = player.take() {
                        p.stop();
                    }
                    paused = false;
                    has_track = false;
                    index = None;
                    current = TrackLite::default();
                }
                AudioCmd::Next | AudioCmd::Prev => {
                    let forward = matches!(cmd, AudioCmd::Next);
                    if !playlist.is_empty() {
                        let cur = index.or_else(|| {
                            if has_track {
                                playlist.iter().position(|t| t.path == current.path)
                            } else {
                                None
                            }
                        });
                        if let Some(i) = pick_next(cur, playlist.len(), shuffle, forward) {
                            if let (Some(dev), Some(track)) = (&device, playlist.get(i).cloned()) {
                                match start_player(dev, &track, volume) {
                                    Ok(p) => {
                                        if let Some(old) = player.take() {
                                            old.stop();
                                        }
                                        player = Some(p);
                                        index = Some(i);
                                        current = track;
                                        has_track = true;
                                        paused = false;
                                    }
                                    Err(e) => events.log(
                                        "error",
                                        &format!("Не удалось воспроизвести «{}»: {e}", track.title),
                                    ),
                                }
                            }
                        }
                    }
                }
                AudioCmd::Seek(secs) => {
                    if let Some(p) = &player {
                        let max = if current.duration > 0.0 {
                            current.duration
                        } else {
                            secs
                        };
                        let target = secs.clamp(0.0, max);
                        let _ = p.try_seek(Duration::from_secs_f64(target));
                    }
                }
                AudioCmd::SetVolume(v) => {
                    volume = v.min(100);
                    if let Some(p) = &player {
                        let factor = if tts_ducking { 0.2 } else { 1.0 };
                        p.set_volume((volume as f32 / 100.0) * factor);
                    }
                }
                AudioCmd::SetShuffle(enabled) => shuffle = enabled,
                AudioCmd::StopSpeaking => {
                    if let Some(tp) = tts_player.take() {
                        tp.stop();
                    }
                    if let Some(ack) = tts_ack.take() {
                        let _ = ack.send(());
                    }
                    if tts_ducking {
                        if let Some(p) = &player {
                            p.set_volume(volume as f32 / 100.0);
                        }
                        tts_ducking = false;
                    }
                }
                AudioCmd::Speak { mp3, ack } => {
                    if let Some(dev) = &device {
                        match Decoder::try_from(Cursor::new(mp3)) {
                            Ok(decoder) => {
                                if let Some(old) = tts_player.take() {
                                    old.stop();
                                }
                                if let Some(old_ack) = tts_ack.take() {
                                    let _ = old_ack.send(());
                                }
                                let tp = Player::connect_new(dev.mixer());
                                tp.set_volume(1.0);
                                tp.append(decoder);
                                tp.play();
                                tts_player = Some(tp);
                                tts_ack = Some(ack);
                                if !tts_ducking {
                                    if let Some(p) = &player {
                                        p.set_volume((volume as f32 / 100.0) * 0.2);
                                    }
                                    tts_ducking = true;
                                }
                            }
                            Err(_) => {
                                let _ = ack.send(());
                            }
                        }
                    } else {
                        let _ = ack.send(());
                    }
                }
            },
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        // 2. Трек доиграл
        if let Some(p) = &player {
            if !paused && p.empty() {
                let len = playlist.len();
                if len > 1 {
                    let cur = index.or_else(|| {
                        if has_track {
                            playlist.iter().position(|t| t.path == current.path)
                        } else {
                            None
                        }
                    });
                    if let (Some(i), Some(dev)) = (pick_next(cur, len, shuffle, true), &device) {
                        if let Some(track) = playlist.get(i).cloned() {
                            match start_player(dev, &track, volume) {
                                Ok(np) => {
                                    p.stop();
                                    player = Some(np);
                                    index = Some(i);
                                    current = track;
                                    has_track = true;
                                    paused = false;
                                }
                                Err(e) => {
                                    events.log(
                                        "error",
                                        &format!("Не удалось воспроизвести «{}»: {e}", track.title),
                                    );
                                    player = None;
                                    has_track = false;
                                    index = None;
                                    paused = false;
                                    current = TrackLite::default();
                                }
                            }
                        }
                    }
                } else {
                    player = None;
                    has_track = false;
                    index = None;
                    paused = false;
                    current = TrackLite::default();
                }
            }
        }

        // 3. Озвучка доиграла
        let tts_finished = tts_player.as_ref().map(|tp| tp.empty()).unwrap_or(false);
        if tts_finished {
            tts_player = None;
            if let Some(ack) = tts_ack.take() {
                let _ = ack.send(());
            }
            if tts_ducking {
                if let Some(p) = &player {
                    p.set_volume(volume as f32 / 100.0);
                }
                tts_ducking = false;
            }
        }

        // 4. Публикация состояния
        let now = Instant::now();
        let snap = build_snapshot(
            &player,
            paused,
            &current,
            has_track,
            volume,
            shuffle,
            index,
            playlist.len(),
        );
        let sig = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}",
            snap.has_track,
            snap.playing,
            snap.paused,
            snap.title,
            snap.artist,
            snap.volume,
            snap.shuffle,
            snap.index,
            snap.library_len
        );
        let pos_sig = (snap.position * 4.0).round() as i64;
        if sig != last_sig || now.duration_since(last_emit) > Duration::from_millis(240) {
            let full_sig = format!("{sig}|{pos_sig}");
            if full_sig != last_sig {
                last_sig = full_sig;
                last_emit = now;
                publish(&shared, &events, &snap);
            }
        }
    }
}
