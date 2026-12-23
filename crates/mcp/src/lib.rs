//! Serveur MCP de ShelfCraft : les agents IA cherchent et notent des photos dans l'app ouverte.
//!
//! L'agent lance `ShelfCraft mcp` et lui parle en JSON-RPC sur l'entrée et la sortie standard
//! (`server`). Chaque appel d'outil part vers l'app par un canal local (`channel`) ; l'app est
//! ouverte au premier appel. `connect` inscrit ce serveur dans la configuration des agents.

pub mod channel;
pub mod connect;
mod desk;
mod files;
mod frames;
mod guide;
mod import;
mod organize;
mod server;
mod sort;
pub mod tools;

pub use server::{Server, guard};
pub use tools::{Content, Reply};

use std::process::ExitCode;
use shelfcraft_core::{Platform, Settings, i18n, tf, tr};
use shelfcraft_engine::{Engine, Options, Who};
use std::sync::Arc;

/// `ShelfCraft mcp [install|remove|status|--headless]`.
pub fn cli(args: &[String], sys: Arc<dyn Platform>) -> ExitCode {
    let settings = Settings::load();
    i18n::set_ui(settings.ui_lang());
    let res = match args.first().map(String::as_str) {
        None => Server::new(channel::Remote.into()).serve(std::io::stdin().lock(), std::io::stdout().lock()).map_err(|e| e.to_string()),
        Some("--headless") => Engine::open(sys, Options::from(&settings), || {}).map_err(|e| e.to_string()).and_then(|e| {
            Server::new(Box::new(move |who: &Who, name: &str, args: &serde_json::Value| tools::call(&e, who, name, args)))
                .serve(std::io::stdin().lock(), std::io::stdout().lock())
                .map_err(|e| e.to_string())
        }),
        Some("install") => connect::exe().and_then(|exe| report(|a| if a.detected() { Some(a.connect(&exe).map(|()| tr("connecté"))) } else { None })),
        Some("remove") => report(|a| a.command().map(|_| a.disconnect().map(|()| tr("retiré")))),
        Some("status") => report(|a| {
            Some(Ok(match (a.detected(), a.command()) {
                (_, Some(_)) => tr("connecté"),
                (true, None) => tr("détecté, pas connecté"),
                _ => tr("absent"),
            }))
        }),
        Some(x) => Err(tf!("« {x} » inconnu. Usage : ShelfCraft mcp [install|remove|status|--headless]", x = x)),
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ShelfCraft : {e}");
            ExitCode::FAILURE
        }
    }
}

fn report(f: impl Fn(&connect::Agent) -> Option<Result<&'static str, String>>) -> Result<(), String> {
    let mut failed = false;
    for a in connect::agents() {
        match f(&a) {
            None => {}
            Some(Ok(t)) => println!("{} : {t}", a.name),
            Some(Err(e)) => {
                failed = true;
                eprintln!("{} : {e}", a.name);
            }
        }
    }
    if failed { Err(tr("certains agents n'ont pas pu être configurés.").into()) } else { Ok(()) }
}
