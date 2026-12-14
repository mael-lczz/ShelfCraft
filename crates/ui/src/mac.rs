//! macOS : barre de menus native.

use crate::commands::{self, Cmd, Entry, MenuState, Top};
use shelfcraft_core::tr;
use egui::{Context, Key};
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, channel};

pub struct NativeMenu {
    menu: Option<Menu>,
    state: Option<MenuState>,
    ids: HashMap<String, Cmd>,
    rx: Receiver<String>,
}

fn accel(cmd: &Cmd) -> Option<Accelerator> {
    let s = commands::shortcut(cmd)?;
    let mut m = Modifiers::empty();
    if s.modifiers.command {
        m |= Modifiers::META;
    }
    if s.modifiers.shift {
        m |= Modifiers::SHIFT;
    }
    if s.modifiers.alt {
        m |= Modifiers::ALT;
    }
    // Sans ⌘, le menu prendrait la touche aux champs de saisie : l'app s'en charge.
    if !commands::works_while_typing(&s) {
        return None;
    }
    use Key::*;
    #[rustfmt::skip]
    let code = match s.logical_key {
        A => Code::KeyA, B => Code::KeyB, C => Code::KeyC, D => Code::KeyD, E => Code::KeyE, F => Code::KeyF, G => Code::KeyG,
        H => Code::KeyH, I => Code::KeyI, J => Code::KeyJ, K => Code::KeyK, L => Code::KeyL, M => Code::KeyM, N => Code::KeyN,
        O => Code::KeyO, P => Code::KeyP, Q => Code::KeyQ, R => Code::KeyR, S => Code::KeyS, T => Code::KeyT, U => Code::KeyU,
        V => Code::KeyV, W => Code::KeyW, X => Code::KeyX, Y => Code::KeyY, Z => Code::KeyZ, Num0 => Code::Digit0, Num1 => Code::Digit1,
        Num2 => Code::Digit2, Num3 => Code::Digit3, Num4 => Code::Digit4, Num5 => Code::Digit5, Num6 => Code::Digit6, Num7 => Code::Digit7,
        Num8 => Code::Digit8, Num9 => Code::Digit9, F1 => Code::F1, F2 => Code::F2, F3 => Code::F3, F4 => Code::F4, F5 => Code::F5,
        F6 => Code::F6, F7 => Code::F7, F8 => Code::F8, F9 => Code::F9, F10 => Code::F10, F11 => Code::F11, F12 => Code::F12,
        F13 => Code::F13, F14 => Code::F14, F15 => Code::F15, F16 => Code::F16, F17 => Code::F17, F18 => Code::F18, F19 => Code::F19,
        F20 => Code::F20, Comma => Code::Comma, Period => Code::Period, Slash => Code::Slash, Semicolon => Code::Semicolon,
        Quote => Code::Quote, Backslash => Code::Backslash, OpenBracket => Code::BracketLeft, CloseBracket => Code::BracketRight,
        Backtick => Code::Backquote, Plus | Equals => Code::Equal, Minus => Code::Minus, ArrowUp => Code::ArrowUp,
        ArrowDown => Code::ArrowDown, ArrowLeft => Code::ArrowLeft, ArrowRight => Code::ArrowRight, Home => Code::Home, End => Code::End,
        PageUp => Code::PageUp, PageDown => Code::PageDown, Delete => Code::Delete, Backspace => Code::Backspace, Insert => Code::Insert,
        _ => return None,
    };
    Some(Accelerator::new(m, code))
}

impl NativeMenu {
    pub fn new(ctx: &Context) -> Self {
        let (tx, rx) = channel();
        let c = ctx.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let _ = tx.send(e.id.0);
            c.request_repaint();
        })));
        NativeMenu { menu: None, state: None, ids: HashMap::new(), rx }
    }

    pub fn poll(&mut self) -> Vec<Cmd> {
        self.rx.try_iter().filter_map(|id| self.ids.get(&id).cloned()).collect()
    }

    /// Reconstruit la barre quand les récents, les modèles ou les coches changent.
    pub fn sync(&mut self, st: &MenuState) {
        if self.state.as_ref() == Some(st) {
            return;
        }
        self.ids.clear();
        let menu = Menu::new();
        let app = Submenu::new("ShelfCraft", true);
        let about = self.item(&commands::label(&Cmd::About), Cmd::About);
        let quit = self.item(&commands::label(&Cmd::Quit), Cmd::Quit);
        let settings = self.item(&commands::label(&Cmd::Settings), Cmd::Settings);
        let _ = app.append(&about);
        let _ = app.append(&PredefinedMenuItem::separator());
        let _ = app.append(&settings);
        for i in [
            PredefinedMenuItem::separator(),
            PredefinedMenuItem::services(Some(tr("Services"))),
            PredefinedMenuItem::separator(),
            PredefinedMenuItem::hide(Some(tr("Masquer ShelfCraft"))),
            PredefinedMenuItem::hide_others(Some(tr("Masquer les autres"))),
            PredefinedMenuItem::show_all(Some(tr("Tout afficher"))),
            PredefinedMenuItem::separator(),
        ] {
            let _ = app.append(&i);
        }
        let _ = app.append(&quit);
        let _ = menu.append(&app);
        let mut window = None;
        for (top, title, entries) in commands::menus(st) {
            let sub = Submenu::new(title, true);
            // Le menu Fenêtre du système reçoit aussi les panneaux et les espaces de travail.
            if top == Top::Window {
                let _ = sub.append(&PredefinedMenuItem::minimize(Some(tr("Placer dans le Dock"))));
                let _ = sub.append(&PredefinedMenuItem::fullscreen(Some(tr("Plein écran"))));
                let _ = sub.append(&PredefinedMenuItem::separator());
                window = Some(sub.clone());
            }
            self.fill(&sub, &entries);
            let _ = menu.append(&sub);
        }
        menu.init_for_nsapp();
        if let Some(w) = window {
            w.set_as_windows_menu_for_nsapp();
        }
        self.menu = Some(menu);
        self.state = Some(st.clone());
    }

    fn id(&mut self, cmd: Cmd) -> String {
        let id = format!("{cmd:?}");
        self.ids.insert(id.clone(), cmd);
        id
    }

    fn item(&mut self, label: &str, cmd: Cmd) -> MenuItem {
        let a = accel(&cmd);
        MenuItem::with_id(self.id(cmd), label, true, a)
    }

    fn fill(&mut self, sub: &Submenu, entries: &[Entry]) {
        for e in entries {
            let _ = match e {
                Entry::Sep => sub.append(&PredefinedMenuItem::separator()),
                Entry::Sub(label, list) => {
                    let s = Submenu::new(label, true);
                    self.fill(&s, list);
                    sub.append(&s)
                }
                Entry::Item { label, cmd, checked: None } => sub.append(&self.item(label, cmd.clone())),
                Entry::Item { label, cmd, checked: Some(on) } => {
                    let a = accel(cmd);
                    sub.append(&CheckMenuItem::with_id(self.id(cmd.clone()), label, true, *on, a))
                }
            };
        }
    }
}
