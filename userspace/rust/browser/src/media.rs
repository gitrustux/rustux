// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by the GNU General Public License,
// version 2 (NetSurf's), found in userspace/ports/netsurf/src/COPYING.

//! Video and audio in Servo's pages (W5, 2026-12-08; docs/BROWSER.md
//! "Video and audio"). Servo plays media through a servo-media backend; on
//! Linux that is GStreamer, far too large a port, so this is one of
//! Rustux's own, set before Servo starts (its own is then not used):
//!
//! - containers: MP4 (the `mp4` crate) and WebM/Matroska
//!   (`matroska-demuxer`); audio files through Symphonia
//! - video: H.264 (OpenH264, built from source), AV1 (rav1d, dav1d in
//!   Rust); not yet VP9 (libvpx) or VP8
//! - audio: AAC, MP3, Vorbis, FLAC, WAV (Symphonia), Opus (opus-decoder),
//!   played through the sound service (`/svc/sound`)
//! - pictures to Servo as BGRA frames; the time from the wall clock
//!
//! A resource is played once all of it has arrived (no streaming or Media
//! Source Extensions yet: YouTube waits for those). Everything else (Web
//! Audio, WebRTC, capture) stays Servo's dummy backend's.

use std::io::Cursor;
use std::ops::Range;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::LazyLock;
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use servo_base::generic_channel::GenericCallback;
use servo_media::audio::context::{AudioContext, AudioContextOptions};
use servo_media::audio::sink::AudioSinkError;
use servo_media::player::audio::AudioRenderer;
use servo_media::player::context::PlayerGLContext;
use servo_media::player::metadata::Metadata;
use servo_media::player::video::{Buffer, VideoFrame, VideoFrameData, VideoFrameRenderer};
use servo_media::player::{PlaybackState, Player, PlayerError, PlayerEvent, StreamType};
use servo_media::streams::capture::MediaTrackConstraintSet;
use servo_media::streams::device_monitor::MediaDeviceMonitor;
use servo_media::streams::registry::MediaStreamId;
use servo_media::streams::{MediaOutput, MediaSocket, MediaStreamType};
use servo_media::webrtc::{WebRtcController, WebRtcSignaller};
use servo_media::{Backend, BackendInit, ClientContextId, MediaInstance, MediaInstanceError, ServoMedia, SupportsMediaType};

/// Our backend, before Servo starts: Servo's own (the dummy) is then not
/// used, the first one set being kept
pub fn install() {
    ServoMedia::init::<RxMedia>();
    // (set on a thread: waited for, so it is ours before Servo's)
    let _ = ServoMedia::get();
}

pub struct RxMedia {
    inner: Box<dyn Backend>,
}

impl BackendInit for RxMedia {
    fn init() -> Box<dyn Backend> {
        Box::new(RxMedia { inner: <servo_media_dummy::DummyBackend as BackendInit>::init() })
    }
}

static NEXT_ID: AtomicUsize = AtomicUsize::new(1);

impl Backend for RxMedia {
    fn create_player(
        &self,
        _id: &ClientContextId,
        _stream_type: StreamType,
        sender: GenericCallback<PlayerEvent>,
        video_renderer: Option<Arc<Mutex<dyn VideoFrameRenderer>>>,
        _audio_renderer: Option<Arc<Mutex<dyn AudioRenderer>>>,
        _gl_context: Box<dyn PlayerGLContext>,
    ) -> Arc<Mutex<dyn Player>> {
        Arc::new(Mutex::new(RxPlayer::new(sender, video_renderer)))
    }
    fn create_audiostream(&self) -> MediaStreamId {
        self.inner.create_audiostream()
    }
    fn create_videostream(&self) -> MediaStreamId {
        self.inner.create_videostream()
    }
    fn create_stream_output(&self) -> Box<dyn MediaOutput> {
        self.inner.create_stream_output()
    }
    fn create_stream_and_socket(&self, ty: MediaStreamType) -> (Box<dyn MediaSocket>, MediaStreamId) {
        self.inner.create_stream_and_socket(ty)
    }
    fn create_audioinput_stream(&self, set: MediaTrackConstraintSet) -> Option<MediaStreamId> {
        self.inner.create_audioinput_stream(set)
    }
    fn create_videoinput_stream(&self, set: MediaTrackConstraintSet) -> Option<MediaStreamId> {
        self.inner.create_videoinput_stream(set)
    }
    fn create_audio_context(
        &self,
        id: &ClientContextId,
        options: AudioContextOptions,
    ) -> Result<Arc<Mutex<AudioContext>>, AudioSinkError> {
        self.inner.create_audio_context(id, options)
    }
    fn create_webrtc(&self, signaller: Box<dyn WebRtcSignaller>) -> WebRtcController {
        self.inner.create_webrtc(signaller)
    }
    fn can_play_type(&self, media_type: &str) -> SupportsMediaType {
        can_play(media_type)
    }
    fn get_device_monitor(&self) -> Box<dyn MediaDeviceMonitor> {
        self.inner.get_device_monitor()
    }
}

/// What canPlayType() answers: the containers and codecs above
fn can_play(t: &str) -> SupportsMediaType {
    let t = t.to_ascii_lowercase();
    let (mime, params) = t.split_once(';').unwrap_or((&t, ""));
    let mime = mime.trim();
    let ok_mime = matches!(
        mime,
        "video/mp4" | "audio/mp4" | "audio/m4a" | "audio/x-m4a" | "video/webm" | "audio/webm" | "video/x-matroska"
            | "audio/mpeg" | "audio/mp3" | "audio/ogg" | "audio/flac" | "audio/x-flac" | "audio/wav" | "audio/x-wav"
            | "audio/wave" | "application/ogg"
    );
    if !ok_mime {
        return SupportsMediaType::No;
    }
    let codecs = params.split_once("codecs=").map(|x| x.1.trim_matches(|c| c == '"' || c == '\'' || c == ' ')).unwrap_or("");
    if codecs.is_empty() {
        return SupportsMediaType::Maybe;
    }
    for c in codecs.split(',').map(|c| c.trim().trim_matches('"')) {
        let ok = c.starts_with("avc1") || c.starts_with("avc3") || c.starts_with("av01") || c.starts_with("mp4a")
            || matches!(c, "opus" | "vorbis" | "flac" | "mp3" | "mp4a.40.2" | "mp4a.40.5" | "1");
        if !ok {
            return SupportsMediaType::No;
        }
    }
    SupportsMediaType::Probably
}

// ---- the player ----

#[derive(Default)]
struct State {
    data: Vec<u8>,
    size: Option<u64>,
    eos: bool,
    playing: bool,
    volume: f64,
    muted: bool,
    /// A seek asked for (seconds)
    seek: Option<f64>,
    position: f64,
    duration: Option<f64>,
    ready: bool,
    ended: bool,
    stop: bool,
    /// Bumped at each play, pause and seek: the audio thread starts over
    epoch: u64,
    /// What is being played (its time ranges for buffered())
    store: Option<Arc<Store>>,
}

struct Shared {
    st: Mutex<State>,
    cv: Condvar,
    /// Its number in the log ("media #3"), from 1 (LB7: two YouTube tabs'
    /// lines were mixed in one log)
    num: usize,
    /// Where its loop is (PHASES) and when it last went round (ms since
    /// START): a watcher says when a playing player's loop stands (LB7)
    phase: AtomicUsize,
    beat: AtomicU64,
}

static PLAYERS: AtomicUsize = AtomicUsize::new(0);
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
const PHASES: [&str; 8] = ["at the top", "a seek", "the first picture of a seek", "starting to play", "waiting for data", "showing a picture", "the end of what is held", "sending to the page"];

fn ms_now() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

impl Shared {
    fn at(&self, phase: usize) {
        self.phase.store(phase, Ordering::Relaxed);
        self.beat.store(ms_now(), Ordering::Relaxed);
    }
}

pub struct RxPlayer {
    id: usize,
    sh: Arc<Shared>,
}

impl RxPlayer {
    fn new(events: GenericCallback<PlayerEvent>, video: Option<Arc<Mutex<dyn VideoFrameRenderer>>>) -> Self {
        let num = PLAYERS.fetch_add(1, Ordering::Relaxed) + 1;
        let sh = Arc::new(Shared { st: Mutex::new(State { volume: 1.0, ..Default::default() }), cv: Condvar::new(), num, phase: AtomicUsize::new(0), beat: AtomicU64::new(ms_now()) });
        let s2 = sh.clone();
        // The watcher (LB7): a player that should be playing and whose loop
        // has not gone round for 2 s says where it stands, once a stall
        let s3 = Arc::downgrade(&sh);
        std::thread::Builder::new()
            .name("media-watch".into())
            .spawn(move || {
                let mut said = false;
                loop {
                    std::thread::sleep(Duration::from_millis(500));
                    let Some(sh) = s3.upgrade() else { return };
                    let (playing, stop, pos) = match sh.st.try_lock() {
                        Ok(st) => (st.playing, st.stop, st.position),
                        Err(_) => (true, false, f64::NAN),
                    };
                    if stop {
                        return;
                    }
                    let idle = ms_now().saturating_sub(sh.beat.load(Ordering::Relaxed));
                    if playing && idle >= 2000 {
                        if !said {
                            said = true;
                            crate::say(&format!(
                                "media #{}: the player stands at {pos:.2}: {} for {:.1} s{}",
                                sh.num,
                                PHASES.get(sh.phase.load(Ordering::Relaxed)).unwrap_or(&"?"),
                                idle as f64 / 1000.0,
                                if pos.is_nan() { " (its state is locked)" } else { "" }
                            ));
                        }
                    } else if said && idle < 1000 {
                        said = false;
                        crate::say(&format!("media #{}: the player goes on", sh.num));
                    }
                }
            })
            .ok();
        std::thread::Builder::new()
            .name("media".into())
            .spawn(move || {
                // (2026-12-11, LB6: the PC's log had a seek whose data came
                // and a player that never went on, with nothing said: its
                // end, and a panic in it, are logged now)
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(s2.clone(), events.clone(), video)));
                let at = s2.st.lock().map(|s| s.position).unwrap_or(0.0);
                match r {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => {
                        crate::say(&format!("media #{}: {e}", s2.num));
                        let _ = events.send(PlayerEvent::Error(e));
                    }
                    Err(p) => {
                        let what = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
                        crate::say(&format!("media #{}: the player stopped at {at:.2}: panic: {what}", s2.num));
                        let _ = events.send(PlayerEvent::Error(format!("the player stopped: {what}")));
                    }
                }
            })
            .ok();
        RxPlayer { id: NEXT_ID.fetch_add(1, Ordering::Relaxed), sh }
    }
    fn change(&self, f: impl FnOnce(&mut State)) {
        let mut st = self.sh.st.lock().unwrap();
        f(&mut st);
        self.sh.cv.notify_all();
    }
}

