# IcyTerm - Shadowscope build (branch `shadowscope`)

Changes made for Shadowscope BBS on top of IcyTerm 0.9.2 (rmiles7721/icy_tools).

## Folders you can move

By default IcyTerm keeps everything in `%APPDATA%\GitHub\icy_term\config`.  Any folder can be
moved; the first of these that sets it wins:

1. command line: `--config-dir <dir>`, `--cache-dir <dir>`, `--log-dir <dir>`
   (and the older `--config <options.toml>`, `--phonebook <phonebook.toml>`)
2. environment: `ICY_TERM_CONFIG_DIR`, `ICY_TERM_CACHE_DIR`, `ICY_TERM_LOG_DIR`
3. `paths.toml` next to `icy_term.exe` (portable install)
4. `paths.toml` in the default config folder

```toml
config_dir = 'D:\apps\icyterm\config'    # options.toml + phonebook.toml (+ cache, logs unless set)
cache_dir  = 'cache'                     # relative = relative to paths.toml's folder
log_dir    = 'D:\apps\icyterm\logs'
```

`%VAR%`, `$VAR` and `~` work in paths.  Settings > Paths shows where everything is and has a
"Folders" box that writes `paths.toml` (takes effect after a restart; a new config folder gets a
copy of the current options and phonebook).

## MCP server

* `--mcp-port 3000` as before (http://127.0.0.1:3000/, Streamable HTTP).
* `--mcp-host 0.0.0.0 --mcp-token <secret>` lets other computers on the LAN use it.  A token is
  required for anything but 127.0.0.1; clients send `Authorization: Bearer <secret>`
  (or `?token=<secret>`).  Also `ICY_TERM_MCP_TOKEN`.
* MCP requests are now handled while the window is minimized (before, they waited for a redraw).

## Sound

* **TAP** (bbs-common's terminal audio protocol, `APC A ...`, with `rg-mix-1`): query, chunked
  uploads (raw/s16le, ogg/opus), play / pause / stop with volume, loops and fades, delete.
  Two buses on mixer channels 14 and 15, clips in patch slots 192-239.
* **TAP+** (TERMinator's `OSC 800`, the audio half, as RGTerm plays it): cache (http/https
  download into the BBS's cache folder\tapplus, 50 MB max, plain file names only), play, queue
  (with gap), stop, stopall, pause, resume, volume, fade (to 0 = stop).  Channels 0-3 = mixer
  channels 10-13, files in slots 128-190.  WAV/MP3/OGG/FLAC.  Not supported: seek, pictures,
  video, tiles, visualizer.
* New mixer command `Pause` (pause / resume a channel in place).

## Pictures

* **Kitty graphics** (`APC G`): a=t/T/p/q/d, f=100 (PNG) / 24 / 32, o=z, chunked (m=1),
  q=1/2, c=/r= scaling, C=1.  Animation (a=a/f/c) answers ENOTSUP so doors fall back.
  `d=a`/`d=A` clears every picture; other delete selectors are acknowledged only.

## Screen

* VGA 40x25 and 40x45 screen modes in the mode lists (Shadowscope's 40-column screens are 40x45).
* `CSI Pn I` (CHT, forward tabs) and `CSI 18 t` (report text area size: `CSI 8 ; rows ; cols t`).

## CTerm (SyncTERM) gaps still open

Checked against Synchronet's `src/conio/cterm.adoc` (2026-12-19) with
`cargo test -p icy_parser_core --test cterm_coverage -- --ignored --nocapture`:

* ESC F / ESC G (SSA/ESA), ESC J (VTS), ESC S (STS)
* `CSI ? 67 h` DECBKM (backarrow sends BS or DEL)
* `CSI = Ps $ p` (CTerm mode request), `CSI ? Ps s` (CTSMS - clashes with nothing, but `CSI ? u`
  clashes with Kitty's keyboard query)
* DECCARA `$r`, DECRARA `$t`, DECCRA `$v`, DECSACE `*x`
* CTOSF `CSI = {` (deprecated font upload)
* SyncTERM audio: `Queue` keeps the slot's sound (the spec empties it); `A;Wait`, crossfade `X`,
  `Flush O=` fade and `Volume T=` ramps are not implemented.

## Not done

* DDO-F/X (Locatha's LI-TERM F/X protocol): far too large for one pass - RGTerm's own
  implementation covers detection, resource packs, a 640x480 graphics engine, sprites, FLI
  movies, 3D views, MOD/S3M music.  Use RGTerm for those doors.
* ANSI.SYS `ESC [ = 0..3 h` 40/80-column switching: CTerm uses `CSI = 1 h` / `= 2 h` for key
  reporting, so IcyTerm keeps the CTerm meaning.  `CSI 8 ; rows ; cols t` resizes instead.

## Classic look (RGTerm / NetRunner / BadTerm style)

On by default (Settings > Terminal > "Classic look"); turn it off for the normal IcyTerm look.

- No toolbar: the terminal fills the window.  **Alt+Y** shows/hides the status bar (remembered).
- **Alt+D** opens a text-mode dialing directory drawn in the VGA font: ICYTERM logo,
  Name / Host / Port / Term columns, highlight bar, key bar.  It opens at start-up and again
  when a call ends.  Keys: arrows, PgUp/PgDn, Home/End, type the start of a name to jump,
  **Enter** connect, **Esc** close, **Alt+E** (or Insert) edit/add in the normal directory
  (you come back to the text one after), **Alt+O / Alt+C** settings, **Alt+Z** help, **Alt+X** exit.
  It uses the same phonebook, in phonebook order; `*` marks favourites.
- **Alt+Z** shows every key on a text screen (any key goes back).  F1 is still the full help.
- Settings stay the normal IcyTerm window (Alt+O).

Code: `crates/icy_term/src/bin/icy_term_egui/classic.rs` (+ hooks in `icy_term_app.rs`,
hotkeys `app.classic_help` / `app.status_bar`, options `classic_ui` / `show_status_bar`).

## Quick screenshots (Alt+I)

Alt+I saves the screen at once as `<BBS name>-<YYYY-MM-DD>-<HHMMSS>.<ext>` and shows "Saved ..."
in the corner for 3 seconds.  Settings > Paths > "Screenshots (Alt+I)": format (PNG by default;
any export format: ANSI, XBin, GIF, ...), folder (empty = the capture folder), and "Ask for
name and format each time" to get the old export dialog back.  The menu's Save Screen still
opens the dialog.

Alt+letter hotkeys no longer also send the letter to the BBS (Windows sends the letter as text
right after the key; the hotkey now drops it).
