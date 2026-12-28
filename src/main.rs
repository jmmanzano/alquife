//! Alquife - A Subsonic music client for the terminal and the desktop
//!
//! Features:
//! - Terminal interface, and graphical window compatible with classic Winamp skins
//! - Audio playback via FFmpeg and PipeWire sample rate switching
//! - MPRIS2 desktop integration for media controls
//! - Browse artists, albums, and playlists
//! - Play queue with shuffle and reorder support
//! - Server configuration with connection testing

mod app;
mod audio;
mod cache;
mod config;
mod error;
#[cfg(feature = "gui")]
mod gui;
mod mpris;
mod subsonic;
mod ui;
mod updater;

use clap::Parser;
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use tracing::{info, warn};
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

use crate::app::App;
use crate::config::paths::config_dir;
use crate::config::Config;

/// Alquife - Subsonic music client for the terminal and the desktop
#[derive(Parser, Debug)]
#[command(name = "alquife")]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Path to config file
    #[arg(short, long, value_name = "FILE", global = true)]
    config: Option<PathBuf>,

    /// Enable verbose/debug logging
    #[arg(short, long, global = true)]
    verbose: bool,

    /// Print the licenses of Alquife and of the software it includes
    #[arg(long)]
    licenses: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Subcommand, Debug)]
enum Command {
    /// Open the graphical interface, compatible with classic Winamp skins
    #[cfg(feature = "gui")]
    Gui {
        /// Skin file (.wsz) to use this time
        #[arg(long, value_name = "FILE")]
        skin: Option<PathBuf>,
    },
}

/// Inside the program because it is also published as a single file
const LICENSES: &str = concat!(include_str!("../LICENSE"), "\n\n", include_str!("../THIRD-PARTY-LICENSES.txt"));

/// Only one copy may be open: they would overwrite each other's queue.
/// The lock ends with the process.
fn lock_session() -> Result<Option<File>, String> {
    let Some(path) = config::paths::lock_file() else { return Ok(None) };
    if let Some(folder) = path.parent() {
        let _ = fs::create_dir_all(folder);
    }
    // Without a lock file alquife still works
    let Ok(file) = File::create(&path) else { return Ok(None) };
    match file.try_lock() {
        Err(fs::TryLockError::WouldBlock) => Err("Alquife is already open. Close it before opening another one.".into()),
        _ => Ok(Some(file)),
    }
}

/// Initialize file-based logging
fn init_logging(verbose: bool) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    // Get log directory (same as config dir for consistency with Go version)
    let log_dir = config_dir().unwrap_or_else(|| std::env::temp_dir());

    // Create log directory if needed
    if let Err(e) = fs::create_dir_all(&log_dir) {
        eprintln!("Warning: Could not create log directory: {}", e);
        return None;
    }

    let log_file = log_dir.join("alquife.log");

    // Open log file (truncate on each run)
    let file = match File::create(&log_file) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("Warning: Could not create log file: {}", e);
            return None;
        }
    };

    let (non_blocking, guard) = tracing_appender::non_blocking(file);

    let filter = if verbose {
        EnvFilter::new("alquife=debug")
    } else {
        EnvFilter::new("alquife=info")
    };

    tracing_subscriber::registry()
        .with(filter)
        .with(
            fmt::layer()
                .with_writer(non_blocking)
                .with_ansi(false)
                .with_target(false),
        )
        .init();

    if verbose {
        eprintln!("Logging to: {}", log_file.display());
    }

    Some(guard)
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    if args.licenses {
        // Ignoring errors: the reader may close the pipe, as in "alquife --licenses | head"
        let _ = std::io::stdout().write_all(LICENSES.as_bytes());
        return Ok(());
    }
    // Before opening the log, which belongs to the copy that is running
    let _lock = lock_session().map_err(anyhow::Error::msg)?;

    // Initialize file-based logging (keep guard alive for duration of program)
    let _log_guard = init_logging(args.verbose);

    info!("Alquife starting...");

    // Load configuration
    let mut startup_error = None;
    let config = match args.config {
        Some(path) => {
            info!("Loading config from {}", path.display());
            Config::load_from_file(&path)?
        }
        None => {
            info!("Loading default config");
            let (config, message) = Config::load_default_or_backup();
            startup_error = message;
            config
        }
    };

    info!(
        "Server: {}",
        if config.base_url.is_empty() {
            "(not configured)"
        } else {
            &config.base_url
        }
    );

    // The window needs the main thread, so the runtime is not started by an attribute
    let runtime = tokio::runtime::Runtime::new()?;
    let _entered = runtime.enter();

    // Run the application
    let check_updates = config.auto_update_enabled;
    let mut app = App::new(config);
    app.set_startup_error(startup_error);

    // Check for updates in the background, without delaying the start
    if check_updates {
        let state = app.shared_state();
        tokio::spawn(async move {
            if let Err(e) = updater::check_for_update(env!("CARGO_PKG_VERSION"), state).await {
                warn!("Update check failed: {}", e);
            }
        });
    }

    let result = match args.command {
        #[cfg(feature = "gui")]
        Some(Command::Gui { skin }) => gui::run(app, &runtime, skin),
        None => {
            let result = runtime.block_on(app.run()).map_err(Into::into);
            drop(app);
            result
        }
    };
    // Background requests must not delay the exit
    drop(_entered);
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    if let Err(e) = result {
        tracing::error!("Application error: {}", e);
        return Err(e);
    }

    info!("Alquife exiting...");
    Ok(())
}
