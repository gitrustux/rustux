// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! music: Rustica's Music player, an app that comes with the system
//! (2026-12-10, AP2; org.rustica.music): the songs in `~/Music` (MP3,
//! AAC/M4A, FLAC, Ogg Vorbis, WAV; decoded by Symphonia, as the browser's
//! audio is), by title, artist and album from their tags, searched;
//! play, pause, seek, the next and the one before, shuffle and repeat, its
//! own volume; files opened from Files play too. Its permissions are
//! `audio` (/svc/sound) and `files:music`.
//!
//! `music [FILE...]` plays the files given (Files' Open with). At start it
//! prints one line ("music: 12 songs"); each song played is logged
//! ("music: playing TITLE").

use rustica_ui::ui::{Column, Row};
use rustica_ui::{Control, Icon, Ui};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTagKey};
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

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

const KINDS: [&str; 8] = ["mp3", "m4a", "aac", "mp4", "flac", "ogg", "oga", "wav"];

#[derive(Clone)]
struct Song {
    path: PathBuf,
    title: String,
    artist: String,
    album: String,
    track: u32,
    secs: f64,
}

fn probe(path: &Path) -> Result<symphonia::core::probe::ProbeResult, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mss = MediaSourceStream::new(Box::new(f), Default::default());
    let mut hint = Hint::new();
    if let Some(x) = path.extension().and_then(|x| x.to_str()) {
        hint.with_extension(x);
    }
    symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions { enable_gapless: true, ..Default::default() }, &MetadataOptions::default())
        .map_err(|e| format!("not a song this plays: {e}"))
}

fn open_format(path: &Path) -> Result<Box<dyn FormatReader>, String> {
    probe(path).map(|p| p.format)
}

/// Its tags and length (the file name if it has no title)
fn read_song(path: &Path) -> Option<Song> {
    let mut probed = probe(path).ok()?;
    let mut s = Song {
        path: path.to_path_buf(),
        title: path.file_stem()?.to_string_lossy().replace('_', " "),
        artist: String::new(),
        album: String::new(),
        track: 0,
        secs: 0.0,
    };
    // The tags: those found before the stream (an MP3's ID3) and the
    // stream's own (FLAC's, Ogg's, MP4's)
    let mut tags = Vec::new();
    if let Some(m) = probed.metadata.get() {
        if let Some(rev) = m.current() {
            tags.extend(rev.tags().iter().cloned());
        }
    }
    let fmt = &mut probed.format;
    if let Some(rev) = fmt.metadata().current() {
        tags.extend(rev.tags().iter().cloned());
    }
    {
        for t in &tags {
            let v = t.value.to_string();
            match t.std_key {
                Some(StandardTagKey::TrackTitle) if !v.is_empty() => s.title = v,
                Some(StandardTagKey::Artist) | Some(StandardTagKey::AlbumArtist) if s.artist.is_empty() => s.artist = v,
                Some(StandardTagKey::Album) => s.album = v,
                Some(StandardTagKey::TrackNumber) => s.track = v.split('/').next().and_then(|n| n.trim().parse().ok()).unwrap_or(0),
                _ => {}
            }
        }
    }
    let track = fmt.default_track()?;
    let p = &track.codec_params;
    if let (Some(n), Some(tb)) = (p.n_frames, p.time_base) {
        let t = tb.calc_time(n);
        s.secs = t.seconds as f64 + t.frac;
    }
    Some(s)
}

/// The songs under a folder (not following links), in no order
fn scan(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() && depth < 8 {
            scan(&p, out, depth + 1);
        } else if t.is_file() && p.extension().and_then(|x| x.to_str()).is_some_and(|x| KINDS.contains(&x.to_ascii_lowercase().as_str())) {
            out.push(p);
        }
    }
}

// ---- playing: a thread of its own ----

enum Cmd {
    Play(PathBuf),
    Pause(bool),
    Seek(f64),
    Volume(f32),
    Stop,
}

#[derive(Default, Clone)]
struct PlayState {
    pos: f64,
    len: f64,
    playing: bool,
    paused: bool,
    /// The song ended by itself (the player moves on)
    ended: bool,
    error: Option<String>,
}

