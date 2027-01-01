pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const CHANNEL: &str = env!("GF2XKL_CHANNEL");
const BUILD_TEXT: &str = env!("GF2XKL_BUILD");

pub fn build() -> u64 {
    BUILD_TEXT.parse().expect("compiled build number")
}
