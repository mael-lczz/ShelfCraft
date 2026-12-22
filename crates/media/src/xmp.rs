//! XMP : lire nos champs, et les réécrire sans toucher un octet du reste.
//!
//! Le fichier n'est jamais reconstruit : on repère la place de chaque propriété dans le texte, puis
//! on ne remplace que les nôtres. Les réglages de développement de Lightroom (`crs:`) ou de LightCraft
//! (`lc:settings`) restent donc identiques. Un fichier qu'on ne comprend pas est refusé, pas écrasé.

use quick_xml::{Reader, events::Event};
use shelfcraft_core::{Flag, Label, Marks, keywords, tr};
use std::collections::HashMap;
use std::ops::Range;

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const TIFF: &str = "http://ns.adobe.com/tiff/1.0/";
const LR: &str = "http://ns.adobe.com/lightroom/1.0/";
const PHOTOSHOP: &str = "http://ns.adobe.com/photoshop/1.0/";
/// LightCraft.
const LC: &str = "http://ns.lightcraft.app/lc/1.0/";
/// Nos propres champs : `flag`, et `rating` (les étoiles d'une photo rejetée).
pub const SC: &str = "http://ns.shelfcraft.app/sc/1.0/";

const PREFIXES: [(&str, &str); 7] = [(XMP, "xmp"), (DC, "dc"), (TIFF, "tiff"), (LR, "lr"), (PHOTOSHOP, "photoshop"), (LC, "lc"), (SC, "shelfcraft")];

type Scope = HashMap<String, String>;

#[derive(Debug)]
struct Prop {
    uri: String,
    local: String,
    /// Dans le texte : l'attribut ou l'élément entier.
    whole: Range<usize>,
    /// Attribut : sa valeur, sans les guillemets.
    attr: Option<Range<usize>>,
    values: Vec<String>,
}

#[derive(Debug)]
struct Desc {
    name: String,
    /// Fin de la balise ouvrante, avant `>` ou `/>`.
    open_end: usize,
    empty: bool,
    /// Début de la balise fermante.
    close: usize,
    scope: Scope,
}

#[derive(Debug, Default)]
struct Doc {
    descs: Vec<Desc>,
    props: Vec<Prop>,
    /// Début de `</rdf:RDF>`, et son nom avec préfixe.
    rdf_close: Option<(usize, String)>,
}

fn unreadable() -> String {
    tr("XMP illisible : il n'est ni lu ni modifié.").into()
}

fn split(name: &str) -> (&str, &str) {
    name.split_once(':').unwrap_or(("", name))
}

fn decode(raw: &str) -> Option<String> {
    let t = raw.trim();
    match t.strip_prefix("<![CDATA[").and_then(|t| t.strip_suffix("]]>")) {
        Some(c) => Some(c.into()),
        None => quick_xml::escape::unescape(t).ok().map(|c| c.into_owned()),
    }
}

