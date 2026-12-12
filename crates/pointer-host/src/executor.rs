//! Eksekutor input: satu-satunya tempat perintah menyentuh OS.
//! Windows nyata (SendInput via enigo); platform lain stub agar workspace tetap build.

use pointer_core::{Btn, Command, SlideKey};

#[cfg(windows)]
pub struct Executor {
    inner: Option<enigo::Enigo>,
}

#[cfg(not(windows))]
pub struct Executor;

impl Executor {
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            Self { inner: enigo::Enigo::new(&enigo::Settings::default()).ok() }
        }
        #[cfg(not(windows))]
        {
            Self
        }
    }

    /// Kembalikan true bila perintah berhasil dikirim ke OS.
    pub fn execute(&mut self, cmd: &Command) -> bool {
        #[cfg(windows)]
        {
            use enigo::{
                Axis, Button, Coordinate, Direction, Enigo as _, Keyboard as _, Key, Mouse as _,
            };
            let Some(e) = self.inner.as_mut() else { return false };
            let clamp = |v: i32, lo: i32, hi: i32| v.clamp(lo, hi);
            let btn = |b: Btn| if b == Btn::Left { Button::Left } else { Button::Right };
            let ok = match cmd {
                Command::Move { dx, dy } => {
                    e.move_mouse(clamp(*dx, -400, 400), clamp(*dy, -400, 400), Coordinate::Rel).is_ok()
                }
                Command::Click { btn: b } => e.button(btn(*b), Direction::Click).is_ok(),
                Command::Down { btn: b } => e.button(btn(*b), Direction::Press).is_ok(),
                Command::Up { btn: b } => e.button(btn(*b), Direction::Release).is_ok(),
                Command::Scroll { dy } => e.scroll(clamp(*dy, -50, 50), Axis::Vertical).is_ok(),
                Command::Key { key } => press_slide_key(e, *key),
                Command::Laser { .. } => true, // ditangani pemanggil (window overlay)
            };
            ok
        }
        #[cfg(not(windows))]
        {
            let _ = cmd;
            false
        }
    }

    /// Lepas semua tombol yang mungkin tertahan (keselamatan saat sesi putus).
    pub fn release_all(&mut self) {
        #[cfg(windows)]
        {
            use enigo::{Button, Direction, Enigo as _, Mouse as _};
            if let Some(e) = self.inner.as_mut() {
                let _ = e.button(Button::Left, Direction::Release);
                let _ = e.button(Button::Right, Direction::Release);
            }
        }
    }

    /// Posisi kursor absolut (untuk overlay laser mengikuti kursor).
    pub fn location(&self) -> (i32, i32) {
        #[cfg(windows)]
        {
            use enigo::{Enigo as _, Mouse as _};
            self.inner.as_ref().and_then(|e| e.location().ok()).unwrap_or((0, 0))
        }
        #[cfg(not(windows))]
        {
            (0, 0)
        }
    }
}

impl Default for Executor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(windows)]
fn press_slide_key(e: &mut enigo::Enigo, key: SlideKey) -> bool {
    use enigo::{Direction, Enigo as _, Keyboard as _, Key};
    let click = |e: &mut enigo::Enigo, k: Key| e.key(k, Direction::Click).is_ok();
    match key {
        SlideKey::Next => click(e, Key::RightArrow),
        SlideKey::Prev => click(e, Key::LeftArrow),
        SlideKey::Esc => click(e, Key::Escape),
        SlideKey::F5 => click(e, Key::F5),
        SlideKey::Black => click(e, Key::Unicode('b')),
        SlideKey::White => click(e, Key::Unicode('w')),
        SlideKey::Home => click(e, Key::Home),
        SlideKey::End => click(e, Key::End),
        SlideKey::VolUp => click(e, Key::VolumeUp),
        SlideKey::VolDown => click(e, Key::VolumeDown),
        SlideKey::Mute => click(e, Key::VolumeMute),
        SlideKey::LaserPpt => {
            let _ = e.key(Key::Control, Direction::Press);
            let r = e.key(Key::Unicode('l'), Direction::Click).is_ok();
            let _ = e.key(Key::Control, Direction::Release);
            r
        }
    }
}

/// Apakah PowerPoint sedang berjalan? (dipakai status "presentasi aktif")
pub fn ppt_active() -> bool {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use sysinfo::{ProcessRefreshKind, RefreshKind, System};
        let Ok(mut sys) = System::new_with_specifics(
            RefreshKind::nothing().with_processes(ProcessRefreshKind::everything()),
        ) else {
            return false;
        };
        let found = sys.processes_by_exact_name(OsStr::new("POWERPNT.EXE")).next().is_some();
        found
    }
    #[cfg(not(windows))]
    false
}
