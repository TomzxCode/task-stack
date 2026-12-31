//! Tray icon, global hotkey listener, app coordinator, and eframe bootstrap.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use eframe::egui;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

use crate::agentic::AgenticClient;
use crate::backend::{AgenticBackend, LocalBackend, StackBackend};
use crate::hotkey::{self, HotkeySpec};
use crate::macos_permissions;
use crate::settings;
use crate::tray::TrayApp;
use crate::window::StackWindow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Show,
    Toggle,
    Quit,
    Help,
    StackChanged,
    RemoteStackChanged,
}

#[cfg(target_os = "windows")]
mod win_wake {
    use std::ffi::c_void;

    const WM_PAINT: u32 = 0x000F;
    const SW_SHOW: i32 = 5;

    #[link(name = "user32")]
    extern "system" {
        fn PostMessageW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> i32;
        fn ShowWindowAsync(hwnd: *mut c_void, ncmdshow: i32) -> i32;
    }

    pub fn wake(hwnd: isize, show: bool) {
        let hwnd = hwnd as *mut c_void;
        unsafe {
            if show {
                ShowWindowAsync(hwnd, SW_SHOW);
            }
            // A hidden Windows window does not receive paint messages from
            // RequestRepaint, so post one directly to wake eframe's update loop.
            PostMessageW(hwnd, WM_PAINT, 0, 0);
        }
    }
}

/// Thread-safe bridge from background tray/hotkey threads to the UI thread.
#[derive(Clone)]
pub struct AppCoordinator {
    tx: Sender<Request>,
    wake_ctx: Arc<Mutex<Option<egui::Context>>>,
    #[cfg(target_os = "windows")]
    hwnd: Arc<std::sync::atomic::AtomicIsize>,
}

impl AppCoordinator {
    pub fn new() -> (Self, Receiver<Request>) {
        let (tx, rx) = mpsc::channel();
        (
            AppCoordinator {
                tx,
                wake_ctx: Arc::new(Mutex::new(None)),
                #[cfg(target_os = "windows")]
                hwnd: Arc::new(std::sync::atomic::AtomicIsize::new(0)),
            },
            rx,
        )
    }

    pub fn sender(&self) -> Sender<Request> {
        self.tx.clone()
    }

    pub fn set_egui_context(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.wake_ctx.lock() {
            *guard = Some(ctx);
        }
    }

    #[cfg(target_os = "windows")]
    pub fn set_hwnd(&self, hwnd: isize) {
        self.hwnd.store(hwnd, Ordering::SeqCst);
    }

    pub fn wake_ui(&self) {
        self.wake(false);
    }

