//! Versioned settings in `%APPDATA%\RaceEngineerAI\settings.json`.
//!
//! Every struct uses `#[serde(default)]`, so older files load with defaults for new
//! fields. Breaking changes go through [`migrate`].

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::AppResult;

pub const SETTINGS_VERSION: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Language {
    De,
    #[default]
    En,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Language::De => "de",
            Language::En => "en",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct Settings {
    pub version: u32,
    pub language: Language,
    pub groq: GroqSettings,
    pub listening: ListeningSettings,
    pub voices: VoiceSettings,
    pub spotter: SpotterSettings,
    pub conversation: ConversationSettings,
    pub commands: VoiceCommandSettings,
    pub personality: PersonalitySettings,
    pub units: UnitSettings,
    pub strategy: StrategySettings,
    pub session_start: SessionStartSettings,
    pub calls: CallSettings,
    pub overlay: OverlaySettings,
    pub input: InputSettings,
    pub storage: StorageSettings,
    pub app: AppSettings,
    pub games: BTreeMap<String, GameSettings>,
    /// Game whose profile is loaded into the fields above.
    pub selected_game: String,
    /// Stored profiles of the other games.
    pub profiles: BTreeMap<String, GameProfile>,
    /// Own target windows per car class (replace the defaults of `cars.json`).
    #[serde(default)]
    pub car_classes: BTreeMap<String, ClassTargets>,
    #[serde(default)]
    pub remote: RemoteSettings,
    /// Optional voice source: a VoiceStudio server on this PC (cloned voices).
    #[serde(default)]
    pub voicestudio: VoiceStudioSettings,
    pub claude: ClaudeSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct VoiceStudioSettings {
    pub enabled: bool,
    /// Address of the local server (only 127.0.0.1 / localhost are used).
    pub url: String,
    /// Longest wait for one sentence (s); after that the Piper voice speaks instead.
    pub timeout_s: f32,
    /// Keep rendered sentences, so repeated calls ("Box, box") come at once.
    pub cache: bool,
}

impl Default for VoiceStudioSettings {
    fn default() -> Self {
        Self { enabled: false, url: "http://127.0.0.1:3900".into(), timeout_s: 8.0, cache: true }
    }
}

/// The local Claude Code CLI answers the driver's questions and writes the wordings of the
/// engineer's calls. Speech recognition stays with Groq Whisper.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct ClaudeSettings {
    /// Path to claude.exe; empty = find it automatically.
    pub path: String,
    /// Model alias for the CLI: haiku (fastest answers), sonnet, opus.
    pub model: String,
    /// Claude writes extra wordings for the engineer's calls, so they are never the same.
    pub text_variants: bool,
    /// Extra wordings per call.
    pub variants_per_call: u32,
    /// Longest wait for an answer (s).
    pub timeout_s: f32,
}

impl Default for ClaudeSettings {
    fn default() -> Self {
        Self { path: String::new(), model: "haiku".into(), text_variants: true, variants_per_call: 4, timeout_s: 20.0 }
    }
}

/// Dashboard for a phone or second screen in the local network (no cloud).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct RemoteSettings {
    pub enabled: bool,
    pub port: u16,
    /// Empty = no PIN.
    pub pin: String,
}

impl Default for RemoteSettings {
    fn default() -> Self {
        Self { enabled: false, port: 8765, pin: String::new() }
    }
}

/// Tyre and brake targets of a car class (hot pressures in psi, temperatures in °C).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ClassTargets {
    pub dry: [f32; 2],
    pub wet: [f32; 2],
    pub core_temp_cold: f32,
    pub core_temp_hot: f32,
    pub brake_temp_hot: f32,
}

/// Everything that can differ per game. The selected game's values live directly in
/// `Settings`, so the rest of the app reads them without knowing about profiles.
/// Shared by all games: language, Groq, microphone/listening, buttons, storage, app.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct GameProfile {
    pub voices: VoiceSettings,
    pub spotter: SpotterSettings,
    pub conversation: ConversationSettings,
    pub commands: VoiceCommandSettings,
    pub personality: PersonalitySettings,
    pub units: UnitSettings,
    pub strategy: StrategySettings,
    pub session_start: SessionStartSettings,
    pub calls: CallSettings,
    pub overlay: OverlaySettings,
}

impl Settings {
    fn current_profile(&self) -> GameProfile {
        GameProfile {
            voices: self.voices.clone(),
            spotter: self.spotter.clone(),
            conversation: self.conversation.clone(),
            commands: self.commands.clone(),
            personality: self.personality.clone(),
            units: self.units.clone(),
            strategy: self.strategy.clone(),
            session_start: self.session_start.clone(),
            calls: self.calls.clone(),
            overlay: self.overlay.clone(),
        }
    }

