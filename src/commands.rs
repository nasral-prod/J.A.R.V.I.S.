use crate::app::App;
use crate::audio::{AudioCmd, TrackLite};
use crate::config::data_dir;
use crate::music;
use crate::net;
use crate::reminders;
use crate::system;
use enigo::Key;
use serde_json::json;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

const SIMPLE_WAKE_WORDS: &[&str] = &[
    "джарвис проснись",
    "привет джарвис",
    "эй джарвис",
    "джарвис активируйся",
];
const FULL_WAKE_WORDS: &[&str] = &[
    "просыпайся папочка вернулся",
    "просыпайся папочка",
    "джарвис я вернулся",
];
const EXIT_WORDS: &[&str] = &["выключись", "спи джарвис", "отключись", "джарвис выключись"];
const GREETINGS: &[&str] = &[
    "Приветствую, сэр!",
    "Слушаю вас, сэр!",
    "Система активирована, сэр!",
];
const FAREWELLS: &[&str] = &[
    "До свидания, сэр!",
    "Отключаюсь, сэр!",
    "Всего хорошего, сэр!",
];
const JOKES: &[&str] = &[
    "Почему программисты не любят природу? Слишком много багов.",
    "Что сказал один бит другому? Мне тебя не хватает!",
    "Как отличить хорошего программиста от плохого? Плохой думает, что Java это остров.",
    "Почему программист перешёл дорогу? Чтобы оптимизировать маршрут.",
    "Как программисты поздравляют с днём рождения? Желаю, чтобы все баги были фичами!",
];
const QUOTES: &[&str] = &[
    "Единственный способ делать великую работу — любить то, что вы делаете. Стив Джобс",
    "Гениальность состоит в умении отличать трудное от невозможного. Наполеон Бонапарт",
    "Я не потерпел неудачу. Я просто нашёл 10 000 способов, которые не работают. Томас Эдисон",
];

static BACK_IN_BLACK: &[u8] = include_bytes!("../assets/backinblack.mp3");

fn random_from<'a>(list: &[&'a str]) -> &'a str {
    list[rand::random_range(0..list.len())]
}

fn has_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && c != '-')
        .any(|w| w == word)
}

fn contains_any(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

fn has_any_word(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| has_word(text, w))
}

fn word_number(token: &str) -> Option<i64> {
    let n = match token {
        "ноль" => 0,
        "один" | "одну" | "одна" | "раз" => 1,
        "два" | "две" => 2,
        "три" => 3,
        "четыре" => 4,
        "пять" => 5,
        "шесть" => 6,
        "семь" => 7,
        "восемь" => 8,
        "девять" => 9,
        "десять" => 10,
        "пятнадцать" => 15,
        "двадцать" => 20,
        "тридцать" => 30,
        "сорок" => 40,
        "пятьдесят" => 50,
        "шестьдесят" => 60,
        _ => return None,
    };
    Some(n)
}

/// Понимает «выключись» во всех вариантах распознавания речи и не путает
/// с «выключи компьютер» / «выключи звук».
fn is_exit_command(text: &str) -> bool {
    if contains_any(text, EXIT_WORDS) {
        return true;
    }
    if contains_any(
        text,
        &[
            "выключиться",
            "выключится",
            "выключись",
            "отключиться",
            "отключайся",
            "деактивируйся",
            "выключи ассистента",
            "выключи джарвиса",
            "выключи джарвис",
            "отключи ассистента",
            "отключи джарвиса",
            "отключи джарвис",
            "заверши работу",
            "завершай работу",
            "спи джарвис",
            "джарвис спи",
        ],
    ) {
        return true;
    }
    if has_word(text, "джарвис")
        && (has_word(text, "выключи") || has_word(text, "отключи") || has_word(text, "выключить"))
        && !contains_any(text, &["компьютер", "звук", "музык", "свет"])
    {
        return true;
    }
    false
}

fn first_number(text: &str) -> Option<i64> {
    text.split(|c: char| !c.is_alphanumeric())
        .find_map(|t| t.parse::<i64>().ok())
}

/// Ищет в тексте число и единицу времени: «10 минут», «полчаса», «30 секунд».
fn parse_duration_secs(text: &str) -> Option<i64> {
    let tokens: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase())
        .collect();
    for (i, tok) in tokens.iter().enumerate() {
        if tok == "полчаса" || tok == "полчасика" {
            return Some(1800);
        }
        let num = tok.parse::<i64>().ok().or_else(|| word_number(tok));
        let Some(n) = num else { continue };
        if n <= 0 {
            continue;
        }
        let next = tokens.get(i + 1).map(|s| s.as_str()).unwrap_or("");
        let mult = if next.starts_with("час") {
            3600
        } else if next.starts_with("мин") {
            60
        } else if next.starts_with("сек") {
            1
        } else {
            1
        };
        return Some(n * mult);
    }
    None
}

fn humanize_duration(secs: i64) -> String {
    if secs % 3600 == 0 {
        format!("{} ч.", secs / 3600)
    } else if secs % 60 == 0 {
        format!("{} мин.", secs / 60)
    } else {
        format!("{secs} сек.")
    }
}

