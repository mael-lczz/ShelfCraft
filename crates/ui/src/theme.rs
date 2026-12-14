//! Thème : les valeurs de « VectorCraft Modern Medium » de la suite, avec l'accent ShelfCraft, et leur
//! pendant clair. Le thème courant appartient au fil de l'interface.

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, Vec2};
use std::cell::Cell;
use std::sync::Arc;
use shelfcraft_core::settings as store;

const fn c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

#[allow(missing_docs)]
#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub control_edge: Color32,
    pub divider: Color32,
    pub outline: Color32,
    pub hover: Color32,
    pub background: Color32,
    pub canvas: Color32,
    pub control: Color32,
    pub panel: Color32,
    pub sunken: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub disabled: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub selected: Color32,
    pub warn: Color32,
    pub bad: Color32,
}

impl Palette {
    fn wide(self) -> Palette {
        Palette { control_edge: to_p3(self.control_edge), divider: to_p3(self.divider), outline: to_p3(self.outline), hover: to_p3(self.hover), background: to_p3(self.background), canvas: to_p3(self.canvas), control: to_p3(self.control), panel: to_p3(self.panel), sunken: to_p3(self.sunken), text: to_p3(self.text), muted: to_p3(self.muted), faint: to_p3(self.faint), disabled: to_p3(self.disabled), accent: to_p3(self.accent), on_accent: to_p3(self.on_accent), selected: to_p3(self.selected), warn: to_p3(self.warn), bad: to_p3(self.bad) }
    }
}

#[rustfmt::skip]
const DARK: Palette = Palette { control_edge: c(0x3a, 0x41, 0x4e), divider: c(0x32, 0x39, 0x46), outline: c(0x5a, 0x64, 0x76), hover: c(0x35, 0x3c, 0x49), background: c(0x1b, 0x1f, 0x27), canvas: c(0x1e, 0x22, 0x2a), control: c(0x39, 0x40, 0x4d), panel: c(0x27, 0x2c, 0x36), sunken: c(0x1a, 0x1e, 0x26), text: c(0xe4, 0xe9, 0xf1), muted: c(0xc7, 0xcc, 0xd4), faint: c(0xa1, 0xa8, 0xb4), disabled: c(0x62, 0x6b, 0x7a), accent: c(0x2a, 0xc4, 0xb6), on_accent: c(0x14, 0x14, 0x14), selected: c(0x27, 0x4c, 0x52), warn: c(0xf0, 0xa3, 0x30), bad: c(0xe3, 0x48, 0x50) };
#[rustfmt::skip]
const LIGHT: Palette = Palette { control_edge: c(0xbc, 0xc3, 0xce), divider: c(0xd3, 0xd8, 0xdf), outline: c(0x92, 0x9c, 0xab), hover: c(0xe2, 0xe6, 0xec), background: c(0xe1, 0xe5, 0xea), canvas: c(0xd3, 0xd8, 0xde), control: c(0xe6, 0xe9, 0xee), panel: c(0xf5, 0xf6, 0xf8), sunken: c(0xff, 0xff, 0xff), text: c(0x1b, 0x20, 0x29), muted: c(0x3b, 0x43, 0x50), faint: c(0x58, 0x61, 0x6f), disabled: c(0xa3, 0xab, 0xb7), accent: c(0x0b, 0x7d, 0x75), on_accent: c(0xff, 0xff, 0xff), selected: c(0xc6, 0xe9, 0xe5), warn: c(0xb3, 0x6b, 0x00), bad: c(0xc6, 0x2f, 0x39) };

thread_local! {
    static IS_LIGHT: Cell<bool> = const { Cell::new(false) };
    /// Palettes sombre et claire, dans l'espace de l'écran.
    static PALETTES: Cell<(Palette, Palette)> = const { Cell::new((DARK, LIGHT)) };
}

/// Luminance relative (WCAG).
#[cfg(test)]
fn luminance(c: Color32) -> f32 {
    let l = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * l(c.r()) + 0.7152 * l(c.g()) + 0.0722 * l(c.b())
}

#[cfg(test)]
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn is_light() -> bool {
    IS_LIGHT.get()
}

fn palette() -> Palette {
    let (dark, light) = PALETTES.get();
    if is_light() { light } else { dark }
}

/// La fenêtre est en Display P3 : les couleurs de l'interface, pensées en sRGB, y sont converties.
pub fn use_wide(ctx: &egui::Context, wide: bool) {
    PALETTES.set(if wide { (DARK.wide(), LIGHT.wide()) } else { (DARK, LIGHT) });
    restyle(ctx);
}

/// sRGB vers Display P3.
pub fn to_p3(c: Color32) -> Color32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let gam = |v: f32| ((if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }).clamp(0.0, 1.0) * 255.0).round() as u8;
    let (r, g, b) = (lin(c.r()), lin(c.g()), lin(c.b()));
    Color32::from_rgb(gam(0.822462 * r + 0.177538 * g), gam(0.033194 * r + 0.966806 * g), gam(0.017083 * r + 0.072397 * g + 0.910520 * b))
}

fn restyle(ctx: &egui::Context) {
    let (dark, light) = PALETTES.get();
    for (theme, p, visuals) in [(egui::Theme::Dark, dark, egui::Visuals::dark()), (egui::Theme::Light, light, egui::Visuals::light())] {
        ctx.style_mut_of(theme, |s| style(s, &p, visuals));
    }
}

