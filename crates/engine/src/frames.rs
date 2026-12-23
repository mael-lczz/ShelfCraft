//! Cadres : préréglages, logos et polices de l'utilisateur, aperçu en direct et export.
//!
//! Un export écrit toujours un nouveau fichier : fichier provisoire à côté, puis un nom libre. Ni la
//! photo d'origine, ni une image déjà là ne peuvent être remplacées.

use crate::import::{bump, stems};
use crate::shelf::{Named, Shelf};
use crate::{Engine, Inner, Library, Phase, Request, lock};
use serde::{Deserialize, Serialize};
use shelfcraft_core::frame::{Facts, Format, Frame, LogoSpot, Rgb, Space, Spot};
use shelfcraft_core::rename::Template;
use shelfcraft_core::*;
use shelfcraft_frames::{Fonts, Input, Logo, dominant, encode, render};
use shelfcraft_media::Meta;
use shelfcraft_media::color::{Source as Colors, convert};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const TEMP: &str = ".shelfcraft-cadre-";
/// Sous ce grand côté, l'aperçu d'un RAW est signalé.
const SMALL: u32 = 2000;

impl Named for Frame {
    const DIR: &'static str = "cadres";
    fn name(&self) -> &str {
        &self.name
    }
    fn rename(&mut self, n: String) {
        self.name = n;
    }
    fn nameless() -> String {
        tr("Donne un nom au préréglage.").into()
    }
    fn taken(n: &str) -> String {
        tf!("Un préréglage s'appelle déjà « {nom} ».", nom = n)
    }
}

pub fn parse(toml: &str) -> Result<Frame, String> {
    crate::shelf::read(toml)
}
pub fn write(f: &Frame) -> Result<String, String> {
    crate::shelf::write(f)
}

/// Logo importé.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogoFile {
    /// Nom dans le dossier des logos.
    pub file: String,
    /// Marques ou boîtiers, séparés par des virgules ; vide : toutes les photos.
    pub cameras: String,
}

/// Ce qui vaut pour tous les cadres.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Extras {
    /// Nom écrit dans le fichier → nom à afficher.
    names: BTreeMap<String, String>,
    logos: Vec<LogoFile>,
}

fn extras_path() -> PathBuf {
    settings::data_dir().join("cadres.json")
}
fn logos_dir() -> PathBuf {
    settings::data_dir().join("logos")
}
fn fonts_dir() -> PathBuf {
    settings::data_dir().join("polices")
}

#[derive(Default)]
pub struct Run {
    pub state: Option<FrameState>,
    pub thread: Option<std::thread::JoinHandle<()>>,
}

/// Dernière photo décodée : bouger un curseur ne la relit pas.
type Decoded = (PhotoId, u64, u32, Option<bool>, Orientation, Arc<(Pixels, bool)>);

pub struct Studio {
    shelf: Mutex<Shelf<Frame>>,
    extras: Mutex<Extras>,
    fonts: Mutex<Option<Arc<Fonts>>>,
    families: Mutex<Option<Arc<Vec<String>>>>,
    loading: AtomicBool,
    decoded: Mutex<Option<Decoded>>,
    pub run: Mutex<Run>,
    stop: AtomicBool,
}

