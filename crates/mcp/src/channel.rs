//! Canal entre `ShelfCraft mcp` et l'app : une connexion locale par appel, une ligne JSON dans
//! chaque sens. L'app écrit son port et un jeton secret dans un fichier lisible par l'utilisateur seul.

use crate::server::{Caller, MAX_LINE, guard, read_line};
use crate::tools::{self, Content, Reply};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use shelfcraft_engine::{Engine, Who};
use std::io::{BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use shelfcraft_core::{settings, tf, tr};

const CALL: Duration = Duration::from_secs(60);
const LAUNCH: Duration = Duration::from_secs(20);

#[derive(Serialize, Deserialize, Clone)]
struct Door {
    port: u16,
    token: String,
}

fn door_path() -> PathBuf {
    settings::data_dir().join("agents.json")
}

fn read_door() -> Option<Door> {
    serde_json::from_slice(&std::fs::read(door_path()).ok()?).ok()
}

/// Côté app : répond aux appels tant qu'elle est ouverte. Les outils passent par le moteur, sur
/// leur propre fil : l'interface n'attend jamais un agent.
pub struct Listener {
    token: String,
}

impl Listener {
    pub fn start(engine: Arc<Engine>) -> Result<Self, String> {
        let err = |e: std::io::Error| e.to_string();
        let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(err)?;
        let port = socket.local_addr().map_err(err)?.port();
        let mut raw = [0u8; 32];
        getrandom::fill(&mut raw).map_err(|e| e.to_string())?;
        let token = STANDARD.encode(raw);
        let door = serde_json::to_vec(&Door { port, token: token.clone() }).map_err(|e| e.to_string())?;
        write_private(&door_path(), &door).map_err(err)?;
        let secret = token.clone();
        // Le canal ne doit pas garder le catalogue ouvert quand l'app se ferme.
        let engine = Arc::downgrade(&engine);
        std::thread::spawn(move || {
            for stream in socket.incoming().flatten() {
                let (engine, secret) = (engine.clone(), secret.clone());
                std::thread::spawn(move || serve(stream, &secret, &engine));
            }
        });
        Ok(Listener { token })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if read_door().is_some_and(|d| d.token == self.token) {
            let _ = std::fs::remove_file(door_path());
        }
    }
}

/// Écrit un fichier que seul l'utilisateur peut lire.
fn write_private(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(&tmp)?.write_all(data)?;
    std::fs::rename(&tmp, path)
}

fn serve(mut stream: TcpStream, secret: &str, engine: &Weak<Engine>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let Ok(clone) = stream.try_clone() else { return };
    let mut r = BufReader::new(clone);
    let mut line = Vec::new();
    // Le jeton vient d'abord, seul : un inconnu ne fait rien lire de plus.
    let mut given = [0u8; 45];
    if std::io::Read::read_exact(&mut r, &mut given).is_err() || given[44] != b'\n' || &given[..44] != secret.as_bytes() {
        return;
    }
    if !matches!(read_line(&mut r, &mut line), Ok(true)) || line.len() > MAX_LINE {
        return;
    }
    let Ok(v) = serde_json::from_slice::<Value>(&line) else { return };
    let res = match engine.upgrade() {
        Some(e) => {
            let text = |k: &str| v[k].as_str().unwrap_or_default().chars().take(60).collect::<String>();
            guard(|| tools::call(&e, &Who { name: text("agent"), session: text("session") }, v["tool"].as_str().unwrap_or_default(), &v["args"]))
        }
        None => Err(tr("ShelfCraft se ferme.").into()),
    };
    let out = match res {
        Ok(reply) => json!({"ok": reply.into_iter().map(|c| match c {
            Content::Json(v) => json!({"json": v}),
            Content::Jpeg(b) => json!({"jpeg": STANDARD.encode(b)}),
        }).collect::<Vec<_>>()}),
        Err(e) => json!({"err": e}),
    };
    let _ = writeln!(stream, "{out}");
}

/// Côté agent : transmet les appels à l'app, qu'il ouvre au besoin.
pub struct Remote;

/// L'app est ouverte et répond.
pub fn app_is_open() -> bool {
    dial().is_some()
}

impl From<Remote> for Caller {
    fn from(_: Remote) -> Caller {
        Box::new(|who, tool, args| {
            let (stream, token) = match dial() {
                Some(s) => s,
                None => {
                    launch(&[])?;
                    wait_for_app()?
                }
            };
            call(stream, &token, who, tool, args)
        })
    }
}

fn dial() -> Option<(TcpStream, String)> {
    let d = read_door()?;
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, d.port));
    Some((TcpStream::connect_timeout(&addr, Duration::from_secs(2)).ok()?, d.token))
}

fn wait_for_app() -> Result<(TcpStream, String), String> {
    let t = Instant::now();
    while t.elapsed() < LAUNCH {
        if let Some(s) = dial() {
            return Ok(s);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(tr("ShelfCraft ne s'est pas ouvert. Demande à l'utilisateur de lancer l'app, puis réessaie.").into())
}

fn call(mut stream: TcpStream, token: &str, who: &Who, tool: &str, args: &Value) -> Result<Reply, String> {
    let lost = |_| tr("La connexion avec ShelfCraft a été coupée : vérifie l'état des photos avec get_photos avant de recommencer.").to_string();
    stream.set_read_timeout(Some(CALL + Duration::from_secs(5))).map_err(lost)?;
    write!(stream, "{token}\n{}\n", json!({"tool": tool, "args": args, "agent": who.name, "session": who.session})).map_err(lost)?;
    let mut line = Vec::new();
    read_line(&mut BufReader::new(stream), &mut line).map_err(lost)?;
    let v: Value = serde_json::from_slice(&line).map_err(|_| lost(std::io::ErrorKind::InvalidData.into()))?;
    if let Some(e) = v["err"].as_str() {
        return Err(e.into());
    }
    let list = v["ok"].as_array().cloned().unwrap_or_default();
    Ok(list
        .into_iter()
        .map(|c| match c["jpeg"].as_str().and_then(|s| STANDARD.decode(s).ok()) {
            Some(b) => Content::Jpeg(b),
            None => Content::Json(c["json"].clone()),
        })
        .collect())
}

/// Ouvre l'app, détachée de ce programme.
pub fn launch(args: &[&str]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bundle = exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"));
    let mut cmd = match bundle {
        Some(app) if cfg!(target_os = "macos") && std::env::var_os("SHELFCRAFT_HOME").is_none() => {
            let mut c = Command::new("/usr/bin/open");
            if !args.is_empty() {
                // Une nouvelle fenêtre, même si l'ancienne finit de se fermer.
                c.arg("-n");
            }
            c.arg(app);
            if !args.is_empty() {
                c.arg("--args").args(args);
            }
            c
        }
        _ => {
            let mut c = Command::new(&exe);
            c.args(args);
            c
        }
    };
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.spawn().map(|_| ()).map_err(|e| tf!("ShelfCraft n'a pas pu s'ouvrir : {e}", e = e))
}
