#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod speedtest;

use tauri::ipc::Channel;

#[tauri::command]
async fn run_speedtest(
    on_progress: Channel<speedtest::Progress>,
) -> Result<speedtest::Summary, String> {
    speedtest::run(move |p| {
        let _ = on_progress.send(p);
    })
    .await
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![run_speedtest])
        .run(tauri::generate_context!())
        .expect("failed to start Wi-Fi Speed Tester");
}
