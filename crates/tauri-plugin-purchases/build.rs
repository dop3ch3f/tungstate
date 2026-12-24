// No commands for the window: buying goes through the app's Rust, which
// keeps what the store said and decides what is unlocked.
const COMMANDS: &[&str] = &[];

fn main() {
    tauri_plugin::Builder::new(COMMANDS)
        .android_path("android")
        .ios_path("ios")
        .build();
}
