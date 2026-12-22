//! Cadres : la photo, une marge, et quelques lignes de texte. Un `Frame` est un réglage complet, celui
//! qu'enregistre un préréglage.
//!
//! Toutes les mesures sont en centièmes du petit côté de la photo : un cadre a les mêmes proportions
//! à toutes les tailles, dans l'aperçu comme dans le fichier.

use crate::keywords::fold;
use crate::{Shot, date, i18n, tf, tr};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Police fournie avec l'app.
pub const INTER: &str = "Inter";

/// D'où vient la couleur du fond.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fill {
    #[default]
    Color,
    /// Couleur dominante de la photo.
    Dominant,
    /// La même, très claire ou très sombre.
    Pale,
    Deep,
}

impl Fill {
    pub const ALL: [Fill; 4] = [Fill::Color, Fill::Dominant, Fill::Pale, Fill::Deep];
    pub fn name(self) -> &'static str {
        match self {
            Fill::Color => tr("Couleur choisie"),
            Fill::Dominant => tr("Couleur de la photo"),
            Fill::Pale => tr("Couleur de la photo, claire"),
            Fill::Deep => tr("Couleur de la photo, sombre"),
        }
    }
}

/// Couleur sRGB, écrite « #rrggbb ».
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgb(pub [u8; 3]);

impl From<Rgb> for String {
    fn from(c: Rgb) -> String {
        format!("#{:02x}{:02x}{:02x}", c.0[0], c.0[1], c.0[2])
    }
}
impl TryFrom<String> for Rgb {
    type Error = String;
    fn try_from(s: String) -> Result<Rgb, String> {
        let h = s.trim().trim_start_matches('#');
        let n = (h.len() == 6 && h.is_ascii()).then(|| u32::from_str_radix(h, 16).ok()).flatten();
        n.map(|n| Rgb([(n >> 16) as u8, (n >> 8) as u8, n as u8])).ok_or_else(|| tf!("Couleur illisible : {nom} (attendu : #rrggbb)", nom = s))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

impl Align {
    pub const ALL: [Align; 3] = [Align::Left, Align::Center, Align::Right];
    pub fn name(self) -> &'static str {
        match self {
            Align::Left => tr("À gauche"),
            Align::Center => tr("Au centre"),
            Align::Right => tr("À droite"),
        }
    }
}

/// Où se pose le texte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Spot {
    /// Dans la marge du bas.
    #[default]
    Below,
    /// Dans la marge du haut.
    Above,
    /// Sur la photo.
    OverBottom,
    OverTop,
}

impl Spot {
    pub const ALL: [Spot; 4] = [Spot::Below, Spot::Above, Spot::OverBottom, Spot::OverTop];
    pub fn name(self) -> &'static str {
        match self {
            Spot::Below => tr("Sous la photo"),
            Spot::Above => tr("Au-dessus de la photo"),
            Spot::OverBottom => tr("Sur la photo, en bas"),
            Spot::OverTop => tr("Sur la photo, en haut"),
        }
    }
    pub fn over(self) -> bool {
        matches!(self, Spot::OverBottom | Spot::OverTop)
    }
}

/// Une ligne de texte.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub text: String,
    pub font: String,
    /// De 100 (fin) à 900 (noir).
    pub weight: u16,
    pub italic: bool,
    pub size: f32,
    /// Hauteur de ligne, en fois la taille.
    pub leading: f32,
    /// `None` : noir ou blanc, selon ce qu'il y a derrière.
    pub color: Option<Rgb>,
    /// De 0 à 100.
    pub opacity: f32,
    pub align: Align,
    /// À la même hauteur que la ligne précédente.
    pub beside: bool,
}

impl Default for Line {
    fn default() -> Self {
        Line { text: String::new(), font: INTER.into(), weight: 400, italic: false, size: 3.0, leading: 1.4, color: None, opacity: 100.0, align: Align::Center, beside: false }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogoSpot {
    #[default]
    None,
    Left,
    Right,
    /// Au-dessus des lignes, aligné comme la première.
    Above,
}

impl LogoSpot {
    pub const ALL: [LogoSpot; 4] = [LogoSpot::None, LogoSpot::Left, LogoSpot::Right, LogoSpot::Above];
    pub fn name(self) -> &'static str {
        match self {
            LogoSpot::None => tr("Aucun##logo"),
            LogoSpot::Left => tr("À gauche du texte"),
            LogoSpot::Right => tr("À droite du texte"),
            LogoSpot::Above => tr("Au-dessus du texte"),
        }
    }
}

/// Proportions de l'image finie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ratio {
    /// La photo et ses marges, sans rien ajouter.
    #[default]
    Photo,
    /// Largeur et hauteur.
    Fixed(f32, f32),
}