/// Убирает из фразы «через N минут» и служебные слова, оставляя текст напоминания.
fn strip_reminder_phrase(text: &str) -> String {
    let tokens: Vec<&str> = text
        .split_whitespace()
        .filter(|s| !s.is_empty())
        .collect();
    let mut out: Vec<&str> = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        let low = tokens[i].to_lowercase();
        if low == "через" {
            i += 1;
            // пропускаем число/слово-числительное и единицу времени
            let is_num = |s: &str| {
                s.chars().all(|c| c.is_ascii_digit()) && !s.is_empty()
                    || word_number(s).is_some()
            };
            if i < tokens.len() && is_num(&tokens[i].to_lowercase()) {
                i += 1;
            }
            if i < tokens.len() {
                let unit = tokens[i].to_lowercase();
                if unit.starts_with("сек")
                    || unit.starts_with("мин")
                    || unit.starts_with("час")
                    || unit == "полчаса"
                    || unit == "полчасика"
                {
                    i += 1;
                }
            }
            continue;
        }
        out.push(tokens[i]);
        i += 1;
    }
    out.join(" ")
}

fn extract_music_query(text: &str) -> String {
    let mut q = text.trim().to_string();
    for prefix in [
        "включи музыку",
        "включи песню",
        "включи трек",
        "поставь песню",
        "поставь трек",
        "поиграй",
        "включи",
        "поставь",
    ] {
        if let Some(rest) = q.strip_prefix(prefix) {
            q = rest.trim().to_string();
            break;
        }
    }
    q.replace("пожалуйста", " ").trim().to_string()
}

fn generate_password(len: usize) -> String {
    const CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%^&*-_";
    (0..len)
        .map(|_| CHARS[rand::random_range(0..CHARS.len())] as char)
        .collect()
}

fn run_cmd(program: &str, args: &[&str]) {
    let _ = Command::new(program).args(args).spawn();
}

fn schedule_power(app: &Arc<App>, action: &'static str, message: &str) {
    // Отменяем предыдущий запланированный таймер, если он был.
    if let Some(flag) = app
        .shutdown_cancel
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    {
        flag.store(true, Ordering::SeqCst);
    }
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    *app.shutdown_cancel.lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
    app.voice.say(message);
    thread::spawn(move || {
        for _ in 0..150 {
            if cancel.load(Ordering::SeqCst) {
                return;
            }
            thread::sleep(Duration::from_millis(200));
        }
        if !cancel.load(Ordering::SeqCst) {
            match action {
                "shutdown" => run_cmd("shutdown", &["/s", "/t", "0"]),
                "reboot" => run_cmd("shutdown", &["/r", "/t", "0"]),
                _ => {}
            }
        }
    });
}

fn cancel_power(app: &Arc<App>) {
    let flag = app
        .shutdown_cancel
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    match flag {
        Some(f) => {
            f.store(true, Ordering::SeqCst);
            run_cmd("shutdown", &["/a"]);
            app.voice.say("Выключение отменено, сэр.");
        }
        None => {
            run_cmd("shutdown", &["/a"]);
            app.voice.say("Активных таймеров выключения нет, сэр.");
        }
    }
}

fn play_back_in_black(app: &Arc<App>) {
    let found = {
        let lib = app.library.lock().unwrap_or_else(|e| e.into_inner());
        lib.iter().position(|t| {
            let hay = format!("{} {} {}", t.title, t.artist, t.path).to_lowercase();
            hay.contains("back in black") || hay.contains("backinblack")
        })
    };
    if let Some(i) = found {
        let _ = app.audio_tx.send(AudioCmd::PlayIndex(i));
        return;
    }
    // Встроенный трек (лежит в exe) — распаковываем во временную папку данных.
    let path = data_dir().join("backinblack.mp3");
    if !path.is_file() {
        if let Err(e) = std::fs::write(&path, BACK_IN_BLACK) {
            app.events
                .log("error", &format!("Не удалось распаковать трек: {e}"));
            return;
        }
    }
    let _ = app.audio_tx.send(AudioCmd::PlayFile(TrackLite {
        title: "Back in Black".into(),
        artist: "AC/DC".into(),
        duration: 255.0,
        path: path.to_string_lossy().to_string(),
    }));
}

fn full_startup(app: &Arc<App>) {
    app.voice.say("Запускаю системы.");
    play_back_in_black(app);
    let _ = open::that("https://www.google.com");
    let _ = system::open_app("vscode");
    let _ = system::open_app("яндекс музыка");
    app.voice.say("Все системы запущены.");
}

fn current_track_line(app: &Arc<App>) -> String {
    let m = app.music.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !m.has_track {
        return "Сейчас ничего не играет, сэр.".into();
    }
    if m.artist.is_empty() {
        format!("Сейчас играет: {}.", m.title)
    } else {
        format!("Сейчас играет: {} — {}.", m.title, m.artist)
    }
}

