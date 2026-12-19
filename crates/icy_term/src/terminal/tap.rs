//! TAP - the terminal audio protocol (bbs-common's "tap-clips-1" profile) with the
//! `rg-mix-1` extension, as sent by pridkett/bbs-common doors and supported by RGTerm,
//! BBSTerm and the Shadowscope web terminal.
//!
//! ```text
//!   APC A a=q ST                                         query (answered at once)
//!   APC A a=t,t=d,i=<id>,s=<fmt>,r=<rate>,c=<ch>[,b=<bus>],m=0|1;<base64> ST   upload
//!   APC A a=t,i=<id>,m=0|1;<base64> ST                   further chunks (m=1 = more follow)
//!   APC A a=p,i=<id>,p=1|2|3[,k=0|1][,v=1-100][,L=<loops>][,F=<ms>] ST
//!                                                        play / pause / stop
//!   APC A a=d,i=<id> ST                                  delete
//! ```
//!
//! Formats: `raw/s16le` (interleaved signed 16-bit PCM) and `ogg/opus`.  Two buses: `b=0`
//! effects and `b=1` music, one sound at a time on each.
//!
//! IcyTerm already has SyncTERM's audio mixer (patch slots + channels), so TAP is translated
//! onto it: each clip gets a patch slot from [`FIRST_SLOT`]..=[`LAST_SLOT`] and the two buses
//! play on mixer channels [`EFFECTS_CHANNEL`] and [`MUSIC_CHANNEL`].  IcyTerm's mixer keeps a
//! slot's sound after it is queued, so a clip can be played again and again from its slot
//! (and a play straight after an upload waits for the decode, like any SyncTERM Queue).
//!
//! Not supported (answered by doors falling back): pause/resume keeps no position, so a
//! resume (`k=1`) starts the clip again from the beginning.

use std::collections::HashMap;

use base64::Engine;
use icy_engine_gui::music::audio_apc::{self, AudioApcCommand};

/// Patch slots TAP may use (master copies).  SyncTERM doors normally use low slot numbers.
pub const FIRST_SLOT: u8 = 192;
pub const LAST_SLOT: u8 = 239;
/// Mixer channels for the two TAP buses.
pub const EFFECTS_CHANNEL: u8 = 14;
pub const MUSIC_CHANNEL: u8 = 15;

const MAX_CLIP_BYTES: usize = 256 * 1024;
const MAX_MUSIC_BYTES: usize = 1 << 20;
const MAX_FADE_MS: u64 = 10_000;

const RAW: &str = "raw/s16le";
const OPUS: &str = "ogg/opus";

struct Upload {
    format: String,
    rate: u32,
    channels: u16,
    bus: u8,
    data: Vec<u8>,
}

#[derive(Default)]
pub struct TapState {
    uploads: HashMap<u64, Upload>,
    /// clip id -> (slot, bus, last used)
    clips: HashMap<u64, (u8, u8, u64)>,
    clock: u64,
}

/// What the terminal should do for one TAP APC.
#[derive(Debug, Default, PartialEq)]
pub struct TapAction {
    /// Bytes to send back to the BBS.
    pub reply: Option<String>,
    /// Commands for the SyncTERM mixer, in order.
    pub commands: Vec<AudioApcCommand>,
}

/// True for a TAP APC (`A` followed by key=value pairs), not SyncTERM's `A;` family.
#[must_use]
pub fn is_tap(data: &[u8]) -> bool {
    data.first() == Some(&b'A') && data.get(1).is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_uppercase()) && data.get(1) != Some(&b';')
}

fn keys(s: &str) -> HashMap<&str, &str> {
    s.split(',').filter_map(|kv| kv.split_once('=')).collect()
}

#[must_use]
pub fn opus_supported() -> bool {
    audio_apc::supports_format(0x20, 0x64)
}

#[must_use]
pub fn query_reply(sound_on: bool) -> String {
    if sound_on {
        format!(
            "\x1b_Aa=q;OK;V=1,r=48000|44100,c=1|2,s={RAW}{},x=rg-mix-1\x1b\\",
            if opus_supported() { "|ogg/opus" } else { "" }
        )
    } else {
        "\x1b_Aa=q;EOFF:sound is turned off\x1b\\".to_string()
    }
}

/// Wraps interleaved s16le PCM in a WAV header so the mixer's decoder can load it.
#[must_use]
pub fn wav_from_pcm(pcm: &[u8], rate: u32, channels: u16) -> Vec<u8> {
    let data_len = (pcm.len() & !1) as u32;
    let block_align = channels * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(block_align)).to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(&pcm[..data_len as usize]);
    out
}

