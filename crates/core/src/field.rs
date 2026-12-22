//! Informations affichables sur une photo : panneau des métadonnées et surimpressions.

use crate::{Photo, date, i18n, tf, tr};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Field {
    Name,
    /// Place dans la liste affichée.
    Place,
    Taken,
    /// Focale, ouverture, vitesse et sensibilité sur une ligne.
    Exposure,
    Camera,
    Lens,
    Focal,
    Aperture,
    Shutter,
    Iso,
    Ev,
    Gps,
    Kind,
    Dimensions,
    Preview,
    Size,
    Folder,
    Keywords,
    Collections,
    Added,
}

/// Ce que la photo seule ne sait pas.
#[derive(Clone, Debug, Default)]
pub struct Around {
    pub place: String,
    pub folder: String,
    pub collections: Vec<String>,
}

impl Field {
    pub const ALL: [Field; 20] = [
        Field::Name,
        Field::Place,
        Field::Taken,
        Field::Exposure,
        Field::Camera,
        Field::Lens,
        Field::Focal,
        Field::Aperture,
        Field::Shutter,
        Field::Iso,
        Field::Ev,
        Field::Gps,
        Field::Kind,
        Field::Dimensions,
        Field::Preview,
        Field::Size,
        Field::Folder,
        Field::Keywords,
        Field::Collections,
        Field::Added,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Field::Name => tr("Nom"),
            Field::Place => tr("Numéro"),
            Field::Taken => tr("Date"),
            Field::Exposure => tr("Exposition"),
            Field::Camera => tr("Boîtier"),
            Field::Lens => tr("Objectif"),
            Field::Focal => tr("Focale"),
            Field::Aperture => tr("Ouverture"),
            Field::Shutter => tr("Vitesse"),
            Field::Iso => tr("Sensibilité"),
            Field::Ev => tr("Correction"),
            Field::Gps => tr("GPS"),
            Field::Kind => tr("Type"),
            Field::Dimensions => tr("Dimensions"),
            Field::Preview => tr("Aperçu intégré"),
            Field::Size => tr("Taille"),
            Field::Folder => tr("Dossier"),
            Field::Keywords => tr("Mots-clés"),
            Field::Collections => tr("Collections"),
            Field::Added => tr("Ajoutée le"),
        }
    }

    /// `None` : rien à montrer pour cette photo.
    pub fn text(self, p: &Photo, a: &Around) -> Option<String> {
        let s = &p.shot;
        let lang = i18n::ui();
        let (w, h) = p.upright();
        match self {
            Field::Name => Some(p.name.clone()),
            Field::Place => Some(a.place.clone()),
            Field::Taken => s.taken.map(|t| date::show(t, true)),
            Field::Exposure => Some(s.summary()),
            Field::Camera => s.camera.as_deref().map(String::from),
            Field::Lens => s.lens.as_deref().map(String::from),
            Field::Focal => s.focal_text(),
            Field::Aperture => s.aperture_text(),
            Field::Shutter => s.shutter_text(),
            Field::Iso => s.iso_text(),
            Field::Ev => s.ev.map(|e| if e.abs() < 0.05 { "0 EV".into() } else { format!("{}{} EV", if e > 0.0 { "+" } else { "−" }, lang.number(e.abs() as f64, 1)) }),
            Field::Gps => s.gps.map(|(lat, lon)| {
                let side = |v: f64, a: &str, b: &str| format!("{}° {}", lang.number(v.abs(), 5), if v >= 0.0 { a } else { b });
                format!("{}\n{}", side(lat, "N", "S"), side(lon, "E", "O"))
            }),
            Field::Kind => Some(p.kind.name().into()),
            Field::Dimensions => (w > 0).then(|| format!("{w} × {h}  ({} Mpx)", lang.number(w as f64 * h as f64 / 1e6, 1))),
            // Le RAW n'est pas développé : on montre l'image que l'appareil y a rangée.
            Field::Preview => {
                let v = s.preview;
                (p.kind.is_raw() && v.0 > 0 && v.0.max(v.1) * 10 < w.max(h) * 9).then(|| format!("{} × {}", v.0, v.1))
            }
            Field::Size => Some(tf!("{n} Mo", n = lang.number(p.size as f64 / 1e6, 1))),
            Field::Folder => Some(a.folder.clone()),
            Field::Keywords => Some(p.marks.keywords.iter().map(|k| k.replace('|', " › ")).collect::<Vec<_>>().join(", ")),
            Field::Collections => Some(a.collections.join(", ")),
            Field::Added => Some(date::show(p.added, false)),
        }
        .filter(|t| !t.is_empty())
    }
}

/// Champs du panneau des métadonnées, dans l'ordre.
pub fn panel() -> Vec<Field> {
    use Field::*;
    vec![Camera, Lens, Focal, Aperture, Shutter, Iso, Ev, Taken, Gps, Name, Kind, Dimensions, Preview, Size, Folder, Collections]
}

/// Les deux jeux d'infos posés sur la photo.
pub fn overlays() -> [Vec<Field>; 2] {
    use Field::*;
    [vec![Name, Place, Taken, Exposure], vec![Name, Camera, Lens, Exposure, Dimensions]]
}
