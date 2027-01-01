fn main() {
    let status = std::process::Command::new("zig.exe")
        .arg("dlltool")
        .args(std::env::args().skip(1))
        .status()
        .expect("Zig must be on PATH");
    std::process::exit(status.code().unwrap_or(1))
}
