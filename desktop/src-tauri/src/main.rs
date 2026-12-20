#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::TcpStream;
use std::process::{Child, Command};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

// shortcut: chỉ chạy trên máy này - server Node nằm ở đường dẫn cố định
// (hoặc đặt biến môi trường AGENT_MEET_HOME). Muốn portable thì phải bundle
// node + server vào resource.
const DEFAULT_HOME: &str = r"C:\Users\admin\Documents\Default Project\agent-meet";

struct ServerChild(Mutex<Option<Child>>);

fn main() {
    let app = tauri::Builder::default()
        .setup(|app| {
            let home = std::env::var("AGENT_MEET_HOME").unwrap_or_else(|_| DEFAULT_HOME.to_string());
            let child = Command::new("node")
                .arg("server.js")
                .current_dir(&home)
                .spawn()
                .ok();
            app.manage(ServerChild(Mutex::new(child)));

            // Đợi server mở cổng (tối đa 5 giây) rồi mới mở cửa sổ.
            let started = Instant::now();
            while TcpStream::connect("127.0.0.1:4321").is_err() && started.elapsed() < Duration::from_secs(5)
            {
                std::thread::sleep(Duration::from_millis(150));
            }

            WebviewWindowBuilder::new(
                app,
                "main",
                WebviewUrl::External("http://127.0.0.1:4321".parse().unwrap()),
            )
            .title("Agent Meet")
            .inner_size(1280.0, 800.0)
            .min_inner_size(900.0, 600.0)
            .build()?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("không tạo được Agent Meet desktop");

    app.run(|app_handle, event| {
        if let RunEvent::Exit = event {
            if let Some(server) = app_handle.try_state::<ServerChild>() {
                if let Some(mut child) = server.0.lock().unwrap().take() {
                    let _ = child.kill();
                }
            }
        }
    });
}