/// Les proportions proposées ; `None` : celles de la photo.
pub const RATIOS: [(&str, f32, f32); 6] = [("1:1", 1.0, 1.0), ("4:5", 4.0, 5.0), ("3:2", 3.0, 2.0), ("2:3", 2.0, 3.0), ("9:16", 9.0, 16.0), ("16:9", 16.0, 9.0)];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Jpeg,
    Png,
    Webp,
    Avif,
}

impl Format {
    pub const ALL: [Format; 4] = [Format::Jpeg, Format::Png, Format::Webp, Format::Avif];
    pub fn name(self) -> &'static str {
        match self {
            Format::Jpeg => "JPEG",
            Format::Png => "PNG",
            Format::Webp => "WebP",
            Format::Avif => "AVIF",
        }
    }
    pub fn ext(self) -> &'static str {
        match self {
            Format::Jpeg => "jpg",
            Format::Png => "png",
            Format::Webp => "webp",
            Format::Avif => "avif",
        }
    }
    pub fn lossy(self) -> bool {
        self != Format::Png
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Space {
    /// Celui de la photo : Display P3 si elle dépasse le sRGB, sinon sRGB.
    #[default]
    Photo,
    Srgb,
    P3,
}

impl Space {
    pub const ALL: [Space; 3] = [Space::Photo, Space::Srgb, Space::P3];
    pub fn name(self) -> &'static str {
        match self {
            Space::Photo => tr("Celles de la photo"),
            Space::Srgb => "sRGB",
            Space::P3 => "Display P3",
        }
    }
}

/// Écriture de `{date}`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum When {
    #[default]
    Long,
    Short,
    Month,
    Year,
}

impl When {
    pub const ALL: [When; 4] = [When::Long, When::Short, When::Month, When::Year];
    /// « 13 décembre 2026 », « 13/12/2026 », « décembre 2026 », « 2026 ».
    pub fn text(self, secs: i64) -> String {
        const MONTHS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
        let (y, m, d) = date::civil(secs);
        let french = i18n::ui() == i18n::Lang::FR;
        let month = MONTHS.get(m as usize - 1).map_or("", |k| month_name(k));
        match self {
            When::Long if french => format!("{d} {month} {y}"),
            When::Long => format!("{month} {d}, {y}"),
            When::Short => date::show(secs, false),
            When::Month => format!("{month} {y}"),
            When::Year => y.to_string(),
        }
    }
}

fn month_name(french: &'static str) -> &'static str {
    match french {
        "janvier" => tr("janvier"),
        "février" => tr("février"),
        "mars" => tr("mars"),
        "avril" => tr("avril"),
        "mai" => tr("mai"),
        "juin" => tr("juin"),
        "juillet" => tr("juillet"),
        "août" => tr("août"),
        "septembre" => tr("septembre"),
        "octobre" => tr("octobre"),
        "novembre" => tr("novembre"),
        _ => tr("décembre"),
    }
}

/// Ce que l'image finie devient sur le disque.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    pub ratio: Ratio,
    /// Recadre la photo pour remplir ces proportions, au lieu d'agrandir les marges.
    pub crop: bool,
    /// Grand côté, en pixels ; `None` : la photo garde sa définition.
    pub long: Option<u32>,
    pub format: Format,
    /// De 1 à 100.
    pub quality: u8,
    pub space: Space,
    /// Recopie les informations de prise de vue dans le fichier.
    pub exif: bool,
    /// Avec la position GPS.
    pub gps: bool,
    /// `None` : demandé au moment d'exporter.
    pub folder: Option<PathBuf>,
    /// Modèle de nom (`rename::Template`).
    pub name: String,
}

impl Default for Output {
    fn default() -> Self {
        Output { ratio: Ratio::Photo, crop: false, long: Some(2048), format: Format::Jpeg, quality: 92, space: Space::Photo, exif: true, gps: false, folder: None, name: "{nom d'origine}_cadre".into() }
    }
}

