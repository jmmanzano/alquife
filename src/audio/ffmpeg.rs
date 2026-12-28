//! FFmpeg audio backend using CPAL for direct hardware access
//! CPAL provides better control over hardware buffering to prevent underruns

use std::io::{BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, Stream, StreamConfig};
use tracing::{debug, info, warn};

use crate::audio::tap::SampleTap;
use crate::error::AudioError;

/// Shared state between ffmpeg decoder and audio stream
struct AudioState {
    /// Ring buffer for decoded samples
    buffer: Vec<f32>,
    /// Write position in the ring buffer
    write_pos: usize,
    /// Read position in the ring buffer
    read_pos: usize,
    /// Whether stream is actively playing
    playing: bool,
    /// Whether data source ended
    finished: bool,
    /// Stop signal for decoder thread
    should_stop: bool,
    /// Generation id to invalidate old decoder threads on track changes
    generation: u64,
    /// Samples decoded since the stream started
    produced: u64,
    /// Whether FFmpeg reached the real end of the input without errors
    completed: bool,
}

impl AudioState {
    fn new(capacity: usize) -> Self {
        Self {
            buffer: vec![0.0; capacity],
            write_pos: 0,
            read_pos: 0,
            playing: false,
            finished: false,
            should_stop: false,
            generation: 0,
            produced: 0,
            completed: false,
        }
    }

    fn begin_new_stream(&mut self, capacity: usize) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        // Resize or clear buffer
        if self.buffer.len() != capacity {
            self.buffer = vec![0.0; capacity];
        } else {
            self.buffer.fill(0.0);
        }
        self.write_pos = 0;
        self.read_pos = 0;
        self.playing = true;
        self.finished = false;
        self.should_stop = false;
        self.produced = 0;
        self.completed = false;
        self.generation
    }

    fn available_write(&self) -> usize {
        let capacity = self.buffer.len();
        if self.write_pos >= self.read_pos {
            capacity - (self.write_pos - self.read_pos) - 1
        } else {
            self.read_pos - self.write_pos - 1
        }
    }

    fn push_samples(&mut self, samples: &[f32]) -> usize {
        let mut written = 0;
        for &sample in samples {
            if self.available_write() == 0 {
                break;
            }
            self.buffer[self.write_pos] = sample;
            self.write_pos = (self.write_pos + 1) % self.buffer.len();
            written += 1;
        }
        self.produced += written as u64;
        written
    }

    fn available_read(&self) -> usize {
        if self.write_pos >= self.read_pos {
            self.write_pos - self.read_pos
        } else {
            self.buffer.len() - self.read_pos + self.write_pos
        }
    }

    fn pop_samples(&mut self, out: &mut [f32]) -> usize {
        let mut read = 0;
        for sample in out.iter_mut() {
            if self.available_read() == 0 {
                break;
            }
            *sample = self.buffer[self.read_pos];
            self.read_pos = (self.read_pos + 1) % self.buffer.len();
            read += 1;
        }
        read
    }
}

/// FFmpeg process of the active decoder, shared so that it can be killed from outside
type DecoderChild = Arc<Mutex<Option<Child>>>;

/// A track waiting for ffprobe to report its format
struct PendingLoad {
    format: mpsc::Receiver<(u32, u16)>,
    url: String,
    position: f64,
}

/// Lower the opposite side of stereo audio
fn apply_balance(samples: &mut [f32], channels: u16, balance: f32) {
    if channels != 2 || balance == 0.0 {
        return;
    }
    let (left, right) = ((1.0 - balance).min(1.0), (1.0 + balance).min(1.0));
    for frame in samples.chunks_exact_mut(2) {
        frame[0] *= left;
        frame[1] *= right;
    }
}

/// How long the buffer must stay empty before a track counts as finished, so that
/// the samples already handed to the sound card are heard.
const DRAIN_TIME: Duration = Duration::from_millis(150);

