#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod animator;
mod config;
mod hud;
mod icons;
mod ipc;
mod platform;
mod theme;
mod ui;

use std::sync::atomic::Ordering;
use eframe::egui;
use crate::config::AppSettings;
use crate::platform::{spawn_platform_backend, SharedEngineState};
use crate::ui::WinShadeApp;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let start_minimized = args.iter().any(|a| a.eq_ignore_ascii_case("--minimized"));
    let self_test = args.iter().any(|a| a.eq_ignore_ascii_case("--self-test"));

    // 1. CLI Remote Control (--toggle / --on / --off / --blackout / --opacity <N> / --spotlight / --show / --quit)
    if let Some(remote_cmd) = ipc::parse_cli_remote_command(&args) {
        if ipc::try_send_to_existing(&remote_cmd) {
            return Ok(());
        }
        // If no running instance accepted `--quit` or `--off`, exit cleanly
        if remote_cmd == "quit" || remote_cmd == "off" {
            return Ok(());
        }
    } else if !self_test && !start_minimized && ipc::try_send_to_existing("show") {
        // Single-instance guard: bring existing running window to foreground instead of spawning a duplicate
        return Ok(());
    }

    let initial_settings = AppSettings::load();
    let shared_state = SharedEngineState::new(initial_settings);
    shared_state
        .main_window_visible
        .store(!start_minimized, Ordering::Relaxed);

    let controller = spawn_platform_backend(shared_state.clone());
    if !self_test {
        ipc::start_ipc_server(controller.clone());
    }

    // Ultra-lean zero-GUI standby when launched with `--minimized` (~1.8 MB Private RAM on Windows!)
    if start_minimized && !self_test {
        while !shared_state.show_main_requested.load(Ordering::Relaxed) {
            if shared_state.exit_requested.load(Ordering::Relaxed) {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(90));
        }
        shared_state.show_main_requested.store(false, Ordering::Relaxed);
        shared_state.main_window_visible.store(true, Ordering::Relaxed);
    }

    let icon_rgba = include_bytes!("../assets/icon_64_rgba.bin").to_vec();
    let icon_data = egui::IconData {
        rgba: icon_rgba,
        width: 64,
        height: 64,
    };

    let viewport = egui::ViewportBuilder::default()
        .with_title("WinShade 幕隐")
        .with_app_id("com.winshade.rust")
        .with_inner_size([960.0, 668.0])
        .with_min_inner_size([800.0, 550.0])
        .with_decorations(false)
        .with_transparent(true)
        .with_visible(true)
        .with_icon(std::sync::Arc::new(icon_data));

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "WinShade 幕隐",
        native_options,
        Box::new(move |cc| Ok(Box::new(WinShadeApp::new(cc, controller, self_test)))),
    )
}
