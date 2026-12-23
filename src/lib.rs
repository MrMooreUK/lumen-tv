//! Lumen TV for Google TV / Android TV (full screen, remote control). The app starts in
//! `android_main`; `run_preview` opens the same screens in a TV-sized window for the build
//! checks. TV services (folders, player app, leaving the app) live in `platform.rs`.

pub mod app;
pub mod art;
mod aurora;
mod brand;
pub mod loader;
pub mod m3u;
pub mod model;
pub mod nav;
pub mod overlays;
pub mod pages;
pub mod phone;
pub mod platform;
pub mod player;
pub mod player_ui;
pub mod redact;
pub mod screens;
pub mod search;
pub mod speedtest;
pub mod stalker;
pub mod store;
pub mod stream_info;
pub mod theme;
pub mod updater;
pub mod video;
pub mod widgets;
pub mod wikidata;
pub mod xmltv;
pub mod xtream;

/// Preview window at the TV's size (960×540 points). `--screenshot <file.png>` draws ~120
/// frames, saves a PNG and exits.
pub fn run_preview() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let shot = args
        .iter()
        .position(|a| a == "--screenshot")
        .and_then(|i| args.get(i + 1).cloned());
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Lumen TV")
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!(
                    "../android/res/mipmap-xxxhdpi/ic_launcher.png"
                ))
                .expect("bundled Lumen icon"),
            )
            .with_inner_size([960.0, 540.0])
            .with_resizable(false),
        persist_window: shot.is_none(),
        ..Default::default()
    };
    eframe::run_native(
        "Lumen TV",
        opts,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, shot)))),
    )
}

/// Google TV / Android TV entry point (NativeActivity, see android/AndroidManifest.xml).
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("LumenTV"),
    );
    std::panic::set_hook(Box::new(|p| log::error!("panic: {p}")));
    platform::init_android(&app);
    let opts = eframe::NativeOptions {
        android_app: Some(app),
        persist_window: false,
        ..Default::default()
    };
    if let Err(e) = eframe::run_native(
        "Lumen TV",
        opts,
        Box::new(|cc| Ok(Box::new(app::App::new(cc, None)))),
    ) {
        log::error!("eframe stopped: {e}");
    }
}