pub struct FfmpegController {
    stream: Option<Stream>,
    audio_state: Arc<Mutex<AudioState>>,
    decoder_child: DecoderChild,
    pending: Option<PendingLoad>,
    idle_since: Option<Instant>,
    /// Position at which the current stream was started
    stream_start: f64,
    /// Output gain (f32 bits), read by the audio callback
    volume: Arc<AtomicU32>,
    /// Left/right balance (f32 bits), from -1.0 to 1.0
    balance: Arc<AtomicU32>,
    /// Latest samples played, for the spectrum analyzer
    tap: Arc<SampleTap>,
    /// Problem found while routing the stream, waiting to be shown
    route_error: Arc<Mutex<Option<String>>>,
    paused: Arc<AtomicBool>,
    started: bool,
    start_time: Option<Instant>,
    accumulated_time: f64,
    device: Option<Device>,
    config: Option<StreamConfig>,
    equalizer_filter: Option<String>,
    current_url: Option<String>,
    /// Sample rate of the stream currently playing (detected via ffprobe)
    current_sample_rate: u32,
    /// Channel count of the stream currently playing (detected via ffprobe)
    current_channels: u16,
    /// Selected audio output device name (None = use default)
    selected_device_name: Option<String>,
}

impl FfmpegController {
    pub fn new() -> Self {
        Self {
            stream: None,
            audio_state: Arc::new(Mutex::new(AudioState::new(2097152))),
            decoder_child: Arc::default(),
            pending: None,
            idle_since: None,
            stream_start: 0.0,
            volume: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            balance: Arc::new(AtomicU32::new(0.0f32.to_bits())),
            tap: Arc::default(),
            route_error: Arc::default(),
            paused: Arc::new(AtomicBool::new(false)),
            started: false,
            start_time: None,
            accumulated_time: 0.0,
            device: None,
            config: None,
            equalizer_filter: None,
            current_url: None,
            current_sample_rate: 48000,
            current_channels: 2,
            selected_device_name: None,
        }
    }

    /// Create a new controller with a specific audio output device
    pub fn with_device(device_name: Option<String>) -> Self {
        let mut controller = Self::new();
        controller.selected_device_name = device_name;
        controller
    }

