//! ノートフォルダの読み書き。
use crate::crypt;
use crate::sync;
use crate::paths::{relative, resolve};
use crate::store::Store;
use crate::watcher::VaultWatcher;
use crate::AppState;
use std::sync::{Arc, Mutex};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager, State};

pub const IMAGE_EXTS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp"];

#[derive(Serialize)]
pub struct Entry {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
}

#[derive(Serialize)]
pub struct NoteFile {
    pub path: String,
    pub content: String,
}

/// 開いているノートフォルダ（の保存先）
pub fn store_of(state: &State<AppState>) -> Result<Store, String> {
    state
        .store
        .lock()
        .map_err(|_| "内部エラー".to_string())?
        .clone()
        .ok_or_else(|| "ノートフォルダが開かれていません".to_string())
}

fn ext_of(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn is_listed_file(p: &Path) -> bool {
    let e = ext_of(p);
    e == "md" || IMAGE_EXTS.contains(&e.as_str())
}

fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

pub fn walk(root: &Path, dir: &Path, out: &mut Vec<Entry>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut items: Vec<_> = rd.flatten().collect();
    items.sort_by_key(|e| e.file_name());
    for item in items {
        let name = item.file_name().to_string_lossy().into_owned();
        if is_hidden(&name) {
            continue;
        }
        let path = item.path();
        let Ok(ft) = item.file_type() else { continue };
        if ft.is_dir() {
            if let Some(rel) = relative(root, &path) {
                out.push(Entry { path: rel, name: name.clone(), is_dir: true });
            }
            walk(root, &path, out);
        } else if ft.is_file() && is_listed_file(&path) {
            if let Some(rel) = relative(root, &path) {
                out.push(Entry { path: rel, name, is_dir: false });
            }
        }
    }
}

/// 一時ファイルに書いてから置き換える（書き込み途中で落ちても元のファイルが壊れない）。
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("フォルダを作れません: {e}"))?;
    }
    let tmp = path.with_extension(format!(
        "{}.tmp-studynote",
        path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default()
    ));
    fs::write(&tmp, data).map_err(|e| format!("保存できません: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("保存できません: {e}")
    })
}

/// Windows の canonicalize が付ける "\\?\" を取り除く（ネットワークパスはそのまま）。
/// 付いたままだと、画像表示の許可範囲やごみ箱の処理で通常のパスと一致しないことがある。
fn simplify(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy().into_owned();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => p,
    }
}