impl Drop for RxPlayer {
    fn drop(&mut self) {
        self.note("closed");
        self.change(|s| s.stop = true);
        let store = self.sh.st.lock().unwrap().store.clone();
        if let Some(store) = store {
            store.wake();
        }
    }
}

impl MediaInstance for RxPlayer {
    fn get_id(&self) -> usize {
        self.id
    }
    fn mute(&self, val: bool) -> Result<(), MediaInstanceError> {
        self.change(|s| s.muted = val);
        Ok(())
    }
    fn suspend(&self) -> Result<(), MediaInstanceError> {
        self.note("suspend (Servo)");
        self.change(|s| {
            s.playing = false;
            s.epoch += 1;
        });
        Ok(())
    }
    fn resume(&self) -> Result<(), MediaInstanceError> {
        Ok(())
    }
}

impl RxPlayer {
    /// What the page asks of an MSE player, in the log (LB6): YouTube's
    /// pause, play and seeks around a stall
    fn note(&self, what: &str) {
        // (one lock at a time: the player's, then the store's)
        let (store, position, playing) = {
            let st = self.sh.st.lock().unwrap();
            (st.store.clone(), st.position, st.playing)
        };
        if let Some(store) = store.filter(|s| s.mse) {
            let held = ranges_text(&store.buffered());
            crate::say(&format!("media #{}: page: {what} (at {position:.2}, {}, held {held})", self.sh.num, if playing { "playing" } else { "paused" }));
        }
    }
}

impl Player for RxPlayer {
    fn play(&self) -> Result<(), PlayerError> {
        self.note("play");
        self.change(|s| {
            if s.ended {
                s.ended = false;
                s.seek = Some(0.0);
            }
            s.playing = true;
            s.epoch += 1;
        });
        Ok(())
    }
    fn pause(&self) -> Result<(), PlayerError> {
        self.note("pause");
        self.change(|s| {
            s.playing = false;
            s.epoch += 1;
        });
        Ok(())
    }
    fn paused(&self) -> bool {
        !self.sh.st.lock().unwrap().playing
    }
    fn can_resume(&self) -> bool {
        true
    }
    fn stop(&self) -> Result<(), PlayerError> {
        self.note("stop");
        self.change(|s| {
            s.playing = false;
            s.epoch += 1;
        });
        Ok(())
    }
    fn seek(&self, time: f64) -> Result<(), PlayerError> {
        self.change(|s| {
            s.seek = Some(time.max(0.0));
            s.ended = false;
            s.epoch += 1;
        });
        Ok(())
    }
    fn seekable(&self) -> Vec<Range<f64>> {
        let st = self.sh.st.lock().unwrap();
        match (st.ready, st.duration) {
            (true, Some(d)) => vec![0.0..d],
            _ => vec![],
        }
    }
    fn set_mute(&self, muted: bool) -> Result<(), PlayerError> {
        self.change(|s| s.muted = muted);
        Ok(())
    }
    fn muted(&self) -> bool {
        self.sh.st.lock().unwrap().muted
    }
    fn set_volume(&self, volume: f64) -> Result<(), PlayerError> {
        self.change(|s| s.volume = volume.clamp(0.0, 1.0));
        Ok(())
    }
    fn volume(&self) -> f64 {
        self.sh.st.lock().unwrap().volume
    }
    fn set_input_size(&self, size: u64) -> Result<(), PlayerError> {
        self.change(|s| s.size = Some(size));
        Ok(())
    }
    fn set_seekable(&self, _seekable: bool) -> Result<(), PlayerError> {
        Ok(())
    }
    fn set_download_buffering_enabled(&self, _enabled: bool) -> Result<(), PlayerError> {
        Ok(())
    }
    fn set_playback_rate(&self, _rate: f64) -> Result<(), PlayerError> {
        Ok(())
    }
    fn playback_rate(&self) -> f64 {
        1.0
    }
    fn push_data(&self, data: Vec<u8>) -> Result<(), PlayerError> {
        self.change(|s| s.data.extend_from_slice(&data));
        Ok(())
    }
    fn end_of_stream(&self) -> Result<(), PlayerError> {
        self.change(|s| s.eos = true);
        Ok(())
    }
    fn buffered(&self) -> Vec<Range<f64>> {
        // (one lock at a time, LB8)
        let (store, ready, duration) = {
            let st = self.sh.st.lock().unwrap();
            (st.store.clone(), st.ready, st.duration)
        };
        if let Some(store) = store.filter(|s| s.mse) {
            return store.buffered().into_iter().map(|(a, b)| a..b).collect();
        }
        match (ready, duration) {
            (true, Some(d)) => vec![0.0..d],
            _ => vec![],
        }
    }
    fn set_stream(&self, _stream: &MediaStreamId, _only_stream: bool) -> Result<(), PlayerError> {
        Err(PlayerError::SetStreamFailed)
    }
    fn render_use_gl(&self) -> bool {
        false
    }
    fn set_audio_track(&self, _stream_index: i32, _enabled: bool) -> Result<(), PlayerError> {
        Ok(())
    }
    fn set_video_track(&self, _stream_index: i32, _enabled: bool) -> Result<(), PlayerError> {
        Ok(())
    }
}

// ---- what a file holds ----

