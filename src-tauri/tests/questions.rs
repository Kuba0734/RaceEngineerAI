//! Rephrasing test set (`tests/questions/*.json`).
//! Offline: the fast path must never pick a wrong intent above its threshold ("in doubt → AI").
//! Live (ignored, needs a logged-in Claude CLI): Claude must choose one of the expected tools.

use race_engineer_ai_lib::storage::settings::{Language, Settings};
use race_engineer_ai_lib::voice::fastpath;

#[derive(serde::Deserialize)]
struct Q {
    text: String,
    fast: Option<String>,
    tools: Vec<String>,
}

fn load(lang: &str) -> Vec<Q> {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/questions").join(format!("{lang}.json"));
    serde_json::from_str(&std::fs::read_to_string(p).expect("question file")).expect("json")
}

fn intent_key(i: fastpath::Intent) -> &'static str {
    use fastpath::Intent::*;
    match i {
        Fuel => "fuel",
        GapAhead => "gap_ahead",
        GapBehind => "gap_behind",
        TimeLeft => "time_left",
        Position => "position",
        BestLap => "best_lap",
        LastLap => "last_lap",
        TrackLimits => "track_limits",
        Penalty => "penalty",
        Repeat => "repeat",
        Quiet => "quiet",
        SpotterOnly => "spotter_only",
        Normal => "normal",
        Louder => "louder",
        Quieter => "quieter",
    }
}

#[test]
fn fast_path_never_misroutes() {
    let threshold = Settings::default().conversation.fast_path_threshold;
    for (lang, l) in [("de", Language::De), ("en", Language::En)] {
        let mut hits = 0;
        let qs = load(lang);
        for q in &qs {
            let Some((intent, score)) = fastpath::classify(&q.text, l) else { continue };
            if score < threshold {
                continue;
            }
            let got = intent_key(intent);
            assert_eq!(q.fast.as_deref(), Some(got), "[{lang}] '{}' routed to {got} ({score:.2})", q.text);
            hits += 1;
        }
        println!("[{lang}] fast path answered {hits}/{} sentences, the rest goes to the AI", qs.len());
        assert!(hits >= 8, "fast path too weak for {lang}: {hits}");
    }
}

#[tokio::test]
#[ignore = "needs a logged-in Claude CLI; run with --ignored"]
async fn llm_chooses_expected_tools() {
    use race_engineer_ai_lib::ai::{claude, mcp, prompts};
    let Some(exe) = claude::find_exe("") else { return };
    let settings = Settings::default();
    // The real answers use the tools over MCP; here Claude only names the tools it would call.
    let system = format!(
        "{}\nAvailable race tools (JSON): {}\nFor this test do not answer the driver: reply only with a JSON array of the tool names you would call first, e.g. [\"get_gaps\"]. Reply [] if no tool is needed.",
        prompts::system_prompt(&settings),
        mcp::tool_list()
    );
    let mut misses = Vec::new();
    for q in load("de").into_iter().filter(|q| !q.tools.is_empty()) {
        let answer = claude::once(&exe, &std::env::temp_dir(), "haiku", "low", &system, &format!("Driver: {}", q.text), std::time::Duration::from_secs(90)).await.expect("claude");
        if !q.tools.iter().any(|t| answer.contains(t.as_str())) {
            misses.push(format!("'{}' → {answer} (expected one of {:?})", q.text, q.tools));
        }
    }
    assert!(misses.len() <= 3, "tool choice misses:\n{}", misses.join("\n"));
}
