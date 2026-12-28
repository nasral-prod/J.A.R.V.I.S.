#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod commands;
mod config;
mod discord;
mod engines;
mod events;
mod music;
mod net;
mod notes;
mod reminders;
mod sapi;
mod system;
mod voice;
mod volume;

use app::App;
use events::{EventSink, UserEvent};
use serde_json::Value;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, WindowBuilder};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use wry::WebViewBuilder;

const HTML_TEMPLATE: &str = include_str!("../ui/index.html");
const LOGO_DATA: &str = include_str!("../ui/logo.txt");
const OVERLAY_HTML: &str = include_str!("../ui/overlay.html");

fn window_icon() -> Option<Icon> {
    let bytes = include_bytes!("../assets/jarvis.ico");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h).ok()
}

fn tray_icon_for(state: &str) -> Option<tray_icon::Icon> {
    let bytes: &[u8] = match state {
        "listening" => include_bytes!("../assets/tray-listening.png"),
        "speaking" => include_bytes!("../assets/tray-speaking.png"),
        "ai" => include_bytes!("../assets/tray-ai.png"),
        _ => include_bytes!("../assets/tray-idle.png"),
    };
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    tray_icon::Icon::from_rgba(img.into_raw(), w, h).ok()
}

fn setup_tray(proxy: &tao::event_loop::EventLoopProxy<UserEvent>) -> Option<tray_icon::TrayIcon> {
    let menu = Menu::new();
    let item_show = MenuItem::with_id("show", "Открыть J.A.R.V.I.S.", true, None);
    let item_listen = MenuItem::with_id("listen", "Вкл/выкл микрофон", true, None);
    let item_stop = MenuItem::with_id("stop_speak", "Замолчать", true, None);
    let sep = PredefinedMenuItem::separator();
    let item_quit = MenuItem::with_id("quit", "Выход", true, None);
    let _ = menu.append(&item_show);
    let _ = menu.append(&item_listen);
    let _ = menu.append(&item_stop);
    let _ = menu.append(&sep);
    let _ = menu.append(&item_quit);

    let tray = TrayIconBuilder::new()
        .with_tooltip("J.A.R.V.I.S. by Heyxi")
        .with_icon(tray_icon_for("idle")?)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .ok()?;

    let p_menu = proxy.clone();
    thread::spawn(move || {
        while let Ok(event) = MenuEvent::receiver().recv() {
            let id = event.id().0.clone();
            let user_event = match id.as_str() {
                "show" => UserEvent::TrayShow,
                "listen" => UserEvent::TrayToggleListen,
                "stop_speak" => UserEvent::TrayStopSpeak,
                "quit" => UserEvent::TrayQuit,
                _ => continue,
            };
            let _ = p_menu.send_event(user_event);
        }
    });

    let p_tray = proxy.clone();
    thread::spawn(move || {
        while let Ok(event) = TrayIconEvent::receiver().recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = p_tray.send_event(UserEvent::TrayShow);
            }
        }
    });

    Some(tray)
}

fn handle_ipc(app: &Arc<App>, body: &str) {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return;
    };
    let id = value.get("id").and_then(|v| v.as_u64()).unwrap_or(0);
    let cmd = value
        .get("cmd")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let args = value.get("args").cloned().unwrap_or(Value::Null);
    let app = app.clone();
    thread::spawn(move || {
        let result = app.handle_request(&cmd, &args);
        app.events.reply(id, &result);
    });
}

struct VisualState {
    tray_state: String,
    overlay_state: String,
    overlay_visible: bool,
}

