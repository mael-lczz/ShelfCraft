//! Sauvegarder, détecter un catalogue abîmé, revenir en arrière.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use shelfcraft_catalog::{Db, OpenError, Write, backup, path};
use shelfcraft_core::settings::HOME_VAR;
use shelfcraft_core::*;

fn collection(db: &mut Db, id: i64) {
    db.write(&[Write::Collection(Collection { id, parent: None, name: format!("C{id}"), content: Content::Album })]).unwrap();
}
fn open() -> Result<Db, OpenError> {
    Db::open(&path())
}
fn names() -> Vec<String> {
    open().unwrap().load().unwrap().collections.into_iter().map(|c| c.name).collect()
}

#[test]
fn aller_et_retour() {
    let dir = std::env::temp_dir().join(format!("shelfcraft-sauvegardes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // SAFETY: seul test de ce programme.
    unsafe { std::env::set_var(HOME_VAR, &dir) };
    let mut db = open().unwrap();
    collection(&mut db, 1);
    // La copie se fait pendant que le catalogue sert, journal compris.
    let first = backup::make(2).unwrap();
    assert_eq!((first.photos, backup::list().len()), (Some(0), 1));
    collection(&mut db, 2);
    assert!(backup::last().is_some_and(|t| date::now() - t < 60));
    // Seules les dernières restent ; deux dans la même seconde ne s'écrasent pas.
    let (second, third) = (backup::make(2).unwrap(), backup::make(2).unwrap());
    assert_ne!(second.path, third.path);
    assert_eq!(backup::list().len(), 2);
    assert!(!first.path.exists());
    collection(&mut db, 3);
    drop(db);

    // Rien n'est demandé, puis on revient à la deuxième. Le catalogue remplacé est gardé.
    assert!(backup::restore_if_asked().is_none());
    assert!(backup::ask_restore(&dir.join("ailleurs.sqlite")).is_err());
    backup::ask_restore(&second.path).unwrap();
    backup::restore_if_asked().unwrap().unwrap();
    assert_eq!(names(), ["C1", "C2"]);
    assert!(backup::restore_if_asked().is_none(), "une seule fois");
    let aside = backup::list().into_iter().find(|b| b.aside).unwrap();
    backup::ask_restore(&aside.path).unwrap();
    backup::restore_if_asked().unwrap().unwrap();
    assert_eq!(names(), ["C1", "C2", "C3"], "et l'on peut changer d'avis");

    // Un catalogue abîmé se voit, ne se sauvegarde pas, et une copie le remplace.
    let healthy = backup::list().len();
    let mut bytes = std::fs::read(path()).unwrap();
    bytes[4096..].iter_mut().for_each(|b| *b = 0x5a);
    std::fs::write(path(), &bytes).unwrap();
    assert!(backup::verify_current().is_err());
    assert!(backup::make(2).is_err());
    assert_eq!(backup::list().len(), healthy, "les bonnes copies restent");
    std::fs::write(path(), "ce n'est pas une base, seulement du texte. ".repeat(20)).unwrap();
    assert!(matches!(open(), Err(OpenError::Broken(_))));
    // Une demande qui sortirait du dossier des sauvegardes est refusée, sans rien toucher.
    std::fs::write(dir.join("a-restaurer"), "../catalogue.sqlite").unwrap();
    assert!(backup::restore_if_asked().unwrap().is_err());
    let good = backup::list().into_iter().find(|b| !b.aside).unwrap();
    backup::ask_restore(&good.path).unwrap();
    backup::restore_if_asked().unwrap().unwrap();
    assert_eq!(names(), ["C1", "C2"]);
    std::fs::remove_dir_all(&dir).unwrap();
}
