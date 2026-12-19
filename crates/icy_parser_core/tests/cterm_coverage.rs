//! Prints which CTerm (SyncTERM, src/conio/cterm.adoc) sequences the ANSI parser handles.
//! Run: cargo test -p icy_parser_core --test cterm_coverage -- --ignored --nocapture
use icy_parser_core::*;

#[derive(Default)]
struct Probe {
    printed: usize,
    handled: usize,
    errors: Vec<String>,
}
impl CommandSink for Probe {
    fn print(&mut self, text: &[u8]) {
        self.printed += text.len();
    }
    fn emit(&mut self, _cmd: TerminalCommand) {
        self.handled += 1;
    }
    fn device_control(&mut self, _d: DeviceControlString) {
        self.handled += 1;
    }
    fn operating_system_command(&mut self, _o: OperatingSystemCommand) {
        self.handled += 1;
    }
    fn aps(&mut self, _d: &[u8]) {
        self.handled += 1;
    }
    fn request(&mut self, _r: TerminalRequest) {
        self.handled += 1;
    }
    fn play_music(&mut self, _m: AnsiMusic) {
        self.handled += 1;
    }
    fn report_error(&mut self, e: ParseError, _l: ErrorLevel) {
        self.errors.push(e.to_string());
    }
}

#[test]
#[ignore]
fn cterm_coverage() {
    let cases: &[(&str, &str)] = &[
        ("ESC F SSA", "\x1bF"),
        ("ESC G ESA", "\x1bG"),
        ("ESC H HTS", "\x1bH"),
        ("ESC J VTS", "\x1bJ"),
        ("ESC S STS", "\x1bS"),
        ("ESC X SOS", "\x1bXhello\x1b\\"),
        ("ESC ^ PM", "\x1b^hello\x1b\\"),
        ("ESC c RIS", "\x1bc"),
        ("ESC : ESCST", "\x1b_x\x1b:"),
        ("CSI SP @ SL", "\x1b[2 @"),
        ("CSI SP A SR", "\x1b[2 A"),
        ("CSI SP D FNT", "\x1b[0;5 D"),
        ("CSI I CHT", "\x1b[2I"),
        ("CSI Y CVT", "\x1b[2Y"),
        ("CSI Z CBT", "\x1b[2Z"),
        ("CSI ` HPA", "\x1b[5`"),
        ("CSI a HPR", "\x1b[5a"),
        ("CSI b REP", "x\x1b[5b"),
        ("CSI < c CTDA", "\x1b[<c"),
        ("CSI SP d TSR", "\x1b[5 d"),
        ("CSI e VPR", "\x1b[2e"),
        ("CSI g TBC", "\x1b[3g"),
        ("CSI j HPB", "\x1b[2j"),
        ("CSI k VPB", "\x1b[2k"),
        ("CSI ? S XTSRGA", "\x1b[?2;1S"),
        ("CSI = 255 h", "\x1b[=255h"),
        ("CSI = 1 h", "\x1b[=1h"),
        ("CSI = 4 h", "\x1b[=4h"),
        ("CSI ? 69 h DECLRMM", "\x1b[?69h"),
        ("CSI ? 7 h", "\x1b[?7h"),
        ("CSI ? 25 l", "\x1b[?25l"),
        ("CSI ? 31 h", "\x1b[?31h"),
        ("CSI ? 32 h", "\x1b[?32h"),
        ("CSI ? 33 h", "\x1b[?33h"),
        ("CSI ? 34 h", "\x1b[?34h"),
        ("CSI ? 35 h", "\x1b[?35h"),
        ("CSI ? 67 h DECBKM", "\x1b[?67h"),
        ("CSI ? 80 h DECSDM", "\x1b[?80h"),
        ("CSI ? 1000 h mouse", "\x1b[?1000h"),
        ("CSI ? 1006 h SGR mouse", "\x1b[?1006h"),
        ("CSI ? 2004 h paste", "\x1b[?2004h"),
        ("CSI ? 9 h X10 mouse", "\x1b[?9h"),
        ("CSI n DSR", "\x1b[6n"),
        ("CSI = 1 n CTSMRR", "\x1b[=1n"),
        ("CSI = 2 n", "\x1b[=2n"),
        ("CSI = 3 n", "\x1b[=3n"),
        ("CSI = 7 n audio", "\x1b[=7n"),
        ("CSI ? 62 n DECDSR", "\x1b[?62n"),
        ("CSI ? 63 n", "\x1b[?63;1n"),
        ("CSI $ p DECRQM", "\x1b[4$p"),
        ("CSI = $ p", "\x1b[=4$p"),
        ("CSI ? $ p", "\x1b[?7$p"),
        ("CSI SP q DECSCUSR", "\x1b[2 q"),
        ("CSI $ r DECCARA", "\x1b[1;1;5;5;1$r"),
        ("CSI * r DECSCS", "\x1b[;8*r"),
        ("CSI s DECSLRM", "\x1b[5;20s"),
        ("CSI s SCOSC", "\x1b[s"),
        ("CSI ? s CTSMS", "\x1b[?7s"),
        ("CSI t CT24BC", "\x1b[1;255;0;0t"),
        ("CSI $ t DECRARA", "\x1b[1;1;5;5;1$t"),
        ("CSI u SCORC", "\x1b[u"),
        ("CSI ? u CTRMS", "\x1b[?7u"),
        ("CSI $ v DECCRA", "\x1b[1;1;5;5;1;10;10;1$v"),
        ("CSI 2 $ w DECTABSR", "\x1b[2$w"),
        ("CSI $ x DECFRA", "\x1b[42;1;1;5;5$x"),
        ("CSI * x DECSACE", "\x1b[2*x"),
        ("CSI * y DECRQCRA", "\x1b[1;1;1;1;5;5*y"),
        ("CSI $ z DECERA", "\x1b[1;1;5;5$z"),
        ("CSI * z DECINVM", "\x1b[1*z"),
        ("CSI = { CTOSF", "\x1b[=1;0{"),
        ("CSI $ } DECSASD", "\x1b[1$}"),
        ("CSI $ ~ DECSSDT", "\x1b[2$~"),
        ("CSI ' } DECIC", "\x1b[2'}"),
        ("CSI ' ~ DECDC", "\x1b[2'~"),
        ("CSI 8 t resize", "\x1b[8;25;80t"),
        ("CSI 14 t", "\x1b[14t"),
        ("CSI 16 t", "\x1b[16t"),
        ("CSI 18 t", "\x1b[18t"),
        ("DCS CTerm:Font", "\x1bPCTerm:Font:42:AAAA\x1b\\"),
        ("DCS sixel", "\x1bPq#0;2;0;0;0#0!10~\x1b\\"),
        ("DCS $ q DECRQSS", "\x1bP$qm\x1b\\"),
        ("DCS ! z DECDMAC", "\x1bP1;0!zhello\x1b\\"),
        ("OSC 4", "\x1b]4;1;rgb:ff/00/00\x1b\\"),
        ("OSC 104", "\x1b]104\x1b\\"),
        ("OSC 10 ?", "\x1b]10;?\x1b\\"),
        ("OSC 8", "\x1b]8;;http://x\x1b\\"),
        ("APC SyncTERM:VER", "\x1b_SyncTERM:VER\x1b\\"),
        ("APC Q;JXL", "\x1b_SyncTERM:Q;JXL\x1b\\"),
        ("CSI = M CTSAM", "\x1b[=1M"),
        ("CSI N music", "\x1b[NMFT120CDE\x0e"),
        ("CSI | music", "\x1b[|CDE\x0e"),
    ];
    for (name, seq) in cases {
        let mut p = AnsiParser::new();
        let mut s = Probe::default();
        p.parse(seq.as_bytes(), &mut s);
        let status = if !s.errors.is_empty() {
            format!("ERROR {}", s.errors.join(" | "))
        } else if s.handled == 0 && s.printed > 0 {
            "PRINTED (not recognised)".to_string()
        } else if s.handled == 0 {
            "ignored silently".to_string()
        } else {
            format!("handled ({})", s.handled)
        };
        println!("{name:22} {status}");
    }
}
