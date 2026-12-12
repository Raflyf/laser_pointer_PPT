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
        process_running("POWERPNT.EXE")
    }
    #[cfg(not(windows))]
    false
}

/// Deteksi proses berdasarkan nama exe via snapshot Toolhelp32 — jauh lebih murah
/// daripada membangun ulang tabel proses sysinfo tiap polling (CPU/RAM idle).
#[cfg(windows)]
fn process_running(exe_name: &str) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut std::ffi::c_void;
        fn Process32FirstW(handle: *mut std::ffi::c_void, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(handle: *mut std::ffi::c_void, entry: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    let target: Vec<u16> = OsStr::new(exe_name).encode_wide().collect();

    // SAFETY: handle snapshot dimiliki selama iterasi & ditutup sebelum return;
    // entri diinisialisasi penuh (dw_size diset) sebelum Process32FirstW.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap as isize == -1 {
            return false;
        }
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        };
        let mut found = Process32FirstW(snap, &mut entry) != 0;
        while found {
            let len = entry.sz_exe_file.iter().position(|&c| c == 0).unwrap_or(260);
            let name_wide = &entry.sz_exe_file[..len];
            let fold = |c: u16| -> u16 {
                if (b'A' as u16..=b'Z' as u16).contains(&c) { c + 32 } else { c }
            };
            if name_wide.len() == target.len()
                && name_wide
                    .iter()
                    .zip(target.iter())
                    .all(|(a, b)| fold(*a) == fold(*b))
            {
                CloseHandle(snap);
                return true;
            }
            found = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
        false
    }
}

#[cfg(all(test, windows))]
mod tests_process {
    use super::process_running;

    #[test]
    fn detects_running_and_missing_processes() {
        assert!(process_running("explorer.exe"), "explorer.exe pasti jalan di sesi Windows interaktif");
        assert!(!process_running("POWERPNT.EXE.tidak-ada-xyz.exe"));
    }
}
