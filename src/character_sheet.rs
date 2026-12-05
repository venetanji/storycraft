use crate::{
    inputs::{self, CompiledInputs, GraphInputSnapshot},
    model::{DesignRole, Kind, Project},
};
use serde::{Deserialize, Serialize};

pub const MODEL: &str = "character-sheet-v1";
pub const PRESETS: [&str; 8] = [
    "front-back",
    "ref4",
    "turnaround5",
    "face-sheet",
    "expressions",
    "hero",
    "video-pack",
    "two-row",
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub preset: String,
    pub mode: String,
    #[serde(rename = "faceBox", skip_serializing_if = "Option::is_none")]
    pub face_box: Option<[f64; 4]>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub instruction: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub headless: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            preset: "front-back".into(),
            mode: "fast".into(),
            face_box: None,
            instruction: String::new(),
            headless: false,
        }
    }
}
impl Options {
    pub fn validate(&mut self) -> Result<(), String> {
        if !PRESETS.contains(&self.preset.as_str()) {
            return Err("Choose a supported Character Sheet preset".into());
        }
        if !["fast", "quality"].contains(&self.mode.as_str()) {
            return Err("Character Sheet mode must be fast or quality".into());
        }
        if self.headless && self.preset != "front-back" {
            return Err("Face in portrait only requires the front-back preset".into());
        }
        if let Some([x0, y0, x1, y1]) = self.face_box {
            if [x0, y0, x1, y1]
                .iter()
                .any(|v| !v.is_finite() || !(0. ..=1.).contains(v))
                || x1 <= x0
                || y1 <= y0
            {
                return Err("Select a normalized xyxy face box with positive area".into());
            }
        }
        self.instruction = self.instruction.trim().into();
        if self.instruction.encode_utf16().count() > 500 {
            return Err("Character Sheet instruction must fit 500 characters".into());
        }
        Ok(())
    }
}

pub fn compile(
    project: &Project,
    node_id: &str,
    source_asset_id: Option<&str>,
    instruction: &str,
) -> Result<CompiledInputs, String> {
    let upstream = project.upstream_reference_nodes(node_id)?;
    let mut candidates = Vec::new();
    if let Some(id) = source_asset_id {
        candidates.push(id.to_string());
    } else {
        for node in &upstream {
            if node.concept_kind.is_some()
                || matches!(
                    node.design_role,
                    Some(DesignRole::Generator | DesignRole::Output)
                )
            {
                let id = node.selected_image_id().ok_or_else(|| {
                    format!(
                        "Generate or select {} before creating its Character Sheet",
                        node.title
                    )
                })?;
                if !node.reference_asset_ids().contains(&id) {
                    return Err("The selected Character Sheet source was removed".into());
                }
                candidates.push(id.to_string());
            } else {
                candidates.extend(node.reference_asset_ids().into_iter().map(str::to_owned));
            }
        }
    }
    candidates.sort();
    candidates.dedup();
    if candidates.len() != 1 {
        return Err("Character Sheet needs one coherent source image. Select source_asset_id explicitly or connect one composed-character image stage.".into());
    }
    let asset = project
        .assets
        .iter()
        .find(|a| a.id == candidates[0] && a.kind == Kind::Image)
        .ok_or("The selected Character Sheet source image is missing")?;
    let reference = inputs::reference(
        asset,
        None,
        "character-sheet-source".into(),
        "Character Sheet source",
    )?;
    Ok(CompiledInputs {
        authored_prompt: instruction.into(), effective_prompt: instruction.into(), references: vec![reference],
        graph_inputs: upstream.iter().map(|node|GraphInputSnapshot { id:node.id.clone(),title:node.title.clone(),description:node.prompt.clone(),references:node.reference_asset_ids().into_iter().map(str::to_owned).collect() }).collect(),
        notes: vec!["Character Sheet uses the selected source image directly. Identity, clothing and accessories must already be composed in this image.".into()], ..Default::default()
    })
}
