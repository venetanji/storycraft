use super::*;
use crate::{control_generation, store, App, PreparedGeneration};
use std::{
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

fn owner() -> (tempfile::TempDir, App, String, String) {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir(directory.path().join("assets")).unwrap();
    let mut project = Project::new("MCP native owner fixture");
    let project_id = project.id.clone();
    let scene_id = id();
    let shot_id = id();
    project.scenes.push(Scene {
        id: scene_id.clone(),
        title: "Fixture scene".into(),
        collection: "Storyboard".into(),
        ..Default::default()
    });
    project.shots.push(Shot {
        id: shot_id.clone(),
        scene: scene_id,
        title: "Fixture shot".into(),
        anchor_prompt: "A captain.".into(),
        description: "A lamp flickers beside the window.".into(),
        duration: 5.,
        ..Default::default()
    });
    let workspace = Workspace {
        projects: vec![project],
        active: 0,
        backend: Backend::BflStudio,
        ..Default::default()
    };
    let store = store::Store::open(&directory.path().join("workspace.sqlite")).unwrap();
    store.save(&workspace).unwrap();
    let app = App::with_context(
        &eframe::egui::Context::default(),
        directory.path().to_path_buf(),
        store,
        workspace,
    );
    assert!(app.controller.is_some(), "{}", app.notice);
    (directory, app, project_id, shot_id)
}

fn prepare(app: &mut App, mut params: Value) -> PreparedGeneration {
    let token = id();
    params["aspect_ratio"] = json!("16:9");
    if params["kind"] == "Video" {
        params["model"] = json!("flux-3-omni");
        params["resolution"] = json!("hd");
        params["seconds"] = json!(5);
    } else {
        params["model"] = json!("flux-3-1-image");
        params["resolution"] = json!("1k");
    }
    let prepared = control_generation::build_prepared(
        &app.w.projects[0],
        Backend::BflStudio,
        crate::bfl::BASE,
        &params,
        &token,
    )
    .unwrap();
    let prepared = app
        .runtime
        .block_on(control_generation::freeze(prepared, app.root.clone()))
        .unwrap();
    assert_eq!(app.submit_prepared(prepared.clone()).unwrap(), token);
    let job = app.w.projects[0].jobs.last().unwrap();
    assert_eq!(job.status, "awaiting_agent");
    assert!(!job.downloaded);
    assert!(job.reserves_target());
    assert!(app.busy.is_empty());
    prepared
}

fn fingerprint(path: &Path) -> String {
    let result = Command::new("sha256sum")
        .arg("--")
        .arg(path)
        .output()
        .unwrap();
    assert!(result.status.success());
    String::from_utf8(result.stdout)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned()
}

fn image(path: &Path, red: u8) {
    image::RgbImage::from_pixel(4, 3, image::Rgb([red, 40, 80]))
        .save(path)
        .unwrap();
}

#[test]
fn provider_selection_replay_preserves_later_choices_and_all_saved_jobs() {
    let (_directory, mut app, _project, shot) = owner();
    prepare(&mut app, json!({"shot_id":shot,"kind":"Image"}));
    let jobs = serde_json::to_value(&app.w.projects[0].jobs).unwrap();
    let first = json!({"operation_id":id(),"backend":"Easel"});
    app.control_mcp("provider.select", first.clone()).unwrap();
    assert_eq!(app.w.backend, Backend::Easel);
    app.control_mcp(
        "provider.select",
        json!({"operation_id":id(),"backend":"BflStudio"}),
    )
    .unwrap();
    app.model = "flux-3-image".into();
    app.prompt = "An unfinished local edit".into();
    app.control_mcp("provider.select", first).unwrap();
    assert_eq!(app.w.backend, Backend::BflStudio);
    assert_eq!(app.model, "flux-3-image");
    assert_eq!(app.prompt, "An unfinished local edit");
    assert_eq!(serde_json::to_value(&app.w.projects[0].jobs).unwrap(), jobs);
    let status = app.control_mcp("provider.status", json!({})).unwrap();
    assert_eq!(status["agent_required"], true);
    assert_eq!(status["endpoint"], crate::studio_mcp::ENDPOINT);
}

fn video(path: &Path) {
    let result = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=32x24:r=12",
            "-frames:v",
            "3",
            "-c:v",
            "mpeg4",
            "-movflags",
            "+faststart",
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn bind_params(project: &str, token: &str, bindings: Value) -> Value {
    json!({"operation_id":id(),"project_id":project,"preparation_id":token,"bindings":bindings})
}

fn complete(app: &mut App, project: &str, token: &str, output: &str) -> Value {
    let params = json!({"operation_id":id(),"project_id":project,"preparation_id":token,"provider_operation_id":token,"request_id":id(),"state":"ready","output_ids":[output]});
    let result = app
        .control_mcp("generation.mcp_receipt", params.clone())
        .unwrap();
    assert_eq!(result["status"], "completed");
    params
}

fn import_params(project: &str, token: &str, output: &str, path: &Path) -> Value {
    json!({"operation_id":id(),"project_id":project,"preparation_id":token,"path":path,"sha256":fingerprint(path),"bytes":fs::metadata(path).unwrap().len(),"remote_asset_id":output})
}

fn await_import(app: &mut App, operation: &str, expected: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        app.events();
        let result = app
            .control_mcp(
                "generation.mcp_import_status",
                json!({"operation_id":operation}),
            )
            .unwrap();
        if result["status"] != "importing" {
            assert_eq!(result["status"], expected, "{result}; {}", app.notice);
            return result;
        }
        assert!(Instant::now() < deadline, "{result}; {}", app.notice);
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn attach(app: &mut App, params: &Value) -> String {
    let before = app.w.projects[0].assets.len();
    let result = app
        .control_mcp("generation.mcp_import", params.clone())
        .unwrap();
    assert_eq!(result["status"], "importing");
    assert_eq!(app.w.projects[0].assets.len(), before);
    let result = await_import(app, params["operation_id"].as_str().unwrap(), "completed");
    result["asset_id"].as_str().unwrap().to_owned()
}

fn restart(app: App, root: &Path) -> App {
    drop(app);
    let store = store::Store::open(&root.join("workspace.sqlite")).unwrap();
    let workspace = store.load().unwrap();
    let app = App::with_context(
        &eframe::egui::Context::default(),
        root.to_path_buf(),
        store,
        workspace,
    );
    assert!(app.controller.is_some(), "{}", app.notice);
    app
}

#[test]
fn native_owner_attaches_concept_anchor_and_omni_video_and_replays_after_restart() {
    let (directory, mut app, project_id, shot_id) = owner();
    let concept = app.w.projects[0].add_concept(ConceptKind::Character);
    {
        let node = app.w.projects[0]
            .nodes
            .iter_mut()
            .find(|node| node.id == concept)
            .unwrap();
        node.title = "Captain".into();
        node.reference_name = "captain".into();
    }
    app.w.projects[0]
        .create_concept_graph(&concept, ConceptWorkflow::Simple)
        .unwrap();
    let generator = app.w.projects[0]
        .nodes
        .iter()
        .find(|node| {
            node.graph_scope.as_deref() == Some(concept.as_str())
                && node.design_role == Some(DesignRole::Generator)
        })
        .unwrap()
        .id
        .clone();
    let concept_prepared = prepare(&mut app, json!({"node_id":generator,"kind":"Image"}));
    let concept_token = concept_prepared.request.submission_id.clone();
    let concept_binding = bind_params(&project_id, &concept_token, json!([]));
    let concept_call = app
        .control_mcp("generation.mcp_bind", concept_binding)
        .unwrap();
    assert_eq!(concept_call["call"]["operationId"], concept_token);
    assert_eq!(concept_call["call"]["waitSeconds"], 0);
    let concept_remote = id();
    complete(&mut app, &project_id, &concept_token, &concept_remote);
    let concept_source = directory.path().join("assets/returned-concept.png");
    image(&concept_source, 20);
    let concept_import = import_params(
        &project_id,
        &concept_token,
        &concept_remote,
        &concept_source,
    );
    let concept_asset = attach(&mut app, &concept_import);
    for node_id in [&generator, &concept] {
        let node = app.w.projects[0]
            .nodes
            .iter()
            .find(|node| &node.id == node_id)
            .unwrap();
        assert_eq!(node.selected_image_id(), Some(concept_asset.as_str()));
        assert_eq!(node.reference_asset_ids(), [concept_asset.as_str()]);
    }
    app.control_command(
        "concepts.bind",
        json!({"operation_id":id(),"project_id":project_id,"concept_id":concept,"shot_id":shot_id,"asset_id":concept_asset}),
    )
    .unwrap();

    let anchor_prepared = prepare(&mut app, json!({"shot_id":shot_id,"kind":"Image"}));
    let anchor_token = anchor_prepared.request.submission_id.clone();
    assert_eq!(anchor_prepared.request.media_refs.len(), 1);
    assert_eq!(
        anchor_prepared.request.media_refs[0].asset_id,
        concept_asset
    );
    assert_eq!(
        anchor_prepared.request.media_refs[0].sha256.as_deref(),
        concept_import["sha256"].as_str()
    );
    let anchor_bind = bind_params(
        &project_id,
        &anchor_token,
        json!([{"asset_id":concept_asset,"sha256":fingerprint(&concept_source),"remote_asset_id":concept_remote}]),
    );
    let anchor_call = app
        .control_mcp("generation.mcp_bind", anchor_bind.clone())
        .unwrap();
    assert_eq!(anchor_call["call"]["operationId"], anchor_token);
    assert_eq!(
        anchor_call["call"]["input"]["images"],
        json!([format!("asset:{concept_remote}")])
    );
    let pending = app
        .control_mcp("generation.mcp_pending", json!({"project_id":project_id}))
        .unwrap();
    assert_eq!(pending["jobs"].as_array().unwrap().len(), 1);
    assert_eq!(
        pending["jobs"][0]["generation"]["preparation_id"],
        anchor_token
    );
    let anchor_remote = id();
    let anchor_receipt = complete(&mut app, &project_id, &anchor_token, &anchor_remote);
    let anchor_source = directory.path().join("assets/returned-anchor.png");
    image(&anchor_source, 100);
    let anchor_import = import_params(&project_id, &anchor_token, &anchor_remote, &anchor_source);
    let anchor_asset = attach(&mut app, &anchor_import);
    assert_eq!(
        app.w.projects[0].shots[0].anchor_asset.as_deref(),
        Some(anchor_asset.as_str())
    );
    assert_eq!(
        app.w.projects[0].shots[0].asset.as_deref(),
        Some(anchor_asset.as_str())
    );
    assert!(app.w.projects[0].shots[0].use_anchor);
    app.control_command(
        "shots.update",
        json!({"operation_id":id(),"project_id":project_id,"shot_id":shot_id,"asset_id":concept_asset,"anchor_asset_id":concept_asset}),
    )
    .unwrap();
    let before_replay = serde_json::to_value(&app.w).unwrap();
    assert_eq!(app.submit_prepared(anchor_prepared).unwrap(), anchor_token);
    app.control_mcp("generation.mcp_bind", anchor_bind).unwrap();
    app.control_mcp("generation.mcp_receipt", anchor_receipt.clone())
        .unwrap();
    assert_eq!(
        app.control_mcp("generation.mcp_import", anchor_import.clone())
            .unwrap()["asset_id"],
        anchor_asset
    );
    app.events();
    assert_eq!(serde_json::to_value(&app.w).unwrap(), before_replay);
    let before_conflicting_preparation = serde_json::to_value(&app.w).unwrap();
    assert!(app
        .control_generation(
            "generation.prepare",
            json!({"operation_id":id(),"project_id":project_id,"shot_id":shot_id,"kind":"Video","model":"flux-3-omni","resolution":"hd"}),
        )
        .is_err());
    assert_eq!(
        serde_json::to_value(&app.w).unwrap(),
        before_conflicting_preparation
    );
    app.control_command(
        "shots.update",
        json!({"operation_id":id(),"project_id":project_id,"shot_id":shot_id,"asset_id":anchor_asset,"anchor_asset_id":anchor_asset,"use_anchor":false}),
    )
    .unwrap();
    assert!(!app.w.projects[0].shots[0].use_anchor);

    let video_prepared = prepare(&mut app, json!({"shot_id":shot_id,"kind":"Video"}));
    let video_token = video_prepared.request.submission_id.clone();
    assert_eq!(video_prepared.request.media_refs.len(), 1);
    assert_eq!(video_prepared.request.media_refs[0].asset_id, concept_asset);
    assert!(video_prepared.request.first_frame.is_none());
    let video_bind = bind_params(
        &project_id,
        &video_token,
        json!([{"asset_id":concept_asset,"sha256":fingerprint(&concept_source),"remote_asset_id":concept_remote}]),
    );
    let video_call = app.control_mcp("generation.mcp_bind", video_bind).unwrap();
    assert_eq!(video_call["call"]["operationId"], video_token);
    assert_eq!(video_call["call"]["model"], "flux-3-omni");
    assert!(video_call["call"]["input"].get("start_frame").is_none());
    assert_eq!(
        video_call["call"]["input"]["references"],
        json!([{"type":"image","source":format!("asset:{concept_remote}"),"name":"captain"}])
    );
    let video_remote = id();
    let video_receipt = complete(&mut app, &project_id, &video_token, &video_remote);
    let video_source = directory.path().join("assets/returned-video.mp4");
    video(&video_source);
    let video_import = import_params(&project_id, &video_token, &video_remote, &video_source);
    let video_asset = attach(&mut app, &video_import);
    let project = &app.w.projects[0];
    assert_eq!((project.jobs.len(), project.assets.len()), (3, 3));
    assert_eq!(
        project.shots[0].anchor_asset.as_deref(),
        Some(anchor_asset.as_str())
    );
    assert_eq!(
        project.shots[0].video_asset.as_deref(),
        Some(video_asset.as_str())
    );
    assert!(project.shots[0].output_assets.contains(&anchor_asset));
    assert!(project.shots[0].output_assets.contains(&video_asset));
    let asset = project
        .assets
        .iter()
        .find(|asset| asset.id == video_asset)
        .unwrap();
    assert_eq!(asset.backend, Backend::BflStudio);
    assert_eq!(asset.origin, crate::bfl::BASE);
    assert_eq!(
        asset.remote_asset_id.as_deref(),
        Some(video_remote.as_str())
    );
    assert_eq!(asset.sha256.as_deref(), video_import["sha256"].as_str());
    assert_eq!(asset.bytes, video_import["bytes"].as_u64());
    assert_eq!(
        asset.generation_operation_id.as_deref(),
        Some(video_token.as_str())
    );
    assert_eq!(
        fs::read(&asset.path).unwrap(),
        fs::read(&video_source).unwrap()
    );
    let info = asset.video_info.as_ref().unwrap();
    assert_eq!((info.width, info.height, info.frames), (32, 24, 3));
    assert!(Path::new(&asset.path)
        .with_extension("preview.jpg")
        .is_file());
    let saved = project
        .jobs
        .iter()
        .find(|job| job.submission_id == video_token)
        .unwrap();
    assert!(saved.downloaded);
    let provenance = saved.mcp.as_ref().unwrap();
    assert_eq!(provenance.call.as_ref().unwrap(), &video_call["call"]);
    assert_eq!(
        provenance.receipt.as_ref().unwrap().request_id.as_deref(),
        video_receipt["request_id"].as_str()
    );
    assert_eq!(
        provenance.receipt.as_ref().unwrap().output_ids,
        [video_remote]
    );
    assert_eq!(provenance.imports[0].params, video_import);
    assert_eq!(
        provenance.imports[0].asset_id.as_deref(),
        Some(video_asset.as_str())
    );
    let before_restart = serde_json::to_value(&app.w).unwrap();
    app = restart(app, directory.path());
    assert_eq!(serde_json::to_value(&app.w).unwrap(), before_restart);
    app.control_command(
        "shots.update",
        json!({"operation_id":id(),"project_id":project_id,"shot_id":shot_id,"video_asset_id":null}),
    ).unwrap();
    let before_replay = serde_json::to_value(&app.w).unwrap();
    assert_eq!(
        app.control_mcp("generation.mcp_import", video_import)
            .unwrap()["asset_id"],
        video_asset
    );
    app.events();
    assert_eq!(serde_json::to_value(&app.w).unwrap(), before_replay);
}

#[test]
fn unknown_acceptance_recovers_the_same_operation_without_adding_or_scheduling_a_job() {
    let (directory, mut app, project, shot) = owner();
    let prepared = prepare(&mut app, json!({"shot_id":shot,"kind":"Image"}));
    let token = prepared.request.submission_id.clone();
    app.control_mcp(
        "generation.mcp_bind",
        bind_params(&project, &token, json!([])),
    )
    .unwrap();
    app.control_mcp("generation.mcp_receipt", json!({"operation_id":id(),"project_id":project,"preparation_id":token,"provider_operation_id":token,"state":"submission_unknown","output_ids":[]})).unwrap();
    let before = serde_json::to_value(&app.w).unwrap();
    let recovered = app
        .control_generation("generation.recover", json!({"preparation_id":token}))
        .unwrap();
    assert_eq!(recovered["job"]["status"], "submission_unknown");
    assert_eq!(recovered["job"]["mcp"]["call"]["operationId"], token);
    assert_eq!(serde_json::to_value(&app.w).unwrap(), before);
    assert!(app.busy.is_empty());
    assert!(app.auto_downloads.is_empty());
    app = restart(app, directory.path());
    assert_eq!(serde_json::to_value(&app.w).unwrap(), before);
    let request_id = id();
    app.control_mcp("generation.mcp_receipt", json!({"operation_id":id(),"project_id":project,"preparation_id":token,"provider_operation_id":token,"request_id":request_id,"state":"running","output_ids":[]})).unwrap();
    assert_eq!(app.submit_prepared(prepared).unwrap(), token);
    let output = id();
    let finished = app.control_mcp("generation.mcp_receipt", json!({"operation_id":id(),"project_id":project,"preparation_id":token,"provider_operation_id":token,"request_id":request_id,"state":"completed","output_ids":[output]})).unwrap();
    assert_eq!(finished["mcp"]["receipt"]["request_id"], request_id);
    assert_eq!(finished["mcp"]["call"]["operationId"], token);
    assert_eq!(app.w.projects[0].jobs.len(), 1);
    assert!(app.w.projects[0].assets.is_empty());
    assert!(app.w.projects[0].jobs[0].ready_for_studio_import());
    assert!(!app.w.projects[0].jobs[0].reserves_target());
    assert!(app.busy.is_empty());
}

#[test]
fn unrelated_output_and_bad_checksum_leave_the_existing_take_selected() {
    let (directory, mut app, project, shot) = owner();
    let first = prepare(&mut app, json!({"shot_id":shot,"kind":"Image"}));
    let first_token = first.request.submission_id;
    app.control_mcp(
        "generation.mcp_bind",
        bind_params(&project, &first_token, json!([])),
    )
    .unwrap();
    let first_output = id();
    complete(&mut app, &project, &first_token, &first_output);
    let first_source = directory.path().join("assets/first.png");
    image(&first_source, 20);
    let selected = attach(
        &mut app,
        &import_params(&project, &first_token, &first_output, &first_source),
    );
    let replacement = prepare(&mut app, json!({"shot_id":shot,"kind":"Image"}));
    let token = replacement.request.submission_id;
    app.control_mcp(
        "generation.mcp_bind",
        bind_params(&project, &token, json!([])),
    )
    .unwrap();
    let output = id();
    complete(&mut app, &project, &token, &output);
    let source = directory.path().join("assets/replacement.png");
    image(&source, 200);
    let before = serde_json::to_value(&app.w).unwrap();
    let unrelated = import_params(&project, &token, &id(), &source);
    assert!(app.control_mcp("generation.mcp_import", unrelated).is_err());
    assert_eq!(serde_json::to_value(&app.w).unwrap(), before);
    let mut wrong_hash = import_params(&project, &token, &output, &source);
    wrong_hash["sha256"] = json!("0".repeat(64));
    assert_eq!(
        app.control_mcp("generation.mcp_import", wrong_hash.clone())
            .unwrap()["status"],
        "importing"
    );
    let failure = await_import(
        &mut app,
        wrong_hash["operation_id"].as_str().unwrap(),
        "failed",
    );
    assert!(failure["asset_id"].is_null());
    assert!(failure["error"].as_str().unwrap().contains("SHA-256"));
    let document = &app.w.projects[0];
    assert_eq!(document.jobs.len(), 2);
    assert_eq!(document.assets.len(), 1);
    assert_eq!(
        document.shots[0].anchor_asset.as_deref(),
        Some(selected.as_str())
    );
    assert_eq!(document.shots[0].asset.as_deref(), Some(selected.as_str()));
    assert!(document.shots[0].video_asset.is_none());
    assert!(!document.jobs[1].downloaded);
    assert!(document.jobs[1].ready_for_studio_import());
    assert!(!document.jobs[1].reserves_target());
    assert!(!directory
        .path()
        .join(format!("assets/{token}.png"))
        .exists());
    assert!(fs::read_dir(directory.path().join("assets"))
        .unwrap()
        .all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".part")));
    let corrected = import_params(&project, &token, &output, &source);
    let corrected_asset = attach(&mut app, &corrected);
    assert_ne!(corrected_asset, selected);
    assert_eq!(app.w.projects[0].jobs.len(), 2);
    assert_eq!(app.w.projects[0].assets.len(), 2);
    let records = &app.w.projects[0].jobs[1].mcp.as_ref().unwrap().imports;
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].status, "failed");
    assert_eq!(records[1].status, "completed");
    let completed = serde_json::to_value(&app.w).unwrap();
    assert!(app
        .control_mcp("generation.mcp_import", wrong_hash)
        .is_err());
    assert!(app.busy.is_empty());
    assert_eq!(serde_json::to_value(&app.w).unwrap(), completed);
}

