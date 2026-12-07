use crate::model::Asset;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::Path, time::Duration};

const DIALOGUE: &str = "eleven_v4";
const SFX: &str = "eleven_text_to_sound_v3";
const MAX_MP3: usize = 16 * 1024 * 1024;
const MAX_JSON: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Voice,
    Effect,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Metadata {
    pub version: u8,
    pub provider: String,
    pub model: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub voice_segments: Vec<VoiceSegment>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct VoiceSegment {
    voice_id: String,
    start_time_seconds: f64,
    end_time_seconds: f64,
    dialogue_input_index: usize,
}

#[derive(Default)]
pub struct Draft {
    pub name: String,
    pub mode: Mode,
    pub voice: String,
    pub text: String,
    pub duration: String,
}

pub struct Request {
    endpoint: &'static str,
    accept: &'static str,
    mode: Mode,
    body: Value,
    name: String,
}

impl Draft {
    pub fn prepare(&self, take_number: usize) -> Result<Request, String> {
        let text = self.text.trim();
        if text.is_empty() || text.chars().count() > 5000 {
            return Err(
                "Enter between 1 and 5,000 characters of script or sound description.".into(),
            );
        }
        let (endpoint, accept, body, fallback) = match self.mode {
            Mode::Voice => {
                let voice = self.voice.trim();
                let lines = if voice.is_empty() {
                    text.lines()
                        .filter(|line| !line.trim().is_empty())
                        .map(|line| {
                            let (voice, text) = line.split_once(':').ok_or(
                                "Start each dialogue line with its voice ID followed by a colon.",
                            )?;
                            voice_input(voice.trim(), text.trim())
                        })
                        .collect::<Result<Vec<_>, _>>()?
                } else {
                    vec![voice_input(voice, text)?]
                };
                if lines.len() > 40 {
                    return Err("Use up to 40 dialogue lines per take.".into());
                }
                (
                    "https://api.elevenlabs.io/v1/text-to-dialogue/with-timestamps",
                    "application/json",
                    json!({"model_id": DIALOGUE, "inputs": lines}),
                    "Voice take",
                )
            }
            Mode::Effect => {
                let mut body = json!({"model_id": SFX, "text": text});
                if !self.duration.trim().is_empty() {
                    let duration = self
                        .duration
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|value| (0.5..=30.).contains(value))
                        .ok_or(
                            "Set an effect duration between 0.5 and 30 seconds or leave it blank.",
                        )?;
                    body["duration_seconds"] = json!(duration);
                }
                (
                    "https://api.elevenlabs.io/v1/sound-generation",
                    "audio/mpeg",
                    body,
                    "Sound effect take",
                )
            }
        };
        let name = self.name.trim();
        let name = if name.is_empty() {
            format!("{fallback} {take_number}")
        } else {
            name.to_owned()
        };
        if name.chars().count() > 100 {
            return Err("Use a take name of at most 100 characters.".into());
        }
        Ok(Request {
            endpoint,
            accept,
            mode: self.mode,
            body,
            name,
        })
    }
}

fn voice_input(voice: &str, text: &str) -> Result<Value, String> {
    if voice.is_empty()
        || voice.len() > 64
        || !voice
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        || text.is_empty()
    {
        return Err("Provide a valid ElevenLabs voice ID and text for each voice input.".into());
    }
    Ok(json!({"voice_id": voice, "text": text}))
}

#[derive(Deserialize)]
struct Dialogue {
    audio_base64: String,
    #[serde(default)]
    voice_segments: Vec<VoiceSegment>,
}

