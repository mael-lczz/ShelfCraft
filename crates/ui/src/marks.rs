//! Noter les photos choisies, puis avancer.

use crate::app::App;
use egui::Context;
use shelfcraft_core::tr;
use shelfcraft_engine::Change;

/// Au-delà, les notes se posent à côté : l'écran ne s'arrête pas.
pub const MANY: usize = 2000;

impl App {
    pub fn mark(&mut self, ctx: &Context, c: Change) {
        // Une grosse sélection n'a pas besoin d'être mise dans l'ordre affiché.
        let ids = if self.selected.len() > MANY && !matches!(self.mode, crate::app::Mode::Compare | crate::app::Mode::Survey) { self.selected.iter().copied().collect() } else { self.targets() };
        if ids.is_empty() {
            return;
        }
        if ids.len() > MANY {
            self.stale = true;
            return self.beside(ctx, move |e| {
                e.mark(&ids, &c, false);
            });
        }
        self.engine.mark(&ids, &c, false);
        self.stale = true;
        ctx.request_repaint();
        // Verr. Maj, comme dans Lightroom. Une sélection de plusieurs photos reste en place.
        let judged = matches!(c, Change::Rating(_) | Change::Flag(_) | Change::Label(_));
        if judged && ids.len() == 1 && (self.settings.auto_advance || self.engine.platform().caps_lock()) {
            if matches!(self.mode, crate::app::Mode::Compare | crate::app::Mode::Survey) {
                return self.step(1, false);
            }
            let last = self.active_place() == Some(self.photos.len().saturating_sub(1));
            if last { self.toast(tr("Dernière photo.")) } else { self.step(1, false) }
        }
    }

    /// Mots-clés tapés dans le champ : ajoutés à toute la sélection.
    pub fn add_keywords(&mut self, ctx: &Context, text: &str) {
        let list = shelfcraft_core::keywords::parse_list(text);
        if !list.is_empty() {
            self.mark(ctx, Change::AddKeywords(list));
        }
    }
}
