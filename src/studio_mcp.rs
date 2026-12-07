use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::OnceLock,
};

use crate::{api::Request, inputs::ReferenceInput, model::Kind};

pub const ENDPOINT: &str = "https://bfl-studio.preview.bfl.ai/mcp";
// Live Studio rejects this pairing despite the catalogue's permissive schema.
pub const OMNI_START_FRAME_CONFLICT: &str = "Studio currently cannot combine an Omni start frame with named references. Turn off 'Use this shot's anchor' and clear any pinned boundary to keep direct concept references. First-frame-only generation requires a shot without required direct references.";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MediaBinding {
    pub asset_id: String,
    pub sha256: String,
    pub remote_asset_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Receipt {
    pub request_id: Option<String>,
    pub state: String,
    pub output_ids: Vec<String>,
}

pub fn parse_receipt(value: &Value) -> Result<Receipt, String> {
    let state = match value.get("state").and_then(Value::as_str) {
        Some("queued" | "pending") => "queued",
        Some("running" | "processing") => "running",
        Some("completed" | "ready") => "completed",
        Some("failed" | "error" | "rejected" | "moderated") => "failed",
        Some("submission_unknown" | "unknown") => "submission_unknown",
        Some("cancelled" | "canceled") => "cancelled",
        _ => return Err("Studio MCP receipt requires an explicit supported state".into()),
    };
    let request_id = match value.get("request_id") {
        None | Some(Value::Null) if state == "submission_unknown" => None,
        Some(Value::String(id)) if valid_uuid(id) => Some(id.to_ascii_lowercase()),
        _ => return Err("Studio MCP receipt requires a provider request UUID".into()),
    };
    let outputs = match value.get("output_ids") {
        None => &[][..],
        Some(Value::Array(outputs)) => outputs.as_slice(),
        _ => return Err("Studio MCP receipt output IDs must be a UUID list".into()),
    };
    let mut seen = HashSet::new();
    let mut output_ids = Vec::with_capacity(outputs.len());
    for output in outputs {
        let id = output
            .as_str()
            .filter(|id| valid_uuid(id))
            .ok_or("Studio MCP receipt output IDs must be UUIDs")?
            .to_ascii_lowercase();
        if !seen.insert(id.clone()) {
            return Err("Studio MCP receipt has duplicate output UUIDs".into());
        }
        output_ids.push(id);
    }
    if state == "completed" && output_ids.is_empty() {
        return Err("Completed Studio MCP receipts require output UUIDs".into());
    }
    if request_id.is_none() && !output_ids.is_empty() {
        return Err(
            "Unknown Studio MCP acceptance without a request UUID cannot have outputs".into(),
        );
    }
    Ok(Receipt {
        request_id,
        state: state.into(),
        output_ids,
    })
}

pub fn catalog() -> Value {
    catalog_data().clone()
}

pub fn build_request(request: &Request, bindings: &[MediaBinding]) -> Result<Value, String> {
    if request.character_sheet.is_some() || request.model == "character-sheet-v1" {
        return Err("Character Sheet is not an advertised Studio MCP capability".into());
    }
    if !valid_uuid(&request.submission_id) {
        return Err("A saved submission UUID is required for Studio MCP".into());
    }
    if request.reference.is_some() || request.anchor_asset_id.is_some() {
        return Err(
            "Select, freeze and bind reviewed local references instead of legacy raw references"
                .into(),
        );
    }
    let task = match request.kind {
        Kind::Image => "image",
        Kind::Video => "video",
        _ => return Err("Studio MCP generation supports image or video requests".into()),
    };
    if !matches!(
        request.model.as_str(),
        "flux-3-1-image"
            | "flux-3-image"
            | "flux-3-image-klein"
            | "flux-3-omni"
            | "flux-3-video"
            | "flux-3-max"
    ) {
        return Err("Selected Studio MCP model is unsupported or unadvertised".into());
    }
    let model = catalog_data()["models"]
        .as_array()
        .and_then(|models| models.iter().find(|model| model["id"] == request.model))
        .ok_or("Selected Studio MCP model is unsupported or unadvertised")?;
    if model["task"] != task {
        return Err("The selected Studio MCP model does not support this request kind".into());
    }
    let prompt_limit = model["limits"]["prompt"].as_u64().unwrap_or(4096) as usize;
    if request.prompt.trim().is_empty() || request.prompt.encode_utf16().count() > prompt_limit {
        return Err(
            "Studio MCP prompt must be nonempty and fit the advertised prompt limit".into(),
        );
    }
    let omni = request.model == "flux-3-omni";
    let keyframe_model = matches!(request.model.as_str(), "flux-3-video" | "flux-3-max");
    if request.media_refs.iter().any(|r| r.kind == Kind::Text) {
        return Err("Studio references must be images, audio or video".into());
    }
    if request.media_refs.iter().any(|r| r.kind != Kind::Image) && !omni {
        return Err("Audio and video references require FLUX 3.1 Omni video".into());
    }
    if request
        .first_frame
        .iter()
        .chain(request.timed_keyframes.iter().map(|f| &f.image))
        .any(|r| r.kind != Kind::Image)
    {
        return Err("Start frames and timed keyframes must be images".into());
    }
    if let Some(options) = &request.studio_options {
        if (!omni && (options.generation_mode.is_some() || options.prompt_upsampling.is_some()))
            || (!keyframe_model && options.generate_audio.is_some())
        {
            return Err(
                "Saved Studio controls do not apply to this model; review them before generation"
                    .into(),
            );
        }
        for (field, value) in [
            ("generation_mode", &options.generation_mode),
            ("prompt_upsampling", &options.prompt_upsampling),
        ] {
            if let Some(value) = value {
                if !contains(&model["inputSchema"]["properties"][field]["enum"], value) {
                    return Err(format!("Unsupported Studio {field}"));
                }
            }
        }
    }
    if task == "image" && (request.first_frame.is_some() || !request.timed_keyframes.is_empty()) {
        return Err("First frames and timed keyframes require video generation".into());
    }
    if keyframe_model && !request.media_refs.is_empty() {
        return Err("This keyframe video model cannot attach required named image references; retain them with FLUX 3.1 Omni".into());
    }
    if task == "image" && request.media_refs.len() > 10 {
        return Err("Studio MCP image generation accepts at most ten image references".into());
    }
    if omni && request.media_refs.len() + usize::from(request.first_frame.is_some()) > 8 {
        return Err("FLUX 3.1 Omni accepts at most eight attached references including its separate start frame".into());
    }
    let mut aliases = HashSet::new();
    for reference in &request.media_refs {
        if !valid_alias(&reference.name, 1) {
            return Err("Reference aliases require lowercase letters, digits, underscores or hyphens, start with a letter or digit, and fit the model's alias length".into());
        }
        if !aliases.insert(reference.name.as_str()) {
            return Err("Reference aliases must be unique".into());
        }
    }
    for name in mentions(&request.prompt) {
        let name = name.to_ascii_lowercase();
        if !omni {
            return Err("Uncompiled reference mention in Studio MCP prompt; prepare the effective prompt again".into());
        }
        if !valid_alias(&name, 1) || !aliases.contains(name.as_str()) {
            return Err("Video reference mention has no attached image with a valid alias".into());
        }
    }
    if !request.timed_keyframes.is_empty() {
        if !keyframe_model {
            return Err("Timed keyframes require FLUX 3 or FLUX 3 Max keyframe video".into());
        }
        if request.first_frame.is_none() {
            return Err("Timed keyframes require the reviewed first frame at zero seconds".into());
        }
        if request.timed_keyframes.len() + 1 > 10 {
            return Err("At most ten keyframes including the first frame are allowed".into());
        }
        let mut previous = 0.;
        for frame in &request.timed_keyframes {
            if !frame.seconds.is_finite()
                || frame.seconds <= previous
                || frame.seconds > f64::from(request.seconds)
            {
                return Err("Timed keyframe seconds must be finite, increase after zero and fit the video duration".into());
            }
            previous = frame.seconds;
        }
    }
    let mode = if request.first_frame.is_some() {
        "i2v"
    } else {
        "t2v"
    };
    let schema = if keyframe_model {
        if !contains(&model["limits"]["modes"], mode) {
            return Err("The selected Studio MCP model does not advertise this video mode".into());
        }
        model["inputSchema"]["oneOf"]
            .as_array()
            .and_then(|schemas| {
                schemas
                    .iter()
                    .find(|schema| schema["properties"]["mode"]["const"] == mode)
            })
            .ok_or("The selected Studio MCP video mode has no verified input schema")?
    } else {
        &model["inputSchema"]
    };
    if !contains(
        &schema["properties"]["aspect_ratio"]["enum"],
        &request.aspect_ratio,
    ) {
        return Err("Select an advertised Studio MCP aspect ratio".into());
    }
    let resolutions = if task == "image" {
        &model["limits"]["resolutions"]
    } else if omni {
        &schema["properties"]["resolution"]["enum"]
    } else if mode == "i2v" {
        &model["limits"]["resolutions"]["i2v"][if request.timed_keyframes.is_empty() {
            "startAndEndFrames"
        } else {
            "timedOrThreePlusFrames"
        }]
    } else {
        &model["limits"]["resolutions"][mode]
    };
    if !contains(resolutions, &request.resolution) {
        return Err(
            "Select an advertised Studio MCP resolution for this model and video mode".into(),
        );
    }
    if task == "video" {
        let durations = if omni {
            &model["limits"]["durationSeconds"]
        } else {
            &model["limits"]["durationSeconds"][mode]
        };
        let minimum = durations["min"]
            .as_u64()
            .ok_or("No verified minimum video duration")?;
        let maximum = durations["max"]
            .as_u64()
            .ok_or("No verified maximum video duration")?;
        if u64::from(request.seconds) < minimum || u64::from(request.seconds) > maximum {
            return Err(
                "Video duration must fit the advertised whole-second duration bounds".into(),
            );
        }
    }
    let sources = bound_sources(request, bindings)?;
    if omni && request.first_frame.is_some() && !request.media_refs.is_empty() {
        return Err(OMNI_START_FRAME_CONFLICT.into());
    }
    let source = |reference: &ReferenceInput| {
        sources
            .get(reference.asset_id.as_str())
            .cloned()
            .ok_or_else(|| {
                "Required reviewed reference has no exact Studio MCP binding".to_string()
            })
    };
    let mut input = json!({
        "prompt":request.prompt,
        "aspect_ratio":request.aspect_ratio,
        "resolution":request.resolution,
    });
    if task == "image" {
        input["quality"] = json!("fast");
        if !request.media_refs.is_empty() {
            input["images"] = request
                .media_refs
                .iter()
                .map(source)
                .collect::<Result<Vec<_>, _>>()?
                .into();
        }
    } else {
        input["duration"] = request.seconds.into();
        if omni {
            let options = request.studio_options.as_ref();
            input["generation_mode"] = json!(options
                .and_then(|o| o.generation_mode.as_deref())
                .unwrap_or("fast"));
            input["prompt_upsampling"] = json!(options
                .and_then(|o| o.prompt_upsampling.as_deref())
                .unwrap_or("argon"));
            if !request.media_refs.is_empty() {
                input["references"] = request.media_refs.iter().map(|reference| {
                    Ok(json!({"type":reference.kind.label().to_ascii_lowercase(), "source":source(reference)?, "name":reference.name}))
                }).collect::<Result<Vec<Value>, String>>()?.into();
            }
            if let Some(first) = &request.first_frame {
                input["start_frame"] = source(first)?.into();
            }
        } else {
            input["mode"] = mode.into();
            input["generate_audio"] = request
                .studio_options
                .as_ref()
                .and_then(|o| o.generate_audio)
                .unwrap_or(true)
                .into();
            if let Some(first) = &request.first_frame {
                input["keyframes"] = if request.timed_keyframes.is_empty() {
                    json!([source(first)?])
                } else {
                    let mut frames = vec![json!([0, source(first)?])];
                    for frame in &request.timed_keyframes {
                        frames.push(json!([frame.seconds, source(&frame.image)?]));
                    }
                    frames.into()
                };
            }
        }
    }
    Ok(
        json!({"task":task, "model":request.model, "operationId":request.submission_id, "waitSeconds":0, "input":input}),
    )
}

fn catalog_data() -> &'static Value {
    static CATALOG: OnceLock<Value> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../contrib/bfl-studio-mcp-models.json"))
            .expect("the authenticated Studio MCP catalogue snapshot must be valid JSON")
    })
}

