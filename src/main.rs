//! Alquife - A terminal-based Subsonic music client
//!
//! Features:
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
mod mpris;
mod subsonic;
mod ui;
mod updater;

use clap::Parser;
use std::fs::{self, File};
use std::path::PathBuf;
use tracing::{info, warn};
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

use crate::app::App;
use crate::config::paths::config_dir;
use crate::config::Config;

/// Alquife - Terminal Subsonic Music Client
#[derive(Parser, Debug)]
#[command(name = "alquife")]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Path to config file
    #[arg(short, long, value_name = "FILE")]
    config: Option<PathBuf>,

    /// Enable verbose/debug logging
    #[arg(short, long)]
    verbose: bool,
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

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();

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

    if let Err(e) = app.run().await {
        tracing::error!("Application error: {}", e);
        return Err(e.into());
    }

    info!("Alquife exiting...");
    Ok(())
}