#[derive(Clone, Copy, PartialEq, Debug)]
enum VCodec {
    H264,
    Av1,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum ACodec {
    /// Symphonia's codec type
    Sym(symphonia::core::codecs::CodecType),
    Opus,
}

#[derive(Clone)]
struct Packet {
    /// Presentation time (seconds)
    pts: f64,
    /// How long it lasts (0: until the next)
    dur: f64,
    key: bool,
    data: Vec<u8>,
}

struct VTrack {
    codec: VCodec,
    width: u32,
    height: u32,
    /// H.264: the parameter sets (Annex B), before each key frame
    prefix: Vec<u8>,
    /// H.264 in MP4: the NAL units' length field's size
    nal_len: usize,
    packets: Vec<Packet>,
}

struct ATrack {
    codec: ACodec,
    rate: u32,
    channels: u32,
    extra: Option<Vec<u8>>,
    packets: Vec<Packet>,
}

impl VTrack {
    fn info(&self) -> VTrack {
        VTrack { codec: self.codec, width: self.width, height: self.height, prefix: self.prefix.clone(), nal_len: self.nal_len, packets: Vec::new() }
    }
}

impl ATrack {
    fn info(&self) -> ATrack {
        ATrack { codec: self.codec, rate: self.rate, channels: self.channels, extra: self.extra.clone(), packets: Vec::new() }
    }
}

struct Media {
    format: String,
    duration: f64,
    video: Option<VTrack>,
    audio: Option<ATrack>,
}

fn demux(data: &[u8]) -> Result<Media, String> {
    if data.len() >= 4 && data[0..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        return demux_mkv(data);
    }
    if data.len() >= 8 && &data[4..8] == b"ftyp" {
        if let Ok(m) = demux_mp4(data) {
            return Ok(m);
        }
    }
    demux_audio(data)
}

fn demux_mp4(data: &[u8]) -> Result<Media, String> {
    use mp4::{MediaType, TrackType};
    let mut r = mp4::Mp4Reader::read_header(Cursor::new(data), data.len() as u64).map_err(|e| format!("MP4: {e}"))?;
    let mut video = None;
    let mut audio = None;
    let ids: Vec<u32> = r.tracks().keys().copied().collect();
    for id in ids {
        let (tt, mt, scale, count) = {
            let t = &r.tracks()[&id];
            (t.track_type().ok(), t.media_type().ok(), t.timescale().max(1) as f64, t.sample_count())
        };
        match (tt, mt) {
            (Some(TrackType::Video), Some(MediaType::H264)) if video.is_none() => {
                let t = &r.tracks()[&id];
                let mut prefix = Vec::new();
                if let Ok(sps) = t.sequence_parameter_set() {
                    prefix.extend_from_slice(&[0, 0, 0, 1]);
                    prefix.extend_from_slice(sps);
                }
                if let Ok(pps) = t.picture_parameter_set() {
                    prefix.extend_from_slice(&[0, 0, 0, 1]);
                    prefix.extend_from_slice(pps);
                }
                let nal_len = t.trak.mdia.minf.stbl.stsd.avc1.as_ref().map(|a| a.avcc.length_size_minus_one as usize + 1).unwrap_or(4);
                let (w, h) = (t.width() as u32, t.height() as u32);
                let mut packets = Vec::with_capacity(count as usize);
                for n in 1..=count {
                    if let Ok(Some(s)) = r.read_sample(id, n) {
                        let pts = (s.start_time as i64 + s.rendering_offset as i64) as f64 / scale;
                        packets.push(Packet { pts, dur: s.duration as f64 / scale, key: s.is_sync, data: s.bytes.to_vec() });
                    }
                }
                // (B-frames: times put off by a composition offset that the
                // edit list takes back; the first picture is at 0)
                let first = packets.iter().map(|p| p.pts).fold(f64::INFINITY, f64::min);
                if first.is_finite() && first > 0.0 && first < 1.0 {
                    for p in packets.iter_mut() {
                        p.pts -= first;
                    }
                }
                video = Some(VTrack { codec: VCodec::H264, width: w, height: h, prefix, nal_len, packets });
            }
            (Some(TrackType::Audio), Some(MediaType::AAC)) if audio.is_none() => {
                let t = &r.tracks()[&id];
                let freq = t.sample_freq_index().map(|f| f as u8).unwrap_or(4);
                let chans = t.channel_config().map(|c| c as u8).unwrap_or(2);
                let obj = t.audio_profile().map(|p| p as u8).unwrap_or(2);
                let rates = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
                let rate = rates.get(freq as usize).copied().unwrap_or(44100);
                // The AudioSpecificConfig: object type, frequency index, channels
                let asc = (((obj as u16) << 11) | ((freq as u16) << 7) | ((chans as u16) << 3)).to_be_bytes().to_vec();
                let mut packets = Vec::with_capacity(count as usize);
                for n in 1..=count {
                    if let Ok(Some(s)) = r.read_sample(id, n) {
                        packets.push(Packet { pts: s.start_time as f64 / scale, dur: s.duration as f64 / scale, key: true, data: s.bytes.to_vec() });
                    }
                }
                audio = Some(ATrack {
                    codec: ACodec::Sym(symphonia::core::codecs::CODEC_TYPE_AAC),
                    rate,
                    channels: chans.max(1) as u32,
                    extra: Some(asc),
                    packets,
                });
            }
            _ => {}
        }
    }
    if video.is_none() && audio.is_none() {
        return Err("MP4: no track this browser can play (H.264 video, AAC audio)".into());
    }
    let duration = r.duration().as_secs_f64();
    Ok(Media { format: "mp4".into(), duration, video, audio })
}

fn demux_mkv(data: &[u8]) -> Result<Media, String> {
    use matroska_demuxer::{Frame, MatroskaFile, TrackType};
    let mut f = MatroskaFile::open(Cursor::new(data)).map_err(|e| format!("WebM: {e:?}"))?;
    let scale = f.info().timestamp_scale().get() as f64 / 1e9;
    let duration = f.info().duration().map(|d| d * scale).unwrap_or(0.0);
    let mut vid = None;
    let mut aud = None;
    let mut unsupported = Vec::new();
    for t in f.tracks() {
        let n = t.track_number().get();
        match t.track_type() {
            TrackType::Video if vid.is_none() => match t.codec_id() {
                "V_AV1" => {
                    let v = t.video();
                    vid = Some((n, VTrack {
                        codec: VCodec::Av1,
                        width: v.map(|v| v.pixel_width().get() as u32).unwrap_or(0),
                        height: v.map(|v| v.pixel_height().get() as u32).unwrap_or(0),
                        prefix: Vec::new(),
                        nal_len: 0,
                        packets: Vec::new(),
                    }))
                }
                other => unsupported.push(other.to_string()),
            },
            TrackType::Audio if aud.is_none() => {
                let a = t.audio();
                let rate = a.map(|a| a.sampling_frequency() as u32).unwrap_or(48000);
                let channels = a.map(|a| a.channels().get() as u32).unwrap_or(2);
                let codec = match t.codec_id() {
                    "A_OPUS" => Some(ACodec::Opus),
                    "A_VORBIS" => Some(ACodec::Sym(symphonia::core::codecs::CODEC_TYPE_VORBIS)),
                    "A_FLAC" => Some(ACodec::Sym(symphonia::core::codecs::CODEC_TYPE_FLAC)),
                    "A_AAC" => Some(ACodec::Sym(symphonia::core::codecs::CODEC_TYPE_AAC)),
                    "A_MPEG/L3" => Some(ACodec::Sym(symphonia::core::codecs::CODEC_TYPE_MP3)),
                    other => {
                        unsupported.push(other.to_string());
                        None
                    }
                };
                if let Some(codec) = codec {
                    aud = Some((n, ATrack { codec, rate, channels, extra: t.codec_private().map(|p| p.to_vec()), packets: Vec::new() }));
                }
            }
            _ => {}
        }
    }
    let mut frame = Frame::default();
    while let Ok(true) = f.next_frame(&mut frame) {
        let pts = frame.timestamp as f64 * scale;
        let data = std::mem::take(&mut frame.data);
        if let Some((n, v)) = vid.as_mut() {
            if frame.track == *n {
                v.packets.push(Packet { pts, dur: 0.0, key: frame.is_keyframe.unwrap_or(v.packets.is_empty()), data });
                continue;
            }
        }
        if let Some((n, a)) = aud.as_mut() {
            if frame.track == *n {
                a.packets.push(Packet { pts, dur: 0.0, key: true, data });
            }
        }
    }
    let video = vid.map(|x| x.1);
    let audio = aud.map(|x| x.1);
    if video.is_none() && audio.is_none() {
        return Err(format!("WebM: no track this browser can play yet ({})", unsupported.join(", ")));
    }
    if !unsupported.is_empty() {
        crate::say(&format!("media: not played yet: {}", unsupported.join(", ")));
    }
    let duration = if duration > 0.0 {
        duration
    } else {
        let last = |p: &[Packet]| p.last().map(|p| p.pts).unwrap_or(0.0);
        last(video.as_ref().map(|v| &v.packets[..]).unwrap_or(&[])).max(last(audio.as_ref().map(|a| &a.packets[..]).unwrap_or(&[])))
    };
    Ok(Media { format: "webm".into(), duration, video, audio })
}

/// Audio files: whatever Symphonia reads (MP3, AAC/M4A, FLAC, Ogg Vorbis, WAV)
fn demux_audio(data: &[u8]) -> Result<Media, String> {
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;
    let mss = MediaSourceStream::new(Box::new(Cursor::new(data.to_vec())), Default::default());
    let probed = symphonia::default::get_probe()
        .format(&Hint::new(), mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("not a file this browser plays: {e}"))?;
    let mut fmt = probed.format;
    let track = fmt.default_track().ok_or("no audio track")?.clone();
    let p = &track.codec_params;
    let tb = p.time_base;
    let rate = p.sample_rate.unwrap_or(44100);
    let channels = p.channels.map(|c| c.count() as u32).unwrap_or(2);
    let mut packets = Vec::new();
    while let Ok(pk) = fmt.next_packet() {
        if pk.track_id() != track.id {
            continue;
        }
        let pts = tb.map(|tb| { let t = tb.calc_time(pk.ts()); t.seconds as f64 + t.frac }).unwrap_or(0.0);
        packets.push(Packet { pts, dur: 0.0, key: true, data: pk.buf().to_vec() });
    }
    let duration = match (p.n_frames, tb) {
        (Some(n), Some(tb)) => {
            let t = tb.calc_time(n);
            t.seconds as f64 + t.frac
        }
        _ => packets.last().map(|p| p.pts).unwrap_or(0.0),
    };
    Ok(Media {
        format: "audio".into(),
        duration,
        video: None,
        audio: Some(ATrack { codec: ACodec::Sym(p.codec), rate, channels, extra: p.extra_data.as_ref().map(|e| e.to_vec()), packets }),
    })
}

// ---- video decoding ----

/// A decoded picture, I420 packed (strides w and (w+1)/2): turned into
/// BGRA only when it is shown (2026-12-09: a picture the player skips,
/// being late, costs no conversion; the conversion in bands on several
/// threads)
struct Picture {
    w: usize,
    h: usize,
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

impl Picture {
    fn pack(w: usize, h: usize, y: &[u8], ys: usize, u: &[u8], us: usize, v: &[u8], vs: usize) -> Picture {
        let (cw, ch) = ((w + 1) / 2, (h + 1) / 2);
        let plane = |src: &[u8], stride: usize, pw: usize, ph: usize| {
            let mut out = Vec::with_capacity(pw * ph);
            for r in 0..ph {
                out.extend_from_slice(&src[r * stride..r * stride + pw]);
            }
            out
        };
        Picture { w, h, y: plane(y, ys, w, h), u: plane(u, us, cw, ch), v: plane(v, vs, cw, ch) }
    }

    /// BT.601, limited range, to BGRA
    fn bgra(&self) -> Vec<u8> {
        let (w, h) = (self.w, self.h);
        let mut out = vec![0u8; w * h * 4];
        let bands = if h >= 360 { std::thread::available_parallelism().map(|n| n.get().clamp(1, 4)).unwrap_or(2) } else { 1 };
        // (bands of an even number of rows)
        let per = ((h + bands - 1) / bands + 1) & !1;
        if bands == 1 {
            self.rows(0, &mut out);
        } else {
            std::thread::scope(|sc| {
                for (k, chunk) in out.chunks_mut(per * w * 4).enumerate() {
                    sc.spawn(move || self.rows(k * per, chunk));
                }
            });
        }
        out
    }

    fn rows(&self, row0: usize, out: &mut [u8]) {
        let (w, cw) = (self.w, (self.w + 1) / 2);
        for (r, o) in out.chunks_exact_mut(w * 4).enumerate() {
            let row = row0 + r;
            let yr = &self.y[row * w..row * w + w];
            let ur = &self.u[(row / 2) * cw..(row / 2) * cw + cw];
            let vr = &self.v[(row / 2) * cw..(row / 2) * cw + cw];
            for ((o2, y2), (&uu, &vv)) in o.chunks_mut(8).zip(yr.chunks(2)).zip(ur.iter().zip(vr.iter())) {
                let d = uu as i32 - 128;
                let e = vv as i32 - 128;
                let (rr, gg, bb) = (409 * e + 128, 128 - 100 * d - 208 * e, 516 * d + 128);
                for (px, &yy) in o2.chunks_exact_mut(4).zip(y2) {
                    let c = (yy as i32 - 16) * 298;
                    px[0] = ((c + bb) >> 8).clamp(0, 255) as u8;
                    px[1] = ((c + gg) >> 8).clamp(0, 255) as u8;
                    px[2] = ((c + rr) >> 8).clamp(0, 255) as u8;
                    px[3] = 255;
                }
            }
        }
    }
}

enum VDec {
    H264(openh264::decoder::Decoder, usize, Vec<u8>),
    Av1(Av1Dec),
}

impl VDec {
    fn new(t: &VTrack) -> Result<Self, String> {
        Ok(match t.codec {
            VCodec::H264 => {
                use openh264::decoder::{Decoder, DecoderConfig, Flush};
                // (no flush after each packet: B-frames come out in their
                // order, later)
                let cfg = DecoderConfig::new().flush_after_decode(Flush::NoFlush);
                let d = Decoder::with_api_config(openh264::OpenH264API::from_source(), cfg).map_err(|e| format!("H.264: {e}"))?;
                VDec::H264(d, t.nal_len, t.prefix.clone())
            }
            VCodec::Av1 => VDec::Av1(Av1Dec::new()?),
        })
    }

    /// One packet in, a picture out when there is one
    fn decode(&mut self, p: &Packet) -> Option<Picture> {
        match self {
            VDec::H264(dec, nal_len, prefix) => {
                use openh264::formats::YUVSource;
                // Length-prefixed NAL units to Annex B, the parameter sets
                // before key frames
                let mut annexb = Vec::with_capacity(p.data.len() + prefix.len() + 16);
                if p.key {
                    annexb.extend_from_slice(prefix);
                }
                let d = &p.data;
                let mut i = 0;
                if *nal_len == 0 {
                    // (already Annex B, the parameter sets in it: MSE)
                    annexb.extend_from_slice(d);
                    i = d.len();
                }
                while *nal_len > 0 && i + *nal_len <= d.len() {
                    let mut n = 0usize;
                    for k in 0..*nal_len {
                        n = n << 8 | d[i + k] as usize;
                    }
                    i += *nal_len;
                    if i + n > d.len() {
                        break;
                    }
                    annexb.extend_from_slice(&[0, 0, 0, 1]);
                    annexb.extend_from_slice(&d[i..i + n]);
                    i += n;
                }
                let yuv = dec.decode(&annexb).ok()??;
                let (w, h) = yuv.dimensions();
                let (ys, us, vs) = yuv.strides();
                Some(Picture::pack(w, h, yuv.y(), ys, yuv.u(), us, yuv.v(), vs))
            }
            VDec::Av1(d) => d.decode(&p.data),
        }
    }

