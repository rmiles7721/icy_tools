//! TAP+ audio - TERMinator's BBS multimedia protocol (deadmodemsociety.com/terminator), the
//! audio half, as RGTerm plays it.  Commands come in OSC 800 strings:
//!
//! ```text
//!   ESC ] 800 ; cache ; <http(s) URL> ; <file name> ESC \     download ahead of time
//!   ESC ] 800 ; play ; <file> ; <loop 0|1> [; <channel 0-3>] ESC \
//!   ESC ] 800 ; queue ; <file> ; <channel> [; <gap seconds>] ESC \   play next (playlists)
//!   ESC ] 800 ; stop [; <channel>] ESC \         (no channel = every channel)
//!   ESC ] 800 ; stopall ESC \
//!   ESC ] 800 ; pause [; <channel>] ESC \   /   resume [; <channel>]
//!   ESC ] 800 ; volume ; <0-100> [; <channel>] ESC \
//!   ESC ] 800 ; fade ; <target 0-100> ; <ms> [; <channel>] ESC \   (to 0 = stop)
//!   ESC ] 800 ; seek ; <ms> [; <channel>] ESC \                    (not supported: ignored)
//! ```
//!
//! Files are downloaded into a `tapplus` folder inside the BBS's cache folder (50 MB per
//! file at most, http/https only, plain file names only) and played through IcyTerm's
//! SyncTERM audio mixer: TAP+ channels 0-3 are mixer channels [`FIRST_CHANNEL`]..+3 and each
//! file gets a patch slot from [`FIRST_SLOT`]..=[`LAST_SLOT`].  WAV, MP3, OGG Vorbis/Opus and
//! FLAC play; pictures, video, tracker music and the visualizer are ignored.

use std::{
    collections::{HashMap, HashSet},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

use icy_engine_gui::music::audio_apc::{self, AudioApcCommand, WaveShape};

pub const FIRST_CHANNEL: u8 = 10;
pub const CHANNELS: u8 = 4;
pub const FIRST_SLOT: u8 = 128;
pub const LAST_SLOT: u8 = 190;
/// Scratch slot for the silence between queued tracks.
pub const GAP_SLOT: u8 = 191;
const MAX_DOWNLOAD: u64 = 50 * 1024 * 1024;
const PENDING_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq)]
enum Op {
    Play { file: String, looping: bool, channel: u8 },
    Queue { file: String, channel: u8, gap_ms: u64 },
}

#[derive(Default)]
pub struct TapPlusState {
    /// file name -> (slot, last used, file time when loaded)
    loaded: HashMap<String, (u8, u64, Option<SystemTime>)>,
    clock: u64,
    urls: HashMap<String, String>,
    downloading: Arc<Mutex<HashSet<String>>>,
    pending: Vec<(Op, Instant)>,
}

/// A plain file name: no folders, no drive letters, nothing hidden.
#[must_use]
pub fn safe_name(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || name.len() > 128 || name.starts_with('.') {
        return None;
    }
    if name.chars().any(|c| matches!(c, '/' | '\\' | ':' | '\0') || c.is_control()) {
        return None;
    }
    Some(name.to_string())
}

fn channel(arg: Option<&str>) -> Option<u8> {
    arg.and_then(|c| c.trim().parse::<u8>().ok())
        .filter(|c| *c < CHANNELS)
        .map(|c| FIRST_CHANNEL + c)
}

fn all_channels() -> impl Iterator<Item = u8> {
    FIRST_CHANNEL..FIRST_CHANNEL + CHANNELS
}

fn percent_to_db(v: u32) -> f32 {
    if v == 0 {
        -60.0
    } else if v >= 100 {
        0.0
    } else {
        20.0 * (v as f32 / 100.0).log10()
    }
}

impl TapPlusState {
    pub fn reset(&mut self) {
        self.loaded.clear();
        self.pending.clear();
        self.urls.clear();
    }

    /// The folder files are kept in for this BBS.
    #[must_use]
    pub fn folder(cache_directory: Option<&Path>) -> Option<PathBuf> {
        cache_directory.map(|d| d.join("tapplus"))
    }

