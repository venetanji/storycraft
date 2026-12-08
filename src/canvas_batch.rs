use crate::model::{Project, Workspace};
use crate::studio_node::NodeRun;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Serialize, Deserialize)]
pub struct BatchEntry {
    pub id: String,
    pub owner_project_id: String,
    pub concurrency: usize,
    pub approved_quote: Value,
    #[serde(default)]
    pub next_check_ms: u64,
    #[serde(default)]
    pub unchanged_checks: u32,
    #[serde(default)]
    pub error: String,
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Missing {key}"))
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn unavailable_message(diagnostic: &Value) -> String {
    let label = match diagnostic["kind"].as_str() {
        Some("rpc_rejection") => "Studio RPC reported a protocol rejection",
        Some("rpc_error") => "Studio RPC reported an error",
        Some("tool_result") => "Studio returned a tool error",
        Some("invalid_run_reply") => "Studio returned an incomplete run reply",
        Some("transport_timeout") => "Studio transport timed out",
        Some("transport_disconnected") => "Studio transport disconnected",
        Some("native_receipt_failed") => "Storycraft could not record the Studio run receipt",
        _ => "Studio response unavailable",
    };
    let mut message = label.to_string();
    for (field, description, bounds) in [
        ("rpc_code", "RPC", -32700..=-32000),
        ("tool_code", "tool code", 0..=9999),
        ("http_status", "HTTP", 400..=599),
    ] {
        if let Some(value) = diagnostic[field].as_i64().filter(|n| bounds.contains(n)) {
            message.push_str(&format!(" ({description} {value})"));
        }
    }
    if diagnostic["kind"] == "native_receipt_failed" {
        if let Some(id) = diagnostic["candidate_run_id"]
            .as_str()
            .and_then(|s| uuid::Uuid::parse_str(s).ok())
        {
            message.push_str(&format!(" (reported run {id})"));
        }
    }
    message.push_str(". Inspect this saved run or operation before further action.");
    message
}
pub fn terminal(status: &str) -> bool {
    matches!(
        status,
        "ready" | "completed" | "failed" | "cancelled" | "canceled" | "rejected"
    )
}
fn project<'a>(w: &'a Workspace, p: &Value) -> Result<&'a Project, String> {
    let id = text(p, "project_id")?;
    w.projects
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| "Project not found".into())
}

pub fn get(w: &Workspace, params: &Value) -> Result<Value, String> {
    let p = project(w, params)?;
    let id = text(params, "batch_id")?;
    let mut entries = Vec::new();
    for board in &p.board_library.boards {
        for card in &board.cards {
            for run in &card.runs {
                if let Some(batch) = &run.batch {
                    if batch.id == id && batch.owner_project_id == p.id {
                        entries.push(json!({"canvas_id":board.id,"node_id":card.id,"run":run}));
                    }
                }
            }
        }
    }
    if entries.is_empty() {
        return Err("Canvas batch not found in this project".into());
    }
    Ok(json!({"project_id":p.id,"batch_id":id,"entries":entries,"now_ms":now_ms()}))
}

pub fn mutate(w: &mut Workspace, method: &str, params: &Value) -> Result<Value, String> {
    mutate_at(w, method, params, now_ms())
}