    fn wake(&self, show_window: bool) {
        if let Ok(guard) = self.wake_ctx.lock() {
            if let Some(ctx) = guard.as_ref() {
                ctx.request_repaint();
            }
        }
        #[cfg(target_os = "windows")]
        {
            let hwnd = self.hwnd.load(Ordering::SeqCst);
            if hwnd != 0 {
                win_wake::wake(hwnd, show_window);
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = show_window;
        }
    }

    pub fn send(&self, request: Request) {
        let _ = self.tx.send(request);
        self.wake(matches!(
            request,
            Request::Show | Request::Toggle | Request::Help
        ));
    }

    pub fn request_show(&self) {
        self.send(Request::Show);
    }

    pub fn request_toggle(&self) {
        self.send(Request::Toggle);
    }

    pub fn request_quit(&self) {
        self.send(Request::Quit);
    }

    pub fn request_help(&self) {
        self.send(Request::Help);
    }

    pub fn notify_stack_changed(&self) {
        self.send(Request::StackChanged);
    }

    pub fn notify_remote_stack_changed(&self) {
        self.send(Request::RemoteStackChanged);
    }
}

pub struct HotkeyListener {
    manager: GlobalHotKeyManager,
    hotkeys: Vec<HotKey>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl HotkeyListener {
    pub fn start(spec: &HotkeySpec, coordinator: AppCoordinator) -> Option<Self> {
        let candidates = spec.to_global_hotkeys();
        if candidates.is_empty() {
            eprintln!("task-stack: hotkey {} is not supported on this platform", spec.pretty);
            return None;
        }
        let manager = match GlobalHotKeyManager::new() {
            Ok(manager) => manager,
            Err(err) => {
                eprintln!("task-stack: failed to create global hotkey manager: {err}");
                return None;
            }
        };

        let mut registered = Vec::new();
        for hotkey in candidates {
            match manager.register(hotkey) {
                Ok(()) => registered.push(hotkey),
                Err(err) => {
                    if registered.is_empty() {
                        eprintln!("task-stack: failed to register hotkey {}: {err}", spec.pretty);
                        return None;
                    }
                    // Secondary alias (e.g. numpad variant) may conflict with
                    // another binding; keep the primary registration working.
                }
            }
        }

        let debug = std::env::var_os("TASK_STACK_DEBUG_HOTKEY").is_some()
            || std::env::var_os("AGENTIC_STACK_DEBUG_HOTKEY").is_some();
        if debug {
            eprintln!(
                "[task-stack] hotkey listener registered for {}",
                spec.pretty
            );
        }

        let ids: Vec<u32> = registered.iter().map(HotKey::id).collect();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let thread = thread::spawn(move || {
            let receiver = GlobalHotKeyEvent::receiver();
            while !thread_stop.load(Ordering::SeqCst) {
                match receiver.recv_timeout(Duration::from_millis(100)) {
                    Ok(event) => {
                        if ids.contains(&event.id()) && event.state() == HotKeyState::Pressed {
                            if debug {
                                eprintln!("[task-stack] hotkey fired");
                            }
                            coordinator.request_toggle();
                        }
                    }
                    Err(_) => {}
                }
            }
        });

        Some(HotkeyListener {
            manager,
            hotkeys: registered,
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for HotkeyListener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for hotkey in &self.hotkeys {
            let _ = self.manager.unregister(*hotkey);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub struct TaskStackApp {
    window: StackWindow,
    rx: Receiver<Request>,
    tray: Option<TrayApp>,
    hotkey_label: String,
    hotkey: Option<HotkeyListener>,
    coordinator: AppCoordinator,
    backend: Arc<dyn StackBackend>,
}

impl TaskStackApp {
    fn drain_requests(&mut self, ctx: &egui::Context) {
        let mut requests = Vec::new();
        while let Ok(request) = self.rx.try_recv() {
            requests.push(request);
        }
        for request in requests {
            match request {
                Request::Show | Request::Toggle => {
                    // Python's coordinator refreshes and shows on both show and
                    // toggle, raising an already-visible window to the front.
                    self.window.show(ctx);
                }
                Request::Help => self.window.show_help_dialog(ctx),
                Request::Quit => self.window.request_quit(ctx),
                Request::StackChanged => {
                    let tasks = self.backend.cached();
                    if let Some(tray) = self.tray.as_mut() {
                        tray.update(&tasks);
                    }
                }
                Request::RemoteStackChanged => {
                    let tasks = self.backend.cached();
                    if let Some(tray) = self.tray.as_mut() {
                        tray.update(&tasks);
                    }
                    self.window.apply_external_tasks(tasks);
                }
            }
        }
    }
}

impl eframe::App for TaskStackApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_requests(ctx);
        if let Some(tray) = self.tray.as_mut() {
            tray.poll(&self.coordinator);
        }

        if ctx.input(|i| i.viewport().close_requested()) && !self.window.is_quitting() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.window.hide(ctx);
        }

        self.window.ui(ctx);
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

impl Drop for TaskStackApp {
    fn drop(&mut self) {
        if let Some(tray) = self.tray.as_mut() {
            tray.stop();
        }
        self.hotkey.take();
    }
}

fn native_options(settings: &settings::Settings) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Task Stack")
        .with_app_id("task-stack")
        .with_visible(false)
        .with_min_inner_size([320.0, 160.0]);

    if let Some(geom) = settings.window {
        viewport = viewport
            .with_inner_size([geom.width as f32, geom.height as f32])
            .with_position([geom.x as f32, geom.y as f32]);
    } else {
        viewport = viewport.with_inner_size([480.0, 360.0]);
    }

    eframe::NativeOptions {
        viewport,
        ..Default::default()
    }
}

#[derive(Default)]
struct BackendArgs {
    name: Option<String>,
    api_url: Option<String>,
}

fn parse_backend_args() -> BackendArgs {
    let mut parsed = BackendArgs::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--agentic" {
            parsed.name = Some("agentic".to_string());
        } else if let Some(value) = arg.strip_prefix("--backend=") {
            parsed.name = Some(value.to_string());
        } else if arg == "--backend" {
            parsed.name = args.next();
        } else if let Some(value) = arg.strip_prefix("--api-url=") {
            parsed.api_url = Some(value.to_string());
        } else if arg == "--api-url" {
            parsed.api_url = args.next();
        }
    }
    parsed
}

fn select_backend(
    args: &BackendArgs,
    settings: &settings::Settings,
) -> Arc<dyn StackBackend> {
    let name = args
        .name
        .clone()
        .or_else(|| std::env::var("TASK_STACK_BACKEND").ok())
        .unwrap_or_else(|| settings.backend.clone());
    match name.to_ascii_lowercase().as_str() {
        "agentic" | "agentic-backend" => {
            let url = args
                .api_url
                .clone()
                .or_else(|| std::env::var("AGENTIC_API_URL").ok())
                .filter(|value| !value.trim().is_empty())
                .unwrap_or_else(|| settings.agentic_api_url.clone())
                .trim_end_matches('/')
                .to_string();
            match AgenticClient::new(url.clone()) {
                Ok(client) => {
                    eprintln!("task-stack: using Agentic backend at {url}");
                    Arc::new(AgenticBackend::new(client))
                }
                Err(err) => {
                    eprintln!(
                        "task-stack: failed to create Agentic client for {url} ({err}); using local backend"
                    );
                    Arc::new(LocalBackend::new())
                }
            }
        }
        "local" | "" => Arc::new(LocalBackend::new()),
        other => {
            eprintln!("task-stack: unknown backend {other:?}; using local backend");
            Arc::new(LocalBackend::new())
        }
    }
}

pub fn run() -> eframe::Result<()> {
    let args = parse_backend_args();
    let settings = settings::load();
    let backend = select_backend(&args, &settings);
    let configured_hotkey = std::env::var("AGENTIC_STACK_HOTKEY")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| settings.hotkey.clone());
    let hotkey_spec = match hotkey::parse(&configured_hotkey) {
        Ok(spec) => spec,
        Err(err) => {
            eprintln!(
                "task-stack: invalid hotkey {:?} ({}); falling back to {:?}.",
                configured_hotkey,
                err,
                settings::DEFAULT_HOTKEY
            );
            hotkey::parse(settings::DEFAULT_HOTKEY).expect("default hotkey parses")
        }
    };
    let hotkey_label = hotkey_spec.pretty.clone();

    #[cfg(target_os = "macos")]
    {
        macos_permissions::ensure_hotkey_permissions();
        for warning in macos_permissions::diagnose_hotkey_environment() {
            eprintln!("task-stack: {warning}");
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = macos_permissions::diagnose_hotkey_environment();
    }

    let (coordinator, rx) = AppCoordinator::new();
    let window = StackWindow::new(
        settings.clone(),
        coordinator.clone(),
        Arc::clone(&backend),
    );
    let options = native_options(&settings);
    let hotkey_spec_for_app = hotkey_spec;

    let mut app = TaskStackApp {
        window,
        rx,
        tray: None,
        hotkey_label,
        hotkey: None,
        coordinator,
        backend,
    };

    eframe::run_native(
        "Task Stack",
        options,
        Box::new(move |cc| {
            app.window.init(cc);
            // Create the tray and global hotkey manager now that the platform
            // event loop is running; macOS and Windows require it on this thread.
            app.tray = TrayApp::start(
                &app.coordinator,
                &app.hotkey_label,
                Arc::clone(&app.backend),
            );
            app.hotkey = HotkeyListener::start(&hotkey_spec_for_app, app.coordinator.clone());
            let stream_coordinator = app.coordinator.clone();
            app.backend.start_stream(Arc::new(move || {
                stream_coordinator.notify_remote_stack_changed();
            }));
            app.coordinator.wake_ui();
            Ok(Box::new(app))
        }),
    )
}
