//! Mots-clés : un chemin « Lieu|Paris » par mot-clé, comme `lr:hierarchicalSubject`.

pub const SEP: char = '|';

/// Niveaux sans espaces superflus ni niveau vide.
pub fn clean(k: &str) -> String {
    k.split(SEP).map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("|")
}

/// Saisie de l'utilisateur : « Lieu|Paris, portrait ».
pub fn parse_list(s: &str) -> Vec<String> {
    tidy(s.split([',', ';', '\n']).map(String::from))
}

/// Nettoie, trie et retire les doublons (sans tenir compte de la casse : le premier écrit reste).
pub fn tidy(list: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut v: Vec<String> = list.into_iter().map(|k| clean(&k)).filter(|k| !k.is_empty()).collect();
    v.sort_by_cached_key(|k| fold(k));
    v.dedup_by(|a, b| fold(a) == fold(b));
    v
}

/// Mots-clés lus dans un XMP : les chemins, puis les mots à plat absents des chemins.
pub fn from_xmp(flat: &[String], paths: &[String]) -> Vec<String> {
    let levels: std::collections::HashSet<String> = paths.iter().flat_map(|p| p.split(SEP).map(|l| fold(l.trim()))).collect();
    tidy(paths.iter().cloned().chain(flat.iter().filter(|f| !levels.contains(&fold(f.trim()))).map(|f| f.replace(SEP, " "))))
}

/// Mots à plat à écrire dans `dc:subject` : chaque niveau une fois.
pub fn flat(list: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    list.iter().flat_map(|p| p.split(SEP)).filter(|l| seen.insert(fold(l))).map(String::from).collect()
}

/// Donne chaque niveau des mots-clés d'une photo, une fois : « Lieu », « Lieu|Paris ».
pub fn levels<'a>(list: &'a [String], mut f: impl FnMut(&'a str)) {
    for (n, k) in list.iter().enumerate() {
        for e in k.match_indices(SEP).map(|(i, _)| i).chain([k.len()]) {
            let level = &k[..e];
            // Un niveau partagé avec un mot-clé précédent est déjà donné.
            if !list[..n].iter().any(|o| o.strip_prefix(level).is_some_and(|r| r.is_empty() || r.starts_with(SEP))) {
                f(level);
            }
        }
    }
}

/// `k` est `parent` ou se trouve dessous ; un niveau seul suffit (« Paris » trouve « Lieu|Paris »).
pub fn under(k: &str, parent: &str) -> bool {
    let (k, p) = (format!("|{}|", fold(k)), format!("|{}|", fold(parent)));
    k.contains(&p)
}

/// Minuscules, sans accents courants : pour comparer et chercher.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        // Accents décomposés (noms de fichiers de macOS).
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn chemins_et_mots_a_plat() {
        assert_eq!(parse_list(" Lieu | Paris , portrait,, Portrait "), v(&["Lieu|Paris", "portrait"]));
        assert_eq!(from_xmp(&v(&["Lieu", "Paris", "nuit"]), &v(&["Lieu|Paris"])), v(&["Lieu|Paris", "nuit"]));
        assert_eq!(flat(&v(&["Lieu|Paris", "Lieu|Rome", "nuit"])), v(&["Lieu", "Paris", "Rome", "nuit"]));
        // Écrits puis relus, les mots-clés ne changent pas.
        let k = v(&["Lieu|Besançon|Citadelle", "nuit"]);
        assert_eq!(from_xmp(&flat(&k), &k), k);
    }

    #[test]
    fn hierarchie() {
        assert!(under("Lieu|Paris", "lieu") && under("Lieu|Paris", "paris") && under("Lieu|Paris", "Lieu|Paris"));
        assert!(!under("Lieu|Parisien", "Paris"));
        assert!(under("Lieu|Besançon", "besancon"));
    }
}