fn display_path(p: &Path) -> String {
    let s = p.to_string_lossy().into_owned();
    s.strip_prefix(r"\\?\").map(|x| x.to_string()).unwrap_or(s)
}

/// 保存先を開き、外部変更の監視を始める
fn open_store(app: &AppHandle, state: &State<AppState>, store: Store) -> Result<String, String> {
    let root = store.root();
    let mapper_store = store.clone();
    let watcher = VaultWatcher::start(app.clone(), root.clone(), Arc::new(move |p: &Path| mapper_store.changed_paths(p)))?;
    *state.watcher.lock().map_err(|_| "内部エラー")? = Some(watcher);
    *state.store.lock().map_err(|_| "内部エラー")? = Some(store);
    Ok(display_path(&root))
}

fn canonical_dir(path: &str) -> Result<PathBuf, String> {
    let root = simplify(fs::canonicalize(path).map_err(|e| format!("フォルダを開けません: {e}"))?);
    if !root.is_dir() {
        return Err("フォルダではありません".into());
    }
    Ok(root)
}

#[tauri::command]
pub fn vault_open(app: AppHandle, state: State<AppState>, path: String) -> Result<String, String> {
    let root = canonical_dir(&path)?;
    // RedNote：鍵を開けた暗号化フォルダならそのまま使う
    if let Ok(Store::Crypt(v)) = store_of(&state) {
        if v.lock().map_err(|_| "内部エラー")?.root() == root {
            return Ok(display_path(&root));
        }
    }
    if crypt::probe(&root) == "vault" {
        return Err("このフォルダは RedNote の暗号化フォルダです。RedNote でパスコードを入れて開いてください".into());
    }
    // 画像表示のため、このフォルダを asset プロトコルで読めるようにする
    app.asset_protocol_scope()
        .allow_directory(&root, true)
        .map_err(|e| e.to_string())?;
    open_store(&app, &state, Store::Plain(root))
}

#[tauri::command]
pub fn vault_list(state: State<AppState>) -> Result<Vec<Entry>, String> {
    Ok(store_of(&state)?.list())
}

#[tauri::command]
pub fn vault_read_all(state: State<AppState>) -> Result<Vec<NoteFile>, String> {
    let store = store_of(&state)?;
    Ok(store
        .list()
        .into_iter()
        .filter(|e| !e.is_dir && e.path.to_lowercase().ends_with(".md"))
        .filter_map(|e| {
            let content = store.read_string(&e.path).ok()?;
            Some(NoteFile { path: e.path, content })
        })
        .collect())
}

#[tauri::command]
pub fn note_read(state: State<AppState>, path: String) -> Result<String, String> {
    store_of(&state)?.read_string(&path)
}

#[tauri::command]
pub fn note_write(state: State<AppState>, path: String, content: String) -> Result<(), String> {
    store_of(&state)?.write(&path, content.as_bytes())
}

#[tauri::command]
pub fn note_create(state: State<AppState>, path: String, content: String) -> Result<(), String> {
    store_of(&state)?.create(&path, content.as_bytes())
}

#[tauri::command]
pub fn folder_create(state: State<AppState>, path: String) -> Result<(), String> {
    store_of(&state)?.mkdir(&path)
}

#[tauri::command]
pub fn entry_rename(state: State<AppState>, from: String, to: String) -> Result<(), String> {
    store_of(&state)?.rename(&from, &to)
}

#[tauri::command]
pub fn entry_delete(state: State<AppState>, path: String) -> Result<(), String> {
    store_of(&state)?.delete(&path)
}

// ---------- RedNote：暗号化フォルダ ----------

/// "vault"・"empty"・"other"
#[tauri::command]
pub fn crypt_probe(path: String) -> Result<String, String> {
    Ok(crypt::probe(&canonical_dir(&path)?).to_string())
}

// この端末に保存する鍵（暗号化フォルダごと）。アプリ専用の保存場所に置き、同期フォルダには置かない
fn device_keys_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("vault-keys.json"))
}