/// Tailles toutes prêtes : nom, proportions, grand côté.
pub const SIZES: [(&str, Option<(f32, f32)>, u32); 5] = [("Instagram, portrait (4:5)", Some((4.0, 5.0)), 1350), ("Instagram, carré", Some((1.0, 1.0)), 1080), ("Stories (9:16)", Some((9.0, 16.0)), 1920), ("Web, 2048 px", None, 2048), ("Web, 1600 px", None, 1600)];

pub fn size_name(k: usize) -> &'static str {
    match k {
        0 => tr("Instagram, portrait (4:5)"),
        1 => tr("Instagram, carré"),
        2 => tr("Stories (9:16)"),
        3 => tr("Web, 2048 px"),
        _ => tr("Web, 1600 px"),
    }
}

/// Un réglage complet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frame {
    pub name: String,
    pub top: f32,
    pub sides: f32,
    pub bottom: f32,
    pub fill: Fill,
    pub color: Rgb,
    /// Coins arrondis de la photo.
    pub radius: f32,
    /// Force de l'ombre, de 0 à 100, et son étendue.
    pub shadow: f32,
    pub shadow_size: f32,
    pub spot: Spot,
    /// Distance entre le texte et le bord, à gauche et à droite.
    pub inset: f32,
    /// Voile sombre derrière un texte posé sur la photo, de 0 à 100.
    pub shade: f32,
    pub logo: LogoSpot,
    pub logo_size: f32,
    /// Le logo prend la couleur du texte.
    pub logo_tint: bool,
    /// Valeurs de `{auteur}`, `{lieu}` et `{texte}`.
    pub author: String,
    pub place: String,
    pub words: String,
    pub when: When,
    pub output: Output,
    pub lines: Vec<Line>,
}

impl Default for Frame {
    fn default() -> Self {
        model(Model::Polaroid)
    }
}

/// Points de départ fournis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Polaroid,
    Band,
    BandDark,
    Even,
    Over,
    Minimal,
}

impl Model {
    pub const ALL: [Model; 6] = [Model::Polaroid, Model::Band, Model::BandDark, Model::Even, Model::Over, Model::Minimal];
    pub fn name(self) -> &'static str {
        match self {
            Model::Polaroid => "Polaroid",
            Model::Band => tr("Bandeau blanc"),
            Model::BandDark => tr("Bandeau noir"),
            Model::Even => tr("Marge uniforme"),
            Model::Over => tr("Texte sur la photo"),
            Model::Minimal => tr("Minimal"),
        }
    }
    /// Nom stable, pour les agents IA.
    pub fn code(self) -> &'static str {
        match self {
            Model::Polaroid => "polaroid",
            Model::Band => "band",
            Model::BandDark => "band-dark",
            Model::Even => "even",
            Model::Over => "over",
            Model::Minimal => "minimal",
        }
    }
}

const SETTINGS: &str = "{focale} · f/{ouverture} · {vitesse} · ISO {iso}";

