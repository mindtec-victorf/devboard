/// Runs Tauri's build step: reads `tauri.conf.json`, embeds the icons and the Windows resources, and generates the app context `main.rs` loads.
fn main() {
    tauri_build::build()
}