#[test]
fn completed_legacy_receipt_can_import_without_recreating_a_provider_call() {
    let (directory, mut app, project, shot) = owner();
    let token = id();
    let request = id();
    let output = id();
    let original_detail =
        json!({"id":request,"status":"completed","outputs":[{"id":output,"kind":"image"}]})
            .to_string();
    app.w.projects[0].jobs.push(Job {
        id: request.clone(),
        submission_id: token.clone(),
        kind: Kind::Image,
        status: "completed".into(),
        backend: Backend::BflStudio,
        base: crate::bfl::BASE.into(),
        model: "flux-3-1-image".into(),
        prompt: "Historical authored prompt".into(),
        shot: Some(shot.clone()),
        detail: original_detail.clone(),
        ..Default::default()
    });
    assert!(app.w.projects[0].jobs[0].reserves_target());
    app.save();
    let original = serde_json::to_value(&app.w).unwrap();
    for (request_id, output_ids) in [(id(), vec![output.clone()]), (request.clone(), vec![id()])] {
        assert!(app
            .control_mcp(
                "generation.mcp_adopt",
                json!({"operation_id":id(),"project_id":project,"preparation_id":token,"request_id":request_id,"output_ids":output_ids,"confirm":true})
            )
            .is_err());
        assert_eq!(serde_json::to_value(&app.w).unwrap(), original);
    }
    let adopted=app.control_mcp("generation.mcp_adopt",json!({"operation_id":id(),"project_id":project,"preparation_id":token,"request_id":request,"output_ids":[output],"confirm":true})).unwrap();
    assert_eq!(adopted["mcp"]["legacy_import_only"], true);
    assert!(adopted["mcp"]["call"].is_null());
    assert_eq!(app.w.projects[0].jobs[0].detail, original_detail);
    assert!(app
        .control_mcp(
            "generation.mcp_bind",
            bind_params(&project, &token, json!([]))
        )
        .is_err());
    let source = directory.path().join("assets/legacy-result.png");
    image(&source, 10);
    let imported = attach(&mut app, &import_params(&project, &token, &output, &source));
    assert_eq!(
        app.w.projects[0].shots[0].anchor_asset.as_deref(),
        Some(imported.as_str())
    );
    assert!(!app.w.projects[0].jobs[0].reserves_target());
    assert_eq!(app.w.projects[0].jobs[0].id, request);
    assert_eq!(app.w.projects[0].jobs[0].detail, original_detail);
    prepare(&mut app, json!({"shot_id":shot,"kind":"Image"}));
    assert_eq!(app.w.projects[0].jobs.len(), 2);
}

