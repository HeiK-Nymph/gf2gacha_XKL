use crate::exchange;
use serde_json::{json, Value};
use std::ffi::c_void;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use winreg::enums::*;
use winreg::{RegKey, RegValue};

const INTERNET_SETTINGS: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";
const NAMES: [&str; 4] = ["ProxyEnable", "ProxyServer", "ProxyOverride", "AutoConfigURL"];
const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn WaitForSingleObject(handle: *mut c_void, timeout: u32) -> u32;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}

fn notify_proxy_change() {
    unsafe {
        let lib = LoadLibraryW("wininet.dll\0".encode_utf16().collect::<Vec<u16>>().as_ptr());
        if lib.is_null() {
            return;
        }
        let proc = GetProcAddress(lib, b"InternetSetOptionW\0".as_ptr());
        if proc.is_null() {
            return;
        }
        let f: unsafe extern "system" fn(*mut c_void, u32, *const c_void, u32) -> i32 =
            std::mem::transmute(proc);
        f(std::ptr::null_mut(), 39, std::ptr::null(), 0);
        f(std::ptr::null_mut(), 37, std::ptr::null(), 0);
    }
}

fn type_code(t: &RegType) -> u32 {
    if *t == REG_SZ {
        1
    } else if *t == REG_EXPAND_SZ {
        2
    } else if *t == REG_DWORD {
        4
    } else if *t == REG_DWORD_BIG_ENDIAN {
        5
    } else if *t == REG_LINK {
        6
    } else if *t == REG_MULTI_SZ {
        7
    } else if *t == REG_QWORD {
        11
    } else if *t == REG_NONE {
        0
    } else {
        3
    }
}

fn type_from_code(code: u32) -> RegType {
    match code {
        1 => REG_SZ,
        2 => REG_EXPAND_SZ,
        4 => REG_DWORD,
        5 => REG_DWORD_BIG_ENDIAN,
        6 => REG_LINK,
        7 => REG_MULTI_SZ,
        11 => REG_QWORD,
        0 => REG_NONE,
        _ => REG_BINARY,
    }
}

fn open_key(access: u32) -> Result<RegKey, String> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(INTERNET_SETTINGS, access)
        .map_err(|e| format!("打开系统代理设置失败: {e}"))
}

pub fn capture_snapshot(server: &str) -> Result<Value, String> {
    let key = open_key(KEY_READ)?;
    let mut previous = serde_json::Map::new();
    for name in NAMES {
        match key.get_raw_value(name) {
            Ok(v) => {
                previous.insert(
                    name.to_owned(),
                    json!({"exists": true, "type": type_code(&v.vtype), "bytes": v.bytes}),
                );
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                previous.insert(name.to_owned(), json!({"exists": false}));
            }
            Err(e) => return Err(format!("读取系统代理设置失败: {e}")),
        }
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    Ok(json!({
        "schema": 2,
        "created_at": now,
        "server": server,
        "previous": Value::Object(previous),
    }))
}

pub fn write_snapshot(path: &Path, snapshot: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(snapshot).map_err(|e| e.to_string())?;
    exchange::atomic(path, &bytes).map_err(|e| e.to_string())
}

pub fn load_snapshot(path: &Path) -> Result<Value, String> {
    let data = fs::read(path).map_err(|e| format!("读取代理快照失败: {e}"))?;
    let value: Value = serde_json::from_slice(&data).map_err(|e| format!("读取代理快照失败: {e}"))?;
    if value.get("server").is_none() || !value.get("previous").map_or(false, Value::is_object) {
        return Err("代理快照缺少必需字段".into());
    }
    Ok(value)
}

fn decode_sz(bytes: &[u8]) -> String {
    let words: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|c| *c != 0)
        .collect();
    String::from_utf16_lossy(&words)
}

fn encode_sz(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect()
}

fn decode_dword(bytes: &[u8]) -> u32 {
    let mut b = [0u8; 4];
    for (i, byte) in bytes.iter().take(4).enumerate() {
        b[i] = *byte;
    }
    u32::from_le_bytes(b)
}

pub fn current_manual_proxy() -> Result<(u32, String), String> {
    let key = open_key(KEY_READ)?;
    let enabled = key
        .get_raw_value("ProxyEnable")
        .map(|v| decode_dword(&v.bytes))
        .unwrap_or(0);
    let server = key
        .get_raw_value("ProxyServer")
        .map(|v| decode_sz(&v.bytes))
        .unwrap_or_default();
    Ok((enabled, server))
}

fn merge_proxy_override(value: &str) -> String {
    let mut items: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for part in value.split(';') {
        let item = part.trim();
        let key = item.to_ascii_lowercase();
        if !item.is_empty() && seen.insert(key) {
            items.push(item.to_owned());
        }
    }
    if !seen.contains("<local>") {
        items.push("<local>".into());
    }
    items.join(";")
}

