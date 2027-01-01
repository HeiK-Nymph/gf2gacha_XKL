use crate::{exchange, Result};
use serde_json::{json, Value};
use std::{fs, io::Read, path::Path};

pub fn handle(log: &Path, method: &str, current: &str, current_build: u64) -> Result<Value> {
    let path = log.with_file_name("update_state.json");
    let mut state = if path.try_exists()? {
        let mut bytes = Vec::new();
        fs::File::open(&path)?.take(65537).read_to_end(&mut bytes)?;
        if bytes.len() > 65536 {
            return Err("更新状态文件过大".into());
        }
        let value: Value = serde_json::from_slice(&bytes)?;
        if !value["phase"].is_string() {
            return Err("更新状态格式无效".into());
        }
        value
    } else {
        json!({"phase":"idle"})
    };
    let phase = state["phase"].as_str().unwrap_or("idle");
    let booted = phase == "switched"
        && state["to"] == current
        && state["target_build"].as_u64() == Some(current_build);
    let attention = matches!(
        phase,
        "starting"
            | "downloading"
            | "verified"
            | "extracted"
            | "switching"
            | "backed_up"
            | "installing"
            | "switched"
            | "health_check"
            | "failed"
            | "rolled_back"
            | "rollback_requested"
    ) && !booted
        && state["dismissed"] != true;
    match method {
        "get_update_status" => {
            return Ok(json!({
                "status":"success","phase":phase,"needs_attention":attention,
                // 手动回滚已取消；保留字段兼容旧前端，固定 false。
                "can_rollback":false,"rolled_back":phase=="rolled_back",
                "from":state["from"],"to":state["to"],"error":state["error"],"updater_log":log
            }))
        }
        "mark_update_ok" if booted => {
            state["phase"] = json!("ok");
            state["error"] = json!("");
        }
        "dismiss_update_status" if attention => state["dismissed"] = json!(true),
        "mark_update_ok" | "dismiss_update_status" => {
            return Ok(json!({"status":"success","changed":false}))
        }
        _ => return Err("不支持的更新操作".into()),
    }
    state["updated_at"] = json!(chrono::Utc::now().to_rfc3339());
    exchange::atomic(&path, &serde_json::to_vec(&state)?)?;
    Ok(json!({"status":"success","changed":true}))
}

#[test]
fn preserve_failure_and_only_confirm_matching_version() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "xkl-status-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    fs::create_dir(&dir)?;
    let log = dir.join("updater.log");
    let p = dir.join("update_state.json");
    let call = |method| handle(&log, method, "2.0.0-rc.1", 123);
    assert_eq!(call("get_update_status")?["needs_attention"], false);
    assert!(!p.exists());
    for phase in ["failed", "rolled_back", "switched", "downloading"] {
        let original = json!({"phase":phase,"to":"2.0.0","error":"test"}).to_string();
        fs::write(&p, &original)?;
        assert_eq!(call("mark_update_ok")?["changed"], false);
        assert_eq!(fs::read_to_string(&p)?, original);
        assert_eq!(call("get_update_status")?["needs_attention"], true);
        call("dismiss_update_status")?;
        assert_eq!(call("get_update_status")?["needs_attention"], false);
        assert_eq!(call("get_update_status")?["phase"], phase);
    }
    fs::write(
        &p,
        json!({"phase":"switched","to":"2.0.0-rc.1","target_build":123}).to_string(),
    )?;
    assert_eq!(call("mark_update_ok")?["changed"], true);
    assert_eq!(call("get_update_status")?["phase"], "ok");
    // 旧状态即使带 can_rollback=true、事务备份仍存在，也不再暴露手动回滚。
    let txn_dir = dir.join("updates").join("legacy-txn").join("backup");
    fs::create_dir_all(&txn_dir)?;
    fs::write(
        &p,
        json!({
            "phase":"switched","to":"2.0.0-rc.1","target_build":999,
            "txn_id":"legacy-txn","can_rollback":true,"error":"interrupted"
        })
        .to_string(),
    )?;
    let status = call("get_update_status")?;
    assert_eq!(status["can_rollback"], false);
    assert_eq!(status["needs_attention"], true);
    assert_eq!(status["phase"], "switched");
    fs::remove_dir_all(dir.join("updates"))?;
    fs::write(&p, "{")?;
    assert!(call("mark_update_ok").is_err());
    assert_eq!(fs::read_to_string(&p)?, "{");
    fs::remove_dir_all(dir)?;
    Ok(())
}
