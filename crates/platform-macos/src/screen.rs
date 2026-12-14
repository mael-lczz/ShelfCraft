//! Espace de couleur des fenêtres.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::NSApplication;
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceDisplayP3};
use objc2_quartz_core::{CALayer, CAMetalLayer};

/// Déclare le contenu des fenêtres en Display P3. Sans cela, macOS l'affiche dans l'espace brut de
/// l'écran, et les couleurs des photos dépendent du moniteur. Renvoie `true` quand c'est fait.
pub fn use_display_p3() -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    // SAFETY: constante de Core Graphics.
    let Some(space) = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 })) else { return false };
    let mut done = false;
    for w in NSApplication::sharedApplication(mtm).windows().iter() {
        if let Some(l) = w.contentView().and_then(|v| v.layer()) {
            done |= apply(&l, &space);
        }
    }
    done
}

fn apply(l: &CALayer, space: &CGColorSpace) -> bool {
    let mut done = false;
    if let Some(m) = l.downcast_ref::<CAMetalLayer>() {
        m.setColorspace(Some(space));
        done = true;
    }
    // SAFETY: la liste est copiée par AppKit et lue sur le fil principal.
    let subs: Option<Retained<_>> = unsafe { l.sublayers() };
    for s in subs.iter().flat_map(|s| s.iter()) {
        done |= apply(&s, space);
    }
    done
}