impl Studio {
    pub fn load() -> Studio {
        let extras = std::fs::read(extras_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Studio { shelf: Mutex::new(Shelf::load()), extras: Mutex::new(extras), fonts: Mutex::default(), families: Mutex::default(), loading: AtomicBool::new(false), decoded: Mutex::default(), run: Mutex::default(), stop: AtomicBool::new(false) }
    }
    /// Polices, lues à la première demande (une fraction de seconde).
    fn fonts(&self) -> Arc<Fonts> {
        let mut f = lock(&self.fonts);
        f.get_or_insert_with(|| {
            let new = Arc::new(Fonts::load(&fonts_dir()));
            *lock(&self.families) = Some(Arc::new(new.families()));
            new
        })
        .clone()
    }
}

/// Ce qu'il faut montrer.
#[derive(Clone, Debug)]
pub struct FrameAsk {
    pub photo: PhotoId,
    pub frame: Frame,
    /// Grand côté de l'aperçu.
    pub side: u32,
    /// Reprendre la prise de vue du RAW de même nom, si la photo n'en a plus.
    pub borrow: bool,
}

/// Aperçu, dans l'espace de l'écran.
#[derive(Clone, Debug)]
pub struct FrameView {
    pub photo: PhotoId,
    pub pixels: Arc<Pixels>,
    /// Taille du fichier qui serait écrit.
    pub size: (u32, u32),
    pub warnings: Vec<String>,
}

/// Des cadres à écrire.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameJob {
    pub photos: Vec<PhotoId>,
    pub frame: Frame,
    pub folder: PathBuf,
    pub borrow: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FrameState {
    pub phase: Phase,
    pub agent: bool,
    pub act: i64,
    pub total: usize,
    pub done: usize,
    pub folder: PathBuf,
    pub written: Vec<PathBuf>,
    pub errors: Vec<(String, String)>,
    pub message: Option<String>,
}

/// Tout ce qu'une photo apporte à son cadre.
struct Subject {
    facts: Facts,
    meta: Meta,
    make: String,
    tone: Rgb,
}

impl Library {
    /// RAW du même nom, d'où reprendre une prise de vue effacée : dans le même dossier d'abord, puis
    /// ailleurs s'il n'y en a qu'un.
    pub fn raw_twin(&self, id: PhotoId) -> Option<PhotoId> {
        let p = self.get(id)?;
        if p.kind.is_raw() || !Facts::bare(&p.shot) {
            return None;
        }
        let stem = p.stem().to_lowercase();
        let ok = |o: &&Photo| o.kind.is_raw() && !Facts::bare(&o.shot) && o.stem().to_lowercase() == stem;
        let near = self.in_folder(p.folder).into_iter().flat_map(|m| m.values()).filter_map(|i| self.get(*i)).find(ok);
        near.map(|o| o.id).or_else(|| {
            let mut far = self.visible().filter(ok);
            let one = far.next()?;
            far.next().is_none().then_some(one.id)
        })
    }
}

impl Inner {
    fn subject(&self, id: PhotoId, borrow: bool) -> Result<Subject, String> {
        let (p, path) = self.source(id)?;
        let twin = if borrow { self.read().raw_twin(id) } else { None }.and_then(|t| self.source(t).ok());
        let (from, at) = twin.as_ref().map_or((&p, &path), |t| (&t.0, &t.1));
        let previews = shelfcraft_media::probe(at, from.kind).map(|i| i.previews).unwrap_or_default();
        let meta = Meta::read(at, from.kind, &previews);
        let model = from.shot.camera.as_deref().unwrap_or_default().to_string();
        let camera = lock(&self.frames.extras).names.get(&model).filter(|n| !n.trim().is_empty()).cloned();
        let mut small = shelfcraft_media::shrink(self.thumb(id)?, 128);
        if self.sys.wide_color() {
            convert(&mut small.rgba, Colors::P3, false);
        }
        let facts = Facts { shot: from.shot.clone(), camera, artist: meta.artist(), keywords: p.marks.keywords.clone(), name: p.stem().into() };
        Ok(Subject { facts, make: meta.make().unwrap_or_default(), meta, tone: dominant(&small) })
    }