    /// Probe the native sample rate and channel count of an audio URL using ffprobe.
    /// The result arrives through the channel: (48000, 2) on any failure.
    fn probe_audio_format(url: &str) -> mpsc::Receiver<(u32, u16)> {
        let url = url.to_string();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let format = Self::run_ffprobe(&url).unwrap_or_else(|| {
                warn!("Could not detect the audio format, using 48000 Hz stereo");
                (48000, 2)
            });
            let _ = tx.send(format);
        });
        rx
    }

    fn run_ffprobe(url: &str) -> Option<(u32, u16)> {
        let mut child = Command::new("ffprobe")
            .args([
                "-v", "quiet",
                "-probesize", "65536",
                "-analyzeduration", "0",
                "-select_streams", "a:0",
                "-show_entries", "stream=sample_rate,channels",
                "-of", "json",
                "-i", url,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;

        let deadline = Instant::now() + Duration::from_secs(5);
        while matches!(child.try_wait(), Ok(None)) {
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        let mut text = String::new();
        child.stdout.take()?.read_to_string(&mut text).ok()?;
        let json: serde_json::Value = serde_json::from_str(&text).ok()?;
        let stream = json["streams"].as_array()?.first()?;
        let rate = stream["sample_rate"].as_str()?.parse::<u32>().ok()
            .filter(|&r| r > 0 && r <= 384000)?;
        let channels = stream["channels"].as_u64().map(|c| c as u16)
            .filter(|&c| c > 0 && c <= 8)?;
        Some((rate, channels))
    }

    /// Real length of a local file, read from its packets. The duration in the
    /// headers (and in the server's library) is only an estimate for some VBR files.
    pub fn measure_duration(path: &std::path::Path) -> Option<f64> {
        let output = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "a:0", "-show_entries", "packet=pts_time,duration_time", "-of", "csv=p=0"])
            .arg(path)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        text.lines().rev().find_map(|line| {
            let mut fields = line.split(',');
            let start = fields.next()?.trim().parse::<f64>().ok()?;
            let length = fields.next().and_then(|f| f.trim().parse::<f64>().ok()).unwrap_or(0.0);
            Some(start + length)
        })
    }

    pub fn check_available() -> bool {
        Command::new("ffmpeg")
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    pub fn start(&mut self) -> Result<(), AudioError> {
        let host = cpal::default_host();
        // On Linux the selection is a PulseAudio/PipeWire sink, which ALSA does not
        // list: the default device is opened and the stream is routed to the sink.
        let selected = self.selected_device_name.as_ref().filter(|_| !cfg!(target_os = "linux"));
        let device = if let Some(device_name) = selected {
            // Try to find the selected device by name
            match host.output_devices()
                .ok()
                .and_then(|mut devices| {
                    devices.find(|d| {
                        #[allow(deprecated)]
                        let n = d.name().ok();
                        n.as_deref()
                            .map(|name| name.contains(device_name))
                            .unwrap_or(false)
                    })
                }) {
                Some(dev) => dev,
                None => {
                    // Fallback to default device if selected device not found
                    warn!("Audio device '{}' not found, falling back to default", device_name);
                    host.default_output_device()
                        .ok_or_else(|| AudioError::FfmpegError("No audio output device found".to_string()))?
                }
            }
        } else {
            // Use default device
            host.default_output_device()
                .ok_or_else(|| AudioError::FfmpegError("No audio output device found".to_string()))?
        };

        // Check if this device is Bluetooth-based to adjust buffer size
        #[allow(deprecated)]
        let device_name = device.name().unwrap_or_else(|_| "Unknown".to_string());
        let is_bluetooth = device_name.to_lowercase().contains("bluetooth") 
            || device_name.to_lowercase().contains("echo")
            || device_name.to_lowercase().contains("a2dp")
            || device_name.to_lowercase().contains("airpods");

        let config = StreamConfig {
            channels: 2,
            sample_rate: 48000,
            buffer_size: cpal::BufferSize::Default,
        };

        info!(
            "FFmpeg audio backend started (CPAL device: {}) [Bluetooth: {}]",
            device_name, is_bluetooth
        );

        self.device = Some(device);
        self.config = Some(config);
        self.started = true;
        Ok(())
    }

    pub fn is_running(&self) -> bool {
        self.started
    }

    /// Switch to another output device, keeping the track, position and pause state.
    /// `restart` plays from the live point instead (radio streams).
    pub fn switch_device(&mut self, device_name: Option<String>, restart: bool) -> Result<(), AudioError> {
        self.selected_device_name = device_name;
        self.start()?;
        self.reload(if restart { 0.0 } else { self.get_time_pos()? })
    }

    /// Start loading a track. Its format is detected in the background and the sound
    /// starts from `poll`.
    pub fn loadfile(&mut self, url: &str) -> Result<(), AudioError> {
        if self.device.is_none() {
            return Err(AudioError::FfmpegError("Audio device not initialized".to_string()));
        }
        self.stop_current();
        info!("FFmpeg loading: {}", url.split('?').next().unwrap_or(url));
        self.current_url = Some(url.to_string());
        self.paused.store(false, Ordering::SeqCst);
        self.pending = Some(PendingLoad {
            format: Self::probe_audio_format(url),
            url: url.to_string(),
            position: 0.0,
        });
        Ok(())
    }

    /// Whether a track is waiting for its format
    pub fn is_loading(&self) -> bool {
        self.pending.is_some()
    }

    /// Start the pending track once its format is known
    pub fn poll(&mut self) -> Result<(), AudioError> {
        let Some(pending) = &self.pending else { return Ok(()) };
        let (sample_rate, channels) = match pending.format.try_recv() {
            Ok(format) => format,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(mpsc::TryRecvError::Disconnected) => (48000, 2),
        };
        info!("Audio stream: {} Hz / {} ch", sample_rate, channels);
        self.current_sample_rate = sample_rate;
        self.current_channels = channels;
        let Some(PendingLoad { url, position, .. }) = self.pending.take() else { return Ok(()) };
        self.start_stream(&url, position)
    }

    /// Restart the current track at `position`, playing or paused as it was
    fn reload(&mut self, position: f64) -> Result<(), AudioError> {
        if let Some(pending) = &mut self.pending {
            pending.position = position;
            self.accumulated_time = position;
            return Ok(());
        }
        match self.current_url.clone() {
            Some(url) => self.start_stream(&url, position),
            None => Ok(()),
        }
    }

    fn start_stream(&mut self, url: &str, start_position: f64) -> Result<(), AudioError> {
        let result = self.try_start_stream(url, start_position);
        if result.is_err() {
            self.stop_current();
        }
        result
    }

    fn try_start_stream(&mut self, url: &str, start_position: f64) -> Result<(), AudioError> {
        self.stop_decoder();
        self.stream = None;
        let (sample_rate, channels) = (self.current_sample_rate, self.current_channels);

        // Update CPAL config to match the detected format
        self.config = Some(StreamConfig {
            channels,
            sample_rate,
            buffer_size: cpal::BufferSize::Default,
        });

        let device = self
            .device
            .as_ref()
            .ok_or_else(|| AudioError::FfmpegError("Audio device not initialized".to_string()))?;

        let config = self
            .config
            .as_ref()
            .ok_or_else(|| AudioError::FfmpegError("Audio config not initialized".to_string()))?;

        // Buffer capacity scaled for ~15 s of audio at the detected format
        let buffer_capacity = (sample_rate as usize)
            .saturating_mul(channels as usize)
            .saturating_mul(15)
            .clamp(2097152, 8388608);

        // Reset buffer and start a fresh stream generation
        let generation = {
            let mut state = self.audio_state.lock().unwrap();
            state.begin_new_stream(buffer_capacity)
        };

        let url = url.to_string();
        let audio_state = Arc::clone(&self.audio_state);
        let equalizer_filter = self.equalizer_filter.clone();
        let start_position = start_position.max(0.0);
        self.decoder_child = Arc::default();
        let decoder_child = Arc::clone(&self.decoder_child);

        // Start new decode thread
        std::thread::spawn(move || {
            let result = Self::decode_stream(
                &url,
                Arc::clone(&audio_state),
                &decoder_child,
                generation,
                equalizer_filter,
                start_position,
                sample_rate,
                channels,
            );
            let mut state = audio_state.lock().unwrap();
            if state.generation == generation && !state.should_stop {
                state.finished = true;
                match result {
                    Ok(()) => state.completed = true,
                    Err(e) => warn!("FFmpeg decode error: {}", e),
                }
            }
        });

        let audio_state = Arc::clone(&self.audio_state);
        let paused = Arc::clone(&self.paused);
        let volume = Arc::clone(&self.volume);
        let balance = Arc::clone(&self.balance);
        let tap = Arc::clone(&self.tap);
        tap.reset(sample_rate);

        let stream = device
            .build_output_stream(
                &config,
                move |output: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    if paused.load(Ordering::SeqCst) {
                        for sample in output.iter_mut() {
                            *sample = 0.0;
                        }
                        return;
                    }

                    let mut state = audio_state.lock().unwrap();
                    let read = state.pop_samples(output);
                    tap.push(&output[..read], channels as usize);
                    let gain = f32::from_bits(volume.load(Ordering::Relaxed));
                    if gain != 1.0 {
                        output[..read].iter_mut().for_each(|sample| *sample *= gain);
                    }

                    apply_balance(&mut output[..read], channels, f32::from_bits(balance.load(Ordering::Relaxed)));

                    for i in read..output.len() {
                        output[i] = 0.0;
                    }

                    if read < output.len() && !state.finished {
                        warn!("Audio buffer underrun: got {} of {} samples", read, output.len());
                    }
                },
                move |err| {
                    warn!("CPAL stream error: {}", err);
                },
                None,
            )
            .map_err(|e| AudioError::FfmpegError(format!("Failed to build stream: {}", e)))?;

        stream
            .play()
            .map_err(|e| AudioError::FfmpegError(format!("Failed to play stream: {}", e)))?;

        self.stream = Some(stream);
        self.start_time = (!self.paused.load(Ordering::SeqCst)).then(Instant::now);
        self.accumulated_time = start_position;
        self.stream_start = start_position;
        self.idle_since = None;
        self.route_stream();

        debug!("FFmpeg playback started with CPAL");
        Ok(())
    }

    /// Make sure the new stream reaches the selected sink, without blocking
    #[cfg(target_os = "linux")]
    fn route_stream(&self) {
        let Some(sink) = self.selected_device_name.clone() else { return };
        let route_error = Arc::clone(&self.route_error);
        std::thread::spawn(move || {
            let error = super::sinks::route_own_streams(&sink).err();
            if let Some(e) = &error {
                warn!("Could not route audio to '{}': {}", sink, e);
            }
            *route_error.lock().unwrap() = error;
        });
    }

    #[cfg(not(target_os = "linux"))]
    fn route_stream(&self) {}

    /// Problem found while routing the last stream, if any
    pub fn route_error(&self) -> Option<String> {
        self.route_error.lock().unwrap().clone()
    }

    #[allow(clippy::too_many_arguments)]
    fn decode_stream(
        url: &str,
        audio_state: Arc<Mutex<AudioState>>,
        decoder_child: &DecoderChild,
        generation: u64,
        equalizer_filter: Option<String>,
        start_position: f64,
        sample_rate: u32,
        channels: u16,
    ) -> Result<(), String> {
        let mut args = Self::input_args(url);
        args.extend([
            "-probesize".to_string(), "64M".to_string(),
            "-analyzeduration".to_string(), "20M".to_string(),
            "-fflags".to_string(), "+discardcorrupt".to_string(),
        ]);

        if start_position > 0.0 {
            args.extend(["-ss".to_string(), format!("{:.3}", start_position)]);
        }
        args.extend(["-i".to_string(), url.to_string()]);

        let mut filters = Vec::new();
        if let Some(eq) = equalizer_filter {
            filters.push(eq);
        }
        filters.push("aresample=async=1:min_hard_comp=0.100000".to_string());
        args.extend([
            "-f".to_string(), "s32le".to_string(),
            "-acodec".to_string(), "pcm_s32le".to_string(),
            "-ac".to_string(), channels.to_string(),
            "-ar".to_string(), sample_rate.to_string(),
            "-af".to_string(), filters.join(","),
        ]);

        args.extend([
            "-bufsize".to_string(), "2M".to_string(),
            "-loglevel".to_string(), "error".to_string(),
            "pipe:1".to_string(),
        ]);

        let mut child = Command::new("ffmpeg")
            .args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to spawn ffmpeg: {}", e))?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "No stdout from ffmpeg".to_string())?;

        // From here on the process is always killed and reaped, on every exit path
        *decoder_child.lock().unwrap() = Some(child);
        let _reaper = ChildReaper(decoder_child);

        let mut reader = BufReader::with_capacity(262144, stdout);
        let mut raw = [0u8; 131072];
        let mut decode_buffer = Vec::with_capacity(32768);
        const SCALE: f32 = 1.0 / 2147483648.0;

        loop {
            // Check if we should stop
            {
                let state = audio_state.lock().unwrap();
                if state.should_stop || state.generation != generation {
                    debug!("Decode thread stopping on request");
                    return Ok(());
                }
            }

            let n = reader.read(&mut raw).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }

            decode_buffer.clear();
            for chunk in raw[..n].chunks_exact(4) {
                let i32_sample = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                let f32_sample = (i32_sample as f32) * SCALE;
                decode_buffer.push(f32_sample);
            }

            let mut offset = 0usize;
            while offset < decode_buffer.len() {
                let mut state = audio_state.lock().unwrap();
                if state.should_stop || state.generation != generation {
                    return Ok(());
                }
                let written = state.push_samples(&decode_buffer[offset..]);
                drop(state);

                if written == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                } else {
                    offset += written;
                }
            }
        }

        // The process may already have been taken and reaped by `stop_decoder`
        let Some(mut child) = decoder_child.lock().unwrap().take() else { return Ok(()) };
        let status = child.wait().map_err(|e| format!("Failed to wait for ffmpeg: {}", e))?;
        if !status.success() {
            return Err(format!("FFmpeg failed to decode input (status {})", status));
        }

        debug!("FFmpeg decode finished");
        Ok(())
    }

    fn input_args(input: &str) -> Vec<String> {
        if input.starts_with("http://") || input.starts_with("https://") {
            ["-reconnect", "1", "-reconnect_streamed", "1", "-reconnect_delay_max", "5"]
                .iter().map(|s| s.to_string()).collect()
        } else {
            Vec::new()
        }
    }

    /// Stop the decoder thread and its FFmpeg process, even if it is waiting for the network
    fn stop_decoder(&mut self) {
        {
            let mut state = self.audio_state.lock().unwrap();
            state.should_stop = true;
            state.generation = state.generation.wrapping_add(1);
            state.write_pos = 0;
            state.read_pos = 0;
            state.finished = true;
            state.completed = false;
        }
        reap(&self.decoder_child);
    }

    fn stop_current(&mut self) {
        self.pending = None;
        self.stream = None;
        self.stop_decoder();
        self.current_url = None;
        self.paused.store(false, Ordering::SeqCst);
        self.start_time = None;
        self.accumulated_time = 0.0;
        self.idle_since = None;
    }

    pub fn pause(&mut self) -> Result<(), AudioError> {
        if let Some(start) = self.start_time.take() {
            self.accumulated_time += start.elapsed().as_secs_f64();
        }
        self.paused.store(true, Ordering::SeqCst);
        Ok(())
    }

    pub fn resume(&mut self) -> Result<(), AudioError> {
        // A track that is still loading starts its clock when the sound starts
        if self.start_time.is_none() && self.stream.is_some() {
            self.start_time = Some(Instant::now());
        }
        self.paused.store(false, Ordering::SeqCst);
        Ok(())
    }

    pub fn toggle_pause(&mut self) -> Result<bool, AudioError> {
        let is_paused = self.paused.load(Ordering::SeqCst);
        if is_paused {
            self.resume()?;
        } else {
            self.pause()?;
        }
        Ok(!is_paused)
    }

    pub fn stop(&mut self) -> Result<(), AudioError> {
        self.stop_current();
        Ok(())
    }

    pub fn get_time_pos(&self) -> Result<f64, AudioError> {
        let elapsed = match self.start_time {
            Some(start) => start.elapsed().as_secs_f64(),
            None => 0.0,
        };
        Ok(self.accumulated_time + elapsed)
    }

    pub fn is_idle(&self) -> bool {
        let state = self.audio_state.lock().unwrap();
        self.pending.is_none() && self.stream.is_some() && state.available_read() == 0 && state.finished
    }

    /// Whether the track has been heard to the end
    pub fn is_drained(&mut self) -> bool {
        if !self.is_idle() {
            self.idle_since = None;
            return false;
        }
        self.idle_since.get_or_insert_with(Instant::now).elapsed() >= DRAIN_TIME
    }

    /// Whether the current stream has produced any sound
    pub fn has_audio(&self) -> bool {
        self.audio_state.lock().unwrap().produced > 0
    }

    /// Set the left/right balance (-1.0 to 1.0)
    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    pub fn set_balance(&mut self, balance: f32) {
        self.balance.store(balance.clamp(-1.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    #[cfg_attr(not(feature = "gui"), allow(dead_code))]
    pub fn sample_tap(&self) -> Arc<SampleTap> {
        Arc::clone(&self.tap)
    }

    /// Set the output volume (0-100)
    pub fn set_volume(&mut self, volume: i32) -> Result<(), AudioError> {
        let gain = volume.clamp(0, 100) as f32 / 100.0;
        self.volume.store(gain.to_bits(), Ordering::Relaxed);
        Ok(())
    }

    pub fn quit(&mut self) -> Result<(), AudioError> {
        self.stop_current();
        self.started = false;
        info!("FFmpeg backend shut down");
        Ok(())
    }

    /// Set the equalizer filter chain. Pass None to disable.
    pub fn set_equalizer_filter(&mut self, filter: Option<String>) -> Result<(), AudioError> {
        self.set_equalizer_filter_with_mode(filter, true)
    }

    /// Set the equalizer filter chain and force a stream restart from the start.
    /// Useful for live radio streams where seek-based resume is not meaningful.
    pub fn set_equalizer_filter_restart_stream(
        &mut self,
        filter: Option<String>,
    ) -> Result<(), AudioError> {
        self.set_equalizer_filter_with_mode(filter, false)
    }

    fn set_equalizer_filter_with_mode(
        &mut self,
        filter: Option<String>,
        preserve_position: bool,
    ) -> Result<(), AudioError> {
        self.equalizer_filter = filter;

        // Rebuild FFmpeg filter graph at current position so EQ changes are audible now
        // without jumping back to the beginning of the track.
        self.reload(if preserve_position { self.get_time_pos()? } else { 0.0 })
    }

    pub fn seek(&mut self, position: f64) -> Result<(), AudioError> {
        self.reload(position.max(0.0))
    }

    /// Get the current URL being played (if any)
    pub fn get_current_url(&self) -> Option<String> {
       self.current_url.clone()
    }

    pub fn seek_relative(&mut self, _offset: f64) -> Result<(), AudioError> {
        let position = (self.get_time_pos()? + _offset).max(0.0);
        self.seek(position)
    }

    pub fn loadfile_append(&mut self, _path: &str) -> Result<(), AudioError> {
        debug!("Gapless preload not supported in FFmpeg backend");
        Ok(())
    }

    pub fn get_playlist_count(&self) -> Result<usize, AudioError> {
        Ok(if self.stream.is_some() { 1 } else { 0 })
    }

    pub fn get_playlist_pos(&self) -> Result<Option<i64>, AudioError> {
        Ok(if self.stream.is_some() { Some(0) } else { None })
    }

    pub fn playlist_remove(&mut self, _index: usize) -> Result<(), AudioError> {
        Ok(())
    }

    /// Real duration, known once FFmpeg has decoded the whole track (0 until then)
    pub fn get_duration(&self) -> Result<f64, AudioError> {
        let state = self.audio_state.lock().unwrap();
        if !state.completed || state.produced == 0 {
            return Ok(0.0);
        }
        let samples_per_second = f64::from(self.current_sample_rate) * f64::from(self.current_channels);
        Ok(self.stream_start + state.produced as f64 / samples_per_second)
    }

    pub fn get_sample_rate(&self) -> Result<Option<u32>, AudioError> {
        Ok(Some(self.current_sample_rate))
    }

    pub fn get_bit_depth(&self) -> Result<Option<u32>, AudioError> {
        Ok(Some(32))
    }

    pub fn get_audio_format(&self) -> Result<Option<String>, AudioError> {
        Ok(Some("s32le".to_string()))
    }

    pub fn get_channels(&self) -> Result<Option<String>, AudioError> {
        let label = match self.current_channels {
            1 => "Mono",
            2 => "Stereo",
            6 => "5.1 Surround",
            8 => "7.1 Surround",
            _ => "Multi-channel",
        };
        Ok(Some(label.to_string()))
    }
}

/// Kill and reap the FFmpeg process, if it is still there
fn reap(child: &DecoderChild) {
    let child = child.lock().unwrap().take();
    if let Some(mut child) = child {
        let _ = child.kill();
        let _ = child.wait();
    }
}

struct ChildReaper<'a>(&'a DecoderChild);

impl Drop for ChildReaper<'_> {
    fn drop(&mut self) {
        reap(self.0);
    }
}