    /// The pictures still in the decoder, at the end
    fn flush(&mut self) -> Vec<Picture> {
        use openh264::formats::YUVSource;
        match self {
            VDec::H264(dec, ..) => dec
                .flush_remaining()
                .map(|v| {
                    v.iter()
                        .map(|yuv| {
                            let (w, h) = yuv.dimensions();
                            let (ys, us, vs) = yuv.strides();
                            Picture::pack(w, h, yuv.y(), ys, yuv.u(), us, yuv.v(), vs)
                        })
                        .collect()
                })
                .unwrap_or_default(),
            VDec::Av1(_) => Vec::new(),
        }
    }
}

/// The decoder's thread: pictures in the order they are shown, with their
/// times, from packet `from` (a key frame) on. Decoders give pictures in
/// that order, later than their packets when frames are reordered
/// (B-frames): a picture's time is the earliest of the packets' times not
/// yet given out. Ends when the player stops listening (a seek starts
/// another).
fn decode_video(store: Arc<Store>, from: f64, alive: Arc<AtomicBool>, tx: std::sync::mpsc::SyncSender<(f64, Picture)>) {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    let Some(info) = store.st.lock().unwrap().video.as_ref().map(|v| v.info()) else { return };
    let Ok(mut d) = VDec::new(&info) else { return };
    let mut times: BinaryHeap<Reverse<i64>> = BinaryHeap::new();
    let us = |t: f64| (t * 1e6).round() as i64;
    let live = || alive.load(Ordering::Relaxed);
    let mut cur = store.cursor(true, from);
    while let Some(p) = store.next(true, &mut cur, &live) {
        times.push(Reverse(us(p.pts)));
        if let Some(pic) = d.decode(&p) {
            let t = times.pop().map(|r| r.0).unwrap_or(0) as f64 / 1e6;
            if !live() || tx.send((t, pic)).is_err() {
                return;
            }
        }
    }
    if !live() {
        return;
    }
    for pic in d.flush() {
        let t = times.pop().map(|r| r.0).unwrap_or(0) as f64 / 1e6;
        if tx.send((t, pic)).is_err() {
            return;
        }
    }
}

// AV1 through rav1d's dav1d interface
struct Av1Dec {
    ctx: Option<rav1d::include::dav1d::dav1d::Dav1dContext>,
}

unsafe impl Send for Av1Dec {}

impl Av1Dec {
    fn new() -> Result<Self, String> {
        use rav1d::include::dav1d::dav1d::Dav1dSettings;
        use std::mem::MaybeUninit;
        use std::ptr::NonNull;
        unsafe {
            let mut s = MaybeUninit::<Dav1dSettings>::zeroed();
            rav1d::src::lib::dav1d_default_settings(NonNull::new(s.as_mut_ptr()).unwrap());
            let mut s = s.assume_init();
            s.n_threads = std::thread::available_parallelism().map(|n| n.get().min(8) as i32).unwrap_or(2);
            s.max_frame_delay = 1;
            let mut ctx: Option<rav1d::include::dav1d::dav1d::Dav1dContext> = None;
            let r = rav1d::src::lib::dav1d_open(NonNull::new(&mut ctx), NonNull::new(&mut s));
            if r.0 != 0 || ctx.is_none() {
                return Err(format!("AV1: dav1d_open {}", r.0));
            }
            Ok(Av1Dec { ctx })
        }
    }

    fn decode(&mut self, data: &[u8]) -> Option<Picture> {
        use rav1d::include::dav1d::data::Dav1dData;
        use rav1d::include::dav1d::picture::Dav1dPicture;
        use std::mem::MaybeUninit;
        use std::ptr::NonNull;
        let ctx = self.ctx?;
        unsafe {
            let mut d = MaybeUninit::<Dav1dData>::zeroed().assume_init();
            let buf = rav1d::src::lib::dav1d_data_create(NonNull::new(&mut d), data.len());
            if buf.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len());
            let mut out = None;
            loop {
                let r = rav1d::src::lib::dav1d_send_data(Some(ctx), NonNull::new(&mut d));
                let mut pic = MaybeUninit::<Dav1dPicture>::zeroed().assume_init();
                let g = rav1d::src::lib::dav1d_get_picture(Some(ctx), NonNull::new(&mut pic));
                if g.0 == 0 {
                    out = picture_of(&pic).or(out);
                    rav1d::src::lib::dav1d_picture_unref(NonNull::new(&mut pic));
                }
                // EAGAIN from send: a picture was waiting; send again
                if r.0 == 0 || d.sz == 0 || r.0 != -11 {
                    break;
                }
            }
            if d.sz > 0 {
                rav1d::src::lib::dav1d_data_unref(NonNull::new(&mut d));
            }
            out
        }
    }
}

unsafe fn picture_of(pic: &rav1d::include::dav1d::picture::Dav1dPicture) -> Option<Picture> {
    let (w, h) = (pic.p.w as usize, pic.p.h as usize);
    if pic.p.bpc != 8 || w == 0 || h == 0 {
        return None;
    }
    let y = pic.data[0]?.as_ptr() as *const u8;
    let u = pic.data[1]?.as_ptr() as *const u8;
    let v = pic.data[2]?.as_ptr() as *const u8;
    let (ys, cs) = (pic.stride[0] as usize, pic.stride[1] as usize);
    let ch = (h + 1) / 2;
    let ys_ = std::slice::from_raw_parts(y, ys * h);
    let us_ = std::slice::from_raw_parts(u, cs * ch);
    let vs_ = std::slice::from_raw_parts(v, cs * ch);
    Some(Picture::pack(w, h, ys_, ys, us_, cs, vs_, cs))
}

impl Drop for Av1Dec {
    fn drop(&mut self) {
        if self.ctx.is_some() {
            unsafe { rav1d::src::lib::dav1d_close(std::ptr::NonNull::new(&mut self.ctx)) };
        }
    }
}

struct Frame(Arc<Vec<u8>>);
impl Buffer for Frame {
    fn to_vec(&self) -> Option<VideoFrameData> {
        Some(VideoFrameData::Raw(self.0.clone()))
    }
}

fn show(video: &Option<Arc<Mutex<dyn VideoFrameRenderer>>>, events: &GenericCallback<PlayerEvent>, p: Picture) {
    if let Some(r) = video {
        if let Some(f) = VideoFrame::new(p.w as i32, p.h as i32, Arc::new(Frame(Arc::new(p.bgra())))) {
            r.lock().unwrap().render(f);
            let _ = events.send(PlayerEvent::VideoFrameUpdated);
        }
    }
}

// ---- audio ----

enum ADec {
    Sym(Box<dyn symphonia::core::codecs::Decoder>),
    Opus(opus_decoder::OpusDecoder, usize),
}

impl ADec {
    fn new(t: &ATrack) -> Result<Self, String> {
        match t.codec {
            ACodec::Opus => {
                let ch = t.channels.clamp(1, 2) as usize;
                Ok(ADec::Opus(opus_decoder::OpusDecoder::new(48000, ch).map_err(|e| format!("Opus: {e:?}"))?, ch))
            }
            ACodec::Sym(c) => {
                use symphonia::core::audio::{Channels, Layout};
                use symphonia::core::codecs::{CodecParameters, DecoderOptions};
                let mut p = CodecParameters::new();
                p.for_codec(c).with_sample_rate(t.rate);
                p.with_channels(if t.channels == 1 { Layout::Mono.into_channels() } else { Channels::FRONT_LEFT | Channels::FRONT_RIGHT });
                if let Some(e) = &t.extra {
                    p.with_extra_data(e.clone().into_boxed_slice());
                }
                symphonia::default::get_codecs().make(&p, &DecoderOptions::default()).map(ADec::Sym).map_err(|e| format!("audio: {e}"))
            }
        }
    }

