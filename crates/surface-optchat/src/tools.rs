use crate::{facts_from_output, Chat, Facts};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use surface_core::{diff_frames, encode_png};
use surface_runtime::{report_json, ActionReport, Session};

fn error(code: &str, detail: &str) -> Value {
    json!({"ok":false,"code":code,"detail":detail})
}

pub fn invoke(session: &mut Session, name: &str, input: &Value) -> Value {
    if !input.is_object() {
        return error("INVALID_INPUT", "tool input must be an object");
    }
    match name {
        "surface.inspect" => {
            let mut result = session.observation();
            result["ok"] = json!(true);
            result
        }
        "surface.tap" | "surface.type" | "surface.swipe" | "surface.scroll" | "surface.back"
        | "surface.open" | "surface.assert" | "surface.wait" | "surface.memory" => {
            let kind = name.trim_start_matches("surface.");
            if input.get("type").is_some_and(|v| v != kind) {
                return error("INVALID_INPUT", "tool conflicts with action type");
            }
            let mut action = input.clone();
            action["type"] = json!(kind);
            report_json(&session.act_json(
                &action,
                input.get("settle").and_then(Value::as_bool).unwrap_or(true),
            ))
        }
        "surface.screenshot" => {
            let frame = session.screenshot();
            let png = encode_png(&frame);
            json!({"ok":true,"frame":session.clock.frame,"revision":session.revision,
                "width":frame.width,"height":frame.height,"bytes":png.len(),"png_base64":STANDARD.encode(png),
                "checksum":checksum(&frame.pixels),"nav":session.nav_names(),"animating":session.animating()})
        }
        "surface.diff" => diff_value(session, input),
        "surface.recording" => json!({"ok":true,"recording":session.recording()}),
        "surface.script" => report_json(&session.run_script(input)),
        _ => error("UNKNOWN_TOOL", &format!("unknown tool {name}")),
    }
}

fn diff_value(session: &mut Session, input: &Value) -> Value {
    let Some(oracle) = input["oracle_png"].as_str().filter(|s| !s.is_empty()) else {
        return error("ORACLE_REQUIRED", "supply oracle_png as a base64 PNG");
    };
    let tolerance = match input.get("tolerance") {
        None => 0,
        Some(value) => match value.as_u64().and_then(|n| u8::try_from(n).ok()) {
            Some(n) => n,
            None => return error("INVALID_TOLERANCE", "expected integer 0 through 255"),
        },
    };
    match STANDARD.decode(oracle) {
        Ok(bytes) => diff_against(session, &bytes, tolerance),
        Err(_) => error("INVALID_ORACLE", "invalid base64 PNG"),
    }
}

pub fn run_subagent(
    chat: &mut Chat,
    session: &mut Session,
    task: &str,
) -> Result<ActionReport, String> {
    chat.append("subagent", format!("started: {task}"), Facts::excerpt(task))?;
    let task = task.to_lowercase();
    let report = if session.app.name == "CondoDesk"
        && ["ticket", "heating", "form"]
            .iter()
            .any(|key| task.contains(key))
    {
        session.run_script(&surface_runtime::condo_script())
    } else if task.trim() == "inspect" {
        let observation = session.observation();
        session.ok(&format!(
            "inspected revision {} (idle {})",
            observation["revision"], observation["idle"]
        ))
    } else {
        session.fail("unsupported scripted task")
    };
    let mut facts = facts_from_output("subagent", &report_json(&report));
    let detail = if report.ok && !report.claims.is_empty() {
        "completed".to_string()
    } else if report.ok {
        report.detail.clone()
    } else {
        format!("failed: {}", report.detail)
    };
    facts.excerpt = detail.clone();
    chat.append("subagent", detail, facts)?;
    Ok(report)
}

pub fn diff_against(session: &mut Session, oracle_png: &[u8], tolerance: u8) -> Value {
    let oracle = match surface_core::decode_png(oracle_png) {
        Ok(frame) => frame,
        Err(err) => return error("INVALID_ORACLE", &err),
    };
    let current = session.screenshot();
    let (stats, _) = diff_frames(&current, &oracle, tolerance);
    let ok = !stats.width_mismatch && stats.different == 0;
    let detail = if stats.width_mismatch {
        "image dimensions differ".to_string()
    } else {
        format!("{} of {} pixels differ", stats.different, stats.total)
    };
    json!({
        "ok": ok,
        "code": (!ok).then_some("VISUAL_MISMATCH"),
        "detail": detail,
        "different": stats.different,
        "total": stats.total,
        "width_mismatch": stats.width_mismatch,
    })
}

fn checksum(bytes: &[u8]) -> u32 {
    let mut hash = bytes.len() as u32;
    for byte in bytes.iter().step_by(64) {
        hash = hash.wrapping_mul(16777619) ^ u32::from(*byte);
    }
    hash
}