macro_rules! colors {
    ($($(#[$m:meta])* $n:ident),+ $(,)?) => {
        $($(#[$m])* pub fn $n() -> Color32 { palette().$n })+
    };
}
colors!(
    control_edge,
    divider,
    outline,
    hover,
    background,
    canvas,
    control,
    panel,
    text,
    muted,
    faint,
    disabled,
    accent,
    /// Texte posé sur l'accent.
    on_accent,
    selected,
    warn,
    bad,
);

/// Rejet, sur la pastille sombre posée sur les photos, quel que soit le thème.
pub const REJECT: Color32 = Color32::from_rgb(0xff, 0x6b, 0x70);

pub const SEMIBOLD: &str = "semibold";

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn install(ctx: &egui::Context) {
    use crate::fonts as f;
    let mut fonts = FontDefinitions::default();
    for (name, data) in [("inter", f::INTER_REGULAR), ("inter-sb", f::INTER_SEMIBOLD), ("inter-md", f::INTER_MEDIUM)] {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(data)));
    }
    let base: Vec<String> = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let with = |first: &str| std::iter::once(first.to_string()).chain(base.iter().cloned()).collect::<Vec<_>>();
    fonts.families.insert(FontFamily::Proportional, with("inter"));
    fonts.families.insert(FontFamily::Name(SEMIBOLD.into()), with("inter-sb"));
    ctx.set_fonts(fonts);
    restyle(ctx);
}

/// Thème voulu ; « système » suit le réglage de l'ordinateur.
pub fn choose(ctx: &egui::Context, t: store::Theme) {
    let (pref, window) = match t {
        store::Theme::Dark => (egui::ThemePreference::Dark, egui::SystemTheme::Dark),
        store::Theme::Light => (egui::ThemePreference::Light, egui::SystemTheme::Light),
        store::Theme::System => (egui::ThemePreference::System, egui::SystemTheme::SystemDefault),
    };
    ctx.set_theme(pref);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(window));
    sync(ctx);
}

/// À chaque image : le thème du système a pu changer.
pub fn sync(ctx: &egui::Context) {
    IS_LIGHT.set(ctx.theme() == egui::Theme::Light);
}

fn style(s: &mut egui::Style, p: &Palette, visuals: egui::Visuals) {
    s.text_styles = [
        (TextStyle::Small, FontId::proportional(11.0)),
        (TextStyle::Body, FontId::proportional(13.0)),
        (TextStyle::Button, FontId::proportional(13.0)),
        (TextStyle::Heading, semibold(16.0)),
        (TextStyle::Monospace, FontId::monospace(12.0)),
    ]
    .into();
    s.spacing.item_spacing = Vec2::new(6.0, 6.0);
    s.spacing.button_padding = Vec2::new(8.0, 3.0);
    s.spacing.interact_size = Vec2::new(28.0, 24.0);
    s.spacing.menu_margin = Margin::same(5);
    s.spacing.scroll = egui::style::ScrollStyle::solid();
    s.spacing.scroll.bar_width = 7.0;
    s.interaction.selectable_labels = false;
    s.interaction.tooltip_delay = 0.45;
    let v = &mut s.visuals;
    *v = visuals;
    v.override_text_color = None;
    v.panel_fill = p.panel;
    v.window_fill = p.panel;
    v.window_stroke = Stroke::new(1.0, p.control_edge);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(6);
    v.window_shadow = Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(if v.dark_mode { 110 } else { 50 }) };
    v.popup_shadow = v.window_shadow;
    v.extreme_bg_color = p.sunken;
    v.text_edit_bg_color = Some(p.sunken);
    v.faint_bg_color = p.hover;
    v.selection.bg_fill = p.accent.gamma_multiply(0.43);
    v.selection.stroke = Stroke::new(1.0, p.text);
    v.hyperlink_color = p.accent;
    v.weak_text_color = Some(p.faint);
    let w = &mut v.widgets;
    let r = CornerRadius::same(5);
    for (st, bg, edge, fg) in [
        (&mut w.noninteractive, p.panel, p.divider, p.text),
        (&mut w.inactive, p.control, p.control, p.text),
        (&mut w.hovered, p.hover, p.outline, p.text),
        (&mut w.active, p.selected, p.accent, p.text),
        (&mut w.open, p.hover, p.outline, p.text),
    ] {
        st.bg_fill = bg;
        st.weak_bg_fill = bg;
        st.bg_stroke = Stroke::new(1.0, edge);
        st.fg_stroke = Stroke::new(1.0, fg);
        st.corner_radius = r;
        st.expansion = 0.0;
    }
}

/// Couleur d'une étiquette.
pub fn label(l: shelfcraft_core::Label) -> Color32 {
    use shelfcraft_core::Label::*;
    let c = match l {
        Red => c(0xe0, 0x3e, 0x3e),
        Yellow => c(0xe8, 0xb4, 0x1c),
        Green => c(0x3f, 0xa3, 0x4d),
        Blue => c(0x3b, 0x82, 0xf0),
        Purple => c(0x95, 0x5c, 0xe0),
    };
    if PALETTES.get().0 == DARK { c } else { to_p3(c) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn couleurs_lisibles() {
        for p in [DARK, LIGHT, DARK.wide(), LIGHT.wide()] {
            assert!(contrast(p.accent, p.panel) >= 3.0 && contrast(p.accent, p.background) >= 3.0);
            assert!(contrast(p.on_accent, p.accent) >= 4.5, "{}", contrast(p.on_accent, p.accent));
            assert!(contrast(p.text, p.selected) >= 4.5 && contrast(p.faint, p.panel) >= 4.5);
        }
    }

    #[test]
    fn p3_garde_les_gris() {
        assert_eq!(to_p3(c(90, 90, 90)), c(90, 90, 90));
        assert_eq!(to_p3(c(255, 0, 0)), c(234, 51, 35));
    }
}
