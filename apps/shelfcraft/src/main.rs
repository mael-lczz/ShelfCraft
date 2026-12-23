//! Lanceur de ShelfCraft.
#![cfg_attr(windows, windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew, wgpu};
use shelfcraft_core::Platform;
use shelfcraft_ui::Start;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

#[cfg(target_os = "macos")]
const ICON: &[u8] = include_bytes!("../../../assets/app-icon/shelfcraft-macos-512.png");
#[cfg(not(target_os = "macos"))]
const ICON: &[u8] = include_bytes!("../../../assets/app-icon/hicolor/256x256/apps/shelfcraft.png");

fn icon() -> egui::IconData {
    let img = image::load_from_memory(ICON).map(|i| i.to_rgba8()).unwrap_or_default();
    egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}

#[cfg(target_os = "macos")]
fn platform() -> (Arc<dyn Platform>, Option<fn() -> bool>) {
    (Arc::new(shelfcraft_platform_macos::Mac), Some(shelfcraft_platform_macos::use_display_p3))
}
#[cfg(not(target_os = "macos"))]
fn platform() -> (Arc<dyn Platform>, Option<fn() -> bool>) {
    (Arc::new(shelfcraft_core::platform::Neutral), None)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    // Lancé par un agent IA : serveur MCP, sans fenêtre.
    if args.first().is_some_and(|a| a == "mcp") {
        return shelfcraft_mcp::cli(&args[1..], platform().0);
    }
    // Relancée par elle-même après une restauration : l'ancienne fenêtre finit de se fermer.
    if args.iter().any(|a| a == "--attendre") {
        shelfcraft_ui::wait_for_catalog();
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ShelfCraft : {e}");
            ExitCode::FAILURE
        }
    }
}

/// Textures assez grandes pour un aperçu de 45 Mpx à 100 %.
fn gpu() -> WgpuConfiguration {
    let device = |a: &wgpu::Adapter| wgpu::DeviceDescriptor {
        label: Some("shelfcraft"),
        required_limits: wgpu::Limits { max_texture_dimension_2d: a.limits().max_texture_dimension_2d.min(16_384), ..Default::default() },
        ..Default::default()
    };
    WgpuConfiguration { wgpu_setup: WgpuSetup::CreateNew(WgpuSetupCreateNew { device_descriptor: Arc::new(device), ..WgpuSetupCreateNew::without_display_handle() }), ..Default::default() }
}

fn run() -> eframe::Result {
    let folders: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).filter(|p| p.is_dir()).collect();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ShelfCraft")
            .with_app_id("fr.shelfcraft.app")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 600.0])
            .with_icon(icon())
            .with_drag_and_drop(true),
        wgpu_options: gpu(),
        ..Default::default()
    };
    let (platform, wide) = platform();
    eframe::run_native("ShelfCraft", options, Box::new(|cc| Ok(shelfcraft_ui::start(cc, Start { platform, folders, native_menu: true, wide }))))
}
