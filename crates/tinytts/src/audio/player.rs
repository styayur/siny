//! Audio playback via rodio.
//!
//! A single [`Player`] owns the output stream and a [`rodio::Sink`]. The TTS
//! worker pushes chunks through the bounded queue, a feeder thread appends them
//! to the sink, and the sink plays them back in order.

use std::num::NonZero;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use rodio::buffer::SamplesBuffer;
use rodio::cpal::{self, traits::HostTrait, ErrorKind};
use rodio::stream::{supported_output_configs, DeviceSinkError};
use rodio::{DeviceSinkBuilder, DeviceTrait, MixerDeviceSink, Player as RodioPlayer};

use crate::error::{Result, TinyTtsError};
use crate::tts::AudioChunk;

pub struct Player {
    _stream: MixerDeviceSink,
    sink: Arc<RodioPlayer>,
    producer_done: Arc<AtomicBool>,
    state: Arc<PlaybackState>,
    output_device: String,
}

#[derive(Default)]
struct PlaybackState {
    stopped: AtomicBool,
    error: Mutex<Option<String>>,
    notification: Mutex<Option<String>>,
    append: Mutex<()>,
}

impl PlaybackState {
    fn on_error(&self, error: cpal::Error) {
        // These notifications leave CPAL's stream running.
        if matches!(
            error.kind(),
            ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun
        ) {
            *self.notification.lock().unwrap() = Some(format!("{:?}: {error}", error.kind()));
            return;
        }
        let mut failure = self.error.lock().unwrap();
        if failure.is_none() {
            *failure = Some(format!("{:?}: {error}", error.kind()));
        }
        self.stopped.store(true, Ordering::Release);
    }

    fn receive<T>(&self, receiver: &mpsc::Receiver<T>) -> Option<T> {
        while !self.stopped.load(Ordering::Acquire) {
            match receiver.recv_timeout(Duration::from_millis(10)) {
                Ok(value) => return Some(value),
                Err(mpsc::RecvTimeoutError::Timeout) => (),
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
            }
        }
        None
    }

    fn stop(&self, sink: &RodioPlayer) {
        self.stopped.store(true, Ordering::Release);
        let _append = self.append.lock().unwrap();
        sink.stop();
    }
}

impl Player {
    /// Open the default output device and create a ready-to-play sink.
    pub fn new() -> Result<Self> {
        let host = cpal::default_host();
        let default = host
            .default_output_device()
            .ok_or(DeviceSinkError::NoDevice)
            .and_then(|device| Self::open_device(device, false));
        let original_error = match default {
            Ok(player) => return Ok(player),
            Err(error) => error,
        };
        // Preserve rodio's default-device, then enumerated device/config fallback policy.
        if let Ok(devices) = host.output_devices() {
            for device in devices.filter(|device| {
                device
                    .description()
                    .map(|description| description.driver().is_some_and(|driver| driver != "null"))
                    .unwrap_or(false)
            }) {
                if let Ok(player) = Self::open_device(device, true) {
                    return Ok(player);
                }
            }
        }
        Err(TinyTtsError::AudioDeviceUnavailable(
            original_error.to_string(),
        ))
    }

    fn open_device(
        device: cpal::Device,
        fallback: bool,
    ) -> std::result::Result<Self, DeviceSinkError> {
        let builder = DeviceSinkBuilder::from_device(device.clone())?;
        match Self::open_builder(builder, &device, fallback) {
            Ok(player) => Ok(player),
            Err(error) if fallback => {
                for config in supported_output_configs(&device)? {
                    let builder = DeviceSinkBuilder::default()
                        .with_device(device.clone())
                        .with_supported_config(&config);
                    if let Ok(player) = Self::open_builder(builder, &device, fallback) {
                        return Ok(player);
                    }
                }
                Err(error)
            }
            Err(error) => Err(error),
        }
    }

    fn open_builder(
        builder: DeviceSinkBuilder,
        device: &cpal::Device,
        fallback: bool,
    ) -> std::result::Result<Self, DeviceSinkError> {
        // Each attempt owns separate state. An unsuccessful fallback attempt cannot
        // poison a later successful stream, including errors during startup.
        let state = Arc::new(PlaybackState::default());
        let callback_state = state.clone();
        let mut stream = builder
            .with_error_callback(move |error| callback_state.on_error(error))
            .open_stream()?;
        stream.log_on_drop(false);
        let name = device.description().map(|d| d.name().to_owned());
        let id = device.id().map(|id| id.to_string());
        let output_device = format!(
            "identity_snapshot=at_open, name={name:?}, id={id:?}, fallback={fallback}, config={:?}",
            stream.config()
        );
        let sink = RodioPlayer::connect_new(stream.mixer());
        Ok(Self {
            _stream: stream,
            sink: Arc::new(sink),
            producer_done: Arc::new(AtomicBool::new(true)),
            state,
            output_device,
        })
    }

