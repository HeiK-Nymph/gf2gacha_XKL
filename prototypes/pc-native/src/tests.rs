use super::*;
#[test]
fn embedded_icons_contract() {
    assert!(embedded_image("https://static.gf2gacha-xkl.uk/images/character/1013.png")
        .is_some_and(|p| p == "/images/character/1013.png"));
    assert!(embedded_image("https://static.gf2gacha-xkl.uk/images/character/999999.png").is_none());
    assert!(embedded_image("https://static.gf2gacha-xkl.uk/images/character/../x.png").is_none());
    assert!(embedded_image("https://evil.example/images/character/1013.png").is_none());
    let res = cached_images(&json!([
        "https://static.gf2gacha-xkl.uk/images/character/1013.png",
        "https://static.gf2gacha-xkl.uk/images/character/1013.png",
        "https://static.gf2gacha-xkl.uk/images/character/999999.png"
    ]));
    assert_eq!(res["status"], "success");
    assert_eq!(res["count"], 1);
    assert_eq!(res["missing"], 1);
}

#[test]
fn gacha_no_capture_contract() {
    let cache = std::env::temp_dir().join(format!(
        "xkl-gacha-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    let res = gacha::get_gacha(&cache, json!({"ready": false}));
    assert_eq!(res["status"], "error");
    assert_eq!(res["code"], "no_capture");
    assert!(res["msg"].as_str().unwrap().contains("招募"));
    assert_eq!(res["capture"]["exists"], false);
    let _ = fs::remove_dir(cache);
}