/// Le modèle, avec les variables dans la langue de l'interface.
pub fn model(m: Model) -> Frame {
    let line = |text: &str, weight, size| Line { text: localize(text), weight, size, ..Default::default() };
    let base = Frame {
        name: m.name().into(),
        top: 5.0,
        sides: 5.0,
        bottom: 22.0,
        fill: Fill::Color,
        color: Rgb([255, 255, 255]),
        radius: 0.0,
        shadow: 0.0,
        shadow_size: 4.0,
        spot: Spot::Below,
        inset: 5.0,
        shade: 0.0,
        logo: LogoSpot::None,
        logo_size: 7.0,
        logo_tint: false,
        author: String::new(),
        place: String::new(),
        words: String::new(),
        when: When::Long,
        output: Output { name: crate::rename::localize(&Output::default().name), ..Default::default() },
        lines: Vec::new(),
    };
    let band = |color| Frame {
        top: 0.0,
        sides: 0.0,
        bottom: 14.0,
        color,
        logo: LogoSpot::Right,
        lines: vec![
            Line { align: Align::Left, ..line("{boîtier}", 600, 3.2) },
            Line { align: Align::Right, beside: true, ..line(SETTINGS, 500, 2.8) },
            Line { align: Align::Left, opacity: 60.0, ..line("{objectif}", 400, 2.4) },
            Line { align: Align::Right, beside: true, opacity: 60.0, ..line("{date}", 400, 2.4) },
        ],
        ..base.clone()
    };
    match m {
        Model::Polaroid => Frame { lines: vec![line("{boîtier}", 600, 3.6), Line { opacity: 65.0, ..line(SETTINGS, 400, 2.8) }], ..base },
        Model::Band => band(Rgb([255, 255, 255])),
        Model::BandDark => band(Rgb([17, 17, 17])),
        Model::Even => Frame { top: 8.0, sides: 8.0, bottom: 13.0, radius: 1.5, shadow: 30.0, inset: 8.0, lines: vec![Line { opacity: 70.0, ..line("{boîtier} · {objectif} · {focale} · f/{ouverture} · {vitesse} · ISO {iso}", 400, 2.3) }], ..base },
        Model::Over => Frame { top: 0.0, sides: 0.0, bottom: 0.0, spot: Spot::OverBottom, shade: 55.0, lines: vec![Line { align: Align::Left, ..line("{boîtier}", 600, 3.4) }, Line { align: Align::Left, opacity: 85.0, ..line(SETTINGS, 400, 2.6) }], ..base },
        Model::Minimal => Frame { top: 3.0, sides: 3.0, bottom: 8.0, inset: 3.0, lines: vec![Line { align: Align::Right, opacity: 55.0, ..line(SETTINGS, 400, 2.0) }], ..base },
    }
}

// --- Textes --------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Var {
    Camera,
    Lens,
    Focal,
    Aperture,
    Shutter,
    Iso,
    Ev,
    Date,
    Time,
    Place,
    Author,
    Words,
    Name,
}

impl Var {
    pub const ALL: [Var; 13] = [Var::Camera, Var::Lens, Var::Focal, Var::Aperture, Var::Shutter, Var::Iso, Var::Ev, Var::Date, Var::Time, Var::Place, Var::Author, Var::Words, Var::Name];
    /// Les noms français et anglais sont compris dans les deux langues.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Var::Camera => ("boîtier", "camera"),
            Var::Lens => ("objectif", "lens"),
            Var::Focal => ("focale", "focal"),
            Var::Aperture => ("ouverture", "aperture"),
            Var::Shutter => ("vitesse", "shutter"),
            Var::Iso => ("iso", "iso"),
            Var::Ev => ("correction", "bias"),
            Var::Date => ("date", "date"),
            Var::Time => ("heure", "time"),
            Var::Place => ("lieu", "place"),
            Var::Author => ("auteur", "author"),
            Var::Words => ("texte", "text"),
            Var::Name => ("nom", "name"),
        }
    }
    pub fn name(self) -> &'static str {
        let (fr, en) = self.names();
        if i18n::ui() == i18n::Lang::FR { fr } else { en }
    }
    fn find(s: &str) -> Option<Var> {
        let s = fold(s.trim());
        Var::ALL.into_iter().find(|v| fold(v.names().0) == s || v.names().1 == s)
    }
}

/// Ce que les variables remplacent, pour une photo.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub shot: Shot,
    /// Nom de l'appareil choisi par l'utilisateur, à la place de celui du fichier.
    pub camera: Option<String>,
    /// Auteur noté dans le fichier.
    pub artist: Option<String>,
    pub keywords: Vec<String>,
    /// Nom du fichier, sans extension.
    pub name: String,
}

impl Facts {
    /// Aucune information de prise de vue : l'EXIF a sans doute été vidé.
    pub fn bare(shot: &Shot) -> bool {
        shot.camera.is_none() && shot.aperture.is_none() && shot.shutter.is_none() && shot.iso.is_none()
    }

