//! Sound: a separate thread with a queue. Works even when the window is minimized.
use crate::lang::tr;
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::source::SeekError;
use rodio::{ChannelCount, Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, SampleRate, Source};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use symphonia::core::codecs::CODEC_TYPE_OPUS;
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Repeat {
    Off,
    All,
    One,
}

pub enum Cmd {
    Load { list: u64, queue: Vec<PathBuf>, at: usize, pos: f32, play: bool },
    /// The playlist changed, but keep playing the same track
    Queue { list: u64, queue: Vec<PathBuf> },
    Toggle,
    Next,
    Prev,
    Stop,
    Seek(f32),
    Volume(f32),
    Shuffle(bool),
    Repeat(Repeat),
}

#[derive(Clone, Default)]
pub struct State {
    pub list: u64,
    pub path: Option<PathBuf>,
    pub playing: bool,
    pub pos: f32,
    pub dur: f32,
    /// Grows with every track change
    pub serial: u32,
    pub error: Option<String>,
}

pub const RING: usize = 8192;

/// Latest sound samples, used for the visuals.
pub struct Scope {
    buf: Vec<AtomicU32>,
    at: AtomicUsize,
    pub rate: AtomicU32,
}

impl Scope {
    fn new() -> Self {
        Self { buf: (0..RING).map(|_| AtomicU32::new(0)).collect(), at: AtomicUsize::new(0), rate: AtomicU32::new(44100) }
    }
    fn push(&self, v: f32) {
        let i = self.at.load(Relaxed);
        self.buf[i % RING].store(v.to_bits(), Relaxed);
        self.at.store(i.wrapping_add(1), Relaxed);
    }
    pub fn last(&self, n: usize) -> Vec<f32> {
        let end = self.at.load(Relaxed);
        (0..n).map(|i| f32::from_bits(self.buf[end.wrapping_sub(n - i) % RING].load(Relaxed))).collect()
    }
}

struct Tap<S> {
    src: S,
    scope: Arc<Scope>,
    sum: f32,
    n: u16,
}

impl<S: Source> Iterator for Tap<S> {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let v = self.src.next()?;
        self.sum += v;
        self.n += 1;
        let ch = self.src.channels().get();
        if self.n >= ch {
            self.scope.push(self.sum / ch as f32);
            (self.sum, self.n) = (0.0, 0);
        }
        Some(v)
    }
}

impl<S: Source> Source for Tap<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.src.current_span_len()
    }
    fn channels(&self) -> ChannelCount {
        self.src.channels()
    }
    fn sample_rate(&self) -> SampleRate {
        self.src.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.src.total_duration()
    }
    fn try_seek(&mut self, p: Duration) -> Result<(), SeekError> {
        (self.sum, self.n) = (0.0, 0);
        self.src.try_seek(p)
    }
}

/// Opus: symphonia parses the container, opus-decoder decodes the sound.
struct Opus {
    fmt: Box<dyn FormatReader>,
    dec: opus_decoder::OpusDecoder,
    track: u32,
    tb: symphonia::core::units::TimeBase,
    pcm: Vec<f32>,
    out: VecDeque<f32>,
    skip: usize,
    dur: Option<Duration>,
}

impl Opus {
    fn open(path: &Path) -> Option<Self> {
        use symphonia::core::{io::MediaSourceStream, probe::Hint};
        let mss = MediaSourceStream::new(Box::new(File::open(path).ok()?), Default::default());
        let p = symphonia::default::get_probe().format(&Hint::new(), mss, &Default::default(), &Default::default()).ok()?;
        let fmt = p.format;
        let t = fmt.tracks().iter().find(|t| t.codec_params.codec == CODEC_TYPE_OPUS)?;
        let tb = t.codec_params.time_base.unwrap_or(symphonia::core::units::TimeBase::new(1, 48000));
        let dur = t.codec_params.n_frames.map(|n| {
            let t = tb.calc_time(n);
            Duration::from_secs_f64(t.seconds as f64 + t.frac)
        });
        let dec = opus_decoder::OpusDecoder::new(48000, 2).ok()?;
        let pcm = vec![0.0; dec.max_frame_size_per_channel() * 2];
        let skip = t.codec_params.delay.unwrap_or(0) as usize * 2;
        Some(Self { track: t.id, tb, dec, pcm, out: VecDeque::new(), skip, dur, fmt })
    }

