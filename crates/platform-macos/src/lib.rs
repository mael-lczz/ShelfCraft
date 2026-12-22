//! Intégration à macOS : volumes, HEIC, Finder, clavier, couleurs de l'écran.
#![cfg(target_os = "macos")]

mod image;
mod screen;
mod volumes;

pub use screen::use_display_p3;

use shelfcraft_core::{Pixels, Platform, Volume};
use std::path::Path;

pub struct Mac;

struct Awake(std::process::Child);
impl Drop for Awake {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Platform for Mac {
    fn volumes(&self) -> Vec<Volume> {
        volumes::list()
    }
    fn decode_heic(&self, path: &Path, max: u32) -> Result<Pixels, String> {
        image::decode(path, max)
    }
    fn reveal(&self, path: &Path) {
        let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(path).spawn();
    }
    fn eject(&self, mount: &Path) -> Result<(), String> {
        volumes::eject(mount)
    }
    fn trash(&self, path: &Path) -> Result<(), String> {
        volumes::trash(path)
    }
    fn trash_to(&self, path: &Path) -> Result<Option<std::path::PathBuf>, String> {
        volumes::trash_to(path)
    }
    fn copy_attributes(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        use std::os::unix::ffi::OsStrExt;
        let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(std::io::Error::from);
        let (a, b) = (c(from)?, c(to)?);
        // Droits, étiquettes et commentaires du Finder, dates.
        // SAFETY: deux chaînes C valides pendant l'appel ; aucun état n'est demandé.
        if unsafe { libc::copyfile(a.as_ptr(), b.as_ptr(), std::ptr::null_mut(), libc::COPYFILE_METADATA) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let m = std::fs::metadata(from)?;
        let mut t = std::fs::FileTimes::new().set_modified(m.modified()?);
        if let Ok(c) = m.created() {
            t = std::os::macos::fs::FileTimesExt::set_created(t, c);
        }
        std::fs::File::open(to)?.set_times(t)
    }
    fn rename_new(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        use std::os::unix::ffi::OsStrExt;
        let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(std::io::Error::from);
        let (a, b) = (c(from)?, c(to)?);
        // SAFETY: deux chaînes C valides pendant l'appel.
        if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL) } == 0 {
            return Ok(());
        }
        let e = std::io::Error::last_os_error();
        // exFAT et certains partages ne connaissent pas cette option.
        if matches!(e.raw_os_error(), Some(libc::ENOTSUP | libc::EINVAL)) { shelfcraft_core::platform::rename_new(from, to) } else { Err(e) }
    }
    fn free_space(&self, path: &Path) -> Option<u64> {
        volumes::free(path)
    }
    fn uncached(&self, file: &std::fs::File) {
        use std::os::fd::AsRawFd;
        // SAFETY: le descripteur est ouvert pendant l'appel, qui ne touche pas à la mémoire.
        unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) };
    }
    fn keep_awake(&self) -> Option<Box<dyn Send>> {
        // S'arrête aussi avec l'app, même si elle se ferme brutalement.
        let me = std::process::id().to_string();
        let c = std::process::Command::new("/usr/bin/caffeinate").args(["-i", "-w", &me]).spawn().ok()?;
        Some(Box::new(Awake(c)))
    }
    fn local_offset(&self, secs: i64) -> i64 {
        objc2::rc::autoreleasepool(|_| {
            let d = objc2_foundation::NSDate::dateWithTimeIntervalSince1970(secs as f64);
            objc2_foundation::NSTimeZone::localTimeZone().secondsFromGMTForDate(&d) as i64
        })
    }
    fn caps_lock(&self) -> bool {
        objc2_app_kit::NSEvent::modifierFlags_class().contains(objc2_app_kit::NSEventModifierFlags::CapsLock)
    }
    fn wide_color(&self) -> bool {
        true
    }
}