fn device_keys(app: &AppHandle) -> std::collections::BTreeMap<String, String> {
    device_keys_path(app)
        .ok()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn remember_key(app: &AppHandle, root: &Path, v: &crypt::CryptVault) -> Result<(), String> {
    let mut keys = device_keys(app);
    keys.insert(crypt::vault_id(root)?, v.master_b64());
    let json = serde_json::to_string_pretty(&keys).map_err(|e| e.to_string())?;
    write_atomic(&device_keys_path(app)?, json.as_bytes())
}

/// 新しく作る。戻り値は回復キー（この時だけ表示する。ほかの端末で開くときに使う）
#[tauri::command(async)]
pub fn crypt_create(app: AppHandle, state: State<AppState>, path: String) -> Result<String, String> {
    let root = canonical_dir(&path)?;
    let (v, recovery) = crypt::create(&root)?;
    remember_key(&app, &root, &v)?;
    open_store(&app, &state, Store::Crypt(Arc::new(Mutex::new(v))))?;
    Ok(recovery)
}

/// この端末に鍵があれば開く。なければ "NEED_KEY"（回復キーを入れてもらう）
#[tauri::command(async)]
pub fn crypt_open(app: AppHandle, state: State<AppState>, path: String) -> Result<String, String> {
    let root = canonical_dir(&path)?;
    let id = crypt::vault_id(&root)?;
    let key = device_keys(&app).get(&id).cloned().ok_or_else(|| "NEED_KEY".to_string())?;
    let v = crypt::open_with_key(&root, &key).map_err(|_| "NEED_KEY".to_string())?;
    open_store(&app, &state, Store::Crypt(Arc::new(Mutex::new(v))))
}

/// 回復キー（v0.1 で作ったフォルダはパスコードでも）で開き、この端末に鍵を保存する
#[tauri::command(async)]
pub fn crypt_unlock(app: AppHandle, state: State<AppState>, path: String, secret: String) -> Result<String, String> {
    let root = canonical_dir(&path)?;
    // 接続コード（RN1.…）なら、その中の鍵で開いて同期の設定も保存する
    let v = if secret.trim().starts_with("RN1.") {
        let (cfg, key) = sync::parse_code("RN", &secret)?;
        let v = crypt::open_with_key(&root, &key.ok_or("接続コードに鍵が入っていません")?).map_err(|_| "接続コードの鍵がこのノートに合いません".to_string())?;
        save_sync_config(&app, &root, &cfg)?;
        v
    } else {
        crypt::unlock(&root, &secret)?
    };
    remember_key(&app, &root, &v)?;
    open_store(&app, &state, Store::Crypt(Arc::new(Mutex::new(v))))
}

/// 新しい回復キーを作る（前の回復キーは使えなくなる）
#[tauri::command]
pub fn crypt_new_recovery(state: State<AppState>) -> Result<String, String> {
    match store_of(&state)? {
        Store::Crypt(v) => v.lock().map_err(|_| "内部エラー")?.new_recovery(),
        Store::Plain(_) => Err("暗号化フォルダではありません".into()),
    }
}


#[derive(Serialize)]
pub struct DirListing {
    pub path: String,
    pub parent: Option<String>,
    pub dirs: Vec<String>,
    pub notes: usize,
}

/// フォルダ選択画面用：あるフォルダの中のフォルダ一覧と .md の数（スマホ版で使う）
#[tauri::command]
pub fn list_dirs(path: String) -> Result<DirListing, String> {
    let p = PathBuf::from(&path);
    let rd = fs::read_dir(&p).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            "このフォルダを読む権限がありません。Android の設定で「すべてのファイルへのアクセス」を許可してください".to_string()
        } else {
            format!("フォルダを開けません: {e}")
        }
    })?;
    let mut dirs = Vec::new();
    let mut notes = 0;
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        match item.file_type() {
            Ok(t) if t.is_dir() => dirs.push(name),
            Ok(t) if t.is_file() && name.to_lowercase().ends_with(".md") => notes += 1,
            _ => {}
        }
    }
    dirs.sort_by_key(|d| d.to_lowercase());
    Ok(DirListing {
        parent: p.parent().map(|x| x.to_string_lossy().into_owned()).filter(|s| !s.is_empty()),
        path: p.to_string_lossy().into_owned(),
        dirs,
        notes,
    })
}

#[tauri::command]
pub fn platform() -> &'static str {
    if cfg!(target_os = "android") {
        "android"
    } else if cfg!(windows) {
        "windows"
    } else {
        "other"
    }
}

/// ノートフォルダ内のファイル（画像など）を Windows に関連付けられたアプリで開く
#[tauri::command]
pub fn open_in_default_app(app: AppHandle, state: State<AppState>, path: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let store = store_of(&state)?;
    if store.is_crypt() {
        return Err("暗号化フォルダのファイルは、ほかのアプリでは開けません".into());
    }
    let abs = resolve(&store.root(), &path)?;
    if !abs.is_file() {
        return Err("ファイルが見つかりません".into());
    }
    app.opener()
        .open_path(display_path(&abs), None::<&str>)
        .map_err(|e| format!("アプリで開けません: {e}"))
}

#[tauri::command]
pub fn abs_path(state: State<AppState>, path: String) -> Result<String, String> {
    let store = store_of(&state)?;
    if store.is_crypt() {
        return Err("暗号化フォルダでは使えません".into());
    }
    Ok(display_path(&resolve(&store.root(), &path)?))
}