    /// The packet's samples: interleaved 16-bit, at rate() and channels()
    fn decode(&mut self, p: &Packet, out: &mut Vec<i16>) -> (u32, u32) {
        out.clear();
        match self {
            ADec::Opus(d, ch) => {
                let ch = *ch;
                let mut buf = vec![0i16; d.max_frame_size_per_channel() * ch];
                if let Ok(n) = d.decode(&p.data, &mut buf, false) {
                    out.extend_from_slice(&buf[..n * ch]);
                }
                (48000, ch as u32)
            }
            ADec::Sym(d) => {
                use symphonia::core::audio::SampleBuffer;
                let pk = symphonia::core::formats::Packet::new_from_slice(0, 0, 0, &p.data);
                match d.decode(&pk) {
                    Ok(buf) => {
                        let spec = *buf.spec();
                        let mut sb = SampleBuffer::<i16>::new(buf.capacity() as u64, spec);
                        sb.copy_interleaved_ref(buf);
                        out.extend_from_slice(sb.samples());
                        (spec.rate, spec.channels.count() as u32)
                    }
                    Err(_) => (0, 0),
                }
            }
        }
    }
}

#[repr(C)]
struct RxSound {
    ch: u32,
    rate: u32,
    channels: u32,
    credit: usize,
}

extern "C" {
    fn rx_sound_open(s: *mut RxSound, rate: u32, channels: u32) -> i32;
    fn rx_sound_write(s: *mut RxSound, samples: *const i16, frames: usize) -> isize;
    fn rx_sound_close(s: *mut RxSound);
}

/// The audio from position on, while the epoch is the same
fn play_audio(sh: Arc<Shared>, store: Arc<Store>, from: f64, epoch: u64) {
    let Some(info) = store.st.lock().unwrap().audio.as_ref().map(|a| a.info()) else { return };
    let Ok(mut dec) = ADec::new(&info) else { return };
    let mut snd = RxSound { ch: 0, rate: 0, channels: 0, credit: 0 };
    let mut open: Option<(u32, u32)> = None;
    let mut pcm = Vec::new();
    let live = || {
        let st = sh.st.lock().unwrap();
        st.epoch == epoch && st.playing && !st.stop
    };
    let mut cur = store.cursor(false, from - 0.02);
    while let Some(p) = store.next(false, &mut cur, &live) {
        let vol = {
            let st = sh.st.lock().unwrap();
            if st.muted { 0.0 } else { st.volume }
        };
        if !live() {
            break;
        }
        let p = &p;
        let (rate, ch) = dec.decode(p, &mut pcm);
        if rate == 0 || pcm.is_empty() {
            continue;
        }
        if open != Some((rate, ch)) {
            if open.is_some() {
                unsafe { rx_sound_close(&mut snd) };
            }
            if unsafe { rx_sound_open(&mut snd, rate, ch.min(2)) } != 0 {
                crate::say("media: no sound service");
                return;
            }
            open = Some((rate, ch));
        }
        if ch > 2 {
            // (more channels: the first two)
            let frames = pcm.len() / ch as usize;
            let mut st = Vec::with_capacity(frames * 2);
            for f in 0..frames {
                st.push(pcm[f * ch as usize]);
                st.push(pcm[f * ch as usize + 1]);
            }
            pcm = st;
        }
        if vol < 0.999 {
            let k = (vol * vol * 65536.0) as i32;
            for s in pcm.iter_mut() {
                *s = ((*s as i32 * k) >> 16) as i16;
            }
        }
        let chn = ch.min(2) as usize;
        unsafe { rx_sound_write(&mut snd, pcm.as_ptr(), pcm.len() / chn) };
    }
    if open.is_some() {
        unsafe { rx_sound_close(&mut snd) };
    }
}

// ---- the player's thread ----

fn run(sh: Arc<Shared>, events: GenericCallback<PlayerEvent>, video: Option<Arc<Mutex<dyn VideoFrameRenderer>>>) -> Result<(), String> {
    // Servo holds the data back until the player asks for it
    let _ = events.send(PlayerEvent::NeedData);
    // All of it first (no streaming yet)
    let data = {
        let mut st = sh.st.lock().unwrap();
        loop {
            if st.stop {
                return Ok(());
            }
            let complete = st.eos || st.size.is_some_and(|n| n > 0 && st.data.len() as u64 >= n);
            if complete {
                break;
            }
            st = sh.cv.wait(st).unwrap();
        }
        std::mem::take(&mut st.data)
    };
    let store = if let Some(id) = data.strip_prefix(b"RXMSE:") {
        // Media Source Extensions: the page's script feeds a store (below)
        let id = String::from_utf8_lossy(id).trim().to_string();
        let src = mse_source(&id).ok_or_else(|| format!("MSE: no source {id}"))?;
        crate::say(&format!("media #{}: MSE source {id}", sh.num));
        src.store.player.store(sh.num, Ordering::Relaxed);
        src.store.clone()
    } else {
        let t0 = Instant::now();
        let media = demux(&data)?;
        crate::say(&format!(
            "media: {} {:.1} s, video {:?}, audio {:?} (read in {} ms)",
            media.format,
            media.duration,
            media.video.as_ref().map(|v| (v.codec, v.width, v.height, v.packets.len())),
            media.audio.as_ref().map(|a| (a.codec, a.rate, a.channels, a.packets.len())),
            t0.elapsed().as_millis()
        ));
        Arc::new(Store::from_media(media))
    };
    drop(data);
    sh.st.lock().unwrap().store = Some(store.clone());
    // What there is: the tracks known (MSE: their init segments came)
    let (format, w, h, vt, at) = loop {
        {
            let st = store.st.lock().unwrap();
            if st.ready() {
                break (
                    st.format.clone(),
                    st.video.as_ref().map(|v| v.width).unwrap_or(0),
                    st.video.as_ref().map(|v| v.height).unwrap_or(0),
                    st.video.iter().map(|v| format!("{:?}", v.codec)).collect::<Vec<_>>(),
                    st.audio.iter().map(|a| format!("{:?}", a.codec)).collect::<Vec<_>>(),
                );
            }
        }
        if sh.st.lock().unwrap().stop {
            return Ok(());
        }
        store.wait(Duration::from_millis(100));
    };
    let dur_of = |d: Option<f64>| d.filter(|d| d.is_finite() && *d > 0.0).map(Duration::from_secs_f64);
    let mut duration = store.duration();
    let _ = events.send(PlayerEvent::MetadataUpdated(Metadata {
        duration: dur_of(duration),
        width: w,
        height: h,
        format,
        is_seekable: true,
        video_tracks: vt,
        audio_tracks: at,
        is_live: false,
        title: None,
    }));
    let _ = events.send(PlayerEvent::DurationChanged(dur_of(duration)));
    {
        let mut st = sh.st.lock().unwrap();
        st.duration = duration;
        st.ready = true;
    }
    let mut pending: Option<(f64, Picture)> = None;
    let mut alive = Arc::new(AtomicBool::new(true));
    // A decoder from the key frame at or before t
    let start = |t: f64, alive: &mut Arc<AtomicBool>| -> Option<Receiver<(f64, Picture)>> {
        alive.store(false, Ordering::Relaxed);
        *alive = Arc::new(AtomicBool::new(true));
        if store.st.lock().unwrap().video.is_none() {
            return None;
        }
        let (tx, rx) = sync_channel(4);
        let (s2, a2) = (store.clone(), alive.clone());
        std::thread::Builder::new().name("media-video".into()).spawn(move || decode_video(s2, t, a2, tx)).ok()?;
        Some(rx)
    };
    // The first picture
    let mut frames = start(0.0, &mut alive);
    if let Some(pic) = catch_up(&frames, &mut pending, 0.0, true) {
        show(&video, &events, pic);
    }
    let _ = events.send(PlayerEvent::StateChanged(PlaybackState::Paused));

    let mut position = 0.0f64;
    let mut epoch_seen = u64::MAX;
    let mut started: Option<(Instant, f64)> = None;
    let mut last_report = Instant::now();
    let mut need_pic = false;
    // (the log, 2026-12-09: stalls and what is drawn, to see YouTube's)
    let mut waiting_since: Option<Instant> = None;
    let mut last_still = Instant::now();
    let mut stats = Stats::default();
    // (MSE, 2026-12-17) what the page was last told: the data for the
    // current place held (Playing or Paused) or not (Buffering)
    let mut ready_told: Option<bool> = Some(true);
    loop {
        sh.at(0);
        let (playing, seek, epoch, stop) = {
            let mut st = sh.st.lock().unwrap();
            if !st.playing && st.seek.is_none() && st.epoch == epoch_seen && !st.stop {
                st = sh.cv.wait_timeout(st, Duration::from_millis(250)).unwrap().0;
            }
            (st.playing, st.seek.take(), st.epoch, st.stop)
        };
        if stop {
            alive.store(false, Ordering::Relaxed);
            return Ok(());
        }
        // (MSE: the page may set the length at any time)
        let d = store.duration();
        if d != duration {
            duration = d;
            sh.st.lock().unwrap().duration = d;
            let _ = events.send(PlayerEvent::DurationChanged(dur_of(d)));
        }
        let end = duration.filter(|d| d.is_finite()).unwrap_or(f64::INFINITY);
        if let Some(t) = seek {
            sh.at(1);
            position = t.min(end);
            if store.mse {
                crate::say(&format!("media #{}: seek to {position:.2}: held {}", sh.num, ranges_text(&store.buffered())));
            }
            stats = Stats::default();
            // From the key frame before, the picture at t
            pending = None;
            frames = start(position, &mut alive);
            // (MSE: a page appends the data for the new place after
            // 'seeking': the seek is done now, its picture shown when it
            // comes, below. Waiting here for it held the player up to 5 s
            // a seek, and YouTube seeks again when it sees no progress)
            if !store.mse || store.held_until(position) > position {
                sh.at(2);
                if let Some(pic) = catch_up(&frames, &mut pending, position, true) {
                    show(&video, &events, pic);
                }
            } else {
                need_pic = true;
            }
            let _ = events.send(PlayerEvent::SeekDone(position));
            sh.st.lock().unwrap().position = position;
            epoch_seen = u64::MAX;
            started = None;
            continue;
        }
        if epoch != epoch_seen {
            sh.at(3);
            epoch_seen = epoch;
            if playing {
                started = Some((Instant::now(), position));
                if store.st.lock().unwrap().audio.is_some() {
                    let (sh2, s2, ep) = (sh.clone(), store.clone(), epoch);
                    std::thread::Builder::new().name("media-audio".into()).spawn(move || play_audio(sh2, s2, position, ep)).ok();
                }
                let _ = events.send(PlayerEvent::StateChanged(PlaybackState::Playing));
            } else {
                started = None;
                let _ = events.send(PlayerEvent::StateChanged(PlaybackState::Paused));
            }
            ready_told = Some(true);
        }
        // (MSE, 2026-12-17) Whether the data for the current place is
        // held, told to the page as other browsers do: Buffering lowers
        // its readyState (the 'waiting' event), Playing or Paused raises it
        // again ('canplay', 'playing'). YouTube's player goes by these;
        // without them it took a seek's wait for a stall, paused, and after
        // 18 s threw the player away and made a new one, over and over
        if store.mse {
            let have = store.ended() || store.held_until(position) > position + 0.02;
            if ready_told != Some(have) {
                ready_told = Some(have);
                let st = if !have {
                    PlaybackState::Buffering
                } else if playing {
                    PlaybackState::Playing
                } else {
                    PlaybackState::Paused
                };
                crate::say(&format!("media #{}: {} at {position:.2}", sh.num, if have { "can play" } else { "no data" }));
                let _ = events.send(PlayerEvent::StateChanged(st));
            }
        }
        // The picture of a seek whose data came later
        if need_pic {
            if let Some(pic) = catch_up(&frames, &mut pending, position, false) {
                show(&video, &events, pic);
                need_pic = false;
            }
        }
        let Some((t0, p0)) = started else { continue };
        let now = p0 + t0.elapsed().as_secs_f64();
        if let Some(w) = waiting_since.filter(|_| !(store.mse && !store.ended() && now >= store.held_until(position) - 0.02)) {
            crate::say(&format!("media #{}: data came after {} ms; playing from {position:.2}", sh.num, w.elapsed().as_millis()));
            waiting_since = None;
        }
        // (MSE: the time waits where the data has not come yet)
        if store.mse && !store.ended() && now >= store.held_until(position) - 0.02 {
            // A small gap is stepped over, as other browsers do: after a
            // seek the audio a page appends often starts a little after the
            // video, and the time held in both with it (2026-12-09: the time
            // stood there, YouTube's spinner, until YouTube seeked again)
            if let Some(next) = store.next_held(position).filter(|n| *n > position && *n - position <= 1.5) {
                position = next;
                started = Some((Instant::now(), next));
                sh.st.lock().unwrap().position = position;
                let _ = events.send(PlayerEvent::PositionChanged(position));
                continue;
            }
            if waiting_since.is_none() {
                waiting_since = Some(Instant::now());
                last_still = Instant::now();
                crate::say(&format!("media #{}: waiting at {position:.2} for data: held {}", sh.num, ranges_text(&store.buffered())));
            } else if last_still.elapsed() >= Duration::from_secs(3) {
                last_still = Instant::now();
                crate::say(&format!(
                    "media #{}: still waiting at {position:.2} ({} s): held {}, held from here to {:.2}", sh.num,
                    waiting_since.map(|w| w.elapsed().as_secs()).unwrap_or(0),
                    ranges_text(&store.buffered()),
                    store.held_until(position)
                ));
            }
            started = Some((Instant::now(), position));
            sh.at(4);
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        position = now;
        // The newest picture due
        let before = Instant::now();
        sh.at(5);
        if let Some(pic) = catch_up_counted(&frames, &mut pending, position, &mut stats) {
            show(&video, &events, pic);
            stats.shown += 1;
            stats.show_ms += before.elapsed().as_secs_f64() * 1000.0;
        }
        if stats.since.elapsed() >= Duration::from_secs(5) {
            let secs = stats.since.elapsed().as_secs_f64();
            if stats.shown + stats.skipped > 0 {
                crate::say(&format!(
                    "media #{}: last {secs:.0} s at {position:.1}: {} pictures shown, {} skipped (late), {:.1} ms a picture to show", sh.num,
                    stats.shown,
                    stats.skipped,
                    if stats.shown > 0 { stats.show_ms / stats.shown as f64 } else { 0.0 }
                ));
            }
            stats = Stats::default();
        }
        if last_report.elapsed() > Duration::from_millis(250) {
            sh.at(7);
            last_report = Instant::now();
            let _ = events.send(PlayerEvent::PositionChanged(position.min(end)));
            sh.st.lock().unwrap().position = position;
        }
        let last = if store.mse { store.held_until(position).min(end) } else { end };
        if position >= last && (!store.mse || store.ended()) {
            sh.at(6);
            // (LB7: the player pausing itself is said, as the page's pause is)
            if store.mse {
                crate::say(&format!("media #{}: the end at {last:.2} (the page said there is no more): paused", sh.num));
            }
            let _ = events.send(PlayerEvent::PositionChanged(last));
            let _ = events.send(PlayerEvent::EndOfStream);
            let mut st = sh.st.lock().unwrap();
            st.playing = false;
            st.ended = true;
            st.epoch += 1;
            drop(st);
            started = None;
            position = last;
            continue;
        }
        // Until the next picture is due (at most 10 ms: pause and seek)
        let wait = pending.as_ref().map(|p| (p.0 - position).clamp(0.002, 0.01)).unwrap_or(0.005);
        std::thread::sleep(Duration::from_secs_f64(wait));
    }
}

/// What the log says every 5 s of playing
struct Stats {
    since: Instant,
    shown: u32,
    skipped: u32,
    show_ms: f64,
}

impl Default for Stats {
    fn default() -> Self {
        Stats { since: Instant::now(), shown: 0, skipped: 0, show_ms: 0.0 }
    }
}

/// catch_up, counting the pictures passed over because they came late
fn catch_up_counted(frames: &Option<Receiver<(f64, Picture)>>, pending: &mut Option<(f64, Picture)>, at: f64, stats: &mut Stats) -> Option<Picture> {
    let Some(rx) = frames else { return None };
    let mut newest = None;
    loop {
        if pending.is_none() {
            match rx.try_recv() {
                Ok(p) => *pending = Some(p),
                Err(_) => break,
            }
        }
        match pending.take() {
            Some((t, pic)) if t <= at + 0.001 => {
                if newest.is_some() {
                    stats.skipped += 1;
                }
                newest = Some(pic);
            }
            other => {
                *pending = other;
                break;
            }
        }
    }
    newest
}

/// The newest picture whose time has come (`at`), from the decoder; the
/// first one after it kept for later. With `wait`, waits for the decoder
/// (a seek, the first picture)
fn catch_up(frames: &Option<Receiver<(f64, Picture)>>, pending: &mut Option<(f64, Picture)>, at: f64, wait: bool) -> Option<Picture> {
    let rx = frames.as_ref()?;
    let mut due = None;
    loop {
        let next = match pending.take() {
            Some(p) => Some(p),
            None if wait => rx.recv_timeout(Duration::from_secs(5)).ok(),
            None => rx.try_recv().ok(),
        };
        let Some((t, pic)) = next else { break };
        if t <= at + 0.001 {
            due = Some(pic);
        } else {
            *pending = Some((t, pic));
            break;
        }
    }
    due
}

// ---- the packets being played ----

/// A file's packets, all there from the start; or those a page feeds in
/// (Media Source Extensions, below), arriving while it plays
#[derive(Default)]
struct StoreState {
    format: String,
    video: Option<VTrack>,
    audio: Option<ATrack>,
    duration: Option<f64>,
    /// No more to come (MSE: endOfStream())
    ended: bool,
    /// Bumped when packets go in before the end or are taken out: readers
    /// find their place again
    gen: u64,
    /// MSE: the tracks the page added (each waits for its init segment),
    /// and the time ranges held
    want_video: bool,
    want_audio: bool,
    vranges: Vec<(f64, f64)>,
    aranges: Vec<(f64, f64)>,
}

impl StoreState {
    fn ready(&self) -> bool {
        (!self.want_video || self.video.is_some()) && (!self.want_audio || self.audio.is_some()) && (self.video.is_some() || self.audio.is_some())
    }

    fn list(&self, video: bool) -> Option<&Vec<Packet>> {
        if video {
            self.video.as_ref().map(|v| &v.packets)
        } else {
            self.audio.as_ref().map(|a| &a.packets)
        }
    }
}

pub struct Store {
    st: Mutex<StoreState>,
    cv: Condvar,
    mse: bool,
    /// The player playing it (its number in the log; 0 until one does)
    player: AtomicUsize,
}

/// A reader's place in a track
struct Cur {
    idx: usize,
    gen: u64,
    /// The time it started from, and the last packet's time given out
    target: f64,
    last: Option<f64>,
}

impl Store {
    fn from_media(m: Media) -> Store {
        let st = StoreState { format: m.format, video: m.video, audio: m.audio, duration: Some(m.duration), ended: true, ..Default::default() };
        Store { st: Mutex::new(st), cv: Condvar::new(), mse: false, player: AtomicUsize::new(0) }
    }

    fn new_mse() -> Store {
        Store { st: Mutex::new(StoreState { format: "mse".into(), ..Default::default() }), cv: Condvar::new(), mse: true, player: AtomicUsize::new(0) }
    }

    fn wake(&self) {
        self.cv.notify_all();
    }

    fn wait(&self, d: Duration) {
        let g = self.st.lock().unwrap();
        let _ = self.cv.wait_timeout(g, d);
    }

    fn duration(&self) -> Option<f64> {
        self.st.lock().unwrap().duration
    }

    fn ended(&self) -> bool {
        self.st.lock().unwrap().ended
    }

    /// Where reading from time t starts: video at the key frame before it,
    /// audio at it
    fn start_idx(l: &[Packet], video: bool, t: f64) -> usize {
        if video {
            // The key frame before t, if the packets from it to t are all
            // there (MSE: after a seek, the data before may end long
            // before t; decoding from there made the picture come late)
            if let Some(k) = l.iter().rposition(|p| p.key && p.pts <= t + 0.001) {
                let mut last = l[k].pts;
                let mut whole = true;
                for p in &l[k + 1..] {
                    if p.pts > t + 0.5 {
                        break;
                    }
                    if p.pts - last > 1.0 {
                        whole = false;
                        break;
                    }
                    last = last.max(p.pts);
                }
                if whole && t - last < 1.0 {
                    return k;
                }
            }
            // Else a key frame just after it; else what comes next (the
            // page's append for it)
            l.iter().position(|p| p.key && p.pts >= t - 0.001 && p.pts <= t + 1.5).unwrap_or(l.len())
        } else {
            l.iter().position(|p| p.pts >= t).unwrap_or(l.len())
        }
    }

    fn cursor(&self, video: bool, t: f64) -> Cur {
        let st = self.st.lock().unwrap();
        let idx = st.list(video).map(|l| Self::start_idx(l, video, t)).unwrap_or(0);
        Cur { idx, gen: st.gen, target: t, last: None }
    }

    /// The next packet, waiting for it (MSE); None at the end, or when the
    /// reader is no longer wanted
    fn next(&self, video: bool, c: &mut Cur, live: &dyn Fn() -> bool) -> Option<Packet> {
        // (LB8: live() is never asked with the store's lock held. The audio
        // reader's live() takes the player's lock, and the page's thread
        // takes the player's lock then the store's (buffered, the log's
        // notes): the two waited for each other for good, the page and its
        // tab stuck, as the PC's YouTube seeks were)
        loop {
            if !live() {
                return None;
            }
            let st = self.st.lock().unwrap();
            if st.gen != c.gen {
                c.gen = st.gen;
                if let Some(l) = st.list(video) {
                    c.idx = match c.last {
                        // (after the packet given out last; else the next key frame)
                        Some(last) => l
                            .iter()
                            .position(|p| (p.pts - last).abs() < 1e-6)
                            .map(|i| i + 1)
                            .unwrap_or_else(|| l.iter().position(|p| (!video || p.key) && p.pts > last).unwrap_or(l.len())),
                        None => Self::start_idx(l, video, c.target),
                    };
                }
            }
            if let Some(p) = st.list(video).and_then(|l| l.get(c.idx)) {
                c.idx += 1;
                c.last = Some(p.pts);
                return Some(p.clone());
            }
            if st.ended && !self.mse {
                return None;
            }
            if st.ended && st.list(video).is_none_or(|l| c.idx >= l.len()) {
                return None;
            }
            drop(self.cv.wait_timeout(st, Duration::from_millis(100)).unwrap().0);
        }
    }

    /// MSE: the time held in both tracks
    fn buffered(&self) -> Vec<(f64, f64)> {
        let st = self.st.lock().unwrap();
        match (st.video.is_some(), st.audio.is_some()) {
            (true, true) => intersect(&st.vranges, &st.aranges),
            (true, false) => st.vranges.clone(),
            (false, true) => st.aranges.clone(),
            _ => Vec::new(),
        }
    }

    /// MSE: the end of the time held from t on (t itself if none)
    fn held_until(&self, t: f64) -> f64 {
        self.buffered().iter().find(|r| r.0 - 0.25 <= t && t < r.1).map(|r| r.1).unwrap_or(t)
    }

    /// MSE: where the next time held starts after t
    fn next_held(&self, t: f64) -> Option<f64> {
        self.buffered().iter().map(|r| r.0).filter(|s| *s > t).fold(None, |m: Option<f64>, s| Some(m.map_or(s, |m| m.min(s))))
    }
}

/// The appends' log (2026-12-10): per source buffer, the pieces and bytes
/// since the last line; a line at most every 2 s, or at once when what is
/// held gains a gap (YouTube appends hundreds of 16 KB pieces a second)
fn log_append(player: usize, idx: &str, video: bool, bytes: usize, held: &[(f64, f64)]) {
    struct Acc {
        idx: String,
        video: bool,
        pieces: u32,
        bytes: usize,
        last: Instant,
        ranges: usize,
    }
    static ACC: Mutex<Vec<Acc>> = Mutex::new(Vec::new());
    let mut acc = ACC.lock().unwrap();
    let i = match acc.iter().position(|a| a.idx == idx && a.video == video) {
        Some(i) => i,
        None => {
            acc.push(Acc { idx: idx.to_string(), video, pieces: 0, bytes: 0, last: Instant::now() - Duration::from_secs(10), ranges: 0 });
            acc.len() - 1
        }
    };
    let a = &mut acc[i];
    a.pieces += 1;
    a.bytes += bytes;
    if a.last.elapsed() >= Duration::from_secs(2) || held.len() > a.ranges.max(1) {
        crate::say(&format!(
            "media #{player}: {} {} pieces ({} KB) appended: held {}",
            if video { "video" } else { "audio" },
            a.pieces,
            a.bytes / 1024,
            ranges_text(held)
        ));
        a.pieces = 0;
        a.bytes = 0;
        a.last = Instant::now();
    }
    a.ranges = held.len();
}

/// Time ranges for the log ("0.0-12.4 30.0-41.2"; 2026-12-09)
fn ranges_text(r: &[(f64, f64)]) -> String {
    if r.is_empty() {
        return "none".into();
    }
    let parts: Vec<String> = r.iter().map(|(a, b)| format!("{a:.1}-{b:.1}")).collect();
    parts.join(" ")
}

/// A track's packets as time ranges (gaps under 0.25 s closed)
fn ranges_of(l: &[Packet]) -> Vec<(f64, f64)> {
    let mut iv: Vec<(f64, f64)> = l.iter().map(|p| (p.pts, p.pts + if p.dur > 0.0 { p.dur } else { 0.04 })).collect();
    iv.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (a, b) in iv {
        match out.last_mut() {
            Some(last) if a <= last.1 + 0.25 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

fn intersect(a: &[(f64, f64)], b: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for x in a {
        for y in b {
            let (s, e) = (x.0.max(y.0), x.1.min(y.1));
            if e > s {
                out.push((s, e));
            }
        }
    }
    out
}

// ---- Media Source Extensions (W5b, 2026-12-08) ----
//
// YouTube and most video sites play through MSE: the page fetches pieces
// of the video itself and appends them to a SourceBuffer. Servo 0.8 has
// none, so the browser puts its own into each page (MSE_SHIM, in
// JavaScript): MediaSource, SourceBuffer and friends, which hand what is
// appended to the browser in console messages ("\u{1}rxmse ..."; the
// embedder reads them, mse_message below) and get the time ranges held
// back by a script the browser runs in the page. A MediaSource's object
// URL is a blob holding "RXMSE:" and its id: the media element fetches
// it as usual and the player (run) plays from the source's store.
// Fragmented MP4 only (H.264 video, AAC audio): isTypeSupported() says
// no to WebM, VP9 and AV1, so sites pick that.

pub struct MseSource {
    store: Arc<Store>,
    bufs: Mutex<Vec<SourceBuf>>,
}

#[derive(Default)]
struct SourceBuf {
    idx: u32,
    video: bool,
    /// Bytes of a box not complete yet
    pending: Vec<u8>,
    /// From the init segment
    timescale: u32,
    trex: (u32, u32, u32),
    nal_len: usize,
    prefix: Vec<u8>,
    /// The edit list's start (composition offset), in seconds
    shift: f64,
    inited: bool,
}

static SOURCES: LazyLock<Mutex<HashMap<String, Arc<MseSource>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn mse_source(id: &str) -> Option<Arc<MseSource>> {
    SOURCES.lock().unwrap().get(id).cloned()
}

/// A message from a page's MSE (its console): None if it is not one;
/// else the script to run in the page in answer (empty: none)
pub fn mse_message(msg: &str) -> Option<String> {
    let rest = msg.strip_prefix("\u{1}rxmse ")?;
    let mut it = rest.splitn(6, ' ');
    let op = it.next().unwrap_or("");
    let sid: String = it.next().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let src = || mse_source(&sid);
    let reply = |idx: &str, seq: &str, ranges: &[(f64, f64)], err: &str| {
        let r: Vec<String> = ranges.iter().map(|(a, b)| format!("[{a:.6},{b:.6}]")).collect();
        let idx: String = idx.chars().filter(|c| c.is_ascii_digit()).collect();
        let seq: String = seq.chars().filter(|c| c.is_ascii_digit()).collect();
        format!(
            "window.__rxmse_reply && window.__rxmse_reply('{sid}', {}, {}, [{}], '{}')",
            if idx.is_empty() { "0" } else { &idx },
            if seq.is_empty() { "0" } else { &seq },
            r.join(","),
            err.replace(['\'', '\\', '\n'], " ")
        )
    };
    match op {
        "open" => {
            let s = Arc::new(MseSource { store: Arc::new(Store::new_mse()), bufs: Mutex::new(Vec::new()) });
            SOURCES.lock().unwrap().insert(sid.clone(), s);
            Some(String::new())
        }
        "close" => {
            if let Some(s) = SOURCES.lock().unwrap().remove(&sid) {
                let mut st = s.store.st.lock().unwrap();
                st.ended = true;
                drop(st);
                s.store.wake();
            }
            Some(String::new())
        }
        "add" => {
            let idx = it.next().unwrap_or("0");
            let mime = it.next().unwrap_or("");
            if let Some(s) = src() {
                let video = mime.starts_with("video/");
                let mut st = s.store.st.lock().unwrap();
                if video {
                    st.want_video = true;
                } else {
                    st.want_audio = true;
                }
                drop(st);
                s.bufs.lock().unwrap().push(SourceBuf { idx: idx.parse().unwrap_or(0), video, ..Default::default() });
            }
            Some(String::new())
        }
        "append" => {
            let (idx, seq, off, b64) = (it.next().unwrap_or("0"), it.next().unwrap_or("0"), it.next().unwrap_or("0"), it.next().unwrap_or(""));
            let Some(s) = src() else { return Some(reply(idx, seq, &[], "no such MediaSource")) };
            let data = base64_decode(b64);
            let i: u32 = idx.parse().unwrap_or(0);
            let off: f64 = off.parse().unwrap_or(0.0);
            let mut bufs = s.bufs.lock().unwrap();
            let Some(b) = bufs.iter_mut().find(|b| b.idx == i) else { return Some(reply(idx, seq, &[], "no such SourceBuffer")) };
            let err = match b.append(&s.store, &data, if off.is_finite() { off } else { 0.0 }) {
                Ok(()) => String::new(),
                Err(e) => {
                    crate::say(&format!("media: MSE: {e}"));
                    e
                }
            };
            let st = s.store.st.lock().unwrap();
            let r = if b.video { st.vranges.clone() } else { st.aranges.clone() };
            log_append(s.store.player.load(Ordering::Relaxed), idx, b.video, data.len(), &r);
            Some(reply(idx, seq, &r, &err))
        }
        "remove" => {
            let (idx, seq, a, z) = (it.next().unwrap_or("0"), it.next().unwrap_or("0"), it.next().unwrap_or("0"), it.next().unwrap_or("0"));
            let Some(s) = src() else { return Some(reply(idx, seq, &[], "")) };
            let i: u32 = idx.parse().unwrap_or(0);
            let (a, z): (f64, f64) = (a.parse().unwrap_or(0.0), z.trim().parse().unwrap_or(f64::INFINITY));
            let video = s.bufs.lock().unwrap().iter().find(|b| b.idx == i).map(|b| b.video).unwrap_or(false);
            let mut st = s.store.st.lock().unwrap();
            let list = if video { st.video.as_mut().map(|v| &mut v.packets) } else { st.audio.as_mut().map(|a| &mut a.packets) };
            if let Some(l) = list {
                let n = l.len();
                l.retain(|p| !(p.pts >= a && p.pts < z));
                if l.len() != n {
                    let r = ranges_of(l);
                    if video {
                        st.vranges = r;
                    } else {
                        st.aranges = r;
                    }
                    st.gen += 1;
                }
            }
            let r = if video { st.vranges.clone() } else { st.aranges.clone() };
            drop(st);
            s.store.wake();
            crate::say(&format!("media: remove {} {a:.1}-{z:.1}: held {}", if video { "video" } else { "audio" }, ranges_text(&r)));
            Some(reply(idx, seq, &r, ""))
        }
        "abort" => {
            let i: u32 = it.next().unwrap_or("0").parse().unwrap_or(0);
            if let Some(s) = src() {
                if let Some(b) = s.bufs.lock().unwrap().iter_mut().find(|b| b.idx == i) {
                    b.pending.clear();
                }
            }
            Some(String::new())
        }
        "duration" => {
            let d: f64 = it.next().unwrap_or("").trim().parse().unwrap_or(f64::NAN);
            if let Some(s) = src() {
                s.store.st.lock().unwrap().duration = if d.is_finite() && d > 0.0 { Some(d) } else { None };
                s.store.wake();
            }
            Some(String::new())
        }
        "eos" => {
            if let Some(s) = src() {
                s.store.st.lock().unwrap().ended = true;
                s.store.wake();
            }
            Some(String::new())
        }
        _ => Some(String::new()),
    }
}

fn base64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut n) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        } as u32;
        acc = acc << 6 | v;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((acc >> n) as u8);
        }
    }
    out
}

