//! Graphical interface, compatible with the skins of Winamp 2.

mod controls;
mod layout;
mod library;
mod own_skin;
mod player;
mod skin;
mod spectrum;
mod sprites;
mod store;
mod tray;
mod window;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use eframe::egui;
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::app::App;

pub use tray::show_other_copy;
use tray::Request;

/// Open the window and run the player until it is closed
pub fn run(app: App, runtime: &tokio::runtime::Runtime, skin: Option<PathBuf>) -> anyhow::Result<()> {
    let state = app.shared_state();
    let tap = app.sample_tap();
    let (actions, received) = mpsc::unbounded_channel();
    // The player outlives its window, which may be opened again with another size
    let handle = runtime.handle().clone();
    let player = Rc::new(RefCell::new(player::Player::new(state, actions, tap, skin, handle.clone())));
    let requests = player.borrow().requests();
    runtime.spawn(tray::watch_other_copies(requests.clone()));
    let engine = std::thread::Builder::new().name("engine".into()).spawn(move || {
        handle.block_on(app.run_engine(received, || requests.wake()));
        // The window may be waiting in the tray
        requests.send(Request::Quit);
    })?;

    let result = loop {
        let result = open_window(&player);
        if result.is_err() || !player.borrow_mut().wants_new_window() { break result; }
    };
    drop(player);

    // The window is gone and with it the channel: wait for the session to be saved
    // and the sample rate to be restored
    if engine.join().is_err() {
        warn!("The player ended with an error");
    }
    info!("Window closed");
    result.map_err(|e| anyhow::anyhow!("Could not open the window: {e}"))
}

fn open_window(player: &Rc<RefCell<player::Player>>) -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../icons/alquife.png")).unwrap_or_default();
    let size = player.borrow().initial_size();
    let position = player.borrow().position;
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Alquife")
            .with_app_id("alquife-gui")
            .with_icon(icon)
            .with_decorations(false)
            // winit gives the screen size with the scale rounded up, which is too small on Wayland
            .with_clamp_size_to_monitor_size(false)
            .with_inner_size(size)
            // COSMIC opens tall windows with less height unless this forbids it
            .with_min_inner_size(size),
        dithering: false,
        ..Default::default()
    };
    options.viewport.position = position;
    eframe::run_native("alquife", options, Box::new(|creation| {
        player.borrow_mut().attach(&creation.egui_ctx);
        Ok(Box::new(Window(player.clone())))
    }))
}

struct Window(Rc<RefCell<player::Player>>);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.0.borrow_mut().ui(ui);
    }
}
