//! Peint un cadre. Les couches, de bas en haut : fond, ombre, photo, voile, texte et logo.

use crate::fonts::{Fonts, Shaped};
use crate::logo::Logo;
use resvg::tiny_skia::{Color, FillRule, Paint, Pixmap, Transform};
use shelfcraft_core::frame::{Align, Facts, Fill, Frame, LogoSpot, Plan, Rgb, Spot, fill};
use shelfcraft_core::Pixels;
use shelfcraft_media::color::{Source, convert};

/// Tout ce qu'il faut pour peindre un cadre.
pub struct Input<'a> {
    pub frame: &'a Frame,
    pub facts: &'a Facts,
    /// À l'endroit.
    pub photo: &'a Pixels,
    /// Les pixels sont en Display P3 ; sinon en sRGB. L'image rendue est dans le même espace.
    pub wide: bool,
    /// Couleur dominante, en sRGB (`dominant`).
    pub tone: Rgb,
    pub logo: Option<&'a Logo>,
    pub fonts: &'a Fonts,
}

const DARK: Rgb = Rgb([20, 20, 20]);
const LIGHT: Rgb = Rgb([255, 255, 255]);

/// Couleur sRGB dans l'espace de l'image.
fn to_space(c: Rgb, wide: bool) -> [u8; 3] {
    let mut p = [c.0[0], c.0[1], c.0[2], 255];
    convert(&mut p, Source::Srgb, wide);
    [p[0], p[1], p[2]]
}

/// Clarté perçue, de 0 à 1.
fn light(c: [f32; 3]) -> f32 {
    (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]) / 255.0
}

fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    Rgb([0, 1, 2].map(|i| (a.0[i] as f32 * (1.0 - k) + b.0[i] as f32 * k).round() as u8))
}

/// Couleur dominante d'une vignette sRGB : la plus présente, en préférant les couleurs aux gris.
pub fn dominant(p: &Pixels) -> Rgb {
    let mut bins = vec![[0f64; 4]; 4096];
    for c in p.rgba.as_chunks::<4>().0 {
        let v = [c[0], c[1], c[2]];
        let (max, min) = (v.iter().max().copied().unwrap_or(0) as f64, v.iter().min().copied().unwrap_or(0) as f64);
        // Un ciel noir ou brûlé couvre souvent la moitié de l'image sans rien dire d'elle.
        let dull = if max < 45.0 || min > 235.0 { 0.12 } else { 1.0 };
        let weight = (0.15 + (max - min) / 255.0) * dull;
        let b = &mut bins[(v[0] as usize >> 4) << 8 | (v[1] as usize >> 4) << 4 | v[2] as usize >> 4];
        (0..3).for_each(|k| b[k] += v[k] as f64 * weight);
        b[3] += weight;
    }
    let best = bins.iter().max_by(|a, b| a[3].total_cmp(&b[3])).copied().unwrap_or_default();
    if best[3] == 0.0 { DARK } else { Rgb([0, 1, 2].map(|k| (best[k] / best[3]).round() as u8)) }
}

