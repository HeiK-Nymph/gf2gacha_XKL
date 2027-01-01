use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

static PATH: OnceLock<PathBuf> = OnceLock::new();
static LOCK: Mutex<()> = Mutex::new(());
const LIMIT: u64 = 2 * 1024 * 1024;

fn append(path: &Path, message: &str) -> io::Result<()> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if fs::metadata(path).is_ok_and(|m| m.len() >= LIMIT) {
        // Keep writing if another program has locked the previous log.
        let _ = fs::rename(path, path.with_extension("log.1"));
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(
        file,
        "[{} pid={}] {}",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"),
        std::process::id(),
        message
    )
}

pub fn init(path: &Path) -> io::Result<()> {
    let _ = PATH.set(path.to_owned());
    append(path, &format!("start version={}", crate::version::VERSION))?;
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(loc) = info.location() {
            event(&format!("panic {}:{}", loc.file(), loc.line()));
        } else {
            event("panic");
        }
        previous(info);
    }));
    Ok(())
}

pub fn event(message: &str) {
    if let Some(path) = PATH.get() {
        let _ = append(path, message);
    }
}

// Never log raw IPC arguments, responses, URLs or exception messages.
pub fn result(method: &str, failed: bool, elapsed: u128) {
    let name = match method {
        "get_record_list"
        | "import_record"
        | "export_record"
        | "delete_record"
        | "exchange_preview"
        | "exchange_import"
        | "export_raw_json"
        | "export_mcc_excel"
        | "get_announcement"
        | "get_version_info"
        | "get_update_status"
        | "mark_update_ok"
        | "dismiss_update_status"
        | "start_update"
        | "open_log_file"
        | "get_cached_images"
        | "prefetch_share_images"
        | "get_startup_ssr_data"
        | "get_ssr_data"
        | "load_ssr_data" => method,
        _ if !failed => return,
        _ => "other",
    };
    event(&format!(
        "{} {} {}ms",
        name,
        if failed { "error" } else { "ok" },
        elapsed
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotation_and_privacy() {
        let dir = std::env::temp_dir().join(format!(
            "gf2-log-test-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        ));
        fs::create_dir(&dir).unwrap();
        let p = dir.join("app.log");
        init(&p).unwrap();
        assert!(fs::read_to_string(&p).unwrap().contains("start version="));
        fs::File::create(&p).unwrap().set_len(LIMIT).unwrap();
        result("secret\nmalicious", true, 5);
        result("import_record", false, 9);
        let data = fs::read_to_string(&p).unwrap();
        assert!(data.contains("other error 5ms") && data.contains("import_record ok 9ms"));
        assert!(!data.contains("secret") && !data.contains("malicious"));
        let old = p.with_extension("log.1");
        assert_eq!(fs::metadata(&old).unwrap().len(), LIMIT);
        fs::remove_file(old).unwrap();
        fs::remove_file(p).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