    /// Stores the current values for the old game and loads the new game's profile.
    /// A game without a profile starts as a copy of the current one.
    pub fn switch_profile(&mut self, id: &str) {
        if self.selected_game == id {
            return;
        }
        let current = self.current_profile();
        let next = self.profiles.remove(id).unwrap_or_else(|| current.clone());
        let old = std::mem::replace(&mut self.selected_game, id.to_string());
        self.profiles.insert(old, current);
        // The audio device belongs to the PC, not to a game.
        let device = self.voices.output_device.take();
        self.voices = next.voices;
        self.voices.output_device = device;
        self.spotter = next.spotter;
        self.conversation = next.conversation;
        self.commands = next.commands;
        self.personality = next.personality;
        self.units = next.units;
        self.strategy = next.strategy;
        self.session_start = next.session_start;
        self.calls = next.calls;
        self.overlay = next.overlay;
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            language: Language::En,
            groq: GroqSettings::default(),
            listening: ListeningSettings::default(),
            voices: VoiceSettings::default(),
            spotter: SpotterSettings::default(),
            conversation: ConversationSettings::default(),
            commands: VoiceCommandSettings::default(),
            personality: PersonalitySettings::default(),
            units: UnitSettings::default(),
            strategy: StrategySettings::default(),
            session_start: SessionStartSettings::default(),
            calls: CallSettings::default(),
            overlay: OverlaySettings::default(),
            input: InputSettings::default(),
            storage: StorageSettings::default(),
            app: AppSettings::default(),
            games: BTreeMap::new(),
            selected_game: "acc".into(),
            profiles: BTreeMap::new(),
            car_classes: BTreeMap::new(),
            remote: RemoteSettings::default(),
            voicestudio: VoiceStudioSettings::default(),
            claude: ClaudeSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct GroqSettings {
    pub stt_model: String,
    pub llm_model: String,
    /// Extra words for the Whisper `prompt` (nicknames of rivals etc.).
    pub custom_vocabulary: Vec<String>,
}

impl Default for GroqSettings {
    fn default() -> Self {
        Self {
            stt_model: "whisper-large-v3-turbo".into(),
            llm_model: "llama-3.3-70b-versatile".into(),
            custom_vocabulary: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct ListeningSettings {
    /// Modes can be combined.
    pub vad_always: bool,
    pub wake_word: bool,
    pub push_to_talk: bool,
    pub wake_words: Vec<String>,
    /// Seconds after the wake word in which the next utterance is accepted.
    pub wake_window_s: f32,
    pub wake_sensitivity: f32,
    pub input_device: Option<String>,
    pub noise_gate_db: f32,
    pub vad_threshold: f32,
    pub min_speech_s: f32,
    pub max_speech_s: f32,
    /// Half duplex: mute VAD/wake word while the crew speaks.
    pub allow_interrupt: bool,
    /// Only listen while a supported game runs.
    pub only_when_game_running: bool,
    /// Radio sound when the push-to-talk button is pressed and released.
    pub ptt_sound: bool,
    pub ptt_sound_style: PttSoundStyle,
    /// Volume of the push-to-talk sound (0–1.5).
    #[serde(default = "default_ptt_volume")]
    pub ptt_sound_volume: f32,
    /// Language for speech recognition (may differ from the app language).
    pub stt_language: SttLanguage,
    /// Pause (s) that ends a sentence in always-on / wake word mode.
    pub end_silence_s: f32,
    /// Utterances with fewer words are ignored unless the fast path knows them (noise filter).
    pub min_words: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PttSoundStyle {
    /// Digital team radio as heard in motorsport: key click, short data burst, band-limited.
    TeamRadio,
    /// Analog FM handheld: carrier opens with a hiss, closes with the typical squelch tail.
    Squelch,
    /// Key click with a short burst of radio static.
    Static,
    /// Roger beep on release.
    Beep,
    Click,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SttLanguage {
    App,
    Auto,
    De,
    En,
}

impl Default for ListeningSettings {
    fn default() -> Self {
        Self {
            vad_always: false,
            wake_word: false,
            push_to_talk: true,
            wake_words: vec!["RADIO".into(), "HEY CREW".into(), "BOX".into()],
            wake_window_s: 6.0,
            wake_sensitivity: 0.5,
            input_device: None,
            noise_gate_db: -39.0,
            vad_threshold: 0.5,
            min_speech_s: 0.3,
            max_speech_s: 15.0,
            allow_interrupt: false,
            only_when_game_running: true,
            ptt_sound: true,
            ptt_sound_style: PttSoundStyle::TeamRadio,
            ptt_sound_volume: 0.8,
            // Follows Settings → General → language; Auto/DE/EN only as an exception.
            stt_language: SttLanguage::App,
            end_silence_s: 0.8,
            min_words: 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct RadioFx {
    pub enabled: bool,
    /// 0..=1, scales band limiting, distortion and noise together.
    pub strength: f32,
    pub noise_level: f32,
    pub clicks: bool,
}

impl Default for RadioFx {
    fn default() -> Self {
        Self { enabled: true, strength: 0.6, noise_level: 0.3, clicks: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct VoiceProfile {
    /// Voice id from the voice catalog per language.
    pub voice_de: String,
    pub voice_en: String,
    pub speaker_id: i32,
    /// 0..=1.5
    pub volume: f32,
    /// 0.7..=1.5
    pub speed: f32,
    pub radio_fx: RadioFx,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct VoiceSettings {
    pub engineer: VoiceProfile,
    pub spotter: VoiceProfile,
    pub output_device: Option<String>,
    pub master_volume: f32,
    /// Short pause between sentences so the crew sounds less rushed (ms).
    pub sentence_pause_ms: u32,
    /// Pause at commas (ms, 0 = only the voice's own).
    #[serde(default = "default_comma_pause_ms")]
    pub comma_pause_ms: u32,
    /// Excited calls (start lights, green flag): tempo factor on top of the voice's own.
    #[serde(default = "default_excited_speed")]
    pub excited_speed: f32,
    /// Excited calls: pitch raise (1.0 = none) for a more urgent, emotional sound.
    #[serde(default = "default_excited_pitch")]
    pub excited_pitch: f32,
    /// Excited calls: volume factor.
    #[serde(default = "default_excited_gain")]
    pub excited_gain: f32,
}

fn default_ptt_volume() -> f32 {
    0.8
}

fn default_comma_pause_ms() -> u32 {
    140
}
fn default_excited_speed() -> f32 {
    1.25
}
fn default_excited_pitch() -> f32 {
    1.08
}
fn default_excited_gain() -> f32 {
    1.2
}

impl Default for VoiceSettings {
    fn default() -> Self {
        Self {
            engineer: VoiceProfile {
                voice_de: "de_DE-thorsten-medium".into(),
                voice_en: "en_GB-northern_english_male-medium".into(),
                speaker_id: 0,
                volume: 1.0,
                speed: 1.0,
                radio_fx: RadioFx::default(),
            },
            spotter: VoiceProfile {
                voice_de: "de_DE-kerstin-low".into(),
                voice_en: "en_GB-cori-medium".into(),
                speaker_id: 0,
                volume: 1.1,
                speed: 1.1,
                radio_fx: RadioFx { strength: 0.4, ..RadioFx::default() },
            },
            output_device: None,
            master_volume: 1.0,
            sentence_pause_ms: 260,
            comma_pause_ms: default_comma_pause_ms(),
            excited_speed: default_excited_speed(),
            excited_pitch: default_excited_pitch(),
            excited_gain: default_excited_gain(),
        }
    }
}

impl Default for VoiceProfile {
    fn default() -> Self {
        VoiceSettings::default().engineer
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SpotterPhrasing {
    Short,
    Normal,
    Double,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct SpotterSettings {
    pub enabled: bool,
    pub name: String,
    pub phrasing: SpotterPhrasing,
    pub lateral_min_m: f32,
    pub lateral_max_m: f32,
    pub car_length_m: f32,
    pub hysteresis_ms: u32,
    pub say_clear: bool,
    pub still_there_interval_s: f32,
    pub closing_fast_kmh: f32,
    pub off_in_pits: bool,
    /// 0..=1 how much other speech is lowered while the spotter talks.
    pub ducking: f32,
    /// Crew speech pauses while the spotter talks, so only one voice is heard at a time.
    pub pause_crew: bool,
    pub in_practice: bool,
    pub in_qualifying: bool,
    pub in_race: bool,
}

impl Default for SpotterSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            name: "Jonas".into(),
            phrasing: SpotterPhrasing::Short,
            lateral_min_m: 1.0,
            lateral_max_m: 6.0,
            car_length_m: 4.8,
            hysteresis_ms: 300,
            say_clear: true,
            still_there_interval_s: 4.0,
            closing_fast_kmh: 40.0,
            off_in_pits: true,
            ducking: 0.75,
            pause_crew: false,
            in_practice: true,
            in_qualifying: true,
            in_race: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TopicScope {
    RaceOnly,
    General,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct ConversationSettings {
    pub fast_path: bool,
    pub fast_path_threshold: f32,
    pub always_ai: bool,
    pub max_sentences: u32,
    pub memory_turns: u32,
    pub filler_enabled: bool,
    pub filler_after_ms: u32,
    pub topic_scope: TopicScope,
    pub max_tool_rounds: u32,
}

impl Default for ConversationSettings {
    fn default() -> Self {
        Self {
            fast_path: true,
            fast_path_threshold: 0.95,
            always_ai: false,
            max_sentences: 2,
            memory_turns: 8,
            filler_enabled: true,
            filler_after_ms: 1200,
            topic_scope: TopicScope::General,
            max_tool_rounds: 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Acknowledge {
    None,
    Beep,
    Spoken,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct VoiceCommandSettings {
    /// command id → enabled. Missing ids are enabled.
    pub enabled: BTreeMap<String, bool>,
    pub acknowledge: Acknowledge,
}

impl Default for VoiceCommandSettings {
    fn default() -> Self {
        Self { enabled: BTreeMap::new(), acknowledge: Acknowledge::Spoken }
    }
}

impl VoiceCommandSettings {
    pub fn is_enabled(&self, id: &str) -> bool {
        self.enabled.get(id).copied().unwrap_or(true)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Style {
    Calm,
    Motivating,
    British,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Level3 {
    Off,
    Rare,
    Often,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AfterMistake {
    Reassure,
    Factual,
    Silent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum OpponentNaming {
    Position,
    Number,
    Car,
    Driver,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct PersonalitySettings {
    pub style: Style,
    pub custom_style: String,
    pub engineer_name: String,
    pub driver_name: String,
    /// Phonetic spelling used for speech output only.
    pub driver_name_pronunciation: String,
    pub formal_address: bool,
    pub name_frequency: Level3,
    pub praise: Level3,
    pub after_mistake: AfterMistake,
    pub exact_numbers: bool,
    /// Order of naming parts, e.g. [Position, Car] → "P3, der Porsche".
    pub opponent_naming: Vec<OpponentNaming>,
}

impl Default for PersonalitySettings {
    fn default() -> Self {
        Self {
            style: Style::Calm,
            custom_style: String::new(),
            engineer_name: "Max".into(),
            driver_name: String::new(),
            driver_name_pronunciation: String::new(),
            formal_address: false,
            name_frequency: Level3::Often,
            praise: Level3::Rare,
            after_mistake: AfterMistake::Reassure,
            exact_numbers: false,
            opponent_naming: vec![OpponentNaming::Position, OpponentNaming::Car],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum FuelUnit {
    Liters,
    Gallons,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TempUnit {
    Celsius,
    Fahrenheit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PressureUnit {
    Psi,
    Bar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SpeedUnit {
    Kmh,
    Mph,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct UnitSettings {
    pub fuel: FuelUnit,
    pub temperature: TempUnit,
    pub pressure: PressureUnit,
    pub speed: SpeedUnit,
}

impl Default for UnitSettings {
    fn default() -> Self {
        Self {
            fuel: FuelUnit::Liters,
            temperature: TempUnit::Celsius,
            pressure: PressureUnit::Psi,
            speed: SpeedUnit::Kmh,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct StrategySettings {
    pub fuel_reserve_laps: f32,
    pub fuel_reserve_liters: f32,
    pub formation_lap: bool,
    pub undercut_threshold_s: f32,
    pub default_pit_loss_s: f32,
    pub clean_laps_window: u32,
    /// Largest fuel saving per lap (fraction of consumption) still suggested instead of a stop.
    pub max_save_fraction: f32,
    /// Duration of the next race for the start fuel calculation.
    pub next_race_minutes: f32,
}

impl Default for StrategySettings {
    fn default() -> Self {
        Self {
            fuel_reserve_laps: 1.0,
            fuel_reserve_liters: 0.0,
            formation_lap: true,
            undercut_threshold_s: 3.0,
            default_pit_loss_s: 25.0,
            clean_laps_window: 5,
            max_save_fraction: 0.1,
            next_race_minutes: 60.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RadioCheckWhen {
    EverySession,
    FirstOfDay,
    RaceOnly,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GreetingScope {
    Short,
    WithWeather,
    WithBriefing,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct SessionStartSettings {
    pub radio_check: RadioCheckWhen,
    pub await_reply: bool,
    pub greeting: bool,
    pub greeting_scope: GreetingScope,
    pub spotter_intro: bool,
    /// Engineer stays quiet from shortly before the race start until the first lap is done.
    pub race_start_quiet: bool,
    /// Share of the formation lap after which the silence starts.
    pub formation_quiet_from: f32,
    /// Race laps of silence after the start.
    pub race_start_quiet_laps: f32,
}

impl Default for SessionStartSettings {
    fn default() -> Self {
        Self {
            radio_check: RadioCheckWhen::EverySession,
            await_reply: true,
            greeting: true,
            greeting_scope: GreetingScope::Short,
            spotter_intro: true,
            race_start_quiet: true,
            formation_quiet_from: 0.75,
            race_start_quiet_laps: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Priority {
    Info = 0,
    Normal = 1,
    High = 2,
    Answer = 3,
    Critical = 4,
    Spotter = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum VoiceRole {
    Engineer,
    Spotter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SessionKind {
    Practice,
    Qualifying,
    Race,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", content = "n", rename_all = "snake_case")]
#[ts(export)]
pub enum Frequency {
    Always,
    EveryNLaps(u32),
    OnRequest,
}

/// User override for one call. `None` = take the catalog/preset default.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct CallOverride {
    #[ts(optional)]
    pub enabled: Option<bool>,
    #[ts(optional)]
    pub priority: Option<Priority>,
    #[ts(optional)]
    pub frequency: Option<Frequency>,
    #[ts(optional)]
    pub cooldown_s: Option<f32>,
    #[ts(optional)]
    pub expiry_s: Option<f32>,
    #[ts(optional)]
    pub voice: Option<VoiceRole>,
    #[ts(optional)]
    pub sessions: Option<Vec<SessionKind>>,
    pub thresholds: BTreeMap<String, f64>,
    /// Spoken fast and energetic.
    #[ts(optional)]
    pub excited: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct CallSettings {
    pub preset: String,
    pub overrides: BTreeMap<String, CallOverride>,
    pub custom_presets: BTreeMap<String, CustomPreset>,
    /// Coaching modules switched off/on as a whole (missing = on).
    pub modules: BTreeMap<String, bool>,
}

impl Default for CallSettings {
    fn default() -> Self {
        Self { preset: "full".into(), overrides: BTreeMap::new(), custom_presets: BTreeMap::new(), modules: BTreeMap::new() }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct CustomPreset {
    pub name: String,
    pub overrides: BTreeMap<String, CallOverride>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct WidgetLayout {
    pub id: String,
    pub visible: bool,
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub opacity: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct OverlaySettings {
    pub enabled: bool,
    pub update_hz: u32,
    pub animations: bool,
    pub edit_hotkey: String,
    pub monitor: Option<String>,
    /// Show the spotter radar only while another car is nearby.
    pub radar_auto_hide: bool,
    /// Background opacity of the widget panels (0 = transparent).
    pub panel_opacity: f32,
    pub map_size: u32,
    pub radar_size: u32,
    pub standings_rows: u32,
    pub delta_show_laps: bool,
    pub delta_bar: bool,
    /// Delta at which the bar is full (seconds).
    pub delta_range_s: f32,
    pub radio_show_text: bool,
    pub dash_show_assists: bool,
    /// Time span of the input graph (seconds).
    pub inputs_seconds: f32,
    pub inputs_show_steer: bool,
    pub laps_rows: u32,
    pub tyres_show_brakes: bool,
    pub flag_yellow: bool,
    pub flag_blue: bool,
    pub flag_penalty: bool,
    /// Size of all widgets on top of their own scale (smaller default than before).
    pub global_scale: f32,
    /// Class standings: rows of the player's class and of every other class.
    pub class_rows: u32,
    pub class_rows_other: u32,
    pub class_show_header: bool,
    pub class_show_pos_change: bool,
    pub class_show_brand: bool,
    pub class_show_license: bool,
    pub class_show_irating: bool,
    pub class_show_gap: bool,
    pub class_show_last_lap: bool,
    pub class_show_sectors: bool,
    /// Relative: cars on each side of the player.
    pub relative_rows: u32,
    pub relative_show_header: bool,
    pub relative_show_footer: bool,
    pub relative_show_license: bool,
    pub relative_show_irating: bool,
    pub pit_show_menu: bool,
    pub pit_show_exit: bool,
    /// The pit helper appears only while in the pit lane.
    pub pit_only_in_pits: bool,
    pub radar_show_distance: bool,
    pub map_show_numbers: bool,
    pub map_class_colors: bool,
    /// Turns the map (degrees, clockwise).
    pub map_rotation_deg: f32,
    pub map_line_width: f32,
    pub map_dot_size: f32,
    pub map_show_pits: bool,
    pub map_show_sectors: bool,
    /// Cars off track / stopped ahead are shown from this distance (m).
    pub alert_offtrack_m: f32,
    /// Faster class cars behind are shown from this distance (m).
    pub alert_faster_m: f32,
    /// A car counts as stopped below this speed (km/h) …
    pub alert_stopped_kmh: f32,
    /// … for at least this long (s).
    pub alert_stopped_min_s: f32,
    /// Off track for at least this long (s) before it is shown.
    pub alert_offtrack_min_s: f32,
    /// Pit entry helper is shown from this distance to the line (m).
    pub pit_entry_show_m: f32,
    /// Start lights widget only while lights are on.
    pub start_lights_auto_hide: bool,
    pub lap_times_show_predicted: bool,
    pub fuel_show_target: bool,
    /// Fuel planner: consumption per lap set by hand (0 = from sessions / game).
    pub fuel_calc_per_lap_l: f32,
    /// Fuel planner: race laps set by hand (0 = from the session / strategy settings).
    pub fuel_calc_race_laps: u32,
    pub tyres_show_zones: bool,
    pub relative_show_weather: bool,
    pub layout: Vec<WidgetLayout>,
}

impl Default for WidgetLayout {
    fn default() -> Self {
        Self { id: String::new(), visible: true, x: 20.0, y: 20.0, scale: 1.0, opacity: 0.9 }
    }
}

pub fn default_layout() -> Vec<WidgetLayout> {
    let w = |id: &str, x: f32, y: f32| WidgetLayout { id: id.into(), x, y, ..WidgetLayout::default() };
    vec![
        w("map", 987.0, 290.0),
        w("standings", 1013.0, 753.0),
        w("radar", 1879.0, 315.0),
        w("fuel", 754.0, 864.0),
        w("delta", 1383.0, 26.0),
        w("radio", 1444.0, 1003.0),
        // Only shown for games that support them (see the overlay's widget availability).
        w("relative", 1440.0, 640.0),
        w("class_standings", 20.0, 420.0),
        w("pit", 754.0, 600.0),
        w("session", 760.0, 10.0),
        w("start_lights", 860.0, 160.0),
        w("offtrack", 1500.0, 160.0),
        w("faster_class", 1520.0, 420.0),
        w("pit_entry", 760.0, 520.0),
        WidgetLayout { visible: false, ..w("weather", 20.0, 20.0) },
        w("fuel_calc", 760.0, 300.0),
        WidgetLayout { visible: false, ..w("lap_times", 1700.0, 640.0) },
    ]
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            update_hz: 20,
            animations: true,
            edit_hotkey: "Ctrl+Shift+O".into(),
            monitor: None,
            radar_auto_hide: true,
            panel_opacity: 0.78,
            map_size: 260,
            radar_size: 180,
            standings_rows: 9,
            delta_show_laps: true,
            delta_bar: true,
            delta_range_s: 2.0,
            radio_show_text: true,
            dash_show_assists: true,
            inputs_seconds: 8.0,
            inputs_show_steer: true,
            laps_rows: 5,
            tyres_show_brakes: true,
            flag_yellow: true,
            flag_blue: true,
            flag_penalty: true,
            global_scale: 0.85,
            class_rows: 7,
            class_rows_other: 3,
            class_show_header: true,
            class_show_pos_change: true,
            class_show_brand: true,
            class_show_license: true,
            class_show_irating: true,
            class_show_gap: true,
            class_show_last_lap: true,
            class_show_sectors: true,
            relative_rows: 3,
            relative_show_header: true,
            relative_show_footer: true,
            relative_show_license: true,
            relative_show_irating: true,
            pit_show_menu: true,
            pit_show_exit: true,
            pit_only_in_pits: true,
            radar_show_distance: true,
            map_show_numbers: false,
            map_class_colors: true,
            map_rotation_deg: 0.0,
            map_line_width: 6.0,
            map_dot_size: 4.0,
            map_show_pits: true,
            map_show_sectors: true,
            alert_offtrack_m: 800.0,
            alert_faster_m: 300.0,
            alert_stopped_kmh: 30.0,
            alert_stopped_min_s: 3.0,
            alert_offtrack_min_s: 1.0,
            pit_entry_show_m: 600.0,
            start_lights_auto_hide: true,
            lap_times_show_predicted: true,
            fuel_show_target: true,
            fuel_calc_per_lap_l: 0.0,
            fuel_calc_race_laps: 0,
            tyres_show_zones: true,
            relative_show_weather: true,
            layout: default_layout(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct ButtonBinding {
    /// "wheel:<device>:<button>" or "key:<accelerator>".
    pub binding: String,
    pub label: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct InputSettings {
    pub push_to_talk: ButtonBinding,
    /// Quick command bindings: command id → binding.
    pub quick_commands: BTreeMap<String, ButtonBinding>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct StorageSettings {
    pub save_sessions: bool,
    pub retention_days: u32,
    pub record_replays: bool,
}

impl Default for StorageSettings {
    fn default() -> Self {
        Self { save_sessions: true, retention_days: 90, record_replays: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum UpdateMode {
    Automatic,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct AppSettings {
    pub autostart: bool,
    pub updates: UpdateMode,
    pub reduce_motion: bool,
    pub start_minimized: bool,
    /// The first-start assistant was finished or skipped.
    pub onboarding_done: bool,
    /// Settings show every option instead of the essentials.
    pub expert_mode: bool,
    /// Test mode: data check page, recordings of real sessions.
    #[serde(default)]
    pub test_mode: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self { autostart: false, updates: UpdateMode::Automatic, reduce_motion: false, start_minimized: false, onboarding_done: false, expert_mode: false, test_mode: false }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct GameSettings {
    pub enabled: bool,
    pub broadcasting_port: u16,
    pub broadcasting_password: String,
    /// Enter the fuel needed into the game's pit menu on the way into the pits (games that allow it).
    pub auto_pit_fuel: bool,
    /// Let the game record its own telemetry files while driving (iRacing: exact track maps).
    pub record_game_telemetry: bool,
    /// Rules the game does not report itself (e.g. iRacing series rules): 0 = none.
    pub mandatory_stops: u32,
    /// Pit window in minutes from the race start (open < close; 0/0 = none).
    pub pit_window_open_min: f32,
    pub pit_window_close_min: f32,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self { enabled: true, broadcasting_port: 0, broadcasting_password: String::new(), auto_pit_fuel: false, record_game_telemetry: false, mandatory_stops: 0, pit_window_open_min: 0.0, pit_window_close_min: 0.0 }
    }
}

/// Migrates raw JSON from older versions to the current schema.
pub fn migrate(mut v: serde_json::Value) -> serde_json::Value {
    let version = v.get("version").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    if version < 1 {
        // v0 (pre-release) had a flat `api_model` field.
        if let Some(obj) = v.as_object_mut() {
            if let Some(m) = obj.remove("api_model") {
                obj.entry("groq").or_insert_with(|| serde_json::json!({})).as_object_mut().map(|g| g.insert("llm_model".into(), m));
            }
        }
    }
    if version < 2 {
        // v2: the engineer gets quieter (ducking) while the spotter talks instead of pausing.
        if let Some(sp) = v.get_mut("spotter").and_then(|s| s.as_object_mut()) {
            sp.insert("pause_crew".into(), false.into());
        }
    }
    if version < 3 {
        // v3: profiles per game; the ACC overlay layout becomes the layout of the ACC profile.
        let acc_layout = v.pointer("/games/acc/overlay_layout").filter(|l| l.is_array()).cloned();
        if let (Some(layout), Some(overlay)) = (acc_layout, v.get_mut("overlay").and_then(|o| o.as_object_mut())) {
            overlay.insert("layout".into(), layout);
        }
    }
    if version < 4 {
        // v4: first-start assistant. Existing installs are set up already: skip it, and keep
        // the full settings view they know.
        if let Some(app) = v.as_object_mut().map(|o| o.entry("app").or_insert_with(|| serde_json::json!({}))).and_then(|a| a.as_object_mut()) {
            app.insert("onboarding_done".into(), true.into());
            app.insert("expert_mode".into(), true.into());
        }
    }
    if version < 5 {
        // v5: new overlay widgets join existing layouts, the rejoin helper is gone, and the
        // push-to-talk sound becomes the new team-radio sound.
        let defaults = serde_json::to_value(default_layout()).unwrap_or_default();
        let mut layouts: Vec<&mut serde_json::Value> = Vec::new();
        if let Some(obj) = v.as_object_mut() {
            for (k, val) in obj.iter_mut() {
                match k.as_str() {
                    "overlay" => layouts.extend(val.get_mut("layout")),
                    "profiles" => {
                        if let Some(p) = val.as_object_mut() {
                            for prof in p.values_mut() {
                                layouts.extend(prof.get_mut("overlay").and_then(|o| o.get_mut("layout")));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        for l in layouts {
            if let Some(list) = l.as_array_mut() {
                list.retain(|w| w.get("id").and_then(|i| i.as_str()) != Some("rejoin"));
                let have: Vec<String> = list.iter().filter_map(|w| w.get("id").and_then(|i| i.as_str()).map(String::from)).collect();
                for d in defaults.as_array().into_iter().flatten() {
                    if d.get("id").and_then(|i| i.as_str()).is_some_and(|id| !have.iter().any(|h| h == id)) {
                        list.push(d.clone());
                    }
                }
            }
        }
        if let Some(l) = v.get_mut("listening").and_then(|l| l.as_object_mut()) {
            l.insert("ptt_sound_style".into(), "team_radio".into());
        }
    }
    if let Some(obj) = v.as_object_mut() {
        obj.insert("version".into(), SETTINGS_VERSION.into());
    }
    v
}

pub fn load(path: &Path) -> Settings {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Settings::default();
    };
    match serde_json::from_str::<serde_json::Value>(&text).map(migrate).and_then(serde_json::from_value) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("settings unreadable, using defaults: {e}");
            let backup = path.with_extension("json.broken");
            let _ = std::fs::copy(path, backup);
            Settings::default()
        }
    }
}

/// Atomic write: temp file + rename.
pub fn save(path: &Path, s: &Settings) -> AppResult<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(s)?)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_defaults() {
        let s = Settings::default();
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.spotter.car_length_m, 4.8);
        assert_eq!(back.listening.wake_words.len(), 3);
    }

    #[test]
    fn partial_file_gets_defaults() {
        let v = serde_json::json!({"version": 1, "language": "de", "spotter": {"name": "Sam"}});
        let s: Settings = serde_json::from_value(migrate(v)).unwrap();
        assert_eq!(s.language, Language::De);
        assert_eq!(s.spotter.name, "Sam");
        assert!(s.spotter.say_clear);
    }

    #[test]
    fn migrates_v1_to_ducking() {
        let v = serde_json::json!({"version": 1, "spotter": {"pause_crew": true}});
        let s: Settings = serde_json::from_value(migrate(v)).unwrap();
        assert!(!s.spotter.pause_crew);
    }

    #[test]
    fn migrates_acc_layout_into_profile() {
        let v = serde_json::json!({"version": 2, "overlay": {"layout": []}, "games": {"acc": {"overlay_layout": [{"id": "map", "x": 5.0}]}}});
        let s: Settings = serde_json::from_value(migrate(v)).unwrap();
        assert_eq!(s.overlay.layout[0].x, 5.0);
        assert_eq!(s.selected_game, "acc");
    }

    #[test]
    fn profiles_are_separate_per_game() {
        let mut s = Settings::default();
        s.spotter.name = "Mia".into();
        s.voices.output_device = Some("Headset".into());
        // New game starts as a copy.
        s.switch_profile("lmu");
        assert_eq!(s.selected_game, "lmu");
        assert_eq!(s.spotter.name, "Mia");
        s.spotter.name = "Tom".into();
        s.calls.preset = "minimal".into();
        // Back to ACC: its own values again, device untouched.
        s.switch_profile("acc");
        assert_eq!(s.spotter.name, "Mia");
        assert_eq!(s.calls.preset, "full");
        assert_eq!(s.voices.output_device.as_deref(), Some("Headset"));
        s.switch_profile("lmu");
        assert_eq!(s.spotter.name, "Tom");
        assert_eq!(s.calls.preset, "minimal");
    }

    #[test]
    fn migrates_v4_layouts() {
        let v = serde_json::json!({"version": 4, "overlay": {"layout": [{"id": "map", "x": 5.0}, {"id": "rejoin"}]}, "profiles": {"acc": {"overlay": {"layout": [{"id": "radar"}]}}}, "listening": {"ptt_sound_style": "static"}});
        let s: Settings = serde_json::from_value(migrate(v)).unwrap();
        let ids: Vec<&str> = s.overlay.layout.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(s.overlay.layout[0].x, 5.0);
        assert!(!ids.contains(&"rejoin") && ids.contains(&"offtrack") && ids.contains(&"fuel_calc"));
        assert!(s.profiles["acc"].overlay.layout.iter().any(|w| w.id == "session"));
        assert_eq!(s.listening.ptt_sound_style, PttSoundStyle::TeamRadio);
    }

    #[test]
    fn migrates_v0() {
        let v = serde_json::json!({"api_model": "foo"});
        let s: Settings = serde_json::from_value(migrate(v)).unwrap();
        assert_eq!(s.groq.llm_model, "foo");
        assert_eq!(s.version, SETTINGS_VERSION);
    }

    #[test]
    fn existing_installs_skip_the_assistant() {
        let old = migrate(serde_json::json!({"version": 3, "app": {"autostart": true}}));
        let s: Settings = serde_json::from_value(old).unwrap();
        assert!(s.app.onboarding_done && s.app.expert_mode && s.app.autostart);
        assert!(!Settings::default().app.onboarding_done);
    }
}
