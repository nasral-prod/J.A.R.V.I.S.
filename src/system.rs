use crate::config;
use crate::events::EventSink;
use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use serde_json::json;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::{Disks, System};

// ─────────────────────────── Ввод (клавиши) ───────────────────────────

fn enigo() -> Option<Enigo> {
    Enigo::new(&Settings::default()).ok()
}

pub fn press_key(key: Key) {
    if let Some(mut e) = enigo() {
        let _ = e.key(key, Direction::Click);
    }
}

pub fn press_key_times(key: Key, times: usize) {
    if let Some(mut e) = enigo() {
        for _ in 0..times {
            let _ = e.key(key, Direction::Click);
            thread::sleep(Duration::from_millis(40));
        }
    }
}

pub fn hotkey(mods: &[Key], key: Key) {
    if let Some(mut e) = enigo() {
        for m in mods {
            let _ = e.key(*m, Direction::Press);
            thread::sleep(Duration::from_millis(15));
        }
        let _ = e.key(key, Direction::Click);
        for m in mods.iter().rev() {
            let _ = e.key(*m, Direction::Release);
        }
    }
}

pub fn volume_up() {
    press_key_times(Key::VolumeUp, 2);
}

pub fn volume_down() {
    press_key_times(Key::VolumeDown, 2);
}

pub fn volume_mute() {
    press_key(Key::VolumeMute);
}

pub fn media_play_pause() {
    press_key(Key::MediaPlayPause);
}

pub fn media_next() {
    press_key(Key::MediaNextTrack);
}

pub fn media_prev() {
    press_key(Key::MediaPrevTrack);
}

pub fn paste_clipboard() {
    hotkey(&[Key::Control], Key::Unicode('v'));
}

// ─────────────────────────── Буфер обмена ───────────────────────────

pub fn copy_to_clipboard(text: &str) -> bool {
    match arboard::Clipboard::new() {
        Ok(mut cb) => cb.set_text(text.to_string()).is_ok(),
        Err(_) => false,
    }
}

// ─────────────────────────── Windows-утилиты ───────────────────────────

pub fn lock_workstation() -> bool {
    use windows::Win32::System::Shutdown::LockWorkStation;
    unsafe { LockWorkStation().is_ok() }
}

pub fn empty_recycle_bin() -> bool {
    use windows::Win32::UI::Shell::SHEmptyRecycleBinW;
    use windows::core::PCWSTR;
    // SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND
    unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), 7).is_ok() }
}

pub fn set_suspend(hibernate: bool) -> bool {
    use windows::Win32::System::Power::SetSuspendState;
    unsafe { SetSuspendState(hibernate, false, false) }
}

fn read_battery() -> Option<f32> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    // 128 — «нет системной батареи», 255 — «неизвестно».
    if status.BatteryFlag & 128 != 0 || status.BatteryLifePercent == 255 {
        return None;
    }
    Some(status.BatteryLifePercent as f32)
}

pub fn battery_percent() -> Option<f32> {
    read_battery()
}

pub fn cpu_percent_now() -> f32 {
    let mut sys = new_system();
    sys.refresh_cpu_usage();
    thread::sleep(Duration::from_millis(250));
    sys.refresh_cpu_usage();
    sys.global_cpu_usage()
}

pub fn ram_percent_now() -> f32 {
    let mut sys = new_system();
    sys.refresh_memory();
    let total = sys.total_memory();
    if total > 0 {
        sys.used_memory() as f32 / total as f32 * 100.0
    } else {
        0.0
    }
}

pub fn local_ip() -> String {
    let try_udp = || -> Option<String> {
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect("8.8.8.8:80").ok()?;
        Some(socket.local_addr().ok()?.ip().to_string())
    };
    try_udp().unwrap_or_else(|| "неизвестно".into())
}

pub fn hostname() -> String {
    System::host_name().unwrap_or_else(|_| "неизвестно".into())
}

pub fn username() -> String {
    std::env::var("USERNAME").unwrap_or_else(|_| "пользователь".into())
}

// ─────────────────────────── Скриншоты ───────────────────────────