fn sync_visuals(
    app: &Arc<App>,
    window: &tao::window::Window,
    overlay_window: &tao::window::Window,
    overlay_webview: &wry::WebView,
    tray: Option<&tray_icon::TrayIcon>,
    vis: &mut VisualState,
    subtitle: &str,
) {
    let listening = app.listening.load(Ordering::SeqCst);
    let speaking = app.speaking.load(Ordering::SeqCst);
    let thinking = app.ai_busy.load(Ordering::SeqCst);
    let ai = app.ai_mode.load(Ordering::SeqCst);
    let state = if speaking {
        "speaking"
    } else if thinking {
        "thinking"
    } else if listening {
        "listening"
    } else if ai {
        "ai"
    } else {
        "idle"
    };

    if state != vis.tray_state {
        vis.tray_state = state.to_string();
        if let Some(t) = tray {
            if let Some(icon) = tray_icon_for(state) {
                let _ = t.set_icon(Some(icon));
            }
            let tip = match state {
                "listening" => "J.A.R.V.I.S. — слушает…",
                "speaking" => "J.A.R.V.I.S. — говорит",
                "thinking" => "J.A.R.V.I.S. — думает",
                "ai" => "J.A.R.V.I.S. — ИИ-режим",
                _ => "J.A.R.V.I.S. by Heyxi",
            };
            let _ = t.set_tooltip(Some(tip));
        }
    }

    let hidden = !window.is_visible() || window.is_minimized();
    // Маленький ответ показывается всегда, когда Джарвис отвечает (говорит/думает),
    // а индикатор «слушаю» — когда окно скрыто или свёрнуто.
    let show_overlay = matches!(state, "speaking" | "thinking") || (hidden && state == "listening");
    if show_overlay {
        if !vis.overlay_visible {
            overlay_window.set_visible(true);
            vis.overlay_visible = true;
            vis.overlay_state.clear();
        }
        let (sub, text) = match state {
            "speaking" => ("J.A.R.V.I.S. · by Heyxi", subtitle.to_string()),
            "thinking" => ("J.A.R.V.I.S. · by Heyxi", "Обрабатываю запрос…".to_string()),
            _ => ("J.A.R.V.I.S. · by Heyxi", "Скажите команду, сэр…".to_string()),
        };
        let key = format!("{state}\u{1}{sub}\u{1}{text}");
        if vis.overlay_state != key {
            vis.overlay_state = key;
            let state_js = serde_json::to_string(state).unwrap_or_else(|_| "\"idle\"".into());
            let sub_js = serde_json::to_string(sub).unwrap_or_else(|_| "\"\"".into());
            let text_js = serde_json::to_string(&text).unwrap_or_else(|_| "\"\"".into());
            let js = format!(
                "window.__overlayState && window.__overlayState({state_js}, {sub_js}, {text_js});"
            );
            let _ = overlay_webview.evaluate_script(&js);
        }
    } else if vis.overlay_visible {
        overlay_window.set_visible(false);
        vis.overlay_visible = false;
    }
}

fn run_gui() {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let sink = EventSink::new(proxy.clone());
    let app = App::new(sink);

    let window = WindowBuilder::new()
        .with_title("J.A.R.V.I.S. — by Heyxi")
        .with_inner_size(LogicalSize::new(1300.0, 690.0))
        .with_min_inner_size(LogicalSize::new(980.0, 620.0))
        .with_window_icon(window_icon())
        .build(&event_loop)
        .expect("Не удалось создать окно");
    app.hwnd.store(window.hwnd() as isize, Ordering::SeqCst);

    // Оверлей-индикатор «слушаю» (появляется, когда окно скрыто/свёрнуто).
    let overlay_window = WindowBuilder::new()
        .with_title("J.A.R.V.I.S. Indicator")
        .with_inner_size(LogicalSize::new(480.0, 116.0))
        .with_decorations(false)
        .with_always_on_top(true)
        .with_resizable(false)
        .with_visible(false)
        .with_skip_taskbar(true)
        .build(&event_loop)
        .expect("Не удалось создать окно индикатора");
    if let Some(monitor) = overlay_window.primary_monitor() {
        let ms = monitor.size();
        let mp = monitor.position();
        let scale = overlay_window.scale_factor();
        let w = (480.0 * scale) as i32;
        let h = (116.0 * scale) as i32;
        // Маленький ответ появляется внизу по центру экрана, как субтитры.
        overlay_window.set_outer_position(tao::dpi::PhysicalPosition::new(
            mp.x + (ms.width as i32 - w) / 2,
            mp.y + ms.height as i32 - h - (58.0 * scale) as i32,
        ));
    }
    // Данные WebView2 храним в %APPDATA%\JARVIS\WebView2, чтобы не мусорить рядом с exe.
    let mut web_context = wry::WebContext::new(Some(config::data_dir().join("WebView2")));
    let overlay_webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_html(OVERLAY_HTML)
        .build(&overlay_window)
        .expect("Не удалось создать WebView индикатора");

    let tray = setup_tray(&proxy);

    let html = HTML_TEMPLATE.replace("__LOGO_DATA__", LOGO_DATA);
    let ipc_app = app.clone();
    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_html(html)
        .with_devtools(cfg!(debug_assertions))
        .with_ipc_handler(move |request| {
            handle_ipc(&ipc_app, request.body());
        })
        .build(&window)
        .expect("Не удалось создать WebView (проверьте, установлен ли WebView2)");

    let main_webview = RefCell::new(Some(webview));
    let overlay_webview = RefCell::new(Some(overlay_webview));
    let mut vis = VisualState {
        tray_state: String::new(),
        overlay_state: String::new(),
        overlay_visible: false,
    };
    let mut subtitle = String::new();

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(500));
        match event {
            Event::UserEvent(UserEvent::Js(js)) => {
                if let Some(wv) = main_webview.borrow().as_ref() {
                    let _ = wv.evaluate_script(&js);
                }
            }
            Event::UserEvent(UserEvent::Subtitle(text)) => {
                subtitle = text;
                vis.overlay_state.clear();
                if let Some(owv) = overlay_webview.borrow().as_ref() {
                    sync_visuals(
                        &app,
                        &window,
                        &overlay_window,
                        owv,
                        tray.as_ref(),
                        &mut vis,
                        &subtitle,
                    );
                }
            }
            Event::UserEvent(UserEvent::StateChanged) => {
                if let Some(owv) = overlay_webview.borrow().as_ref() {
                    sync_visuals(
                        &app,
                        &window,
                        &overlay_window,
                        owv,
                        tray.as_ref(),
                        &mut vis,
                        &subtitle,
                    );
                }
            }
            Event::UserEvent(UserEvent::TrayShow) => {
                window.set_visible(true);
                let _ = window.set_minimized(false);
                window.set_focus();
                app.events.notify_state();
            }
            Event::UserEvent(UserEvent::TrayToggleListen) => {
                let now = !app.listening.load(Ordering::SeqCst);
                app.listening.store(now, Ordering::SeqCst);
                app.emit_state();
            }
            Event::UserEvent(UserEvent::TrayStopSpeak) => {
                app.voice.stop_speaking();
            }
            Event::UserEvent(UserEvent::TrayQuit) => {
                *control_flow = ControlFlow::Exit;
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                let minimize_to_tray = app
                    .cfg
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .minimize_to_tray;
                if minimize_to_tray {
                    window.set_visible(false);
                    app.events.notify_state();
                } else {
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::WindowEvent {
                event: WindowEvent::Focused(true),
                ..
            } => {
                app.events.notify_state();
            }
            Event::NewEvents(_) => {
                if let Some(owv) = overlay_webview.borrow().as_ref() {
                    sync_visuals(
                        &app,
                        &window,
                        &overlay_window,
                        owv,
                        tray.as_ref(),
                        &mut vis,
                        &subtitle,
                    );
                }
            }
            _ => {}
        }
    });
}

