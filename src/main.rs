#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use lastsnap::app::{self, LastSnapApp};
use lastsnap::{events, platform, tray};
use std::time::Duration;

fn dbg_log(line: &str) {
    lastsnap::debug_log(line);
}

fn main() -> eframe::Result<()> {
    #[cfg(debug_assertions)]
    {
        let _ = std::fs::write(std::env::temp_dir().join("lastsnap-debug.log"), "");
        dbg_log(&format!("start pid={}", std::process::id()));
        std::panic::set_hook(Box::new(|info| {
            dbg_log(&format!(
                "PANIC: {}\n{}",
                info,
                std::backtrace::Backtrace::force_capture()
            ));
        }));
    }
    platform::init_dpi();
    platform::hide_console_window();

    // Single instance: a second launch passes its request (Settings,
    // Clipboard, an image, ...) to the running copy and wakes it.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let background = args.iter().any(|a| a == "--background");
    let Some(_instance) = platform::acquire_single_instance() else {
        let requested = app::write_launch_request(&args);
        if requested || !background {
            platform::signal_show_event();
        }
        return Ok(());
    };
    let show_event = platform::create_show_event();

    // Tray, hook and hotkeys all publish through `events`; the forwarder moves
    // them to the UI thread and wakes egui.
    let rx = events::init();
    app::init_event_forwarder(rx);
    tray::start();
    platform::start_foreground_watcher();

    if let Some(ev) = show_event {
        let ev_addr = ev.0 as isize;
        std::thread::Builder::new()
            .name("lastsnap-show-watch".into())
            .spawn(move || loop {
                if platform::wait_event_addr(ev_addr) {
                    app::push_event(events::AppEvent::Show);
                } else {
                    std::thread::sleep(Duration::from_millis(120));
                }
            })
            .ok();
    }

    let icon = {
        let size = 64u32;
        let rgba = platform::app_icon_rgba(size);
        egui::IconData {
            rgba,
            width: size,
            height: size,
        }
    };

    let title = std::env::var("LASTSNAP_WINDOW_TITLE").unwrap_or_else(|_| "LastSnap".to_string());
    let viewport = egui::ViewportBuilder::default()
        .with_title(&title)
        .with_app_id("LastSnap")
        .with_inner_size([1180.0, 780.0])
        .with_min_inner_size([960.0, 640.0])
        .with_decorations(false)
        .with_transparent(false)
        .with_icon(icon)
        .with_visible(!background);

    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };

    dbg_log("entering eframe::run_native");
    let result = eframe::run_native(
        &title,
        options,
        Box::new(|cc| Ok(Box::new(LastSnapApp::new(cc)))),
    );
    dbg_log(&format!("run_native returned: {:?}", result.as_ref().map(|_| ())));

    tray::stop();
    result
}