struct Canvas {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

impl Canvas {
    /// Peint chaque pixel d'une zone, plusieurs lignes à la fois.
    fn rows(&mut self, y0: usize, y1: usize, f: impl Fn(usize, &mut [u8]) + Sync) {
        let (w, y1) = (self.w * 4, y1.min(self.h));
        if y0 >= y1 {
            return;
        }
        let part = &mut self.rgba[y0 * w..y1 * w];
        let threads = if part.len() > 4 << 20 { std::thread::available_parallelism().map_or(4, |n| n.get()).min(8) } else { 1 };
        let lines = (y1 - y0).div_ceil(threads);
        std::thread::scope(|s| {
            for (k, block) in part.chunks_mut(lines * w).enumerate() {
                let f = &f;
                let mut go = move || block.chunks_mut(w).enumerate().for_each(|(j, row)| f(y0 + k * lines + j, row));
                if threads == 1 { go() } else { drop(s.spawn(go)) }
            }
        });
    }
    /// Couleur moyenne d'une zone.
    fn mean(&self, x: usize, y: usize, w: usize, h: usize) -> [f32; 3] {
        let (mut sum, mut n) = ([0f64; 3], 0f64);
        let step = (w.max(h) / 200).max(1);
        for j in (y..(y + h).min(self.h)).step_by(step) {
            for i in (x..(x + w).min(self.w)).step_by(step) {
                let at = (j * self.w + i) * 4;
                (0..3).for_each(|k| sum[k] += self.rgba[at + k] as f64);
                n += 1.0;
            }
        }
        sum.map(|s| (s / n.max(1.0)) as f32)
    }
}

fn blend(px: &mut [u8], c: [u8; 3], a: f32) {
    if a > 0.0 {
        (0..3).for_each(|k| px[k] = (px[k] as f32 + (c[k] as f32 - px[k] as f32) * a.min(1.0)).round() as u8);
    }
}

/// Intégrale de la courbe de Gauss : une ombre exacte, sans dépendre de la taille.
fn gauss(x: f32) -> f32 {
    let t = 1.0 / (1.0 + 0.3275911 * (x.abs() / std::f32::consts::SQRT_2));
    let z = x.abs() / std::f32::consts::SQRT_2;
    let e = 1.0 - (((((1.061_405_4 * t - 1.453_152) * t) + 1.421_413_7) * t - 0.284_496_74) * t + 0.254_829_6) * t * (-z * z).exp();
    if x < 0.0 { 0.5 - e / 2.0 } else { 0.5 + e / 2.0 }
}

/// Peint le cadre selon `plan`.
pub fn render(i: &Input, plan: &Plan) -> Result<Pixels, String> {
    let f = i.frame;
    let (w, h) = (plan.w as usize, plan.h as usize);
    let u = plan.unit as f32;
    let ground = match f.fill {
        Fill::Color => f.color,
        Fill::Dominant => i.tone,
        Fill::Pale => mix(i.tone, LIGHT, 0.86),
        Fill::Deep => mix(i.tone, Rgb([0, 0, 0]), 0.8),
    };
    let bg = to_space(ground, i.wide);
    let mut c = Canvas { w, h, rgba: [bg[0], bg[1], bg[2], 255].repeat(w * h) };
    let [px, py, pw, ph] = plan.photo.map(|v| v as usize);

    if f.shadow > 0.0 && f.shadow_size > 0.0 {
        let sigma = f.shadow_size * u / 2.0;
        let force = (f.shadow / 100.0).min(1.0) * 0.6;
        let drop = f.shadow_size * u * 0.35;
        let across: Vec<f32> = (0..w).map(|x| gauss((x as f32 + 0.5 - px as f32) / sigma) - gauss((x as f32 + 0.5 - (px + pw) as f32) / sigma)).collect();
        c.rows(0, h, |y, row| {
            let y = y as f32 + 0.5 - drop;
            let k = (gauss((y - py as f32) / sigma) - gauss((y - (py + ph) as f32) / sigma)) * force;
            if k > 0.002 {
                row.as_chunks_mut::<4>().0.iter_mut().zip(&across).for_each(|(p, a)| blend(p, [0, 0, 0], a * k));
            }
        });
    }

    let photo = shelfcraft_media::resize(i.photo, plan.crop, pw as u32, ph as u32)?;
    let radius = (f.radius.max(0.0) * u).min(pw.min(ph) as f32 / 2.0);
    c.rows(py, py + ph, |y, row| {
        let j = y - py;
        let (src, dst) = (&photo.rgba[j * pw * 4..(j + 1) * pw * 4], &mut row[px * 4..(px + pw) * 4]);
        // Distance au bord droit du coin arrondi, sur cette ligne.
        let dy = radius - (j as f32 + 0.5).min(ph as f32 - j as f32 - 0.5);
        if radius < 0.5 || dy <= 0.0 {
            return dst.copy_from_slice(src);
        }
        for (x, (d, s)) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0).enumerate() {
            let dx = radius - (x as f32 + 0.5).min(pw as f32 - x as f32 - 0.5);
            let a = if dx <= 0.0 { 1.0 } else { (radius - dx.hypot(dy) + 0.5).clamp(0.0, 1.0) };
            blend(d, [s[0], s[1], s[2]], a);
        }
    });

    text(i, plan, &mut c, radius);
    Ok(Pixels { w: plan.w, h: plan.h, rgba: c.rgba })
}

struct Item {
    shaped: Shaped,
    align: Align,
    color: Option<Rgb>,
    opacity: f32,
}

struct Row {
    items: Vec<Item>,
    height: f32,
}

