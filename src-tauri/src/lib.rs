pub mod adapters;
#[path = "../../fixtures/homebrew/mod.rs"]
pub mod homebrew_fixture;
pub mod persistence;

#[tauri::command]
fn runtime_status() -> &'static str {
    "ok"
}

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![runtime_status])
        .run(tauri::generate_context!())
        .expect("error while running cartridge application");
}

#[cfg(test)]
mod tests {
    use super::runtime_status;

    #[test]
    fn runtime_status_reports_ok() {
        assert_eq!(runtime_status(), "ok");
    }
}