fn percent_to_db(v: u32) -> f32 {
    if v >= 100 {
        0.0
    } else {
        20.0 * (v.max(1) as f32 / 100.0).log10()
    }
}

impl TapState {
    pub fn reset(&mut self) {
        self.uploads.clear();
        self.clips.clear();
        self.clock = 0;
    }

    fn slot_for(&mut self, id: u64, bus: u8) -> u8 {
        self.clock += 1;
        if let Some(entry) = self.clips.get_mut(&id) {
            entry.1 = bus;
            entry.2 = self.clock;
            return entry.0;
        }
        let used: Vec<u8> = self.clips.values().map(|c| c.0).collect();
        let slot = (FIRST_SLOT..=LAST_SLOT).find(|s| !used.contains(s)).unwrap_or_else(|| {
            // all taken: reuse the least recently used clip's slot
            let (&old, _) = self.clips.iter().min_by_key(|(_, c)| c.2).expect("clips is full, so not empty");
            self.clips.remove(&old).map_or(FIRST_SLOT, |c| c.0)
        });
        self.clips.insert(id, (slot, bus, self.clock));
        slot
    }

    /// Handles one TAP APC (the APC string without ESC _ and ST).
    pub fn handle(&mut self, data: &[u8], sound_on: bool) -> TapAction {
        let mut action = TapAction::default();
        let Ok(text) = std::str::from_utf8(&data[1..]) else {
            return action;
        };
        let (head, payload) = text.split_once(';').unwrap_or((text, ""));
        let k = keys(head);
        let id: u64 = k.get("i").and_then(|v| v.parse().ok()).unwrap_or(0);
        match k.get("a").copied() {
            Some("q") => action.reply = Some(query_reply(sound_on)),
            Some("t") => self.upload(&k, id, payload, sound_on, &mut action),
            Some("p") => self.play(&k, id, sound_on, &mut action),
            Some("d") => {
                self.uploads.remove(&id);
                self.clips.remove(&id);
            }
            _ => {}
        }
        action
    }

    fn upload(&mut self, k: &HashMap<&str, &str>, id: u64, payload: &str, sound_on: bool, action: &mut TapAction) {
        let first = !self.uploads.contains_key(&id) || k.contains_key("t") || k.contains_key("s");
        if first {
            self.uploads.insert(
                id,
                Upload {
                    format: k.get("s").copied().unwrap_or(RAW).to_string(),
                    rate: k.get("r").and_then(|v| v.parse().ok()).unwrap_or(48000),
                    channels: k.get("c").and_then(|v| v.parse().ok()).unwrap_or(1),
                    bus: u8::from(k.get("b") == Some(&"1")),
                    data: Vec::new(),
                },
            );
        }
        let Some(upload) = self.uploads.get_mut(&id) else { return };
        let cleaned: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
        match base64::engine::general_purpose::STANDARD.decode(cleaned.as_bytes()) {
            Ok(bytes) => upload.data.extend_from_slice(&bytes),
            Err(_) => {
                self.uploads.remove(&id);
                return;
            }
        }
        let limit = if upload.bus == 1 { MAX_MUSIC_BYTES } else { MAX_CLIP_BYTES };
        if upload.data.len() > limit {
            self.uploads.remove(&id);
            return;
        }
        if k.get("m") == Some(&"1") {
            return; // more chunks follow
        }
        let Some(upload) = self.uploads.remove(&id) else { return };
        if !sound_on {
            return;
        }
        let blob = match upload.format.as_str() {
            RAW => {
                if !(1..=2).contains(&upload.channels) || !(8000..=192_000).contains(&upload.rate) || upload.data.len() < 2 {
                    return;
                }
                wav_from_pcm(&upload.data, upload.rate, upload.channels)
            }
            OPUS if opus_supported() => upload.data,
            _ => return,
        };
        let slot = self.slot_for(id, upload.bus);
        action.commands.push(AudioApcCommand::LoadBlob { slot, data: blob });
    }

