//! Optional voice source: a VoiceStudio server running on this PC (github.com/debpalash/VoiceStudio).
//! Speech comes from its OpenAI-compatible `POST /v1/audio/speech` with a voice profile (e.g. a
//! cloned voice). Local only; the app never sends text anywhere else. Slow compared to Piper
//! (about 1–2 s per sentence on a mid-range GPU), so results are cached and the spotter uses
//! its pre-rendered clips as always.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Voice ids in the settings that point to a VoiceStudio profile: `voicestudio:<profile id>`.
pub const PREFIX: &str = "voicestudio:";

/// Sample rate of the `pcm` response format (raw 16-bit little-endian mono).
const PCM_RATE: u32 = 24_000;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct VsProfile {
    pub id: String,
    pub name: String,
    #[ts(optional)]
    pub language: Option<String>,
}

/// Profile id of a voice setting, if it is a VoiceStudio voice.
pub fn profile_id(voice: &str) -> Option<&str> {
    voice.strip_prefix(PREFIX).filter(|id| !id.is_empty())
}

fn client(timeout: Duration) -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder().timeout(timeout).user_agent("RaceEngineerAI").build()
}

/// Only addresses on this PC: the text of the radio never leaves the machine.
fn local(url: &str) -> anyhow::Result<String> {
    let u = url.trim().trim_end_matches('/');
    let host = u.split("://").nth(1).unwrap_or(u).split(['/', ':']).next().unwrap_or("");
    if !matches!(host, "127.0.0.1" | "localhost" | "[::1]") {
        anyhow::bail!("VoiceStudio address must be on this PC (127.0.0.1 / localhost)");
    }
    Ok(u.to_string())
}

/// Voice profiles of the server.
pub async fn profiles(url: &str) -> anyhow::Result<Vec<VsProfile>> {
    let base = local(url)?;
    let v: serde_json::Value = client(Duration::from_secs(4))?.get(format!("{base}/profiles")).send().await?.error_for_status()?.json().await?;
    let list = v.as_array().cloned().or_else(|| v.get("profiles").and_then(|p| p.as_array()).cloned()).unwrap_or_default();
    Ok(list
        .iter()
        .filter_map(|p| {
            Some(VsProfile {
                id: p.get("id")?.as_str()?.to_string(),
                name: p.get("name").and_then(|n| n.as_str()).unwrap_or_default().to_string(),
                language: p.get("language").and_then(|l| l.as_str()).map(String::from),
            })
        })
        .collect())
}

/// Speech for `text` with a profile: samples (−1..1) and their rate. Blocking – call it from the
/// TTS thread only.
pub fn synthesize(url: &str, profile: &str, text: &str, lang: &str, speed: f32, timeout: Duration) -> anyhow::Result<(Vec<f32>, u32)> {
    let base = local(url)?;
    let body = serde_json::json!({
        "model": "omnivoice",
        "input": text,
        "voice": profile,
        "language": lang,
        "response_format": "pcm",
        "speed": speed.clamp(0.5, 2.5),
    });
    let bytes = tauri::async_runtime::block_on(async move {
        let r = client(timeout)?.post(format!("{base}/v1/audio/speech")).json(&body).send().await?.error_for_status()?;
        anyhow::Ok(r.bytes().await?)
    })?;
    Ok((pcm_to_f32(&bytes), PCM_RATE))
}

fn pcm_to_f32(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(2).map(|c| f32::from(i16::from_le_bytes([c[0], c[1]])) / 32768.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_ids_and_local_only() {
        assert_eq!(profile_id("voicestudio:cf69ffe6"), Some("cf69ffe6"));
        assert_eq!(profile_id("de_DE-thorsten-medium"), None);
        assert_eq!(profile_id("voicestudio:"), None);
        assert!(local("http://127.0.0.1:3900/").is_ok());
        assert!(local("http://localhost:3900").is_ok());
        assert!(local("http://example.com:3900").is_err());
        assert!(local("http://192.168.1.5:3900").is_err());
    }

    /// Against a running VoiceStudio: `cargo test voicestudio -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_server() {
        let url = "http://127.0.0.1:3900";
        let profiles = tauri::async_runtime::block_on(profiles(url)).unwrap();
        println!("profiles: {profiles:?}");
        let id = profiles.first().map(|p| p.id.clone()).unwrap_or_else(|| "default".into());
        let t = std::time::Instant::now();
        let (samples, sr) = synthesize(url, &id, "Box, Box diese Runde.", "de", 1.0, Duration::from_secs(20)).unwrap();
        println!("{} samples @ {sr} Hz in {:?}", samples.len(), t.elapsed());
        assert!(samples.len() > sr as usize / 2 && samples.iter().any(|x| x.abs() > 0.05));
    }

    #[test]
    fn pcm_little_endian() {
        assert_eq!(pcm_to_f32(&[0x00, 0x40, 0x00, 0xC0]), vec![0.5, -0.5]);
    }
}