impl Doc {
    fn parse(text: &str) -> Option<Doc> {
        let mut r = Reader::from_str(text);
        let mut out = Doc::default();
        // Éléments ouverts : nom résolu, espaces de noms visibles, fin de la balise ouvrante.
        struct Open {
            uri: String,
            local: String,
            scope: Scope,
            body: usize,
        }
        let mut stack: Vec<Open> = Vec::new();
        let mut current: Option<Prop> = None;
        // Profondeur de la propriété en cours.
        let mut depth = 0;
        let mut listed = false;
        loop {
            let start = r.buffer_position() as usize;
            let ev = r.read_event().ok()?;
            let end = r.buffer_position() as usize;
            let (e, empty) = match ev {
                Event::Eof => break,
                Event::End(e) => {
                    let o = stack.pop()?;
                    if o.uri == RDF && o.local == "RDF" {
                        out.rdf_close = Some((start, e.name().0.to_string()));
                    } else if current.is_some() && stack.len() == depth {
                        let mut p = current.take()?;
                        p.whole.end = end;
                        if !listed {
                            p.values = vec![decode(&text[o.body..start]).unwrap_or_default()];
                        }
                        out.props.push(p);
                    } else if let Some(p) = &mut current {
                        if o.uri == RDF && o.local == "li" {
                            listed = true;
                            p.values.push(decode(&text[o.body..start]).unwrap_or_default());
                        }
                    } else if o.uri == RDF && o.local == "Description" && Self::in_rdf(stack.last().map(|o| (o.uri.as_str(), o.local.as_str()))) {
                        out.descs.last_mut()?.close = start;
                    }
                    continue;
                }
                Event::Start(e) => (e, false),
                Event::Empty(e) => (e, true),
                _ => continue,
            };
            let mut scope = stack.last().map(|o| o.scope.clone()).unwrap_or_default();
            let mut attrs = Vec::new();
            // Position de la balise dans le texte : juste après « < ».
            let base = start + 1;
            let raw = e.name().0.len();
            let body = &text[base..end];
            for a in e.attributes() {
                let a = a.ok()?;
                let key = a.key.0.to_string();
                let value: &str = &a.value;
                if key == "xmlns" {
                    scope.insert(String::new(), decode(value)?);
                } else if let Some(p) = key.strip_prefix("xmlns:") {
                    scope.insert(p.into(), decode(value)?);
                } else {
                    attrs.push((key, value.to_string()));
                }
            }
            let full = e.name().0.to_string();
            let (prefix, local) = split(&full);
            let uri = scope.get(prefix).cloned().unwrap_or_default();
            let parent = stack.last().map(|o| (o.uri.as_str(), o.local.as_str()));
            if uri == RDF && local == "Description" && Self::in_rdf(parent) {
                for (key, value) in attrs {
                    let (p, l) = split(&key);
                    let Some(u) = scope.get(p).filter(|u| *u != RDF && !p.is_empty()) else { continue };
                    let (whole, inner) = locate(body, raw, &key)?;
                    out.props.push(Prop { uri: u.clone(), local: l.into(), whole: base + whole.start..base + whole.end, attr: Some(base + inner.start..base + inner.end), values: vec![decode(&value)?] });
                }
                let open_end = end - if empty { 2 } else { 1 };
                out.descs.push(Desc { name: full.clone(), open_end, empty, close: end, scope: scope.clone() });
            } else if current.is_none() && parent == Some((RDF, "Description")) && Self::in_rdf(stack.len().checked_sub(2).map(|k| (stack[k].uri.as_str(), stack[k].local.as_str()))) {
                let p = Prop { uri: uri.clone(), local: local.into(), whole: start..end, attr: None, values: Vec::new() };
                if empty {
                    out.props.push(p);
                } else {
                    (current, depth, listed) = (Some(p), stack.len(), false);
                }
            }
            if !empty {
                stack.push(Open { uri, local: local.into(), scope, body: end });
            }
        }
        (stack.is_empty() && out.rdf_close.is_some()).then_some(out)
    }

    fn in_rdf(parent: Option<(&str, &str)>) -> bool {
        parent == Some((RDF, "RDF"))
    }

    fn get(&self, uri: &str, local: &str) -> Option<&Prop> {
        self.props.iter().find(|p| p.uri == uri && p.local == local)
    }
    fn text(&self, uri: &str, local: &str) -> Option<&str> {
        self.get(uri, local)?.values.first().map(|v| v.trim())
    }
    fn list(&self, uri: &str, local: &str) -> Vec<String> {
        self.get(uri, local).map(|p| p.values.iter().filter(|v| !v.trim().is_empty()).cloned().collect()).unwrap_or_default()
    }

    fn marks(&self) -> Marks {
        let stars = |t: Option<&str>| t.and_then(|t| t.parse::<f32>().ok());
        let rating = stars(self.text(XMP, "Rating"));
        let flag = |u| self.text(u, "flag").and_then(Flag::from_code);
        let mut m = Marks {
            rating: rating.unwrap_or(0.0).clamp(0.0, 5.0) as u8,
            // ShelfCraft écrit toujours les deux ; s'ils diffèrent, LightCraft est passé après.
            flag: flag(LC).or(flag(SC)).unwrap_or_default(),
            label: self.text(XMP, "Label").and_then(Label::from_xmp),
            orientation: self.text(TIFF, "Orientation").and_then(|t| t.parse::<u8>().ok()).filter(|o| (1..=8).contains(o)).map(Into::into),
            keywords: keywords::from_xmp(&self.list(DC, "subject"), &self.list(LR, "hierarchicalSubject")),
        };
        if rating.is_some_and(|r| r < 0.0) {
            m.flag = Flag::Reject;
            m.rating = stars(self.text(SC, "rating")).unwrap_or(0.0).clamp(0.0, 5.0) as u8;
        }
        m
    }
}

