//! Shadowscope "classic" look: text-mode screens drawn in the terminal's own
//! VGA font and colours, like RGTerm, NetRunner and BadTerm.
//!
//! - `TextCanvas` keeps an 80x25 icy_engine buffer and paints it scaled to the
//!   window (4:3, black around it).
//! - `ClassicDirectory` is the dialing directory (Alt+D): logo, Name/Host/Port/Term
//!   columns, a highlight bar and a key bar.  It reads the same phonebook as the
//!   normal directory; Alt+E opens the normal directory to add or edit entries.
//! - `ClassicHelp` lists every key (Alt+Z).

use eframe::egui;
use icy_engine::{AttributedChar, Position, Rectangle, RenderOptions, TextAttribute, TextBuffer};
use icy_term::{Address, ConnectionInformation};

pub const COLS: i32 = 80;
pub const ROWS: i32 = 25;

// DOS palette indices
const BLACK: u32 = 0;
const BLUE: u32 = 1;
const CYAN: u32 = 3;
const GRAY: u32 = 7;
const DARK: u32 = 8;
const LBLUE: u32 = 9;
const LCYAN: u32 = 11;
const YELLOW: u32 = 14;
const WHITE: u32 = 15;

pub struct TextCanvas {
    buffer: TextBuffer,
    texture: Option<egui::TextureHandle>,
    dirty: bool,
    name: &'static str,
}

impl TextCanvas {
    pub fn new(name: &'static str) -> Self {
        Self {
            buffer: TextBuffer::create((COLS, ROWS)),
            texture: None,
            dirty: true,
            name,
        }
    }

    pub fn clear(&mut self) {
        for y in 0..ROWS {
            for x in 0..COLS {
                self.set(x, y, b' ', GRAY, BLACK);
            }
        }
    }

    pub fn set(&mut self, x: i32, y: i32, ch: u8, fg: u32, bg: u32) {
        if x < 0 || y < 0 || x >= COLS || y >= ROWS {
            return;
        }
        self.buffer.layers[0].set_char(Position::new(x, y), AttributedChar::new(ch as char, TextAttribute::new(fg, bg)));
        self.dirty = true;
    }

    /// Write text; characters are mapped to CP437 where possible.
    pub fn put(&mut self, x: i32, y: i32, text: &str, fg: u32, bg: u32) {
        for (i, ch) in text.chars().enumerate() {
            self.set(x + i as i32, y, cp437(ch), fg, bg);
        }
    }

    /// Write text padded or cut to `width` cells.
    pub fn field(&mut self, x: i32, y: i32, width: i32, text: &str, fg: u32, bg: u32) {
        let mut cut: String = text.chars().take(width.max(0) as usize).collect();
        while (cut.chars().count() as i32) < width {
            cut.push(' ');
        }
        self.put(x, y, &cut, fg, bg);
    }

    pub fn hline(&mut self, x1: i32, x2: i32, y: i32, ch: u8, fg: u32) {
        for x in x1..=x2 {
            self.set(x, y, ch, fg, BLACK);
        }
    }

    /// Double-line frame around the whole screen with single-line dividers.
    pub fn frame(&mut self, fg: u32, dividers: &[i32]) {
        self.set(0, 0, 0xC9, fg, BLACK);
        self.set(COLS - 1, 0, 0xBB, fg, BLACK);
        self.set(0, ROWS - 1, 0xC8, fg, BLACK);
        self.set(COLS - 1, ROWS - 1, 0xBC, fg, BLACK);
        self.hline(1, COLS - 2, 0, 0xCD, fg);
        self.hline(1, COLS - 2, ROWS - 1, 0xCD, fg);
        for y in 1..ROWS - 1 {
            self.set(0, y, 0xBA, fg, BLACK);
            self.set(COLS - 1, y, 0xBA, fg, BLACK);
        }
        for &y in dividers {
            self.set(0, y, 0xC7, fg, BLACK);
            self.set(COLS - 1, y, 0xB6, fg, BLACK);
            self.hline(1, COLS - 2, y, 0xC4, fg);
        }
    }