    /// Logo de cet appareil : celui dont le nom correspond le plus précisément.
    fn logo(&self, s: &Subject, fonts: &Fonts) -> Result<Option<Logo>, String> {
        let words = [s.make.as_str(), s.facts.shot.camera.as_deref().unwrap_or_default(), s.facts.camera.as_deref().unwrap_or_default()].map(keywords::fold).join(" ");
        let best = {
            let x = lock(&self.frames.extras);
            let score = |l: &LogoFile| {
                let list: Vec<String> = l.cameras.split(',').map(|w| keywords::fold(w.trim())).filter(|w| !w.is_empty()).collect();
                if list.is_empty() { Some(0) } else { list.iter().filter(|w| words.contains(w.as_str())).map(String::len).max() }
            };
            x.logos.iter().filter_map(|l| Some((score(l)?, l.file.clone()))).max_by_key(|l| l.0)
        };
        let Some((_, file)) = best else { return Ok(None) };
        let data = std::fs::read(logos_dir().join(&file)).map_err(|e| format!("{file} : {}", io_text(&e)))?;
        Logo::read(&data, fonts).map(Some).map_err(|e| format!("{file} : {e}"))
    }

    /// La photo à l'endroit, dans l'espace du fichier à écrire.
    fn framed(&self, id: PhotoId, side: u32, space: Space) -> Result<(Pixels, bool), String> {
        let (p, path) = self.source(id)?;
        if p.missing {
            return Err(tr("Fichier introuvable.").into());
        }
        let want = match space {
            Space::Photo => None,
            Space::Srgb => Some(false),
            Space::P3 => Some(true),
        };
        let probe = shelfcraft_media::probe(&path, p.kind)?;
        let (x, wide) = shelfcraft_media::load_as(&path, p.kind, &probe, side, &*self.sys, want)?;
        Ok((shelfcraft_media::upright(x, p.orientation()), wide))
    }

    /// La même, réduite et gardée d'un aperçu à l'autre.
    fn framed_small(&self, id: PhotoId, side: u32, space: Space) -> Result<Arc<(Pixels, bool)>, String> {
        let (p, _) = self.source(id)?;
        let want = [None, Some(false), Some(true)][space as usize];
        let hit = |d: &Decoded| (d.0, d.1, d.2, d.3, d.4) == (id, p.print, side, want, p.orientation());
        if let Some(d) = lock(&self.frames.decoded).as_ref().filter(|d| hit(d)) {
            return Ok(d.5.clone());
        }
        let (x, wide) = self.framed(id, side, space)?;
        let x = Arc::new((shelfcraft_media::shrink(x, side), wide));
        *lock(&self.frames.decoded) = Some((id, p.print, side, want, p.orientation(), x.clone()));
        Ok(x)
    }

    fn frame_view(&self, a: &FrameAsk) -> Result<FrameView, String> {
        let fonts = self.frames.fonts();
        let s = self.subject(a.photo, a.borrow)?;
        let photo = self.framed_small(a.photo, a.side.clamp(64, 4096) * 2, a.frame.output.space)?;
        let (full, raw) = {
            let lib = self.read();
            let p = lib.get(a.photo).ok_or(tr("Photo inconnue."))?;
            let (w, h) = p.shot.preview;
            (if w == 0 { (photo.0.w, photo.0.h) } else if p.orientation().swaps() { (h, w) } else { (w, h) }, p.kind.is_raw())
        };
        let mut warnings = Vec::new();
        let logo = if a.frame.logo == LogoSpot::None { None } else { self.logo(&s, &fonts).unwrap_or_else(|e| { warnings.push(e); None }) };
        let last = a.frame.plan(full.0, full.1, None);
        let plan = a.frame.plan(full.0, full.1, Some(a.side.min(last.w.max(last.h))));
        let mut pixels = render(&Input { frame: &a.frame, facts: &s.facts, photo: &photo.0, wide: photo.1, tone: s.tone, logo: logo.as_ref(), fonts: &fonts }, &plan)?;
        convert(&mut pixels.rgba, if photo.1 { Colors::P3 } else { Colors::Srgb }, self.sys.wide_color());
        let size = |w: u32, h: u32| format!("{w} × {h}");
        if raw && full.0.max(full.1) < SMALL {
            warnings.push(tf!("Ce RAW ne contient qu'un petit aperçu, de {taille} pixels. Pour une image plus fine, exporte-le d'abord depuis Lightroom ou LightCraft.", taille = size(full.0, full.1)));
        } else if last.photo[2] as f64 > last.crop[2] * full.0 as f64 * 1.05 {
            warnings.push(tf!("La photo est agrandie : elle ne fait que {taille} pixels.", taille = size(full.0, full.1)));
        }
        let edge = match a.frame.spot {
            Spot::Below => last.h - last.photo[1] - last.photo[3],
            Spot::Above => last.photo[1],
            _ => u32::MAX,
        };
        if (edge as f64) < last.unit * 1.5 && a.frame.lines.iter().any(|l| !l.text.trim().is_empty()) {
            warnings.push(tr("La marge est trop petite pour le texte.").into());
        }
        Ok(FrameView { photo: a.photo, pixels: Arc::new(pixels), size: (last.w, last.h), warnings })
    }

