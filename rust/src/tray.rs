//! System tray icon and menu.
//!
//! Linux uses the StatusNotifierItem protocol through `ksni` (pure Rust over
//! D-Bus). macOS and Windows use the native `tray-icon` crate.

use std::sync::Arc;

use crate::app::AppCoordinator;
use crate::backend::StackBackend;
use crate::icon::make_icon;
use crate::settings;
use crate::stack::Task;

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use crate::icon::IconImage;
    use ksni::blocking::{Handle, TrayMethods};
    use ksni::menu::{MenuItem, StandardItem};
    use ksni::{Icon as KsniIcon, ToolTip, Tray};

    pub struct LinuxTray {
        count: usize,
        current: Option<String>,
        hotkey_label: String,
        icon: IconImage,
        sender: std::sync::mpsc::Sender<crate::app::Request>,
        backend: Arc<dyn StackBackend>,
    }

    fn to_argb(icon: &IconImage) -> Vec<u8> {
        let mut out = Vec::with_capacity(icon.rgba.len());
        for px in icon.rgba.chunks_exact(4) {
            out.push(px[3]); // A
            out.push(px[0]); // R
            out.push(px[1]); // G
            out.push(px[2]); // B
        }
        out
    }

    impl LinuxTray {
        fn new(
            hotkey_label: String,
            sender: std::sync::mpsc::Sender<crate::app::Request>,
            tasks: &[Task],
            backend: Arc<dyn StackBackend>,
        ) -> Self {
            let mut tray = LinuxTray {
                count: 0,
                current: None,
                hotkey_label,
                icon: make_icon(0, None),
                sender,
                backend,
            };
            tray.set_tasks(tasks);
            tray
        }

        fn set_tasks(&mut self, tasks: &[Task]) {
            let thresholds = settings::load().resolved_icon_thresholds();
            self.count = tasks.len();
            self.current = tasks.first().map(|t| t.text.clone());
            self.icon = make_icon(self.count, Some(&thresholds));
        }

        fn current_label(&self) -> String {
            self.current
                .clone()
                .unwrap_or_else(|| "No tasks".to_string())
        }

        fn open_label(&self) -> String {
            if self.hotkey_label.is_empty() {
                "Open Stack".to_string()
            } else {
                format!("Open Stack ({})", self.hotkey_label)
            }
        }
    }

    impl Tray for LinuxTray {
        const MENU_ON_ACTIVATE: bool = false;

        fn id(&self) -> String {
            "task-stack".to_string()
        }

        fn title(&self) -> String {
            "Task Stack".to_string()
        }

        fn icon_pixmap(&self) -> Vec<KsniIcon> {
            vec![KsniIcon {
                width: self.icon.width as i32,
                height: self.icon.height as i32,
                data: to_argb(&self.icon),
            }]
        }

        fn tool_tip(&self) -> ToolTip {
            let label = self.current_label();
            ToolTip {
                title: label.clone(),
                description: label,
                ..Default::default()
            }
        }

        fn activate(&mut self, _x: i32, _y: i32, _xdg_token: Option<String>) {
            let _ = self.sender.send(crate::app::Request::Show);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let sender = self.sender.clone();
            vec![
                StandardItem {
                    label: self.current_label(),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: self.open_label(),
                    activate: Box::new(move |_this: &mut Self, _| {
                        let _ = sender.send(crate::app::Request::Show);
                    }),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: "Mark Done (pop)".to_string(),
                    enabled: self.count > 0,
                    activate: Box::new(|this: &mut Self, _| {
                        let tasks = this.backend.pop();
                        this.set_tasks(&tasks);
                    }),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: "Keyboard Shortcuts".to_string(),
                    activate: Box::new(move |this: &mut Self, _| {
                        let _ = this.sender.send(crate::app::Request::Help);
                    }),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: "Quit".to_string(),
                    activate: Box::new(|this: &mut Self, _| {
                        let _ = this.sender.send(crate::app::Request::Quit);
                    }),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }

    pub struct TrayApp {
        handle: Handle<LinuxTray>,
    }

    impl TrayApp {
        pub fn start(
            coordinator: &AppCoordinator,
            hotkey_label: &str,
            backend: Arc<dyn StackBackend>,
        ) -> Option<Self> {
            let tasks = backend.cached();
            let tray = LinuxTray::new(
                hotkey_label.to_string(),
                coordinator.sender(),
                &tasks,
                backend,
            );
            match tray.spawn() {
                Ok(handle) => Some(TrayApp { handle }),
                Err(err) => {
                    eprintln!("task-stack: failed to start system tray: {err}");
                    None
                }
            }
        }

        pub fn update(&mut self, tasks: &[Task]) {
            let _ = self.handle.update(|tray| tray.set_tasks(tasks));
        }

        pub fn poll(&mut self, _coordinator: &AppCoordinator) {}

        pub fn stop(&mut self) {
            if !self.handle.is_stopped() {
                let waiter = self.handle.shutdown();
                waiter.wait();
            }
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod platform {
    use super::*;
    use tray_icon::menu::accelerator::Accelerator;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    pub struct TrayApp {
        tray: TrayIcon,
        hotkey_label: String,
        current: Option<String>,
        count: usize,
    }

    fn build_menu(
        current: Option<&str>,
        has_tasks: bool,
        hotkey_label: &str,
    ) -> (Menu, MenuItem) {
        let current_label = current.unwrap_or("No tasks");
        let open_label = if hotkey_label.is_empty() {
            "Open Stack".to_string()
        } else {
            format!("Open Stack ({hotkey_label})")
        };
        let current_item =
            MenuItem::with_id("current", current_label, false, None::<Accelerator>);
        let open_item = MenuItem::with_id("open", &open_label, true, None::<Accelerator>);
        let pop_item =
            MenuItem::with_id("pop", "Mark Done (pop)", has_tasks, None::<Accelerator>);
        let help_item =
            MenuItem::with_id("help", "Keyboard Shortcuts", true, None::<Accelerator>);
        let quit_item = MenuItem::with_id("quit", "Quit", true, None::<Accelerator>);
        let sep1 = PredefinedMenuItem::separator();
        let sep2 = PredefinedMenuItem::separator();
        let menu = Menu::with_items(&[
            &current_item,
            &sep1,
            &open_item,
            &pop_item,
            &sep2,
            &help_item,
            &quit_item,
        ])
        .unwrap_or_else(|_| Menu::new());
        (menu, current_item)
    }

    fn icon_resource(tasks: &[Task]) -> Option<Icon> {
        let thresholds = settings::load().resolved_icon_thresholds();
        let image = make_icon(tasks.len(), Some(&thresholds));
        Icon::from_rgba(image.rgba, image.width, image.height).ok()
    }

    impl TrayApp {
        pub fn start(
            coordinator: &AppCoordinator,
            hotkey_label: &str,
            backend: Arc<dyn StackBackend>,
        ) -> Option<Self> {
            let menu_coordinator = coordinator.clone();
            let menu_backend = Arc::clone(&backend);
            MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
                match event.id().0.as_str() {
                    "open" => menu_coordinator.request_show(),
                    "pop" => {
                        let _ = menu_backend.pop();
                        menu_coordinator.notify_stack_changed();
                    }
                    "help" => menu_coordinator.request_help(),
                    "quit" => menu_coordinator.request_quit(),
                    _ => {}
                }
            }));
            let icon_coordinator = coordinator.clone();
            TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    icon_coordinator.request_show();
                }
            }));

            let tasks = backend.cached();
            let current = tasks.first().map(|t| t.text.clone());
            let (menu, _) = build_menu(current.as_deref(), !tasks.is_empty(), hotkey_label);
            let mut builder = TrayIconBuilder::new()
                .with_id("task-stack")
                .with_menu(Box::new(menu))
                .with_tooltip(current.clone().unwrap_or_else(|| "No tasks".to_string()))
                .with_menu_on_left_click(false);
            if let Some(icon) = icon_resource(&tasks) {
                builder = builder.with_icon(icon);
            }
            match builder.build() {
                Ok(tray) => Some(TrayApp {
                    tray,
                    hotkey_label: hotkey_label.to_string(),
                    current,
                    count: tasks.len(),
                }),
                Err(err) => {
                    eprintln!("task-stack: failed to start system tray: {err}");
                    None
                }
            }
        }

        pub fn update(&mut self, tasks: &[Task]) {
            self.count = tasks.len();
            self.current = tasks.first().map(|t| t.text.clone());
            let (menu, _) =
                build_menu(self.current.as_deref(), self.count > 0, &self.hotkey_label);
            self.tray.set_menu(Some(Box::new(menu)));
            let tooltip = self
                .current
                .clone()
                .unwrap_or_else(|| "No tasks".to_string());
            let _ = self.tray.set_tooltip(Some(tooltip));
            if let Some(icon) = icon_resource(tasks) {
                let _ = self.tray.set_icon(Some(icon));
            }
        }

        pub fn poll(&mut self, _coordinator: &AppCoordinator) {}

        pub fn stop(&mut self) {
            let _ = self.tray.set_visible(false);
        }
    }
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "windows"
)))]
mod platform {
    use super::*;

    pub struct TrayApp;

    impl TrayApp {
        pub fn start(
            _coordinator: &AppCoordinator,
            _hotkey_label: &str,
            _backend: Arc<dyn StackBackend>,
        ) -> Option<Self> {
            None
        }
        pub fn update(&mut self, _tasks: &[Task]) {}
        pub fn poll(&mut self, _coordinator: &AppCoordinator) {}
        pub fn stop(&mut self) {}
    }
}

pub use platform::TrayApp;