impl Request {
    pub async fn generate(
        self,
        key: String,
        root: std::path::PathBuf,
        session: String,
    ) -> Result<Asset, String> {
        if std::env::var_os("STORYCRAFT_OFFLINE_QA").is_some() {
            return Err("ElevenLabs generation is disabled in offline QA.".into());
        }
        if key.is_empty() || key.len() > 256 || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err("Enter a valid ElevenLabs API key.".into());
        }
        let mut secret = reqwest::header::HeaderValue::from_str(&key)
            .map_err(|_| "Enter a valid ElevenLabs API key.")?;
        secret.set_sensitive(true);
        drop(key);
        let client = reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(120))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| "Could not initialize the ElevenLabs connection.")?;
        let request = client
            .post(self.endpoint)
            .query(&[("output_format", "mp3_44100_128")])
            .header("xi-api-key", secret)
            .header(reqwest::header::ACCEPT, self.accept)
            .json(&self.body);
        let mut response = request.send().await.map_err(transport_error)?;
        if !response.status().is_success() {
            return Err(format!("ElevenLabs returned HTTP {}. Check the key, model access and inputs before generating again.", response.status().as_u16()));
        }
        let limit = if self.mode == Mode::Voice {
            MAX_JSON
        } else {
            MAX_MP3
        };
        if response
            .content_length()
            .is_some_and(|length| length > limit as u64)
        {
            return Err("ElevenLabs returned audio above the supported size.".into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
            if bytes.len() + chunk.len() > limit {
                return Err("ElevenLabs returned audio above the supported size.".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        tokio::task::spawn_blocking(move || self.import_response(&bytes, &root, &session))
            .await
            .map_err(|_| {
                "The audio import was interrupted. Check ElevenLabs usage before generating again."
            })?
    }

    fn import_response(self, response: &[u8], root: &Path, session: &str) -> Result<Asset, String> {
        let (audio, voice_segments, model, kind) = match self.mode {
            Mode::Voice => {
                if response.len() > MAX_JSON {
                    return Err("ElevenLabs returned dialogue above the supported size.".into());
                }
                let dialogue: Dialogue = serde_json::from_slice(response)
                    .map_err(|_| "ElevenLabs returned invalid dialogue data.")?;
                let audio = STANDARD
                    .decode(dialogue.audio_base64)
                    .map_err(|_| "ElevenLabs returned invalid dialogue audio.")?;
                let inputs = self.body["inputs"]
                    .as_array()
                    .ok_or("Dialogue inputs are unavailable.")?;
                let segments = dialogue.voice_segments;
                if segments.len() > 4096
                    || segments.iter().any(|segment| {
                        inputs
                            .get(segment.dialogue_input_index)
                            .and_then(|input| input["voice_id"].as_str())
                            != Some(segment.voice_id.as_str())
                            || !segment.start_time_seconds.is_finite()
                            || !segment.end_time_seconds.is_finite()
                            || segment.start_time_seconds < 0.
                            || segment.end_time_seconds < segment.start_time_seconds
                    })
                {
                    return Err("ElevenLabs returned invalid dialogue timing.".into());
                }
                (audio, segments, DIALOGUE, "voice")
            }
            Mode::Effect => (response.to_vec(), Vec::new(), SFX, "sfx"),
        };
        if audio.is_empty() || audio.len() > MAX_MP3 {
            return Err("ElevenLabs returned empty or oversized audio.".into());
        }
        let mut asset =
            crate::file_tasks::prepare_generated_audio(&audio, root, session, self.name)
                .map_err(|error| format!("Could not save the generated take: {error}"))?;
        let checked = (|| {
            let mut inputs = crate::inputs::CompiledInputs::default();
            inputs.references.push(crate::inputs::reference(
                &asset,
                None,
                "Generated take".into(),
                "Audio reference",
            )?);
            crate::inputs::freeze_files(root, &mut inputs)?;
            Ok::<_, String>(inputs.references.remove(0).sha256)
        })();
        match checked {
            Ok(digest) => asset.sha256 = digest,
            Err(error) => {
                let _ = std::fs::remove_file(&asset.path);
                return Err(format!("Could not verify the generated MP3: {error}"));
            }
        }
        asset.bytes = Some(audio.len() as u64);
        asset.origin = "elevenlabs".into();
        asset.audio_generation = Some(Metadata {
            version: 1,
            provider: "ElevenLabs".into(),
            model: model.into(),
            kind: kind.into(),
            voice_segments,
        });
        Ok(asset)
    }
}

fn transport_error(error: reqwest::Error) -> String {
    connection_failure(error.is_timeout())
}

fn connection_failure(timed_out: bool) -> String {
    if timed_out {
        "ElevenLabs timed out. A charge may have occurred. Check usage before generating again."
            .into()
    } else {
        "The ElevenLabs connection was interrupted. Check usage before generating again.".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        api,
        concept_audio::Variant,
        inputs,
        model::{id, ConceptKind, Kind, Project},
        studio_mcp,
    };
    use std::{fs, process::Command};

    fn mp3(path: &Path) -> Vec<u8> {
        assert!(Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=0.5",
                "-c:a",
                "libmp3lame"
            ])
            .arg(path)
            .status()
            .unwrap()
            .success());
        fs::read(path).unwrap()
    }

    #[test]
    fn timeout_reports_uncertain_state_for_manual_review() {
        let error = connection_failure(true);
        assert!(error.contains("timed out") && error.contains("Check usage"));
    }

    #[test]
    fn dialogue_and_effect_response_fixtures_save_exact_bytes_and_versioned_metadata() {
        let root = tempfile::tempdir().unwrap();
        let bytes = mp3(&root.path().join("tone.mp3"));
        let draft = Draft {
            text: "alice: First line.\nbob: Second line.".into(),
            ..Default::default()
        };
        let request = draft.prepare(1).unwrap();
        assert_eq!(
            request.endpoint,
            "https://api.elevenlabs.io/v1/text-to-dialogue/with-timestamps"
        );
        assert_eq!(request.body["model_id"], DIALOGUE);
        assert_eq!(request.body["inputs"][1]["voice_id"], "bob");
        let response = json!({
            "audio_base64": STANDARD.encode(&bytes),
            "voice_segments": [
                {"voice_id":"alice","start_time_seconds":0.,"end_time_seconds":0.25,"dialogue_input_index":0},
                {"voice_id":"bob","start_time_seconds":0.25,"end_time_seconds":0.5,"dialogue_input_index":1}
            ]
        });
        let voice = request
            .import_response(
                &serde_json::to_vec(&response).unwrap(),
                root.path(),
                "Session",
            )
            .unwrap();
        let effect_draft = Draft {
            mode: Mode::Effect,
            text: "Bell".into(),
            duration: "0.5".into(),
            ..Default::default()
        };
        let request = effect_draft.prepare(1).unwrap();
        assert_eq!(
            request.endpoint,
            "https://api.elevenlabs.io/v1/sound-generation"
        );
        assert_eq!(request.body["model_id"], SFX);
        assert_eq!(request.body["duration_seconds"], 0.5);
        let effect = request
            .import_response(&bytes, root.path(), "Session")
            .unwrap();

        assert_ne!(voice.id, effect.id);
        for asset in [&voice, &effect] {
            assert_eq!(fs::read(&asset.path).unwrap(), bytes);
            assert_eq!(asset.kind, Kind::Audio);
            assert_eq!(asset.audio_generation.as_ref().unwrap().version, 1);
            assert_eq!(
                asset.audio_generation.as_ref().unwrap().provider,
                "ElevenLabs"
            );
            assert!(asset.sha256.is_some());
        }
        assert_eq!(voice.audio_generation.unwrap().voice_segments.len(), 2);
        assert_eq!(effect.audio_generation.unwrap().model, SFX);
        assert!(draft
            .prepare(1)
            .unwrap()
            .import_response(br#"{"audio_base64":"%%%"}"#, root.path(), "Session")
            .is_err());
        assert!(effect_draft
            .prepare(1)
            .unwrap()
            .import_response(b"not an mp3", root.path(), "Session")
            .is_err());
        assert_eq!(fs::read_dir(root.path().join("assets")).unwrap().count(), 2);
    }

    #[test]
    fn exact_concept_take_reaches_mock_studio_binding_and_fails_closed() {
        let root = tempfile::tempdir().unwrap();
        let bytes = mp3(&root.path().join("tone.mp3"));
        let take = Draft {
            mode: Mode::Effect,
            text: "A bell".into(),
            ..Default::default()
        };
        let first = take
            .prepare(1)
            .unwrap()
            .import_response(&bytes, root.path(), "Session")
            .unwrap();
        let second = take
            .prepare(1)
            .unwrap()
            .import_response(&bytes, root.path(), "Session")
            .unwrap();
        let mut project = Project::new("Concept audio");
        project.add_concept(ConceptKind::Prop);
        let alias = "aud-2222222222222222222222222222";
        project.nodes[0].audio_assets = vec![
            Variant {
                asset_id: first.id.clone(),
                alias: "aud-1111111111111111111111111111".into(),
            },
            Variant {
                asset_id: second.id.clone(),
                alias: alias.into(),
            },
        ];
        project.assets = vec![first, second.clone()];
        let project =
            crate::project_io::decode(&crate::project_io::encode(&project).unwrap()).unwrap();
        let mut project = project;
        let prompt = format!("Sync to @{alias}.");
        let compile = |project: &Project, model, prompt: &str| {
            inputs::compile(project, None, None, &Kind::Video, model, prompt)
        };
        assert!(compile(&project, "flux-3-omni", "A bell rings.")
            .unwrap()
            .references
            .is_empty());
        assert!(compile(&project, "flux-3-video", &prompt).is_err());

        let mut frozen = compile(&project, "flux-3-omni", &prompt).unwrap();
        inputs::freeze_files(root.path(), &mut frozen).unwrap();
        assert_eq!(frozen.references.len(), 1);
        let reference = &frozen.references[0];
        assert_eq!(reference.asset_id, second.id);
        assert_eq!(reference.role, "Audio reference");
        assert_eq!(reference.kind, Kind::Audio);
        let mock_upload_bytes = fs::read(&reference.path).unwrap();
        assert_eq!(mock_upload_bytes, bytes);
        let binding = studio_mcp::MediaBinding {
            asset_id: reference.asset_id.clone(),
            sha256: inputs::sha256_file(&reference.path, alias).unwrap(),
            remote_asset_id: id(),
        };
        let request = api::Request {
            kind: Kind::Video,
            model: "flux-3-omni".into(),
            prompt: frozen.effective_prompt,
            submission_id: id(),
            aspect_ratio: "16:9".into(),
            resolution: "hd".into(),
            seconds: 5,
            media_refs: frozen.references.clone(),
            ..Default::default()
        };
        assert!(studio_mcp::build_request(&request, &[]).is_err());
        let call = studio_mcp::build_request(&request, &[binding.clone()]).unwrap();
        assert_eq!(
            call["input"]["references"],
            json!([{"type":"audio", "name":alias, "source":format!("asset:{}", binding.remote_asset_id)}])
        );
        let stale = studio_mcp::MediaBinding {
            sha256: "0".repeat(64),
            ..binding
        };
        assert!(studio_mcp::build_request(&request, &[stale]).is_err());
        project.assets[1].kind = Kind::Image;
        assert!(compile(&project, "flux-3-omni", &prompt).is_err());
        project.assets[1].kind = Kind::Audio;
        let mut changed = bytes;
        changed.extend_from_slice(&[0; 32]);
        fs::write(&reference.path, changed).unwrap();
        let mut changed = compile(&project, "flux-3-omni", &prompt).unwrap();
        assert!(inputs::freeze_files(root.path(), &mut changed).is_err());
        fs::remove_file(&reference.path).unwrap();
        assert!(compile(&project, "flux-3-omni", &prompt).is_err());
        project.nodes[0].audio_assets.pop();
        assert!(compile(&project, "flux-3-omni", &prompt).is_err());
    }
}
