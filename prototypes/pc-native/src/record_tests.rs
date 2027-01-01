use super::*;
use exchange::{commit, export, preview};
use std::path::Path;
#[test]
fn exchange_roundtrip() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "xkl-交换-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    fs::create_dir(&dir)?;
    let cat = catalog();
    let source = dir.join("input.json");
    let raw = json!({"3":[{"item":1013,"pool_id":12,"time":1700000000},{"item":999,"pool_id":12,"time":1700000000}],"4":[{"item":888,"pool_id":10,"time":1700000300}]});
    fs::write(&source, raw.to_string())?;
    let ingest = |id, path: &Path, kind| commit(&dir, id, preview(path, kind, false, &cat)?);
    ingest("1010", &source, "raw_json")?;
    let original = records::load(&dir, "1010")?;
    assert_eq!(
        original["character_pool"][0]["data"]["list"][0]["item"],
        999
    );
    ingest("1010", &source, "raw_json")?;
    assert_eq!(records::load(&dir, "1010")?, original);
    assert!(dir.join("1010.json.bak").is_file());
    for (kind, ext, uid) in [("raw_json", "json", "1011"), ("mcc_excel", "xlsx", "1012")] {
        let p = dir.join(format!("out.{ext}"));
        fs::write(&p, export(&original, &cat, ext == "xlsx")?.bytes)?;
        ingest(uid, &p, kind)?;
        assert_eq!(records::load(&dir, uid)?, original);
    }
    fs::write(
        &source,
        r#"{"account":"1013","result":[[3,[[1013,0,0,0,12,1700000000]]]]}"#,
    )?;
    assert!(ingest("1011", &source, "ere_json").is_err());
    ingest("1013", &source, "ere_json")?;
    let mut book = rust_xlsxwriter::Workbook::new();
    let s = book.add_worksheet();
    s.set_name("定向采购")?;
    for (i, text) in ["名称", "类别", "时间", "备注"].iter().enumerate() {
        s.write_string(0, i as u16, *text)?;
    }
    s.write_string(1, 0, "莱娜")?
        .write_string(1, 1, "角色")?
        .write_string(1, 2, "2025-01-01 10:01:02")?
        .write_number(1, 3, 12.)?;
    let p = dir.join("ere.xlsx");
    book.save(&p)?;
    ingest("1014", &p, "ere_excel")?;
    assert_eq!(
        records::load(&dir, "1014")?["character_pool"][0]["data"]["list"][0]["item"],
        1013
    );
    fs::write(dir.join("1013.json"), b"{")?;
    assert!(ingest("1013", &source, "ere_json").is_err());
    assert_eq!(fs::read(dir.join("1013.json"))?, b"{");
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn save_merges_and_backs_up() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "xkl-save-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    fs::create_dir(&dir)?;
    let pages = |ts: &[i64]| json!([{"code":0,"message":"OK","data":{"list":ts.iter().map(|t| json!({"item":1,"pool_id":3,"time":t})).collect::<Vec<_>>(),"next":""}}]);
    let fresh = json!({"character_pool": pages(&[300, 200, 100]), "weapon_pool": pages(&[50])});
    let saved = records::save(&dir, "1001", &fresh)?;
    assert_eq!(saved["msg"], "保存抽卡记录成功");
    let newer = json!({"character_pool": pages(&[300, 250, 200]), "weapon_pool": pages(&[50, 40])});
    records::save(&dir, "1001", &newer)?;
    assert!(dir.join("1001.json.bak").is_file());
    assert!(!dir.join("1001.json.tmp").exists());
    let merged = records::load(&dir, "1001")?;
    let ts: Vec<i64> = merge::flatten_pages(&merged["character_pool"])
        .iter()
        .map(|r| r["time"].as_i64().unwrap())
        .collect();
    assert_eq!(ts, vec![300, 250, 200, 100]);
    let ts: Vec<i64> = merge::flatten_pages(&merged["weapon_pool"])
        .iter()
        .map(|r| r["time"].as_i64().unwrap())
        .collect();
    assert_eq!(ts, vec![50, 40]);
    let backup: Value = serde_json::from_slice(&fs::read(dir.join("1001.json.bak"))?)?;
    assert_eq!(merge::flatten_pages(&backup["character_pool"]).len(), 3);
    assert!(records::save(&dir, "1001", &json!([])).is_err());
    assert!(records::save(&dir, "../1001", &fresh).is_err());
    fs::write(dir.join("1001.json"), b"[]")?;
    assert!(records::save(&dir, "1001", &fresh).is_err());
    assert_eq!(fs::read(dir.join("1001.json"))?, b"[]");
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn exchange_preview_contract() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "xkl-preview-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    fs::create_dir(&dir)?;
    let cat = catalog();
    let source = dir.join("input.json");
    fs::write(
        &source,
        r#"{"3":[{"item":1013,"pool_id":3,"time":200},{"item":999,"pool_id":3,"time":100}],"4":[{"item":888,"pool_id":4,"time":50}],"5":[{"item":1,"pool_id":5,"time":10}],"8":[{"item":2,"pool_id":8,"time":20}]}"#,
    )?;
    let first_preview = preview(&source, "raw_json", false, &cat)?;
    assert_eq!(first_preview.order_bad, vec![3]);
    assert_eq!(
        exchange::skipped_text(&first_preview.pools),
        "初始采购 1 条、神秘箱 1 条"
    );
    let counts = exchange::supported_counts(&first_preview.pools);
    let total: usize = counts.iter().map(|c| c.2).sum();
    assert_eq!(total, 3);
    assert_eq!(
        exchange::order_hint(&first_preview.order_bad),
        "（注意：角色池 的时间顺序看起来是倒序，若统计不对请改用「导入RawJson(时间倒序)」）"
    );
    let reversed = preview(&source, "raw_json", true, &cat)?;
    assert_eq!(
        merge::flatten_pages(&json!([{"data":{"list":reversed.pools["3"]}}]))
            .iter()
            .map(|r| r["time"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![100, 200]
    );
    assert!(!reversed.order_bad.contains(&3));
    assert!(preview(&source, "unknown", false, &cat).is_err());
    let ingest = |uid| commit(&dir, uid, preview(&source, "raw_json", false, &cat)?);
    let first = ingest("1010")?;
    assert_eq!(first["status"], "success");
    assert_eq!(first["added"]["3"], 2);
    assert!(first["message"]
        .as_str()
        .unwrap()
        .contains("已跳过 初始采购 1 条、神秘箱 1 条"));
    let second = ingest("1010")?;
    assert_eq!(second["added"]["3"], 0);
    assert!(second["message"].as_str().unwrap().contains("新增 0 条"));
    assert!(dir.join("1010.json.bak").is_file());
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn delete_record_contract() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "xkl-delete-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    fs::create_dir(&dir)?;
    fs::write(dir.join("1001.json"), b"{}")?;
    fs::write(dir.join("1001.json.bak"), b"{}")?;
    fs::write(dir.join("1001.json.tmp"), b"{}")?;
    let invalid = delete_record(&dir, "../1001")?;
    assert_eq!(invalid["status"], "error");
    let missing = delete_record(&dir, "2002")?;
    assert_eq!(missing["message"], "本地没有 UID 2002 的记录");
    let ok = delete_record(&dir, "1001")?;
    assert_eq!(ok["status"], "success");
    assert_eq!(ok["removed"].as_array().unwrap().len(), 3);
    assert!(ok["message"].as_str().unwrap().contains("3 个文件"));
    assert!(!dir.join("1001.json").exists());
    assert!(!dir.join("1001.json.bak").exists());
    assert!(!dir.join("1001.json.tmp").exists());
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn protected_writes() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "xkl-writes-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    fs::create_dir(&dir)?;
    let sample = |t: i64| json!({"character_pool":[{"data":{"list":[{"item":1,"time":t}]}}]});
    let save = |n| records::save(&dir, "123", &sample(n));
    let path = dir.join("123.json");
    save(1)?;
    let original = fs::read(&path)?;
    let lock = records::lock(&dir)?;
    assert!(save(2).is_err());
    assert!(delete_record(&dir, "123").is_err());
    drop(lock);
    fs::create_dir(dir.join("123.json.bak"))?;
    assert!(save(2).is_err());
    fs::remove_dir(dir.join("123.json.bak"))?;
    assert!(records::save(&dir, "123", &json!({"character_pool":[{}]})).is_err());
    assert_eq!(fs::read(&path)?, original);
    for n in 2..=5 {
        save(n)?;
    }
    for (suffix, t) in [("bak", 4), ("bak.2", 3), ("bak.3", 2)] {
        let data: Value =
            serde_json::from_slice(&fs::read(dir.join(format!("123.json.{suffix}")))?)?;
        assert_eq!(data["character_pool"][0]["data"]["list"][0]["time"], t);
    }
    let before = fs::read(&path)?;
    let mut too_big = sample(6);
    too_big["character_pool"][0]["data"]["list"][0]["item"] =
        Value::String("x".repeat(16 * 1024 * 1024));
    assert!(records::save(&dir, "123", &too_big).is_err());
    assert_eq!(fs::read(&path)?, before);
    assert_eq!(
        delete_record(&dir, "123")?["removed"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn large_account_roundtrip() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "xkl-volume-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    fs::create_dir(&dir)?;
    for count in [100_000, 200_000] {
        let rows: Vec<_> = (0..count)
            .rev()
            .map(|time| json!({"item":1013,"time":time,"pool_id":3}))
            .collect();
        let data = json!({"character_pool":merge::pages(&rows)});
        drop(rows);
        let id = count.to_string();
        records::save(&dir, &id, &data)?;
        drop(data);
        let read = records::load(&dir, &id)?;
        let actual: usize = read["character_pool"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["data"]["list"].as_array().unwrap().len())
            .sum();
        assert_eq!(count, actual);
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}
#[test]
fn migration_no_clobber_and_backup_hint() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "xkl-recovery-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    fs::create_dir(&dir)?;
    let path = dir.join("123.json");
    let sample = include_bytes!("../../pc-rust/sample.json");
    fs::write(&path, b"broken")?;
    assert!(exchange::create_verified(&path, sample).is_err());
    assert_eq!(fs::read_dir(&dir)?.count(), 1);
    fs::write(dir.join("123.json.bak"), b"broken")?;
    fs::write(dir.join("123.json.bak.2"), sample)?;
    let r = records::read(&dir, Some("123"));
    assert_eq!(r["status"], "error");
    assert!(r["msg"].as_str().unwrap().contains("123.json.bak.2"));
    assert_eq!(fs::read(&path)?, b"broken");
    fs::remove_dir_all(dir)?;
    Ok(())
}