    /// Écrit un cadre ; renvoie son chemin.
    fn frame_file(&self, job: &FrameJob, id: PhotoId, n: usize) -> Result<PathBuf, String> {
        let fonts = self.frames.fonts();
        let f = &job.frame;
        let s = self.subject(id, job.borrow)?;
        let logo = if f.logo == LogoSpot::None { None } else { self.logo(&s, &fonts)? };
        let (photo, wide) = self.framed(id, u32::MAX, f.output.space)?;
        let plan = f.plan(photo.w, photo.h, None);
        let out = render(&Input { frame: f, facts: &s.facts, photo: &photo, wide, tone: s.tone, logo: logo.as_ref(), fonts: &fonts }, &plan)?;
        drop(photo);
        let exif = (f.output.exif && !s.meta.is_empty()).then(|| s.meta.block(out.w, out.h, wide, f.output.gps));
        let data = encode(&out, wide, exif, f.output.format, f.output.quality)?;
        let x = &s.facts;
        let camera = x.camera.as_deref().or(x.shot.camera.as_deref()).unwrap_or_default();
        let facts = rename::Facts { when: x.shot.taken.unwrap_or_else(date::now), camera, lens: x.shot.lens.as_deref().unwrap_or_default(), stem: &x.name, counter: n as u32 + 1, project: "", date: Default::default(), keywords: &x.keywords };
        let stem = Template::parse(&f.output.name)?.name(&facts);
        self.put_new(&job.folder, &stem, f.output.format.ext(), &data)
    }

