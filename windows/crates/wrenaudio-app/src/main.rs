#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod tray;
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
    use std::{
        net::{IpAddr, Ipv4Addr},
        sync::Arc,
    };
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

    let start_in_tray = std::env::args_os().skip(1).any(|arg| arg == "--minimized");
    // Create the event before the mutex so a second launch can signal even during startup.
    let activation = ConsoleActivation::new(windows::core::w!("Local\\WrenAudioShowConsole"))?;
    let Some(_instance) = InstanceMutex::acquire()? else {
        if !start_in_tray {
            activation.request()?;
        }
        return Ok(());
    };
    init_logging();
    tracing::info!("WrenAudio starting");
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
            IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            config.clone(),
            key,
            Arc::new(WasapiBackend),
            store,
        ))
    })();
    let (engine, initial) = match server {
        Ok(server) => {
            let initial = server.state().borrow().clone();
            (Some(server), initial)
        }
        Err(error) => {
            tracing::error!(%error, "background engine is offline");
            (
                None,
                RuntimeSnapshot::offline(config, Some(error.to_string())),
            )
        }
    };
    let minimized = start_in_tray || initial.config.start_minimized;
    let snapshots = engine.as_ref().map(WrenServer::state);
    let commands = engine.as_ref().map(WrenServer::commands);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("WrenAudio")
            .with_icon(tray::app_icon())
            .with_inner_size([560.0, 620.0])
            .with_min_inner_size([480.0, 580.0])
            .with_visible(!minimized),
        ..Default::default()
    };
    let result = eframe::run_native(
        "WrenAudio",
        options,
        Box::new(move |cc| {
            let window = ConsoleWindow::new(cc)?;
            let activation = activation.listen(window)?;
            Ok(Box::new(ui::WrenUiApp::new(
                &cc.egui_ctx,
                snapshots,
                commands,
                initial,
                minimized,
                activation,
                window,
            )))
        }),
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
            Win32::{
                Foundation::{GetLastError, ERROR_ALREADY_EXISTS},
                System::Threading::CreateMutexW,
            },
        };
        let handle = unsafe { CreateMutexW(None, false, w!("Local\\WrenAudioSingleInstance"))? };
        let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let instance = Self(handle);
        if already_exists {
            Ok(None)
        } else {
            Ok(Some(instance))
        }
    }
}

#[cfg(windows)]
impl Drop for InstanceMutex {
    fn drop(&mut self) {
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(windows)]
#[derive(Clone, Copy)]
struct ConsoleWindow(std::num::NonZeroIsize);

#[cfg(windows)]
impl ConsoleWindow {
    fn new(cc: &eframe::CreationContext<'_>) -> Result<Self, raw_window_handle::HandleError> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        let RawWindowHandle::Win32(handle) = cc.window_handle()?.as_raw() else {
            return Err(raw_window_handle::HandleError::NotSupported);
        };
        Ok(Self(handle.hwnd))
    }

    fn wake(self, show: bool) {
        use windows::Win32::{
            Foundation::{HWND, LPARAM, WPARAM},
            UI::WindowsAndMessaging::{
                IsWindowVisible, PostMessageW, ShowWindowAsync, SW_SHOW, WM_PAINT,
            },
        };

        let hwnd = HWND(self.0.get() as *mut _);
        unsafe {
            if show && !IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_SHOW);
            }
            // Wake winit without waiting for the renderer to schedule a frame for a hidden window.
            if let Err(error) = PostMessageW(hwnd, WM_PAINT, WPARAM(0), LPARAM(0)) {
                tracing::debug!(%error, "could not wake the Windows console");
            }
        }
    }
}

#[cfg(windows)]
struct ConsoleActivation(std::os::windows::io::OwnedHandle);

#[cfg(windows)]
impl ConsoleActivation {
    fn new(name: windows::core::PCWSTR) -> windows::core::Result<Self> {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows::Win32::System::Threading::CreateEventW;

        let event = unsafe { CreateEventW(None, false, false, name)? };
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(event.0) }))
    }

    fn handle(&self) -> windows::Win32::Foundation::HANDLE {
        use std::os::windows::io::AsRawHandle;

        windows::Win32::Foundation::HANDLE(self.0.as_raw_handle())
    }

    fn request(&self) -> windows::core::Result<()> {
        use windows::Win32::System::Threading::SetEvent;

        unsafe { SetEvent(self.handle()) }
    }

    fn listen(
        self,
        window: ConsoleWindow,
    ) -> Result<ConsoleActivationListener, Box<dyn std::error::Error + Send + Sync>> {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };
        use windows::Win32::{
            Foundation::{WAIT_EVENT, WAIT_OBJECT_0},
            System::Threading::{WaitForMultipleObjects, INFINITE},
        };

        let stop = Arc::new(Self::new(windows::core::PCWSTR::null())?);
        let pending = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker_pending = Arc::clone(&pending);
        let worker = std::thread::Builder::new()
            .name("wrenaudio-activation".into())
            .spawn(move || {
                let handles = [worker_stop.handle(), self.handle()];
                let activate = WAIT_EVENT(WAIT_OBJECT_0.0 + 1);
                while unsafe { WaitForMultipleObjects(&handles, false, INFINITE) } == activate {
                    worker_pending.store(true, Ordering::Release);
                    window.wake(true);
                }
            })?;
        Ok(ConsoleActivationListener {
            stop,
            pending,
            worker: Some(worker),
        })
    }
}

#[cfg(windows)]
struct ConsoleActivationListener {
    stop: std::sync::Arc<ConsoleActivation>,
    pending: std::sync::Arc<std::sync::atomic::AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

#[cfg(windows)]
impl ConsoleActivationListener {
    fn take_request(&self) -> bool {
        self.pending
            .swap(false, std::sync::atomic::Ordering::AcqRel)
    }
}

#[cfg(windows)]
impl Drop for ConsoleActivationListener {
    fn drop(&mut self) {
        let _ = self.stop.request();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::ConsoleActivation;
    use windows::core::PCWSTR;

    #[test]
    fn another_launch_requests_one_console_open() {
        use windows::Win32::{
            Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
            System::Threading::WaitForSingleObject,
        };

        let name: Vec<u16> = format!("Local\\WrenAudioShowConsoleTest{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let name = PCWSTR::from_raw(name.as_ptr());
        let running = ConsoleActivation::new(name).unwrap();
        let duplicate = ConsoleActivation::new(name).unwrap();

        assert_eq!(
            unsafe { WaitForSingleObject(running.handle(), 0) },
            WAIT_TIMEOUT
        );
        duplicate.request().unwrap();
        drop(duplicate);
        assert_eq!(
            unsafe { WaitForSingleObject(running.handle(), 0) },
            WAIT_OBJECT_0
        );
        assert_eq!(
            unsafe { WaitForSingleObject(running.handle(), 0) },
            WAIT_TIMEOUT
        );
    }
}