#[cfg(test)]
mod local_file_tests {
    use super::*;

    #[test]
    fn balance_only_lowers_the_opposite_side() {
        let mut samples = [1.0, 1.0, 1.0, 1.0];
        apply_balance(&mut samples, 2, -0.25);
        assert_eq!(samples, [1.0, 0.75, 1.0, 0.75]);
        apply_balance(&mut samples, 1, 1.0);
        assert_eq!(samples, [1.0, 0.75, 1.0, 0.75]);
    }

    #[test]
    fn local_file_does_not_use_http_reconnect_options() {
        assert!(FfmpegController::input_args("C:\\music\\song.audio").is_empty());
        assert!(FfmpegController::input_args("/tmp/song.audio").is_empty());
        assert!(!FfmpegController::input_args("https://example.com/stream").is_empty());
    }

    #[test]
    fn decodes_cached_audio_file_with_ffmpeg() {
        if !FfmpegController::check_available() { return; }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("track.audio");
        let mut wav = Vec::new();
        let samples: u32 = 4800;
        wav.extend_from_slice(b"RIFF"); wav.extend_from_slice(&(36 + samples * 2).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt "); wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&48000u32.to_le_bytes()); wav.extend_from_slice(&96000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes()); wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data"); wav.extend_from_slice(&(samples * 2).to_le_bytes());
        for i in 0..samples { wav.extend_from_slice(&((i as i16 % 100) * 100).to_le_bytes()); }
        std::fs::write(&path, wav).unwrap();
        let state = Arc::new(Mutex::new(AudioState::new(100_000)));
        FfmpegController::decode_stream(path.to_str().unwrap(), state.clone(), &Arc::default(), 0, None, 0.0, 48000, 1).unwrap();
        assert!(state.lock().unwrap().available_read() > 0);
        let duration = FfmpegController::measure_duration(&path).unwrap();
        assert!((duration - 0.1).abs() < 0.01, "{duration}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stopping_a_decoder_leaves_no_process_behind() {
        if !FfmpegController::check_available() { return; }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.wav");
        assert!(Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo", "-t", "60"])
            .arg(&path).status().unwrap().success());
        let state = Arc::new(Mutex::new(AudioState::new(10_000)));
        let child: DecoderChild = Arc::default();
        let decoder = {
            let (state, child, url) = (state.clone(), child.clone(), path.to_str().unwrap().to_string());
            std::thread::spawn(move || FfmpegController::decode_stream(&url, state, &child, 0, None, 0.0, 48000, 2))
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while state.lock().unwrap().produced == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        let pid = child.lock().unwrap().as_ref().expect("ffmpeg running").id();
        state.lock().unwrap().should_stop = true;
        decoder.join().unwrap().unwrap();
        // A zombie would still have its /proc entry
        assert!(!std::path::Path::new(&format!("/proc/{pid}")).exists());
    }

    #[test]
    fn stopping_forgets_the_track_and_the_pause() {
        let mut ffmpeg = FfmpegController::new();
        ffmpeg.current_url = Some("/tmp/song.audio".into());
        ffmpeg.pause().unwrap();
        ffmpeg.stop().unwrap();
        assert!(ffmpeg.get_current_url().is_none());
        assert!(!ffmpeg.paused.load(Ordering::SeqCst));
        // With nothing loaded these must not start anything
        ffmpeg.seek(10.0).unwrap();
        ffmpeg.set_equalizer_filter(None).unwrap();
        assert!(ffmpeg.stream.is_none() && ffmpeg.pending.is_none());
    }
}

impl Drop for FfmpegController {
    fn drop(&mut self) {
        let _ = self.quit();
    }
}

impl Default for FfmpegController {
    fn default() -> Self {
        Self::new()
    }
}
