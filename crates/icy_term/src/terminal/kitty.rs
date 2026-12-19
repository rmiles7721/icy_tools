//! Kitty graphics protocol (APC `G`), the parts BBS doors use (bbs-common's kitty package),
//! matching what BBSTerm and the Shadowscope web terminal support:
//!
//! * `a=t` store, `a=T` store and show at the cursor, `a=p` show a stored picture,
//!   `a=q` query, `a=d` delete (`d=a`/`A` clears every picture; others are acknowledged).
//! * Formats `f=100` (PNG), `f=32` (RGBA), `f=24` (RGB); `o=z` (zlib); direct data only (`t=d`);
//!   chunked uploads (`m=1`); `q=1` / `q=2` quiet replies.
//! * `c=` / `r=` scale the picture to a number of columns / rows; `C=1` leaves the cursor alone.
//! * Animation (`a=a`, `a=f`, `a=c`) is answered `ENOTSUP` so doors fall back to whole pictures.
//!
//! Pictures are drawn with the same overlay IcyTerm uses for Sixel and SyncTERM images.

use std::collections::HashMap;
use std::io::Read;

use base64::Engine;

const MAX_PAYLOAD: usize = 48 << 20;
const MAX_PIXELS: u64 = 16_000_000;
const MAX_STORED: usize = 64;

#[derive(Clone)]
pub struct KittyImage {
    pub width: u32,
    pub height: u32,
    /// RGBA, row by row
    pub rgba: Vec<u8>,
}

/// Where and how big to draw a picture, in cells and pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    pub cols: i32,
    pub rows: i32,
    pub width_px: u32,
    pub height_px: u32,
    pub move_cursor: bool,
}

#[derive(Default)]
pub struct KittyState {
    pending: Option<(HashMap<String, String>, String)>,
    images: HashMap<u64, (KittyImage, u64)>,
    clock: u64,
    auto_id: u64,
}

pub enum KittyAction {
    /// Nothing to do (yet)
    None,
    /// Show this picture at the cursor
    Show { image: KittyImage, placement: Placement },
    /// Remove every picture from the screen
    ClearAll,
}

pub struct KittyResult {
    pub reply: Option<String>,
    pub action: KittyAction,
}

#[must_use]
pub fn is_kitty(data: &[u8]) -> bool {
    data.first() == Some(&b'G') && data.len() > 1 && data[1] != b';'
}

