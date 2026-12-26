use crate::model::{Asset, ConceptKind, DesignRole, Kind, Node, Project};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Serialize, Deserialize)]
pub struct ReferenceInput {
    #[serde(default, skip_serializing_if = "is_image")]
    pub kind: Kind,
    pub asset_id: String,
    pub concept_id: Option<String>,
    pub role: String,
    pub name: String,
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_asset_id: Option<String>,
    #[serde(default)]
    pub ai_generated: bool,
}
fn is_image(kind: &Kind) -> bool {
    *kind == Kind::Image
}

fn contributes_direction(node: &Node) -> bool {
    node.concept_kind.is_none()
        && !matches!(
            node.design_role,
            Some(DesignRole::Generator | DesignRole::Output)
        )
}
#[cfg(test)]
#[path = "inputs_typed_tests.rs"]
mod typed_tests;
#[derive(Clone, Serialize, Deserialize)]
pub struct TimedKeyframe {
    pub seconds: f64,
    pub image: ReferenceInput,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct ConceptSnapshot {
    pub id: String,
    pub title: String,
    pub category: ConceptKind,
    pub description: String,
    pub references: Vec<String>,
    #[serde(default)]
    pub handle: String,
    #[serde(default)]
    pub reference_consent: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct GraphInputSnapshot {
    pub id: String,
    pub title: String,
    pub description: String,
    pub references: Vec<String>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct CompiledInputs {
    pub authored_prompt: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub camera: String,
    pub effective_prompt: String,
    pub concepts: Vec<ConceptSnapshot>,
    pub references: Vec<ReferenceInput>,
    pub first_frame: Option<ReferenceInput>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub timed_keyframes: Vec<TimedKeyframe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boundary: Option<crate::continuity::BoundaryReference>,
    pub notes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub graph_inputs: Vec<GraphInputSnapshot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub library_bindings: Vec<crate::bfl::LibraryBinding>,
}

pub(crate) fn reference(
    asset: &Asset,
    node: Option<&Node>,
    name: String,
    role: &str,
) -> Result<ReferenceInput, String> {
    if asset.kind == Kind::Text || !Path::new(&asset.path).is_file() {
        return Err(format!(
            "{} needs a downloaded {}. Generate or import it before review.",
            node.map_or(asset.name.as_str(), |n| n.title.as_str()),
            if asset.kind == Kind::Image {
                "image"
            } else {
                "media reference"
            }
        ));
    }
    let binding = node.and_then(|node| {
        node.bfl_library
            .iter()
            .rev()
            .find(|binding| binding.status == "mcp_bound" && binding.variant_asset_id == asset.id)
    });
    Ok(ReferenceInput {
        kind: asset.kind.clone(),
        asset_id: asset.id.clone(),
        concept_id: node
            .filter(|n| n.concept_kind.is_some())
            .map(|n| n.id.clone()),
        role: role.into(),
        name,
        path: PathBuf::from(&asset.path),
        sha256: asset
            .sha256
            .clone()
            .or_else(|| asset.frame_provenance.as_ref().map(|p| p.sha256.clone()))
            .or_else(|| binding.map(|binding| binding.sha256.clone())),
        remote_asset_id: binding
            .and_then(|binding| binding.asset_id.clone())
            .or_else(|| {
                (asset.backend == crate::model::Backend::BflStudio
                    && asset.origin == crate::bfl::BASE)
                    .then(|| asset.remote_asset_id.clone())
                    .flatten()
            }),
        ai_generated: asset.backend == crate::model::Backend::BflStudio
            && asset.origin == crate::bfl::BASE
            && asset.remote_asset_id.is_some(),
    })
}

pub fn compile(
    project: &Project,
    shot_id: Option<&str>,
    node_id: Option<&str>,
    kind: &Kind,
    model: &str,
    prompt: &str,
) -> Result<CompiledInputs, String> {
    compile_with_variants(
        project,
        shot_id,
        node_id,
        kind,
        model,
        prompt,
        &BTreeMap::new(),
    )
}

pub fn compile_with_variants(
    project: &Project,
    shot_id: Option<&str>,
    node_id: Option<&str>,
    kind: &Kind,
    model: &str,
    prompt: &str,
    variants: &BTreeMap<String, String>,
) -> Result<CompiledInputs, String> {
    compile_with_options(
        project,
        shot_id,
        node_id,
        kind,
        model,
        prompt,
        CompileOptions {
            variants,
            camera: None,
        },
    )
}

pub struct CompileOptions<'a> {
    pub variants: &'a BTreeMap<String, String>,
    /// None inherits the saved shot; Some("") clears it for this request only.
    pub camera: Option<&'a str>,
}

pub fn compile_with_options(
    project: &Project,
    shot_id: Option<&str>,
    node_id: Option<&str>,
    kind: &Kind,
    model: &str,
    prompt: &str,
    options: CompileOptions<'_>,
) -> Result<CompiledInputs, String> {
    let shot = shot_id
        .map(|id| {
            project
                .shots
                .iter()
                .find(|s| s.id == id)
                .ok_or("The target shot no longer exists. Prepare this request again.")
        })
        .transpose()?;
    let camera = if *kind == Kind::Video {
        options
            .camera
            .unwrap_or_else(|| shot.map_or("", |s| s.camera.as_str()))
    } else {
        if options.camera.is_some() {
            return Err("Camera direction is only supported for video generation".into());
        }
        ""
    };
    if camera.chars().count() > 500 {
        return Err("Camera direction exceeds 500 characters".into());
    }
    let mut result = CompiledInputs {
        authored_prompt: prompt.into(),
        camera: camera.into(),
        effective_prompt: if camera.trim().is_empty() {
            prompt.into()
        } else {
            format!("{prompt}\n\nCamera: {}", camera.trim())
        },
        ..Default::default()
    };
    let variants = options.variants;
    let mut concepts = shot.map_or_else(Vec::new, |s| project.concepts_for_shot(&s.id));
    let upstream_node_id = node_id.or_else(|| {
        shot.and_then(|shot| {
            project
                .nodes
                .iter()
                .find(|node| node.shot_id.as_deref() == Some(shot.id.as_str()))
                .map(|node| node.id.as_str())
        })
    });
    let upstream = if let Some(id) = upstream_node_id {
        project.upstream_reference_nodes(id)?
    } else {
        vec![]
    };
    let mut attached: Vec<_> = upstream
        .iter()
        .filter(|n| n.concept_kind.is_none() && !n.reference_name.is_empty())
        .map(|n| n.reference_name.as_str())
        .collect();
    let mut unique = HashSet::new();
    for name in &attached {
        if !crate::mentions::valid_handle(name) || !unique.insert(*name) {
            return Err("Attached reference aliases must be unique valid lowercase handles".into());
        }
    }
    for node in &upstream {
        if node.concept_kind.is_some() && !concepts.iter().any(|n| n.id == node.id) {
            concepts.push(node);
        }
    }
    let mut audio = Vec::new();
    for text in [prompt, camera].into_iter().chain(
        upstream
            .iter()
            .filter(|n| contributes_direction(n))
            .map(|n| n.prompt.as_str()),
    ) {
        for range in crate::mentions::mention_ranges(text) {
            let alias = &text[range.start + 1..range.end];
            if !crate::concept_audio::is_alias(alias) {
                continue;
            }
            if audio.iter().any(|(name, _, _)| *name == alias) {
                continue;
            }
            if attached.contains(&alias) {
                return Err(format!(
                    "The audio alias @{alias} conflicts with an attached media input."
                ));
            }
            if *kind != Kind::Video || model != "flux-3-omni" {
                return Err("Concept audio references require FLUX 3.1 Omni video.".into());
            }
            let (node, asset) = project.concept_audio_reference(alias)?;
            audio.push((alias, node, asset));
            attached.push(alias);
        }
        let mentioned = if attached.is_empty() {
            crate::mentions::referenced(project, text)?
        } else {
            crate::mentions::referenced_with_aliases(project, text, &attached)?
        };
        for node in mentioned {
            if !concepts.iter().any(|n| n.id == node.id) {
                concepts.push(node);
            }
        }
    }
    if *kind == Kind::Image && model == "flux-3-1-image" && concepts.len() > 8 {
        return Err("FLUX 3.1 Image supports at most eight concepts per image. Remove a concept before generation.".into());
    }
    let mut names = HashSet::new();
    let mut directions = Vec::new();
    for node in concepts {
        let category = node
            .concept_kind
            .ok_or("Reference node has no concept category")?;
        let name = crate::mentions::concept_handle(node);
        if !crate::mentions::valid_handle(&name) {
            return Err(format!("{} needs a reference handle using 1-32 lowercase letters, numbers, hyphens or underscores, starting with a letter or number.",node.title));
        }
        if !names.insert(name.clone()) {
            return Err(format!(
                "The reference handle @{name} is ambiguous. Rename one concept's handle."
            ));
        }
        let asset=if let Some(id)=variants.get(&node.id) {
            if !node.reference_asset_ids().contains(&id.as_str()) {return Err(format!("The chosen image variant for {} was removed. Choose another variant.",node.title));}
            project.assets.iter().find(|a|&a.id==id&&a.kind==Kind::Image)
        }else{project.selected_concept_variant(&node.id,shot_id)?}.ok_or_else(||format!("{} needs a selected image variant. Generate or import an image in its design graph.",node.title))?;
        result.concepts.push(ConceptSnapshot {
            id: node.id.clone(),
            title: node.title.clone(),
            category,
            description: node.prompt.clone(),
            references: vec![asset.id.clone()],
            handle: name.clone(),
            reference_consent: node.reference_consent,
        });
        let number = result.references.len() + 1;
        let target = if *kind == Kind::Image {
            format!("image {number}")
        } else {
            format!("@{name}")
        };
        directions.push(match category {
            ConceptKind::Character => format!(
                "{} has the appearance and clothing of the person in {target}.",
                node.title
            ),
            ConceptKind::Prop => format!(
                "{} has the shape and materials shown in {target}.",
                node.title
            ),
            ConceptKind::Location => {
                format!("The setting matches the layout and architecture in {target}.")
            }
            ConceptKind::Style => {
                format!("The lighting, color and image treatment follow {target}.")
            }
            ConceptKind::Moodboard => format!("The mood and visual atmosphere follow {target}."),
        });
        result
            .references
            .push(reference(asset, Some(node), name, category.label())?);
    }
    for node in upstream.into_iter().filter(|n| n.concept_kind.is_none()) {
        let assets = if node.design_role == Some(DesignRole::Generator)
            || node.design_role == Some(DesignRole::Output)
        {
            let id = node.selected_image_id().ok_or_else(|| {
                format!(
                    "Generate {} before using its output as an input.",
                    node.title
                )
            })?;
            if !node.reference_asset_ids().contains(&id) {
                return Err(format!(
                    "The selected output for {} was removed. Select another generated image.",
                    node.title
                ));
            }
            vec![project
                .assets
                .iter()
                .find(|a| a.id == id && a.kind == Kind::Image)
                .ok_or_else(|| {
                    format!(
                        "{} has no valid generated image. Generate it again.",
                        node.title
                    )
                })?]
        } else {
            project.reference_assets_for_node(&node.id)?
        };
        if !node.reference_name.is_empty() && assets.len() != 1 {
            return Err("A named media input must select exactly one reference asset".into());
        }
        result.graph_inputs.push(GraphInputSnapshot {
            id: node.id.clone(),
            title: node.title.clone(),
            description: node.prompt.clone(),
            references: assets.iter().map(|a| a.id.clone()).collect(),
        });
        // A selected output supplies media, not the prompt that generated it.
        if contributes_direction(node) && !node.prompt.trim().is_empty() {
            directions.push(format!("{}: {}", node.title, node.prompt));
        }
        for asset in assets {
            if asset.kind != Kind::Image && (*kind != Kind::Video || model != "flux-3-omni") {
                return Err("Audio and video references require FLUX 3.1 Omni video".into());
            }
            let number = result.references.len() + 1;
            let explicit = !node.reference_name.is_empty();
            let name = if explicit {
                node.reference_name.clone()
            } else {
                let mut name = format!("graph-image-{number}");
                while names.contains(&name) {
                    name.push('x');
                }
                name
            };
            if !names.insert(name.clone()) {
                return Err(format!("The reference handle @{name} is ambiguous"));
            }
            let target = if *kind == Kind::Image {
                format!("image {number}")
            } else {
                format!("@{name}")
            };
            if !explicit {
                directions.push(format!(
                    "Use {target} as the {} input for {}.",
                    if asset.kind == Kind::Image {
                        "visual"
                    } else {
                        asset.kind.label()
                    },
                    node.title
                ));
            }
            result.references.push(reference(
                asset,
                Some(node),
                name,
                if asset.kind == Kind::Image {
                    "Graph image input"
                } else {
                    "Graph media input"
                },
            )?);
        }
    }
    for (alias, node, asset) in audio {
        if !names.insert(alias.to_owned()) {
            return Err(format!("The reference handle @{alias} is ambiguous."));
        }
        result.references.push(reference(
            asset,
            Some(node),
            alias.into(),
            "Audio reference",
        )?);
    }
    if *kind == Kind::Video {
        if let Some(shot) = shot {
            if let Some(boundary) = &shot.continuity {
                result.boundary = Some(boundary.clone());
                validate_boundary(project, shot_id, &result)?;
                if !["flux-3-omni", "flux-3-video", "flux-3-max"].contains(&model) {
                    return Err(
                        "This model does not expose an explicit Studio MCP start-frame control."
                            .into(),
                    );
                }
                let previous = project
                    .shots
                    .iter()
                    .find(|s| s.id == boundary.previous_shot_id)
                    .ok_or("The previous shot is missing")?;
                if previous.video_asset.as_deref() != Some(&boundary.source_asset_id)
                    || crate::continuity::outgoing_frame(
                        previous,
                        &boundary.source_asset_id,
                        &boundary.source_info,
                    )
                    .map_err(|e| e.to_string())?
                        != boundary.source_frame
                {
                    return Err("The previous shot's take or cut changed. Capture its outgoing frame again.".into());
                }
                let asset = project
                    .assets
                    .iter()
                    .find(|a| a.id == boundary.image_asset_id && a.kind == Kind::Image)
                    .ok_or("The selected boundary frame is missing")?;
                result.first_frame = Some(reference(
                    asset,
                    None,
                    "start-frame".into(),
                    "Exact first frame",
                )?);
            } else if shot.use_anchor
                && ["flux-3-omni", "flux-3-video", "flux-3-max"].contains(&model)
            {
                let asset = project
                    .assets
                    .iter()
                    .find(|a| Some(&a.id) == shot.anchor_asset.as_ref() && a.kind == Kind::Image)
                    .ok_or("Generate or select an anchor image first")?;
                result.first_frame = Some(reference(
                    asset,
                    None,
                    "start-frame".into(),
                    "Exact first frame",
                )?);
            }
        }
        if !result.references.is_empty() && model != "flux-3-omni" {
            let required = result
                .references
                .iter()
                .map(|reference| format!("@{}", reference.name))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!("This video model cannot attach the required images directly ({required}). Choose FLUX 3.1 Omni video to retain the linked concept and graph images. A pinned start frame does not replace these references."));
        }
        if model == "flux-3-omni"
            && result.references.len() + usize::from(result.first_frame.is_some()) > 8
        {
            return Err(format!("FLUX 3.1 Omni video supports at most eight references, including graph images and the optional shot anchor/start frame. This request needs {}. Revise the reference plan while retaining all required concept images.",result.references.len()+usize::from(result.first_frame.is_some())));
        }
        if model == "flux-3-omni" && result.first_frame.is_some() && !result.references.is_empty() {
            return Err(crate::studio_mcp::OMNI_START_FRAME_CONFLICT.into());
        }
        if model == "flux-3-omni"
            && result.references.iter().any(|reference| {
                reference.name.is_empty()
                    || reference.name.len() > 32
                    || !reference.name.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-'
                    })
                    || !reference.name.as_bytes()[0].is_ascii_alphanumeric()
            })
        {
            return Err("Studio MCP reference aliases need 1-32 lowercase letters, digits, underscores or hyphens, starting with a letter or digit.".into());
        }
    }
    if result.references.is_empty()
        && result.first_frame.is_none()
        && project
            .prompts
            .iter()
            .any(|source| source.needs_references && source.text.trim() == prompt.trim())
    {
        return Err("This saved prompt requires reference images. Add images to its References stage or attach a concept image before generation.".into());
    }
    if !directions.is_empty() {
        result.effective_prompt.push_str("\n\n");
        result.effective_prompt.push_str(&directions.join(" "));
    }
    if *kind == Kind::Image {
        result.effective_prompt = crate::mentions::image_prompt(
            &result.effective_prompt,
            &result
                .references
                .iter()
                .map(|reference| reference.name.as_str())
                .collect::<Vec<_>>(),
        );
    }
    Ok(result)
}