    fn get(&self, v: Var, f: &Frame) -> Option<String> {
        // Toujours un point : « f/1.8 » est une notation, pas un nombre à lire dans sa langue.
        let num = |v: f32| i18n::Lang::EN.number(v as f64, 1);
        let own = |t: &str| Some(t.trim().to_string());
        let s = &self.shot;
        match v {
            Var::Camera => self.camera.clone().or_else(|| s.camera.as_deref().map(String::from)),
            Var::Lens => s.lens.as_deref().map(String::from),
            Var::Focal => s.focal.filter(|v| *v > 0.0).map(|v| format!("{} mm", num(v))),
            Var::Aperture => s.aperture.filter(|v| *v > 0.0).map(num),
            Var::Shutter => s.shutter.filter(|v| *v > 0.0).map(|v| if v < 0.3 { format!("1/{} s", (1.0 / v).round()) } else { format!("{} s", num(v)) }),
            Var::Iso => s.iso.filter(|v| *v > 0).map(|v| v.to_string()),
            Var::Ev => s.ev.map(|v| if v.abs() < 0.05 { "0 EV".into() } else { format!("{}{} EV", if v > 0.0 { "+" } else { "−" }, num(v.abs())) }),
            Var::Date => s.taken.map(|t| f.when.text(t)),
            Var::Time => s.taken.map(|t| t.rem_euclid(86_400)).map(|t| format!("{:02}:{:02}", t / 3600, t / 60 % 60)),
            Var::Place => own(&f.place).filter(|p| !p.is_empty()).or_else(|| place_of(&self.keywords)),
            Var::Author => own(&f.author).filter(|p| !p.is_empty()).or_else(|| self.artist.clone()),
            Var::Words => own(&f.words),
            Var::Name => own(&self.name),
        }
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
    }
}

/// « Lieu|France|Besançon » donne « Besançon ».
fn place_of(list: &[String]) -> Option<String> {
    list.iter().find_map(|k| {
        let mut l = k.split('|');
        let first = fold(l.next()?);
        matches!(first.as_str(), "lieu" | "lieux" | "place" | "places" | "location").then(|| l.next_back()).flatten().map(String::from)
    })
}

/// Séparateurs entre deux informations : celui qui touche un trou disparaît avec lui.
const SEPARATORS: [&str; 8] = [" · ", " • ", " | ", " — ", " – ", " - ", " / ", ", "];

/// Une ligne remplie. `None` : aucune de ses variables n'a de valeur, elle ne s'affiche pas.
pub fn fill(text: &str, f: &Frame, x: &Facts) -> Option<String> {
    let mut out = String::new();
    let (mut asked, mut found) = (false, false);
    let mut rest = text.trim();
    let mut before = "";
    loop {
        // Jusqu'au prochain séparateur hors accolades.
        let next = SEPARATORS.iter().filter_map(|s| rest.find(s).map(|at| (at, *s))).min_by_key(|n| n.0);
        let part = next.map_or(rest, |n| &rest[..n.0]);
        let (value, vars, ok) = segment(part, f, x);
        asked |= vars;
        if ok {
            found |= vars;
            if !out.is_empty() {
                out.push_str(before);
            }
            out.push_str(&value);
        }
        let Some((at, sep)) = next else { break };
        before = sep;
        rest = &rest[at + sep.len()..];
    }
    let out = out.trim().to_string();
    (!out.is_empty() && (found || !asked)).then_some(out)
}

/// Texte d'un segment, s'il a des variables, et si toutes ont une valeur.
fn segment(part: &str, f: &Frame, x: &Facts) -> (String, bool, bool) {
    let (mut out, mut vars, mut ok) = (String::new(), false, true);
    let mut rest = part;
    while let Some(a) = rest.find('{') {
        out.push_str(&rest[..a]);
        let Some(b) = rest[a..].find('}') else {
            // Accolade jamais fermée : rien de tel ne doit finir sur l'image.
            return (out, true, false);
        };
        vars = true;
        match Var::find(&rest[a + 1..a + b]).and_then(|v| x.get(v, f)) {
            Some(v) => out.push_str(&v),
            None => ok = false,
        }
        rest = &rest[a + b + 1..];
    }
    out.push_str(rest);
    ok &= !out.trim().is_empty();
    (out, vars, ok)
}

/// Ce qui ne va pas dans un texte.
pub fn check(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some(a) = rest.find(['{', '}']) {
        if rest[a..].starts_with('}') {
            return Some(tr("Une accolade } n'est pas ouverte.").into());
        }
        let Some(b) = rest[a..].find('}') else { return Some(tr("Une accolade { n'est pas fermée.").into()) };
        let name = &rest[a..=a + b];
        if Var::find(&name[1..name.len() - 1]).is_none() {
            return Some(tf!("Variable inconnue : {nom}", nom = name));
        }
        rest = &rest[a + b + 1..];
    }
    None
}