pub fn take_screenshot() -> Result<String, String> {
    let screens = screenshots::Screen::all().map_err(|e| e.to_string())?;
    let screen = screens.first().ok_or_else(|| "экран не найден".to_string())?;
    let image = screen.capture().map_err(|e| e.to_string())?;
    let dir = config::screenshots_dir();
    let name = format!(
        "screenshot_{}.png",
        chrono::Local::now().format("%Y%m%d_%H%M%S")
    );
    let path = dir.join(name);
    image.save(&path).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

// ─────────────────────────── Системный монитор ───────────────────────────

fn new_system() -> System {
    System::new_all().unwrap_or_else(|_| System::new().expect("sysinfo"))
}

pub fn spawn_system_ticker(events: EventSink) {
    thread::spawn(move || {
        let mut sys = new_system();
        sys.refresh_cpu_usage();
        sys.refresh_memory();

        let mut disks: Option<Disks> = Disks::new_with_refreshed_list().ok();
        let mut last_disks = Instant::now();
        let system_drive = std::env::var("SystemDrive")
            .unwrap_or_else(|_| "C:".into())
            .to_lowercase();

        let ip = local_ip();
        let user = username();
        let host = hostname();
        let mut battery: Option<f32> = read_battery();
        let mut tick: u64 = 0;

        loop {
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            if last_disks.elapsed() > Duration::from_secs(15) {
                disks = Disks::new_with_refreshed_list().ok();
                last_disks = Instant::now();
            }
            if tick % 5 == 0 {
                battery = read_battery();
            }

            let cpu = sys.global_cpu_usage();
            let total_mem = sys.total_memory();
            let ram = if total_mem > 0 {
                sys.used_memory() as f32 / total_mem as f32 * 100.0
            } else {
                0.0
            };
            let disk = disks
                .as_ref()
                .and_then(|d| {
                    d.into_iter()
                        .find(|d| {
                            d.mount_point()
                                .to_string_lossy()
                                .to_lowercase()
                                .starts_with(&system_drive)
                        })
                        .or_else(|| d.into_iter().next())
                })
                .map(|d| {
                    let total = d.total_space();
                    if total > 0 {
                        (total - d.available_space()) as f32 / total as f32 * 100.0
                    } else {
                        0.0
                    }
                })
                .unwrap_or(0.0);

            events.event(
                "system",
                json!({
                    "cpu": cpu,
                    "ram": ram,
                    "disk": disk,
                    "battery": battery,
                    "ip": ip,
                    "user": user,
                    "host": host
                }),
            );

            tick += 1;
            thread::sleep(Duration::from_secs(2));
        }
    });
}

// ─────────────────────────── Поиск и запуск программ ───────────────────────────

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from)
}

fn common_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for var in [
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
    ] {
        if let Some(d) = env_dir(var) {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
    }
    dirs
}