    /// Pose un fichier sous un nom libre, sans jamais en remplacer un.
    fn put_new(&self, dir: &Path, stem: &str, ext: &str, data: &[u8]) -> Result<PathBuf, String> {
        use std::io::Write;
        static N: AtomicUsize = AtomicUsize::new(0);
        let tmp = dir.join(format!("{TEMP}{}-{}.tmp", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let r = (|| {
            let mut f = std::fs::File::options().write(true).create_new(true).open(&tmp).map_err(|e| shelfcraft_core::io_text(&e))?;
            f.write_all(data).and_then(|_| f.sync_all()).map_err(|e| shelfcraft_core::io_text(&e))?;
            drop(f);
            let mut name = stem.to_string();
            for _ in 0..10_000 {
                let to = dir.join(format!("{name}.{ext}"));
                // Deux « a.jpg » et « A.JPG » sont le même fichier sur un Mac.
                if std::fs::symlink_metadata(&to).is_err() {
                    match self.sys.rename_new(&tmp, &to) {
                        Ok(()) => return Ok(to),
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                        Err(e) => return Err(shelfcraft_core::io_text(&e)),
                    }
                }
                name = bump(stem, &stems(dir), 1);
            }
            Err(tr("Aucun nom libre dans ce dossier.").into())
        })();
        if r.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        r
    }

    fn frame_state(&self, f: impl FnOnce(&mut FrameState)) {
        if let Some(s) = &mut lock(&self.frames.run).state {
            f(s);
        }
        (self.wake)();
    }

    fn frame_all(&self, job: &FrameJob) {
        let _awake = self.sys.keep_awake();
        self.frames.fonts();
        let next = AtomicUsize::new(0);
        // L'AVIF occupe déjà plusieurs cœurs ; ailleurs, la mémoire limite : une photo de 24 Mpx et son
        // cadre pèsent 250 Mo.
        let threads = if job.frame.output.format == Format::Avif { 2 } else { 4 }.min(job.photos.len());
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    while !self.frames.stop.load(Ordering::Relaxed) {
                        let n = next.fetch_add(1, Ordering::Relaxed);
                        let Some(id) = job.photos.get(n).copied() else { return };
                        // Un fichier piégé peut faire paniquer un décodeur : les autres continuent.
                        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.frame_file(job, id, n))).unwrap_or_else(|_| Err(tr("Image illisible : fichier abîmé ou variante inconnue.").into()));
                        let name = self.read().get(id).map_or_else(|| id.to_string(), |p| p.name.clone());
                        if r.is_err() && !job.folder.is_dir() {
                            self.frames.stop.store(true, Ordering::Relaxed);
                            self.frame_state(|s| s.message = Some(tr("Le dossier de sortie n'est plus accessible.").into()));
                        }
                        self.frame_state(|s| {
                            match r {
                                Ok(p) => s.written.push(p),
                                Err(e) => s.errors.push((name, e)),
                            }
                            s.done += 1;
                        });
                    }
                });
            }
        });
        let (mut phase, mut said) = (Phase::Done, None);
        self.frame_state(|s| {
            s.phase = if s.done < s.total { Phase::Stopped } else { Phase::Done };
            phase = s.phase;
            said = s.message.clone().or_else(|| (!s.errors.is_empty()).then(|| tn!(s.errors.len(), "{n} photo n'a pas pu être traitée.", "{n} photos n'ont pas pu être traitées.")));
        });
        self.act_over(crate::agents::now(), phase, said);
    }
}

/// Aperçu calculé à côté de l'interface ; l'ancien reste affiché en attendant.
#[derive(Default)]
pub struct FrameLater {
    key: u64,
    shown: Option<Result<FrameView, String>>,
    /// Numéro du résultat montré : change avec lui.
    pub rev: u64,
    busy: Arc<AtomicBool>,
    slot: Arc<Mutex<Option<(u64, Result<FrameView, String>)>>>,
}

impl FrameLater {
    /// `true` : à jour.
    pub fn get(&mut self, e: &Engine, key: u64, ask: impl FnOnce() -> FrameAsk) -> (Option<&Result<FrameView, String>>, bool) {
        if let Some((k, r)) = lock(&self.slot).take() {
            (self.key, self.shown) = (k, Some(r));
            self.rev += 1;
        }
        let fresh = self.shown.is_some() && self.key == key;
        if !fresh && !self.busy.swap(true, Ordering::Relaxed) {
            let (ask, busy, slot, i) = (ask(), self.busy.clone(), self.slot.clone(), e.inner.clone());
            let r = std::thread::Builder::new().name("cadre".into()).spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| i.frame_view(&ask))).unwrap_or_else(|_| Err(tr("Image illisible : fichier abîmé ou variante inconnue.").into()));
                *lock(&slot) = Some((key, r));
                busy.store(false, Ordering::Relaxed);
                (i.wake)();
            });
            if r.is_err() {
                self.busy.store(false, Ordering::Relaxed);
            }
        }
        (self.shown.as_ref(), fresh)
    }
    /// Ce qui est montré en ce moment.
    pub fn shown(&self) -> Option<&Result<FrameView, String>> {
        self.shown.as_ref()
    }
    #[doc(hidden)]
    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::Relaxed) || lock(&self.slot).is_some()
    }
}

impl Engine {
    // --- Préréglages ---