fn await_scene_job(app: &mut App, render: &str, total_jobs: usize) -> Job {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        app.events();
        app.control_tick();
        let scene = app
            .control_generation("scene.status", json!({"render_id":render}))
            .unwrap();
        assert_eq!(scene["status"], "running", "{scene}; {}", app.notice);
        let pending = app
            .control_mcp("generation.mcp_pending", json!({}))
            .unwrap();
        let pending = pending["jobs"].as_array().unwrap();
        assert!(
            pending.len() <= 1,
            "A serial scene exposed concurrent tasks"
        );
        if let Some(job) = app.w.projects[0]
            .jobs
            .iter()
            .find(|job| job.status == "awaiting_agent")
            .cloned()
        {
            assert_eq!(app.w.projects[0].jobs.len(), total_jobs);
            assert_eq!(pending.len(), 1);
            assert_eq!(
                pending[0]["generation"]["preparation_id"],
                job.submission_id
            );
            return job;
        }
        assert!(Instant::now() < deadline, "{scene}; {}", app.notice);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn serial_scene_render_waits_for_each_import_and_replays_completed_batch_after_restart() {
    let (directory, mut app, project, shot) = owner();
    let cast = app.w.projects[0].add_concept(ConceptKind::Character);
    {
        let node = app.w.projects[0]
            .nodes
            .iter_mut()
            .find(|node| node.id == cast)
            .unwrap();
        node.title = "Captain".into();
        node.reference_name = "captain".into();
    }
    app.w.projects[0]
        .create_concept_graph(&cast, ConceptWorkflow::Simple)
        .unwrap();
    let generator = app.w.projects[0]
        .nodes
        .iter()
        .find(|node| {
            node.graph_scope.as_deref() == Some(cast.as_str())
                && node.design_role == Some(DesignRole::Generator)
        })
        .unwrap()
        .id
        .clone();
    let prepared = prepare(&mut app, json!({"node_id":generator,"kind":"Image"}));
    let cast_token = prepared.request.submission_id;
    app.control_mcp(
        "generation.mcp_bind",
        bind_params(&project, &cast_token, json!([])),
    )
    .unwrap();
    let cast_remote = id();
    complete(&mut app, &project, &cast_token, &cast_remote);
    let cast_source = directory.path().join("assets/scene-cast.png");
    image(&cast_source, 20);
    let cast_asset = attach(
        &mut app,
        &import_params(&project, &cast_token, &cast_remote, &cast_source),
    );
    app.control_command(
        "concepts.bind",
        json!({"operation_id":id(),"project_id":project,"concept_id":cast,"shot_id":shot,"asset_id":cast_asset}),
    )
    .unwrap();
    let scene = app.w.projects[0].shots[0].scene.clone();
    let render_params = json!({"operation_id":id(),"project_id":project,"scene_id":scene,"confirm":true,"anchors":true,"model":"flux-3-omni","resolution":"hd","aspect_ratio":"16:9","max_shots":1});
    let started = app
        .control_generation("scene.render", render_params.clone())
        .unwrap();
    assert_eq!(started["tasks"], 2);
    let render = started["render_id"].as_str().unwrap().to_owned();
    let status = app
        .control_generation("scene.status", json!({"render_id":render}))
        .unwrap();
    assert_eq!(status["tasks"][0]["kind"], "Image");
    assert_eq!(status["tasks"][1]["kind"], "Video");
    let anchor_job = await_scene_job(&mut app, &render, 2);
    assert_eq!(anchor_job.kind, Kind::Image);
    assert_eq!(anchor_job.shot.as_deref(), Some(shot.as_str()));
    let anchor_token = anchor_job.submission_id;
    let anchor_call = app
        .control_mcp(
            "generation.mcp_bind",
            bind_params(
                &project,
                &anchor_token,
                json!([{"asset_id":cast_asset,"sha256":fingerprint(&cast_source),"remote_asset_id":cast_remote}]),
            ),
        )
        .unwrap();
    assert_eq!(anchor_call["call"]["operationId"], anchor_token);
    assert_eq!(
        anchor_call["call"]["input"]["images"],
        json!([format!("asset:{cast_remote}")])
    );
    let anchor_remote = id();
    complete(&mut app, &project, &anchor_token, &anchor_remote);
    for _ in 0..3 {
        app.control_tick();
    }
    assert_eq!(app.w.projects[0].jobs.len(), 2);
    assert!(app.w.projects[0].shots[0].anchor_asset.is_none());
    assert_eq!(
        app.control_mcp("generation.mcp_pending", json!({}))
            .unwrap()["jobs"][0]["generation"]["preparation_id"],
        anchor_token
    );
    let anchor_source = directory.path().join("assets/scene-anchor.png");
    image(&anchor_source, 100);
    let anchor_asset = attach(
        &mut app,
        &import_params(&project, &anchor_token, &anchor_remote, &anchor_source),
    );
    let before_conflicting_preparation = serde_json::to_value(&app.w).unwrap();
    app.control_tick();
    let blocked = app
        .control_generation("scene.status", json!({"render_id":render}))
        .unwrap();
    assert_eq!(blocked["status"], "blocked");
    assert!(!blocked["error"].as_str().unwrap().is_empty());
    assert_eq!(
        serde_json::to_value(&app.w).unwrap(),
        before_conflicting_preparation
    );
    assert_eq!(app.w.projects[0].jobs.len(), 2);
    assert!(app.w.projects[0].shots[0].use_anchor);
    app.control_command(
        "shots.update",
        json!({"operation_id":id(),"project_id":project,"shot_id":shot,"use_anchor":false}),
    )
    .unwrap();
    let resumed = app
        .control_generation("scene.resume", json!({"render_id":render,"confirm":true}))
        .unwrap();
    assert_eq!(resumed["render_id"], render);
    assert_eq!(resumed["status"], "running");
    let video_job = await_scene_job(&mut app, &render, 3);
    assert_eq!(video_job.kind, Kind::Video);
    let request = &video_job.mcp.as_ref().unwrap().request;
    assert_eq!(request.media_refs.len(), 1);
    assert_eq!(request.media_refs[0].asset_id, cast_asset);
    assert!(request.first_frame.is_none());
    assert_eq!(
        app.w.projects[0].shots[0].anchor_asset.as_deref(),
        Some(anchor_asset.as_str())
    );
    let video_token = video_job.submission_id;
    let video_call = app
        .control_mcp(
            "generation.mcp_bind",
            bind_params(
                &project,
                &video_token,
                json!([{"asset_id":cast_asset,"sha256":fingerprint(&cast_source),"remote_asset_id":cast_remote}]),
            ),
        )
        .unwrap();
    assert_eq!(video_call["call"]["operationId"], video_token);
    assert_eq!(
        video_call["call"]["input"]["references"],
        json!([{"type":"image","source":format!("asset:{cast_remote}"),"name":"captain"}])
    );
    assert!(video_call["call"]["input"].get("start_frame").is_none());
    let video_remote = id();
    complete(&mut app, &project, &video_token, &video_remote);
    app.control_tick();
    assert_eq!(
        app.control_generation("scene.status", json!({"render_id":render}))
            .unwrap()["status"],
        "running"
    );
    assert!(app.w.projects[0].shots[0].video_asset.is_none());
    let video_source = directory.path().join("assets/scene-video.mp4");
    video(&video_source);
    let video_asset = attach(
        &mut app,
        &import_params(&project, &video_token, &video_remote, &video_source),
    );
    app.control_tick();
    let finished = app
        .control_generation("scene.status", json!({"render_id":render}))
        .unwrap();
    assert_eq!(finished["status"], "completed");
    assert_eq!(finished["tasks"].as_array().unwrap().len(), 2);
    let document = &app.w.projects[0];
    assert_eq!((document.jobs.len(), document.assets.len()), (3, 3));
    assert!(document.jobs.iter().all(|job| job.downloaded));
    assert_eq!(
        document.shots[0].anchor_asset.as_deref(),
        Some(anchor_asset.as_str())
    );
    assert_eq!(
        document.shots[0].video_asset.as_deref(),
        Some(video_asset.as_str())
    );
    assert!(app
        .control_mcp("generation.mcp_pending", json!({}))
        .unwrap()["jobs"]
        .as_array()
        .unwrap()
        .is_empty());
    let before_restart = serde_json::to_value(&app.w).unwrap();
    app = restart(app, directory.path());
    let replay = app
        .control_generation("scene.render", render_params)
        .unwrap();
    assert_eq!(replay["render_id"], render);
    assert_eq!(replay["status"], "completed");
    app.events();
    app.control_tick();
    assert_eq!(serde_json::to_value(&app.w).unwrap(), before_restart);
    assert_eq!(
        app.control_generation("scene.status", json!({"render_id":render}))
            .unwrap(),
        finished
    );
    assert!(app.busy.is_empty());
}

#[test]
fn saved_combined_omni_request_cannot_bind_or_lose_either_frozen_input() {
    let (directory, mut app, project, shot) = owner();
    let cast_source = directory.path().join("assets/saved-cast.png");
    let anchor_source = directory.path().join("assets/saved-anchor.png");
    image(&cast_source, 20);
    image(&anchor_source, 100);
    let cast = Asset {
        id: id(),
        path: cast_source.to_string_lossy().into(),
        kind: Kind::Image,
        ..Default::default()
    };
    let anchor = Asset {
        id: id(),
        path: anchor_source.to_string_lossy().into(),
        kind: Kind::Image,
        ..Default::default()
    };
    let prompt = app.w.projects[0].shots[0].description.clone();
    let mut inputs = crate::inputs::CompiledInputs {
        authored_prompt: prompt.clone(),
        effective_prompt: prompt.clone(),
        references: vec![
            crate::inputs::reference(&cast, None, "captain".into(), "Character").unwrap(),
        ],
        first_frame: Some(
            crate::inputs::reference(&anchor, None, "start-frame".into(), "Exact first frame")
                .unwrap(),
        ),
        ..Default::default()
    };
    crate::inputs::freeze_files(directory.path(), &mut inputs).unwrap();
    let token = id();
    let request = api::Request {
        kind: Kind::Video,
        model: "flux-3-omni".into(),
        prompt: prompt.clone(),
        submission_id: token.clone(),
        seconds: 5,
        aspect_ratio: "16:9".into(),
        resolution: "hd".into(),
        media_refs: inputs.references.clone(),
        first_frame: inputs.first_frame.clone(),
        ..Default::default()
    };
    app.w.projects[0].shots[0].anchor_asset = Some(anchor.id.clone());
    app.w.projects[0].shots[0].asset = Some(anchor.id.clone());
    app.w.projects[0].shots[0].use_anchor = true;
    app.w.projects[0].assets = vec![cast.clone(), anchor.clone()];
    // A request saved before the live provider restriction must still fail admission at bind.
    app.w.projects[0].jobs.push(Job {
        id: token.clone(),
        submission_id: token.clone(),
        kind: Kind::Video,
        status: "awaiting_agent".into(),
        backend: Backend::BflStudio,
        base: crate::bfl::BASE.into(),
        model: "flux-3-omni".into(),
        shot: Some(shot),
        prompt,
        input_snapshot: Some(inputs),
        mcp: Some(Box::new(McpJob {
            request,
            ..Default::default()
        })),
        ..Default::default()
    });
    assert!(app.save());
    app = restart(app, directory.path());
    let before = serde_json::to_value(&app.w).unwrap();
    let bindings = bind_params(
        &project,
        &token,
        json!([
            {"asset_id":cast.id,"sha256":fingerprint(&cast_source),"remote_asset_id":id()},
            {"asset_id":anchor.id,"sha256":fingerprint(&anchor_source),"remote_asset_id":id()}
        ]),
    );
    for _ in 0..2 {
        let error = app
            .control_mcp("generation.mcp_bind", bindings.clone())
            .unwrap_err();
        assert_eq!(error, studio_mcp::OMNI_START_FRAME_CONFLICT);
        assert_eq!(serde_json::to_value(&app.w).unwrap(), before);
        assert_eq!(
            serde_json::to_value(app.store.load().unwrap()).unwrap(),
            before
        );
    }
    app = restart(app, directory.path());
    assert_eq!(serde_json::to_value(&app.w).unwrap(), before);
    let saved = app.w.projects[0].jobs[0].mcp.as_ref().unwrap();
    assert!(saved.call.is_none());
    assert!(saved.bindings.is_empty());
    assert_eq!(saved.request.media_refs[0].asset_id, cast.id);
    assert_eq!(
        saved.request.first_frame.as_ref().unwrap().asset_id,
        anchor.id
    );
}

#[test]
fn incoming_studio_video_preserves_an_intervening_trim_and_export_cut_through_restart() {
    let (dir, mut app, project, shot) = owner();
    let path = dir.path().join("assets/original.mp4");
    video(&path);
    let original = id();
    let info = crate::continuity::probe(&path).unwrap();
    let trim = crate::continuity::ShotEdit {
        asset_id: original.clone(),
        in_frame: 1,
        out_frame: 3,
        fps_num: info.fps_num,
        fps_den: info.fps_den,
    };
    app.pm().assets.push(Asset {
        id: original.clone(),
        path: path.to_string_lossy().into_owned(),
        kind: Kind::Video,
        video_info: Some(info),
        ..Default::default()
    });
    app.pm().shots[0].video_asset = Some(original.clone());
    let prepared = prepare(&mut app, json!({"shot_id":shot,"kind":"Video"}));
    let token = prepared.request.submission_id.clone();
    app.control_mcp(
        "generation.mcp_bind",
        bind_params(&project, &token, json!([])),
    )
    .unwrap();
    app.pm().shots[0].edit = Some(trim.clone());
    assert!(app.save());
    let remote = id();
    complete(&mut app, &project, &token, &remote);
    let source = dir.path().join("assets/alternate.mp4");
    video(&source);
    let params = import_params(&project, &token, &remote, &source);
    let candidate = attach(&mut app, &params);
    assert_ne!(original, candidate);
    app = restart(app, dir.path());
    let clip = |p: &Project| {
        crate::sequence::Timeline::new(&p.shots, &p.assets)
            .clips
            .remove(0)
    };
    assert_eq!(clip(app.p()).video.unwrap().id, original);
    assert_eq!(clip(app.p()).source_start, trim.start());
    assert_eq!(clip(app.p()).duration, trim.duration());
    assert_eq!(
        app.control_mcp("generation.mcp_import", params).unwrap()["asset_id"],
        candidate
    );
    app.pm().select_shot_output(&shot, &candidate).unwrap();
    assert!(app.p().shots[0].edit.is_none());
    app.pm().select_shot_output(&shot, &original).unwrap();
    assert!(app.save());
    app = restart(app, dir.path());
    assert_eq!(app.p().shots[0].edit, Some(trim));
    assert_eq!(clip(app.p()).video.unwrap().id, original);
    assert_eq!(app.p().jobs.len(), 1);
}