    /// Device identity observed at opening, actual stream configuration and fallback use.
    /// Default-device routes can change later; CPAL reports DeviceChanged separately.
    pub fn output_device(&self) -> &str {
        &self.output_device
    }

    /// The first terminal output error remains available until this player is dropped.
    pub fn error(&self) -> Option<String> {
        self.state.error.lock().unwrap().clone()
    }

    /// Latest nonterminal notification, coalesced to bound storage between polls.
    pub fn take_notification(&self) -> Option<String> {
        self.state.notification.lock().unwrap().take()
    }

    /// Receive with cancellation even while the producer is inside native inference.
    /// Dropping the receiver also releases a producer blocked on a bounded send.
    pub fn start_receiving<T: Send + 'static>(
        &self,
        receiver: mpsc::Receiver<T>,
        convert: impl Fn(T) -> AudioChunk + Send + 'static,
    ) -> Result<()> {
        let state = self.state.clone();
        self.start_feeding(std::iter::from_fn(move || {
            state.receive(&receiver).map(&convert)
        }))
    }

    /// Spawn a feeder thread that moves chunks from the bounded queue into the
    /// sink. The thread exits when the queue is disconnected (producer done).
    pub fn start_feeding(
        &self,
        rx: impl IntoIterator<Item = AudioChunk> + Send + 'static,
    ) -> Result<()> {
        let sink = Arc::clone(&self.sink);
        let done = self.producer_done.clone();
        let state = self.state.clone();
        self.producer_done.store(false, Ordering::Release);
        spawn_feeder(sink, state, done, rx).map_err(|error| {
            self.producer_done.store(true, Ordering::Release);
            TinyTtsError::AudioDeviceUnavailable(error.to_string())
        })?;
        Ok(())
    }

    pub fn pause(&self) {
        self.sink.pause();
    }

    pub fn resume(&self) {
        if !self.state.stopped.load(Ordering::Acquire) {
            self.sink.play();
        }
    }

    pub fn is_paused(&self) -> bool {
        self.sink.is_paused()
    }

    /// Stop playback and clear any queued sounds.
    pub fn stop(&self) {
        self.state.stop(&self.sink);
    }

    /// Number of chunks still queued on the sink.
    pub fn pending(&self) -> usize {
        self.sink.len()
    }

    /// True once the sink has finished playing everything it received.
    pub fn is_empty(&self) -> bool {
        self.state.stopped.load(Ordering::Acquire)
            || (self.producer_done.load(Ordering::Acquire) && self.sink.empty())
    }
}

