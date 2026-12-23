//! Erreurs du système, dites simplement et dans la langue de l'interface.

use crate::tr;
use std::io::{Error, ErrorKind};

pub fn io_text(e: &Error) -> String {
    match e.kind() {
        ErrorKind::NotFound => tr("Fichier ou dossier introuvable."),
        ErrorKind::PermissionDenied if cfg!(target_os = "macos") => tr("macOS refuse l'accès. Autorise ShelfCraft dans Réglages Système › Confidentialité et sécurité › Fichiers et dossiers."),
        ErrorKind::PermissionDenied => tr("Le système refuse l'accès à ce fichier."),
        ErrorKind::AlreadyExists => tr("Un fichier porte déjà ce nom."),
        ErrorKind::UnexpectedEof => tr("Fichier incomplet."),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => tr("Le disque est plein."),
        ErrorKind::ReadOnlyFilesystem => tr("Ce disque est en lecture seule."),
        ErrorKind::InvalidFilename => tr("Ce nom de fichier est refusé par le disque."),
        ErrorKind::InvalidData => tr("Le contenu de ce fichier est illisible."),
        ErrorKind::TimedOut => tr("Le disque ne répond pas."),
        // Rare : le texte du système vaut mieux que rien.
        _ => return e.to_string(),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_phrase_plutot_qu_un_code() {
        let e = std::fs::read("/nulle/part").unwrap_err();
        assert_eq!(io_text(&e), tr("Fichier ou dossier introuvable."));
        assert!(!io_text(&ErrorKind::StorageFull.into()).contains("os error"));
    }
}