    /// One OSC 800 payload (after `800;`).  Returns the mixer commands to run now.
    pub fn handle(&mut self, data: &[u8], cache_directory: Option<&Path>) -> Vec<AudioApcCommand> {
        let text = String::from_utf8_lossy(data);
        let parts: Vec<&str> = text.split(';').collect();
        let arg = |i: usize| parts.get(i).copied();
        let mut out = Vec::new();
        match parts.first().map(|c| c.trim().to_ascii_lowercase()).as_deref() {
            Some("cache") => {
                if let (Some(url), Some(name)) = (arg(1), arg(2).and_then(safe_name)) {
                    self.urls.insert(name.clone(), url.trim().to_string());
                    self.download(&name, cache_directory, false);
                }
            }
            Some("play") => {
                if let Some(file) = arg(1).and_then(safe_name) {
                    let looping = arg(2).map(str::trim) == Some("1");
                    let ch = channel(arg(3)).unwrap_or(FIRST_CHANNEL);
                    self.run(Op::Play { file, looping, channel: ch }, cache_directory, &mut out);
                }
            }
            Some("queue") => {
                if let Some(file) = arg(1).and_then(safe_name) {
                    let ch = channel(arg(2)).unwrap_or(FIRST_CHANNEL);
                    let gap_ms = arg(3)
                        .and_then(|g| g.trim().parse::<f64>().ok())
                        .map_or(0, |g| (g.clamp(0.0, 60.0) * 1000.0) as u64);
                    self.run(Op::Queue { file, channel: ch, gap_ms }, cache_directory, &mut out);
                }
            }
            Some("stop") => {
                let chs: Vec<u8> = channel(arg(1)).map_or_else(|| all_channels().collect(), |c| vec![c]);
                for ch in chs {
                    self.pending
                        .retain(|(op, _)| !matches!(op, Op::Play { channel, .. } | Op::Queue { channel, .. } if *channel == ch));
                    out.push(AudioApcCommand::Flush { channel: ch, fade_out: 0 });
                }
            }
            Some("stopall") => {
                self.pending.clear();
                out.extend(all_channels().map(|ch| AudioApcCommand::Flush { channel: ch, fade_out: 0 }));
            }
            Some(verb @ ("pause" | "resume")) => {
                let paused = verb == "pause";
                let chs: Vec<u8> = channel(arg(1)).map_or_else(|| all_channels().collect(), |c| vec![c]);
                out.extend(chs.into_iter().map(|ch| AudioApcCommand::Pause { channel: ch, paused }));
            }
            Some("volume") => {
                if let Some(level) = arg(1).and_then(|v| v.trim().parse::<u32>().ok()) {
                    let db = percent_to_db(level.min(100));
                    let chs: Vec<u8> = channel(arg(2)).map_or_else(|| all_channels().collect(), |c| vec![c]);
                    out.extend(chs.into_iter().map(|ch| AudioApcCommand::Volume {
                        channel: ch,
                        left_db: db,
                        right_db: db,
                    }));
                }
            }
            Some("fade") => {
                if let Some(target) = arg(1).and_then(|v| v.trim().parse::<u32>().ok()) {
                    let ms: u64 = arg(2).and_then(|v| v.trim().parse().ok()).unwrap_or(0).min(60_000);
                    let chs: Vec<u8> = channel(arg(3)).map_or_else(|| all_channels().collect(), |c| vec![c]);
                    for ch in chs {
                        if target == 0 {
                            out.push(AudioApcCommand::Flush {
                                channel: ch,
                                fade_out: (ms * u64::from(audio_apc::SAMPLE_RATE) / 1000) as usize,
                            });
                        } else {
                            let db = percent_to_db(target.min(100));
                            out.push(AudioApcCommand::Volume {
                                channel: ch,
                                left_db: db,
                                right_db: db,
                            });
                        }
                    }
                }
            }
            _ => {} // seek, pictures, video, tiles, visualizer: not supported
        }
        out
    }