#[tauri::command]
pub fn workspace_load(app: AppHandle, state: State<AppState>) -> Result<Option<String>, String> {
    let store = store_of(&state)?;
    if let Ok(s) = fs::read_to_string(workspace_path(&app, &store)?) {
        return Ok(Some(s));
    }
    // 以前の版は同期フォルダの中に置いていた（最初の1回だけ読む）
    Ok(store.workspace_load())
}

#[tauri::command]
pub fn workspace_save(app: AppHandle, state: State<AppState>, json: String) -> Result<(), String> {
    let store = store_of(&state)?;
    write_atomic(&workspace_path(&app, &store)?, json.as_bytes())
}

/// 作業状態（開いているノートなど）は端末ごとに、アプリ専用の保存場所に置く。
/// 同期フォルダに置くと PC とスマホの両方が書き換えて、同期の競合のもとになるため
fn workspace_path(app: &AppHandle, store: &Store) -> Result<PathBuf, String> {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(store.root().to_string_lossy().to_lowercase().as_bytes());
    let name: String = digest.iter().take(12).map(|b| format!("{b:02x}")).collect();
    Ok(app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("workspaces").join(format!("{name}.json")))
}

fn settings_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?
        .join("settings.json"))
}

#[tauri::command]
pub fn settings_load(app: AppHandle) -> Result<Option<String>, String> {
    Ok(fs::read_to_string(settings_path(&app)?).ok())
}

#[tauri::command]
pub fn settings_save(app: AppHandle, json: String) -> Result<(), String> {
    write_atomic(&settings_path(&app)?, json.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walk_lists_notes_and_images_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("英語")).unwrap();
        fs::create_dir_all(root.join(".studynote")).unwrap();
        fs::write(root.join("英語/単語.md"), "# a").unwrap();
        fs::write(root.join("memo.txt"), "x").unwrap();
        fs::write(root.join("図.PNG"), "x").unwrap();
        fs::write(root.join(".studynote/workspace.json"), "{}").unwrap();
        let mut out = Vec::new();
        walk(root, root, &mut out);
        let paths: Vec<_> = out.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, vec!["図.PNG", "英語", "英語/単語.md"]);
    }

    #[test]
    fn simplifies_verbatim_paths() {
        assert_eq!(simplify(PathBuf::from(r"\\?\C:\Notes")), PathBuf::from(r"C:\Notes"));
        assert_eq!(simplify(PathBuf::from(r"\\?\UNC\srv\share")), PathBuf::from(r"\\?\UNC\srv\share"));
        assert_eq!(simplify(PathBuf::from("/tmp/x")), PathBuf::from("/tmp/x"));
    }

    #[test]
    fn atomic_write_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a/b.md");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(fs::read_to_string(&p).unwrap(), "two");
        assert_eq!(fs::read_dir(dir.path().join("a")).unwrap().count(), 1);
    }
}

// ---------- Cloudflare R2 との同期 ----------

fn app_tag(app: &AppHandle) -> &'static str {
    if app.config().identifier.ends_with("rednote") {
        "RN"
    } else {
        "SN"
    }
}

fn local_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_local_data_dir().map_err(|e| e.to_string())
}

fn device_label() -> String {
    if cfg!(target_os = "android") {
        "スマホ".into()
    } else {
        std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into())
    }
}

fn load_sync_config(app: &AppHandle, root: &Path) -> Option<sync::SyncConfig> {
    let p = sync::config_file(&local_dir(app).ok()?, root);
    serde_json::from_str(&fs::read_to_string(p).ok()?).ok()
}

fn save_sync_config(app: &AppHandle, root: &Path, cfg: &sync::SyncConfig) -> Result<(), String> {
    let p = sync::config_file(&local_dir(app)?, root);
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    write_atomic(&p, json.as_bytes())
}

#[derive(Serialize)]
pub struct SyncInfo {
    configured: bool,
    bucket: String,
    prefix: String,
    last: Option<String>,
}

