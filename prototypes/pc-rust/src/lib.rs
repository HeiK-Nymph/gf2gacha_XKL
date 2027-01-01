use serde_json::{json, Value};
use std::ffi::{c_char, CStr, CString};

mod records;
use std::path::Path;

fn dispatch(req: &Value, dir: &Path) -> Value {
    let version = env!("CARGO_PKG_VERSION");
    match req["method"].as_str().unwrap_or_default() {
        "get_version_info" => json!({"status":"success","current_version":version,"has_update":false}),
        "get_record_list" => records::read(dir, None),
        "import_record" => records::read(dir, Some(req["args"][0].as_str().unwrap_or_default())),
        "get_startup_ssr_data" => {
            let catalog: Value = serde_json::from_str(include_str!("../../../json/ssr.json")).unwrap();
            json!({"status":"success","source":"local-proto","data":catalog})
        }
        "mark_update_ok" => json!({"status":"success","event":"probe-ready"}),
        "get_cached_images" => json!({"status":"success","images":{}}),
        "check_cert_status" | "get_key_export_status" | "get_capture_status" |
        "get_update_status" | "get_announcement" => json!({"status":"success","installed":false}),
        _ => json!({"status":"error","msg":"Offline prototype","message":"Offline prototype"})
    }
}

// Caller owns a NUL-terminated UTF-8 input and frees the returned string once.
#[no_mangle]
pub unsafe extern "C" fn query(input: *const c_char, folder: *const c_char, len: *mut i32) -> *mut c_char {
    let result = std::panic::catch_unwind(|| {
        let req: Value = serde_json::from_slice(CStr::from_ptr(input).to_bytes()).ok()?;
        let dir = Path::new(CStr::from_ptr(folder).to_str().ok()?);
        let result = dispatch(&req, dir);
        Some(format!("{{\"id\":{},\"result\":{}}}",req["id"].as_u64()?,result))
    }).ok().flatten().unwrap_or_else(|| "{}".into());
    *len = result.len() as i32;
    CString::new(result).unwrap().into_raw()
}

#[no_mangle]
pub unsafe extern "C" fn release(ptr: *mut c_char) {
    drop(CString::from_raw(ptr));
}

#[test]
fn offline_contract() {
    let call = |method, args: Value| dispatch(&json!({"method":method,"args":args}),Path::new("."));
    assert_eq!(call("import_record", json!(["../private"]))["status"], "error");
    assert_eq!(call("start_update", json!([]))["status"], "error");
    assert!(call("get_startup_ssr_data", json!([]))["data"]["SSR_character"].is_object());
}