    /// Retries plays that were waiting for a download.  Call now and then.
    pub fn poll(&mut self, cache_directory: Option<&Path>) -> Vec<AudioApcCommand> {
        let mut out = Vec::new();
        if self.pending.is_empty() {
            return out;
        }
        let now = Instant::now();
        let pending = std::mem::take(&mut self.pending);
        for (op, since) in pending {
            if now.duration_since(since) > PENDING_TIMEOUT {
                continue;
            }
            let file = match &op {
                Op::Play { file, .. } | Op::Queue { file, .. } => file.clone(),
            };
            if self.is_downloading(&file) {
                self.pending.push((op, since));
                continue;
            }
            let before = self.pending.len();
            self.run(op, cache_directory, &mut out);
            // run() re-queues it if the file still isn't there; keep its original time
            if self.pending.len() > before {
                if let Some(last) = self.pending.last_mut() {
                    last.1 = since;
                }
            }
        }
        out
    }

    fn is_downloading(&self, name: &str) -> bool {
        self.downloading.lock().map(|d| d.contains(name)).unwrap_or(false)
    }

    fn run(&mut self, op: Op, cache_directory: Option<&Path>, out: &mut Vec<AudioApcCommand>) {
        let file = match &op {
            Op::Play { file, .. } | Op::Queue { file, .. } => file.clone(),
        };
        let Some(slot) = self.load(&file, cache_directory, out) else {
            // not here yet: fetch it if we know where from, and try again later
            if !self.is_downloading(&file) {
                self.download(&file, cache_directory, true);
            }
            if self.urls.contains_key(&file) || self.is_downloading(&file) {
                self.pending.push((op, Instant::now()));
            }
            return;
        };
        match op {
            Op::Play { looping, channel, .. } => {
                out.push(AudioApcCommand::Flush { channel, fade_out: 0 });
                out.push(AudioApcCommand::Queue {
                    channel,
                    slot,
                    fade_in: 0,
                    looping,
                    left_db: 0.0,
                    right_db: 0.0,
                });
            }
            Op::Queue { channel, gap_ms, .. } => {
                if gap_ms > 0 {
                    out.push(AudioApcCommand::Synth {
                        slot: GAP_SLOT,
                        shape: WaveShape::Silence,
                        frequency: 0.0,
                        frames: (gap_ms * u64::from(audio_apc::SAMPLE_RATE) / 1000) as usize,
                    });
                    out.push(AudioApcCommand::Queue {
                        channel,
                        slot: GAP_SLOT,
                        fade_in: 0,
                        looping: false,
                        left_db: 0.0,
                        right_db: 0.0,
                    });
                }
                out.push(AudioApcCommand::Queue {
                    channel,
                    slot,
                    fade_in: 0,
                    looping: false,
                    left_db: 0.0,
                    right_db: 0.0,
                });
            }
        }
    }

    /// Makes sure the file is in a patch slot; returns the slot, or None if the file isn't here.
    fn load(&mut self, name: &str, cache_directory: Option<&Path>, out: &mut Vec<AudioApcCommand>) -> Option<u8> {
        let path = Self::folder(cache_directory)?.join(name);
        let modified = std::fs::metadata(&path).ok().filter(|m| m.is_file() && m.len() > 0)?.modified().ok();
        self.clock += 1;
        if let Some(entry) = self.loaded.get_mut(name) {
            if entry.2 == modified {
                entry.1 = self.clock;
                return Some(entry.0);
            }
        }
        let data = std::fs::read(&path).ok()?;
        let slot = match self.loaded.get(name) {
            Some(entry) => entry.0,
            None => {
                let used: Vec<u8> = self.loaded.values().map(|e| e.0).collect();
                match (FIRST_SLOT..=LAST_SLOT).find(|s| !used.contains(s)) {
                    Some(s) => s,
                    None => {
                        let old = self.loaded.iter().min_by_key(|(_, e)| e.1).map(|(k, _)| k.clone())?;
                        self.loaded.remove(&old)?.0
                    }
                }
            }
        };
        self.loaded.insert(name.to_string(), (slot, self.clock, modified));
        out.push(AudioApcCommand::LoadBlob { slot, data });
        Some(slot)
    }