fn sync_info_of(app: &AppHandle, root: &Path) -> SyncInfo {
    match load_sync_config(app, root) {
        Some(c) => SyncInfo {
            configured: true,
            bucket: c.bucket,
            prefix: c.prefix,
            last: local_dir(app).ok().and_then(|d| sync::load_state(&sync::state_file(&d, root)).last),
        },
        None => SyncInfo { configured: false, bucket: String::new(), prefix: String::new(), last: None },
    }
}

#[tauri::command]
pub fn sync_info(app: AppHandle, state: State<AppState>) -> Result<SyncInfo, String> {
    Ok(sync_info_of(&app, &store_of(&state)?.root()))
}

/// 接続を確かめる（一覧と、書き込み・削除ができるか）
async fn check_connection(cfg: &sync::SyncConfig) -> Result<(), String> {
    let client = crate::s3::Client::new(cfg.bucket())?;
    client.list(&format!("{}/", cfg.prefix)).await?;
    let key = format!("_connection-test/{}", chrono::Utc::now().timestamp_millis());
    match client.put(&key, b"ok".to_vec(), None).await {
        Ok(_) => {}
        Err(crate::s3::PutError::Conflict) => {}
        Err(crate::s3::PutError::Other(e)) => return Err(format!("書き込めません（APIトークンに「オブジェクトの読み取りと書き込み」の権限があるか確かめてください）: {e}")),
    }
    client.delete(&key).await
}

fn rednote_key(store: &Store) -> Option<String> {
    match store {
        Store::Crypt(v) => v.lock().ok().map(|g| g.master_b64()),
        Store::Plain(_) => None,
    }
}

/// 新しく設定する（1台目）。戻り値は接続コード
#[tauri::command]
pub async fn sync_setup(
    app: AppHandle,
    state: State<'_, AppState>,
    account: String,
    bucket: String,
    access_key: String,
    secret_key: String,
    prefix: String,
) -> Result<String, String> {
    let store = store_of(&state)?;
    let prefix = prefix.trim().trim_matches('/').to_string();
    // アカウントID の欄に「…cloudflarestorage.com/notes」を貼ったときは、後ろの notes をバケット名に使う
    let (endpoint, url_bucket) = sync::endpoint_from(&account)?;
    let bucket = if bucket.trim().is_empty() { url_bucket.unwrap_or_default() } else { bucket.trim().to_string() };
    let cfg = sync::SyncConfig {
        endpoint,
        bucket,
        access_key: access_key.trim().to_string(),
        secret_key: secret_key.trim().to_string(),
        prefix: if prefix.is_empty() { if app_tag(&app) == "RN" { "rednote".into() } else { "studynotes".into() } } else { prefix },
    };
    if cfg.bucket.is_empty() || cfg.access_key.is_empty() || cfg.secret_key.is_empty() {
        return Err("バケット名・アクセスキーID・シークレットアクセスキーを入れてください".into());
    }
    check_connection(&cfg).await?;
    save_sync_config(&app, &store.root(), &cfg)?;
    Ok(sync::make_code(app_tag(&app), &cfg, rednote_key(&store)))
}

/// 接続コードでつなぐ（2台目以降。開いているノートフォルダに）
#[tauri::command]
pub async fn sync_join(app: AppHandle, state: State<'_, AppState>, code: String) -> Result<SyncInfo, String> {
    let store = store_of(&state)?;
    let (cfg, key) = sync::parse_code(app_tag(&app), &code)?;
    if let (Some(k), Some(mine)) = (&key, rednote_key(&store)) {
        if *k != mine {
            return Err("別のノート（別の鍵）の接続コードです。新しい端末では、空のフォルダを選んで接続コードで始めてください".into());
        }
    }
    check_connection(&cfg).await?;
    save_sync_config(&app, &store.root(), &cfg)?;
    Ok(sync_info_of(&app, &store.root()))
}

