mod ai;
mod attachments;
mod crypt;
mod imgshrink;
mod import;
mod paths;
mod s3;
mod secrets;
mod sync;
mod store;
mod vault;
mod watcher;

use std::sync::Mutex;

pub struct AppState {
    pub store: Mutex<Option<store::Store>>,
    pub watcher: Mutex<Option<watcher::VaultWatcher>>,
}

/// "%E6%97%A5%2F..." → "日/..."
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn mime_of(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        _ => "application/octet-stream",
    }
}

/// 暗号化フォルダの画像を、メモリの中で復号して画面に渡す（ディスクには書かない・キャッシュさせない）
fn serve_image(app: &tauri::AppHandle, uri_path: &str) -> tauri::http::Response<Vec<u8>> {
    use tauri::Manager;
    let path = percent_decode(uri_path.trim_start_matches('/'));
    let state = app.state::<AppState>();
    let data = vault::store_of(&state).and_then(|s| s.read(&path));
    let builder = tauri::http::Response::builder().header("Cache-Control", "no-store").header("Access-Control-Allow-Origin", "*");
    match data {
        Ok(bytes) => builder.status(200).header("Content-Type", mime_of(&path)).body(bytes),
        Err(e) => builder.status(404).header("Content-Type", "text/plain; charset=utf-8").body(e.into_bytes()),
    }
    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // スマホ：接続コードの QR コードを読み取る
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    builder
        .register_asynchronous_uri_scheme_protocol("snimg", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_string();
            std::thread::spawn(move || responder.respond(serve_image(&app, &path)));
        })
        .setup(|app| {
            secrets::set_service(&app.config().identifier);
            Ok(())
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState {
            store: Mutex::new(None),
            watcher: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            vault::vault_open,
            vault::vault_list,
            vault::vault_read_all,
            vault::note_read,
            vault::note_write,
            vault::note_create,
            vault::folder_create,
            vault::entry_rename,
            vault::entry_delete,
            vault::crypt_probe,
            vault::crypt_create,
            vault::crypt_open,
            vault::crypt_unlock,
            vault::crypt_new_recovery,
            vault::crypt_join,
            vault::sync_info,
            vault::sync_setup,
            vault::sync_join,
            vault::sync_code,
            vault::sync_disconnect,
            vault::sync_now,
            vault::import_paths,
            vault::import_inbox,
            vault::abs_path,
            vault::open_in_default_app,
            vault::list_dirs,
            vault::platform,
            vault::workspace_load,
            vault::workspace_save,
            vault::settings_load,
            vault::settings_save,
            attachments::attachment_save,
            attachments::attachment_import,
            secrets::secret_set,
            secrets::secret_has,
            secrets::secret_delete,
            ai::ai_check,
            ai::ai_chat,
            ai::ai_list_models,
        ])
        .run(tauri::generate_context!())
        .expect("起動に失敗しました");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_image_paths() {
        assert_eq!(percent_decode("attachments%2F%E5%86%99%E7%9C%9F%20(2).png"), "attachments/写真 (2).png");
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(mime_of("x/Y.JPG"), "image/jpeg");
    }
}