    /// Paint the screen into the panel, scaled to fit at 4:3.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        if self.dirty || self.texture.is_none() {
            let rect = Rectangle::from(0, 0, COLS, ROWS);
            let options = RenderOptions::from(rect);
            let (size, pixels) = self.buffer.render_to_rgba_raw(&options, false);
            let image = egui::ColorImage::from_rgba_unmultiplied([size.width as usize, size.height as usize], &pixels);
            let filter = egui::TextureOptions::NEAREST;
            match &mut self.texture {
                Some(texture) => texture.set(image, filter),
                None => self.texture = Some(ui.ctx().load_texture(self.name, image, filter)),
            }
            self.dirty = false;
        }
        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, egui::Color32::BLACK);
        let (w, h) = (area.width(), area.height());
        let (dw, dh) = if w / h > 4.0 / 3.0 { (h * 4.0 / 3.0, h) } else { (w, w * 3.0 / 4.0) };
        let target = egui::Rect::from_center_size(area.center(), egui::vec2(dw, dh));
        if let Some(texture) = &self.texture {
            ui.painter().image(
                texture.id(),
                target,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        ui.allocate_rect(area, egui::Sense::hover());
    }
}

/// Map the few non-ASCII characters we print to CP437; anything else becomes '?'.
fn cp437(ch: char) -> u8 {
    match ch {
        c if (c as u32) < 128 => c as u8,
        '\u{2022}' => 0x07,
        '\u{2191}' => 0x18,
        '\u{2193}' => 0x19,
        '\u{2192}' => 0x1A,
        '\u{2190}' => 0x1B,
        'é' => 0x82,
        'ä' => 0x84,
        'ö' => 0x94,
        'ü' => 0x81,
        'ß' => 0xE1,
        _ => b'?',
    }
}

// ------------------------------------------------------------------ logo --

/// 6-pixel-high letters, drawn with half blocks into 3 text rows.
const LOGO: [(&[&str], u32, u32); 7] = [
    (&["###", ".#.", ".#.", ".#.", ".#.", "###"], LCYAN, CYAN),
    (&[".###", "#...", "#...", "#...", "#...", ".###"], LCYAN, CYAN),
    (&["#...#", ".#.#.", "..#..", "..#..", "..#..", "..#.."], LCYAN, CYAN),
    (&["#####", "..#..", "..#..", "..#..", "..#..", "..#.."], WHITE, GRAY),
    (&["####", "#...", "###.", "#...", "#...", "####"], WHITE, GRAY),
    (&["###.", "#..#", "#..#", "###.", "#.#.", "#..#"], WHITE, GRAY),
    (&["#...#", "##.##", "#.#.#", "#...#", "#...#", "#...#"], WHITE, GRAY),
];

fn draw_logo(canvas: &mut TextCanvas, top: i32) {
    let width: i32 = LOGO.iter().map(|(rows, _, _)| rows[0].len() as i32 + 2).sum::<i32>() - 2;
    let mut x = (COLS - width) / 2;
    for (rows, bright, dim) in LOGO {
        let w = rows[0].len() as i32;
        for row in 0..3 {
            let upper = rows[row * 2].as_bytes();
            let lower = rows[row * 2 + 1].as_bytes();
            for col in 0..w as usize {
                let (u, l) = (upper[col] == b'#', lower[col] == b'#');
                let color = if row == 2 { dim } else { bright };
                let ch = match (u, l) {
                    (true, true) => 0xDB,
                    (true, false) => 0xDF,
                    (false, true) => 0xDC,
                    _ => b' ',
                };
                canvas.set(x + col as i32, top + row as i32, ch, color, BLACK);
            }
        }
        x += w + 2;
    }
}

// ------------------------------------------------------------- directory --