/// Place d'un attribut dans une balise : en entier, et sa valeur.
fn locate(body: &str, from: usize, key: &str) -> Option<(Range<usize>, Range<usize>)> {
    let b = body.as_bytes();
    let mut i = from;
    while i < b.len() {
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let name = i;
        while b.get(i).is_some_and(|c| !c.is_ascii_whitespace() && *c != b'=') {
            i += 1;
        }
        let name_end = i;
        while b.get(i).is_some_and(|c| *c != b'"' && *c != b'\'') {
            i += 1;
        }
        let quote = *b.get(i)?;
        let value = i + 1;
        let end = value + b.get(value..)?.iter().position(|c| *c == quote)?;
        if &body[name..name_end] == key {
            return Some((name..end + 1, value..end));
        }
        i = end + 1;
    }
    None
}

/// Nos champs dans un XMP existant.
pub fn parse(data: &[u8]) -> Result<Marks, String> {
    if data.iter().all(u8::is_ascii_whitespace) {
        return Ok(Marks::default());
    }
    Ok(Doc::parse(&text(data)?).ok_or_else(unreadable)?.marks())
}

fn text(data: &[u8]) -> Result<String, String> {
    // Certains blocs intégrés finissent par des zéros.
    let end = data.iter().rposition(|c| *c != 0).map_or(0, |k| k + 1);
    String::from_utf8(data[..end].to_vec()).map_err(|_| unreadable())
}

enum Value {
    Text(String),
    Bag(Vec<String>),
}

fn escape(s: &str) -> String {
    s.chars().filter(|c| *c >= ' ' || *c == '\t').fold(String::new(), |mut o, c| {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c => o.push(c),
        }
        o
    })
}

/// Modifications du texte, appliquées ensemble.
struct Editor<'a> {
    text: &'a str,
    doc: Doc,
    edits: Vec<(Range<usize>, String)>,
    /// Éléments et espaces de noms à ajouter à la première description.
    added: String,
    spaces: Vec<(String, String)>,
}

impl Editor<'_> {
    fn set(&mut self, uri: &str, local: &str, v: Option<Value>) {
        let found: Vec<(Range<usize>, Option<Range<usize>>)> = self.doc.props.iter().filter(|p| p.uri == uri && p.local == local).map(|p| (p.whole.clone(), p.attr.clone())).collect();
        let Some(v) = v else {
            found.into_iter().for_each(|(w, _)| self.remove(w));
            return;
        };
        let mut found = found.into_iter();
        match (found.next(), &v) {
            (Some((_, Some(inner))), Value::Text(t)) => self.edits.push((inner, escape(t))),
            (Some((whole, None)), _) => {
                let e = self.element(uri, local, &v);
                self.edits.push((whole, e));
            }
            (old, _) => {
                // Une liste ne tient pas dans un attribut.
                if let Some((w, _)) = old {
                    self.remove(w);
                }
                let e = self.element(uri, local, &v);
                self.added.push_str("\n   ");
                self.added.push_str(&e);
            }
        }
        // Un doublon contredirait la nouvelle valeur.
        found.for_each(|(w, _)| self.remove(w));
    }

    /// Retire aussi les espaces qui précèdent.
    fn remove(&mut self, mut w: Range<usize>) {
        w.start = self.text[..w.start].trim_end().len();
        self.edits.push((w, String::new()));
    }

    fn prefix(&mut self, uri: &str) -> String {
        if let Some((p, _)) = self.spaces.iter().find(|s| s.1 == uri) {
            return p.clone();
        }
        let scope = self.doc.descs.first().map(|d| &d.scope);
        let known = scope.and_then(|s| s.iter().find(|(p, u)| *u == uri && !p.is_empty()).map(|(p, _)| p.clone()));
        if let Some(p) = known {
            return p;
        }
        let base = PREFIXES.iter().find(|p| p.0 == uri).map_or("ns", |p| p.1);
        let taken = |p: &str| scope.is_some_and(|s| s.contains_key(p)) || self.spaces.iter().any(|s| s.0 == p);
        let p = std::iter::once(base.to_string()).chain((1..).map(|n| format!("{base}{n}"))).find(|p| !taken(p)).unwrap_or_default();
        self.spaces.push((p.clone(), uri.into()));
        p
    }

    fn element(&mut self, uri: &str, local: &str, v: &Value) -> String {
        let p = self.prefix(uri);
        match v {
            Value::Text(t) => format!("<{p}:{local}>{}</{p}:{local}>", escape(t)),
            Value::Bag(list) => {
                let r = self.doc.descs.first().map_or("rdf", |d| split(&d.name).0).to_string();
                let items: String = list.iter().map(|k| format!("\n     <{r}:li>{}</{r}:li>", escape(k))).collect();
                format!("<{p}:{local}>\n    <{r}:Bag>{items}\n    </{r}:Bag>\n   </{p}:{local}>")
            }
        }
    }

    fn finish(mut self) -> Result<String, String> {
        let d = self.doc.descs.first().ok_or_else(unreadable)?;
        let spaces: String = self.spaces.iter().map(|(p, u)| format!("\n    xmlns:{p}=\"{u}\"")).collect();
        if d.empty && !self.added.is_empty() {
            // `<rdf:Description …/>` s'ouvre pour recevoir les éléments.
            self.edits.push((d.open_end..d.open_end + 2, format!("{spaces}>{}\n  </{}>", self.added, d.name)));
        } else {
            if !spaces.is_empty() {
                self.edits.push((d.open_end..d.open_end, spaces));
            }
            if !self.added.is_empty() {
                let at = self.text[..d.close].trim_end().len();
                self.edits.push((at..at, std::mem::take(&mut self.added)));
            }
        }
        // À position égale, le retrait (qui commence avant ou là) passe d'abord.
        self.edits.sort_by_key(|e| (e.0.start, e.0.end));
        let (mut out, mut at) = (String::with_capacity(self.text.len() + 512), 0);
        for (r, s) in &self.edits {
            if r.start < at {
                // Deux retraits voisins se partagent les mêmes espaces.
                if r.end > at {
                    at = r.end;
                }
                out.push_str(s);
                continue;
            }
            out.push_str(&self.text[at..r.start]);
            out.push_str(s);
            at = r.end;
        }
        out.push_str(&self.text[at..]);
        Ok(out)
    }
}

