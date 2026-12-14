//! Volumes montés et leur UUID.

use objc2::rc::{Retained, autoreleasepool};
use objc2_foundation::*;
use shelfcraft_core::Volume;

pub fn list() -> Vec<Volume> {
    autoreleasepool(|_| {
        // SAFETY: constantes de Foundation, toujours présentes.
        let (uuid, name, internal) = unsafe { (NSURLVolumeUUIDStringKey, NSURLVolumeLocalizedNameKey, NSURLVolumeIsInternalKey) };
        let keys = NSArray::from_slice(&[uuid, name, internal]);
        let Some(urls) = NSFileManager::defaultManager().mountedVolumeURLsIncludingResourceValuesForKeys_options(Some(&keys), NSVolumeEnumerationOptions::SkipHiddenVolumes) else {
            return Vec::new();
        };
        urls.iter()
            .filter_map(|u| {
                let mount = u.to_file_path()?;
                let v = u.resourceValuesForKeys_error(&keys).ok()?;
                let text = |k: &NSURLResourceKey| -> Option<String> { v.objectForKey(k).and_then(|o: Retained<_>| o.downcast::<NSString>().ok()).map(|s| s.to_string()) };
                let name = text(name).unwrap_or_else(|| mount.display().to_string());
                let internal = v.objectForKey(internal).and_then(|o| o.downcast::<NSNumber>().ok()).is_some_and(|n| n.boolValue());
                // Les partages réseau n'ont pas d'UUID : leur nom est ce qu'il y a de plus stable.
                let uuid = text(uuid).unwrap_or_else(|| format!("nom:{name}"));
                Some(Volume { uuid, name, removable: !internal && mount.as_os_str() != "/", mount })
            })
            .collect()
    })
}