fn player(rx: Receiver<Cmd>, st: Arc<Mutex<PlayState>>, waker: Option<rustica_ui::rustica_window::Waker>) {
    let wake = || {
        if let Some(w) = &waker {
            w.wake();
        }
    };
    let mut volume = 1.0f32;
    let mut next: Option<Cmd> = None;
    loop {
        let cmd = match next.take() {
            Some(c) => c,
            None => match rx.recv() {
                Ok(c) => c,
                Err(_) => return,
            },
        };
        let path = match cmd {
            Cmd::Play(p) => p,
            Cmd::Volume(v) => {
                volume = v;
                continue;
            }
            _ => continue,
        };
        let mut fmt = match open_format(&path) {
            Ok(f) => f,
            Err(e) => {
                *st.lock().unwrap() = PlayState { error: Some(e), ended: true, ..Default::default() };
                wake();
                continue;
            }
        };
        let Some(track) = fmt.default_track().cloned() else { continue };
        let p = &track.codec_params;
        let len = match (p.n_frames, p.time_base) {
            (Some(n), Some(tb)) => {
                let t = tb.calc_time(n);
                t.seconds as f64 + t.frac
            }
            _ => 0.0,
        };
        let tb = p.time_base;
        let mut dec = match symphonia::default::get_codecs().make(p, &DecoderOptions::default()) {
            Ok(d) => d,
            Err(e) => {
                *st.lock().unwrap() = PlayState { error: Some(format!("cannot decode it: {e}")), ended: true, ..Default::default() };
                wake();
                continue;
            }
        };
        *st.lock().unwrap() = PlayState { pos: 0.0, len, playing: true, ..Default::default() };
        wake();
        let mut snd = RxSound { ch: 0, rate: 0, channels: 0, credit: 0 };
        let mut open: Option<(u32, u32)> = None;
        let mut paused = false;
        let mut last_wake = std::time::Instant::now();
        let ended = 'play: loop {
            // Commands between packets (or while paused, waiting for one)
            loop {
                let c = if paused {
                    match rx.recv() {
                        Ok(c) => c,
                        Err(_) => return,
                    }
                } else {
                    match rx.try_recv() {
                        Ok(c) => c,
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return,
                    }
                };
                match c {
                    Cmd::Pause(on) => {
                        paused = on;
                        st.lock().unwrap().paused = on;
                        wake();
                    }
                    Cmd::Volume(v) => volume = v,
                    Cmd::Seek(t) => {
                        let to = SeekTo::Time { time: Time::new(t.max(0.0) as u64, t.max(0.0).fract()), track_id: Some(track.id) };
                        if fmt.seek(SeekMode::Coarse, to).is_ok() {
                            dec.reset();
                            st.lock().unwrap().pos = t.max(0.0);
                        }
                    }
                    Cmd::Stop => break 'play false,
                    c @ Cmd::Play(_) => {
                        next = Some(c);
                        break 'play false;
                    }
                }
            }
            let pk = match fmt.next_packet() {
                Ok(pk) => pk,
                Err(_) => break true, // the end
            };
            if pk.track_id() != track.id {
                continue;
            }
            let pts = tb.map(|tb| {
                let t = tb.calc_time(pk.ts());
                t.seconds as f64 + t.frac
            });
            let Ok(buf) = dec.decode(&pk) else { continue };
            let spec = *buf.spec();
            let ch = spec.channels.count().clamp(1, 8) as u32;
            let mut sb = SampleBuffer::<i16>::new(buf.capacity() as u64, spec);
            sb.copy_interleaved_ref(buf);
            // At most two channels: the first two (stereo) or one
            let out_ch = ch.min(2);
            let mut pcm: Vec<i16> = sb.samples().chunks_exact(ch as usize).flat_map(|f| f[..out_ch as usize].to_vec()).collect();
            if volume < 0.999 {
                for v in pcm.iter_mut() {
                    *v = (*v as f32 * volume) as i16;
                }
            }
            if open != Some((spec.rate, out_ch)) {
                if open.is_some() {
                    unsafe { rx_sound_close(&mut snd) };
                }
                if unsafe { rx_sound_open(&mut snd, spec.rate, out_ch) } != 0 {
                    st.lock().unwrap().error = Some("no sound service".into());
                    break false;
                }
                open = Some((spec.rate, out_ch));
            }
            unsafe { rx_sound_write(&mut snd, pcm.as_ptr(), pcm.len() / out_ch as usize) };
            if let Some(t) = pts {
                st.lock().unwrap().pos = t;
            }
            if last_wake.elapsed() >= Duration::from_millis(250) {
                last_wake = std::time::Instant::now();
                wake();
            }
        };
        if open.is_some() {
            unsafe { rx_sound_close(&mut snd) };
        }
        let mut s = st.lock().unwrap();
        s.playing = false;
        s.paused = false;
        s.ended = ended;
        drop(s);
        wake();
    }
}