/// Le même texte, avec les variables dans la langue de l'interface.
pub fn localize(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(a) = rest.find('{') {
        let Some(b) = rest[a..].find('}') else { break };
        out.push_str(&rest[..a]);
        match Var::find(&rest[a + 1..a + b]) {
            Some(v) => out.push_str(&format!("{{{}}}", v.name())),
            None => out.push_str(&rest[a..=a + b]),
        }
        rest = &rest[a + b + 1..];
    }
    out + rest
}

// --- Géométrie -----------------------------------------------------------------------------------

/// Image finie, en pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plan {
    pub w: u32,
    pub h: u32,
    /// La photo : gauche, haut, largeur, hauteur.
    pub photo: [u32; 4],
    /// Partie visible de la photo d'origine, de 0 à 1 : gauche, haut, largeur, hauteur.
    pub crop: [f64; 4],
    /// Un centième du petit côté de la photo.
    pub unit: f64,
}

/// Aucune image finie n'est plus grande.
pub const MAX_SIDE: u32 = 16_000;

impl Frame {
    /// Place de tout pour une photo de `w` × `h` pixels. `long` remplace le grand côté demandé.
    pub fn plan(&self, w: u32, h: u32, long: Option<u32>) -> Plan {
        let (pw, ph) = (w.max(1) as f64, h.max(1) as f64);
        let m = |v: f32| v.clamp(0.0, 200.0) as f64 / 100.0;
        let (s, v) = (2.0 * m(self.sides), m(self.top) + m(self.bottom));
        let ratio = match self.output.ratio {
            Ratio::Fixed(a, b) if a > 0.0 && b > 0.0 => Some((a as f64 / b as f64).clamp(0.1, 10.0)),
            _ => None,
        };
        // La partie gardée de la photo, à sa définition.
        let mut kept = (pw, ph);
        if let Some(r) = ratio.filter(|_| self.output.crop) {
            // Largeur sur hauteur de la photo pour que, marges comprises, l'image ait la proportion `r`.
            let tall = (1.0 + s) / r - v;
            let wide = r * (1.0 + v) - s;
            let want = if tall >= 1.0 { 1.0 / tall } else { wide.max(0.05) };
            kept = if pw / ph > want { (ph * want, ph) } else { (pw, pw / want) };
        }
        let unit = kept.0.min(kept.1);
        let (mut cw, mut ch) = (kept.0 + s * unit, kept.1 + v * unit);
        let (mut x, mut y) = (m(self.sides) * unit, m(self.top) * unit);
        if let Some(r) = ratio {
            let (ow, oh) = (cw, ch);
            if cw / ch < r { cw = ch * r } else { ch = cw / r }
            x += (cw - ow) / 2.0;
            y += (ch - oh) / 2.0;
        }
        let long = long.or(self.output.long).map_or(cw.max(ch), f64::from).clamp(16.0, MAX_SIDE as f64);
        let k = long / cw.max(ch);
        let px = |v: f64| (v * k).round().max(1.0) as u32;
        let (cw, ch) = (px(cw), px(ch));
        let left = ((x * k).round() as u32).min(cw - 1);
        let top = ((y * k).round() as u32).min(ch - 1);
        let photo = [left, top, px(kept.0).min(cw - left), px(kept.1).min(ch - top)];
        let crop = [(1.0 - kept.0 / pw) / 2.0, (1.0 - kept.1 / ph) / 2.0, kept.0 / pw, kept.1 / ph];
        Plan { w: cw, h: ch, photo, crop, unit: unit * k / 100.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        let shot = Shot { camera: Some("DC-S5M2".into()), lens: Some("LUMIX S 35/F1.8".into()), focal: Some(35.0), aperture: Some(1.8), shutter: Some(0.004), iso: Some(400), ev: Some(-0.33), taken: date::parse("2026-12-13 09:05:07"), ..Default::default() };
        Facts { shot, keywords: vec!["Lieu|France|Besançon".into()], name: "P1000042".into(), ..Default::default() }
    }
    fn line(t: &str, x: &Facts) -> Option<String> {
        fill(t, &Frame { words: "kato".into(), ..Default::default() }, x)
    }

    #[test]
    fn valeurs_mises_en_forme() {
        let x = facts();
        assert_eq!(line("{boîtier} · {focale} · f/{ouverture} · {vitesse} · ISO {iso}", &x).unwrap(), "DC-S5M2 · 35 mm · f/1.8 · 1/250 s · ISO 400");
        assert_eq!(line("{camera}, {lens}", &x).unwrap(), "DC-S5M2, LUMIX S 35/F1.8");
        assert_eq!(line("{correction} | {date} | {heure}", &x).unwrap(), "−0.3 EV | 13 décembre 2026 | 09:05");
        assert_eq!(line("{lieu} — {texte} — {nom}", &x).unwrap(), "Besançon — kato — P1000042");
        assert_eq!(line("exemple.fr", &x).unwrap(), "exemple.fr");
        let x = Facts { camera: Some("Lumix S5 II".into()), ..x };
        assert_eq!(line("{boitier}", &x).unwrap(), "Lumix S5 II");
        let slow = Facts { shot: Shot { shutter: Some(2.5), ..Default::default() }, ..Default::default() };
        assert_eq!(line("{vitesse}", &slow).unwrap(), "2.5 s");
    }

    /// Une valeur absente emporte son morceau et son séparateur ; jamais d'accolade à l'image.
    #[test]
    fn valeurs_manquantes() {
        let mut x = facts();
        x.shot.focal = None;
        x.shot.iso = None;
        assert_eq!(line("{boîtier} · {focale} · f/{ouverture} · {vitesse} · ISO {iso}", &x).unwrap(), "DC-S5M2 · f/1.8 · 1/250 s");
        assert_eq!(line("{focale} · {boîtier}", &x).unwrap(), "DC-S5M2");
        assert_eq!(line("{auteur}", &x), None);
        let none = Facts::default();
        assert_eq!(line("Photo {boîtier} · ISO {iso}", &none), None);
        assert_eq!(line("© kato · {boîtier}", &none), None, "une ligne d'informations sans information");
        assert_eq!(line("{truc} · {boîtier}", &x).unwrap(), "DC-S5M2");
        assert_eq!(line("{boîtier} · {iso", &x).unwrap(), "DC-S5M2");
        for m in Model::ALL {
            for l in model(m).lines {
                assert!(check(&l.text).is_none() && fill(&l.text, &Frame::default(), &none).is_none());
                assert!(!fill(&l.text, &Frame::default(), &x).unwrap_or_default().contains(['{', '}']));
            }
        }
        assert!(check("{iso").is_some() && check("iso}").is_some() && check("{truc}").is_some());
    }

    #[test]
    fn proportions() {
        for (w, h) in [(6000, 4000), (4000, 6000), (3000, 3000), (8000, 1200)] {
            for (_, a, b) in RATIOS {
                for crop in [false, true] {
                    for m in Model::ALL {
                        let f = Frame { output: Output { ratio: Ratio::Fixed(a, b), crop, long: Some(1350), ..Default::default() }, ..model(m) };
                        let p = f.plan(w, h, None);
                        assert_eq!(p.w.max(p.h), 1350);
                        assert!((p.w as f32 / p.h as f32 / (a / b) - 1.0).abs() < 0.003, "{p:?}");
                        let [x, y, pw, ph] = p.photo;
                        assert!(x + pw <= p.w && y + ph <= p.h, "{p:?}");
                        // Jamais déformée : ce qui est montré a les proportions de ce qui est pris.
                        let shown = pw as f64 / ph as f64;
                        let taken = p.crop[2] * w as f64 / (p.crop[3] * h as f64);
                        assert!((shown / taken - 1.0).abs() < 0.02, "{p:?}");
                        assert!(crop || p.crop == [0.0, 0.0, 1.0, 1.0]);
                    }
                }
            }
        }
        // Sans taille demandée, la photo garde ses pixels.
        let f = Frame { output: Output { long: None, ..Default::default() }, ..Default::default() };
        assert_eq!(f.plan(6000, 4000, None).photo[2..], [6000, 4000]);
    }

    #[test]
    fn langues_et_couleurs() {
        assert_eq!(localize("{camera} · {iso} {truc}"), "{boîtier} · {iso} {truc}");
        assert_eq!(Rgb::try_from("#FF8000".to_string()), Ok(Rgb([255, 128, 0])));
        assert!(Rgb::try_from("rouge".to_string()).is_err());
        assert_eq!(String::from(Rgb([1, 2, 255])), "#0102ff");
        let f = model(Model::Band);
        assert_eq!(serde_json::from_str::<Frame>(&serde_json::to_string(&f).unwrap()).unwrap(), f);
    }
}
