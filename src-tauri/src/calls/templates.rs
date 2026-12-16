//! Spoken text templates per language with variants (`resources/calls/<lang>.json`).
//!
//! An entry is either a list of variants or an object keyed by style/phrasing
//! (`default`, `calm`, `motivating`, `british`, `formal`, `short`, `normal`, `double`).
//! Sub-variants use `call_id:sub`. Placeholders: `{name}`.

use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

use parking_lot::{Mutex, RwLock};
use serde_json::Value;

use crate::storage::settings::Language;

type Table = HashMap<String, Value>;

fn table(lang: Language) -> &'static Table {
    static DE: OnceLock<Table> = OnceLock::new();
    static EN: OnceLock<Table> = OnceLock::new();
    let (cell, src) = match lang {
        Language::De => (&DE, include_str!("../../resources/calls/de.json")),
        Language::En => (&EN, include_str!("../../resources/calls/en.json")),
    };
    cell.get_or_init(|| serde_json::from_str(src).unwrap_or_else(|e| {
        tracing::error!("templates {lang:?} invalid: {e}");
        HashMap::new()
    }))
}

fn variants<'a>(v: &'a Value, keys: &[&str]) -> Vec<&'a str> {
    let list = match v {
        Value::Array(_) => Some(v),
        Value::Object(map) => keys.iter().find_map(|k| map.get(*k)).or_else(|| map.get("default")).or_else(|| map.get("normal")).or_else(|| map.values().next()),
        _ => None,
    };
    list.and_then(|l| l.as_array()).map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default()
}

/// Extra wordings per key of one language.
type Extra = HashMap<String, Vec<String>>;

/// Extra wordings written by Claude (`ai::variants`), per language and key.
fn extra() -> &'static RwLock<HashMap<Language, Extra>> {
    static X: OnceLock<RwLock<HashMap<Language, Extra>>> = OnceLock::new();
    X.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Replaces the extra wordings of one language (only those that pass `valid_variant`).
pub fn set_extra(lang: Language, entries: Extra) -> usize {
    let t = table(lang);
    let mut kept = HashMap::new();
    for (k, list) in entries {
        let Some(v) = t.get(&k) else { continue };
        let originals = variants(v, &[]);
        let ok: Vec<String> = list.into_iter().filter(|x| valid_variant(x, &originals)).collect();
        if !ok.is_empty() {
            kept.insert(k, ok);
        }
    }
    let n = kept.values().map(Vec::len).sum();
    extra().write().insert(lang, kept);
    n
}

pub fn extra_count(lang: Language) -> usize {
    extra().read().get(&lang).map(|m| m.values().map(Vec::len).sum()).unwrap_or(0)
}

/// `{name}` placeholders of a template.
pub fn placeholders(t: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = t;
    while let Some(a) = rest.find('{') {
        let Some(b) = rest[a..].find('}') else { break };
        out.insert(rest[a + 1..a + b].to_string());
        rest = &rest[a + b + 1..];
    }
    out
}

/// A written wording may only use placeholders the originals use, must use those every
/// original uses, and stays short and plain (it is spoken over the radio).
pub fn valid_variant(v: &str, originals: &[&str]) -> bool {
    if originals.is_empty() || v.trim().is_empty() || v.contains('\n') || v.chars().any(|c| matches!(c, '*' | '#' | '`' | '[' | ']' | '<' | '>')) {
        return false;
    }
    let sets: Vec<BTreeSet<String>> = originals.iter().map(|o| placeholders(o)).collect();
    let union: BTreeSet<String> = sets.iter().flatten().cloned().collect();
    let common: BTreeSet<String> = sets.iter().skip(1).fold(sets[0].clone(), |acc, s| acc.intersection(s).cloned().collect());
    let p = placeholders(v);
    let longest = originals.iter().map(|o| o.chars().count()).max().unwrap_or(0);
    p.is_subset(&union) && common.is_subset(&p) && v.chars().count() <= longest * 8 / 5 + 20 && !originals.contains(&v)
}

/// Keys whose wording Claude may vary, with their current variants (default style first).
pub fn variable_keys(lang: Language, style_keys: &[&str], allow: impl Fn(&str) -> bool) -> Vec<(String, Vec<String>)> {
    let mut v: Vec<(String, Vec<String>)> = table(lang)
        .iter()
        .filter(|(k, _)| allow(k.split(':').next().unwrap_or(k)))
        .map(|(k, v)| (k.clone(), variants(v, style_keys).into_iter().map(String::from).collect()))
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

/// Picks a variant, avoiding the one used last time for the same key.
fn pick<'a>(key: &str, options: &[&'a str]) -> Option<&'a str> {
    static LAST: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    if options.is_empty() {
        return None;
    }
    let mut last = LAST.get_or_init(|| Mutex::new(HashMap::new())).lock();
    let prev = last.get(key).copied();
    let mut i = rand::random_range(0..options.len());
    if options.len() > 1 && Some(i) == prev {
        i = (i + 1) % options.len();
    }
    last.insert(key.to_string(), i);
    Some(options[i])
}

