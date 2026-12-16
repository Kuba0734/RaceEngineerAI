//! Extra wordings of the engineer's calls, written by Claude in the background, so the crew
//! never sounds the same. They are stored per language and merged into the template variants
//! (`calls::templates::set_extra`); the calls stay instant and work offline. The spotter's lines
//! are never varied (they are pre-rendered and must stay short).

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use super::claude;
use crate::calls::{catalog, templates};
use crate::core::Core;
use crate::storage::paths;
use crate::storage::settings::{Language, Priority, Settings, Style, VoiceRole};

const FILE_VERSION: u32 = 1;
/// Written wordings are renewed after this many days.
const MAX_AGE_S: i64 = 14 * 86_400;
const BATCH: usize = 20;
/// Wordings are written in the background, where quality matters more than speed: at least
/// Sonnet, even when the answers use the faster Haiku.
fn model(s: &Settings) -> &str {
    if s.claude.model.contains("opus") { &s.claude.model } else { "sonnet" }
}

static RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Default, Serialize, Deserialize)]
struct VariantFile {
    version: u32,
    /// Style, address and count they were written for; a change writes them anew.
    profile: String,
    created_at: i64,
    entries: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct VariantStatus {
    pub running: bool,
    /// Wordings in use for the current language.
    pub count: u32,
    #[ts(type = "number | null")]
    pub created_at: Option<i64>,
}

fn lang_code(l: Language) -> &'static str {
    match l {
        Language::De => "de",
        Language::En => "en",
    }
}

fn style_keys(s: &Settings) -> Vec<&'static str> {
    let style = match s.personality.style {
        Style::Calm | Style::Custom => "calm",
        Style::Motivating => "motivating",
        Style::British => "british",
    };
    if s.personality.formal_address && s.language == Language::De {
        vec!["formal", style, "default"]
    } else {
        vec![style, "default"]
    }
}

fn profile(s: &Settings) -> String {
    format!("{:?}|{}|{}|{}|{}", s.personality.style, s.personality.custom_style, s.personality.formal_address, s.claude.variants_per_call, model(s))
}

fn load_file(lang: Language) -> Option<VariantFile> {
    let text = std::fs::read_to_string(paths::variants_path(lang_code(lang))).ok()?;
    serde_json::from_str::<VariantFile>(&text).ok().filter(|f| f.version == FILE_VERSION)
}

/// Loads the stored wordings of the current language into the templates.
pub fn install(s: &Settings) {
    let lang = s.language;
    let entries = match load_file(lang) {
        Some(f) if s.claude.text_variants && f.profile == profile(s) => f.entries.into_iter().collect(),
        _ => HashMap::new(),
    };
    let n = templates::set_extra(lang, entries);
    tracing::info!("call wordings from Claude: {n}");
}

pub fn status(s: &Settings) -> VariantStatus {
    VariantStatus {
        running: RUNNING.load(Ordering::SeqCst),
        count: templates::extra_count(s.language) as u32,
        created_at: load_file(s.language).filter(|f| f.profile == profile(s)).map(|f| f.created_at),
    }
}

/// Engineer calls only: no spotter lines, nothing the spotter voice says.
fn variable(id: &str) -> bool {
    catalog::def(id).is_some_and(|d| d.voice == VoiceRole::Engineer && d.priority != Priority::Spotter && d.group != "spotter")
}

fn needs_refresh(s: &Settings) -> bool {
    match load_file(s.language) {
        Some(f) => f.profile != profile(s) || crate::storage::db::now_s() - f.created_at > MAX_AGE_S,
        None => true,
    }
}

fn style_text(s: &Settings) -> String {
    match s.personality.style {
        Style::Calm => "calm, professional, precise".into(),
        Style::Motivating => "motivating, energetic, positive".into(),
        Style::British => "dry British understatement".into(),
        Style::Custom => s.personality.custom_style.clone(),
    }
}

fn prompt(s: &Settings, batch: &[(String, Vec<String>)]) -> String {
    let lang = match s.language {
        Language::De => "German",
        Language::En => "English",
    };
    let address = match (s.language, s.personality.formal_address) {
        (Language::De, true) => " Address the driver formally with \"Sie\".",
        (Language::De, false) => " Address the driver informally with \"du\".",
        _ => "",
    };
    let input: BTreeMap<&str, &Vec<String>> = batch.iter().map(|(k, v)| (k.as_str(), v)).collect();
    format!(
        "Language: {lang}. Style: {style}.{address}\n\
For every key below, write {n} NEW wordings of the same radio message, as a real race engineer would say it on team radio: \
short, natural spoken language, each one different from the examples and from each other. Keep the meaning exactly.\n\
Rules: copy every {{placeholder}} exactly (same name, same braces). Use every placeholder that all examples of a key use, \
never invent new ones and never write numbers, names or units in place of a placeholder. \
A placeholder like {{trend_part}} or {{weather_part}} is a complete sentence part that is inserted as it is; keep it where the examples have it. \
No markdown, no quotes around the text, no emojis.\n\
Answer with one JSON object only, mapping each key to an array of {n} strings.\n\nExamples per key:\n{json}",
        style = style_text(s),
        n = s.claude.variants_per_call.clamp(1, 8),
        json = serde_json::to_string_pretty(&input).unwrap_or_default(),
    )
}