fn be32(d: &[u8], i: usize) -> u32 {
    d.get(i..i + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}

fn be64(d: &[u8], i: usize) -> u64 {
    (be32(d, i) as u64) << 32 | be32(d, i + 4) as u64
}

/// The boxes in d: (start, size, type); only whole ones
fn mp4_boxes(d: &[u8]) -> Vec<(usize, usize, [u8; 4])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 8 <= d.len() {
        let mut size = be32(d, i) as usize;
        let t = [d[i + 4], d[i + 5], d[i + 6], d[i + 7]];
        if size == 1 {
            if i + 16 > d.len() {
                break;
            }
            size = be64(d, i + 8) as usize;
        } else if size == 0 {
            size = d.len() - i;
        }
        if size < 8 || i + size > d.len() {
            break;
        }
        out.push((i, size, t));
        i += size;
    }
    out
}

/// A box's body by its path of types (the first of each)
fn mp4_find<'a>(d: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    let (first, rest) = path.split_first()?;
    let (s, n, _) = mp4_boxes(d).into_iter().find(|b| &b.2 == *first)?;
    let body = &d[s + 8..s + n];
    if rest.is_empty() {
        Some(body)
    } else {
        mp4_find(body, rest)
    }
}

impl SourceBuf {
    fn append(&mut self, store: &Store, data: &[u8], offset: f64) -> Result<(), String> {
        self.pending.extend_from_slice(data);
        let buf = std::mem::take(&mut self.pending);
        let boxes = mp4_boxes(&buf);
        let mut used = 0;
        let mut k = 0;
        while k < boxes.len() {
            let (s, n, t) = boxes[k];
            match &t {
                b"moov" => {
                    self.init(store, &buf[s..s + n])?;
                    used = s + n;
                }
                b"moof" => {
                    // (with its mdat; wait for it)
                    let Some(&(ms, mn, mt)) = boxes.get(k + 1) else { break };
                    if &mt != b"mdat" {
                        used = s + n;
                        k += 1;
                        continue;
                    }
                    self.media(store, &buf[s..ms + mn], n, offset)?;
                    used = ms + mn;
                    k += 1;
                }
                _ => used = s + n,
            }
            k += 1;
        }
        self.pending = buf[used..].to_vec();
        if self.pending.len() > 64 << 20 {
            self.pending.clear();
            return Err("MSE: not MP4 that this browser reads".into());
        }
        Ok(())
    }