pub fn fill(template: &str, params: &[(&str, String)]) -> String {
    let mut out = template.to_string();
    for (k, v) in params {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    // Unfilled placeholders are removed rather than spoken.
    while let (Some(a), Some(b)) = (out.find('{'), out.find('}')) {
        if b < a {
            break;
        }
        out.replace_range(a..=b, "");
    }
    // Parts that are joined into another sentence start with a space in their template: keep
    // it, otherwise "turn 5." + "5 incidents." becomes "turn 5.5 incidents".
    let lead = if template.starts_with(char::is_whitespace) { " " } else { "" };
    let joined = sentences(&out.split_whitespace().collect::<Vec<_>>().join(" ").replace(" .", ".").replace(" ,", ","));
    format!("{lead}{joined}")
}

/// Joined parts can lose the space after a full stop ("left.front right …"): every sentence
/// end gets its space back (the voice pauses there) and the next sentence a capital letter.
/// Decimal numbers ("1.4") are left alone.
fn sentences(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    let mut after_end = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if after_end && c.is_alphabetic() {
            out.extend(c.to_uppercase());
            after_end = false;
            continue;
        }
        if c != ' ' {
            after_end = false;
        }
        out.push(c);
        if matches!(c, '.' | '!' | '?') {
            match chars.peek() {
                Some(n) if n.is_alphabetic() => {
                    out.push(' ');
                    after_end = true;
                }
                Some(' ') => after_end = true,
                _ => {}
            }
        }
    }
    out
}

/// Renders `key` (call id or `call_id:sub`). `style_keys` in order of preference.
pub fn render(lang: Language, key: &str, style_keys: &[&str], params: &[(&str, String)]) -> Option<String> {
    let t = table(lang);
    let v = t.get(key)?;
    let mut opts: Vec<String> = variants(v, style_keys).into_iter().map(String::from).collect();
    if let Some(more) = extra().read().get(&lang).and_then(|m| m.get(key)) {
        opts.extend(more.iter().cloned());
    }
    let refs: Vec<&str> = opts.iter().map(String::as_str).collect();
    pick(key, &refs).map(|tpl| fill(tpl, params))
}

/// All variants (for pre-rendering spotter clips).
pub fn all_variants(lang: Language, key: &str, style_keys: &[&str]) -> Vec<String> {
    table(lang).get(key).map(|v| variants(v, style_keys).into_iter().map(String::from).collect()).unwrap_or_default()
}

pub fn exists(lang: Language, key: &str) -> bool {
    table(lang).contains_key(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_with_params_and_styles() {
        let s = render(Language::De, "fuel.critical", &[], &[("laps", "2".into())]).unwrap();
        assert!(s.contains('2'), "{s}");
        let s = render(Language::De, "spotter.left", &["short"], &[]).unwrap();
        assert_eq!(s, "Links!");
        let s = render(Language::En, "lap.personal_best", &["british"], &[("laptime", "1:47.9".into())]).unwrap();
        assert!(s.contains("Splendid"));
    }

    #[test]
    fn parts_keep_their_leading_space() {
        let part = fill(" {n} incidents.", &[("n", "5".into())]);
        assert_eq!(part, " 5 incidents.");
        let s = fill("Most time lost in turn 5.{incidents}", &[("incidents", part)]);
        assert_eq!(s, "Most time lost in turn 5. 5 incidents.");
    }

    #[test]
    fn sentences_keep_their_space_and_capital() {
        let s = fill("Tyre check: {wheel} has {wear} percent left.{spread}", &[("wheel", "rear left".into()), ("wear", "95".into()), ("spread", "front right inside 18 degrees hotter.".into())]);
        assert_eq!(s, "Tyre check: rear left has 95 percent left. Front right inside 18 degrees hotter.");
        assert_eq!(fill("Gap 1.4 seconds. keep going", &[]), "Gap 1.4 seconds. Keep going");
        assert_eq!(fill("Box: {fuel}, {tyres}.", &[("fuel", "40 litres".into()), ("tyres", "four new tyres".into())]), "Box: 40 litres, four new tyres.");
    }

    #[test]
    fn missing_params_are_dropped() {
        assert_eq!(fill("Gap {gap}{trend_part}.", &[("gap", "1.2".into())]), "Gap 1.2.");
    }

    #[test]
    fn written_wordings_keep_the_placeholders() {
        let orig = ["Abstand nach vorne {gap}{trend_part}.", "Nach vorne {gap}{trend_part}."];
        assert!(valid_variant("Vorne sind es {gap}{trend_part}.", &orig));
        assert!(!valid_variant("Vorne sind es {gap}.", &orig), "drops a placeholder every original uses");
        assert!(!valid_variant("Vorne {gap} zu {car}.{trend_part}", &orig), "invents a placeholder");
        assert!(!valid_variant("**Vorne** {gap}{trend_part}", &orig), "markdown");
        let opt = ["Runde {laptime}.", "{laptime}."];
        assert!(valid_variant("Das war eine {laptime}.", &opt));
        let n = set_extra(Language::En, HashMap::from([("crew.filler".to_string(), vec!["Stand by.".to_string(), "{x} bad".to_string()])]));
        assert_eq!(n, 1);
        assert_eq!(extra_count(Language::En), 1);
        set_extra(Language::En, HashMap::new());
    }

    #[test]
    fn every_template_parses_in_both_languages() {
        for lang in [Language::De, Language::En] {
            for (k, v) in table(lang) {
                assert!(!variants(v, &[]).is_empty(), "{lang:?} {k} empty");
            }
        }
    }
}