fn rows(i: &Input, u: f32, k: f32, width: f32) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    let mut lines: Vec<(Vec<(&shelfcraft_core::frame::Line, String)>, f32)> = Vec::new();
    // Une ligne sans rien à dire disparaît ; sa voisine garde la hauteur.
    let mut fresh = true;
    for l in &i.frame.lines {
        fresh |= !l.beside;
        let Some(t) = fill(&l.text, i.frame, i.facts) else { continue };
        let height = l.size.clamp(0.1, 60.0) * l.leading.clamp(0.5, 5.0) * u * k;
        match lines.last_mut() {
            Some(row) if !fresh => {
                row.0.push((l, t));
                row.1 = row.1.max(height);
            }
            _ => lines.push((vec![(l, t)], height)),
        }
        fresh = false;
    }
    for (list, height) in lines {
        let shape = |s: f32| list.iter().map(|(l, t)| i.fonts.shape(t, &l.font, l.weight, l.italic, l.size.clamp(0.1, 60.0) * u * k * s)).collect::<Vec<_>>();
        let mut shaped = shape(1.0);
        // Trop large : la ligne entière rétrécit, plutôt que de déborder ou de se chevaucher.
        let gap = if list.len() > 1 { 3.0 * u * k * (list.len() - 1) as f32 } else { 0.0 };
        let need = shaped.iter().map(|s| s.width).sum::<f32>();
        if need + gap > width && need > 0.0 {
            shaped = shape(((width - gap) / need).clamp(0.05, 1.0));
        }
        let items = shaped.into_iter().zip(&list).map(|(shaped, (l, _))| Item { shaped, align: l.align, color: l.color, opacity: (l.opacity / 100.0).clamp(0.0, 1.0) }).collect();
        out.push(Row { items, height });
    }
    out
}

