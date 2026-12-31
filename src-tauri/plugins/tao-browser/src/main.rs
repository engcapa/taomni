#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> std::io::Result<()> {
    taomni_plugin_tao_browser::serve_stdio()
}
