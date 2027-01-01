use serde_json::{json, Value};
pub fn catalog() -> Value {
    let mut v: Value = serde_json::from_str(include_str!("../../../json/ssr.json")).unwrap();
    let sr: Value = serde_json::from_str(include_str!("../../../json/non_ssr.json")).unwrap();
    for k in ["SR_character", "SR_weapon", "R_weapon"] {
        v[k] = sr.get(k).cloned().unwrap_or_else(|| json!({}));
    }
    v
}
