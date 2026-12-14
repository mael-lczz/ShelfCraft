//! Images sur la carte graphique. La copie se fait dans un fil à part : une photo de 24 Mpx ne
//! retarde jamais l'affichage.

use eframe::egui_wgpu::{RenderState, wgpu};
use egui::{ColorImage, Context, TextureHandle, TextureId, TextureOptions};
use shelfcraft_core::{PhotoId, Pixels};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// Vignettes gardées en plus de celles à l'écran.
const SPARE_THUMBS: usize = 240;
/// Grandes images gardées, en octets.
const LARGE_BYTES: u64 = 700 << 20;

/// Histogramme : rouge, vert, bleu, de 0 à 1.
pub type Histogram = [[f32; 64]; 3];

enum Handle {
    Native(TextureId, wgpu::Texture),
    Egui(TextureHandle),
}

pub struct Tex {
    handle: Handle,
    pub w: u32,
    pub h: u32,
    /// Contenu de la photo quand elle a été décodée.
    print: u64,
    /// Côté demandé.
    pub side: u32,
    used: u64,
    pub histogram: Option<Box<Histogram>>,
}

impl Tex {
    pub fn id(&self) -> TextureId {
        match &self.handle {
            Handle::Native(id, _) => *id,
            Handle::Egui(h) => h.id(),
        }
    }
    fn bytes(&self) -> u64 {
        self.w as u64 * self.h as u64 * 4
    }
}

struct Job {
    id: PhotoId,
    side: Option<u32>,
    print: u64,
    pixels: Pixels,
}

struct Ready {
    job: Job,
    texture: Option<wgpu::Texture>,
    histogram: Option<Box<Histogram>>,
}

pub struct Textures {
    gpu: Option<RenderState>,
    tx: Sender<Job>,
    rx: Receiver<Ready>,
    pub thumbs: HashMap<PhotoId, Tex>,
    pub large: HashMap<PhotoId, Tex>,
    /// Erreurs, gardées un moment pour ne pas réessayer à chaque image.
    failed: HashMap<(PhotoId, bool), (String, u64, Instant)>,
    flying: HashSet<(PhotoId, bool)>,
    frame: u64,
    pub max_side: u32,
}

fn histogram(p: &Pixels) -> Box<Histogram> {
    let mut n = [[0u32; 64]; 3];
    for c in p.rgba.as_chunks::<4>().0 {
        for k in 0..3 {
            n[k][c[k] as usize >> 2] += 1;
        }
    }
    // Un aplat blanc ou noir (fond de logo, ciel brûlé) n'écrase pas le reste.
    let mut inner: Vec<u32> = n.iter().flat_map(|c| c[1..63].iter().copied()).collect();
    inner.sort_unstable();
    let top = (inner[inner.len() - 1].max(1) as f32).min(inner[inner.len() * 97 / 100].max(1) as f32 * 1.8);
    Box::new(n.map(|c| c.map(|v| (v as f32 / top).min(1.0))))
}

fn upload(gpu: &RenderState, p: &Pixels, mips: bool) -> wgpu::Texture {
    // Les niveaux réduits évitent le moiré des petites vignettes.
    let levels = if mips { (p.w.min(p.h).max(1).ilog2()).clamp(1, 4) } else { 1 };
    let size = |w, h| wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("photo"),
        size: size(p.w, p.h),
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let write = |level: u32, w: u32, h: u32, data: &[u8]| {
        let to = wgpu::TexelCopyTextureInfo { texture: &t, mip_level: level, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All };
        gpu.queue.write_texture(to, data, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) }, size(w, h));
    };
    write(0, p.w, p.h, &p.rgba);
    let mut last = std::borrow::Cow::Borrowed(p);
    for l in 1..levels {
        let q = half(&last);
        // Le pilote attend exactement la moitié, arrondie en dessous.
        write(l, q.w, q.h, &q.rgba);
        last = std::borrow::Cow::Owned(q);
    }
    gpu.queue.submit([]);
    t
}

/// Moitié, par moyenne de quatre pixels.
fn half(p: &Pixels) -> Pixels {
    let (w, h) = ((p.w / 2).max(1), (p.h / 2).max(1));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            for c in 0..4 {
                let at = |dx: u32, dy: u32| p.rgba[(((y * 2 + dy).min(p.h - 1) * p.w + (x * 2 + dx).min(p.w - 1)) * 4 + c) as usize] as u32;
                rgba.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8);
            }
        }
    }
    Pixels { w, h, rgba }
}

impl Textures {
    pub fn new(ctx: &Context, gpu: Option<RenderState>) -> Textures {
        let (tx, jobs) = channel::<Job>();
        let (done, rx) = channel();
        let max_side = gpu.as_ref().map_or(8192, |g| g.device.limits().max_texture_dimension_2d).min(16384);
        let (g, c) = (gpu.clone(), ctx.clone());
        let _ = std::thread::Builder::new().name("textures".into()).spawn(move || {
            for job in jobs {
                let thumb = job.side.is_none();
                let histogram = thumb.then(|| histogram(&job.pixels));
                let texture = g.as_ref().map(|g| upload(g, &job.pixels, thumb));
                if done.send(Ready { job, texture, histogram }).is_err() {
                    return;
                }
                c.request_repaint();
            }
        });
        Textures { gpu, tx, rx, thumbs: HashMap::new(), large: HashMap::new(), failed: HashMap::new(), flying: HashSet::new(), frame: 0, max_side }
    }

