use super::*;
use crate::model::{Scene, Shot};

fn node(id: &str, kind: Kind) -> Node {
    serde_json::from_value(serde_json::json!({
        "id":id,"title":id,"kind":kind,"prompt":"","x":0,"y":0,"asset":null
    }))
    .unwrap()
}

fn graph() -> (tempfile::TempDir, Project) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    let mut project = Project::new("Typed guide test");
    project.scenes.push(Scene {
        id: "scene".into(),
        ..Default::default()
    });
    project.shots.push(Shot {
        id: "shot".into(),
        scene: "scene".into(),
        duration: 5.,
        ..Default::default()
    });
    let mut target = node("target", Kind::Video);
    target.shot_id = Some("shot".into());
    project.nodes.push(target);
    for (name, kind, extension) in [
        ("scene", Kind::Image, "png"),
        ("dialogue", Kind::Audio, "wav"),
        ("motion", Kind::Video, "mp4"),
    ] {
        let path = dir
            .path()
            .join("assets")
            .join(format!("{name}.{extension}"));
        std::fs::write(&path, b"fixture").unwrap();
        project.assets.push(Asset {
            id: name.into(),
            path: path.to_string_lossy().into(),
            kind: kind.clone(),
            ..Default::default()
        });
        let mut reference = node(name, kind);
        reference.reference_name = name.into();
        reference.asset = Some(name.into());
        project.nodes.push(reference);
        project.edges.push((name.into(), "target".into()));
    }
    (dir, project)
}

#[test]
fn explicit_graph_aliases_preserve_authored_prompt_order_and_media_kind() {
    let (_dir, project) = graph();
    project.validate().unwrap();
    let prompt = "@scene: speak the lines from @dialogue, following @motion.";
    let inputs = compile(
        &project,
        Some("shot"),
        None,
        &Kind::Video,
        "flux-3-omni",
        prompt,
    )
    .unwrap();
    assert_eq!(inputs.effective_prompt, prompt);
    assert_eq!(
        inputs
            .references
            .iter()
            .map(|r| (&*r.name, &r.kind))
            .collect::<Vec<_>>(),
        [
            ("scene", &Kind::Image),
            ("dialogue", &Kind::Audio),
            ("motion", &Kind::Video)
        ]
    );
    assert!(inputs.concepts.is_empty());
    assert!(compile(
        &project,
        Some("shot"),
        None,
        &Kind::Video,
        "flux-3-omni",
        "@missing speaks"
    )
    .is_err());
    assert!(compile(
        &project,
        Some("shot"),
        None,
        &Kind::Image,
        "flux-3-1-image",
        "@scene"
    )
    .is_err());
    assert!(compile(
        &project,
        Some("shot"),
        None,
        &Kind::Video,
        "flux-3-video",
        "@scene"
    )
    .is_err());
}

#[test]
fn explicit_aliases_cannot_shadow_each_other_or_expand_to_multiple_assets() {
    let (_dir, mut project) = graph();
    project.nodes[2].reference_name = "scene".into();
    assert!(compile(
        &project,
        Some("shot"),
        None,
        &Kind::Video,
        "flux-3-omni",
        "@scene"
    )
    .is_err());
    project.nodes[2].reference_name = "dialogue".into();
    project.nodes[1].reference_assets.push("dialogue".into());
    assert!(compile(
        &project,
        Some("shot"),
        None,
        &Kind::Video,
        "flux-3-omni",
        "@scene"
    )
    .is_err());
}

#[test]
fn image_snapshots_keep_their_legacy_serialized_shape() {
    let (_dir, project) = graph();
    let reference = reference(
        &project.assets[0],
        None,
        "scene".into(),
        "Graph image input",
    )
    .unwrap();
    let value = serde_json::to_value(&reference).unwrap();
    assert!(value.get("kind").is_none());
    let decoded: ReferenceInput = serde_json::from_value(value).unwrap();
    assert_eq!(decoded.kind, Kind::Image);
}

fn ffmpeg(path: &Path, input: &str, seconds: &str) {
    let status = Command::new("ffmpeg")
        .args([
            "-v", "error", "-f", "lavfi", "-i", input, "-t", seconds, "-y",
        ])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn freeze_probes_real_typed_guides_rejects_relabeling_and_keeps_hash_guards() {
    let (dir, project) = graph();
    ffmpeg(
        Path::new(&project.assets[1].path),
        "anullsrc=r=8000:cl=mono",
        "21",
    );
    ffmpeg(
        Path::new(&project.assets[2].path),
        "color=s=32x32:r=4",
        "0.5",
    );
    let mut inputs = compile(
        &project,
        Some("shot"),
        None,
        &Kind::Video,
        "flux-3-omni",
        "@scene @dialogue @motion",
    )
    .unwrap();
    freeze_files(dir.path(), &mut inputs).unwrap();
    assert!(inputs.references.iter().all(|r| r.sha256.is_some()));
    let frozen = serde_json::to_value(&inputs).unwrap();
    std::fs::write(&project.assets[1].path, b"not audio").unwrap();
    assert!(freeze_files(dir.path(), &mut inputs).is_err());
    assert_eq!(serde_json::to_value(&inputs).unwrap(), frozen);
    let fake = dir.path().join("assets/relabelled.mp3");
    std::fs::copy(&project.assets[2].path, &fake).unwrap();
    inputs.references[1].path = fake;
    inputs.references[1].sha256 = None;
    assert!(freeze_files(dir.path(), &mut inputs).is_err());
    ffmpeg(
        Path::new(&project.assets[2].path),
        "color=s=32x32:r=1",
        "21",
    );
    inputs.references.remove(1);
    inputs.references[1].sha256 = None;
    assert!(freeze_files(dir.path(), &mut inputs)
        .unwrap_err()
        .contains("20 seconds"));
}