fn mmss(t: f64) -> String {
    let s = t.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[derive(PartialEq, Clone, Copy)]
enum Repeat {
    Off,
    All,
    One,
}

struct App {
    songs: Vec<Song>,
    scanning: Option<Arc<Mutex<Option<Vec<Song>>>>>,
    search: String,
    selected: Option<usize>,
    /// What is played: indexes into songs, in order, and where in it
    queue: Vec<usize>,
    at: Option<usize>,
    shuffle: bool,
    repeat: Repeat,
    volume: i32,
    tx: Option<Sender<Cmd>>,
    st: Arc<Mutex<PlayState>>,
    seek_to: Option<f64>,
    status: String,
}

impl App {
    fn send(&self, c: Cmd) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(c);
        }
    }

    fn shown(&self) -> Vec<usize> {
        let q = self.search.to_lowercase();
        let mut v: Vec<usize> = (0..self.songs.len())
            .filter(|&i| {
                let s = &self.songs[i];
                q.is_empty() || s.title.to_lowercase().contains(&q) || s.artist.to_lowercase().contains(&q) || s.album.to_lowercase().contains(&q)
            })
            .collect();
        v.sort_by(|&a, &b| {
            let (x, y) = (&self.songs[a], &self.songs[b]);
            (x.artist.to_lowercase(), x.album.to_lowercase(), x.track, x.title.to_lowercase()).cmp(&(y.artist.to_lowercase(), y.album.to_lowercase(), y.track, y.title.to_lowercase()))
        });
        v
    }

    fn play_at(&mut self, k: usize) {
        let Some(&i) = self.queue.get(k) else { return };
        self.at = Some(k);
        let s = &self.songs[i];
        println!("music: playing {}", s.title);
        self.send(Cmd::Play(s.path.clone()));
        self.status.clear();
    }

    /// Play the list shown, from song i
    fn play_list(&mut self, list: Vec<usize>, i: usize) {
        let mut q = list;
        let start = q.iter().position(|&x| x == i).unwrap_or(0);
        if self.shuffle {
            let first = q.remove(start);
            shuffle(&mut q);
            q.insert(0, first);
            self.queue = q;
            self.play_at(0);
        } else {
            self.queue = q;
            self.play_at(start);
        }
    }

    fn step(&mut self, d: isize) {
        let Some(k) = self.at else { return };
        let n = self.queue.len() as isize;
        let mut j = k as isize + d;
        if j >= n || j < 0 {
            if self.repeat == Repeat::Off && d > 0 {
                self.at = None;
                self.send(Cmd::Stop);
                return;
            }
            j = j.rem_euclid(n.max(1));
        }
        self.play_at(j as usize);
    }

    fn frame(&mut self, ui: &mut Ui, ctl: &mut Control) {
        let st = self.st.lock().unwrap().clone();
        // Library scanned in the background
        let scanned = self.scanning.as_ref().map(|slot| slot.lock().unwrap().take());
        if let Some(got) = scanned {
            if let Some(v) = got {
                // (the songs already listed keep their places: the queue
                // points at them)
                for s in v {
                    if !self.songs.iter().any(|x| x.path == s.path) {
                        self.songs.push(s);
                    }
                }
                println!("music: {} song{}", self.songs.len(), if self.songs.len() == 1 { "" } else { "s" });
                self.scanning = None;
            } else {
                ctl.wake_after = Some(Duration::from_millis(300));
            }
        }
        if st.ended && self.at.is_some() {
            self.st.lock().unwrap().ended = false;
            if let Some(e) = &st.error {
                self.status = e.clone();
            }
            if self.repeat == Repeat::One {
                let k = self.at.unwrap();
                self.play_at(k);
            } else {
                self.step(1);
            }
        }
        let mut toggle = false;
        for k in std::mem::take(&mut ui.input.keys) {
            use rustica_ui::ui::keys;
            if k.ctrl() && k.usage == 0x14 {
                ctl.quit = true;
            } else if k.ctrl() && k.usage == 0x09 {
                ui.set_focus("search");
            } else if k.usage == keys::SPACE && !ui.has_focus("search") {
                toggle = true;
            } else if k.ctrl() && k.usage == keys::RIGHT {
                self.step(1);
            } else if k.ctrl() && k.usage == keys::LEFT {
                self.step(-1);
            } else {
                ui.input.keys.push(k);
            }
        }
        ui.row(|ui| {
            ui.label("Search:");
            let w = ui.u(240.0);
            ui.text_field("search", &mut self.search, w);
            if self.scanning.is_some() {
                ui.dim_label("Looking through Music…");
            } else {
                ui.dim_label(&format!("{} songs in Music", self.songs.len()));
            }
            if ui.button("Look again") && self.scanning.is_none() {
                self.scanning = Some(start_scan(Vec::new()));
            }
        });
        let shown = self.shown();
        let playing = self.at.and_then(|k| self.queue.get(k).copied());
        let rows: Vec<Row> = shown
            .iter()
            .map(|&i| {
                let s = &self.songs[i];
                let mark = if Some(i) == playing { "▶ " } else { "" };
                Row { icon: Icon::None, cells: vec![format!("{mark}{}", s.title), s.artist.clone(), s.album.clone(), if s.secs > 0.0 { mmss(s.secs) } else { String::new() }] }
            })
            .collect();
        let cols = [
            Column { title: "Title", width: 0.0, right: false },
            Column { title: "Artist", width: 160.0, right: false },
            Column { title: "Album", width: 160.0, right: false },
            Column { title: "Length", width: 60.0, right: true },
        ];
        let h = ui.remaining_height() - ui.row_h() * 3.0 - ui.u(20.0);
        let r = ui.table("songs", &cols, &rows, &mut self.selected, h.max(ui.u(100.0)));
        if let Some(a) = r.activated {
            if let Some(&i) = shown.get(a) {
                self.play_list(shown.clone(), i);
            }
        }
        if self.songs.is_empty() && self.scanning.is_none() {
            ui.dim_label("No songs in Music yet: put MP3, M4A, FLAC, Ogg or WAV files in your Music folder.");
        }
        // Now playing, and the controls
        ui.separator();
        let now = playing.map(|i| self.songs[i].clone());
        ui.row(|ui| {
            match &now {
                Some(s) => {
                    ui.label(&s.title);
                    if !s.artist.is_empty() {
                        ui.dim_label(&format!("{}{}", s.artist, if s.album.is_empty() { String::new() } else { format!(" — {}", s.album) }));
                    }
                }
                None => ui.dim_label("Nothing playing: double-click a song (or press Enter on it)"),
            }
            if !self.status.is_empty() {
                ui.dim_label(&self.status);
            }
        });
        let len = if st.len > 0.0 { st.len } else { now.as_ref().map(|s| s.secs).unwrap_or(0.0) };
        ui.row(|ui| {
            if ui.button("Previous") {
                self.step(-1);
            }
            let label = if st.playing && !st.paused { "Pause" } else { "Play" };
            if ui.primary_button(label) {
                toggle = true;
            }
            if ui.button("Next") {
                self.step(1);
            }
            ui.dim_label(&mmss(self.seek_to.unwrap_or(st.pos)));
            let w = ui.u(180.0);
            let mut pos = (self.seek_to.unwrap_or(st.pos) * 10.0) as i32;
            let max = (len * 10.0).max(1.0) as i32;
            if ui.slider("pos", &mut pos, 0, max, w) {
                self.seek_to = Some(pos as f64 / 10.0);
            } else if let Some(t) = self.seek_to.take() {
                // let go: seek there
                self.send(Cmd::Seek(t));
            }
            ui.dim_label(&mmss(len));
            ui.dim_label("Volume");
            let w = ui.u(70.0);
            if ui.slider("vol", &mut self.volume, 0, 100, w) {
                self.send(Cmd::Volume(self.volume as f32 / 100.0));
            }
            if ui.checkbox(&mut self.shuffle, "Shuffle") && self.shuffle {
                if let Some(k) = self.at {
                    let cur = self.queue[k];
                    let mut rest: Vec<usize> = self.queue.iter().copied().filter(|&x| x != cur).collect();
                    shuffle(&mut rest);
                    rest.insert(0, cur);
                    self.queue = rest;
                    self.at = Some(0);
                }
            }
            let rl = match self.repeat {
                Repeat::Off => "Repeat off",
                Repeat::All => "Repeat all",
                Repeat::One => "Repeat one",
            };
            if ui.button(rl) {
                self.repeat = match self.repeat {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                };
            }
        });
        if toggle {
            if st.playing {
                self.send(Cmd::Pause(!st.paused));
            } else if let Some(sel) = self.selected.and_then(|s| shown.get(s).copied()) {
                self.play_list(shown.clone(), sel);
            } else if let Some(&first) = shown.first() {
                self.play_list(shown.clone(), first);
            }
        }
        if st.playing && !st.paused {
            ctl.wake_after = Some(ctl.wake_after.map_or(Duration::from_millis(500), |w| w.min(Duration::from_millis(500))));
        }
    }
}

