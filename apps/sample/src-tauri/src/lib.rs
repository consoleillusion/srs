//! The sample app's core: opens the device store in the app's data folder and
//! answers the screens' requests from it.

mod schemas;

use srs_server::device::Device;
use tauri::Manager;

/// A response as the screens receive it: the status and the JSON body as text.
#[derive(serde::Serialize)]
struct Reply {
    status: u16,
    body: String,
}

#[tauri::command]
async fn request(
    device: tauri::State<'_, Device>,
    method: String,
    path: String,
    body: Option<String>,
) -> Result<Reply, String> {
    let answer = device
        .request(&method, &path, body.map(String::into_bytes))
        .await;
    Ok(Reply {
        status: answer.status,
        body: String::from_utf8_lossy(&answer.body).into_owned(),
    })
}

#[tauri::command]
fn types() -> Vec<&'static str> {
    schemas::TYPES.to_vec()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let folder = app.path().app_data_dir()?.join("srs");
            let device = tauri::async_runtime::block_on(Device::open(&folder, schemas::FILES))?;
            app.manage(device);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![request, types])
        .run(tauri::generate_context!())
        .expect("the app failed to start");
}