fn spawn_feeder(
    sink: Arc<RodioPlayer>,
    state: Arc<PlaybackState>,
    done: Arc<AtomicBool>,
    rx: impl IntoIterator<Item = AudioChunk> + Send + 'static,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("tinytts-player".to_string())
        .spawn(move || {
            for chunk in rx {
                // Bound both the producer channel and rodio's own queue.
                while sink.len() >= 2 && !state.stopped.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(10));
                }
                // Prevent append after stop, which can wait for a dead stream to drain.
                let _append = state.append.lock().unwrap();
                if state.stopped.load(Ordering::Acquire) {
                    break;
                }
                let Some(sample_rate) = NonZero::new(chunk.sample_rate) else {
                    continue;
                };
                sink.append(SamplesBuffer::new(
                    NonZero::<u16>::MIN,
                    sample_rate,
                    chunk.samples,
                ));
            }
            done.store(true, Ordering::Release);
        })
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::queue;
    use crate::tts::AudioChunk;
    use std::f32::consts::TAU;
    use std::time::{Duration, Instant};

    fn chunk() -> AudioChunk {
        AudioChunk {
            samples: vec![0.1; 240],
            sample_rate: 24_000,
        }
    }

    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !condition() {
            assert!(Instant::now() < deadline, "feeder failed to make progress");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn fatal_error_releases_receiver_while_producer_is_idle() {
        let (mixer, _output) =
            rodio::mixer::mixer(NonZero::<u16>::MIN, NonZero::new(24_000).unwrap());
        let sink = Arc::new(RodioPlayer::connect_new(&mixer));
        let state = Arc::new(PlaybackState::default());
        let receiving = state.clone();
        let done = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = queue::bounded(1);
        let feeder = spawn_feeder(
            sink.clone(),
            state.clone(),
            done.clone(),
            std::iter::from_fn(move || receiving.receive(&receiver)),
        )
        .unwrap();
        state.on_error(ErrorKind::StreamInvalidated.into());
        wait_until(|| done.load(Ordering::Acquire));
        feeder.join().unwrap();
        assert!(sender.send(chunk()).is_err());
        assert_eq!(sink.len(), 0);
        assert!(state.error.lock().unwrap().is_some());
    }

    #[test]
    fn stop_releases_idle_receiver_before_producer_returns() {
        let (mixer, _output) =
            rodio::mixer::mixer(NonZero::<u16>::MIN, NonZero::new(24_000).unwrap());
        let sink = Arc::new(RodioPlayer::connect_new(&mixer));
        let state = Arc::new(PlaybackState::default());
        let receiving = state.clone();
        let done = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = queue::bounded(1);
        let feeder = spawn_feeder(
            sink.clone(),
            state.clone(),
            done.clone(),
            std::iter::from_fn(move || receiving.receive(&receiver)),
        )
        .unwrap();
        state.stop(&sink);
        wait_until(|| done.load(Ordering::Acquire));
        feeder.join().unwrap();
        assert!(sender.send(chunk()).is_err());
        assert!(state.error.lock().unwrap().is_none());
        assert_eq!(sink.len(), 0);
    }

    #[test]
    fn fatal_error_breaks_sink_backpressure_and_blocked_bounded_send() {
        let (mixer, _output) =
            rodio::mixer::mixer(NonZero::<u16>::MIN, NonZero::new(24_000).unwrap());
        let sink = Arc::new(RodioPlayer::connect_new(&mixer));
        let state = Arc::new(PlaybackState::default());
        let receiving = state.clone();
        let done = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = queue::bounded(1);
        let feeder = spawn_feeder(
            sink.clone(),
            state.clone(),
            done.clone(),
            std::iter::from_fn(move || receiving.receive(&receiver)),
        )
        .unwrap();
        // Two chunks in rodio, one held by the feeder and one in the channel.
        for _ in 0..4 {
            sender.send(chunk()).unwrap();
        }
        wait_until(|| sink.len() == 2);
        let (finished, result) = mpsc::channel();
        let producer = std::thread::spawn(move || {
            finished.send(sender.send(chunk()).is_err()).unwrap();
        });
        assert!(result.recv_timeout(Duration::from_millis(30)).is_err());
        state.on_error(ErrorKind::DeviceNotAvailable.into());
        assert!(result.recv_timeout(Duration::from_secs(3)).unwrap());
        wait_until(|| done.load(Ordering::Acquire));
        feeder.join().unwrap();
        producer.join().unwrap();
        assert_eq!(sink.len(), 2, "no chunk may append after terminal failure");
    }

    #[test]
    fn notifications_do_not_cancel_and_first_fatal_error_is_retained() {
        let state = PlaybackState::default();
        for kind in [
            ErrorKind::Xrun,
            ErrorKind::RealtimeDenied,
            ErrorKind::DeviceChanged,
        ] {
            state.on_error(kind.into());
            let notification = state.notification.lock().unwrap().take().unwrap();
            assert!(notification.contains(&format!("{kind:?}")));
        }
        assert!(!state.stopped.load(Ordering::Acquire));
        assert!(state.error.lock().unwrap().is_none());
        state.on_error(cpal::Error::with_message(
            ErrorKind::BackendError,
            "start failed",
        ));
        state.on_error(cpal::Error::with_message(
            ErrorKind::StreamInvalidated,
            "later",
        ));
        assert!(state.stopped.load(Ordering::Acquire));
        assert!(state
            .error
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .contains("start failed"));
    }

    #[test]
    #[ignore = "requires a real audio output device"]
    fn default_output_plays_pause_resume_and_clears() -> Result<()> {
        let player = Player::new()?;
        player.pause();
        assert!(player.is_paused());
        player.resume();
        assert!(!player.is_paused());

        let (tx, rx) = queue::bounded(1);
        player.start_feeding(rx)?;
        let sample_rate = 24_000;
        let samples = (0..sample_rate / 4)
            .map(|index| (TAU * 440.0 * index as f32 / sample_rate as f32).sin() * 0.05)
            .collect();
        tx.send(AudioChunk {
            samples,
            sample_rate,
        })
        .expect("audio queue receiver must remain active");
        drop(tx);

        let deadline = Instant::now() + Duration::from_secs(5);
        while !player.is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            player.is_empty(),
            "rodio player did not drain the queued audio"
        );
        player.stop();
        Ok(())
    }
}