/// A shuffle from the clock's nanoseconds (no randomness crate)
fn shuffle(v: &mut [usize]) {
    let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1;
    for i in (1..v.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.swap(i, (x % (i as u64 + 1)) as usize);
    }
}

fn start_scan(extra: Vec<PathBuf>) -> Arc<Mutex<Option<Vec<Song>>>> {
    let slot = Arc::new(Mutex::new(None));
    let s2 = slot.clone();
    std::thread::spawn(move || {
        let mut paths = Vec::new();
        let music = PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Music");
        scan(&music, &mut paths, 0);
        paths.extend(extra);
        let songs: Vec<Song> = paths.iter().filter_map(|p| read_song(p)).collect();
        *s2.lock().unwrap() = Some(songs);
    });
    slot
}

fn main() {
    let files: Vec<PathBuf> = std::env::args().skip(1).filter(|a| !a.starts_with('-')).map(PathBuf::from).collect();
    let given: Vec<Song> = files.iter().filter_map(|p| read_song(p)).collect();
    let st = Arc::new(Mutex::new(PlayState::default()));
    let mut app = App {
        songs: given.clone(),
        scanning: Some(start_scan(Vec::new())),
        search: String::new(),
        selected: None,
        queue: Vec::new(),
        at: None,
        shuffle: false,
        repeat: Repeat::Off,
        volume: 100,
        tx: None,
        st: st.clone(),
        seek_to: None,
        status: String::new(),
    };
    if !given.is_empty() {
        app.queue = (0..given.len()).collect();
    }
    let mut started = false;
    let r = rustica_ui::run("Music", 900, 520, None, |ui, ctl| {
        if !started {
            started = true;
            let (tx, rx) = channel();
            let st2 = st.clone();
            let waker = ctl.waker.clone();
            std::thread::spawn(move || player(rx, st2, waker));
            app.tx = Some(tx);
            if !app.queue.is_empty() {
                app.play_at(0);
            }
        }
        app.frame(ui, ctl)
    });
    if let Err(e) = r {
        eprintln!("music: {e}");
        std::process::exit(1);
    }
}