    fn fill(&mut self) -> bool {
        while self.out.is_empty() {
            let Ok(p) = self.fmt.next_packet() else { return false };
            if p.track_id() != self.track || p.data.is_empty() {
                continue;
            }
            // skip a damaged packet instead of cutting the song short
            if let Ok(n) = self.dec.decode_float(&p.data, &mut self.pcm, false) {
                let n = (n * 2).min(self.pcm.len());
                let s = self.skip.min(n);
                self.skip -= s;
                self.out.extend(&self.pcm[s..n]);
            }
        }
        true
    }
}

impl Iterator for Opus {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.out.is_empty() && !self.fill() {
            return None;
        }
        self.out.pop_front()
    }
}

impl Source for Opus {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        ChannelCount::new(2).unwrap()
    }
    fn sample_rate(&self) -> SampleRate {
        SampleRate::new(48000).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.dur
    }
    fn try_seek(&mut self, p: Duration) -> Result<(), SeekError> {
        let to = SeekTo::Time { time: p.into(), track_id: Some(self.track) };
        let r = self.fmt.seek(SeekMode::Accurate, to).map_err(|e| SeekError::Other(Arc::new(std::io::Error::other(e.to_string()))))?;
        self.dec.reset();
        self.out.clear();
        let d = self.tb.calc_time(r.required_ts.saturating_sub(r.actual_ts));
        self.skip = ((d.seconds as f64 + d.frac) * 48000.0) as usize * 2;
        Ok(())
    }
}

pub fn is_opus(path: &Path) -> bool {
    use std::io::Read;
    let mut b = [0u8; 64];
    let n = File::open(path).and_then(|mut f| f.read(&mut b)).unwrap_or(0);
    b[..n].windows(8).any(|w| w == b"OpusHead") || b.starts_with(&[0x1A, 0x45, 0xDF, 0xA3])
}

type Boxed = Box<dyn Source + Send>;

pub fn open(path: &Path) -> Result<Boxed, String> {
    let go = || -> Result<Boxed, String> {
        let f = File::open(path).map_err(|_| tr("file not found", "файл не найден").to_string())?;
        if is_opus(path)
            && let Some(o) = Opus::open(path)
        {
            return Ok(Box::new(o));
        }
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let d = Decoder::builder().with_data(std::io::BufReader::new(f)).with_byte_len(len).with_hint(&ext).with_seekable(true).build();
        d.map(|d| Box::new(d) as Boxed).map_err(|_| tr("the audio can't be read", "не удаётся прочитать звук").to_string())
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(go)).unwrap_or_else(|_| Err(tr("the file is damaged", "файл повреждён").into()))
}

#[derive(Clone)]
pub struct Engine {
    tx: Sender<Cmd>,
    pub state: Arc<Mutex<State>>,
    pub scope: Arc<Scope>,
}

impl Engine {
    pub fn start(volume: f32, shuffle: bool, repeat: Repeat, wake: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let e = Self { tx, state: Default::default(), scope: Arc::new(Scope::new()) };
        let (state, scope) = (e.state.clone(), e.scope.clone());
        std::thread::spawn(move || {
            let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
            let mut w = Worker {
                state,
                scope,
                wake: Box::new(wake),
                out: None,
                broken: Arc::default(),
                order: Order { n: 0, order: vec![], at: 0, shuffle, repeat, seed },
                queue: vec![],
                volume,
                pending: None,
                base: 0.0,
                checked: Instant::now(),
            };
            w.run(rx);
        });
        e
    }
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
    pub fn now(&self) -> State {
        self.state.lock().unwrap().clone()
    }
    pub fn take_error(&self) -> Option<String> {
        self.state.lock().unwrap().error.take()
    }
}

/// Playback order.
pub struct Order {
    pub n: usize,
    pub order: Vec<usize>,
    pub at: usize,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub seed: u64,
}

impl Order {
    fn rnd(&mut self, n: usize) -> usize {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 11) as usize % n.max(1)
    }
    fn mix(&mut self, from: usize) {
        for i in (from + 1..self.order.len()).rev() {
            let j = from + self.rnd(i - from + 1);
            self.order.swap(i, j);
        }
    }
    /// New queue of `n` tracks, starting from `cur`.
    pub fn set(&mut self, n: usize, cur: usize) {
        self.n = n;
        self.order = (0..n).collect();
        self.at = cur.min(n.saturating_sub(1));
        if self.shuffle && n > 0 {
            self.order.swap(0, self.at);
            self.at = 0;
            self.mix(1);
        }
    }
    pub fn cur(&self) -> usize {
        self.order.get(self.at).copied().unwrap_or(0)
    }
    pub fn next(&mut self, auto: bool) -> bool {
        if self.n == 0 {
            return false;
        }
        if auto && self.repeat == Repeat::One {
            return true;
        }
        if self.at + 1 < self.n {
            self.at += 1;
            return true;
        }
        if self.repeat == Repeat::Off && auto {
            return false;
        }
        let last = self.cur();
        if self.shuffle {
            self.mix(0);
            // do not start with the track that has just played
            if self.n > 1 && self.order[0] == last {
                self.order.swap(0, self.n - 1);
            }
        }
        self.at = 0;
        true
    }
    pub fn prev(&mut self) {
        if self.at > 0 {
            self.at -= 1;
        } else if self.repeat != Repeat::Off && self.n > 0 {
            self.at = self.n - 1;
        }
    }
}