fn contains(values: &Value, expected: &str) -> bool {
    values
        .as_array()
        .is_some_and(|values| values.iter().any(|value| value.as_str() == Some(expected)))
}

fn valid_uuid(value: &str) -> bool {
    value.len() == 36
        && [8, 13, 18, 23]
            .into_iter()
            .all(|at| value.as_bytes()[at] == b'-')
        && uuid::Uuid::parse_str(value).is_ok()
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn valid_alias(value: &str, minimum: usize) -> bool {
    (minimum..=32).contains(&value.len())
        && value
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
        })
}

fn mentions(prompt: &str) -> impl Iterator<Item = &str> {
    prompt.char_indices().filter_map(move |(at, character)| {
        if character != '@'
            || prompt[..at].chars().next_back().is_some_and(|previous| {
                previous.is_alphanumeric() || previous == '_' || previous == '-'
            })
        {
            return None;
        }
        let tail = &prompt[at + 1..];
        let end = tail
            .char_indices()
            .find(|(_, character)| {
                !character.is_alphanumeric() && *character != '_' && *character != '-'
            })
            .map_or(tail.len(), |(at, _)| at);
        (end > 0).then_some(&tail[..end])
    })
}

fn bound_sources<'a>(
    request: &Request,
    bindings: &'a [MediaBinding],
) -> Result<HashMap<&'a str, String>, String> {
    let mut required = HashMap::new();
    for reference in request
        .media_refs
        .iter()
        .chain(request.first_frame.iter())
        .chain(request.timed_keyframes.iter().map(|frame| &frame.image))
    {
        if reference.asset_id.is_empty() {
            return Err("Every reviewed reference requires a local asset identity".into());
        }
        let sha256 = reference
            .sha256
            .as_deref()
            .ok_or("Every required reference needs a frozen SHA-256 before MCP binding")?;
        if !valid_sha256(sha256) {
            return Err("The frozen reference SHA-256 must be 64 lowercase hex characters".into());
        }
        if required
            .insert(reference.asset_id.as_str(), sha256)
            .is_some_and(|prior| prior != sha256)
        {
            return Err("The same reviewed asset has conflicting frozen hashes".into());
        }
    }
    let mut sources = HashMap::new();
    for binding in bindings {
        if sources.contains_key(binding.asset_id.as_str()) {
            return Err("Duplicate Studio MCP media binding for a reviewed asset".into());
        }
        let sha256 = required
            .get(binding.asset_id.as_str())
            .ok_or("Extra Studio MCP media binding is not part of the reviewed request")?;
        if !valid_sha256(&binding.sha256) || *sha256 != binding.sha256 {
            return Err(
                "Studio MCP media binding hash differs from the frozen reviewed image".into(),
            );
        }
        if !valid_uuid(&binding.remote_asset_id) {
            return Err("Studio MCP media bindings require bare Library asset UUIDs".into());
        }
        sources.insert(
            binding.asset_id.as_str(),
            format!("asset:{}", binding.remote_asset_id.to_ascii_lowercase()),
        );
    }
    if sources.len() != required.len() {
        return Err("Required reviewed reference has no exact Studio MCP binding".into());
    }
    Ok(sources)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::Request, inputs::ReferenceInput, model::Kind};
    use serde_json::json;

    const OPERATION: &str = "16aba644-8e48-4c75-b6b0-2e8222f909af";
    const REMOTE: &str = "30a1d001-b3b2-4c2e-9b90-27142e0b734c";
    const OTHER_REMOTE: &str = "5b598d7c-bbb9-4daa-8643-4cf559b0ac46";
    const SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn request(model: &str) -> Request {
        Request {
            kind: if model.contains("image") {
                Kind::Image
            } else {
                Kind::Video
            },
            model: model.into(),
            prompt: "A lamp flickers beside the window.".into(),
            submission_id: OPERATION.into(),
            aspect_ratio: "16:9".into(),
            resolution: if model.contains("image") { "1k" } else { "hd" }.into(),
            seconds: 5,
            ..Default::default()
        }
    }

    fn reference(id: &str, name: &str) -> ReferenceInput {
        ReferenceInput {
            kind: Kind::Image,
            asset_id: id.into(),
            concept_id: None,
            role: "Reviewed image".into(),
            name: name.into(),
            path: format!("assets/{id}.png").into(),
            sha256: Some(SHA.into()),
            remote_asset_id: None,
            ai_generated: false,
        }
    }

    fn binding(id: &str, remote: &str) -> MediaBinding {
        MediaBinding {
            asset_id: id.into(),
            sha256: SHA.into(),
            remote_asset_id: remote.into(),
        }
    }

    #[test]
    fn omni_binds_genuine_audio_and_video_without_relabeling_or_losing_controls() {
        let mut request = request("flux-3-omni");
        request.prompt = "Follow @dialogue with the motion in @action.".into();
        let mut audio = reference("audio", "dialogue");
        audio.kind = Kind::Audio;
        let mut video = reference("video", "action");
        video.kind = Kind::Video;
        request.media_refs = vec![audio, video];
        request.studio_options = Some(crate::model::StudioOptions {
            generation_mode: Some("quality".into()),
            prompt_upsampling: Some("none".into()),
            ..Default::default()
        });
        let bindings = [binding("audio", REMOTE), binding("video", OTHER_REMOTE)];
        let call = build_request(&request, &bindings).unwrap();
        assert_eq!(call["operationId"], OPERATION);
        assert_eq!(call["input"]["references"][0]["type"], "audio");
        assert_eq!(call["input"]["references"][1]["type"], "video");
        assert_eq!(call["input"]["generation_mode"], "quality");
        assert_eq!(call["input"]["prompt_upsampling"], "none");
        assert_error(&request, &bindings[..1], "binding");
        request.media_refs[0].kind = Kind::Text;
        assert_error(&request, &bindings, "must be images");
        request.media_refs[0].kind = Kind::Audio;
        request.model = "flux-3-video".into();
        assert_error(&request, &bindings, "omni");
        request.model = "flux-3-1-image".into();
        request.kind = Kind::Image;
        assert_error(&request, &bindings, "omni");
    }

    #[test]
    fn saved_studio_controls_and_first_frame_kinds_fail_closed() {
        let mut request = request("flux-3-omni");
        request.studio_options = Some(crate::model::StudioOptions {
            prompt_upsampling: Some("unknown".into()),
            ..Default::default()
        });
        assert_error(&request, &[], "upsampling");
        request.studio_options = Some(crate::model::StudioOptions {
            generate_audio: Some(false),
            ..Default::default()
        });
        assert_error(&request, &[], "controls");
        request.model = "flux-3-video".into();
        assert_eq!(
            build_request(&request, &[]).unwrap()["input"]["generate_audio"],
            false
        );
        let mut frame = reference("audio", "start-frame");
        frame.kind = Kind::Audio;
        request.first_frame = Some(frame);
        assert_error(&request, &[binding("audio", REMOTE)], "must be images");
    }

    fn assert_error(request: &Request, bindings: &[MediaBinding], fragment: &str) {
        let error = build_request(request, bindings).expect_err("request must be rejected");
        assert!(
            error.to_ascii_lowercase().contains(fragment),
            "{error:?} must mention {fragment:?}"
        );
    }

    #[test]
    fn image_request_preserves_compiled_prompt_and_exact_positional_library_images() {
        let mut request = request("flux-3-1-image");
        request.prompt = "  The person from image 1 stands beside image 2.\n".into();
        request.media_refs = vec![
            reference("person", "young-klaus"),
            reference("room", "room"),
        ];
        let result = build_request(
            &request,
            &[binding("room", OTHER_REMOTE), binding("person", REMOTE)],
        )
        .unwrap();
        assert_eq!(
            result,
            json!({
                "task":"image", "model":"flux-3-1-image", "operationId":OPERATION, "waitSeconds":0,
                "input":{
                    "prompt":"  The person from image 1 stands beside image 2.\n",
                    "aspect_ratio":"16:9", "resolution":"1k", "quality":"fast",
                    "images":["asset:30a1d001-b3b2-4c2e-9b90-27142e0b734c","asset:5b598d7c-bbb9-4daa-8643-4cf559b0ac46"]
                }
            })
        );
    }

    #[test]
    fn omni_rejects_combined_start_frame_and_required_references_without_dropping_inputs() {
        let mut request = request("flux-3-omni");
        request.media_refs.push(reference("person", "person"));
        request.first_frame = Some(reference("frame", "start-frame"));
        let original = serde_json::to_value(&request).unwrap();
        assert_error(
            &request,
            &[binding("person", REMOTE), binding("frame", OTHER_REMOTE)],
            "start frame",
        );
        assert_eq!(serde_json::to_value(&request).unwrap(), original);
        request.media_refs.clear();
        let call = build_request(&request, &[binding("frame", OTHER_REMOTE)]).unwrap();
        assert_eq!(
            call["input"]["start_frame"],
            format!("asset:{OTHER_REMOTE}")
        );
        assert!(call["input"].get("references").is_none());
    }

    #[test]
    fn omni_keeps_named_references_with_the_exact_selected_variant() {
        let mut request = request("flux-3-omni");
        request.prompt = "@young-klaus turns toward the lamp.\n".into();
        request.media_refs.push(reference("person", "young-klaus"));
        request.resolution = "qhd".into();
        let result = build_request(&request, &[binding("person", REMOTE)]).unwrap();
        assert_eq!(
            result["input"],
            json!({
                "prompt":"@young-klaus turns toward the lamp.\n", "duration":5,
                "aspect_ratio":"16:9", "resolution":"qhd", "generation_mode":"fast",
                "prompt_upsampling":"argon",
                "references":[{"type":"image","source":"asset:30a1d001-b3b2-4c2e-9b90-27142e0b734c","name":"young-klaus"}]
            })
        );
    }

    #[test]
    fn keyframe_models_emit_timed_tuples_and_preserve_native_audio() {
        for model in ["flux-3-video", "flux-3-max"] {
            let mut request = request(model);
            request.first_frame = Some(reference("frame", "start-frame"));
            request.timed_keyframes.push(crate::inputs::TimedKeyframe {
                seconds: 4.5,
                image: reference("end", "end-frame"),
            });
            request.resolution = "qhd".into();
            let result = build_request(
                &request,
                &[binding("frame", REMOTE), binding("end", OTHER_REMOTE)],
            )
            .unwrap();
            assert_eq!(
                result["input"]["keyframes"],
                json!([
                    [0, "asset:30a1d001-b3b2-4c2e-9b90-27142e0b734c"],
                    [4.5, "asset:5b598d7c-bbb9-4daa-8643-4cf559b0ac46"]
                ])
            );
            assert_eq!(result["input"]["mode"], "i2v");
            assert_eq!(result["input"]["generate_audio"], true);
        }
    }

    #[test]
    fn text_and_first_frame_modes_use_the_advertised_resolution_limits() {
        for model in ["flux-3-video", "flux-3-max"] {
            let request = request(model);
            let result = build_request(&request, &[]).unwrap();
            assert_eq!(result["input"]["mode"], "t2v");
            assert!(result["input"].get("keyframes").is_none());
            let mut request = request.clone();
            request.first_frame = Some(reference("frame", "start-frame"));
            let result = build_request(&request, &[binding("frame", REMOTE)]).unwrap();
            assert_eq!(
                result["input"]["keyframes"],
                json!(["asset:30a1d001-b3b2-4c2e-9b90-27142e0b734c"])
            );
            request.resolution = "qhd".into();
            if model == "flux-3-max" {
                assert_error(&request, &[binding("frame", REMOTE)], "resolution");
            } else {
                assert!(build_request(&request, &[binding("frame", REMOTE)]).is_ok());
            }
        }
    }

    #[test]
    fn every_required_reference_needs_a_frozen_exact_hash_binding() {
        let mut request = request("flux-3-1-image");
        request.media_refs.push(reference("person", "person"));
        assert_error(&request, &[], "binding");
        let mut stale = binding("person", REMOTE);
        stale.sha256 = "0".repeat(64);
        assert_error(&request, &[stale], "hash");
        request.media_refs[0].sha256 = None;
        assert_error(&request, &[binding("person", REMOTE)], "frozen");
        request.media_refs[0].sha256 = Some("not-a-digest".into());
        assert_error(&request, &[binding("person", REMOTE)], "sha");
    }

    #[test]
    fn duplicate_extra_and_conflicting_bindings_are_rejected() {
        let mut request = request("flux-3-omni");
        request.media_refs.push(reference("person", "person"));
        assert_error(
            &request,
            &[binding("person", REMOTE), binding("person", REMOTE)],
            "duplicate",
        );
        assert_error(
            &request,
            &[binding("person", REMOTE), binding("extra", OTHER_REMOTE)],
            "extra",
        );
        let mut frame = reference("person", "start-frame");
        frame.sha256 = Some("0".repeat(64));
        request.first_frame = Some(frame);
        assert_error(&request, &[binding("person", REMOTE)], "hash");
    }

    #[test]
    fn historical_remote_ids_cannot_override_current_hash_bound_media() {
        let mut request = request("flux-3-1-image");
        let mut image = reference("person", "person");
        image.remote_asset_id = Some(OTHER_REMOTE.into());
        request.media_refs.push(image);
        let result = build_request(&request, &[binding("person", REMOTE)]).unwrap();
        assert_eq!(
            result["input"]["images"][0],
            "asset:30a1d001-b3b2-4c2e-9b90-27142e0b734c"
        );
    }

    #[test]
    fn submission_and_remote_ids_require_canonical_uuid_syntax() {
        let mut request = request("flux-3-1-image");
        for invalid in [
            "",
            "../request",
            "16aba6448e484c75b6b02e8222f909af",
            "https://example.test/token",
        ] {
            request.submission_id = invalid.into();
            assert_error(&request, &[], "uuid");
        }
        request.submission_id = OPERATION.into();
        request.media_refs.push(reference("person", "person"));
        for invalid in [
            "",
            "asset:30a1d001-b3b2-4c2e-9b90-27142e0b734c",
            "https://example.test/secret",
        ] {
            assert_error(&request, &[binding("person", invalid)], "uuid");
        }
    }

    #[test]
    fn named_references_require_unique_valid_aliases_and_omni_mentions_must_resolve() {
        let mut request = request("flux-3-omni");
        request.media_refs.push(reference("person", "person"));
        let bindings = [binding("person", REMOTE)];
        request.prompt = "@missing turns around".into();
        assert_error(&request, &bindings, "attached");
        request.prompt = "@PERSON turns around".into();
        assert!(build_request(&request, &bindings).is_ok());
        request.prompt = "person@example.test is ordinary text".into();
        assert!(build_request(&request, &bindings).is_ok());
        for invalid in [
            "",
            "Person",
            "-person",
            "two words",
            "person!",
            "abcdefghijklmnopqrstuvwxyz1234567",
        ] {
            request.media_refs[0].name = invalid.into();
            assert_error(&request, &bindings, "alias");
        }
        request.media_refs[0].name = "person".into();
        request.media_refs.push(reference("room", "person"));
        assert_error(
            &request,
            &[binding("person", REMOTE), binding("room", OTHER_REMOTE)],
            "unique",
        );
    }

    #[test]
    fn omni_alias_length_matches_the_mcp_schema_instead_of_the_retired_http_composer() {
        let mut request = request("flux-3-omni");
        request.media_refs.push(reference("person", "p"));
        request.prompt = "@p turns around".into();
        assert_eq!(
            build_request(&request, &[binding("person", REMOTE)]).unwrap()["input"]["references"]
                [0]["name"],
            "p"
        );
    }

    #[test]
    fn images_and_keyframe_video_reject_uncompiled_mentions() {
        for model in ["flux-3-1-image", "flux-3-video", "flux-3-max"] {
            let mut request = request(model);
            request.prompt = "@person looks out the window".into();
            assert_error(&request, &[], "mention");
        }
    }

    #[test]
    fn keyframe_models_cannot_silently_omit_named_required_images() {
        for model in ["flux-3-video", "flux-3-max"] {
            let mut request = request(model);
            request.first_frame = Some(reference("frame", "start-frame"));
            request.media_refs.push(reference("person", "person"));
            assert_error(
                &request,
                &[binding("frame", REMOTE), binding("person", OTHER_REMOTE)],
                "required",
            );
        }
    }

    #[test]
    fn references_and_separate_omni_start_frames_respect_combined_caps() {
        let mut image_request = request("flux-3-1-image");
        let mut bindings = vec![];
        for index in 0..11 {
            let id = format!("image-{index}");
            image_request.media_refs.push(reference(&id, &id));
            bindings.push(binding(&id, REMOTE));
        }
        assert_error(&image_request, &bindings, "ten");
        image_request.media_refs.pop();
        bindings.pop();
        assert!(build_request(&image_request, &bindings).is_ok());
        let mut omni_request = request("flux-3-omni");
        omni_request.media_refs = image_request.media_refs[..8].to_vec();
        assert!(build_request(&omni_request, &bindings[..8]).is_ok());
        omni_request.first_frame = Some(reference("frame", "start-frame"));
        let mut omni_bindings = bindings[..8].to_vec();
        omni_bindings.push(binding("frame", OTHER_REMOTE));
        assert_error(&omni_request, &omni_bindings, "eight");
    }

    #[test]
    fn timed_keyframes_require_first_frame_supported_model_order_duration_and_count() {
        let mut request = request("flux-3-video");
        request.timed_keyframes.push(crate::inputs::TimedKeyframe {
            seconds: 4.,
            image: reference("end", "end-frame"),
        });
        let bindings = [binding("frame", REMOTE), binding("end", OTHER_REMOTE)];
        assert_error(&request, &bindings[1..], "first frame");
        request.first_frame = Some(reference("frame", "start-frame"));
        for invalid in [0., -1., 6., f64::NAN, f64::INFINITY] {
            request.timed_keyframes[0].seconds = invalid;
            assert_error(&request, &bindings, "seconds");
        }
        request.timed_keyframes[0].seconds = 4.;
        request
            .timed_keyframes
            .push(request.timed_keyframes[0].clone());
        assert_error(&request, &bindings, "seconds");
        request.timed_keyframes = (1..=10)
            .map(|index| crate::inputs::TimedKeyframe {
                seconds: index as f64 / 2.,
                image: reference("end", "end-frame"),
            })
            .collect();
        assert_error(&request, &bindings, "ten");
        request.timed_keyframes.truncate(9);
        assert!(build_request(&request, &bindings).is_ok());
        request.model = "flux-3-omni".into();
        assert_error(&request, &bindings, "timed");
        request.model = "flux-3-1-image".into();
        request.kind = Kind::Image;
        assert_error(&request, &bindings, "video");
    }

    #[test]
    fn unknown_models_kind_mismatches_and_character_sheet_are_explicitly_unsupported() {
        let mut request = request("flux-3-1-image");
        request.model = "invented-model".into();
        assert_error(&request, &[], "model");
        request.model = "flux-3-omni".into();
        assert_error(&request, &[], "kind");
        request.kind = Kind::Audio;
        assert_error(&request, &[], "image or video");
        request.kind = Kind::Image;
        request.model = "character-sheet-v1".into();
        request.character_sheet = Some(Default::default());
        assert_error(&request, &[], "character sheet");
    }

    #[test]
    fn raw_legacy_references_are_rejected_instead_of_ignored() {
        let mut request = request("flux-3-1-image");
        request.reference = Some("assets/raw.png".into());
        assert_error(&request, &[], "reviewed");
        request.reference = None;
        request.anchor_asset_id = Some(REMOTE.into());
        assert_error(&request, &[], "reviewed");
    }

    #[test]
    fn conservative_advertised_duration_prompt_and_resolution_limits_are_enforced() {
        for model in ["flux-3-omni", "flux-3-video", "flux-3-max"] {
            let mut request = request(model);
            for invalid in [0, 3, 4, 21] {
                request.seconds = invalid;
                assert_error(&request, &[], "duration");
            }
            request.seconds = 5;
            request.resolution = "2k".into();
            assert_error(&request, &[], "resolution");
            request.resolution = "hd".into();
            request.aspect_ratio = "3:2".into();
            assert_error(&request, &[], "aspect");
        }
        let mut request = request("flux-3-1-image");
        request.resolution = "1.5k".into();
        request.aspect_ratio = "7:5".into();
        request.prompt = "x".repeat(4096);
        assert!(build_request(&request, &[]).is_ok());
        request.prompt.push('x');
        assert_error(&request, &[], "prompt");
        request.prompt = " \n ".into();
        assert_error(&request, &[], "prompt");
        request.prompt = "A lamp".into();
        request.resolution = "invented".into();
        assert_error(&request, &[], "resolution");
    }

    #[test]
    fn advertised_image_models_use_the_catalogue_and_omit_empty_reference_arrays() {
        for model in ["flux-3-1-image", "flux-3-image", "flux-3-image-klein"] {
            let result = build_request(&request(model), &[]).unwrap();
            assert_eq!(result["model"], model);
            assert!(result["input"].get("images").is_none());
        }
        let catalog = catalog();
        assert_eq!(catalog["models"].as_array().unwrap().len(), 6);
        assert!(catalog["tools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|tool| tool["tool"] != "character-sheet"));
    }

    #[test]
    fn receipt_parser_retains_only_uuid_identity_normalized_state_and_output_ids() {
        let receipt = parse_receipt(&json!({
            "request_id":REMOTE, "state":"ready", "output_ids":[OTHER_REMOTE],
            "download_url":"https://example.test/signed?token=secret", "raw_response":{"cookie":"secret"}
        })).unwrap();
        assert_eq!(
            serde_json::to_value(receipt).unwrap(),
            json!({"request_id":REMOTE,"state":"completed","output_ids":[OTHER_REMOTE]})
        );
        for (raw, normalized) in [
            ("queued", "queued"),
            ("pending", "queued"),
            ("running", "running"),
            ("processing", "running"),
            ("completed", "completed"),
            ("failed", "failed"),
            ("error", "failed"),
            ("moderated", "failed"),
            ("rejected", "failed"),
            ("submission_unknown", "submission_unknown"),
            ("unknown", "submission_unknown"),
            ("cancelled", "cancelled"),
            ("canceled", "cancelled"),
        ] {
            assert_eq!(
                parse_receipt(
                    &json!({"request_id":REMOTE,"state":raw,"output_ids":[OTHER_REMOTE]})
                )
                .unwrap()
                .state,
                normalized
            );
        }
    }

    #[test]
    fn receipts_reject_ambiguous_states_invalid_ids_duplicate_outputs_and_empty_completion() {
        for value in [
            json!({"request_id":REMOTE,"output_ids":[]}),
            json!({"request_id":REMOTE,"state":"unrecognized","output_ids":[]}),
            json!({"request_id":"https://example.test/secret","state":"queued","output_ids":[]}),
            json!({"request_id":REMOTE,"state":"completed","output_ids":[]}),
            json!({"request_id":REMOTE,"state":"ready","output_ids":["not-a-uuid"]}),
            json!({"request_id":REMOTE,"state":"completed","output_ids":[OTHER_REMOTE,OTHER_REMOTE]}),
            json!({"request_id":REMOTE,"state":"queued","output_ids":"invalid"}),
        ] {
            assert!(parse_receipt(&value).is_err());
        }
        assert!(
            parse_receipt(&json!({"request_id":REMOTE,"state":"queued"}))
                .unwrap()
                .output_ids
                .is_empty()
        );
    }

    #[test]
    fn only_unknown_acceptance_can_omit_the_provider_request_id() {
        for request_id in [Value::Null, json!(REMOTE)] {
            let receipt = parse_receipt(
                &json!({"request_id":request_id,"state":"submission_unknown","output_ids":[]}),
            )
            .unwrap();
            assert_eq!(receipt.state, "submission_unknown");
            assert!(receipt.output_ids.is_empty());
        }
        assert!(parse_receipt(&json!({"state":"submission_unknown"}))
            .unwrap()
            .request_id
            .is_none());
        for state in ["queued", "running", "completed", "failed", "cancelled"] {
            assert!(parse_receipt(&json!({"state":state,"output_ids":[OTHER_REMOTE]})).is_err());
        }
        assert!(
            parse_receipt(&json!({"state":"submission_unknown","output_ids":[OTHER_REMOTE]}))
                .is_err()
        );
    }
}