    /// Image décodée par le moteur. `side` : grande image.
    pub fn put(&mut self, id: PhotoId, side: Option<u32>, print: u64, r: Result<Pixels, String>) {
        let key = (id, side.is_some());
        match r {
            Ok(p) if p.w > 0 && p.h > 0 && p.w.max(p.h) <= self.max_side => {
                self.failed.remove(&key);
                self.flying.insert(key);
                let _ = self.tx.send(Job { id, side, print, pixels: p });
            }
            Ok(_) => {}
            Err(e) => {
                self.failed.insert(key, (e, print, Instant::now()));
            }
        }
    }

    /// Au début de chaque image : reprend ce qui est prêt, oublie ce qui ne sert plus.
    pub fn begin(&mut self, ctx: &Context) {
        self.frame += 1;
        while let Ok(r) = self.rx.try_recv() {
            let Job { id, side, print, pixels } = r.job;
            let (w, h) = (pixels.w, pixels.h);
            let handle = match (r.texture, &self.gpu) {
                (Some(t), Some(g)) => {
                    let view = t.create_view(&Default::default());
                    let f = wgpu::FilterMode::Linear;
                    let s = wgpu::SamplerDescriptor { mag_filter: f, min_filter: f, mipmap_filter: wgpu::MipmapFilterMode::Linear, ..Default::default() };
                    Handle::Native(g.renderer.write().register_native_texture_with_sampler_options(&g.device, &view, s), t)
                }
                _ => Handle::Egui(ctx.load_texture("photo", ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &pixels.rgba), TextureOptions::LINEAR)),
            };
            let t = Tex { handle, w, h, print, side: side.unwrap_or(0), used: self.frame, histogram: r.histogram };
            let key = (id, side.is_some());
            self.flying.remove(&key);
            let old = if key.1 { self.large.insert(id, t) } else { self.thumbs.insert(id, t) };
            self.free(old);
        }
        self.purge();
    }

    fn free(&self, t: Option<Tex>) {
        if let Some(Tex { handle: Handle::Native(id, texture), .. }) = t {
            if let Some(g) = &self.gpu {
                g.renderer.write().free_texture(&id);
            }
            drop(texture);
        }
    }

    fn purge(&mut self) {
        let now = self.frame;
        let on_screen = self.thumbs.values().filter(|t| t.used + 2 >= now).count();
        if self.thumbs.len() > on_screen + SPARE_THUMBS {
            let mut v: Vec<(u64, PhotoId)> = self.thumbs.iter().filter(|t| t.1.used + 2 < now).map(|(i, t)| (t.used, *i)).collect();
            v.sort_unstable();
            for (_, id) in v.into_iter().take(self.thumbs.len() - on_screen - SPARE_THUMBS) {
                let t = self.thumbs.remove(&id);
                self.free(t);
            }
        }
        let mut total: u64 = self.large.values().map(Tex::bytes).sum();
        if total > LARGE_BYTES {
            let mut v: Vec<(u64, PhotoId)> = self.large.iter().filter(|t| t.1.used + 2 < now).map(|(i, t)| (t.used, *i)).collect();
            v.sort_unstable();
            for (_, id) in v {
                if total <= LARGE_BYTES {
                    break;
                }
                let t = self.large.remove(&id);
                total -= t.as_ref().map_or(0, Tex::bytes);
                self.free(t);
            }
        }
    }

    /// Les grandes images ne servent plus (retour à la grille).
    pub fn drop_large(&mut self) {
        for t in std::mem::take(&mut self.large).into_values() {
            self.free(Some(t));
        }
    }

    /// Vignette utilisable ; `fresh` est faux s'il faut la redemander.
    pub fn thumb(&mut self, id: PhotoId, print: u64) -> (Option<&Tex>, bool) {
        let f = self.frame;
        let fresh = self.thumbs.get(&id).is_some_and(|t| t.print == print) || self.flying.contains(&(id, false)) || self.recent(id, false, print);
        let t = self.thumbs.get_mut(&id).map(|t| {
            t.used = f;
            &*t
        });
        (t, fresh)
    }

    /// Grande image d'au moins `side` pixels, ou entière (`whole` : côté de l'image entière).
    pub fn has_large(&mut self, id: PhotoId, print: u64, side: u32, whole: u32) -> bool {
        let f = self.frame;
        let ok = self.large.get_mut(&id).is_some_and(|t| {
            t.used = f;
            t.print == print && (t.side >= side || t.w.max(t.h) >= whole.max(1))
        });
        ok || self.recent(id, true, print)
    }

    fn recent(&self, id: PhotoId, large: bool, print: u64) -> bool {
        self.failed.get(&(id, large)).is_some_and(|f| f.1 == print && f.2.elapsed() < Duration::from_secs(8))
    }
    pub fn error(&self, id: PhotoId) -> Option<&str> {
        self.failed.get(&(id, true)).or_else(|| self.failed.get(&(id, false))).map(|f| f.0.as_str())
    }
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        !self.flying.is_empty()
    }
    pub fn forget_errors(&mut self) {
        self.failed.clear();
    }
}