fn mutate_at(w: &mut Workspace, method: &str, params: &Value, now: u64) -> Result<Value, String> {
    let project_id = text(params, "project_id")?.to_owned();
    if method == "canvas.batch_prepare" {
        let id = text(params, "operation_id")?.to_owned();
        let concurrency = params["concurrency"]
            .as_u64()
            .filter(|n| (1..=8).contains(n))
            .ok_or("Concurrency must be 1-8")? as usize;
        let entries = params["entries"]
            .as_array()
            .filter(|e| !e.is_empty() && e.len() <= 8)
            .ok_or("Choose 1-8 independent nodes")?;
        let p = project(w, params)?;
        let mut targets = HashSet::new();
        let mut operations = HashSet::new();
        let mut prepared = Vec::new();
        for entry in entries {
            let canvas = text(entry, "canvas_id")?;
            let node = text(entry, "node_id")?;
            let op = text(entry, "provider_operation_id")?;
            if uuid::Uuid::parse_str(op).is_err()
                || !operations.insert(op)
                || !targets.insert((canvas, node))
            {
                return Err("Batch targets and provider operation UUIDs must be unique".into());
            }
            if w.projects
                .iter()
                .flat_map(|p| &p.board_library.boards)
                .flat_map(|b| &b.cards)
                .flat_map(|c| &c.runs)
                .any(|r| r.operation == op)
            {
                return Err("Provider operation already belongs to a saved run".into());
            }
            let card = p
                .board_library
                .boards
                .iter()
                .find(|b| b.id == canvas)
                .and_then(|b| b.cards.iter().find(|c| c.id == node))
                .ok_or("Batch node is not on this project canvas")?;
            if card.runs.iter().any(|r| {
                !terminal(&r.status)
                    && r.batch
                        .as_ref()
                        .is_none_or(|b| b.owner_project_id == project_id)
            }) {
                return Err("A batch target already has an unfinished or unknown run".into());
            }
            let q = &entry["approved_quote"];
            let target = format!("{node}:{}", card.kind);
            let steps = q["steps"].as_array().ok_or("Quote steps are required")?;
            if !matches!(card.kind.as_str(), "image" | "sheet" | "video")
                || q["projectId"] != canvas
                || q["nodeId"] != node
                || q["mode"] != "node"
                || q["target"] != target
                || q["fresh"] != true
                || q["waiting"] != 0
                || !q["revision"].is_u64()
                || steps.len() != 1
                || steps[0]["key"] != target
                || q["quote"].as_str().is_none_or(|s| s.is_empty())
                || q["quote"] != q["detail"]["quote"]
                || q["maxCredits"]
                    .as_f64()
                    .is_none_or(|c| !c.is_finite() || c < 0.)
                || q["maxCredits"] != q["detail"]["credits"]
            {
                return Err(
                    "Batch requires fresh, ready, single-node quotes matching every target".into(),
                );
            }
            prepared.push((
                canvas.to_owned(),
                node.to_owned(),
                NodeRun {
                    operation: op.into(),
                    status: "pending".into(),
                    mode: "node".into(),
                    batch: Some(BatchEntry {
                        id: id.clone(),
                        owner_project_id: project_id.clone(),
                        concurrency,
                        approved_quote: q.clone(),
                        next_check_ms: 0,
                        unchanged_checks: 0,
                        error: String::new(),
                    }),
                    ..Default::default()
                },
            ));
        }
        let p = w.projects.iter_mut().find(|p| p.id == project_id).unwrap();
        for (canvas, node, run) in prepared {
            p.board_library
                .boards
                .iter_mut()
                .find(|b| b.id == canvas)
                .unwrap()
                .cards
                .iter_mut()
                .find(|c| c.id == node)
                .unwrap()
                .runs
                .push(run);
        }
        return get(w, &json!({"project_id":project_id,"batch_id":id}));
    }
    let batch_id = text(params, "batch_id")?;
    let provider_op = text(params, "provider_operation_id")?;
    if method == "canvas.batch_claim" {
        let p = project(w, params)?;
        let entries: Vec<_> = p
            .board_library
            .boards
            .iter()
            .flat_map(|b| &b.cards)
            .flat_map(|c| &c.runs)
            .filter(|r| {
                r.batch
                    .as_ref()
                    .is_some_and(|b| b.id == batch_id && b.owner_project_id == project_id)
            })
            .collect();
        let cap = entries
            .first()
            .and_then(|r| r.batch.as_ref())
            .ok_or("Batch not found")?
            .concurrency;
        if entries
            .iter()
            .filter(|r| r.status == "submission_unknown")
            .count()
            >= cap
        {
            return Ok(json!({"claimed":false}));
        }
    }
    let p = w
        .projects
        .iter_mut()
        .find(|p| p.id == project_id)
        .ok_or("Project not found")?;
    let expected_node = p
        .board_library
        .boards
        .iter()
        .flat_map(|b| &b.cards)
        .find(|c| {
            c.runs.iter().any(|r| {
                r.operation == provider_op
                    && r.batch
                        .as_ref()
                        .is_some_and(|b| b.id == batch_id && b.owner_project_id == project_id)
            })
        })
        .map(|c| c.id.clone())
        .ok_or("Batch entry not found")?;
    let run = p
        .board_library
        .boards
        .iter_mut()
        .flat_map(|b| &mut b.cards)
        .flat_map(|c| &mut c.runs)
        .find(|r| {
            r.operation == provider_op
                && r.batch
                    .as_ref()
                    .is_some_and(|b| b.id == batch_id && b.owner_project_id == project_id)
        })
        .ok_or("Batch entry not found")?;
    match method {
        "canvas.batch_reject" => {
            if run.status != "pending" || !run.run_id.is_empty() {
                return Err("Only an unclaimed entry can fail preflight".into());
            }
            run.status = "failed".into();
            run.batch.as_mut().unwrap().error =
                "Read or quote validation failed before submission. Review a fresh quote.".into();
            Ok(json!({"rejected_before_submission":true}))
        }
        "canvas.batch_claim" => {
            let claimed = run.status == "pending" && run.run_id.is_empty();
            if claimed {
                // Persist uncertainty before crossing the paid boundary. A crash never implies retry.
                run.status = "submission_unknown".into();
            }
            Ok(json!({"claimed":claimed}))
        }
        "canvas.batch_check" => {
            let batch = run.batch.as_mut().unwrap();
            let due =
                !run.run_id.is_empty() && !terminal(&run.status) && now >= batch.next_check_ms;
            if due {
                batch.next_check_ms = now.saturating_add(120_000);
            }
            Ok(json!({"due":due}))
        }
        "canvas.batch_record" => {
            if run.status == "pending" {
                return Err("Claim the entry before recording provider work".into());
            }
            let batch = run.batch.as_mut().unwrap();
            if params["unavailable"] == true {
                batch.error = unavailable_message(&params["diagnostic"]);
                batch.unchanged_checks = batch.unchanged_checks.saturating_add(1);
            } else {
                let id = text(params, "run_id")?;
                if uuid::Uuid::parse_str(id).is_err()
                    || (!run.run_id.is_empty() && run.run_id != id)
                {
                    return Err("Cannot change the saved provider run identity".into());
                }
                let status = text(params, "status")?;
                if !matches!(
                    status,
                    "pending"
                        | "submitted"
                        | "queued"
                        | "running"
                        | "processing"
                        | "active"
                        | "starting"
                        | "ready"
                        | "completed"
                        | "failed"
                        | "cancelled"
                        | "canceled"
                        | "rejected"
                        | "waiting_selection"
                        | "blocked"
                ) {
                    return Err("Unsupported Studio run status".into());
                }
                let outputs = params["outputs"].as_array().ok_or("Expected outputs")?;
                let mut seen = HashSet::new();
                if (matches!(status, "ready" | "completed") && outputs.is_empty())
                    || outputs.iter().any(|o| {
                        o["nodeId"] != expected_node
                            || o["assetId"].as_str().is_none_or(|id| {
                                uuid::Uuid::parse_str(id).is_err() || !seen.insert(id)
                            })
                            || o["requestId"]
                                .as_str()
                                .is_none_or(|id| uuid::Uuid::parse_str(id).is_err())
                            || !matches!(o["kind"].as_str(), Some("image" | "sheet" | "video"))
                    })
                {
                    return Err(
                        "Completed outputs must identify the matching node and provider UUIDs"
                            .into(),
                    );
                }
                if terminal(&run.status) && (run.status != status || run.outputs != *outputs) {
                    return Err("A terminal receipt cannot regress or replace outputs".into());
                }
                let changed = run.status != status || run.outputs != *outputs;
                batch.unchanged_checks = if changed {
                    0
                } else {
                    batch.unchanged_checks.saturating_add(1)
                };
                run.run_id = id.into();
                run.status = status.into();
                run.outputs = outputs.clone();
                batch.error.clear();
            }
            batch.next_check_ms = if terminal(&run.status) {
                0
            } else {
                now.saturating_add(30_000 * (1_u64 << batch.unchanged_checks.min(2)))
            };
            Ok(json!({"recorded":true,"next_check_ms":batch.next_check_ms}))
        }
        _ => Err("Unknown canvas batch command".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Workspace, Value, Value) {
        let mut w = Workspace::default();
        let board = uuid::Uuid::new_v4().to_string();
        w.projects[0].board_library.install(serde_json::from_value(json!({
            "id":board,"title":"Studio","source":"fixture","groups":[],"cards":[
                {"id":"one","name":"One","kind":"video","xy":[0,0],"inputs":["sheet"],"selected_asset":"accepted-take"},
                {"id":"sheet","name":"Identity","kind":"image","xy":[0,0],"selected_asset":"exact-sheet"}
            ]
        })).unwrap()).unwrap();
        let op = uuid::Uuid::new_v4().to_string();
        let quote = json!({"projectId":board,"nodeId":"one","mode":"node","target":"one:video","fresh":true,
            "revision":1,"waiting":0,"steps":[{"key":"one:video"}],"quote":"signed-quote","maxCredits":1,
            "detail":{"quote":"signed-quote","credits":1}});
        let params = json!({"project_id":w.projects[0].id,"operation_id":uuid::Uuid::new_v4().to_string(),"concurrency":4,
            "entries":[{"canvas_id":board,"node_id":"one","provider_operation_id":op,"approved_quote":quote}]});
        let base = json!({"project_id":w.projects[0].id,"batch_id":params["operation_id"],"provider_operation_id":op});
        (w, params, base)
    }
    fn record(base: &Value, run_id: &str, status: &str) -> Value {
        let mut p = base.clone();
        p["run_id"] = json!(run_id);
        p["status"] = json!(status);
        p["outputs"] = if matches!(status, "ready" | "completed") {
            json!([{"nodeId":"one","kind":"video","assetId":uuid::Uuid::new_v4().to_string(),"requestId":uuid::Uuid::new_v4().to_string()}])
        } else {
            json!([])
        };
        p
    }
    #[test]
    fn claims_persist_uncertainty_and_never_claim_twice_or_change_selected_media() {
        let (mut w, p, base) = fixture();
        mutate_at(&mut w, "canvas.batch_prepare", &p, 0).unwrap();
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_claim", &base, 0).unwrap()["claimed"],
            true
        );
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_claim", &base, 0).unwrap()["claimed"],
            false
        );
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite");
        let store = crate::store::Store::open(&path).unwrap();
        store.save(&w).unwrap();
        drop(store);
        let mut reopened = crate::store::Store::open(&path).unwrap().load().unwrap();
        assert_eq!(
            mutate_at(&mut reopened, "canvas.batch_claim", &base, 0).unwrap()["claimed"],
            false
        );
        let state = get(&reopened, &base).unwrap();
        assert_eq!(state["entries"][0]["run"]["status"], "submission_unknown");
        assert_eq!(
            state["entries"][0]["run"]["batch"]["approved_quote"],
            p["entries"][0]["approved_quote"]
        );
        assert_eq!(
            reopened.projects[0].board_library.boards[0].cards[0]
                .selected_asset
                .as_deref(),
            Some("accepted-take")
        );
        assert_eq!(
            reopened.projects[0].board_library.boards[0].cards[1]
                .selected_asset
                .as_deref(),
            Some("exact-sheet")
        );
    }
    #[test]
    fn known_provider_pending_is_not_an_unsubmitted_local_entry() {
        let (mut w, p, base) = fixture();
        mutate_at(&mut w, "canvas.batch_prepare", &p, 0).unwrap();
        mutate_at(&mut w, "canvas.batch_claim", &base, 0).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        mutate_at(
            &mut w,
            "canvas.batch_record",
            &record(&base, &id, "pending"),
            0,
        )
        .unwrap();
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_claim", &base, 0).unwrap()["claimed"],
            false
        );
    }

    #[test]
    fn preflight_failure_can_release_only_an_unclaimed_entry() {
        let (mut w, p, base) = fixture();
        mutate_at(&mut w, "canvas.batch_prepare", &p, 0).unwrap();
        mutate_at(&mut w, "canvas.batch_reject", &base, 0).unwrap();
        assert_eq!(
            get(&w, &base).unwrap()["entries"][0]["run"]["status"],
            "failed"
        );
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_claim", &base, 0).unwrap()["claimed"],
            false
        );
        let (mut w, p, base) = fixture();
        mutate_at(&mut w, "canvas.batch_prepare", &p, 0).unwrap();
        mutate_at(&mut w, "canvas.batch_claim", &base, 0).unwrap();
        assert!(mutate_at(&mut w, "canvas.batch_reject", &base, 0).is_err());
        assert_eq!(
            get(&w, &base).unwrap()["entries"][0]["run"]["status"],
            "submission_unknown"
        );
    }

    #[test]
    fn dispatch_cap_is_shared_by_concurrent_callers_and_unknown_acceptance_holds_its_slot() {
        let (mut w, mut p, base) = fixture();
        let mut card = w.projects[0].board_library.boards[0].cards[0].clone();
        card.id = "two".into();
        w.projects[0].board_library.boards[0].cards.push(card);
        let mut second = p["entries"][0].clone();
        second["node_id"] = json!("two");
        second["provider_operation_id"] = json!(uuid::Uuid::new_v4().to_string());
        second["approved_quote"]["nodeId"] = json!("two");
        second["approved_quote"]["target"] = json!("two:video");
        second["approved_quote"]["steps"][0]["key"] = json!("two:video");
        p["entries"].as_array_mut().unwrap().push(second.clone());
        p["concurrency"] = json!(1);
        mutate_at(&mut w, "canvas.batch_prepare", &p, 0).unwrap();
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_claim", &base, 0).unwrap()["claimed"],
            true
        );
        let mut other = base.clone();
        other["provider_operation_id"] = second["provider_operation_id"].clone();
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_claim", &other, 0).unwrap()["claimed"],
            false
        );
        let id = uuid::Uuid::new_v4().to_string();
        mutate_at(
            &mut w,
            "canvas.batch_record",
            &record(&base, &id, "active"),
            0,
        )
        .unwrap();
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_claim", &other, 0).unwrap()["claimed"],
            true
        );
    }
    #[test]
    fn polling_coalesces_concurrent_checks_and_backs_off_until_progress() {
        let (mut w, p, base) = fixture();
        mutate_at(&mut w, "canvas.batch_prepare", &p, 0).unwrap();
        mutate_at(&mut w, "canvas.batch_claim", &base, 0).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let r = record(&base, &id, "active");
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_record", &r, 1_000).unwrap()["next_check_ms"],
            31_000
        );
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_check", &base, 30_999).unwrap()["due"],
            false
        );
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_check", &base, 31_000).unwrap()["due"],
            true
        );
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_check", &base, 31_000).unwrap()["due"],
            false
        );
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_record", &r, 32_000).unwrap()["next_check_ms"],
            92_000
        );
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_record", &r, 92_000).unwrap()["next_check_ms"],
            212_000
        );
        assert_eq!(
            mutate_at(
                &mut w,
                "canvas.batch_record",
                &record(&base, &id, "running"),
                212_000
            )
            .unwrap()["next_check_ms"],
            242_000
        );
        mutate_at(
            &mut w,
            "canvas.batch_record",
            &record(&base, &id, "ready"),
            242_000,
        )
        .unwrap();
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_check", &base, u64::MAX).unwrap()["due"],
            false
        );
        assert!(mutate_at(
            &mut w,
            "canvas.batch_record",
            &record(&base, &id, "active"),
            242_001
        )
        .is_err());
    }
    #[test]
    fn complete_validation_precedes_reservations_and_blocks_conflicting_or_foreign_quotes() {
        for change in ["duplicate", "foreign", "waiting", "scope"] {
            let (mut w, mut p, _) = fixture();
            match change {
                "duplicate" => {
                    let e = p["entries"][0].clone();
                    p["entries"].as_array_mut().unwrap().push(e);
                }
                "foreign" => p["entries"][0]["approved_quote"]["projectId"] = json!("foreign"),
                "waiting" => p["entries"][0]["approved_quote"]["waiting"] = json!(1),
                _ => p["entries"][0]["approved_quote"]["mode"] = json!("all"),
            }
            assert!(mutate_at(&mut w, "canvas.batch_prepare", &p, 0).is_err());
            assert!(w.projects[0].board_library.boards[0].cards[0]
                .runs
                .is_empty());
        }
        let (mut w, p, base) = fixture();
        mutate_at(&mut w, "canvas.batch_prepare", &p, 0).unwrap();
        let mut fresh = p.clone();
        fresh["operation_id"] = json!(uuid::Uuid::new_v4().to_string());
        fresh["entries"][0]["provider_operation_id"] = json!(uuid::Uuid::new_v4().to_string());
        assert!(mutate_at(&mut w, "canvas.batch_prepare", &fresh, 0).is_err());
        let mut clone = w.projects[0].clone();
        clone.id = uuid::Uuid::new_v4().to_string();
        let mut foreign = base.clone();
        foreign["project_id"] = json!(clone.id);
        w.projects.push(clone);
        assert!(get(&w, &foreign).is_err());
        assert!(mutate_at(&mut w, "canvas.batch_claim", &foreign, 0).is_err());
    }
    #[test]
    fn recovery_keeps_the_existing_run_identity_and_unknown_error_never_releases_the_target() {
        let (mut w, p, base) = fixture();
        mutate_at(&mut w, "canvas.batch_prepare", &p, 0).unwrap();
        mutate_at(&mut w, "canvas.batch_claim", &base, 0).unwrap();
        let mut unavailable = base.clone();
        unavailable["unavailable"] = json!(true);
        unavailable["diagnostic"] = json!({
            "kind":"rpc_rejection","rpc_code":-32602,"http_status":422,
            "message":"secret-bearing provider data","tool_code":10000
        });
        mutate_at(&mut w, "canvas.batch_record", &unavailable, 0).unwrap();
        let saved = get(&w, &base).unwrap();
        assert_eq!(saved["entries"][0]["run"]["status"], "submission_unknown");
        assert_eq!(
            saved["entries"][0]["run"]["batch"]["error"],
            "Studio RPC reported a protocol rejection (RPC -32602) (HTTP 422). Inspect this saved run or operation before further action."
        );
        assert_eq!(
            mutate_at(&mut w, "canvas.batch_claim", &base, 1).unwrap()["claimed"],
            false
        );
        let id = uuid::Uuid::new_v4().to_string();
        mutate_at(
            &mut w,
            "canvas.batch_record",
            &record(&base, &id, "active"),
            0,
        )
        .unwrap();
        assert!(mutate_at(
            &mut w,
            "canvas.batch_record",
            &record(&base, &uuid::Uuid::new_v4().to_string(), "ready"),
            1
        )
        .is_err());
        assert_eq!(get(&w, &base).unwrap()["entries"][0]["run"]["run_id"], id);
        let mut wrong = record(&base, &id, "ready");
        wrong["outputs"] = json!([]);
        assert!(mutate_at(&mut w, "canvas.batch_record", &wrong, 2).is_err());
        wrong = record(&base, &id, "ready");
        wrong["outputs"][0]["nodeId"] = json!("foreign");
        assert!(mutate_at(&mut w, "canvas.batch_record", &wrong, 2).is_err());
    }
}