    /// An init segment: the track's codec, its time scale and defaults
    fn init(&mut self, store: &Store, moov: &[u8]) -> Result<(), String> {
        use mp4::{MediaType, TrackType};
        let mut init = Vec::with_capacity(moov.len() + 24);
        init.extend_from_slice(&[0, 0, 0, 24, b'f', b't', b'y', b'p', b'i', b's', b'o', b'5', 0, 0, 0, 0, b'i', b's', b'o', b'5', b'd', b'a', b's', b'h']);
        init.extend_from_slice(moov);
        let r = mp4::Mp4Reader::read_header(Cursor::new(&init[..]), init.len() as u64).map_err(|e| format!("MSE init: {e}"))?;
        let body = &moov[8..];
        if let Some(trex) = mp4_find(body, &[b"mvex", b"trex"]) {
            self.trex = (be32(trex, 12), be32(trex, 16), be32(trex, 20));
        }
        // (the edit list: the composition offset taken back)
        self.shift = 0.0;
        let elst = mp4_find(body, &[b"trak", b"edts", b"elst"]);
        let mut st = store.st.lock().unwrap();
        for t in r.tracks().values() {
            let scale = t.timescale().max(1);
            match (t.track_type().ok(), t.media_type().ok()) {
                (Some(TrackType::Video), Some(MediaType::H264)) if self.video => {
                    let mut prefix = Vec::new();
                    if let Ok(sps) = t.sequence_parameter_set() {
                        prefix.extend_from_slice(&[0, 0, 0, 1]);
                        prefix.extend_from_slice(sps);
                    }
                    if let Ok(pps) = t.picture_parameter_set() {
                        prefix.extend_from_slice(&[0, 0, 0, 1]);
                        prefix.extend_from_slice(pps);
                    }
                    self.prefix = prefix;
                    self.nal_len = t.trak.mdia.minf.stbl.stsd.avc1.as_ref().map(|a| a.avcc.length_size_minus_one as usize + 1).unwrap_or(4);
                    self.timescale = scale;
                    let (w, h) = (t.width() as u32, t.height() as u32);
                    match st.video.as_mut() {
                        Some(v) => {
                            v.width = w;
                            v.height = h;
                        }
                        None => st.video = Some(VTrack { codec: VCodec::H264, width: w, height: h, prefix: Vec::new(), nal_len: 0, packets: Vec::new() }),
                    }
                    self.inited = true;
                }
                (Some(TrackType::Audio), Some(MediaType::AAC)) if !self.video => {
                    let freq = t.sample_freq_index().map(|f| f as u8).unwrap_or(4);
                    let chans = t.channel_config().map(|c| c as u8).unwrap_or(2);
                    let obj = t.audio_profile().map(|p| p as u8).unwrap_or(2);
                    let rates = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
                    let rate = rates.get(freq as usize).copied().unwrap_or(44100);
                    let asc = (((obj as u16) << 11) | ((freq as u16) << 7) | ((chans as u16) << 3)).to_be_bytes().to_vec();
                    self.timescale = scale;
                    if st.audio.is_none() {
                        st.audio = Some(ATrack {
                            codec: ACodec::Sym(symphonia::core::codecs::CODEC_TYPE_AAC),
                            rate,
                            channels: chans.max(1) as u32,
                            extra: Some(asc),
                            packets: Vec::new(),
                        });
                    }
                    self.inited = true;
                }
                _ => {}
            }
        }
        if let Some(e) = elst {
            // (version, flags, count, then segment_duration, media_time)
            let v1 = e.first() == Some(&1);
            let mt = if v1 { be64(e, 16) as i64 } else { be32(e, 12) as i32 as i64 };
            if mt > 0 && self.timescale > 0 {
                self.shift = mt as f64 / self.timescale as f64;
            }
        }
        drop(st);
        store.wake();
        if self.inited {
            Ok(())
        } else {
            Err("MSE: an init segment without H.264 video or AAC audio".into())
        }
    }

