# Audio, Stimmen, Spracherkennung – Entscheidungen & Quellen

## sherpa-onnx
- Crate `sherpa-onnx` **=1.13.8** (offiziell, k2-fsa). Lädt beim Build fertige statische Windows-Bibliotheken (inkl. onnxruntime) – kein CMake nötig, ein einziges EXE.
- **Nicht 2.x:** Ab 2.0.0 ist die eingebaute espeak-ng-Phonemisierung entfernt (`vits data_dir` wird ignoriert, Log: „--vits-data-dir is deprecated and ignored in sherpa-onnx >= v2.0.0“). Piper-Stimmen bräuchten dann einen externen Phonemizer. Lokal verifiziert am 2026-11-01.
- Piper-Stimmen: **fp32**-Archive. Die `-fp16`-Archive laden nicht („Type (tensor(float16)) … does not match expected type (tensor(float))“).
- Messung (Release, Thorsten medium, 2 Threads): 2,7 s Sprache in 165 ms gerendert.

## Modelle (Download beim ersten Start, SHA-256-geprüft)
Katalog: `src-tauri/resources/models.json`. Quelle: GitHub-Releases `k2-fsa/sherpa-onnx` (Tags `tts-models`, `asr-models`, `kws-models`).

| Modell | Lizenz |
|---|---|
| de_DE-thorsten-medium, thorsten_emotional, kerstin-low | CC0 |
| en_GB-northern_english_male-medium | CC-BY-SA 4.0 (OpenSLR 83) – Namensnennung in „Über“ |
| en_GB-cori-medium, en_US-john-medium | Public Domain (LibriVox) |
| en_US-joe-medium | CC0 |
| en_US-bryce-medium | Public Domain |
| silero_vad.onnx | MIT |
| sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01 | Apache-2.0 |

Bewusst **nicht** aufgenommen: `en_US-ryan` (CC BY-NC-SA, nicht kommerziell), `en_GB-alan` (Lizenz unklar).

## Codewort
- Englisches Zipformer-KWS-Modell (GigaSpeech). Keywords müssen als BPE-Tokens übergeben werden.
- Vorschläge („RADIO“, „HEY CREW“, „BOX“, …) sind mit dem SentencePiece-Modell des Pakets vortokenisiert: `resources/wakewords.json`.
- Eigene Codewörter: Greedy-Longest-Match über `tokens.txt`. Für RADIO / HEY CREW / BOX identisch mit SentencePiece, für manche Wörter abweichend (z. B. ENGINEER) – funktioniert, kann aber schlechter erkannt werden.

## Kokoro (Englisch)
- Modell `kokoro-multi-lang-v1_0` (Apache-2.0) aus den `tts-models`-Releases, fp32 (die int8-/fp16-Varianten sind mit der eingebauten Laufzeit ungeprüft).
- Konfiguration wie im offiziellen Beispiel (k2-fsa.github.io/sherpa/onnx/tts/pretrained_models/kokoro.html): `model.onnx`, `voices.bin`, `tokens.txt`, `espeak-ng-data`, Lexikon `lexicon-us-en.txt,lexicon-zh.txt` – auch für die britischen Stimmen.
- Sprecher-IDs aus derselben Seite (0–19 US, 20–27 UK, z. B. 26 = bm_george). In der App sind nur die englischen auswählbar.
- **Live prüfen:** Laden und Klang in der App.

## VoiceStudio (optional, lokal)

- Quelle: github.com/debpalash/VoiceStudio (AGPL-3.0; Standardmodell OmniVoice laut deren Lizenzliste nur nicht-kommerziell). Wird nicht mitgeliefert – der Nutzer betreibt es selbst.
- Schnittstelle: OpenAI-kompatibel `POST /v1/audio/speech` auf `http://127.0.0.1:3900` (Body: `model`, `input`, `voice` = Profil-ID, `language`, `response_format: "pcm"` → 24 kHz s16le mono, `speed`). Profile: `GET /profiles`. Live geprüft mit VoiceStudio 0.5.7 (RTX 3060 Ti: 1,2–2,3 s pro Satz).
- In der App: Stimmen-ID `voicestudio:<profil-id>`; nur localhost-Adressen; Cache der gerenderten Sätze; bei Fehler/Zeitüberschreitung 20 s Pause und Rückfall auf die Piper-Standardstimme. Spotter weiter über vorgerenderte Clips.
- Live-Test: `cargo test voicestudio -- --ignored --nocapture`.
