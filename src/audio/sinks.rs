//! Audio sink enumeration and routing via PulseAudio/PipeWire (pactl) on Linux.
//! On Windows, enumerates via PowerShell (future).

#[cfg(target_os = "linux")]
use std::process::Command;
use tracing::debug;
#[cfg(target_os = "linux")]
use tracing::warn;

/// Represents a system audio output sink
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioSink {
    /// PulseAudio/PipeWire internal sink name (used for routing)
    pub name: String,
    /// Human-readable description shown to the user
    pub description: String,
    /// Whether this sink is a Bluetooth device
    pub is_bluetooth: bool,
    /// Current sink state (Running, Suspended, etc.)
    pub state: String,
}

impl AudioSink {
    fn is_bluetooth_name(name: &str) -> bool {
        let lower = name.to_lowercase();
        lower.starts_with("bluez_") || lower.contains("bluetooth")
    }
}

/// List all available audio output sinks from the system.
/// Uses `pactl list sinks` on Linux to get name + description.
pub fn list_sinks() -> Vec<AudioSink> {
    #[cfg(target_os = "linux")]
    {
        list_sinks_linux()
    }
    #[cfg(target_os = "windows")]
    {
        list_sinks_windows()
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        Vec::new()
    }
}

/// `pactl` with untranslated output: its labels are localized otherwise
#[cfg(target_os = "linux")]
fn pactl() -> Command {
    let mut command = Command::new("pactl");
    command.env("LC_ALL", "C.UTF-8").env_remove("LANGUAGE");
    command
}

#[cfg(target_os = "linux")]
fn pactl_output(args: &[&str]) -> Result<String, String> {
    let output = pactl().args(args).output().map_err(|e| format!("pactl not available: {}", e))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// Choose the sink for the streams this process opens from now on (None = system default).
/// Other applications are not affected.
#[cfg(target_os = "linux")]
pub fn set_stream_target(sink: Option<&str>) {
    // ALSA reaches the sound server through the PulseAudio or the PipeWire plugin
    for variable in ["PULSE_SINK", "PIPEWIRE_NODE"] {
        match sink {
            Some(sink) => std::env::set_var(variable, sink),
            None => std::env::remove_var(variable),
        }
    }
}

/// Check that this process's streams play on `sink`, moving them there if they do not.
#[cfg(target_os = "linux")]
pub fn route_own_streams(sink: &str) -> Result<(), String> {
    let program = std::env::current_exe().ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "alquife".to_string());

    // The stream shows up shortly after it is opened
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(200));
        let sinks = pactl_output(&["list", "short", "sinks"])?;
        let target = sinks.lines()
            .find_map(|line| {
                let mut fields = line.split('\t');
                let index = fields.next()?;
                (fields.next()? == sink).then(|| index.to_string())
            })
            .ok_or("the device is not connected")?;

        let inputs = pactl_output(&["list", "sink-inputs"])?;
        let own = parse_own_sink_inputs(&inputs, std::process::id(), &program);
        if own.is_empty() { continue; }
        for (index, current) in own {
            if current != target {
                pactl_output(&["move-sink-input", &index, sink])?;
                debug!("Moved sink-input {} to sink '{}'", index, sink);
            }
        }
        return Ok(());
    }
    Ok(())
}

/// (stream index, sink index) of the streams that belong to this process
#[cfg(target_os = "linux")]
fn parse_own_sink_inputs(text: &str, pid: u32, program: &str) -> Vec<(String, String)> {
    let mut own = Vec::new();
    for block in text.split("Sink Input #").skip(1) {
        let mut lines = block.lines().map(str::trim);
        let Some(index) = lines.next() else { continue };
        let mut sink = None;
        let mut process = None;
        let mut node = None;
        for line in lines {
            if let Some(value) = line.strip_prefix("Sink:") {
                sink = Some(value.trim());
            } else if line.starts_with("application.process.id =") {
                process = extract_quoted_value(line);
            } else if line.starts_with("node.name =") {
                node = extract_quoted_value(line);
            }
        }
        // PipeWire's ALSA plugin does not publish the process id, only the program name
        let is_own = match process {
            Some(process) => process.parse() == Ok(pid),
            None => node.and_then(|n| n.strip_prefix("alsa_playback.")) == Some(program),
        };
        if let (true, Some(sink)) = (is_own, sink) {
            own.push((index.to_string(), sink.to_string()));
        }
    }
    own
}

// ─── Linux implementation ────────────────────────────────────────────────────