    pub fn frame_presets(&self) -> Vec<Frame> {
        lock(&self.inner.frames.shelf).all()
    }
    pub fn frame_preset(&self, name: &str) -> Option<Frame> {
        lock(&self.inner.frames.shelf).get(name)
    }
    pub fn broken_frames(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.inner.frames.shelf).broken)
    }
    /// `old` : le nom précédent, `None` pour un nouveau.
    pub fn save_frame_preset(&self, old: Option<&str>, f: Frame) -> Result<(), String> {
        check_frame(&f)?;
        lock(&self.inner.frames.shelf).save(old, f)?;
        (self.inner.wake)();
        Ok(())
    }
    pub fn delete_frame_preset(&self, name: &str) -> Result<(), String> {
        lock(&self.inner.frames.shelf).delete(name, &*self.inner.sys)
    }

    // --- Appareils, logos, polices ---

    fn edit_extras(&self, f: impl FnOnce(&mut Extras)) -> Result<(), String> {
        let mut x = lock(&self.inner.frames.extras);
        f(&mut x);
        let json = serde_json::to_vec_pretty(&*x).map_err(|e| e.to_string())?;
        settings::write_atomic(&extras_path(), &json).map_err(|e| io_text(&e))
    }
    /// Nom à afficher pour chaque appareil renommé.
    pub fn camera_names(&self) -> BTreeMap<String, String> {
        lock(&self.inner.frames.extras).names.clone()
    }
    /// Vide : le nom du fichier.
    pub fn name_camera(&self, model: &str, name: &str) -> Result<(), String> {
        self.edit_extras(|x| {
            if name.trim().is_empty() {
                x.names.remove(model);
            } else {
                x.names.insert(model.into(), name.trim().into());
            }
        })
    }
    pub fn logos(&self) -> Vec<LogoFile> {
        lock(&self.inner.frames.extras).logos.clone()
    }
    /// Copie un SVG ou un PNG parmi les logos. Son nom sert de marque au départ.
    pub fn import_logo(&self, from: &Path) -> Result<(), String> {
        let data = std::fs::read(from).map_err(|e| io_text(&e))?;
        Logo::read(&data, &self.inner.frames.fonts())?;
        let stem = from.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let ext = if data.starts_with(b"\x89PNG") { "png" } else { "svg" };
        std::fs::create_dir_all(logos_dir()).map_err(|e| io_text(&e))?;
        let to = self.inner.put_new(&logos_dir(), &stem, ext, &data)?;
        let file = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.edit_extras(|x| x.logos.push(LogoFile { file, cameras: stem.replace(['-', '_'], " ") }))
    }
    pub fn set_logo_cameras(&self, file: &str, cameras: &str) -> Result<(), String> {
        self.edit_extras(|x| x.logos.iter_mut().filter(|l| l.file == file).for_each(|l| l.cameras = cameras.into()))
    }
    /// La copie faite par l'app va à la Corbeille.
    pub fn remove_logo(&self, file: &str) -> Result<(), String> {
        let path = logos_dir().join(file);
        if path.exists() {
            self.inner.sys.trash(&path)?;
        }
        self.edit_extras(|x| x.logos.retain(|l| l.file != file))
    }

    /// Familles de polices ; `None` le temps de les lire, à côté.
    pub fn font_families(&self) -> Option<Arc<Vec<String>>> {
        let f = &self.inner.frames;
        let have = lock(&f.families).clone();
        if have.is_none() && !f.loading.swap(true, Ordering::Relaxed) {
            let i = self.inner.clone();
            let _ = std::thread::Builder::new().name("polices".into()).spawn(move || {
                i.frames.fonts();
                i.frames.loading.store(false, Ordering::Relaxed);
                (i.wake)();
            });
        }
        have
    }
    /// Copie une police parmi celles de l'app. Renvoie sa famille.
    pub fn import_font(&self, from: &Path) -> Result<String, String> {
        let data = std::fs::read(from).map_err(|e| io_text(&e))?;
        let family = Fonts::family_of(&data)?;
        let ext = if data.starts_with(b"OTTO") { "otf" } else { "ttf" };
        std::fs::create_dir_all(fonts_dir()).map_err(|e| io_text(&e))?;
        self.inner.put_new(&fonts_dir(), &from.file_stem().unwrap_or_default().to_string_lossy(), ext, &data)?;
        *lock(&self.inner.frames.fonts) = None;
        *lock(&self.inner.frames.families) = None;
        Ok(family)
    }

    // --- Aperçu et export ---

    /// Aperçu tout de suite, en JPEG, pour un agent.
    pub fn frame_picture(&self, a: &FrameAsk) -> Result<(Vec<u8>, FrameView), String> {
        let v = self.inner.frame_view(a)?;
        Ok((shelfcraft_media::encode_thumb(&v.pixels, 85)?, v))
    }

    pub fn frame_state(&self) -> Option<FrameState> {
        lock(&self.inner.frames.run).state.clone()
    }
    pub fn framing(&self) -> bool {
        lock(&self.inner.frames.run).state.as_ref().is_some_and(|s| s.phase == Phase::Running)
    }
    /// S'arrête après les images en cours ; ce qui est écrit reste.
    pub fn cancel_frames(&self) {
        self.inner.frames.stop.store(true, Ordering::Relaxed);
    }

    /// Écrit les cadres, en arrière-plan.
    pub fn export_frames(&self, job: FrameJob, agent: bool) -> Result<(), String> {
        check_frame(&job.frame)?;
        if job.photos.is_empty() {
            return Err(tr("Choisis d'abord des photos.").into());
        }
        let mut r = lock(&self.inner.frames.run);
        if r.state.as_ref().is_some_and(|s| s.phase == Phase::Running) {
            return Err(tr("Un export de cadres est déjà en cours.").into());
        }
        std::fs::create_dir_all(&job.folder).map_err(|e| tf!("Dossier impossible à créer : {e}", e = shelfcraft_core::io_text(&e)))?;
        if let Some(t) = r.thread.take() {
            let _ = t.join();
        }
        self.inner.frames.stop.store(false, Ordering::Relaxed);
        let act = crate::agents::now();
        r.state = Some(FrameState { agent, act, total: job.photos.len(), folder: job.folder.clone(), ..Default::default() });
        let i = self.inner.clone();
        if act != 0 {
            i.act(act, |a| (a.state, a.label) = (ActState::Running, tn!(job.photos.len(), "Créer {n} image encadrée", "Créer {n} images encadrées")));
        }
        match std::thread::Builder::new().name("cadres".into()).spawn(move || crate::on_behalf(act, || i.frame_all(&job))) {
            Ok(t) => r.thread = Some(t),
            Err(e) => {
                r.state = None;
                return Err(e.to_string());
            }
        }
        Ok(())
    }

    /// Un agent propose un export : l'utilisateur accepte ou refuse dans l'app.
    pub fn ask_frames(&self, job: FrameJob) -> Result<(), String> {
        check_frame(&job.frame)?;
        if lock(&self.inner.frames.run).state.as_ref().is_some_and(|s| matches!(s.phase, Phase::Running | Phase::Waiting)) {
            return Err(tr("Un export de cadres est déjà en cours, ou attend l'accord de l'utilisateur.").into());
        }
        let state = FrameState { phase: Phase::Waiting, agent: true, act: crate::agents::now(), total: job.photos.len(), folder: job.folder.clone(), ..Default::default() };
        self.ask_user(Request::Frames(Box::new(job)))?;
        lock(&self.inner.frames.run).state = Some(state);
        Ok(())
    }
    /// Sans effet si l'export a démarré.
    pub fn refuse_frames(&self) {
        let mut act = 0;
        self.inner.frame_state(|s| {
            if s.phase == Phase::Waiting {
                s.phase = Phase::Refused;
                act = s.act;
            }
        });
        self.inner.act_state(act, ActState::Refused);
    }
}

/// Un réglage que l'on peut enregistrer et exporter.
fn check_frame(f: &Frame) -> Result<(), String> {
    if let Some(e) = f.lines.iter().find_map(|l| frame::check(&l.text)) {
        return Err(e);
    }
    Template::parse(&f.output.name).map(drop)
}