/// Главный диспетчер команд. `from_ui = true` — команда из интерфейса
/// (не требует фразы активации). `from_ui = false` — голос/микрофон.
pub fn execute_command(app: &Arc<App>, raw: &str, from_ui: bool) {
    let _guard = app.command_lock.lock().unwrap_or_else(|e| e.into_inner());
    let text = raw.trim().to_lowercase();
    if text.is_empty() {
        return;
    }

    // ── Активация ──
    if from_ui {
        if !app.active.load(Ordering::SeqCst) {
            app.active.store(true, Ordering::SeqCst);
            app.emit_state();
        }
    } else if !app.active.load(Ordering::SeqCst) {
        if contains_any(&text, SIMPLE_WAKE_WORDS) {
            app.active.store(true, Ordering::SeqCst);
            app.emit_state();
            app.voice.say(random_from(GREETINGS));
            app.voice.say("Я готов, сэр. Скажите команду.");
        } else if contains_any(&text, FULL_WAKE_WORDS) {
            app.active.store(true, Ordering::SeqCst);
            app.emit_state();
            app.voice.say(random_from(GREETINGS));
            full_startup(app);
        }
        return;
    }

    // ── Деактивация (полностью выключаем ассистента и микрофон) ──
    if is_exit_command(&text) {
        app.active.store(false, Ordering::SeqCst);
        app.ai_mode.store(false, Ordering::SeqCst);
        app.listening.store(false, Ordering::SeqCst);
        app.emit_state();
        app.voice.say(random_from(FAREWELLS));
        return;
    }

    // ── Замолчать (прервать озвучку) ──
    if contains_any(
        &text,
        &["замолчи", "помолчи", "хватит говори", "перестань говорить", "прекрати говорить"],
    ) {
        app.voice.stop_speaking();
        return;
    }

    // ── Discord: глобальные хоткеи mute/deafen ──
    if contains_any(
        &text,
        &[
            "замьють микрофон",
            "замуть микрофон",
            "выключи микрофон в дискорде",
            "мут в дискорде",
            "заглуши микрофон",
        ],
    ) {
        system::discord_toggle_mute();
        app.voice.say("Переключил микрофон в Discord, сэр.");
        return;
    }
    if contains_any(
        &text,
        &[
            "я в наушниках",
            "выключи звук в дискорде",
            "дискорд наушники",
            "надень наушники",
            "сними наушники",
        ],
    ) {
        system::discord_toggle_deafen();
        app.voice.say("Переключил наушники в Discord, сэр.");
        return;
    }

    // ── ИИ-режим ──
    if contains_any(
        &text,
        &[
            "выключи ии",
            "выключи нейросеть",
            "деактивируй ии",
            "выключи режим ии",
            "обычный режим",
        ],
    ) {
        app.ai_mode.store(false, Ordering::SeqCst);
        app.emit_state();
        app.voice.say("Режим ИИ деактивирован.");
        return;
    }
    if contains_any(
        &text,
        &[
            "включи ии",
            "включи нейросеть",
            "активируй ии",
            "включи режим ии",
        ],
    ) {
        app.ai_mode.store(true, Ordering::SeqCst);
        app.emit_state();
        app.voice
            .say("Режим ИИ активирован. Задавайте любые вопросы.");
        return;
    }
    if app.ai_mode.load(Ordering::SeqCst) {
        if contains_any(
            &text,
            &[
                "новый диалог",
                "очисти контекст",
                "сбрось контекст",
                "начни диалог заново",
                "забудь всё",
                "забудь все",
            ],
        ) {
            app.ai_history
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            app.voice.say("Контекст диалога очищен, сэр.");
            return;
        }
        let (provider, ollama_url, ollama_model) = {
            let c = app.cfg.lock().unwrap_or_else(|e| e.into_inner());
            (
                c.ai_provider.clone(),
                c.ollama_url.clone(),
                c.ollama_model.clone(),
            )
        };
        app.ai_busy.store(true, Ordering::SeqCst);
        app.emit_state();
        app.voice.say("Спрашиваю...");
        let history = app
            .ai_history
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let answer = net::ask_ai_with(
            raw.trim(),
            &history,
            &provider,
            &ollama_url,
            &ollama_model,
        );
        {
            let mut h = app.ai_history.lock().unwrap_or_else(|e| e.into_inner());
            h.push(("user".into(), raw.trim().to_string()));
            h.push(("assistant".into(), answer.clone()));
            let len = h.len();
            if len > 12 {
                h.drain(..len - 12);
            }
        }
        app.ai_busy.store(false, Ordering::SeqCst);
        app.emit_state();
        app.voice.say_with_limit(&answer, 800);
        return;
    }

    // ── Громкость системы (Core Audio — точные значения, с запасным вариантом на клавишах) ──
    if contains_any(&text, &["какая громкость", "уровень громкости"]) {
        match crate::volume::get() {
            Some((v, muted)) => app.voice.say(&format!(
                "Громкость {v}%{}.",
                if muted { ", звук выключен" } else { "" }
            )),
            None => app.voice.say("Не удалось определить громкость."),
        }
        return;
    }
    if contains_any(
        &text,
        &[
            "громче",
            "увеличь громкость",
            "прибавь звук",
            "прибавь громкость",
            "сделай громче",
        ],
    ) {
        match crate::volume::step(5) {
            Some(v) => app.voice.say(&format!("Громкость {v}%.")),
            None => {
                system::volume_up();
                app.voice.say("Громче, сэр.");
            }
        }
        return;
    }
    if contains_any(
        &text,
        &[
            "тише",
            "уменьши громкость",
            "убавь звук",
            "убавь громкость",
            "сделай тише",
        ],
    ) {
        match crate::volume::step(-5) {
            Some(v) => app.voice.say(&format!("Громкость {v}%.")),
            None => {
                system::volume_down();
                app.voice.say("Тише, сэр.");
            }
        }
        return;
    }
    if contains_any(&text, &["выключи звук", "без звука"]) || has_word(&text, "мут") {
        if crate::volume::set_muted(true) {
            app.voice.say("Звук выключен.");
        } else {
            system::volume_mute();
            app.voice.say("Звук выключен.");
        }
        return;
    }
    if contains_any(&text, &["включи звук", "верни звук", "анмут"]) {
        if crate::volume::set_muted(false) {
            app.voice.say("Звук включен.");
        } else {
            system::volume_mute();
            app.voice.say("Звук включен.");
        }
        return;
    }
    if text.contains("громкость") {
        if let Some(n) = first_number(&text) {
            let p = n.clamp(0, 100) as u8;
            if crate::volume::set_percent(p) {
                app.voice.say(&format!("Громкость {p}%."));
            } else {
                app.voice.say("Не удалось изменить громкость.");
            }
            return;
        }
    }

    // ── Музыка: информация и управление ──
    if contains_any(&text, &["что играет", "какая музыка", "какой трек", "что за музыка"]) {
        app.voice.say(&current_track_line(app));
        return;
    }
    if contains_any(
        &text,
        &["перемешай", "случайный трек", "включи случайно", "шафл", "shuffle"],
    ) {
        let current = app.music.lock().unwrap_or_else(|e| e.into_inner()).shuffle;
        let _ = app.audio_tx.send(AudioCmd::SetShuffle(!current));
        app.voice.say(if !current {
            "Перемешивание включено."
        } else {
            "Перемешивание выключено."
        });
        return;
    }
    if has_any_word(&text, &["пауза", "стоп"])
        || contains_any(&text, &["поставь на паузу", "останови музыку"])
    {
        let m = app.music.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if m.has_track {
            let _ = app.audio_tx.send(AudioCmd::Pause);
        } else {
            system::media_play_pause();
        }
        app.voice.say("Пауза.");
        return;
    }
    if contains_any(&text, &["продолжи", "возобнови", "сними с паузы"]) {
        let m = app.music.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if m.has_track && m.paused {
            let _ = app.audio_tx.send(AudioCmd::Resume);
            app.voice.say("Продолжаю.");
        } else if m.has_track && m.playing {
            app.voice.say("Музыка уже играет, сэр.");
        } else if app.library.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            app.voice
                .say("Музыкальная библиотека пуста. Добавьте папки с музыкой в настройках.");
        } else {
            let _ = app.audio_tx.send(AudioCmd::Resume);
            app.voice.say("Включаю музыку.");
        }
        return;
    }
    if contains_any(
        &text,
        &[
            "следующий трек",
            "следующая песня",
            "следующую песню",
            "следующий",
        ],
    ) {
        let m = app.music.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if m.has_track || m.library_len > 0 {
            let _ = app.audio_tx.send(AudioCmd::Next);
        } else {
            system::media_next();
        }
        app.voice.say("Следующий трек.");
        return;
    }
    if contains_any(
        &text,
        &[
            "предыдущий трек",
            "прошлая песня",
            "предыдущую песню",
            "предыдущий",
        ],
    ) {
        let m = app.music.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if m.has_track || m.library_len > 0 {
            let _ = app.audio_tx.send(AudioCmd::Prev);
        } else {
            system::media_prev();
        }
        app.voice.say("Предыдущий трек.");
        return;
    }

    // ── Открытие приложений, сайтов и папок ──
    let open_prefix = text.starts_with("открой") || text.starts_with("запусти");
    let include_prefix = text.starts_with("включи ");
    let include_is_music = include_prefix
        && (text.contains("музык")
            || text.contains("песн")
            || text.contains("трек")
            || text.contains("back in black")
            || text.contains("ии")
            || text.contains("нейросет")
            || text.contains("звук"));
    if open_prefix || (include_prefix && !include_is_music) {
        {
            let mut name = text.clone();
            for w in [
                "пожалуйста",
                "открой",
                "запусти",
                "включи",
                "мне",
                "на компьютере",
                "программу",
                "приложение",
            ] {
                name = name.replace(w, " ");
            }
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            if name.contains("настройк") || name.contains("параметр") {
                app.events.event("open_settings", json!({}));
                app.voice.say("Открываю настройки, сэр.");
            } else if name.contains("папк") {
                let folder_query = name
                    .replace("папку", " ")
                    .replace("папка", " ")
                    .trim()
                    .to_string();
                match system::open_folder(&folder_query) {
                    Some(label) => app.voice.say(&format!("Открываю {label}.")),
                    None => app.voice.say("Папка не найдена."),
                }
            } else if name.is_empty() {
                app.voice.say("Что открыть, сэр?");
            } else if let Some(res) = system::open_app(&name) {
                app.voice.say(&format!("Открываю {res}."));
            } else if let Some(label) = system::open_folder(&name) {
                app.voice.say(&format!("Открываю {label}."));
            } else {
                app.voice.say("Приложение не найдено.");
            }
            return;
        }
    }

    // ── Включение музыки ──
    if text.starts_with("включи") || text.starts_with("поставь") || text.starts_with("поиграй") {
        let query = extract_music_query(&text);
        if query.is_empty() {
            let lib_len = app.library.lock().unwrap_or_else(|e| e.into_inner()).len();
            if lib_len == 0 {
                app.voice
                    .say("Музыкальная библиотека пуста. Добавьте папки с музыкой в настройках.");
            } else {
                let m = app.music.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if m.has_track && m.paused {
                    let _ = app.audio_tx.send(AudioCmd::Resume);
                    app.voice.say("Продолжаю воспроизведение.");
                } else {
                    let _ = app.audio_tx.send(AudioCmd::PlayRandom);
                    app.voice.say("Включаю музыку.");
                }
            }
        } else {
            let found = {
                let lib = app.library.lock().unwrap_or_else(|e| e.into_inner());
                music::find_track(&lib, &query).map(|t| {
                    (
                        t.title.clone(),
                        t.artist.clone(),
                        t.path.clone(),
                        t.duration,
                    )
                })
            };
            if let Some((title, artist, path, duration)) = found {
                let idx = {
                    let lib = app.library.lock().unwrap_or_else(|e| e.into_inner());
                    lib.iter().position(|t| t.path == path)
                };
                match idx {
                    Some(i) => {
                        let _ = app.audio_tx.send(AudioCmd::PlayIndex(i));
                    }
                    None => {
                        let _ = app.audio_tx.send(AudioCmd::PlayFile(TrackLite {
                            title: title.clone(),
                            artist: artist.clone(),
                            duration,
                            path,
                        }));
                    }
                }
                let line = if artist.is_empty() {
                    format!("Включаю {title}.")
                } else {
                    format!("Включаю {title} — {artist}.")
                };
                app.voice.say(&line);
            } else {
                let _ = open::that(format!(
                    "https://music.yandex.ru/search?text={}",
                    urlencoding::encode(&query)
                ));
                app.voice.say(&format!(
                    "В локальной библиотеке не нашёл. Ищу «{query}» в Яндекс.Музыке."
                ));
            }
        }
        return;
    }

    // ── Поиск в интернете ──
    if contains_any(&text, &["найди", "загугли", "поищи"]) || text.starts_with("поиск ") {
        let mut q = text.clone();
        for w in [
            "пожалуйста",
            "в интернете",
            "найди",
            "загугли",
            "поищи",
            "поиск",
        ] {
            q = q.replace(w, " ");
        }
        let q = q.split_whitespace().collect::<Vec<_>>().join(" ");
        if q.is_empty() {
            app.voice.say("Что найти, сэр?");
        } else {
            let _ = open::that(format!(
                "https://www.google.com/search?q={}",
                urlencoding::encode(&q)
            ));
            app.voice.say(&format!("Ищу {q}."));
        }
        return;
    }

    // ── Сайты без слова «открой» ──
    if has_word(&text, "ютуб") || text.contains("youtube") {
        let _ = open::that("https://www.youtube.com");
        app.voice.say("Открываю YouTube.");
        return;
    }
    if has_word(&text, "вк") || text.contains("вконтакте") {
        let _ = open::that("https://vk.com");
        app.voice.say("Открываю ВК.");
        return;
    }

    // ── Погода ──
    if text.contains("погода") || text.contains("прогноз") {
        let mut city = app
            .cfg
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .city
            .clone();
        let rest = if let Some(pos) = text.find(" в ") {
            Some(&text[pos + 3..])
        } else if let Some(pos) = text.find(" во ") {
            Some(&text[pos + 4..])
        } else {
            None
        };
        if let Some(rest) = rest {
            let q = rest
                .replace("пожалуйста", " ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !q.is_empty() {
                city = q;
            }
        }
        let res = net::weather(&city);
        app.voice.say(&res);
        return;
    }

    // ── Новости ──
    if contains_any(&text, &["новости", "что нового"]) {
        let res = net::news();
        app.voice.say_with_limit(&res, 600);
        return;
    }

    // ── Напоминания ──
    if text.contains("напомни") {
        let rest = text.replace("напомни", " ");
        let mut delay = 300i64;
        let mut reminder_text = rest.split_whitespace().collect::<Vec<_>>().join(" ");
        if rest.contains("через") {
            if let Some(secs) = parse_duration_secs(&rest) {
                delay = secs.clamp(1, 30 * 24 * 3600);
            }
            reminder_text = strip_reminder_phrase(&reminder_text);
        }
        let reminder_text = reminder_text
            .replace("пожалуйста", " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if reminder_text.is_empty() {
            app.voice.say("Что напомнить, сэр?");
        } else {
            let due = reminders::now_unix() + delay;
            reminders::add(app, &reminder_text, due);
            app.voice.say(&format!(
                "Хорошо, сэр. Напомню через {}: {reminder_text}",
                humanize_duration(delay)
            ));
        }
        return;
    }

    // ── Заметки и списки дел ──
    if contains_any(
        &text,
        &["покажи заметки", "прочитай заметки", "мои заметки", "что в заметках"],
    ) {
        let notes = app
            .notes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .notes
            .clone();
        if notes.is_empty() {
            app.voice.say("Заметок пока нет, сэр.");
        } else {
            let list: Vec<String> = notes.iter().rev().take(5).map(|n| n.text.clone()).collect();
            app.voice.say(&format!("Ваши заметки: {}", list.join(". ")));
        }
        return;
    }
    if contains_any(
        &text,
        &["покажи список", "что в списке", "прочитай список", "список дел", "мои дела"],
    ) {
        let todos = app
            .notes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .todos
            .clone();
        let active: Vec<String> = todos
            .iter()
            .filter(|t| !t.done)
            .map(|t| t.text.clone())
            .collect();
        if active.is_empty() {
            app.voice.say("Список дел пуст, сэр.");
        } else {
            app.voice.say(&format!("В списке дел: {}", active.join(". ")));
        }
        return;
    }
    if text.contains("очисти заметки") || text.contains("удали все заметки") {
        crate::notes::clear_notes(app);
        app.voice.say("Заметки очищены, сэр.");
        return;
    }
    if text.contains("очисти список") || text.contains("удали все дела") {
        crate::notes::clear_todos(app);
        app.voice.say("Список дел очищен, сэр.");
        return;
    }
    if text.contains("запиши в заметки")
        || text.contains("добавь в заметки")
        || text.contains("создай заметку")
        || text.contains("новая заметка")
    {
        let mut t = text.clone();
        for w in [
            "пожалуйста",
            "запиши в заметки",
            "добавь в заметки",
            "создай заметку",
            "новая заметка",
            "заметку",
            "заметка",
            "запиши",
        ] {
            t = t.replace(w, " ");
        }
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() {
            app.voice.say("Что записать в заметки, сэр?");
        } else {
            crate::notes::add_note(app, &t);
            app.voice.say(&format!("Записал в заметки: {t}"));
        }
        return;
    }
    if text.contains("добавь в список")
        || text.contains("добавь в дела")
        || text.contains("добавь задачу")
        || text.contains("в список покупок")
    {
        let mut t = text.clone();
        for w in [
            "пожалуйста",
            "добавь в список дел",
            "добавь в список покупок",
            "добавь в список",
            "добавь в дела",
            "добавь задачу",
            "в список покупок",
            "в список",
            "список",
        ] {
            t = t.replace(w, " ");
        }
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() {
            app.voice.say("Что добавить в список, сэр?");
        } else {
            crate::notes::add_todo(app, &t);
            app.voice.say(&format!("Добавил в список: {t}"));
        }
        return;
    }
    if contains_any(
        &text,
        &[
            "вычеркни",
            "отметь выполненным",
            "отметь как выполнено",
            "убери из списка",
            "готово из списка",
        ],
    ) {
        let mut t = text.clone();
        for w in [
            "пожалуйста",
            "вычеркни из списка",
            "вычеркни",
            "отметь выполненным",
            "отметь как выполнено",
            "убери из списка",
            "готово из списка",
            "из списка",
            "из дел",
            "пункт",
        ] {
            t = t.replace(w, " ");
        }
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        match crate::notes::complete_todo_by_text(app, &t) {
            Some(done) => app.voice.say(&format!("Готово: {done}.")),
            None => app.voice.say("Не нашёл такой пункт в списке, сэр."),
        }
        return;
    }

    // ── Буфер обмена ──
    if contains_any(&text, &["скопируй", "скопировать"]) {
        let mut t = raw.trim().to_string();
        for w in [
            "Скопируй",
            "скопируй",
            "Скопировать",
            "скопировать",
            "пожалуйста",
        ] {
            t = t.replace(w, " ");
        }
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() {
            app.voice.say("Что скопировать, сэр?");
        } else if system::copy_to_clipboard(&t) {
            app.voice.say("Текст скопирован.");
        } else {
            app.voice.say("Не удалось скопировать текст.");
        }
        return;
    }
    if has_word(&text, "вставь") || text.contains("вставь") {
        system::paste_clipboard();
        app.voice.say("Вставляю.");
        return;
    }

    // ── Пароли ──
    if text.contains("сгенерируй пароль")
        || text.contains("придумай пароль")
        || text.contains("создай пароль")
        || has_word(&text, "пароль")
    {
        let pwd = generate_password(16);
        if system::copy_to_clipboard(&pwd) {
            app.voice
                .say(&format!("Пароль: {pwd}. Скопирован в буфер обмена."));
        } else {
            app.voice.say(&format!("Пароль: {pwd}."));
        }
        return;
    }

    // ── Время, дата, система ──
    if contains_any(&text, &["который час", "сколько времени"]) {
        let now = chrono::Local::now().format("%H:%M").to_string();
        app.voice.say(&format!("Сейчас {now}, сэр."));
        return;
    }
    if contains_any(&text, &["какая сегодня дата", "какое число", "какая дата", "какой сегодня день"]) {
        let now = chrono::Local::now().format("%d.%m.%Y").to_string();
        app.voice.say(&format!("Сегодня {now}."));
        return;
    }
    if contains_any(&text, &["заряд батареи", "батарея", "заряд"]) {
        match system::battery_percent() {
            Some(p) => app.voice.say(&format!("Заряд {p:.0}%.")),
            None => app.voice.say("Батарея не обнаружена, сэр."),
        }
        return;
    }
    if contains_any(&text, &["загрузка процессора", "процессор"]) {
        app.voice
            .say(&format!("Загрузка процессора: {:.0}%.", system::cpu_percent_now()));
        return;
    }
    if contains_any(&text, &["оперативная память", "оперативка"]) {
        app.voice
            .say(&format!("Занято оперативной памяти: {:.0}%.", system::ram_percent_now()));
        return;
    }
    if text.contains("мой ip") || text.contains("айпи") {
        app.voice
            .say(&format!("Ваш IP адрес: {}, сэр.", system::local_ip()));
        return;
    }
    if text.contains("имя компьютера") {
        app.voice
            .say(&format!("Имя компьютера: {}, сэр.", system::hostname()));
        return;
    }

    // ── Блокировка и скриншоты ──
    if text.contains("заблокируй") {
        if system::lock_workstation() {
            app.voice.say("Блокирую, сэр.");
        } else {
            app.voice.say("Не удалось заблокировать компьютер.");
        }
        return;
    }
    if text.contains("скриншот") || text.contains("снимок экрана") {
        if text.contains("через") {
            if let Some(secs) = parse_duration_secs(&text) {
                let delay = secs.clamp(1, 3600);
                app.voice
                    .say(&format!("Сделаю скриншот через {delay} сек., сэр."));
                let app2 = app.clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_secs(delay as u64));
                    match system::take_screenshot() {
                        Ok(path) => app2
                            .events
                            .log("system", &format!("Скриншот сохранён: {path}")),
                        Err(e) => app2
                            .events
                            .log("error", &format!("Скриншот не удался: {e}")),
                    }
                });
            } else {
                app.voice
                    .say("Через сколько секунд сделать скриншот, сэр?");
            }
        } else {
            match system::take_screenshot() {
                Ok(path) => {
                    app.events
                        .log("system", &format!("Скриншот сохранён: {path}"));
                    app.voice.say("Скриншот сохранён, сэр.");
                }
                Err(e) => app
                    .events
                    .log("error", &format!("Скриншот не удался: {e}")),
            }
        }
        return;
    }

    // ── Питание ──
    if contains_any(
        &text,
        &["выключи компьютер", "выключить компьютер", "завершение работы"],
    ) {
        schedule_power(
            app,
            "shutdown",
            "Выключаю компьютер через 30 секунд. Скажите «отмена», чтобы отменить.",
        );
        return;
    }
    if contains_any(
        &text,
        &[
            "перезагрузи компьютер",
            "перезагрузить компьютер",
            "перезагрузка компьютера",
        ],
    ) {
        schedule_power(
            app,
            "reboot",
            "Перезагружаю компьютер через 30 секунд. Скажите «отмена», чтобы отменить.",
        );
        return;
    }
    if text.contains("отмена") || text.contains("отмени выключение") || text.contains("отменить выключение") {
        cancel_power(app);
        return;
    }
    if contains_any(&text, &["спящий режим", "переведи в сон"]) || has_word(&text, "усни") {
        app.voice
            .say("Перевожу компьютер в спящий режим, сэр.");
        if !system::set_suspend(false) {
            app.voice.say("Не удалось перевести компьютер в сон.");
        }
        return;
    }
    if text.contains("гибернация") || text.contains("гибернацию") {
        app.voice.say("Перехожу в гибернацию, сэр.");
        if !system::set_suspend(true) {
            app.voice.say("Не удалось перейти в гибернацию.");
        }
        return;
    }
    if contains_any(&text, &["выйти из системы", "выход из системы", "разлогинься"]) {
        app.voice.say("Выхожу из системы, сэр.");
        run_cmd("shutdown", &["/l"]);
        return;
    }

    // ── Окна ──
    if contains_any(&text, &["сверни окна", "свернуть окна"]) {
        system::hotkey(&[Key::Meta], Key::Unicode('d'));
        app.voice.say("Свернул все окна, сэр.");
        return;
    }
    if contains_any(&text, &["разверни окна", "покажи рабочий стол"]) {
        system::hotkey(&[Key::Meta], Key::Unicode('d'));
        app.voice.say("Показал рабочий стол, сэр.");
        return;
    }
    if contains_any(&text, &["переключи окно", "переключи окна"]) {
        system::hotkey(&[Key::Alt], Key::Tab);
        app.voice.say("Переключаю окна, сэр.");
        return;
    }
    if contains_any(&text, &["закрой окно", "закрыть окно"]) {
        system::hotkey(&[Key::Alt], Key::F4);
        app.voice.say("Закрыл активное окно, сэр.");
        return;
    }

    // ── Утилиты ──
    if text.contains("очисти корзину") {
        if system::empty_recycle_bin() {
            app.voice.say("Корзина очищена, сэр.");
        } else {
            app.voice
                .say("Не удалось очистить корзину — возможно, она уже пуста.");
        }
        return;
    }
    if text.contains("перезагрузи проводник") {
        run_cmd(
            "cmd",
            &[
                "/C",
                "taskkill /f /im explorer.exe & start explorer.exe",
            ],
        );
        app.voice.say("Проводник перезагружен, сэр.");
        return;
    }

    // ── Калькулятор (безопасный разбор выражений) ──
    if contains_any(&text, &["посчитай", "сколько будет", "вычисли"]) {
        let mut expr = text.clone();
        for w in [
            "пожалуйста",
            "сколько будет",
            "посчитай",
            "вычисли",
            "сэр",
        ] {
            expr = expr.replace(w, " ");
        }
        expr = expr
            .replace("умножить на", "*")
            .replace("разделить на", "/")
            .replace("делить на", "/")
            .replace("плюс", "+")
            .replace("минус", "-")
            .replace('х', "*")
            .replace('×', "*")
            .replace('÷', "/")
            .replace(':', "/")
            .replace(',', ".");
        let expr: String = expr
            .chars()
            .filter(|c| c.is_ascii_digit() || "+-*/(). ^".contains(*c))
            .collect();
        match meval::eval_str(&expr) {
            Ok(v) if v.is_finite() => {
                let s = if v.fract().abs() < 1e-9 && v.abs() < 1e15 {
                    format!("{v:.0}")
                } else {
                    let raw = format!("{v:.4}");
                    raw.trim_end_matches('0').trim_end_matches('.').to_string()
                };
                app.voice.say(&format!("Результат: {s}, сэр."));
            }
            _ => app.voice.say("Не удалось вычислить, сэр."),
        }
        return;
    }

    // ── Таймер ──
    if text.contains("таймер") || text.contains("засеки") {
        if let Some(secs) = parse_duration_secs(&text) {
            let secs = secs.clamp(1, 24 * 3600);
            let human = humanize_duration(secs);
            app.voice
                .say(&format!("Запускаю таймер на {human}, сэр."));
            let app2 = app.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(secs as u64));
                app2.voice
                    .say(&format!("Таймер на {human} закончился, сэр."));
            });
        } else {
            app.voice
                .say("На сколько секунд установить таймер, сэр?");
        }
        return;
    }

    // ── Сценарии ──
    if contains_any(&text, &["режим работы", "начни работу", "рабочий режим"]) {
        app.voice
            .say("Режим работы. Открываю Visual Studio Code и Discord, включаю музыку.");
        let _ = system::open_app("vscode");
        let _ = system::open_app("discord");
        let lib_len = app.library.lock().unwrap_or_else(|e| e.into_inner()).len();
        if lib_len > 0 {
            let _ = app.audio_tx.send(AudioCmd::SetShuffle(true));
            let _ = app.audio_tx.send(AudioCmd::PlayRandom);
        }
        return;
    }
    if contains_any(&text, &["доброе утро", "утренний брифинг", "брифинг"]) {
        let date = chrono::Local::now().format("%d.%m.%Y").to_string();
        let city = app.cfg.lock().unwrap_or_else(|e| e.into_inner()).city.clone();
        let weather = net::weather(&city);
        let currency = net::currency();
        app.voice
            .say(&format!("Доброе утро, сэр! Сегодня {date}. {weather}. {currency}"));
        return;
    }
    if contains_any(&text, &["я ухожу", "режим отдыха", "свернись в трей"]) {
        let _ = app.audio_tx.send(AudioCmd::Pause);
        if !crate::volume::set_muted(true) {
            system::volume_mute();
        }
        app.voice
            .say("Хорошего дня, сэр. Ставлю музыку на паузу, выключаю звук и сворачиваюсь в трей.");
        system::hide_window(app.hwnd.load(Ordering::SeqCst));
        app.events.notify_state();
        return;
    }

    // ── Развлечения и справка ──
    if contains_any(&text, &["цитата", "мудрая мысль"]) {
        app.voice.say(random_from(QUOTES));
        return;
    }
    if contains_any(&text, &["анекдот", "шутк", "пошути"]) {
        app.voice.say(random_from(JOKES));
        return;
    }
    if contains_any(&text, &["курс доллара", "курс евро", "курс валют", "курс рубля"]) {
        let res = net::currency();
        app.voice.say(&res);
        return;
    }
    if contains_any(&text, &["как дела"]) {
        app.voice.say("Всё отлично, сэр!");
        return;
    }
    if contains_any(&text, &["кто ты"]) {
        app.voice.say("Я J.A.R.V.I.S., ваш ассистент.");
        return;
    }
    if contains_any(&text, &["спасибо", "благодарю"]) {
        app.voice.say("Всегда пожалуйста, сэр.");
        return;
    }
    if contains_any(&text, &["что умеешь", "команды", "помощь"]) {
        app.voice.say(
            "Я умею: управлять громкостью и музыкой, открывать программы и папки, искать в интернете, показывать погоду, новости и курсы валют, записывать заметки и списки дел, напоминать, генерировать пароли, делать скриншоты, блокировать и выключать ПК, запускать таймеры и сценарии «доброе утро» и «режим работы». Скажите «включи ии» для вопросов к нейросети.",
        );
        return;
    }

    app.voice
        .say("Команда не распознана. Скажите «что умеешь» или введите команду в поле ввода.");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_parsing() {
        assert_eq!(parse_duration_secs("таймер на 10 секунд"), Some(10));
        assert_eq!(parse_duration_secs("засеки 5 минут"), Some(300));
        assert_eq!(parse_duration_secs("через 2 часа"), Some(7200));
        assert_eq!(parse_duration_secs("на десять минут"), Some(600));
        assert_eq!(parse_duration_secs("полчаса"), Some(1800));
        assert_eq!(parse_duration_secs("без числа"), None);
    }

    #[test]
    fn reminder_phrase_stripping() {
        assert_eq!(
            strip_reminder_phrase("через 10 минут купить хлеб"),
            "купить хлеб"
        );
        assert_eq!(
            strip_reminder_phrase("через два часа позвонить маме"),
            "позвонить маме"
        );
        assert_eq!(strip_reminder_phrase("вынести мусор"), "вынести мусор");
    }

    #[test]
    fn music_query_extraction() {
        assert_eq!(extract_music_query("включи музыку back in black"), "back in black");
        assert_eq!(extract_music_query("включи back in black"), "back in black");
        assert_eq!(extract_music_query("поставь кино пожалуйста"), "кино");
        assert_eq!(extract_music_query("включи музыку"), "");
    }

    #[test]
    fn password_generation() {
        let pwd = generate_password(16);
        assert_eq!(pwd.chars().count(), 16);
        assert_ne!(pwd, generate_password(16));
    }

    #[test]
    fn exit_commands_are_recognized() {
        for phrase in [
            "выключись",
            "джарвис выключись",
            "джарвис, выключись",
            "выключись, джарвис",
            "спи джарвис",
            "отключись",
            "джарвис отключись",
            "выключи ассистента",
            "заверши работу",
            "деактивируйся",
        ] {
            assert!(is_exit_command(phrase), "должно выключать: {phrase}");
        }
    }

    #[test]
    fn power_and_sound_commands_are_not_exit() {
        for phrase in [
            "выключи компьютер",
            "джарвис выключи компьютер",
            "выключи звук",
            "джарвис выключи звук",
            "отключи звук",
            "включи музыку",
            "выключи ии",
        ] {
            assert!(!is_exit_command(phrase), "не должно выключать: {phrase}");
        }
    }
}