fn keys(s: &str) -> HashMap<String, String> {
    s.split(',')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn num(k: &HashMap<String, String>, key: &str, default: i64) -> i64 {
    k.get(key).and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

fn ceil_div(a: i64, b: i64) -> i64 {
    if a <= 0 {
        1
    } else {
        (a + b - 1) / b
    }
}

impl KittyState {
    pub fn reset(&mut self) {
        self.pending = None;
        self.images.clear();
    }

    /// One APC `G...` string.  `cell` = character cell size in picture pixels.
    pub fn handle(&mut self, data: &[u8], cell: (i32, i32)) -> KittyResult {
        let text = String::from_utf8_lossy(&data[1..]).into_owned();
        let (head, payload) = text.split_once(';').unwrap_or((&text, ""));
        let k = keys(head);
        let more = k.get("m").map(String::as_str) == Some("1");
        if let Some((mut first_keys, mut body)) = self.pending.take() {
            if body.len() + payload.len() > MAX_PAYLOAD {
                return self.reply(&first_keys, "EFBIG:too big", KittyAction::None);
            }
            body.push_str(payload);
            if more {
                self.pending = Some((first_keys, body));
                return KittyResult {
                    reply: None,
                    action: KittyAction::None,
                };
            }
            if let Some(q) = k.get("q") {
                first_keys.insert("q".into(), q.clone());
            }
            return self.command(&first_keys, &body, cell);
        }
        if more {
            self.pending = Some((k, payload.to_string()));
            return KittyResult {
                reply: None,
                action: KittyAction::None,
            };
        }
        self.command(&k, payload, cell)
    }

    fn reply(&self, k: &HashMap<String, String>, msg: &str, action: KittyAction) -> KittyResult {
        let q = num(k, "q", 0);
        let quiet = if msg == "OK" { q >= 1 } else { q >= 2 };
        let (i, n) = (k.get("i"), k.get("I"));
        if quiet || (i.is_none() && n.is_none()) {
            return KittyResult { reply: None, action };
        }
        let mut head = format!("i={}", i.map_or("0", String::as_str));
        if let Some(n) = n {
            head.push_str(&format!(",I={n}"));
        }
        if let Some(p) = k.get("p") {
            head.push_str(&format!(",p={p}"));
        }
        KittyResult {
            reply: Some(format!("\x1b_G{head};{msg}\x1b\\")),
            action,
        }
    }

    fn command(&mut self, k: &HashMap<String, String>, payload: &str, cell: (i32, i32)) -> KittyResult {
        let action = k.get("a").map_or("t", String::as_str).to_string();
        match action.as_str() {
            "d" => {
                let d = k.get("d").map_or("a", String::as_str);
                if d.eq_ignore_ascii_case("a") {
                    if d == "A" {
                        self.images.clear();
                    }
                    return self.reply(k, "OK", KittyAction::ClearAll);
                }
                if d == "I" {
                    self.images.remove(&(num(k, "i", -1) as u64));
                }
                self.reply(k, "OK", KittyAction::None)
            }
            "p" => {
                let id = num(k, "i", -1) as u64;
                self.clock += 1;
                let clock = self.clock;
                let Some((image, used)) = self.images.get_mut(&id) else {
                    return self.reply(k, "ENOENT:no such image", KittyAction::None);
                };
                *used = clock;
                let image = image.clone();
                let placement = place(k, &image, cell);
                self.reply(k, "OK", KittyAction::Show { image, placement })
            }
            "a" | "f" | "c" => self.reply(k, "ENOTSUP:animation is not supported", KittyAction::None),
            "q" | "t" | "T" => {
                let cleaned: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
                let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(cleaned.as_bytes()) else {
                    return self.reply(k, "EINVAL:bad base64", KittyAction::None);
                };
                let image = match decode(k, &raw) {
                    Ok(image) => image,
                    Err(msg) => return self.reply(k, &msg, KittyAction::None),
                };
                if action == "q" {
                    return self.reply(k, "OK", KittyAction::None);
                }
                let mut ids = k.clone();
                let id = if let Some(i) = k.get("i").and_then(|v| v.parse::<u64>().ok()) {
                    i
                } else {
                    self.auto_id += 1;
                    let id = 0x7f00_0000 + self.auto_id;
                    if k.contains_key("I") {
                        ids.insert("i".into(), id.to_string());
                    }
                    id
                };
                self.clock += 1;
                if self.images.len() >= MAX_STORED && !self.images.contains_key(&id) {
                    if let Some(oldest) = self.images.iter().min_by_key(|(_, (_, used))| *used).map(|(id, _)| *id) {
                        self.images.remove(&oldest);
                    }
                }
                self.images.insert(id, (image.clone(), self.clock));
                if action == "T" {
                    let placement = place(k, &image, cell);
                    self.reply(&ids, "OK", KittyAction::Show { image, placement })
                } else {
                    self.reply(&ids, "OK", KittyAction::None)
                }
            }
            _ => self.reply(k, "EINVAL:unknown action", KittyAction::None),
        }
    }
}

fn decode(k: &HashMap<String, String>, raw: &[u8]) -> Result<KittyImage, String> {
    if k.get("t").map_or("d", String::as_str) != "d" {
        return Err("EINVAL:only direct transmission (t=d) is supported".into());
    }
    let format = num(k, "f", 32);
    if ![24, 32, 100].contains(&format) {
        return Err("EINVAL:unknown format".into());
    }
    let inflated;
    let bytes: &[u8] = if k.get("o").map(String::as_str) == Some("z") {
        let mut out = Vec::new();
        let mut decoder = flate2::read::ZlibDecoder::new(raw).take(MAX_PIXELS * 4 + 1);
        decoder.read_to_end(&mut out).map_err(|_| "EINVAL:bad zlib data".to_string())?;
        if out.len() as u64 > MAX_PIXELS * 4 {
            return Err("EFBIG:too big".into());
        }
        inflated = out;
        &inflated
    } else {
        raw
    };
    if format == 100 {
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).map_err(|_| "EBADPNG:could not decode the PNG".to_string())?;
        if u64::from(img.width()) * u64::from(img.height()) > MAX_PIXELS {
            return Err("EINVAL:bad size".into());
        }
        let rgba = img.to_rgba8();
        return Ok(KittyImage {
            width: rgba.width(),
            height: rgba.height(),
            rgba: rgba.into_raw(),
        });
    }
    let (w, h) = (num(k, "s", 0), num(k, "v", 0));
    if w <= 0 || h <= 0 || (w as u64) * (h as u64) > MAX_PIXELS {
        return Err("EINVAL:bad size".into());
    }
    let bpp = if format == 24 { 3 } else { 4 };
    let need = (w * h) as usize * bpp;
    if bytes.len() < need {
        return Err("ENODATA:insufficient pixel data".into());
    }
    let rgba = if bpp == 4 {
        bytes[..need].to_vec()
    } else {
        bytes[..need].chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect()
    };
    Ok(KittyImage {
        width: w as u32,
        height: h as u32,
        rgba,
    })
}

/// Size in cells and pixels, from the c= / r= keys (or the picture's own size).
fn place(k: &HashMap<String, String>, image: &KittyImage, cell: (i32, i32)) -> Placement {
    let (cw, ch) = (i64::from(cell.0.max(1)), i64::from(cell.1.max(1)));
    let (w, h) = (i64::from(image.width.max(1)), i64::from(image.height.max(1)));
    let mut cols = num(k, "c", 0).clamp(0, 1000);
    let mut rows = num(k, "r", 0).clamp(0, 1000);
    let (width_px, height_px) = match (cols > 0, rows > 0) {
        (true, true) => (cols * cw, rows * ch),
        (true, false) => {
            let px_w = cols * cw;
            let px_h = (px_w * h / w).max(1);
            rows = ceil_div(px_h, ch);
            (px_w, px_h)
        }
        (false, true) => {
            let px_h = rows * ch;
            let px_w = (px_h * w / h).max(1);
            cols = ceil_div(px_w, cw);
            (px_w, px_h)
        }
        (false, false) => {
            cols = ceil_div(w, cw);
            rows = ceil_div(h, ch);
            (w, h)
        }
    };
    Placement {
        cols: cols as i32,
        rows: rows as i32,
        width_px: width_px as u32,
        height_px: height_px as u32,
        move_cursor: num(k, "C", 0) != 1,
    }
}

/// The picture scaled to the placement, as RGBA.
#[must_use]
pub fn scaled_rgba(image: &KittyImage, placement: &Placement) -> Option<Vec<u8>> {
    if placement.width_px == image.width && placement.height_px == image.height {
        return Some(image.rgba.clone());
    }
    let buffer = image::RgbaImage::from_raw(image.width, image.height, image.rgba.clone())?;
    let resized = image::imageops::resize(&buffer, placement.width_px, placement.height_px, image::imageops::FilterType::Triangle);
    Some(resized.into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(data: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(data)
    }

    #[test]
    fn rgb_transmit_and_show() {
        let mut k = KittyState::default();
        let px = [255u8, 0, 0].repeat(16 * 32);
        let r = k.handle(format!("Ga=T,f=24,s=16,v=32,i=5;{}", b64(&px)).as_bytes(), (8, 16));
        assert_eq!(r.reply.as_deref(), Some("\x1b_Gi=5;OK\x1b\\"));
        let KittyAction::Show { image, placement } = r.action else { panic!() };
        assert_eq!((image.width, image.height), (16, 32));
        assert_eq!((placement.cols, placement.rows), (2, 2));
        assert_eq!(image.rgba.len(), 16 * 32 * 4);
    }

    #[test]
    fn chunked_quiet_and_put() {
        let mut k = KittyState::default();
        let encoded = b64(&[0u8; 8 * 8 * 4]);
        let (a, b) = encoded.split_at(10);
        assert!(k.handle(format!("Ga=t,f=32,s=8,v=8,i=9,q=1,m=1;{a}").as_bytes(), (8, 16)).reply.is_none());
        let r = k.handle(format!("Gm=0;{b}").as_bytes(), (8, 16));
        assert!(r.reply.is_none()); // q=1 hides OK
        let r = k.handle(b"Ga=p,i=9,c=4", (8, 16));
        let KittyAction::Show { placement, .. } = r.action else { panic!() };
        assert_eq!((placement.cols, placement.rows, placement.width_px, placement.height_px), (4, 2, 32, 32));
        let r = k.handle(b"Ga=p,i=77", (8, 16));
        assert!(r.reply.unwrap().contains("ENOENT"));
    }

    #[test]
    fn animation_is_refused_and_delete_clears() {
        let mut k = KittyState::default();
        assert!(k.handle(b"Ga=a,i=1", (8, 16)).reply.unwrap().contains("ENOTSUP"));
        assert!(matches!(k.handle(b"Ga=d,d=A", (8, 16)).action, KittyAction::ClearAll));
    }

    #[test]
    fn zlib_rgba() {
        use std::io::Write;
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(&[9u8; 4 * 4 * 4]).unwrap();
        let z = enc.finish().unwrap();
        let mut k = KittyState::default();
        let r = k.handle(format!("Ga=q,f=32,s=4,v=4,o=z,i=3;{}", b64(&z)).as_bytes(), (8, 16));
        assert_eq!(r.reply.as_deref(), Some("\x1b_Gi=3;OK\x1b\\"));
    }
}