pub fn validate_boundary(
    project: &Project,
    shot_id: Option<&str>,
    inputs: &CompiledInputs,
) -> Result<(), String> {
    let Some(boundary) = &inputs.boundary else {
        return Ok(());
    };
    let index = project
        .shots
        .iter()
        .position(|s| Some(s.id.as_str()) == shot_id)
        .ok_or("The continuity target was removed. Prepare the shot again.")?;
    let target = &project.shots[index];
    let previous = project.shots[..index]
        .iter()
        .rev()
        .find(|s| s.scene == target.scene)
        .filter(|s| s.id == boundary.previous_shot_id)
        .ok_or(
            "The preceding shot changed after capture. Capture and prepare the current cut again.",
        )?;
    if target.continuity.as_ref() != Some(boundary)
        || previous.video_asset.as_deref() != Some(boundary.source_asset_id.as_str())
        || crate::continuity::outgoing_frame(
            previous,
            &boundary.source_asset_id,
            &boundary.source_info,
        )
        .map_err(|e| e.to_string())?
            != boundary.source_frame
    {
        return Err("The previous take, cut or pinned boundary changed after review. Capture and prepare it again.".into());
    }
    Ok(())
}

pub fn freeze_files(root: &Path, inputs: &mut CompiledInputs) -> Result<(), String> {
    if inputs.references.is_empty()
        && inputs.first_frame.is_none()
        && inputs.timed_keyframes.is_empty()
    {
        return Ok(());
    }
    let assets = root
        .join("assets")
        .canonicalize()
        .map_err(|e| format!("Could not open the workspace asset directory: {e}"))?;
    let mut frozen = inputs.clone();
    for reference in frozen
        .references
        .iter_mut()
        .chain(frozen.first_frame.iter_mut())
        .chain(
            frozen
                .timed_keyframes
                .iter_mut()
                .map(|frame| &mut frame.image),
        )
    {
        let path = reference
            .path
            .canonicalize()
            .map_err(|e| format!("{} is missing or unreadable: {e}", reference.name))?;
        if !path.starts_with(&assets) || !path.is_file() {
            return Err(format!("{} must be local reference media inside this workspace's assets directory. Import it again.",reference.name));
        }
        let metadata = std::fs::metadata(&path)
            .map_err(|e| format!("Could not inspect {}: {e}", reference.name))?;
        if metadata.len() == 0 || metadata.len() > 32 * 1024 * 1024 {
            return Err(format!(
                "{} must be nonempty reference media no larger than 32 MiB.",
                reference.name
            ));
        }
        let extension = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let allowed = match reference.kind {
            Kind::Image => matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "webp"),
            Kind::Video => extension == "mp4",
            Kind::Audio => matches!(extension.as_str(), "mp3" | "wav" | "flac"),
            Kind::Text => false,
        };
        if !allowed {
            return Err(format!("{} has an unsupported reference file type; images must be PNG, JPEG or WebP, video MP4, and audio MP3, WAV or FLAC.", reference.name));
        }
        if reference.kind != Kind::Image {
            validate_media_reference(&path, &reference.kind, &extension)?;
        }
        let digest = sha256_file(&path, &reference.name)?;
        if reference
            .sha256
            .as_ref()
            .is_some_and(|expected| !expected.eq_ignore_ascii_case(&digest))
        {
            return Err(format!(
                "{} changed since it was selected. Select the original media again before review.",
                reference.name
            ));
        }
        reference.path = path;
        reference.sha256 = Some(digest);
    }
    *inputs = frozen;
    Ok(())
}

