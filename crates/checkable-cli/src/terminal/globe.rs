use super::Screen;
use crate::output::Outcome;
use flate2::read::ZlibDecoder;
use rustix::process::getpgrp;
use rustix::termios::{OptionalActions, SpecialCodeIndex, Termios, tcgetattr, tcgetpgrp, tcgetwinsize, tcsetattr};
use signal_hook::consts::{SIGCONT, SIGHUP, SIGINT, SIGQUIT, SIGTERM};
use std::fmt::Write as _;
use std::io::{self, IsTerminal, Read, Write};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

const LOOP: usize = 72;
const STILL: usize = 216;
const STRIDE: usize = 8;
const FADE: usize = 14;
const ROWS: usize = 21;
const PALETTE: [&str; 8] = [
    "",
    "",
    "97;164;147",
    "40;80;73",
    "255;184;92",
    "150;104;52",
    "96;142;130",
    "74;130;119",
];

// Zlib: height, width, count, then two planes per frame (style and glyph),
// XORed with the previous frame. The second reel has one exit per eight poses.
struct Reel {
    width: usize,
    cells: Vec<u8>,
}

impl Reel {
    fn load(wide: bool, ending: bool) -> io::Result<Self> {
        let data: &[u8] = match (wide, ending) {
            (true, false) => include_bytes!("globe-wide.bin"),
            (false, false) => include_bytes!("globe-narrow.bin"),
            (true, true) => include_bytes!("globe-wide-end.bin"),
            (false, true) => include_bytes!("globe-narrow-end.bin"),
        };
        let mut input = ZlibDecoder::new(data);
        let mut header = [0; 3];
        input.read_exact(&mut header)?;
        let [rows, width, count] = header.map(usize::from);
        let size = rows * width * 2;
        let mut cells = vec![0; size * count];
        input.read_exact(&mut cells)?;
        for i in size..cells.len() {
            cells[i] ^= cells[i - size];
        }
        Ok(Self { width, cells })
    }

    fn draw(&self, frame: usize) -> String {
        let size = ROWS * self.width;
        let (styles, glyphs) = self.cells[frame * 2 * size..].split_at(size);
        let mut out = String::new();
        for y in 0..ROWS {
            if y != 0 {
                out.push('\n');
            }
            out.push(' ');
            let mut last = 0;
            let start = y * self.width;
            let end = styles[start..start + self.width].iter().rposition(|&kind| kind != 0);
            for i in start..start + end.map_or(0, |x| x + 1) {
                let kind = styles[i];
                let code = glyphs[i];
                if kind != 0 && kind != last {
                    // Use the terminal's own foreground for text and highlights on light and dark themes.
                    match kind {
                        2 => out.push_str("\x1b[0;1m"),
                        1 | 9 => out.push_str("\x1b[0m"),
                        _ => {
                            let _ = write!(out, "\x1b[0;38;2;{}m", PALETTE[usize::from(kind & 7)]);
                        }
                    }
                    last = kind;
                }
                if kind & 8 != 0 {
                    out.push(char::from_u32(0x2800 + u32::from(code)).unwrap());
                } else if kind == 1 && code.is_ascii_digit() {
                    // The first revealed digit anchors the live version label.
                    out.push_str(env!("CARGO_PKG_VERSION"));
                    break;
                } else {
                    out.push(char::from(code));
                }
            }
            out.push_str("\x1b[0m\x1b[K");
        }
        out
    }
}

fn next(frame: usize, stopping: bool) -> Option<usize> {
    if stopping {
        if frame < LOOP {
            return Some((frame + 3).min(LOOP));
        }
        if frame < STILL && (frame - LOOP).is_multiple_of(STRIDE) {
            return Some(STILL + 1 + (frame - LOOP) / STRIDE * FADE);
        }
        if frame > STILL && (frame - STILL).is_multiple_of(FADE) {
            return None;
        }
    }
    Some(if frame == STILL - 1 { LOOP } else { frame + 1 })
}

struct Session {
    original: Termios,
    signal: Arc<AtomicUsize>,
    resumed: Arc<AtomicBool>,
}

impl Session {
    fn start() -> io::Result<Self> {
        let original = tcgetattr(io::stdin())?;
        let signal = Arc::new(AtomicUsize::new(0));
        // Only the animation installs handlers, before touching the terminal. The main loop does all I/O.
        for sig in [SIGINT, SIGTERM, SIGHUP, SIGQUIT] {
            signal_hook::flag::register_usize(sig, signal.clone(), sig as usize)?;
        }
        let resumed = Arc::new(AtomicBool::new(false));
        signal_hook::flag::register(SIGCONT, resumed.clone())?;
        let session = Self {
            original,
            signal,
            resumed,
        };
        session.enable_input()?;
        Ok(session)
    }

    fn enable_input(&self) -> io::Result<()> {
        let mut raw = self.original.clone();
        raw.make_raw();
        // Sample input once per frame. Never wait for a byte on a disconnected terminal.
        raw.special_codes[SpecialCodeIndex::VMIN] = 0;
        raw.special_codes[SpecialCodeIndex::VTIME] = 0;
        tcsetattr(io::stdin(), OptionalActions::Now, &raw)?;
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if tcgetpgrp(io::stdin()) == Ok(getpgrp()) {
            let _ = tcsetattr(io::stdin(), OptionalActions::Now, &self.original);
        }
        let mut out = io::stdout().lock();
        if out.is_terminal() {
            let _ = write!(out, "\x1b[0m\r\x1b[K\x1b[?25h");
            let _ = out.flush();
        }
    }
}