fn find_in_common(relatives: &[&str]) -> Option<PathBuf> {
    for base in common_dirs() {
        for rel in relatives {
            let candidate = base.join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        for name in names {
            for ext in [".exe", ".cmd", ".bat"] {
                let candidate = dir.join(format!("{name}{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn find_discord() -> Option<PathBuf> {
    let local = env_dir("LOCALAPPDATA")?;
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for variant in ["Discord", "DiscordPTB", "DiscordCanary"] {
        let root = local.join(variant);
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(version) = name.strip_prefix("app-") else {
                continue;
            };
            let exe = entry.path().join("Discord.exe");
            if !exe.is_file() {
                continue;
            }
            let ver: Vec<u32> = version
                .split('.')
                .filter_map(|p| p.parse::<u32>().ok())
                .collect();
            if best.as_ref().map(|(v, _)| ver > *v).unwrap_or(true) {
                best = Some((ver, exe));
            }
        }
    }
    best.map(|(_, p)| p)
}

fn find_vscode() -> Option<PathBuf> {
    find_in_common(&[
        "Programs\\Microsoft VS Code\\Code.exe",
        "Microsoft VS Code\\Code.exe",
        "Programs\\Microsoft VS Code Insiders\\Code - Insiders.exe",
        "Microsoft VS Code Insiders\\Code - Insiders.exe",
    ])
    .or_else(|| find_in_path(&["code"]))
}

fn find_chrome() -> Option<PathBuf> {
    find_in_common(&[
        "Google\\Chrome\\Application\\chrome.exe",
        "Google\\Chrome Beta\\Application\\chrome.exe",
    ])
    .or_else(|| find_in_path(&["chrome"]))
}

fn find_yandex_music() -> Option<PathBuf> {
    find_in_common(&[
        "Programs\\YandexMusic\\YandexMusic.exe",
        "YandexMusic\\YandexMusic.exe",
    ])
}

fn find_telegram() -> Option<PathBuf> {
    find_in_common(&["Telegram Desktop\\Telegram.exe"]).or_else(|| find_in_path(&["Telegram"]))
}

/// Запускает исполняемый файл. .cmd/.bat запускаются через cmd /C start.
pub fn launch_path(path: &Path) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let result = if ext == "cmd" || ext == "bat" {
        Command::new("cmd")
            .args(["/C", "start", "", &path.to_string_lossy()])
            .spawn()
    } else {
        Command::new(path).spawn()
    };
    result.map(|_| ()).map_err(|e| e.to_string())
}

fn spawn_program(program: &str) -> bool {
    Command::new(program).spawn().is_ok()
}

fn open_url(url: &str) {
    let _ = open::that(url);
}

fn has_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric() && c != '-')
        .any(|w| w == word)
}

/// Открывает приложение/сайт по названию. Возвращает человекочитаемое описание.
pub fn open_app(name: &str) -> Option<String> {
    let n = name.trim().to_lowercase();
    if n.is_empty() {
        return None;
    }

    // VS Code
    if n.contains("vscode")
        || n.contains("vs code")
        || n.contains("вижуал студио")
        || n.contains("визуал студио")
        || has_word(&n, "код")
    {
        if let Some(path) = find_vscode() {
            if launch_path(&path).is_ok() {
                return Some("Visual Studio Code".into());
            }
        }
        return None;
    }

    // Яндекс Музыка
    if n.contains("яндекс музыка") || n.contains("яндекс музык") || n.contains("яндексмузыка") {
        if let Some(path) = find_yandex_music() {
            if launch_path(&path).is_ok() {
                return Some("Яндекс Музыку".into());
            }
        }
        open_url("https://music.yandex.ru");
        return Some("Яндекс Музыку в браузере".into());
    }

    // Telegram
    if n.contains("телеграм") || n.contains("telegram") || has_word(&n, "тг") {
        if let Some(path) = find_telegram() {
            if launch_path(&path).is_ok() {
                return Some("Telegram".into());
            }
        }
        open_url("https://web.telegram.org");
        return Some("Telegram в браузере".into());
    }

    // Discord
    if n.contains("дискорд") || n.contains("discord") {
        if let Some(path) = find_discord() {
            if launch_path(&path).is_ok() {
                return Some("Discord".into());
            }
        }
        open_url("https://discord.com/app");
        return Some("Discord в браузере".into());
    }

    // Браузер / Chrome
    if n.contains("браузер") || n.contains("хром") || n.contains("chrome") {
        if let Some(path) = find_chrome() {
            if launch_path(&path).is_ok() {
                return Some("Google Chrome".into());
            }
        }
        open_url("https://www.google.com");
        return Some("браузер по умолчанию".into());
    }

    // Сайты
    if n.contains("ютуб") || n.contains("youtube") {
        open_url("https://www.youtube.com");
        return Some("YouTube".into());
    }
    if has_word(&n, "вк") || n.contains("вконтакте") || n.contains("vkontakte") {
        open_url("https://vk.com");
        return Some("ВКонтакте".into());
    }
    if has_word(&n, "гугл") || has_word(&n, "google") {
        open_url("https://www.google.com");
        return Some("Google".into());
    }
    if n.contains("github") || n.contains("гитхаб") {
        open_url("https://github.com");
        return Some("GitHub".into());
    }

    // Системные программы
    if has_word(&n, "блокнот") || n.contains("notepad") {
        return spawn_program("notepad.exe").then(|| "Блокнот".into());
    }
    if has_word(&n, "калькулятор") || n.contains("calc") {
        return spawn_program("calc.exe").then(|| "Калькулятор".into());
    }
    if has_word(&n, "проводник") || n.contains("explorer") {
        return spawn_program("explorer.exe").then(|| "Проводник".into());
    }
    if has_word(&n, "paint") || has_word(&n, "паинт") || has_word(&n, "пейнт") {
        return spawn_program("mspaint.exe").then(|| "Paint".into());
    }
    if n.contains("wordpad") || n.contains("вордпад") || n.contains("ворд пад") {
        return spawn_program("write.exe").then(|| "WordPad".into());
    }
    if n.contains("диспетчер задач") || n.contains("taskmgr") {
        return spawn_program("taskmgr.exe").then(|| "Диспетчер задач".into());
    }
    if n.contains("командную строку")
        || n.contains("командная строка")
        || n.contains("command prompt")
        || has_word(&n, "cmd")
        || has_word(&n, "консоль")
    {
        return spawn_program("cmd.exe").then(|| "Командную строку".into());
    }
    if n.contains("powershell") || n.contains("пауэршелл") || n.contains("повершелл") {
        return spawn_program("powershell.exe").then(|| "PowerShell".into());
    }
    if n.contains("параметры") || n.contains("настройки windows") {
        open_url("ms-settings:");
        return Some("Параметры Windows".into());
    }

    None
}

/// Открывает стандартную папку пользователя по названию.
pub fn open_folder(name: &str) -> Option<String> {
    let n = name.trim().to_lowercase();
    let candidates: Vec<(Vec<&str>, Option<PathBuf>, &str)> = vec![
        (
            vec!["загрузк", "download"],
            dirs::download_dir(),
            "Загрузки",
        ),
        (
            vec!["документ", "document"],
            dirs::document_dir(),
            "Документы",
        ),
        (vec!["видео", "video"], dirs::video_dir(), "Видео"),
        (vec!["музык", "music"], dirs::audio_dir(), "Музыка"),
        (
            vec!["изображен", "картинк", "фото", "picture"],
            dirs::picture_dir(),
            "Изображения",
        ),
        (
            vec!["рабочий стол", "desktop"],
            dirs::desktop_dir(),
            "Рабочий стол",
        ),
        (vec!["домашн", "home"], dirs::home_dir(), "Домашняя папка"),
    ];
    for (keys, dir, label) in candidates {
        if keys.iter().any(|k| n.contains(k)) {
            let dir = dir?;
            if open::that(&dir).is_ok() {
                return Some(label.to_string());
            }
            return None;
        }
    }
    // Произвольный путь, если он существует.
    let path = PathBuf::from(name.trim());
    if path.is_dir() && open::that(&path).is_ok() {
        return Some(name.trim().to_string());
    }
    None
}

// ─────────────────────────── Окно, Discord-хоткеи, автозапуск ───────────────────────────

pub fn hide_window(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
    if hwnd != 0 {
        unsafe {
            let _ = ShowWindow(HWND(hwnd as *mut core::ffi::c_void), SW_HIDE);
        }
    }
}

pub fn show_window(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SW_SHOW, ShowWindow};
    if hwnd != 0 {
        unsafe {
            let _ = ShowWindow(HWND(hwnd as *mut core::ffi::c_void), SW_SHOW);
        }
    }
}

/// Глобальные хоткеи Discord (должны быть включены в настройках Discord — по умолчанию включены).
pub fn discord_toggle_mute() {
    hotkey(&[Key::Control, Key::Shift], Key::Unicode('m'));
}

pub fn discord_toggle_deafen() {
    hotkey(&[Key::Control, Key::Shift], Key::Unicode('d'));
}

const AUTOSTART_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

pub fn set_autostart(enabled: bool) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    if enabled {
        let value = format!("\"{}\"", exe.display());
        Command::new("reg")
            .args([
                "add",
                AUTOSTART_KEY,
                "/v",
                "JARVIS",
                "/t",
                "REG_SZ",
                "/d",
                value.as_str(),
                "/f",
            ])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    } else {
        Command::new("reg")
            .args(["delete", AUTOSTART_KEY, "/v", "JARVIS", "/f"])
            .output()
            .map(|o| o.status.success() || true)
            .unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_matching_does_not_match_substrings() {
        assert!(has_word("открой вк", "вк"));
        assert!(!has_word("включи музыку", "вк"));
        assert!(!has_word("закрой вкладку", "вк"));
    }
}