pub(crate) fn sha256_file(path: &Path, name: &str) -> Result<String, String> {
    let mut file = std::fs::File::open(path)
        .map_err(|e| format!("Could not open {name}: {e}"))?;
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buffer = [0; 65536];
    loop {
        let n = std::io::Read::read(&mut file, &mut buffer)
            .map_err(|e| format!("Could not fingerprint {name}: {e}"))?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
    }
    Ok(hex_digest(digest.finish()))
}

pub(crate) fn sha256_bytes(bytes: &[u8]) -> String {
    hex_digest(ring::digest::digest(&ring::digest::SHA256, bytes))
}

fn hex_digest(digest: ring::digest::Digest) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in digest.as_ref() {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

fn validate_media_reference(path: &Path, kind: &Kind, extension: &str) -> Result<(), String> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-protocol_whitelist",
            "file,pipe",
            "-show_entries",
            "stream=codec_type:format=duration,format_name",
            "-of",
            "json",
            "-i",
        ])
        .arg(path)
        .output()
        .map_err(|e| format!("Could not probe reference media: {e}"))?;
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "Reference media has no readable probe metadata")?;
    let expected = if *kind == Kind::Video {
        "video"
    } else {
        "audio"
    };
    let has_stream = value["streams"].as_array().is_some_and(|streams| {
        streams
            .iter()
            .any(|stream| stream["codec_type"] == expected)
    });
    let duration = value["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok());
    let container = value["format"]["format_name"].as_str().unwrap_or("");
    let correct_container = container.split(',').any(|name| name == extension);
    if !output.status.success()
        || !has_stream
        || !correct_container
        || !duration.is_some_and(|seconds| seconds.is_finite() && seconds > 0.)
    {
        return Err(
            "Reference media must contain its declared audio/video kind and match its file type"
                .into(),
        );
    }
    if *kind == Kind::Video && duration.unwrap() > 20.000001 {
        return Err("Omni video references must be at most 20 seconds".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_is_frozen_separately_and_only_added_to_video_prompts() {
        let (_dir, mut p, _, _) = fixture();
        p.shots[0].camera = "Slow push toward @young-klaus.".into();
        let video = compile(
            &p,
            Some("shot"),
            None,
            &Kind::Video,
            "flux-3-omni",
            "Pass the bread.",
        )
        .unwrap();
        assert_eq!(video.authored_prompt, "Pass the bread.");
        assert_eq!(video.camera, p.shots[0].camera);
        assert_eq!(video.effective_prompt.matches("Camera:").count(), 1);
        assert!(video
            .effective_prompt
            .contains("Camera: Slow push toward @young-klaus."));
        assert!(video.references.iter().any(|r| r.name == "young-klaus"));
        let image = compile(
            &p,
            Some("shot"),
            None,
            &Kind::Image,
            "flux-3-1-image",
            "Pass the bread.",
        )
        .unwrap();
        assert!(image.camera.is_empty());
        assert!(!image.effective_prompt.contains("Camera:"));
        p.shots[0].camera = "Locked wide shot.".into();
        assert_eq!(video.camera, "Slow push toward @young-klaus.");
    }

    #[test]
    fn camera_mentions_require_real_inputs_and_request_override_can_clear_saved_direction() {
        let (_dir, mut p, _, _) = fixture();
        let variants = BTreeMap::new();
        let compile_camera = |p: &Project, camera, kind| {
            compile_with_options(
                p,
                None,
                None,
                &kind,
                "flux-3-omni",
                "Wait.",
                CompileOptions {
                    variants: &variants,
                    camera: Some(camera),
                },
            )
        };
        let input = compile_camera(&p, "Close on @young-klaus.", Kind::Video).unwrap();
        assert_eq!(input.references.len(), 1);
        assert_eq!(input.references[0].asset_id, "face");
        assert!(compile_camera(&p, "Close on @missing.", Kind::Video).is_err());
        let oversized = "x".repeat(501);
        assert!(compile_camera(&p, &oversized, Kind::Video).is_err());
        assert!(compile_camera(&p, "Close.", Kind::Image).is_err());
        p.shots[0].camera = "Slow push.".into();
        let cleared = compile_with_options(
            &p,
            Some("shot"),
            None,
            &Kind::Video,
            "flux-3-omni",
            "Wait.",
            CompileOptions {
                variants: &variants,
                camera: Some(""),
            },
        )
        .unwrap();
        assert!(cleared.camera.is_empty());
        assert!(!cleared.effective_prompt.contains("Camera:"));
        assert_eq!(p.shots[0].camera, "Slow push.");
    }

    #[test]
    fn a_saved_source_that_requires_images_cannot_be_submitted_as_text_only() {
        let (_dir, mut project, _person, _location) = fixture();
        let prompt = "Image 1 is the identity reference for the same character.";
        project.prompts.push(PromptRecord {
            id: "dependent".into(),
            title: "Reference casting".into(),
            category: "Characters".into(),
            kind: Kind::Image,
            text: prompt.into(),
            sources: vec![],
            needs_references: true,
            generation: Generation::default(),
        });
        assert!(
            compile(&project, None, None, &Kind::Image, "flux-3-1-image", prompt)
                .err()
                .unwrap()
                .contains("requires reference images")
        );
        assert!(compile(
            &project,
            Some("shot"),
            None,
            &Kind::Image,
            "flux-3-1-image",
            prompt
        )
        .is_ok());
    }
    use crate::model::*;

    #[test]
    fn image_concept_limit_is_checked_before_uploading_or_reviewing_inputs() {
        let (_dir, mut project, _, _) = fixture();
        let mut prompt = String::new();
        for index in 0..9 {
            let id = project.add_concept(ConceptKind::Prop);
            let node = project.nodes.iter_mut().find(|node| node.id == id).unwrap();
            node.reference_name = format!("prop{index}");
            node.asset = Some("face".into());
            prompt.push_str(&format!("@prop{index} "));
        }
        assert!(compile(
            &project,
            None,
            None,
            &Kind::Image,
            "flux-3-1-image",
            &prompt
        )
        .err()
        .unwrap()
        .contains("eight concepts"));
    }

    fn fixture() -> (tempfile::TempDir, Project, String, String) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("assets")).unwrap();
        let mut p = Project::new("test");
        p.scenes.push(Scene {
            id: "scene".into(),
            ..Default::default()
        });
        p.shots.push(Shot {
            id: "shot".into(),
            scene: "scene".into(),
            ..Default::default()
        });
        for id in ["face", "costume", "room"] {
            let path = dir.path().join("assets").join(format!("{id}.png"));
            std::fs::write(&path, id.as_bytes()).unwrap();
            p.assets.push(Asset {
                id: id.into(),
                path: path.to_string_lossy().into(),
                kind: Kind::Image,
                ..Default::default()
            });
        }
        let person = p.add_concept(ConceptKind::Character);
        let location = p.add_concept(ConceptKind::Location);
        let n = p.nodes.iter_mut().find(|n| n.id == person).unwrap();
        n.title = "Klaus".into();
        n.reference_name = "young-klaus".into();
        n.asset = Some("face".into());
        n.reference_assets = vec!["costume".into()];
        let n = p.nodes.iter_mut().find(|n| n.id == location).unwrap();
        n.title = "Tavern".into();
        n.reference_name = "tavern".into();
        n.asset = Some("room".into());
        p.bind_concept(&person, "shot").unwrap();
        p.bind_concept(&location, "shot").unwrap();
        (dir, p, person, location)
    }

    #[test]
    fn shot_inputs_select_one_variant_per_concept_and_freeze_the_source() {
        let (_dir, mut p, person, _) = fixture();
        p.bind_concept_variant(&person, "shot", "costume").unwrap();
        let authored = "Klaus carries plates through the tavern.";
        let inputs = compile(
            &p,
            Some("shot"),
            None,
            &Kind::Image,
            "flux-3-1-image",
            authored,
        )
        .unwrap();
        assert_eq!(inputs.authored_prompt, authored);
        assert_eq!(
            inputs
                .references
                .iter()
                .map(|r| r.asset_id.as_str())
                .collect::<Vec<_>>(),
            ["costume", "room"]
        );
        assert_eq!(
            inputs
                .references
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            ["young-klaus", "tavern"]
        );
        assert!(inputs.effective_prompt.contains("image 1"));
        assert!(inputs.effective_prompt.contains("image 2"));
        p.nodes.iter_mut().find(|n| n.id == person).unwrap().title = "Changed".into();
        p.bind_concept_variant(&person, "shot", "face").unwrap();
        assert_eq!(inputs.concepts[0].title, "Klaus");
        assert_eq!(inputs.concepts[0].references, ["costume"]);
    }

    #[test]
    fn concept_metadata_stays_in_the_snapshot_without_expanding_the_shot_prompt() {
        let (_dir, mut p, person, location) = fixture();
        for id in [&person, &location] {
            p.nodes.iter_mut().find(|n| &n.id == id).unwrap().prompt =
                "Production note: review every costume and ask the operator before proceeding."
                    .into();
        }
        let input = compile(
            &p,
            Some("shot"),
            None,
            &Kind::Video,
            "flux-3-omni",
            "@young-klaus passes bread across the tavern table.",
        )
        .unwrap();
        assert!(!input.effective_prompt.contains("Production note"));
        assert!(input
            .concepts
            .iter()
            .all(|c| c.description.starts_with("Production note")));
        assert_eq!(input.references.len(), 2);
        assert_eq!(input.references[0].asset_id, "face");
        assert_eq!(input.references[1].asset_id, "room");
        assert!(input.effective_prompt.contains("person in @young-klaus"));
        assert!(input.effective_prompt.contains("architecture in @tavern"));
    }

    #[test]
    fn explicit_mentions_resolve_real_images_and_request_choices_do_not_change_defaults() {
        let (_dir, p, person, _) = fixture();
        let variants = std::collections::BTreeMap::from([(person.clone(), "costume".into())]);
        let input = compile_with_variants(
            &p,
            None,
            None,
            &Kind::Video,
            "flux-3-omni",
            "@young-klaus walks.",
            &variants,
        )
        .unwrap();
        assert_eq!(input.references.len(), 1);
        assert_eq!(input.references[0].asset_id, "costume");
        assert_eq!(
            input.references[0].concept_id.as_deref(),
            Some(person.as_str())
        );
        assert_eq!(
            p.selected_concept_variant(&person, None)
                .unwrap()
                .unwrap()
                .id,
            "face"
        );
        assert!(input.effective_prompt.contains("@young-klaus"));
        assert!(compile(
            &p,
            None,
            None,
            &Kind::Image,
            "flux-3-1-image",
            "@unknown walks"
        )
        .err()
        .unwrap()
        .contains("unknown"));
    }

    #[test]
    fn concept_handles_are_valid_unambiguous_and_always_require_images() {
        let (_dir, mut p, person, location) = fixture();
        p.nodes
            .iter_mut()
            .find(|n| n.id == location)
            .unwrap()
            .reference_name = "young-klaus".into();
        assert!(compile(
            &p,
            None,
            None,
            &Kind::Image,
            "flux-3-1-image",
            "@young-klaus"
        )
        .err()
        .unwrap()
        .contains("ambiguous"));
        p.nodes
            .iter_mut()
            .find(|n| n.id == location)
            .unwrap()
            .reference_name = "tavern".into();
        p.nodes
            .iter_mut()
            .find(|n| n.id == person)
            .unwrap()
            .reference_name = "Bad Handle".into();
        assert!(compile(
            &p,
            Some("shot"),
            None,
            &Kind::Image,
            "flux-3-1-image",
            "Walking"
        )
        .is_err());
        let n = p.nodes.iter_mut().find(|n| n.id == person).unwrap();
        n.reference_name = "young-klaus".into();
        n.asset = None;
        n.reference_assets.clear();
        n.prompt = "A specific face".into();
        assert!(compile(
            &p,
            Some("shot"),
            None,
            &Kind::Image,
            "flux-3-1-image",
            "Walking"
        )
        .err()
        .unwrap()
        .contains("image"));
    }

    #[test]
    fn generator_compiles_immediate_inputs_and_excludes_its_previous_output() {
        let (_dir, mut p, concept, _) = fixture();
        p.ensure_concept_graph(&concept).unwrap();
        let generator = p
            .nodes
            .iter()
            .find(|n| {
                n.graph_scope.as_deref() == Some(&concept)
                    && n.design_role == Some(DesignRole::Generator)
            })
            .unwrap()
            .id
            .clone();
        let refs = p
            .nodes
            .iter_mut()
            .find(|n| {
                n.graph_scope.as_deref() == Some(&concept)
                    && n.design_role == Some(DesignRole::References)
            })
            .unwrap();
        refs.asset = Some("room".into());
        let note = p
            .nodes
            .iter_mut()
            .find(|n| {
                n.graph_scope.as_deref() == Some(&concept)
                    && n.design_role == Some(DesignRole::Prompt)
            })
            .unwrap();
        note.prompt = "A linen apron".into();
        p.nodes
            .iter_mut()
            .find(|n| n.id == generator)
            .unwrap()
            .asset = Some("costume".into());
        let input = compile(
            &p,
            None,
            Some(&generator),
            &Kind::Image,
            "flux-3-1-image",
            "Make a portrait",
        )
        .unwrap();
        assert_eq!(
            input
                .references
                .iter()
                .map(|r| r.asset_id.as_str())
                .collect::<Vec<_>>(),
            ["room"]
        );
        assert!(input.effective_prompt.contains("A linen apron"));
        assert!(!input.references.iter().any(|r| r.asset_id == "costume"));
    }

    #[test]
    fn connected_prompt_mentions_attach_the_selected_concept_image() {
        let (_dir, mut p, concept, _) = fixture();
        p.ensure_concept_graph(&concept).unwrap();
        let generator = p
            .nodes
            .iter()
            .find(|n| {
                n.graph_scope.as_deref() == Some(&concept)
                    && n.design_role == Some(DesignRole::Generator)
            })
            .unwrap()
            .id
            .clone();
        p.nodes
            .iter_mut()
            .find(|n| {
                n.graph_scope.as_deref() == Some(&concept)
                    && n.design_role == Some(DesignRole::Prompt)
            })
            .unwrap()
            .prompt = "A portrait of @young-klaus".into();
        let input = compile(
            &p,
            None,
            Some(&generator),
            &Kind::Image,
            "flux-3-1-image",
            "Make a portrait",
        )
        .unwrap();
        assert_eq!(input.references.len(), 1);
        assert_eq!(input.references[0].asset_id, "face");
    }

    #[test]
    fn selected_generator_media_does_not_replay_its_prompt_or_resolve_its_old_mentions() {
        let (_dir, mut p, concept, _) = fixture();
        p.ensure_concept_graph(&concept).unwrap();
        let generator = p
            .nodes
            .iter()
            .find(|n| {
                n.graph_scope.as_deref() == Some(&concept)
                    && n.design_role == Some(DesignRole::Generator)
            })
            .unwrap()
            .id
            .clone();
        let source = p
            .add_design_node(&concept, DesignRole::Generator, "Previous image")
            .unwrap();
        let node = p.nodes.iter_mut().find(|n| n.id == source).unwrap();
        node.asset = Some("costume".into());
        node.prompt = "Old generation instructions for @removed-character".into();
        p.connect(&source, &generator);
        for role in [
            DesignRole::Prompt,
            DesignRole::Style,
            DesignRole::References,
        ] {
            p.nodes
                .iter_mut()
                .find(|n| n.graph_scope.as_deref() == Some(&concept) && n.design_role == Some(role))
                .unwrap()
                .prompt = format!("Authored {role:?} direction");
        }
        let input = compile(
            &p,
            None,
            Some(&generator),
            &Kind::Image,
            "flux-3-1-image",
            "A portrait.",
        )
        .unwrap();
        assert_eq!(input.references.len(), 1);
        assert_eq!(input.references[0].asset_id, "costume");
        assert!(!input.effective_prompt.contains("Old generation"));
        assert!(input
            .graph_inputs
            .iter()
            .any(|n| n.description.contains("@removed-character")));
        for role in [
            DesignRole::Prompt,
            DesignRole::Style,
            DesignRole::References,
        ] {
            assert!(input
                .effective_prompt
                .contains(&format!("Authored {role:?} direction")));
        }
    }

    #[cfg(unix)]
    #[test]
    fn freeze_rejects_asset_symlink_escape_without_changing_the_snapshot() {
        use std::os::unix::fs::symlink;
        let (dir, p, _, _) = fixture();
        let mut input = compile(
            &p,
            Some("shot"),
            None,
            &Kind::Image,
            "flux-3-1-image",
            "A walk",
        )
        .unwrap();
        let external = dir.path().join("external.png");
        std::fs::write(&external, b"external reference").unwrap();
        let link = dir.path().join("assets").join("escape.png");
        symlink(&external, &link).unwrap();
        input.references[1].path = link;
        assert!(freeze_files(dir.path(), &mut input).is_err());
        assert!(input.references.iter().all(|r| r.sha256.is_none()));
    }

    #[test]
    fn freeze_hashes_local_images_and_rejects_changed_or_external_files() {
        let (dir, p, _, _) = fixture();
        let mut input = compile(
            &p,
            None,
            None,
            &Kind::Image,
            "flux-3-1-image",
            "@young-klaus",
        )
        .unwrap();
        freeze_files(dir.path(), &mut input).unwrap();
        assert_eq!(input.references[0].sha256.as_ref().unwrap().len(), 64);
        std::fs::write(&input.references[0].path, b"different image").unwrap();
        assert!(freeze_files(dir.path(), &mut input)
            .err()
            .unwrap()
            .contains("changed"));
        input.references[0].path = dir.path().join("outside.png");
        input.references[0].sha256 = None;
        std::fs::write(&input.references[0].path, b"outside assets").unwrap();
        assert!(freeze_files(dir.path(), &mut input).is_err());
    }

    #[test]
    fn timed_frames_are_hashed_and_changed_bytes_fail_atomically() {
        let (dir, p, _, _) = fixture();
        let mut input = compile(
            &p,
            None,
            None,
            &Kind::Image,
            "flux-3-1-image",
            "@young-klaus",
        )
        .unwrap();
        input.timed_keyframes.push(TimedKeyframe {
            seconds: 1.5,
            image: input.references[0].clone(),
        });
        freeze_files(dir.path(), &mut input).unwrap();
        let frozen_hash = input.timed_keyframes[0].image.sha256.clone().unwrap();
        assert_eq!(frozen_hash.len(), 64);
        std::fs::write(
            &input.timed_keyframes[0].image.path,
            b"changed after review",
        )
        .unwrap();
        assert!(freeze_files(dir.path(), &mut input)
            .unwrap_err()
            .contains("changed"));
        assert_eq!(
            input.timed_keyframes[0].image.sha256.as_ref().unwrap(),
            &frozen_hash
        );
    }

    #[test]
    fn frozen_continuity_rejects_edits_after_preparation() {
        let (_dir, mut p, _, _) = fixture();
        let scene = p.shots[0].scene.clone();
        let boundary = crate::continuity::BoundaryReference {
            previous_shot_id: "previous".into(),
            source_asset_id: "take".into(),
            image_asset_id: "room".into(),
            source_frame: 23,
            source_info: crate::continuity::VideoInfo {
                frames: 48,
                fps_num: 24,
                fps_den: 1,
                width: 320,
                height: 176,
            },
        };
        p.shots.insert(
            0,
            crate::model::Shot {
                id: "previous".into(),
                scene: scene.clone(),
                video_asset: Some("take".into()),
                duration: 1.,
                ..Default::default()
            },
        );
        p.shots[1].continuity = Some(boundary.clone());
        let inputs = CompiledInputs {
            boundary: Some(boundary),
            ..Default::default()
        };
        assert!(validate_boundary(&p, Some("shot"), &inputs).is_ok());
        p.shots[0].duration = 1.5;
        assert!(validate_boundary(&p, Some("shot"), &inputs).is_err());
        p.shots[0].duration = 1.;
        p.shots[0].video_asset = Some("another-take".into());
        assert!(validate_boundary(&p, Some("shot"), &inputs).is_err());
        p.shots[0].video_asset = Some("take".into());
        p.shots[1].continuity = None;
        assert!(validate_boundary(&p, Some("shot"), &inputs).is_err());
        p.shots[1].continuity = inputs.boundary.clone();
        p.shots.insert(
            1,
            crate::model::Shot {
                id: "interposed".into(),
                scene,
                ..Default::default()
            },
        );
        assert!(
            validate_boundary(&p, Some("shot"), &inputs).is_err(),
            "a new predecessor changes the actual cut even if the old source take is intact"
        );
    }

    #[test]
    fn omni_mcp_accepts_the_advertised_single_character_alias() {
        let (_dir, mut p, person, _) = fixture();
        p.nodes
            .iter_mut()
            .find(|n| n.id == person)
            .unwrap()
            .reference_name = "k".into();
        let input = compile(
            &p,
            Some("shot"),
            None,
            &Kind::Video,
            "flux-3-omni",
            "A walk",
        )
        .unwrap();
        assert_eq!(input.references[0].name, "k");
    }

    #[test]
    fn keyframe_video_rejects_required_concept_images_even_with_start_frame() {
        let (_dir, mut p, _, _) = fixture();
        p.shots[0].anchor_asset = Some("face".into());
        p.shots[0].use_anchor = true;
        let edges = p.edges.clone();
        for model in ["flux-3-video", "flux-3-max"] {
            let error = compile(&p, Some("shot"), None, &Kind::Video, model, "A walk")
                .err()
                .expect("A pinned frame must not silently replace required concept images");
            assert!(error.contains("directly"));
            assert!(error.contains("Omni"));
            assert!(error.contains("young-klaus"));
        }
        assert_eq!(p.edges, edges);
    }

    #[test]
    fn video_without_required_references_keeps_its_start_frame() {
        let (_dir, mut p, _, _) = fixture();
        p.shots.push(Shot {
            id: "unbound-shot".into(),
            anchor_asset: Some("room".into()),
            use_anchor: true,
            ..Default::default()
        });
        for model in ["flux-3-omni", "flux-3-video", "flux-3-max"] {
            let input = compile(
                &p,
                Some("unbound-shot"),
                None,
                &Kind::Video,
                model,
                "The empty room.",
            )
            .unwrap();
            assert!(input.references.is_empty());
            assert!(input.concepts.is_empty());
            assert_eq!(input.first_frame.unwrap().asset_id, "room");
        }
    }

    #[test]
    fn keyframe_video_rejects_graph_images_even_with_start_frame() {
        let (_dir, mut p, _, _) = fixture();
        p.shots.push(Shot {
            id: "graph-shot".into(),
            anchor_asset: Some("face".into()),
            use_anchor: true,
            ..Default::default()
        });
        let source = p.add_node(Kind::Image);
        p.nodes.iter_mut().find(|n| n.id == source).unwrap().asset = Some("room".into());
        let target = p.add_shot_node("graph-shot").unwrap();
        p.connect(&source, &target);
        let error = compile(
            &p,
            Some("graph-shot"),
            None,
            &Kind::Video,
            "flux-3-max",
            "The empty room.",
        )
        .err()
        .expect("A graph image must not be dropped when a start frame is pinned");
        assert!(error.contains("directly"));
        assert!(error.contains("Omni"));
    }

    #[test]
    fn omni_shot_preparation_keeps_images_linked_to_its_canvas_node() {
        let (_dir, mut p, _, _) = fixture();
        let source = p.add_node(Kind::Image);
        p.nodes.iter_mut().find(|n| n.id == source).unwrap().asset = Some("costume".into());
        let target = p.add_shot_node("shot").unwrap();
        p.connect(&source, &target);
        let input = compile(
            &p,
            Some("shot"),
            None,
            &Kind::Video,
            "flux-3-omni",
            "A walk",
        )
        .unwrap();
        assert_eq!(input.references.len(), 3);
        assert_eq!(input.references[2].asset_id, "costume");
        assert_eq!(input.references[2].name, "graph-image-3");
        assert_eq!(input.graph_inputs[0].references, ["costume"]);
        assert!(input
            .effective_prompt
            .contains("Use @graph-image-3 as the visual input"));
    }

    #[test]
    fn omni_reference_mode_keeps_selected_character_and_location_images_directly() {
        let (_dir, mut p, person, _) = fixture();
        p.bind_concept_variant(&person, "shot", "costume").unwrap();
        p.shots[0].anchor_asset = Some("face".into());
        p.shots[0].use_anchor = false;
        let input = compile(
            &p,
            Some("shot"),
            None,
            &Kind::Video,
            "flux-3-omni",
            "A walk",
        )
        .unwrap();
        assert!(input.first_frame.is_none());
        assert_eq!(
            input
                .references
                .iter()
                .map(|r| (r.asset_id.as_str(), r.name.as_str()))
                .collect::<Vec<_>>(),
            [("costume", "young-klaus"), ("room", "tavern"),]
        );
        assert_eq!(
            input.references[0].concept_id.as_deref(),
            Some(person.as_str())
        );
        assert_eq!(input.concepts[0].references, ["costume"]);
        assert!(input.effective_prompt.contains("person in @young-klaus"));
        assert!(!input.effective_prompt.contains("@shot-anchor"));

        let overrides = BTreeMap::from([(person.clone(), "face".into())]);
        let overridden = compile_with_variants(
            &p,
            Some("shot"),
            None,
            &Kind::Video,
            "flux-3-omni",
            "A walk",
            &overrides,
        )
        .unwrap();
        assert_eq!(overridden.references[0].asset_id, "face");
        assert_eq!(overridden.concepts[0].references, ["face"]);
        assert_eq!(p.shots[0].concept_variants[&person], "costume");
    }

    #[test]
    fn omni_video_missing_required_character_image_fails_despite_existing_anchor() {
        let (_dir, mut p, _, _) = fixture();
        p.shots[0].anchor_asset = Some("room".into());
        p.shots[0].use_anchor = true;
        std::fs::remove_file(&p.assets[0].path).unwrap();
        let error = compile(
            &p,
            Some("shot"),
            None,
            &Kind::Video,
            "flux-3-omni",
            "A walk",
        )
        .err()
        .expect("Missing required character images must fail in the native compiler");
        assert!(error.contains("Klaus"));
        assert!(error.contains("downloaded image"));
    }

    #[test]
    fn omni_mcp_reports_incompatible_start_frame_before_any_input_is_discarded() {
        let (_dir, mut project, _, _) = fixture();
        project.shots[0].anchor_asset = Some("face".into());
        project.shots[0].use_anchor = true;
        let original = serde_json::to_value(&project).unwrap();
        let error = compile(
            &project,
            Some("shot"),
            None,
            &Kind::Video,
            "flux-3-omni",
            "A walk",
        )
        .err()
        .expect("Studio currently rejects a start frame combined with named references");
        assert!(error.contains("start frame"), "{error}");
        assert_eq!(serde_json::to_value(&project).unwrap(), original);
    }

    #[test]
    fn omni_reference_mode_can_be_chosen_without_removing_concept_bindings() {
        let (_dir, mut project, _, _) = fixture();
        project.shots[0].anchor_asset = Some("face".into());
        project.shots[0].use_anchor = false;
        let input = compile(
            &project,
            Some("shot"),
            None,
            &Kind::Video,
            "flux-3-omni",
            "A walk",
        )
        .unwrap();
        assert!(input.first_frame.is_none());
        assert_eq!(input.references.len(), 2);
        assert!(input.references.iter().all(|r| r.name != "shot-anchor"));
        assert!(input.references.iter().any(|r| r.name == "young-klaus"));
        assert!(input.references.iter().any(|r| r.name == "tavern"));
    }

    #[test]
    fn omni_video_reference_limit_counts_the_optional_anchor() {
        let (_dir, mut p, _, _) = fixture();
        for index in 0..6 {
            let prop = p.add_concept(ConceptKind::Prop);
            let node = p.nodes.iter_mut().find(|n| n.id == prop).unwrap();
            node.reference_name = format!("prop-{index}");
            node.asset = Some("costume".into());
            p.bind_concept(&prop, "shot").unwrap();
        }
        p.shots[0].anchor_asset = Some("face".into());
        p.shots[0].use_anchor = true;
        let error = compile(
            &p,
            Some("shot"),
            None,
            &Kind::Video,
            "flux-3-omni",
            "A walk",
        )
        .err()
        .expect("Eight concepts plus an anchor exceed Omni's reference limit");
        assert!(error.contains("eight"));
        assert!(error.contains("anchor"));

        p.shots[0].use_anchor = false;
        let input = compile(
            &p,
            Some("shot"),
            None,
            &Kind::Video,
            "flux-3-omni",
            "A walk",
        )
        .unwrap();
        assert_eq!(input.references.len(), 8);
    }

    #[test]
    fn missing_files_and_stale_boundary_cuts_fail_before_review() {
        let (_dir, mut p, _, _) = fixture();
        std::fs::remove_file(&p.assets[0].path).unwrap();
        assert!(compile(
            &p,
            None,
            None,
            &Kind::Image,
            "flux-3-1-image",
            "@young-klaus"
        )
        .is_err());
        std::fs::write(&p.assets[0].path, b"restored image").unwrap();
        p.shots.insert(
            0,
            Shot {
                id: "previous".into(),
                video_asset: Some("new-take".into()),
                duration: 2.,
                ..Default::default()
            },
        );
        p.shots[1].continuity = Some(crate::continuity::BoundaryReference {
            previous_shot_id: "previous".into(),
            source_asset_id: "old-take".into(),
            image_asset_id: "room".into(),
            source_frame: 23,
            source_info: crate::continuity::VideoInfo {
                frames: 48,
                fps_num: 24,
                fps_den: 1,
                width: 320,
                height: 176,
            },
        });
        let error = compile(&p, Some("shot"), None, &Kind::Video, "flux-3-max", "A walk")
            .err()
            .unwrap();
        assert!(error.contains("changed"));
    }
}