fn layout(screen: &Screen, help: &str, height: usize) -> Option<bool> {
    let wide = screen.width >= 65;
    let label = if wide { 50 } else { 28 };
    (screen.width >= 40
        && screen.width > label + env!("CARGO_PKG_VERSION").len()
        && height >= ROWS + 3 + help.lines().count())
    .then_some(wide)
}

pub(super) fn show(screen: &Screen, start: bool, plain: String, help: &str) -> Outcome {
    let Some((_, h)) = terminal_size::terminal_size_of(io::stdout()) else {
        return Outcome::Text(plain);
    };
    let Some(wide) = layout(screen, help, usize::from(h.0)) else {
        return Outcome::Text(plain);
    };
    let Ok(reel) = Reel::load(wide, false) else {
        return Outcome::Text(plain);
    };
    // A background group can have a real tty, but changing its mode can stop the job with SIGTTOU.
    if start
        && tcgetpgrp(io::stdin()) == Ok(getpgrp())
        && let Ok(session) = Session::start()
    {
        return match session.play(reel, wide, help.to_owned()) {
            Ok(outcome) => outcome,
            Err(_) if !io::stdout().is_terminal() => Outcome::Text(String::new()),
            Err(_) => Outcome::Text(plain),
        };
    }
    Outcome::Text(format!("{}\n{help}", reel.draw(STILL)))
}

impl Session {
    fn play(&self, mut reel: Reel, mut wide: bool, mut help: String) -> io::Result<Outcome> {
        let mut endings = Reel::load(wide, true)?;
        let mut out = io::stdout().lock();
        let mut size = tcgetwinsize(io::stdout())?;
        write!(out, "\x1b[?25l")?;
        let mut redraw = true;
        let mut frame = 0;
        let mut stopping = false;
        let mut deadline = Instant::now();
        loop {
            let image = if frame > STILL {
                endings.draw(frame - STILL - 1)
            } else {
                reel.draw(frame)
            };
            let up = ROWS + 1 + help.lines().count();
            if redraw {
                let hint = if stopping {
                    "Returning to shell…"
                } else {
                    "Press any key to return"
                };
                write!(
                    out,
                    "{}\r\n{}\r\n\x1b[2m{hint}\x1b[0m\r",
                    image.replace('\n', "\r\n"),
                    help.replace('\n', "\r\n")
                )?;
                redraw = false;
            } else {
                // Stay anchored at the hint, leaving the copyable commands untouched.
                write!(
                    out,
                    "\x1b[{up}A{}\r\x1b[{}B",
                    image.replace('\n', "\r\n"),
                    up + 1 - ROWS
                )?;
            }
            out.flush()?;
            deadline = (deadline + Duration::from_secs_f64(1.0 / 24.0)).max(Instant::now());
            std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            if self.resumed.swap(false, Ordering::Relaxed) {
                if tcgetpgrp(io::stdin()) != Ok(getpgrp()) {
                    return Ok(Outcome::Text(String::new()));
                }
                // The shell may have restored canonical input while the job was suspended.
                self.enable_input()?;
            }
            let mut input = [0; 4096];
            let n = rustix::io::read(io::stdin(), &mut input[..])?;
            if n == 0 && !io::stdin().is_terminal() {
                return Ok(Outcome::Text(String::new()));
            }
            let signal = if input[..n].contains(&3) {
                SIGINT
            } else {
                self.signal.load(Ordering::Relaxed) as i32
            };
            if signal != 0 {
                return Ok(Outcome::Printed {
                    out: String::new(),
                    err: String::new(),
                    code: 128 + signal as u8,
                });
            }
            if n > 0 && !stopping {
                write!(out, "\x1b[K\x1b[2mReturning to shell…\x1b[0m\r")?;
                out.flush()?;
                stopping = true;
            }
            let current = tcgetwinsize(io::stdout())?;
            if current.ws_col != size.ws_col || current.ws_row != size.ws_row {
                size = current;
                write!(out, "\x1b[{up}A\x1b[J")?;
                redraw = true;
                let screen = Screen {
                    width: usize::from(size.ws_col),
                    color: true,
                };
                help = screen.shortcuts();
                let Some(new_wide) = layout(&screen, &help, usize::from(size.ws_row)) else {
                    return Ok(Outcome::Text(screen.heading() + &help));
                };
                if wide != new_wide {
                    wide = new_wide;
                    reel = Reel::load(wide, false)?;
                    endings = Reel::load(wide, true)?;
                }
            }
            let Some(step) = next(frame, stopping) else {
                return Ok(Outcome::Text(if redraw {
                    format!("{}\n{help}", endings.draw(frame - STILL - 1))
                } else {
                    String::new()
                }));
            };
            frame = step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animation_loops_and_every_pose_has_a_matching_exit() {
        assert_eq!(next(215, false), Some(72));
        assert_eq!(next(71, true), Some(72));
        for wide in [true, false] {
            let reel = Reel::load(wide, false).unwrap();
            let endings = Reel::load(wide, true).unwrap();
            let version = concat!("check ", env!("CARGO_PKG_VERSION"));
            assert!(reel.draw(STILL).contains(version));
            for pose in (72..216).step_by(8) {
                let mut frame = pose;
                for _ in 0..14 {
                    frame = next(frame, true).unwrap();
                    assert!(endings.draw(frame - STILL - 1).contains(version));
                }
                assert_eq!(next(frame, true), None);
            }
        }
    }
}