pub fn apply_manual_proxy(server: &str) -> Result<(), String> {
    let key = open_key(KEY_READ | KEY_SET_VALUE)?;
    let previous_override = key
        .get_raw_value("ProxyOverride")
        .map(|v| decode_sz(&v.bytes))
        .unwrap_or_default();
    let set = |name: &str, bytes: Vec<u8>, vtype: RegType| -> Result<(), String> {
        key.set_raw_value(name, &RegValue { bytes, vtype })
            .map_err(|e| format!("写入系统代理设置失败: {e}"))
    };
    set("ProxyEnable", 1u32.to_le_bytes().to_vec(), REG_DWORD)?;
    set("ProxyServer", encode_sz(server), REG_SZ)?;
    set(
        "ProxyOverride",
        encode_sz(&merge_proxy_override(&previous_override)),
        REG_SZ,
    )?;
    let _ = key.delete_value("AutoConfigURL");
    let (enabled, current) = current_manual_proxy()?;
    if enabled != 1 || current != server {
        return Err("ProxyEnable/ProxyServer 未生效（可能被组策略覆盖）".into());
    }
    notify_proxy_change();
    Ok(())
}

pub fn owned_by_us(snapshot: &Value) -> bool {
    let Ok((enabled, server)) = current_manual_proxy() else {
        return false;
    };
    enabled == 1 && server == snapshot["server"].as_str().unwrap_or("")
}

pub fn restore_snapshot(snapshot: &Value) -> Result<bool, String> {
    if !owned_by_us(snapshot) {
        return Ok(false);
    }
    let key = open_key(KEY_SET_VALUE)?;
    let previous = snapshot["previous"].as_object().ok_or("快照格式错误")?;
    for name in NAMES {
        let item = &previous[name];
        if item["exists"].as_bool().unwrap_or(false) {
            let bytes: Vec<u8> = item["bytes"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_u64().map(|n| n as u8))
                        .collect()
                })
                .unwrap_or_default();
            let vtype = type_from_code(item["type"].as_u64().unwrap_or(1) as u32);
            key.set_raw_value(name, &RegValue { bytes, vtype })
                .map_err(|e| format!("恢复系统代理设置失败: {e}"))?;
        } else {
            let _ = key.delete_value(name);
        }
    }
    notify_proxy_change();
    Ok(true)
}

fn cleanup_files(paths: &[&Path]) {
    for p in paths {
        let _ = fs::remove_file(p);
    }
}

pub struct Lease {
    pub server: String,
    pub snapshot: Value,
    pub snapshot_path: PathBuf,
    pub ready_path: PathBuf,
    pub stop_path: PathBuf,
    pub child: Option<Child>,
}