    fn play(&mut self, k: &HashMap<&str, &str>, id: u64, sound_on: bool, action: &mut TapAction) {
        if !sound_on {
            return;
        }
        let Some(&(slot, bus, _)) = self.clips.get(&id) else { return };
        let channel = if bus == 1 { MUSIC_CHANNEL } else { EFFECTS_CHANNEL };
        let fade_ms: u64 = k.get("F").and_then(|v| v.parse().ok()).unwrap_or(0).min(MAX_FADE_MS);
        let fade_frames = (fade_ms * u64::from(audio_apc::SAMPLE_RATE) / 1000) as usize;
        match k.get("p").copied().unwrap_or("1") {
            "2" | "3" => action.commands.push(AudioApcCommand::Flush {
                channel,
                fade_out: fade_frames,
            }),
            _ => {
                let volume: u32 = k.get("v").and_then(|v| v.parse().ok()).filter(|v| (1..=100).contains(v)).unwrap_or(100);
                let db = percent_to_db(volume);
                // L = extra plays; 4294967295 = forever
                let loops: u64 = k.get("L").and_then(|v| v.parse().ok()).unwrap_or(0);
                let forever = loops >= u64::from(u32::MAX);
                self.clock += 1;
                if let Some(entry) = self.clips.get_mut(&id) {
                    entry.2 = self.clock;
                }
                // one sound at a time per bus
                action.commands.push(AudioApcCommand::Flush { channel, fade_out: 0 });
                let plays = if forever { 1 } else { 1 + loops.min(64) };
                for n in 0..plays {
                    action.commands.push(AudioApcCommand::Queue {
                        channel,
                        slot,
                        fade_in: if n == 0 { fade_frames } else { 0 },
                        looping: forever,
                        left_db: db,
                        right_db: db,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_tap_not_syncterm() {
        assert!(is_tap(b"Aa=q"));
        assert!(!is_tap(b"A;Load;S=1;x"));
        assert!(!is_tap(b"SyncTERM:A;Load"));
        assert!(!is_tap(b"Gf=100"));
    }

    #[test]
    fn query_answers() {
        let mut t = TapState::default();
        let a = t.handle(b"Aa=q", true);
        assert!(a.reply.unwrap().starts_with("\x1b_Aa=q;OK;V=1,"));
        let a = t.handle(b"Aa=q", false);
        assert!(a.reply.unwrap().contains("EOFF"));
    }

    #[test]
    fn chunked_upload_then_play() {
        let mut t = TapState::default();
        let pcm: Vec<u8> = (0..400u16).flat_map(|v| v.to_le_bytes()).collect();
        let b64 = base64::engine::general_purpose::STANDARD.encode(&pcm);
        let (one, two) = b64.split_at(400);
        let a = t.handle(format!("Aa=t,t=d,i=7,s=raw/s16le,r=22050,c=1,m=1;{one}").as_bytes(), true);
        assert!(a.commands.is_empty());
        let a = t.handle(format!("Aa=t,i=7,m=0;{two}").as_bytes(), true);
        let AudioApcCommand::LoadBlob { slot, data } = &a.commands[0] else {
            panic!("{a:?}")
        };
        assert_eq!(*slot, FIRST_SLOT);
        assert_eq!(&data[0..4], b"RIFF");
        assert_eq!(data.len(), 44 + pcm.len());

        let a = t.handle(b"Aa=p,i=7,p=1,v=50,L=2", true);
        // flush, then the clip queued 3 times (played once + L=2 more)
        assert_eq!(a.commands.len(), 4);
        assert!(matches!(a.commands[0], AudioApcCommand::Flush { channel: EFFECTS_CHANNEL, .. }));
        let AudioApcCommand::Queue { slot, left_db, looping, .. } = a.commands[1] else {
            panic!()
        };
        assert_eq!(slot, FIRST_SLOT);
        assert!((left_db + 6.02).abs() < 0.05);
        assert!(!looping);

        let a = t.handle(b"Aa=p,i=7,p=3,F=500", true);
        assert!(matches!(a.commands[0], AudioApcCommand::Flush { fade_out: 22050, .. }));
        t.handle(b"Aa=d,i=7", true);
        assert!(t.handle(b"Aa=p,i=7,p=1", true).commands.is_empty());
    }

    #[test]
    fn music_bus_loops_forever() {
        let mut t = TapState::default();
        let b64 = base64::engine::general_purpose::STANDARD.encode([0u8; 64]);
        t.handle(format!("Aa=t,t=d,i=1,s=raw/s16le,r=44100,c=2,b=1;{b64}").as_bytes(), true);
        let a = t.handle(b"Aa=p,i=1,p=1,L=4294967295", true);
        let AudioApcCommand::Queue { channel, looping, .. } = a.commands[1] else {
            panic!()
        };
        assert_eq!(channel, MUSIC_CHANNEL);
        assert!(looping);
    }
}
