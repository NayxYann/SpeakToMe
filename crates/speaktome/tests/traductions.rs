//! Chaque texte `@tr("…")` de l'interface doit avoir sa traduction anglaise.
//! Ce test échoue dès qu'on ajoute ou modifie un texte sans compléter
//! `lang/en/LC_MESSAGES/speaktome.po`.

use std::collections::HashSet;
use std::path::Path;

fn textes_slint(dir: &Path) -> HashSet<String> {
    let mut out = HashSet::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "slint") {
            let text = std::fs::read_to_string(&path).unwrap();
            let mut rest = text.as_str();
            while let Some(i) = rest.find("@tr(\"") {
                rest = &rest[i + 5..];
                let end = rest.find('"').expect("guillemet fermant");
                out.insert(rest[..end].to_string());
                rest = &rest[end..];
            }
        }
    }
    out
}

fn traductions(po: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut id = None;
    for line in po.lines() {
        if let Some(v) = line.strip_prefix("msgid \"") {
            id = Some(v.trim_end_matches('"').replace("\\\"", "\""));
        } else if let (Some(v), Some(k)) = (line.strip_prefix("msgstr \""), id.take()) {
            out.push((k, v.trim_end_matches('"').replace("\\\"", "\"")));
        }
    }
    out
}

#[test]
fn tous_les_textes_sont_traduits() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sources = textes_slint(&root.join("ui"));
    let po = std::fs::read_to_string(root.join("lang/en/LC_MESSAGES/speaktome.po")).unwrap();
    let traduits: HashSet<String> = traductions(&po)
        .into_iter()
        .filter(|(k, v)| !k.is_empty() && !v.is_empty())
        .map(|(k, _)| k)
        .collect();
    let mut manquants: Vec<_> = sources.difference(&traduits).collect();
    manquants.sort();
    assert!(
        manquants.is_empty(),
        "textes sans traduction anglaise : {manquants:#?}"
    );
}
