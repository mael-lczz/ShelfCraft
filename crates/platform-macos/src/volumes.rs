//! Volumes montés, leur UUID, leur place libre, leur éjection.

use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::*;
use shelfcraft_core::{Volume, tf, tr};
use std::path::Path;
use std::process::Command;

pub fn list() -> Vec<Volume> {
    autoreleasepool(|_| {
        // SAFETY: constantes de Foundation, toujours présentes.
        let (uuid, name, internal, ejectable, removable, local, locked) = unsafe { (NSURLVolumeUUIDStringKey, NSURLVolumeLocalizedNameKey, NSURLVolumeIsInternalKey, NSURLVolumeIsEjectableKey, NSURLVolumeIsRemovableKey, NSURLVolumeIsLocalKey, NSURLVolumeIsReadOnlyKey) };
        let keys = NSArray::from_slice(&[uuid, name, internal, ejectable, removable, local, locked]);
        let Some(urls) = NSFileManager::defaultManager().mountedVolumeURLsIncludingResourceValuesForKeys_options(Some(&keys), NSVolumeEnumerationOptions::SkipHiddenVolumes) else {
            return Vec::new();
        };
        urls.iter()
            .filter_map(|u| {
                let mount = u.to_file_path()?;
                let v = u.resourceValuesForKeys_error(&keys).ok()?;
                let text = |k: &NSURLResourceKey| -> Option<String> { v.objectForKey(k).and_then(|o: Retained<_>| o.downcast::<NSString>().ok()).map(|s| s.to_string()) };
                let yes = |k: &NSURLResourceKey| v.objectForKey(k).and_then(|o| o.downcast::<NSNumber>().ok()).is_some_and(|n| n.boolValue());
                let name = text(name).unwrap_or_else(|| mount.display().to_string());
                // Les partages réseau n'ont pas d'UUID : leur nom est ce qu'il y a de plus stable.
                let uuid = text(uuid).unwrap_or_else(|| format!("nom:{name}"));
                // Le lecteur de carte d'un MacBook Pro est « interne » : c'est « éjectable » qui compte.
                let out = yes(local) && mount.as_os_str() != "/" && (!yes(internal) || yes(ejectable) || yes(removable));
                Some(Volume { uuid, name, removable: out, read_only: yes(locked), mount })
            })
            .collect()
    })
}

pub fn eject(mount: &Path) -> Result<(), String> {
    let mut last = String::new();
    // Une vignette en cours de lecture suffit à retenir un disque : on laisse le temps de finir.
    for wait in [0, 700, 1500] {
        std::thread::sleep(std::time::Duration::from_millis(wait));
        let o = Command::new("/usr/sbin/diskutil").arg("eject").arg(mount).output().map_err(|e| e.to_string())?;
        if o.status.success() {
            return Ok(());
        }
        last = String::from_utf8_lossy(if o.stderr.is_empty() { &o.stdout } else { &o.stderr }).trim().to_string();
    }
    let busy = ["in use", "dissent", "couldn't be unmounted", "could not be unmounted", "failed to eject", "failed to unmount"].iter().any(|t| last.to_lowercase().contains(t));
    Err(if busy { tr("Une autre app utilise ce disque. Ferme ses fichiers, puis réessaie.").into() } else { tf!("macOS n'a pas pu éjecter ce disque : {e}", e = last) })
}

pub fn free(path: &Path) -> Option<u64> {
    autoreleasepool(|_| {
        // SAFETY: constantes de Foundation, toujours présentes.
        let (useful, plain) = unsafe { (NSURLVolumeAvailableCapacityForImportantUsageKey, NSURLVolumeAvailableCapacityKey) };
        let keys = NSArray::from_slice(&[useful, plain]);
        let v = NSURL::from_file_path(path)?.resourceValuesForKeys_error(&keys).ok()?;
        let n = |k: &NSURLResourceKey| v.objectForKey(k).and_then(|o| o.downcast::<NSNumber>().ok()).map(|n| n.unsignedLongLongValue());
        // La première compte ce que macOS peut libérer, mais vaut 0 sur un disque externe.
        n(useful).into_iter().chain(n(plain)).max()
    })
}

/// Corbeille de macOS, celle du disque où se trouve le fichier.
pub fn trash(path: &Path) -> Result<(), String> {
    trash_to(path).map(drop)
}

/// La même, et l'endroit où le fichier est arrivé.
pub fn trash_to(path: &Path) -> Result<Option<std::path::PathBuf>, String> {
    objc2::rc::autoreleasepool(|_| {
        let s = path.to_str().ok_or_else(|| path.display().to_string())?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(s));
        let mut to: Option<Retained<NSURL>> = None;
        NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, Some(&mut to)).map_err(|e| e.localizedDescription().to_string())?;
        Ok(to.and_then(|u| u.to_file_path()))
    })
}