fn run_selftest() {
    println!("== JARVIS selftest v{} ==", env!("CARGO_PKG_VERSION"));
    let cfg = config::Config::load();
    println!(
        "config: city={}, voice={}, engine={}, ai={}",
        cfg.city, cfg.voice_enabled, cfg.voice_engine, cfg.ai_provider
    );
    let tracks = music::scan_library(&cfg.music_folders);
    println!("music library: {} tracks", tracks.len());
    for t in tracks.iter().take(5) {
        println!("  - {} — {} ({:.0}s)", t.title, t.artist, t.duration);
    }
    println!("weather(default): {}", net::weather(&cfg.city));
    println!("weather(москве): {}", net::weather("москве"));
    println!("news: {}", net::news());
    println!("currency: {}", net::currency());
    println!("ai: {}", net::ask_ai("Скажи привет одним словом"));
    println!(
        "tts(gtts): {}",
        match voice::fetch_tts("Проверка связи") {
            Ok(b) => format!("{} bytes", b.len()),
            Err(e) => format!("ERROR {e}"),
        }
    );
    println!(
        "edge tts: {}",
        match engines::edge_synth("Проверка связи, сэр.", "ru-RU-DmitryNeural") {
            Ok(b) => format!("{} bytes", b.len()),
            Err(e) => format!("ERROR {e}"),
        }
    );
    let piper_log = |msg: &str| println!("  piper: {msg}");
    println!(
        "piper synth: {}",
        match engines::piper_synth("Проверка связи, сэр.", "ru_RU-dmitri-medium", &piper_log) {
            Ok(b) => format!("{} bytes", b.len()),
            Err(e) => format!("ERROR {e}"),
        }
    );
    let el_key = cfg.elevenlabs_api_key.trim();
    if el_key.is_empty() {
        println!("elevenlabs: ключ не задан (движок включится после ввода ключа в настройках)");
    } else {
        println!(
            "elevenlabs synth: {}",
            match engines::eleven_synth(
                "Проверка связи",
                el_key,
                &cfg.elevenlabs_voice_id,
                &cfg.elevenlabs_model
            ) {
                Ok(b) => format!("{} bytes", b.len()),
                Err(e) => format!("ERROR {e}"),
            }
        );
    }
    println!("sapi voices: {:?}", sapi::list_voices());
    println!(
        "sapi synth: {}",
        match sapi::synthesize("Проверка связи", 0.95) {
            Ok(b) => format!("{} bytes", b.len()),
            Err(e) => format!("ERROR {e}"),
        }
    );
    println!("volume: {:?}", volume::get());
    println!(
        "screenshot: {}",
        match system::take_screenshot() {
            Ok(p) => p,
            Err(e) => format!("ERROR {e}"),
        }
    );
    println!(
        "system: cpu={:.0}% ram={:.0}% battery={:?} ip={} host={}",
        system::cpu_percent_now(),
        system::ram_percent_now(),
        system::battery_percent(),
        system::local_ip(),
        system::hostname()
    );
    println!("mic: {}", voice::mic_selftest());
    let notes_data = notes::load();
    println!(
        "notes: {} notes, {} todos",
        notes_data.notes.len(),
        notes_data.todos.len()
    );
    println!("reminders on disk: {}", reminders::load().len());
    println!("== done ==");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--selftest") {
        run_selftest();
        return;
    }
    run_gui();
}
