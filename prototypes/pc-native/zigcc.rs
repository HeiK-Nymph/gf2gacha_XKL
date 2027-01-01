fn main() {
    let zig = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().and_then(|p| p.parent()).map(|p| p.to_path_buf()))
        .map(|root| root.join("native-tools").join("ziglang").join("zig.exe"))
        .expect("zigcc path");
    let mut args = vec!["cc".to_string()];
    for arg in std::env::args().skip(1) {
        if arg == "--target=x86_64-pc-windows-gnu"
            || arg == "--target=x86_64-windows-gnu"
            || arg == "x86_64-pc-windows-gnu"
            || arg == "x86_64-windows-gnu"
        {
            args.push("-target".into());
            args.push("x86_64-windows-gnu".into());
        } else {
            args.push(arg);
        }
    }
    let status = std::process::Command::new(zig)
        .args(args)
        .status()
        .expect("run zig");
    std::process::exit(status.code().unwrap_or(1));
}