impl Lease {
    pub fn close(&mut self) {
        match restore_snapshot(&self.snapshot) {
            Ok(_) => {
                let _ = fs::write(&self.stop_path, b"");
                if let Some(mut child) = self.child.take() {
                    for _ in 0..20 {
                        if let Ok(Some(_)) = child.try_wait() {
                            break;
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                }
                cleanup_files(&[
                    &self.snapshot_path,
                    &self.ready_path,
                    &self.stop_path,
                ]);
            }
            Err(_) => {
                // Keep the watchdog alive as fallback when restore failed.
            }
        }
    }
}

pub fn spawn_watchdog(
    snapshot_path: &Path,
    ready_path: &Path,
    stop_path: &Path,
) -> Option<Child> {
    let exe = std::env::current_exe().ok()?;
    let child = Command::new(exe)
        .args([
            "--proxy-watchdog".into(),
            std::process::id().to_string(),
            snapshot_path.to_string_lossy().to_string(),
            ready_path.to_string_lossy().to_string(),
            stop_path.to_string_lossy().to_string(),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let mut child = child;
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while std::time::Instant::now() < deadline {
        if ready_path.is_file() {
            return Some(child);
        }
        if let Ok(Some(_)) = child.try_wait() {
            return None;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

pub fn start_lease(server: &str, runtime_dir: &Path) -> Result<Lease, String> {
    let _ = fs::create_dir_all(runtime_dir);
    let token = format!(
        "{}-{:x}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
            & 0xffff_ffff
    );
    let snapshot_path = runtime_dir.join(format!("gf2-proxy-{token}.json"));
    let ready_path = runtime_dir.join(format!("gf2-proxy-{token}.ready"));
    let stop_path = runtime_dir.join(format!("gf2-proxy-{token}.stop"));
    let snapshot = capture_snapshot(server)?;
    write_snapshot(&snapshot_path, &snapshot)?;
    let child = spawn_watchdog(&snapshot_path, &ready_path, &stop_path);
    let Some(child) = child else {
        cleanup_files(&[&snapshot_path, &ready_path, &stop_path]);
        crate::diagnostics::event("system proxy unchanged: recovery watchdog unavailable");
        return Err("代理看门狗启动失败，已取消本次系统代理切换。详情请查看运行日志。".into());
    };
    crate::diagnostics::event("proxy recovery watchdog ready");
    if let Err(e) = apply_manual_proxy(server) {
        let _ = restore_snapshot(&snapshot);
        let _ = fs::write(&stop_path, b"");
        cleanup_files(&[&snapshot_path, &ready_path, &stop_path]);
        return Err(e);
    }
    Ok(Lease {
        server: server.to_owned(),
        snapshot,
        snapshot_path,
        ready_path,
        stop_path,
        child: Some(child),
    })
}

fn parse_watchdog_args(args: &[String]) -> Option<(u32, PathBuf, PathBuf, PathBuf)> {
    // argv: <exe> --proxy-watchdog <parent_pid> <snapshot> <ready> <stop>
    if args.len() < 6 || args[1] != "--proxy-watchdog" {
        return None;
    }
    let parent_pid = args[2].parse::<u32>().ok()?;
    Some((
        parent_pid,
        PathBuf::from(&args[3]),
        PathBuf::from(&args[4]),
        PathBuf::from(&args[5]),
    ))
}

pub fn run_watchdog(args: &[String]) {
    let Some((parent_pid, snapshot_path, ready_path, stop_path)) =
        parse_watchdog_args(args)
    else {
        return;
    };
    let snapshot = match load_snapshot(&snapshot_path) {
        Ok(v) => v,
        Err(_) => return,
    };
    let handle = unsafe { OpenProcess(0x0010_0000, 0, parent_pid) };
    if handle.is_null() {
        restore_until_released(&snapshot, &snapshot_path, &ready_path, &stop_path);
        return;
    }
    let _ = fs::write(&ready_path, std::process::id().to_string());
    loop {
        if stop_path.exists() {
            unsafe {
                CloseHandle(handle);
            }
            return;
        }
        let result = unsafe { WaitForSingleObject(handle, 200) };
        if result == 0 {
            restore_until_released(&snapshot, &snapshot_path, &ready_path, &stop_path);
            unsafe {
                CloseHandle(handle);
            }
            return;
        }
        if result != 258 {
            unsafe {
                CloseHandle(handle);
            }
            return;
        }
    }
}

fn restore_until_released(
    snapshot: &Value,
    snapshot_path: &Path,
    ready_path: &Path,
    stop_path: &Path,
) {
    loop {
        match restore_snapshot(snapshot) {
            Ok(_) => {
                cleanup_files(&[snapshot_path, ready_path, stop_path]);
                return;
            }
            Err(_) => {}
        }
        thread::sleep(Duration::from_secs(2));
    }
}

/// Repair leftover proxy settings pointing at a dead local tool port.
pub fn repair_stale_local_proxy() -> bool {
    let Ok((enabled, server)) = current_manual_proxy() else {
        return false;
    };
    if enabled != 1 || server.is_empty() {
        return false;
    }
    let mut ports = Vec::new();
    for item in server.split(';') {
        let endpoint = item
            .split('=')
            .last()
            .unwrap_or("")
            .trim()
            .trim_start_matches("http://")
            .trim_start_matches("https://");
        let Some((host, port_text)) = endpoint.rsplit_once(':') else {
            return false;
        };
        if host != "127.0.0.1" && !host.eq_ignore_ascii_case("localhost") {
            return false;
        }
        let Ok(port) = port_text.parse::<u16>() else {
            return false;
        };
        if !(8080..8180).contains(&port) {
            return false;
        }
        ports.push(port);
    }
    if ports.is_empty()
        || ports
            .iter()
            .any(|port| std::net::TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], *port)),
                Duration::from_millis(200),
            )
            .is_ok())
    {
        return false;
    }
    let Ok(key) = open_key(KEY_SET_VALUE) else {
        return false;
    };
    if key
        .set_raw_value(
            "ProxyEnable",
            &RegValue {
                bytes: 0u32.to_le_bytes().to_vec(),
                vtype: REG_DWORD,
            },
        )
        .is_err()
    {
        return false;
    }
    notify_proxy_change();
    true
}


#[test]
fn watchdog_argv_contract() {
    let args: Vec<String> = [
        "gf2gacha_XKL.exe",
        "--proxy-watchdog",
        "1234",
        "snapshot.json",
        "ready.txt",
        "stop.txt",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let parsed = parse_watchdog_args(&args).unwrap();
    assert_eq!(parsed.0, 1234);
    assert_eq!(parsed.1, PathBuf::from("snapshot.json"));
    assert_eq!(parsed.2, PathBuf::from("ready.txt"));
    assert_eq!(parsed.3, PathBuf::from("stop.txt"));
    assert!(parse_watchdog_args(&args[..5]).is_none());
    assert!(parse_watchdog_args(&[args[0].clone(), "wrong".into(), args[2].clone(), args[3].clone(), args[4].clone(), args[5].clone()]).is_none());
}