    /// A media segment (moof and mdat): its samples into the store
    fn media(&mut self, store: &Store, seg: &[u8], moof_len: usize, offset: f64) -> Result<(), String> {
        if !self.inited {
            return Err("MSE: a media segment before the init segment".into());
        }
        let moof = &seg[8..moof_len];
        let scale = self.timescale.max(1) as f64;
        let mut packets = Vec::new();
        for (ts, tn, tt) in mp4_boxes(moof) {
            if &tt != b"traf" {
                continue;
            }
            let traf = &moof[ts + 8..ts + tn];
            let (mut dur0, mut size0, mut flags0) = self.trex;
            let mut base = 0usize;
            if let Some(h) = mp4_find(traf, &[b"tfhd"]) {
                let fl = be32(h, 0) & 0xFFFFFF;
                let mut i = 8;
                if fl & 1 != 0 {
                    base = be64(h, i) as usize;
                    i += 8;
                }
                if fl & 2 != 0 {
                    i += 4;
                }
                if fl & 8 != 0 {
                    dur0 = be32(h, i);
                    i += 4;
                }
                if fl & 0x10 != 0 {
                    size0 = be32(h, i);
                    i += 4;
                }
                if fl & 0x20 != 0 {
                    flags0 = be32(h, i);
                }
                if fl & 1 != 0 {
                    // (an absolute offset: not in a segment on its own)
                    base = 0;
                }
            }
            let mut dts: u64 = match mp4_find(traf, &[b"tfdt"]) {
                Some(t) if t.first() == Some(&1) => be64(t, 4),
                Some(t) => be32(t, 4) as u64,
                None => 0,
            };
            // (data follows the moof, in the mdat, if no offset says where)
            let mut pos = moof_len + 8;
            for (rs, rn, rt) in mp4_boxes(traf) {
                if &rt != b"trun" {
                    continue;
                }
                let r = &traf[rs + 8..rs + rn];
                let v = r[0];
                let fl = be32(r, 0) & 0xFFFFFF;
                let count = be32(r, 4) as usize;
                let mut i = 8;
                if fl & 1 != 0 {
                    pos = (base as i64 + be32(r, i) as i32 as i64).max(0) as usize;
                    i += 4;
                }
                let mut first_flags = None;
                if fl & 4 != 0 {
                    first_flags = Some(be32(r, i));
                    i += 4;
                }
                for n in 0..count {
                    let dur = if fl & 0x100 != 0 { let x = be32(r, i); i += 4; x } else { dur0 };
                    let size = if fl & 0x200 != 0 { let x = be32(r, i); i += 4; x } else { size0 } as usize;
                    let flags = if fl & 0x400 != 0 { let x = be32(r, i); i += 4; x } else if n == 0 { first_flags.unwrap_or(flags0) } else { flags0 };
                    let flags = if n == 0 { first_flags.unwrap_or(flags) } else { flags };
                    let cto: i64 = if fl & 0x800 != 0 {
                        let x = be32(r, i);
                        i += 4;
                        if v == 0 { x as i64 } else { x as i32 as i64 }
                    } else {
                        0
                    };
                    let Some(data) = seg.get(pos..pos + size) else { break };
                    pos += size;
                    let pts = (dts as i64 + cto) as f64 / scale - self.shift + offset;
                    dts += dur as u64;
                    let key = !self.video || flags & 0x0001_0000 == 0;
                    let data = if self.video { self.annexb(data, key) } else { data.to_vec() };
                    packets.push(Packet { pts, dur: dur as f64 / scale, key, data });
                }
            }
        }
        if packets.is_empty() {
            return Ok(());
        }
        let a = packets.iter().map(|p| p.pts).fold(f64::INFINITY, f64::min);
        let z = packets.iter().map(|p| p.pts + p.dur).fold(f64::NEG_INFINITY, f64::max);
        let mut st = store.st.lock().unwrap();
        st.ended = false;
        let video = self.video;
        let list = if video { st.video.as_mut().map(|v| &mut v.packets) } else { st.audio.as_mut().map(|a| &mut a.packets) };
        let Some(l) = list else { return Ok(()) };
        // What the segment covers replaces what was there; it goes in
        // before the first key frame after its start
        let n = l.len();
        l.retain(|p| !(p.pts >= a - 0.001 && p.pts < z - 0.001));
        let at = l.iter().position(|p| (!video || p.key) && p.pts >= a).unwrap_or(l.len());
        let moved = at < l.len() || l.len() != n;
        l.splice(at..at, packets);
        let r = ranges_of(l);
        if video {
            st.vranges = r;
        } else {
            st.aranges = r;
        }
        if moved {
            st.gen += 1;
        }
        drop(st);
        store.wake();
        Ok(())
    }

    /// Length-prefixed NAL units to Annex B, the parameter sets before key
    /// frames
    fn annexb(&self, d: &[u8], key: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(d.len() + self.prefix.len() + 16);
        if key {
            out.extend_from_slice(&self.prefix);
        }
        let nl = self.nal_len.max(1);
        let mut i = 0;
        while i + nl <= d.len() {
            let mut n = 0usize;
            for k in 0..nl {
                n = n << 8 | d[i + k] as usize;
            }
            i += nl;
            if i + n > d.len() {
                break;
            }
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(&d[i..i + n]);
            i += n;
        }
        out
    }
}

/// The page's side of MSE, put into every page before its scripts
pub const MSE_SHIM: &str = include_str!("mse.js");