const EMPTY: &str = "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>
<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"ShelfCraft\">
 <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">
  <rdf:Description rdf:about=\"\">
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
<?xpacket end=\"w\"?>
";

/// XMP avec ces marques. `old` : le fichier présent, dont tout le reste est conservé ; `ext` :
/// l'extension de la photo, notée dans un nouveau fichier comme le fait Lightroom.
pub fn update(old: Option<&[u8]>, m: &Marks, french: bool, ext: &str) -> Result<Vec<u8>, String> {
    let old = old.map(text).transpose()?.filter(|t| !t.trim().is_empty());
    let fresh = old.is_none();
    let text = old.unwrap_or_else(|| EMPTY.into());
    let doc = Doc::parse(&text).ok_or_else(unreadable)?;
    let was = doc.marks();
    let has = |u, l| doc.get(u, l).is_some();
    let number = doc.text(XMP, "Rating").and_then(|t| t.parse::<f32>().ok());
    let lc = doc.text(LC, "flag").map(String::from);
    let sc = doc.text(SC, "flag").map(String::from);
    let (has_rating, has_stars) = (has(XMP, "Rating"), doc.text(SC, "rating").map(String::from));
    let mut e = Editor { text: &text, doc, edits: Vec::new(), added: String::new(), spaces: Vec::new() };
    if fresh && !ext.is_empty() {
        e.set(PHOTOSHOP, "SidecarForExtension", Some(Value::Text(ext.to_uppercase())));
    }
    let reject = m.flag == Flag::Reject;
    let wanted = if reject { -1.0 } else { m.rating as f32 };
    if number.unwrap_or(0.0) != wanted || fresh && !has_rating {
        e.set(XMP, "Rating", Some(Value::Text(format!("{wanted}"))));
    }
    // Une photo rejetée garde ses étoiles de côté.
    let stars = (reject && m.rating > 0).then(|| m.rating.to_string());
    if stars != has_stars {
        e.set(SC, "rating", stars.map(Value::Text));
    }
    let flag = (m.flag != Flag::None).then(|| m.flag.code().to_string());
    if flag != sc {
        e.set(SC, "flag", flag.clone().map(Value::Text));
    }
    if lc.as_deref().unwrap_or("none") != m.flag.code() {
        e.set(LC, "flag", Some(Value::Text(m.flag.code().into())));
    }
    // Une couleur au nom inconnu reste telle quelle tant qu'aucune autre n'est choisie.
    if was.label != m.label {
        e.set(XMP, "Label", m.label.map(|l| Value::Text(l.xmp(french).into())));
    }
    if was.orientation != m.orientation {
        e.set(TIFF, "Orientation", m.orientation.map(|o| Value::Text(o.get().to_string())));
    }
    if was.keywords != m.keywords {
        let bag = |v: Vec<String>| (!v.is_empty()).then_some(Value::Bag(v));
        e.set(DC, "subject", bag(keywords::flat(&m.keywords)));
        e.set(LR, "hierarchicalSubject", bag(m.keywords.clone()));
    }
    let before = others(&e.doc);
    let out = e.finish()?;
    // Dernière vérification avant d'écrire : nos marques y sont, le reste n'a pas bougé.
    let check = Doc::parse(&out).ok_or_else(unreadable)?;
    if check.marks() != *m || !fresh && others(&check) != before {
        return Err(tr("Ce XMP a une forme inhabituelle : il n'a pas été modifié.").into());
    }
    Ok(out.into_bytes())
}

