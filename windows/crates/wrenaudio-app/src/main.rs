#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
#[allow(dead_code, reason = "The standalone navigation is not mounted by the console yet")]
mod glass_nav;
#[cfg(windows)]
mod ui;

#[cfg(windows)]
fn main() {
    if let Err(error) = run() {
        tracing::error!(%error, "WrenAudio could not start");
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("WrenAudio requires Windows.");
}

#[cfg(windows)]
fn run() -> Result<(), Box<dyn std::error::Error>> {
    use std::{net::{IpAddr, Ipv4Addr}, sync::Arc};
    use wrenaudio_audio::WasapiBackend;
    use wrenaudio_net::{AppConfig, ConfigStore, RuntimeSnapshot, WrenServer};

    fn init_logging() {
        let file = std::env::var_os("APPDATA").and_then(|appdata| {
            let dir = std::path::PathBuf::from(appdata).join("WrenAudio");
            std::fs::create_dir_all(&dir).ok()?;
            std::fs::File::create(dir.join("wrenaudio.log")).ok()
        });
        if let Some(file) = file {
            let _ = tracing_subscriber::fmt()
                .with_max_level(tracing::Level::INFO)
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(file))
                .try_init();
        } else {
            let _ = tracing_subscriber::fmt().try_init();
        }
    }

    let Some(_instance) = InstanceMutex::acquire()? else {
        return Ok(());
    };
    init_logging();
    tracing::info!("WrenAudio starting");
    let minimized = std::env::args_os().skip(1).any(|arg| arg == "--minimized");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .thread_name("wrenaudio-engine")
        .enable_all()
        .build()?;
    let mut config = AppConfig::default();
    let server = (|| -> Result<WrenServer, wrenaudio_net::NetError> {
        let store = ConfigStore::roaming()?;
        config = store.load_config()?;
        let key = store.load_identity()?;
        runtime.block_on(WrenServer::bind_persisted(
            IpAddr::V4(Ipv4Addr::UNSPECIFIED), config.clone(), key, Arc::new(WasapiBackend), store,
        ))
    })();
    let (engine, initial) = match server {
        Ok(server) => {
            let initial = server.state().borrow().clone();
            (Some(server), initial)
        }
        Err(error) => {
            tracing::error!(%error, "background engine is offline");
            (None, RuntimeSnapshot::offline(config, Some(error.to_string())))
        }
    };
    let minimized = minimized || initial.config.start_minimized;
    let snapshots = engine.as_ref().map(WrenServer::state);
    let commands = engine.as_ref().map(WrenServer::commands);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("WrenAudio")
            .with_icon(tray::app_icon())
            .with_inner_size([520.0, 700.0])
            .with_min_inner_size([480.0, 580.0])
            .with_visible(!minimized),
        ..Default::default()
    };
    let result = eframe::run_native(
        "WrenAudio", options,
        Box::new(move |cc| Ok(Box::new(ui::WrenUiApp::new(
            &cc.egui_ctx, snapshots, commands, initial, minimized,
        )))),
    );
    if let Some(server) = engine {
        runtime.block_on(server.shutdown());
    }
    result?;
    Ok(())
}

#[cfg(windows)]
struct InstanceMutex(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl InstanceMutex {
    fn acquire() -> windows::core::Result<Option<Self>> {
        use windows::{
            core::w,
            Win32::{Foundation::{GetLastError, ERROR_ALREADY_EXISTS}, System::Threading::CreateMutexW},
        };
        let handle = unsafe { CreateMutexW(None, false, w!("Local\\WrenAudioSingleInstance"))? };
        let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let instance = Self(handle);
        if already_exists { Ok(None) } else { Ok(Some(instance)) }
    }
}

#[cfg(windows)]
impl Drop for InstanceMutex {
    fn drop(&mut self) {
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}