/// The JSON object in an answer (it may come wrapped in a code block).
fn parse_answer(text: &str) -> BTreeMap<String, Vec<String>> {
    let (Some(a), Some(b)) = (text.find('{'), text.rfind('}')) else { return BTreeMap::new() };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text[a..=b]) else { return BTreeMap::new() };
    map.into_iter()
        .filter_map(|(k, v)| {
            let list: Vec<String> = v.as_array()?.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect();
            (!list.is_empty()).then_some((k, list))
        })
        .collect()
}

/// Writes all wordings for the current language anew. Returns how many are in use.
pub async fn generate(core: Arc<Core>) -> Result<usize, String> {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err("already running".into());
    }
    let r = generate_inner(&core).await;
    RUNNING.store(false, Ordering::SeqCst);
    core.emit_variants_status();
    r
}

async fn generate_inner(core: &Arc<Core>) -> Result<usize, String> {
    let s = core.settings.read().clone();
    let exe = claude::find_exe(&s.claude.path).ok_or("Claude CLI not found")?;
    let keys = templates::variable_keys(s.language, &style_keys(&s), variable);
    let system = "You write radio lines for a sim racing team's race engineer. You answer with JSON only.";
    let mut entries: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut failures = 0;
    for batch in keys.chunks(BATCH) {
        match claude::once(&exe, &paths::claude_dir(), model(&s), "medium", system, &prompt(&s, batch), Duration::from_secs(240)).await {
            Ok(text) => {
                for (k, v) in parse_answer(&text) {
                    if batch.iter().any(|(b, _)| *b == k) {
                        entries.insert(k, v);
                    }
                }
            }
            Err(e) => {
                tracing::warn!("call wordings: {e}");
                failures += 1;
                // Not logged in or not installed: no point in trying the other batches.
                if failures >= 2 && entries.is_empty() {
                    return Err(e.to_string());
                }
            }
        }
    }
    if entries.is_empty() {
        return Err("no wordings".into());
    }
    let n = templates::set_extra(s.language, entries.clone().into_iter().collect());
    let file = VariantFile { version: FILE_VERSION, profile: profile(&s), created_at: crate::storage::db::now_s(), entries };
    let path = paths::variants_path(lang_code(s.language));
    if let Ok(text) = serde_json::to_string_pretty(&file) {
        if let Err(e) = std::fs::write(&path, text) {
            tracing::warn!("saving call wordings: {e}");
        }
    }
    tracing::info!("call wordings written by Claude: {n}");
    Ok(n)
}

/// At start and after settings changes: load what is stored, write anew when it is missing,
/// old or made for another style, but never while the driver is in the car.
pub fn start(core: Arc<Core>) {
    install(&core.settings.read());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            let (wanted, driving) = {
                let s = core.settings.read();
                (s.claude.text_variants && needs_refresh(&s) && claude::find_exe(&s.claude.path).is_some(), core.state.lock().in_car())
            };
            if wanted && !driving && !RUNNING.load(Ordering::SeqCst) {
                if let Err(e) = generate(core.clone()).await {
                    tracing::warn!("call wordings not written: {e}");
                    // Do not hammer a CLI that is not logged in.
                    tokio::time::sleep(Duration::from_secs(1800)).await;
                }
            }
            tokio::time::sleep(Duration::from_secs(120)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answer_in_a_code_block() {
        let m = parse_answer("```json\n{\"gap.ahead\": [\"Vorne {gap}{trend_part}.\", 3], \"x\": []}\n```");
        assert_eq!(m.len(), 1);
        assert_eq!(m["gap.ahead"], vec!["Vorne {gap}{trend_part}."]);
    }

    #[tokio::test]
    #[ignore = "needs a logged-in Claude CLI; run with --ignored"]
    async fn live_wordings_keep_their_placeholders() {
        let exe = claude::find_exe("").expect("claude.exe");
        let s = Settings { language: Language::De, ..Settings::default() };
        let keys = templates::variable_keys(s.language, &style_keys(&s), variable);
        let pick: Vec<(String, Vec<String>)> = keys.into_iter().filter(|(k, _)| ["gap.ahead", "fuel.status:short", "lap.personal_best", "session.greeting", "stint.end:this_lap"].contains(&k.as_str())).collect();
        let t = std::time::Instant::now();
        let text = claude::once(&exe, &std::env::temp_dir(), "sonnet", "medium", "You write radio lines for a sim racing team's race engineer. You answer with JSON only.", &prompt(&s, &pick), Duration::from_secs(240)).await.unwrap();
        let got = parse_answer(&text);
        println!("{:.1} s", t.elapsed().as_secs_f32());
        for (k, v) in &got {
            println!("{k}: {v:?}");
        }
        let n = templates::set_extra(Language::De, got.clone().into_iter().collect());
        let total: usize = got.values().map(Vec::len).sum();
        println!("kept {n} of {total}");
        assert!(n * 10 >= total * 7, "too many wordings rejected");
        templates::set_extra(Language::De, HashMap::new());
    }

    #[test]
    fn spotter_lines_are_never_varied() {
        assert!(!variable("spotter.left"));
        assert!(variable("gap.ahead"));
        let s = Settings::default();
        let keys = templates::variable_keys(s.language, &style_keys(&s), variable);
        assert!(keys.iter().any(|(k, _)| k == "gap.ahead"));
        assert!(!keys.iter().any(|(k, _)| k.starts_with("spotter.")));
        assert!(prompt(&s, &keys[..2]).contains(&keys[0].0));
    }
}