struct Out {
    _sink: MixerDeviceSink,
    player: Player,
    id: String,
}

struct Worker {
    state: Arc<Mutex<State>>,
    scope: Arc<Scope>,
    wake: Box<dyn Fn() + Send>,
    out: Option<Out>,
    broken: Arc<AtomicBool>,
    order: Order,
    queue: Vec<PathBuf>,
    volume: f32,
    /// Track chosen but not opened yet: where to start from
    pending: Option<f32>,
    /// Where we started: the player counts time from zero
    base: f32,
    checked: Instant,
}

fn device_id() -> String {
    rodio::cpal::default_host().default_output_device().and_then(|d| d.id().ok()).map(|i| format!("{i:?}")).unwrap_or_default()
}

impl Worker {
    fn run(&mut self, rx: Receiver<Cmd>) {
        loop {
            let wait = if self.state.lock().unwrap().playing { 15 } else { 200 };
            match rx.recv_timeout(Duration::from_millis(wait)) {
                Ok(c) => {
                    self.command(c);
                    (self.wake)();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.tick();
        }
    }

    fn command(&mut self, c: Cmd) {
        match c {
            Cmd::Load { list, queue, at, pos, play } => {
                self.queue = queue;
                self.order.set(self.queue.len(), at);
                self.state.lock().unwrap().list = list;
                self.select(pos);
                if play {
                    self.play();
                }
            }
            Cmd::Queue { list, queue } => {
                let mut s = self.state.lock().unwrap();
                if s.list != list {
                    return;
                }
                let at = s.path.as_ref().and_then(|p| queue.iter().position(|q| q == p));
                if queue.is_empty() || at.is_none() && !s.playing {
                    *s = State { serial: s.serial + 1, ..State::default() };
                    drop(s);
                    self.stop_player();
                    self.pending = None;
                } else {
                    drop(s);
                }
                self.queue = queue;
                self.order.set(self.queue.len(), at.unwrap_or(0));
            }
            Cmd::Toggle => {
                let s = self.now();
                if s.0 {
                    if let Some(o) = &self.out {
                        o.player.pause();
                    }
                    self.state.lock().unwrap().playing = false;
                } else if s.1 {
                    self.play();
                }
            }
            Cmd::Next => {
                let p = self.now().0;
                if self.order.next(false) {
                    self.select(0.0);
                    if p {
                        self.play();
                    }
                }
            }
            Cmd::Prev => {
                let p = self.now().0;
                if self.state.lock().unwrap().pos < 3.0 {
                    self.order.prev();
                }
                if !self.queue.is_empty() {
                    self.select(0.0);
                    if p {
                        self.play();
                    }
                }
            }
            Cmd::Stop => {
                if self.now().1 {
                    self.stop_player();
                    self.pending = Some(0.0);
                    let mut s = self.state.lock().unwrap();
                    (s.playing, s.pos) = (false, 0.0);
                }
            }
            Cmd::Seek(t) => {
                let dur = self.state.lock().unwrap().dur;
                let t = t.clamp(0.0, (dur - 0.3).max(0.0));
                if self.pending.is_some() {
                    self.pending = Some(t);
                    self.state.lock().unwrap().pos = t;
                } else {
                    let ok = self.out.as_ref().is_some_and(|o| o.player.try_seek(Duration::from_secs_f32(t)).is_ok());
                    if !ok && self.now().1 {
                        // the decoder can't seek, so reopen the file
                        let play = self.now().0;
                        self.stop_player();
                        self.pending = Some(t);
                        if play {
                            self.play();
                        }
                    }
                    if ok {
                        self.base = 0.0;
                    }
                    self.state.lock().unwrap().pos = t;
                }
            }
            Cmd::Volume(v) => {
                self.volume = v;
                if let Some(o) = &self.out {
                    o.player.set_volume(v * v);
                }
            }
            Cmd::Shuffle(on) => {
                let cur = self.order.cur();
                self.order.shuffle = on;
                self.order.set(self.queue.len(), cur);
            }
            Cmd::Repeat(r) => self.order.repeat = r,
        }
    }

    /// (playing, has a track)
    fn now(&self) -> (bool, bool) {
        let s = self.state.lock().unwrap();
        (s.playing, s.path.is_some())
    }

    fn stop_player(&mut self) {
        if let Some(o) = self.out.take() {
            o.player.stop();
            let p = Player::connect_new(o._sink.mixer());
            self.out = Some(Out { player: p, ..o });
        }
    }

    fn select(&mut self, pos: f32) {
        self.stop_player();
        self.pending = Some(pos);
        let mut s = self.state.lock().unwrap();
        s.path = self.queue.get(self.order.cur()).cloned();
        s.pos = pos;
        s.dur = 0.0;
        s.playing = false;
        s.serial = s.serial.wrapping_add(1);
    }

    fn device(&mut self) -> bool {
        if self.broken.swap(false, Relaxed) {
            self.out = None;
        }
        if self.out.is_some() {
            return true;
        }
        let bad = self.broken.clone();
        let made = DeviceSinkBuilder::from_default_device().map(|b| b.with_error_callback(move |_| bad.store(true, Relaxed))).and_then(|b| b.open_sink_or_fallback());
        match made {
            Ok(mut s) => {
                s.log_on_drop(false);
                let player = Player::connect_new(s.mixer());
                self.out = Some(Out { _sink: s, player, id: device_id() });
                true
            }
            Err(_) => {
                let mut s = self.state.lock().unwrap();
                s.playing = false;
                s.error = Some(tr("No audio output found. Connect speakers or headphones.", "Не найдено устройство для вывода звука. Подключите колонки или наушники.").into());
                false
            }
        }
    }

    fn play(&mut self) {
        if self.broken.load(Relaxed) && self.pending.is_none() {
            self.pending = Some(self.state.lock().unwrap().pos);
        }
        if !self.device() {
            return;
        }
        let mut tries = self.queue.len().max(1);
        while let Some(pos) = self.pending {
            let Some(path) = self.queue.get(self.order.cur()).cloned() else { return };
            match open(&path) {
                Ok(mut src) => {
                    if pos > 0.5 && src.try_seek(Duration::from_secs_f32(pos)).is_err() {
                        // fast seeking is impossible, so start from the beginning
                        if let Ok(s) = open(&path) {
                            src = s;
                        }
                        self.state.lock().unwrap().pos = 0.0;
                    }
                    self.base = self.state.lock().unwrap().pos;
                    let dur = src.total_duration().map_or(0.0, |d| d.as_secs_f32());
                    self.scope.rate.store(src.sample_rate().get(), Relaxed);
                    let o = self.out.as_ref().unwrap();
                    o.player.set_volume(self.volume * self.volume);
                    o.player.append(Tap { src, scope: self.scope.clone(), sum: 0.0, n: 0 });
                    self.pending = None;
                    let mut s = self.state.lock().unwrap();
                    s.dur = dur;
                }
                Err(e) => {
                    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    self.state.lock().unwrap().error = Some(format!("{name}: {e}"));
                    tries -= 1;
                    if tries == 0 || !self.skip_bad() {
                        self.state.lock().unwrap().playing = false;
                        return;
                    }
                }
            }
        }
        if let Some(o) = &self.out {
            o.player.play();
            self.state.lock().unwrap().playing = true;
        }
    }

    fn skip_bad(&mut self) -> bool {
        let one = self.order.repeat;
        if one == Repeat::One {
            self.order.repeat = Repeat::Off;
        }
        let ok = self.order.next(true);
        self.order.repeat = one;
        if ok {
            self.select(0.0);
        }
        ok
    }

    fn tick(&mut self) {
        let (playing, _) = self.now();
        if !playing || self.pending.is_some() {
            return;
        }
        let Some(o) = &self.out else { return };
        if self.checked.elapsed() > Duration::from_secs(2) {
            self.checked = Instant::now();
            let id = device_id();
            if !id.is_empty() && id != o.id {
                self.broken.store(true, Relaxed); // headphones were connected, switch to them
            }
        }
        if self.broken.load(Relaxed) {
            let pos = self.state.lock().unwrap().pos;
            self.out = None;
            self.pending = Some(pos);
            self.play();
            return;
        }
        if o.player.empty() {
            if self.order.next(true) {
                self.select(0.0);
                self.play();
            } else {
                self.order.at = 0;
                self.select(0.0);
            }
            (self.wake)();
            return;
        }
        self.state.lock().unwrap().pos = self.base + o.player.get_pos().as_secs_f32();
    }
}
