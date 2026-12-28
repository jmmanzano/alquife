//! PipeWire sample rate control

use std::process::Command;
use tracing::{debug, error, info};

use crate::error::AudioError;

/// PipeWire sample rate controller
pub struct PipeWireController {
    /// Original sample rate before alquife started
    original_rate: Option<u32>,
    /// Current forced sample rate
    current_rate: Option<u32>,
    /// Whether the rate was changed and has to be restored
    changed: bool,
}

/// Rate to restore, kept on disk while the rate is forced. If the program dies
/// without restoring it, the next run finds it here.
fn marker_path() -> Option<std::path::PathBuf> {
    crate::config::paths::config_dir().map(|dir| dir.join(".pipewire_rate"))
}

fn read_marker() -> Option<u32> {
    std::fs::read_to_string(marker_path()?).ok()?.trim().parse().ok()
}

impl PipeWireController {
    /// Create a new PipeWire controller
    pub fn new() -> Self {
        let unrestored = read_marker();
        let original_rate = unrestored.or_else(|| Self::get_current_rate_internal().ok());
        debug!("Original PipeWire sample rate: {:?}", original_rate);

        Self {
            original_rate,
            current_rate: None,
            changed: unrestored.is_some(),
        }
    }

    /// Get current sample rate from PipeWire
    fn get_current_rate_internal() -> Result<u32, AudioError> {
        let output = Command::new("pw-metadata")
            .arg("-n")
            .arg("settings")
            .arg("0")
            .arg("clock.force-rate")
            .output()
            .map_err(|e| AudioError::PipeWire(format!("Failed to run pw-metadata: {}", e)))?;

        let stdout = String::from_utf8_lossy(&output.stdout);

        // Parse output like: "update: id:0 key:'clock.force-rate' value:'48000' type:''"
        for line in stdout.lines() {
            if line.contains("clock.force-rate") && line.contains("value:") {
                if let Some(start) = line.find("value:'") {
                    let rest = &line[start + 7..];
                    if let Some(end) = rest.find('\'') {
                        let rate_str = &rest[..end];
                        if let Ok(rate) = rate_str.parse::<u32>() {
                            return Ok(rate);
                        }
                    }
                }
            }
        }

        // No forced rate, return default
        Ok(0)
    }

    /// Get the current forced sample rate
    pub fn get_current_rate(&self) -> Option<u32> {
        self.current_rate
    }

    /// Set the sample rate
    pub fn set_rate(&mut self, rate: u32) -> Result<(), AudioError> {
        if self.current_rate == Some(rate) {
            debug!("Sample rate already set to {}", rate);
            return Ok(());
        }

        info!("Setting PipeWire sample rate to {} Hz", rate);
        if !self.changed {
            if let (Some(path), Some(original)) = (marker_path(), self.original_rate) {
                if let Err(e) = std::fs::write(&path, original.to_string()) {
                    debug!("Could not save the original sample rate: {}", e);
                }
            }
            self.changed = true;
        }

        let output = Command::new("pw-metadata")
            .arg("-n")
            .arg("settings")
            .arg("0")
            .arg("clock.force-rate")
            .arg(rate.to_string())
            .output()
            .map_err(|e| AudioError::PipeWire(format!("Failed to run pw-metadata: {}", e)))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(AudioError::PipeWire(format!(
                "pw-metadata failed: {}",
                stderr
            )));
        }

        self.current_rate = Some(rate);
        Ok(())
    }

    /// Restore original sample rate
    pub fn restore_original(&mut self) -> Result<(), AudioError> {
        if !self.changed {
            return Ok(());
        }
        if let Some(rate) = self.original_rate {
            if rate > 0 {
                info!("Restoring original sample rate: {} Hz", rate);
                self.set_rate(rate)?;
            } else {
                info!("Clearing forced sample rate");
                self.clear_forced_rate()?;
            }
        }
        self.changed = false;
        if let Some(path) = marker_path() {
            let _ = std::fs::remove_file(path);
        }
        Ok(())
    }

    /// Clear the forced sample rate (let PipeWire use default)
    pub fn clear_forced_rate(&mut self) -> Result<(), AudioError> {
        info!("Clearing PipeWire forced sample rate");

        let output = Command::new("pw-metadata")
            .arg("-n")
            .arg("settings")
            .arg("0")
            .arg("clock.force-rate")
            .arg("0")
            .output()
            .map_err(|e| AudioError::PipeWire(format!("Failed to run pw-metadata: {}", e)))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(AudioError::PipeWire(format!(
                "pw-metadata failed: {}",
                stderr
            )));
        }

        self.current_rate = None;
        Ok(())
    }

}

impl Default for PipeWireController {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for PipeWireController {
    fn drop(&mut self) {
        if let Err(e) = self.restore_original() {
            error!("Failed to restore sample rate: {}", e);
        }
    }
}