pub enum DirectoryAction {
    /// Dial this phonebook entry.
    Dial(Address),
    /// Open the normal (graphical) dialing directory to add or edit entries.
    Edit(Option<usize>),
    Close,
    Settings,
    Help,
    Quit,
}

pub struct ClassicDirectory {
    pub open: bool,
    canvas: TextCanvas,
    selected: usize,
    top: usize,
    typed: String,
    typed_at: Option<std::time::Instant>,
}

impl Default for ClassicDirectory {
    fn default() -> Self {
        Self {
            open: false,
            canvas: TextCanvas::new("classic-directory"),
            selected: 0,
            top: 0,
            typed: String::new(),
            typed_at: None,
        }
    }
}

const LIST_TOP: i32 = 7;
const LIST_ROWS: i32 = 14;
const COL_HOST: i32 = 34;
const COL_PORT: i32 = 62;
const COL_TERM: i32 = 69;

struct Row {
    index: usize,
    name: String,
    host: String,
    port: String,
    term: String,
    favorite: bool,
}

fn rows(entries: &[Address]) -> Vec<Row> {
    let mut rows: Vec<Row> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| !(entry.system_name.is_empty() && entry.address.is_empty()))
        .map(|(index, entry)| {
            let (host, port) = if entry.protocol == icy_net::ConnectionType::Modem {
                (entry.address.clone(), String::new())
            } else {
                match ConnectionInformation::parse(&entry.address) {
                    Ok(mut info) => {
                        if info.protocol.is_none() {
                            info.protocol = Some(entry.protocol);
                        }
                        (info.host.clone(), info.port().to_string())
                    }
                    Err(_) => (entry.address.clone(), String::new()),
                }
            };
            Row {
                index,
                name: if entry.system_name.is_empty() { entry.address.clone() } else { entry.system_name.clone() },
                host,
                port,
                term: icy_term::fmt_terminal_emulation(&entry.terminal_type).to_string(),
                favorite: entry.is_favored,
            }
        })
        .collect();
    // Phonebook order, like RGTerm (the normal directory can sort by name).
    rows
}

impl ClassicDirectory {
    pub fn open(&mut self) {
        self.open = true;
        self.typed.clear();
    }