/// Accorde l'orientation d'un XMP qui en a une. `None` : rien à changer.
pub fn orient(old: &[u8], o: shelfcraft_core::Orientation) -> Result<Option<Vec<u8>>, String> {
    let was = parse(old)?;
    if was.orientation.is_none_or(|w| w == o) {
        return Ok(None);
    }
    update(Some(old), &Marks { orientation: Some(o), ..was }, false, "").map(Some)
}

fn others(d: &Doc) -> Vec<(String, String, Vec<String>)> {
    const OURS: [(&str, &str); 8] = [(XMP, "Rating"), (XMP, "Label"), (TIFF, "Orientation"), (DC, "subject"), (LR, "hierarchicalSubject"), (SC, "flag"), (SC, "rating"), (LC, "flag")];
    d.props.iter().filter(|p| !OURS.contains(&(p.uri.as_str(), p.local.as_str()))).map(|p| (p.uri.clone(), p.local.clone(), p.values.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIGHTROOM: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Adobe XMP Core 7.0">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:tiff="http://ns.adobe.com/tiff/1.0/"
    xmlns:dc="http://purl.org/dc/elements/1.1/"
    xmlns:lr="http://ns.adobe.com/lightroom/1.0/"
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
   xmp:Rating="2"
   xmp:Label="Rouge"
   tiff:Orientation="1"
   crs:Exposure2012="+0.35"
   crs:HasSettings="True">
   <dc:subject>
    <rdf:Bag>
     <rdf:li>Lieu</rdf:li>
     <rdf:li>Paris &amp; alentours</rdf:li>
    </rdf:Bag>
   </dc:subject>
   <lr:hierarchicalSubject>
    <rdf:Bag>
     <rdf:li>Lieu|Paris &amp; alentours</rdf:li>
    </rdf:Bag>
   </lr:hierarchicalSubject>
   <crs:ToneCurvePV2012>
    <rdf:Seq>
     <rdf:li>0, 0</rdf:li>
     <rdf:li>255, 255</rdf:li>
    </rdf:Seq>
   </crs:ToneCurvePV2012>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"#;

    fn sample() -> Marks {
        Marks { rating: 4, flag: Flag::Pick, label: Some(Label::Green), orientation: Some(6.into()), keywords: vec!["L'<été> & \"moi\"".into(), "Lieu|Paris".into()] }
    }

    #[test]
    fn nouveau_fichier() {
        let m = Marks { keywords: keywords::tidy(sample().keywords), ..sample() };
        let x = update(None, &m, false, "rw2").unwrap();
        assert_eq!(parse(&x).unwrap(), m);
        let t = String::from_utf8(x.clone()).unwrap();
        for s in ["<xmp:Rating>4</xmp:Rating>", "<xmp:Label>Green</xmp:Label>", "<tiff:Orientation>6<", "<lc:flag>pick</lc:flag>", "<shelfcraft:flag>pick<", "SidecarForExtension>RW2<"] {
            assert!(t.contains(s), "{s} absent de\n{t}");
        }
        // Sans changement, le fichier est rendu à l'octet près.
        assert_eq!(update(Some(&x), &m, false, "rw2").unwrap(), x);
        // Tout effacer.
        let none = Marks::default();
        assert_eq!(parse(&update(Some(&x), &none, false, "").unwrap()).unwrap(), none);
    }

    #[test]
    fn lightroom_garde_ses_reglages() {
        let was = parse(LIGHTROOM.as_bytes()).unwrap();
        assert_eq!(was, Marks { rating: 2, label: Some(Label::Red), orientation: Some(1.into()), keywords: vec!["Lieu|Paris & alentours".into()], ..Default::default() });
        assert_eq!(update(Some(LIGHTROOM.as_bytes()), &was, false, "").unwrap(), LIGHTROOM.as_bytes());
        let m = Marks { rating: 5, ..was.clone() };
        // Un seul caractère change.
        assert_eq!(String::from_utf8(update(Some(LIGHTROOM.as_bytes()), &m, false, "").unwrap()).unwrap(), LIGHTROOM.replace("Rating=\"2\"", "Rating=\"5\""));
        for m in [sample(), Marks::default(), Marks { flag: Flag::Reject, rating: 3, ..was.clone() }, Marks { label: None, ..was }] {
            let m = Marks { keywords: keywords::tidy(m.keywords), ..m };
            let x = update(Some(LIGHTROOM.as_bytes()), &m, true, "").unwrap();
            assert_eq!(parse(&x).unwrap(), m);
            let t = String::from_utf8(x).unwrap();
            let (a, b) = (t.find("<crs:ToneCurvePV2012>").unwrap(), t.find("</crs:ToneCurvePV2012>").unwrap());
            assert!(LIGHTROOM.contains(&t[a..b]) && t.contains("crs:Exposure2012=\"+0.35\""));
        }
    }

    #[test]
    fn rejet() {
        let m = Marks { rating: 3, flag: Flag::Reject, ..Default::default() };
        let x = update(None, &m, false, "").unwrap();
        let t = String::from_utf8(x.clone()).unwrap();
        assert!(t.contains("<xmp:Rating>-1</xmp:Rating>") && t.contains("<lc:flag>reject</lc:flag>"));
        assert_eq!(parse(&x).unwrap(), m);
        // LightCraft retient ensuite la photo : son champ, plus récent, l'emporte.
        let l = t.replace("<lc:flag>reject", "<lc:flag>pick").replace(">-1<", ">2<");
        assert_eq!(parse(l.as_bytes()).unwrap(), Marks { rating: 2, flag: Flag::Pick, ..Default::default() });
    }

    #[test]
    fn formes_inhabituelles() {
        // Description vide, préfixes différents, préfixe déjà pris.
        let odd = r#"<r:RDF xmlns:r="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><r:Description r:about='' xmlns:a="http://ns.adobe.com/xap/1.0/" xmlns:dc="urn:autre" a:Rating='1' dc:x="a > b"/></r:RDF>"#;
        assert_eq!(parse(odd.as_bytes()).unwrap().rating, 1);
        let m = Marks { keywords: keywords::tidy(sample().keywords), ..sample() };
        let x = String::from_utf8(update(Some(odd.as_bytes()), &m, false, "").unwrap()).unwrap();
        assert_eq!(parse(x.as_bytes()).unwrap(), m, "{x}");
        assert!(x.contains("dc:x=\"a > b\"") && x.contains("a:Rating='4'"), "{x}");
        // Une couleur personnalisée n'est pas perdue.
        let custom = LIGHTROOM.replace("\"Rouge\"", "\"À retoucher\"");
        let m = Marks { rating: 5, ..parse(custom.as_bytes()).unwrap() };
        assert!(String::from_utf8(update(Some(custom.as_bytes()), &m, false, "").unwrap()).unwrap().contains("À retoucher"));
        // Illisible : refusé, jamais remplacé.
        for bad in ["pas du xml", "<a><b></a>", "<x:xmpmeta xmlns:x='adobe:ns:meta/'/>", &LIGHTROOM[..600]] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad}");
            assert!(update(Some(bad.as_bytes()), &m, false, "").is_err());
        }
        assert!(update(Some(b"\xff\xfe<\0"), &m, false, "").is_err());
        assert_eq!(parse(b"").unwrap(), Marks::default());
    }
}