    fn download(&mut self, name: &str, cache_directory: Option<&Path>, only_if_missing: bool) {
        let (Some(folder), Some(url)) = (Self::folder(cache_directory), self.urls.get(name).cloned()) else {
            return;
        };
        let lower = url.to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return;
        }
        let target = folder.join(name);
        if only_if_missing && target.is_file() {
            return;
        }
        {
            let Ok(mut set) = self.downloading.lock() else { return };
            if !set.insert(name.to_string()) {
                return;
            }
        }
        let downloading = self.downloading.clone();
        let name = name.to_string();
        std::thread::spawn(move || {
            if let Err(err) = fetch(&url, &folder, &target) {
                log::warn!("TAP+: download of {url} failed: {err}");
            }
            if let Ok(mut set) = downloading.lock() {
                set.remove(&name);
            }
        });
    }
}

fn fetch(url: &str, folder: &Path, target: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(folder)?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .connect_timeout(Duration::from_secs(15))
        .build()?;
    let response = client.get(url).send()?.error_for_status()?;
    if response.content_length().is_some_and(|len| len > MAX_DOWNLOAD) {
        return Err("file is larger than 50 MB".into());
    }
    let temporary = target.with_extension("tapdl");
    let mut file = std::fs::File::create(&temporary)?;
    let mut reader = response.take(MAX_DOWNLOAD + 1);
    let mut buffer = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_DOWNLOAD {
            drop(file);
            let _ = std::fs::remove_file(&temporary);
            return Err("file is larger than 50 MB".into());
        }
        file.write_all(&buffer[..n])?;
    }
    drop(file);
    std::fs::rename(&temporary, target)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_plain() {
        assert_eq!(safe_name("lobby.mp3").as_deref(), Some("lobby.mp3"));
        assert!(safe_name("../x.mp3").is_none());
        assert!(safe_name("c:x.wav").is_none());
        assert!(safe_name("a\\b.wav").is_none());
        assert!(safe_name(".hidden").is_none());
    }

    #[test]
    fn play_from_cache_folder() {
        let dir = std::env::temp_dir().join(format!("tapplus-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("tapplus")).unwrap();
        std::fs::write(dir.join("tapplus").join("song.wav"), b"RIFF0000WAVE").unwrap();
        let mut t = TapPlusState::default();
        let out = t.handle(b"play;song.wav;1;2", Some(&dir));
        assert!(matches!(out[0], AudioApcCommand::LoadBlob { slot: FIRST_SLOT, .. }));
        assert!(matches!(out[1], AudioApcCommand::Flush { channel: 12, .. }));
        assert!(matches!(
            out[2],
            AudioApcCommand::Queue {
                channel: 12,
                slot: FIRST_SLOT,
                looping: true,
                ..
            }
        ));
        // second play: no reload
        let out = t.handle(b"play;song.wav;0", Some(&dir));
        assert_eq!(out.len(), 2);
        assert!(matches!(
            out[1],
            AudioApcCommand::Queue {
                channel: FIRST_CHANNEL,
                looping: false,
                ..
            }
        ));
        let out = t.handle(b"queue;song.wav;1;2", Some(&dir));
        assert!(matches!(
            out[0],
            AudioApcCommand::Synth {
                slot: GAP_SLOT,
                frames: 88200,
                ..
            }
        ));
        assert_eq!(out.len(), 3);
        let out = t.handle(b"stopall", Some(&dir));
        assert_eq!(out.len(), 4);
        let out = t.handle(b"volume;50;3", Some(&dir));
        assert!(matches!(out[0], AudioApcCommand::Volume { channel: 13, .. }));
        let out = t.handle(b"pause", Some(&dir));
        assert_eq!(out.len(), 4);
        let out = t.handle(b"fade;0;1000;0", Some(&dir));
        assert!(matches!(out[0], AudioApcCommand::Flush { channel: 10, fade_out: 44100 }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_without_url_is_dropped() {
        let mut t = TapPlusState::default();
        let out = t.handle(b"play;nothere.mp3;0;0", Some(Path::new("/nonexistent")));
        assert!(out.is_empty());
        assert!(t.pending.is_empty());
    }
}