    /// Select the row for a phonebook index (used after the normal directory edits).
    pub fn select_index(&mut self, entries: &[Address], index: usize) {
        if let Some(pos) = rows(entries).iter().position(|row| row.index == index) {
            self.selected = pos;
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, entries: &[Address], connected: bool, accept_keys: bool) -> Option<DirectoryAction> {
        let list = rows(entries);
        if !list.is_empty() {
            self.selected = self.selected.min(list.len() - 1);
        }
        let page = LIST_ROWS as usize;
        let mut action = None;
        if accept_keys {
            if let Some(at) = self.typed_at {
                if at.elapsed().as_millis() > 1200 {
                    self.typed.clear();
                    self.typed_at = None;
                }
            }
            let events = ui.input_mut(|input| std::mem::take(&mut input.events));
            let mut leftover = Vec::new();
            for event in events {
                match &event {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => {
                        let n = list.len();
                        match (key, modifiers.alt) {
                            (egui::Key::ArrowDown, false) if n > 0 => self.selected = (self.selected + 1).min(n - 1),
                            (egui::Key::ArrowUp, false) => self.selected = self.selected.saturating_sub(1),
                            (egui::Key::PageDown, false) if n > 0 => self.selected = (self.selected + page).min(n - 1),
                            (egui::Key::PageUp, false) => self.selected = self.selected.saturating_sub(page),
                            (egui::Key::Home, false) => self.selected = 0,
                            (egui::Key::End, false) => self.selected = n.saturating_sub(1),
                            (egui::Key::Enter, false) => {
                                if let Some(row) = list.get(self.selected) {
                                    action = Some(DirectoryAction::Dial(entries[row.index].clone()));
                                }
                            }
                            (egui::Key::Escape, false) => action = Some(DirectoryAction::Close),
                            (egui::Key::Backspace, false) => {
                                self.typed.pop();
                            }
                            (egui::Key::E, true) => action = Some(DirectoryAction::Edit(list.get(self.selected).map(|row| row.index))),
                            (egui::Key::Insert, false) => action = Some(DirectoryAction::Edit(None)),
                            (egui::Key::O, true) | (egui::Key::C, true) => action = Some(DirectoryAction::Settings),
                            (egui::Key::Z, true) => action = Some(DirectoryAction::Help),
                            (egui::Key::X, true) => action = Some(DirectoryAction::Quit),
                            (egui::Key::D, true) => action = Some(DirectoryAction::Close),
                            _ => leftover.push(event.clone()),
                        }
                    }
                    egui::Event::Text(text) if !ui.input(|input| input.modifiers.alt) => {
                        // Type the start of a name to jump to it.
                        self.typed.push_str(text);
                        self.typed_at = Some(std::time::Instant::now());
                        let wanted = self.typed.to_lowercase();
                        if let Some(pos) = list.iter().position(|row| row.name.to_lowercase().starts_with(&wanted)) {
                            self.selected = pos;
                        }
                    }
                    _ => leftover.push(event.clone()),
                }
            }
            ui.input_mut(|input| input.events = leftover);
        }
        if self.selected < self.top {
            self.top = self.selected;
        }
        if self.selected >= self.top + page {
            self.top = self.selected + 1 - page;
        }

        let c = &mut self.canvas;
        c.clear();
        c.frame(BLUE, &[6, ROWS - 3]);
        draw_logo(c, 1);
        c.put(3, 5, "Name", LBLUE, BLACK);
        c.put(COL_HOST, 5, "Host", LBLUE, BLACK);
        c.put(COL_PORT, 5, "Port", LBLUE, BLACK);
        c.put(COL_TERM, 5, "Term", LBLUE, BLACK);
        if list.is_empty() {
            c.put(3, LIST_TOP + 1, "The phonebook is empty - press Alt+E or Insert to add a BBS.", GRAY, BLACK);
        }
        for i in 0..page {
            let Some(row) = list.get(self.top + i) else { break };
            let y = LIST_TOP + i as i32;
            let bar = self.top + i == self.selected;
            let bg = if bar { BLUE } else { BLACK };
            let (name_fg, other_fg, port_fg) = if bar { (WHITE, WHITE, WHITE) } else { (LCYAN, GRAY, DARK) };
            c.field(1, y, COLS - 2, "", other_fg, bg);
            c.set(2, y, if row.favorite { b'*' } else { b' ' }, YELLOW, bg);
            c.field(3, y, COL_HOST - 4, &row.name, name_fg, bg);
            c.field(COL_HOST, y, COL_PORT - COL_HOST - 1, &row.host, other_fg, bg);
            c.field(COL_PORT, y, 5, &row.port, port_fg, bg);
            let term_fg = if bar {
                WHITE
            } else if row.term.to_uppercase().contains("RIP") {
                YELLOW
            } else {
                other_fg
            };
            c.field(COL_TERM, y, COLS - 1 - COL_TERM, &row.term, term_fg, bg);
        }
        if list.len() > page {
            let shown = format!(" {}-{} of {} ", self.top + 1, (self.top + page).min(list.len()), list.len());
            c.put(COLS - 2 - shown.len() as i32, 6, &shown, DARK, BLACK);
        }
        if connected {
            c.put(3, 6, " Connected - Esc returns to the BBS ", LCYAN, BLACK);
        }
        let keys = "Enter: Connect   Alt+E: Edit   Alt+O: Config   Alt+Z: Help   Alt+X: Exit";
        c.put((COLS - keys.len() as i32) / 2, ROWS - 2, keys, DARK, BLACK);
        c.show(ui);
        action
    }
}

// ------------------------------------------------------------------ help --

pub struct ClassicHelp {
    pub open: bool,
    canvas: TextCanvas,
}

impl Default for ClassicHelp {
    fn default() -> Self {
        Self {
            open: false,
            canvas: TextCanvas::new("classic-help"),
        }
    }
}

impl ClassicHelp {
    /// `entries` = (key, what it does).  Any key closes the screen.
    pub fn show(&mut self, ui: &mut egui::Ui, entries: &[(String, String)], accept_keys: bool) {
        if accept_keys {
            let pressed = ui.input_mut(|input| {
                let hit = input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Key { pressed: true, .. } | egui::Event::Text(_)));
                input.events.clear();
                hit
            });
            if pressed {
                self.open = false;
            }
        }
        let c = &mut self.canvas;
        c.clear();
        c.frame(BLUE, &[4, ROWS - 3]);
        let title = "ICYTERM KEYS";
        c.put((COLS - title.len() as i32) / 2, 2, title, LCYAN, BLACK);
        let per_column = (ROWS - 8) as usize;
        for (i, (key, label)) in entries.iter().enumerate().take(per_column * 2) {
            let column = (i / per_column) as i32;
            let y = 5 + (i % per_column) as i32;
            let x = 3 + column * 39;
            c.field(x, y, 12, key, WHITE, BLACK);
            c.field(x + 13, y, 24, label, GRAY, BLACK);
        }
        let foot = "Press any key to go back";
        c.put((COLS - foot.len() as i32) / 2, ROWS - 2, foot, DARK, BLACK);
        c.show(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ppm(canvas: &TextCanvas, path: &str) {
        let rect = Rectangle::from(0, 0, COLS, ROWS);
        let (size, pixels) = canvas.buffer.render_to_rgba_raw(&RenderOptions::from(rect), false);
        let mut out = format!("P6 {} {} 255\n", size.width, size.height).into_bytes();
        for px in pixels.chunks_exact(4) {
            out.extend_from_slice(&px[..3]);
        }
        std::fs::write(path, out).unwrap();
    }

    fn entry(name: &str, address: &str) -> Address {
        let mut a = Address::default();
        a.system_name = name.into();
        a.address = address.into();
        a
    }

    #[test]
    fn render_directory_and_help() {
        let entries = vec![
            entry("Shadowscope", "bbs.shadowscope.com:23"),
            entry("Sqz proboard test", "doug.modernpascal.com:5000"),
            entry("Test Proboard Server", "192.168.86.72"),
            entry("The Titantic BBS Telnet", "ttb.rgbbs.info"),
            entry("Bottomless Abyss", "bbs.bottomlessabyss.net:2023"),
        ];
        let context = egui::Context::default();
        let mut dir = ClassicDirectory::default();
        dir.open();
        context.run_ui(egui::RawInput::default(), |ui| {
            dir.show(ui, &entries, false, false);
        })
        .textures_delta
        .clear();
        if let Ok(path) = std::env::var("CLASSIC_PPM") {
            ppm(&dir.canvas, &format!("{path}/dir.ppm"));
        }
        // typing jumps, Enter dials the selected row
        let events = vec![
            egui::Event::Text("t".into()),
            egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() },
        ];
        let mut got = None;
        context.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
            got = dir.show(ui, &entries, false, true);
        })
        .textures_delta
        .clear();
        assert!(matches!(got, Some(DirectoryAction::Dial(a)) if a.system_name == "Test Proboard Server"));
        let mut help = ClassicHelp::default();
        help.open = true;
        let list = vec![("Alt+D".to_string(), "Dialing Directory".to_string()), ("Alt+X".to_string(), "Exit".to_string())];
        context
            .run_ui(egui::RawInput::default(), |ui| help.show(ui, &list, false))
            .textures_delta
            .clear();
        if let Ok(path) = std::env::var("CLASSIC_PPM") {
            ppm(&help.canvas, &format!("{path}/help.ppm"));
        }
    }
}
