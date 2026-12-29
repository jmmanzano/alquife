//! Icon in the system tray, where the window goes when it is minimized.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use tokio::sync::mpsc::WeakUnboundedSender;
use tracing::warn;

use crate::app::UserAction;

/// What the window has to do
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Show,
    /// Hide the window, or show it if it is hidden
    Toggle,
    /// There is no icon any more to bring the window back
    TrayLost,
    Quit,
}

/// Sends requests to the window from other threads
#[derive(Clone)]
pub struct Requests {
    pub sender: Sender<Request>,
    pub context: Arc<Mutex<Option<egui::Context>>>,
}

impl Requests {
    pub fn send(&self, request: Request) {
        let _ = self.sender.send(request);
        self.wake();
    }

    pub fn wake(&self) {
        let context = self.context.lock().ok().and_then(|context| context.clone());
        if let Some(context) = context { context.request_repaint(); }
    }
}

const TITLE: &str = "Alquife";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item { Toggle, Previous, PlayPause, Next, Quit }

/// The lines separate the groups
const MENU: [&[(Item, &str)]; 3] = [
    &[(Item::Toggle, "Show / Hide")],
    &[(Item::Previous, "Previous"), (Item::PlayPause, "Play / Pause"), (Item::Next, "Next")],
    &[(Item::Quit, "Quit")],
];

#[derive(Clone)]
struct Commands {
    requests: Requests,
    /// The engine ends when the window drops its sender, so this must not keep the channel open
    actions: WeakUnboundedSender<UserAction>,
    last_toggle: Arc<Mutex<Option<Instant>>>,
}

impl Commands {
    /// A double click must not undo what the first one did
    fn toggle(&self) {
        let Ok(mut last) = self.last_toggle.lock() else { return };
        if last.is_some_and(|last| last.elapsed() < Duration::from_millis(500)) { return; }
        *last = Some(Instant::now());
        self.requests.send(Request::Toggle);
    }

    fn run(&self, item: Item) {
        let action = match item {
            Item::Toggle => return self.toggle(),
            Item::Quit => return self.requests.send(Request::Quit),
            Item::Previous => UserAction::Previous,
            Item::PlayPause => UserAction::PlayPause,
            Item::Next => UserAction::Next,
        };
        if let Some(actions) = self.actions.upgrade() { let _ = actions.send(action); }
    }
}

/// The icon as RGBA and its side
fn icon() -> Option<(Vec<u8>, u32)> {
    const SIDE: u32 = 64;
    let icon = image::load_from_memory(include_bytes!("../../icons/alquife.png")).ok()?;
    Some((icon.resize_exact(SIDE, SIDE, image::imageops::FilterType::Lanczos3).into_rgba8().into_raw(), SIDE))
}

pub struct Tray {
    available: Arc<AtomicBool>,
    #[cfg(windows)]
    _icon: Option<tray_icon::TrayIcon>,
}

impl Tray {
    /// Whether the user can bring the window back from the tray
    pub fn is_available(&self) -> bool {
        self.available.load(Ordering::Relaxed)
    }
}

#[cfg(unix)]
mod linux {
    use super::*;

    struct Icon {
        commands: Commands,
        available: Arc<AtomicBool>,
        pixels: Vec<ksni::Icon>,
    }

    impl ksni::Tray for Icon {
        fn id(&self) -> String { "alquife".into() }
        fn title(&self) -> String { TITLE.into() }
        fn icon_pixmap(&self) -> Vec<ksni::Icon> { self.pixels.clone() }
        fn activate(&mut self, _x: i32, _y: i32) { self.commands.run(Item::Toggle); }

        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            let mut menu = Vec::new();
            for group in MENU {
                if !menu.is_empty() { menu.push(ksni::MenuItem::Separator); }
                menu.extend(group.iter().map(|&(item, label)| ksni::menu::StandardItem {
                    label: label.into(),
                    activate: Box::new(move |icon: &mut Self| icon.commands.run(item)),
                    ..Default::default()
                }.into()));
            }
            menu
        }

        fn watcher_online(&self) { self.available.store(true, Ordering::Relaxed); }

        fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
            self.available.store(false, Ordering::Relaxed);
            self.commands.requests.send(Request::TrayLost);
            true
        }
    }

    impl Tray {
        pub fn new(requests: Requests, actions: WeakUnboundedSender<UserAction>, runtime: &tokio::runtime::Handle) -> Self {
            use ksni::TrayMethods;
            let available = Arc::new(AtomicBool::new(false));
            let pixels = icon().map(|(mut data, side)| {
                for pixel in data.chunks_exact_mut(4) { pixel.rotate_right(1); }
                ksni::Icon { width: side as i32, height: side as i32, data }
            });
            let icon = Icon { commands: Commands { requests, actions, last_toggle: Arc::default() }, available: available.clone(), pixels: pixels.into_iter().collect() };
            let shown = available.clone();
            runtime.spawn(async move {
                match icon.spawn().await {
                    Ok(_handle) => {
                        shown.store(true, Ordering::Relaxed);
                        // The icon lasts as long as its handle
                        std::future::pending::<()>().await;
                    }
                    Err(e) => warn!("No icon in the system tray: {e}"),
                }
            });
            Self { available }
        }
    }
}

#[cfg(windows)]
impl Tray {
    /// It must be created in the thread of the window, once it is ready to receive messages
    pub fn new(requests: Requests, actions: WeakUnboundedSender<UserAction>, _runtime: &tokio::runtime::Handle) -> Self {
        let created = Self::create(Commands { requests, actions, last_toggle: Arc::default() });
        if let Err(e) = &created { warn!("No icon in the system tray: {e}"); }
        Self { available: Arc::new(AtomicBool::new(created.is_ok())), _icon: created.ok() }
    }

    fn create(commands: Commands) -> anyhow::Result<tray_icon::TrayIcon> {
        use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
        use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

        let menu = Menu::new();
        let mut ids = Vec::new();
        for group in MENU {
            if !ids.is_empty() { menu.append(&PredefinedMenuItem::separator())?; }
            for &(item, label) in group {
                let entry = MenuItem::new(label, true, None);
                menu.append(&entry)?;
                ids.push((entry.id().clone(), item));
            }
        }
        let (pixels, side) = icon().ok_or_else(|| anyhow::anyhow!("the icon is not valid"))?;
        let icon = TrayIconBuilder::new()
            .with_tooltip(TITLE)
            .with_icon(tray_icon::Icon::from_rgba(pixels, side, side)?)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;

        let clicked = commands.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                clicked.run(Item::Toggle);
            }
        }));
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if let Some((_, item)) = ids.iter().find(|(id, _)| *id == event.id) { commands.run(*item); }
        })));
        Ok(icon)
    }
}

/// File that another copy of alquife creates to ask this one for its window
fn show_file() -> Option<std::path::PathBuf> {
    crate::config::paths::config_dir().map(|folder| folder.join("alquife.show"))
}

/// Ask the copy that is already open to show its window. Returns whether it has answered,
/// which the terminal interface never does.
pub fn show_other_copy() -> bool {
    let Some(file) = show_file() else { return false };
    if std::fs::write(&file, "").is_err() { return false; }
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if !file.exists() { return true; }
    }
    let _ = std::fs::remove_file(&file);
    false
}

/// Attend to the copies of alquife that are opened after this one
pub async fn watch_other_copies(requests: Requests) {
    let Some(file) = show_file() else { return };
    let _ = std::fs::remove_file(&file);
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if file.exists() && std::fs::remove_file(&file).is_ok() { requests.send(Request::Show); }
    }
}