fn text(i: &Input, plan: &Plan, c: &mut Canvas, radius: f32) {
    let f = i.frame;
    let u = plan.unit as f32;
    let [px, py, pw, ph] = plan.photo.map(|v| v as f32);
    let sides = if f.spot.over() { 0.0 } else { f.sides * u };
    let inset = f.inset.max(0.0) * u;
    let (left, right) = ((px - sides + inset).max(0.0), (px + pw + sides - inset).min(c.w as f32));
    let logo = i.logo.filter(|_| f.logo != LogoSpot::None);
    let any = f.lines.iter().any(|l| fill(&l.text, f, i.facts).is_some());
    if right - left < 2.0 || !any && logo.is_none() {
        return;
    }

    // Hauteur du bloc à cette échelle, et place du logo.
    struct Block {
        rows: Vec<Row>,
        logo: (f32, f32),
        /// Bords du texte, à côté du logo.
        x: (f32, f32),
        height: f32,
        k: f32,
    }
    let block = |k: f32| {
        let (mut lw, mut lh) = (0.0, 0.0);
        let mut x = (left, right);
        if let Some(l) = logo {
            lh = f.logo_size.clamp(0.1, 60.0) * u * k;
            lw = lh * l.aspect;
            let most = (right - left) * if f.logo == LogoSpot::Above || !any { 1.0 } else { 0.35 };
            if lw > most {
                (lw, lh) = (most, most / l.aspect);
            }
            let gap = lw + 2.0 * u * k;
            match f.logo {
                LogoSpot::Left => x.0 += gap,
                LogoSpot::Right => x.1 -= gap,
                _ => {}
            }
        }
        let rows = rows(i, u, k, x.1 - x.0);
        let lines: f32 = rows.iter().map(|r| r.height).sum();
        let height = if f.logo == LogoSpot::Above { lines + if lh > 0.0 { lh + if any { 1.2 * u * k } else { 0.0 } } else { 0.0 } } else { lines.max(lh) };
        Block { rows, logo: (lw, lh), x, height, k }
    };
    // Place disponible, et où commence le bloc.
    let mut b = block(1.0);
    let (room, start) = match f.spot {
        Spot::Below => (c.h as f32 - (py + ph), py + ph),
        Spot::Above => (py, 0.0),
        _ => ((ph - 2.0 * inset).max(0.0), py + inset),
    };
    if room < 1.0 {
        return;
    }
    if b.height > room {
        b = block((room / b.height).max(0.02));
    }
    let top = match f.spot {
        // Au milieu de sa marge ; quand l'image est allongée, il reste près de la photo.
        Spot::Below => start + (((f.bottom * u).clamp(b.height, room.max(b.height)) - b.height) / 2.0),
        Spot::Above => py - (f.top * u).clamp(b.height, room.max(b.height)) + ((f.top * u).clamp(b.height, room.max(b.height)) - b.height) / 2.0,
        Spot::OverTop => start,
        Spot::OverBottom => py + ph - inset - b.height,
    };

    if f.spot.over() && f.shade > 0.0 {
        let reach = (b.height + inset * 2.0) * 1.7;
        let force = (f.shade / 100.0).min(1.0);
        let (y0, y1) = if f.spot == Spot::OverBottom { ((py + ph - reach).max(py), py + ph) } else { (py, (py + reach).min(py + ph)) };
        let (x0, x1) = (px as usize, (px + pw) as usize);
        c.rows(y0 as usize, y1 as usize, |y, row| {
            let mid = y as f32 + 0.5;
            let t = if f.spot == Spot::OverBottom { 1.0 - (py + ph - mid) / reach } else { 1.0 - (mid - py) / reach };
            let t = t.clamp(0.0, 1.0);
            let a = t * t * (3.0 - 2.0 * t) * force;
            let dy = radius - (mid - py).min(py + ph - mid);
            for (x, p) in row[x0 * 4..x1 * 4].as_chunks_mut::<4>().0.iter_mut().enumerate() {
                // Le voile suit les coins arrondis.
                let dx = radius - (x as f32 + 0.5).min(pw - x as f32 - 0.5);
                let edge = if radius < 0.5 || dx <= 0.0 || dy <= 0.0 { 1.0 } else { (radius - dx.hypot(dy) + 0.5).clamp(0.0, 1.0) };
                blend(p, [0, 0, 0], a * edge);
            }
        });
    }

    // Noir ou blanc, selon ce qui est derrière.
    let behind = c.mean(left as usize, top.max(0.0) as usize, (right - left).ceil() as usize, b.height.ceil().max(1.0) as usize);
    let auto = if light(behind) > 0.55 { DARK } else { LIGHT };

    // Le texte se peint à part, sur la seule bande qu'il occupe.
    let pad = (u * 2.0).ceil() + 2.0;
    let y0 = (top - pad).max(0.0).floor();
    let band = ((top + b.height + pad).min(c.h as f32) - y0).ceil().max(1.0) as u32;
    let Some(mut layer) = Pixmap::new(c.w as u32, band) else { return };
    let mut y = top - y0;
    let (lw, lh) = b.logo;
    if f.logo == LogoSpot::Above && lh > 0.0 {
        y += lh + if any { 1.2 * u * b.k } else { 0.0 };
    } else {
        y += (b.height - b.rows.iter().map(|r| r.height).sum::<f32>()) / 2.0;
    }
    for r in &b.rows {
        let cap = r.items.iter().map(|s| s.shaped.cap).fold(0.0, f32::max);
        let base = y + (r.height + cap) / 2.0;
        for t in &r.items {
            let x = match t.align {
                Align::Left => b.x.0,
                Align::Center => (b.x.0 + b.x.1 - t.shaped.width) / 2.0,
                Align::Right => b.x.1 - t.shaped.width,
            };
            let Some(path) = &t.shaped.path else { continue };
            let ink = to_space(t.color.unwrap_or(auto), i.wide);
            let mut p = Paint { anti_alias: true, ..Default::default() };
            p.set_color(Color::from_rgba8(ink[0], ink[1], ink[2], (t.opacity * 255.0).round() as u8));
            layer.fill_path(path, &p, FillRule::Winding, Transform::from_translate(x, base), None);
        }
        y += r.height;
    }
    let layer = layer.pixels();
    let width = c.w;
    c.rows(y0 as usize, y0 as usize + band as usize, |y, row| {
        let line = &layer[(y - y0 as usize) * width..][..width];
        for (d, s) in row.as_chunks_mut::<4>().0.iter_mut().zip(line).filter(|x| x.1.alpha() > 0) {
            let keep = 255 - s.alpha() as u32;
            for (k, v) in [s.red(), s.green(), s.blue()].into_iter().enumerate() {
                d[k] = (v as u32 + (d[k] as u32 * keep + 127) / 255).min(255) as u8;
            }
        }
    });

    let Some(l) = logo else { return };
    let Some(mut d) = l.draw(lw.round().max(1.0) as u32, lh.round().max(1.0) as u32) else { return };
    let first = i.frame.lines.first();
    if f.logo_tint {
        let ink = to_space(first.and_then(|l| l.color).unwrap_or(auto), i.wide);
        d.rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[..3].copy_from_slice(&ink));
    } else {
        let alpha: Vec<u8> = d.rgba.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
        convert(&mut d.rgba, Source::Srgb, i.wide);
        d.rgba.as_chunks_mut::<4>().0.iter_mut().zip(alpha).for_each(|(p, a)| p[3] = a);
    }
    let x = match f.logo {
        LogoSpot::Left => left,
        LogoSpot::Right => right - lw,
        _ => match first.map(|l| l.align).unwrap_or(Align::Center) {
            Align::Left => left,
            Align::Center => (left + right - lw) / 2.0,
            Align::Right => right - lw,
        },
    };
    let y = if f.logo == LogoSpot::Above { top } else { top + (b.height - lh) / 2.0 };
    let (x, y) = (x.round().max(0.0) as usize, y.round().max(0.0) as usize);
    let (dw, dh) = (d.w as usize, d.h as usize);
    c.rows(y, y + dh, |j, row| {
        let line = &d.rgba[(j - y) * dw * 4..][..dw * 4];
        for (p, s) in row[(x * 4).min(width * 4)..].as_chunks_mut::<4>().0.iter_mut().zip(line.as_chunks::<4>().0) {
            blend(p, [s[0], s[1], s[2]], s[3] as f32 / 255.0);
        }
    });
}