#[tauri::command]
pub fn sync_code(app: AppHandle, state: State<AppState>) -> Result<String, String> {
    let store = store_of(&state)?;
    let cfg = load_sync_config(&app, &store.root()).ok_or("同期が設定されていません")?;
    Ok(sync::make_code(app_tag(&app), &cfg, rednote_key(&store)))
}

#[tauri::command]
pub fn sync_disconnect(app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let root = store_of(&state)?.root();
    let dir = local_dir(&app)?;
    let _ = fs::remove_file(sync::config_file(&dir, &root));
    let _ = fs::remove_file(sync::state_file(&dir, &root));
    Ok(())
}

static SYNCING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct SyncGuard;
impl Drop for SyncGuard {
    fn drop(&mut self) {
        SYNCING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

async fn run_sync(app: &AppHandle, root: &Path, crypt: bool, cfg: &sync::SyncConfig) -> Result<sync::Summary, String> {
    if SYNCING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return Err("BUSY".into());
    }
    let _g = SyncGuard;
    let state_path = sync::state_file(&local_dir(app)?, root);
    let meta = if crypt { crypt::META_DIR } else { ".studynote" };
    let r = root.to_path_buf();
    let trash = move |abs: &Path| crate::store::remove_to_trash(&r, meta, abs);
    sync::run(root, crypt, cfg, &state_path, &device_label(), &trash).await
}

/// 今すぐ同期。設定がなければ何もしない（configured=false）
#[tauri::command]
pub async fn sync_now(app: AppHandle, state: State<'_, AppState>) -> Result<Option<sync::Summary>, String> {
    let store = store_of(&state)?;
    let root = store.root();
    let Some(cfg) = load_sync_config(&app, &root) else { return Ok(None) };
    run_sync(&app, &root, store.is_crypt(), &cfg).await.map(Some)
}

/// RedNote：新しい端末で、空のフォルダに接続コードでノートを取ってきて開く
#[tauri::command]
pub async fn crypt_join(app: AppHandle, state: State<'_, AppState>, path: String, code: String) -> Result<String, String> {
    let root = canonical_dir(&path)?;
    let (cfg, key) = sync::parse_code(app_tag(&app), &code)?;
    let key = key.ok_or("接続コードに鍵が入っていません")?;
    match crypt::probe(&root) {
        "other" => return Err("空のフォルダを選んでください（ほかのファイルが入っています）".into()),
        "vault" => {
            if crypt::open_with_key(&root, &key).is_err() {
                return Err("このフォルダは、別の鍵の RedNote のフォルダです".into());
            }
        }
        _ => {}
    }
    check_connection(&cfg).await?;
    save_sync_config(&app, &root, &cfg)?;
    run_sync(&app, &root, true, &cfg).await?;
    if crypt::probe(&root) != "vault" {
        return Err("Cloudflare にこのノートが見つかりません（1台目で同期を設定し、一度同期してから試してください）".into());
    }
    let v = crypt::open_with_key(&root, &key).map_err(|_| "接続コードの鍵がこのノートに合いません".to_string())?;
    remember_key(&app, &root, &v)?;
    open_store(&app, &state, Store::Crypt(Arc::new(Mutex::new(v))))
}

// ---------- 取り込み（Obsidian など） ----------

/// フォルダやファイルを、ノートフォルダの dest に取り込む
#[tauri::command(async)]
pub fn import_paths(state: State<AppState>, paths: Vec<String>, dest: String) -> Result<crate::import::ImportSummary, String> {
    let store = store_of(&state)?;
    Ok(crate::import::import_paths(&store, &paths, dest.trim_matches('/')))
}

/// RedNote：取り込み口（取り込み フォルダ）の中身を暗号化して取り込む。何もなければ None
#[tauri::command(async)]
pub fn import_inbox(state: State<AppState>) -> Result<Option<crate::import::ImportSummary>, String> {
    let store = store_of(&state)?;
    if !store.is_crypt() {
        return Ok(None);
    }
    let _ = fs::create_dir_all(store.root().join(crate::import::INBOX));
    Ok(crate::import::import_inbox(&store))
}
