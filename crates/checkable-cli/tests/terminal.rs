#![cfg(target_os = "linux")]

use rustix::fs::{OFlags, fcntl_setfl};
use rustix::process::{Pid, Signal, kill_process};
use rustix::pty::{OpenptFlags, ioctl_tiocgptpeer, openpt, unlockpt};
use rustix::termios::{Winsize, tcgetattr, tcsetwinsize};
use std::fs::File;
use std::io::Read;
use std::process::Command;
use std::time::{Duration, Instant};

#[test]
fn closing_the_terminal_stops_the_animation() {
    exercise(None);
}

#[test]
fn external_signals_restore_the_cursor_and_line_input() {
    for signal in [Signal::TERM, Signal::HUP, Signal::INT, Signal::QUIT] {
        exercise(Some(signal));
    }
}

#[test]
fn a_script_can_run_check_in_a_background_process_group() {
    let (mut master, tty) = terminal();
    let mut child = Command::new("setsid")
        .args([
            "--ctty",
            "sh",
            "-c",
            "timeout -k 1 1 \"$1\"; exit $?",
            "sh",
            env!("CARGO_BIN_EXE_check"),
        ])
        .env_remove("CI")
        .env_remove("NO_COLOR")
        .env("TERM", "xterm-256color")
        .stdin(tty.try_clone().unwrap())
        .stdout(tty)
        .spawn()
        .unwrap();
    let mut data = Vec::new();
    let mut buf = [0; 8192];
    while let Ok(n @ 1..) = master.read(&mut buf) {
        data.extend_from_slice(&buf[..n]);
    }
    assert!(child.wait().unwrap().success());
    let text = String::from_utf8(data).unwrap();
    assert!(text.contains("check docs first-check"));
    assert!(!text.contains("\x1b[?25l"));
}

fn terminal() -> (File, File) {
    let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
    let master = File::from(openpt(flags).unwrap());
    unlockpt(&master).unwrap();
    let tty = File::from(ioctl_tiocgptpeer(&master, flags).unwrap());
    tcsetwinsize(
        &tty,
        Winsize {
            ws_row: 36,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        },
    )
    .unwrap();
    (master, tty)
}

fn exercise(signal: Option<Signal>) {
    let (master, tty) = terminal();
    fcntl_setfl(&master, OFlags::NONBLOCK).unwrap();
    let before = tcgetattr(&tty).unwrap();
    let mut child = Command::new("setsid")
        .args(["--ctty", env!("CARGO_BIN_EXE_check")])
        .env_remove("CI")
        .env_remove("NO_COLOR")
        .env("TERM", "xterm-256color")
        .stdin(tty.try_clone().unwrap())
        .stdout(tty.try_clone().unwrap())
        .spawn()
        .unwrap();
    let mut data = Vec::new();
    let mut buf = [0; 8192];
    let mut master = Some(master);
    let mut triggered = false;
    let start = Instant::now();
    let exit = loop {
        let status = child.try_wait().unwrap();
        if let Some(tty) = &mut master {
            while let Ok(n @ 1..) = tty.read(&mut buf) {
                data.extend_from_slice(&buf[..n]);
            }
        }
        if let Some(status) = status {
            break status;
        }
        if !triggered && data.windows(16).any(|w| w == b"Press any key to") {
            triggered = true;
            if let Some(sig) = signal {
                kill_process(Pid::from_child(&child), sig).unwrap();
            } else {
                master = None;
            }
        }
        if start.elapsed() > Duration::from_secs(2) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("animation still running after {signal:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(triggered);
    if let Some(sig) = signal {
        let after = tcgetattr(&tty).unwrap();
        assert!(data.ends_with(b"\x1b[?25h"), "cursor still hidden after {signal:?}");
        assert_eq!(exit.code(), Some(128 + sig.as_raw()));
        assert_eq!(before.local_modes, after.local_modes);
        assert_eq!(before.input_modes, after.input_modes);
        assert_eq!(before.output_modes, after.output_modes);
    }
}
