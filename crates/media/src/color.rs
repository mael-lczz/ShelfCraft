//! Profils de couleur : tout est converti vers l'espace de l'écran.

use moxcms::{ColorProfile, Layout, TransformExecutor, TransformOptions};
use std::sync::{Arc, OnceLock};

type Transform = Arc<dyn TransformExecutor<u8> + Send + Sync>;

/// Espace des pixels décodés.
pub enum Source<'a> {
    Icc(&'a [u8]),
    Adobe,
    Srgb,
    P3,
}

impl Source<'_> {
    fn profile(&self) -> Option<ColorProfile> {
        match self {
            Source::Icc(b) => ColorProfile::new_from_slice(b).ok(),
            Source::Adobe => Some(ColorProfile::new_adobe_rgb()),
            Source::P3 => Some(ColorProfile::new_display_p3()),
            Source::Srgb => None,
        }
    }
    /// Cet espace a des couleurs que le sRGB n'a pas.
    pub fn is_wide(&self) -> bool {
        let mut c = [255, 0, 0, 255, 0, 255, 0, 255];
        let Some(t) = self.profile().and_then(|p| build(&p, true)) else { return false };
        let from = c;
        // Le rouge et le vert les plus vifs du sRGB, vus en Display P3.
        t.transform(&from, &mut c).is_ok() && (c[0] as i32 > 234 + 6 || c[1] as i32 + 10 < 51 || c[4] as i32 + 12 < 117)
    }
}

fn target(wide: bool) -> ColorProfile {
    if wide { ColorProfile::new_display_p3() } else { ColorProfile::new_srgb() }
}

fn build(src: &ColorProfile, wide: bool) -> Option<Transform> {
    src.create_transform_8bit(Layout::Rgba, &target(wide), Layout::Rgba, TransformOptions::default()).ok()
}

/// Convertit sur place. Un profil illisible est traité comme du sRGB.
pub fn convert(rgba: &mut [u8], src: Source, wide: bool) {
    static SRGB: OnceLock<Option<Transform>> = OnceLock::new();
    if wide && matches!(src, Source::P3) {
        return;
    }
    let t = match src.profile().and_then(|p| build(&p, wide)) {
        Some(t) => Some(t),
        // Du sRGB vers du sRGB : rien à faire.
        None if !wide => None,
        None => SRGB.get_or_init(|| build(&ColorProfile::new_srgb(), true)).clone(),
    };
    let Some(t) = t else { return };
    let run = |part: &mut [u8]| {
        // Par petits blocs : la copie de l'entrée reste dans le cache du processeur.
        let mut copy = [0u8; 4096];
        for c in part.chunks_mut(4096) {
            copy[..c.len()].copy_from_slice(c);
            let _ = t.transform(&copy[..c.len()], c);
        }
    };
    let threads = if rgba.len() > 8 << 20 { std::thread::available_parallelism().map_or(4, |n| n.get()).min(8) } else { 1 };
    if threads == 1 {
        return run(rgba);
    }
    let size = (rgba.len() / 4).div_ceil(threads) * 4;
    std::thread::scope(|s| rgba.chunks_mut(size).for_each(|c| drop(s.spawn(|| run(c)))));
}

/// Profil à joindre à un fichier : Display P3 ou sRGB.
pub fn icc(wide: bool) -> Vec<u8> {
    target(wide).encode().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_vers_p3() {
        let mut gray = vec![128, 128, 128, 255];
        convert(&mut gray, Source::Srgb, true);
        assert!(gray[..3].iter().all(|v| v.abs_diff(128) <= 1), "{gray:?}");
        // Le rouge sRGB est moins saturé, vu dans Display P3 : (234, 51, 35).
        let mut red = vec![255, 0, 0, 255];
        convert(&mut red, Source::Srgb, true);
        assert!(red[0].abs_diff(234) <= 2 && red[1].abs_diff(51) <= 2 && red[2].abs_diff(35) <= 3, "{red:?}");
        let mut same = vec![255, 0, 0, 255];
        convert(&mut same, Source::Srgb, false);
        assert_eq!(same, [255, 0, 0, 255]);
        let mut back = vec![234, 51, 35, 255];
        convert(&mut back, Source::P3, false);
        assert!(back[0] >= 253 && back[1] <= 4 && back[2] <= 4, "{back:?}");
        // Les profils écrits se relisent, et disent s'ils dépassent le sRGB.
        assert!(Source::Icc(&icc(true)).is_wide() && !Source::Icc(&icc(false)).is_wide());
        assert!(Source::Adobe.is_wide() && Source::P3.is_wide() && !Source::Srgb.is_wide());
    }
}