#[cfg(target_os = "linux")]
fn list_sinks_linux() -> Vec<AudioSink> {
    let output = match pactl().args(["list", "sinks"]).output() {
        Ok(o) => o,
        Err(e) => {
            warn!("Failed to run pactl: {}", e);
            return Vec::new();
        }
    };

    let text = String::from_utf8_lossy(&output.stdout);
    parse_pactl_sinks(&text)
}

fn parse_pactl_sinks(text: &str) -> Vec<AudioSink> {
    let mut sinks = Vec::new();
    let mut name: Option<String> = None;
    let mut description: Option<String> = None;
    let mut state = String::new();

    for line in text.lines() {
        let trimmed = line.trim();

        // New sink block
        if trimmed.starts_with("Sink #") || trimmed.starts_with("Destino #") {
            // Flush previous
            if let (Some(n), Some(d)) = (name.take(), description.take()) {
                let is_bt = AudioSink::is_bluetooth_name(&n);
                sinks.push(AudioSink { name: n, description: d, is_bluetooth: is_bt, state: state.clone() });
            }
            state.clear();
            continue;
        }

        // State line (localized: "Estado:" or English "State:")
        if let Some(val) = strip_field(trimmed, &["State:", "Estado:"]) {
            state = val.to_string();
            continue;
        }

        // Name line
        if let Some(val) = strip_field(trimmed, &["Name:", "Nombre:"]) {
            name = Some(val.to_string());
            continue;
        }

        // Description line (first occurrence = the display name)
        if description.is_none() {
            if let Some(val) = strip_field(trimmed, &["Description:", "Descripción:", "Descripcion:"]) {
                description = Some(val.to_string());
            }
        }
    }

    // Flush last
    if let (Some(n), Some(d)) = (name, description) {
        let is_bt = AudioSink::is_bluetooth_name(&n);
        sinks.push(AudioSink { name: n, description: d, is_bluetooth: is_bt, state });
    }

    debug!("Enumerated {} audio sinks", sinks.len());
    sinks
}

fn strip_field<'a>(line: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    for prefix in prefixes {
        if let Some(rest) = line.strip_prefix(prefix) {
            return Some(rest.trim());
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn extract_quoted_value(line: &str) -> Option<&str> {
    // Handles: key = "value"
    let start = line.find('"')? + 1;
    let rest = &line[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

// ─── Windows stub ────────────────────────────────────────────────────────────

#[cfg(target_os = "windows")]
fn list_sinks_windows() -> Vec<AudioSink> {
    // On Windows, use CPAL to enumerate WDM/WASAPI devices since pactl is not available.
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    host.output_devices()
        .map(|devices| {
            devices
                .filter_map(|d| {
                    #[allow(deprecated)]
                    let n = d.name().ok()?;
                    let is_bt = n.to_lowercase().contains("bluetooth")
                        || n.to_lowercase().contains("a2dp");
                    Some(AudioSink {
                        description: n.clone(),
                        name: n,
                        is_bluetooth: is_bt,
                        state: "Unknown".to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_pactl_output() {
        let sample = r#"
Sink #101
	State: RUNNING
	Name: alsa_output.pci-0000_00_1f.3.hdmi-stereo
	Description: Internal Audio Digital Stereo (HDMI)

Sink #1946
	State: SUSPENDED
	Name: bluez_output.7C_D5_66_51_36_DB.1
	Description: Echo Dot-6Q2
"#;
        let sinks = parse_pactl_sinks(sample);
        assert_eq!(sinks.len(), 2);
        assert_eq!(sinks[0].description, "Internal Audio Digital Stereo (HDMI)");
        assert!(!sinks[0].is_bluetooth);
        assert_eq!(sinks[1].description, "Echo Dot-6Q2");
        assert!(sinks[1].is_bluetooth);
        assert_eq!(sinks[1].state, "SUSPENDED");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn finds_own_streams_by_process_or_program() {
        let sample = r#"
Sink Input #215
	Driver: PipeWire
	Sink: 120
	Properties:
		application.name = "PipeWire ALSA [alquife]"
		node.name = "alsa_playback.alquife"
Sink Input #216
	Sink: 7
	Properties:
		application.process.id = "42"
Sink Input #217
	Sink: 8
	Properties:
		application.process.id = "43"
Sink Input #218
	Sink: 9
	Properties:
		node.name = "alsa_playback.aplay"
"#;
        let own = parse_own_sink_inputs(sample, 42, "alquife");
        assert_eq!(own, [("215".into(), "120".into()), ("216".into(), "7".into())]);
    }
}
