//! Cloudflare R2 との同期（StudyNotes・RedNote 共通）。
//!
//! - 同期するのはノートフォルダの中のファイル（StudyNotes：.md と画像、RedNote：暗号化した data/*.sn と .rednote/vault.json）
//! - 端末ごとに「前回同期したときの状態」（ファイルごとの R2 の ETag と中身の MD5）を覚えておき、
//!   どちら側で変わったかを判断する（3者比較）。両方で変わっていたら、相手の版を「競合コピー」として残す
//! - R2 への書き込みは条件付き（If-Match / If-None-Match）なので、同時に書いても上書き事故にならない
//! - 接続の設定とこの状態は、同期フォルダではなく端末ごとのアプリの保存場所に置く
use crate::s3::{Bucket, Client, Object, PutError};
use base64::Engine;
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SyncConfig {
    pub endpoint: String,
    pub bucket: String,
    pub access_key: String,
    pub secret_key: String,
    /// R2 の中の置き場所（例 "studynotes"）
    pub prefix: String,
}

impl SyncConfig {
    pub fn bucket(&self) -> Bucket {
        Bucket {
            endpoint: self.endpoint.clone(),
            bucket: self.bucket.clone(),
            access_key: self.access_key.clone(),
            secret_key: self.secret_key.clone(),
            region: "auto".into(),
        }
    }

    fn key_of(&self, rel: &str) -> String {
        format!("{}/{}", self.prefix.trim_matches('/'), rel)
    }
}

/// アカウントID（または URL）から接続先の URL。URL の後ろにバケット名（/notes）が付いていれば、それも返す
pub fn endpoint_from(account: &str) -> Result<(String, Option<String>), String> {
    let a = account.trim().trim_end_matches('/');
    if a.starts_with("http://") || a.starts_with("https://") {
        let u = reqwest::Url::parse(a).map_err(|_| "接続先のURLが正しくありません".to_string())?;
        let host = u.host_str().ok_or("接続先のURLが正しくありません")?;
        let origin = match u.port() {
            Some(p) => format!("{}://{host}:{p}", u.scheme()),
            None => format!("{}://{host}", u.scheme()),
        };
        let bucket = u.path().trim_matches('/').split('/').next().filter(|b| !b.is_empty()).map(str::to_string);
        return Ok((origin, bucket));
    }
    if a.is_empty() || !a.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("アカウントIDが正しくありません（32桁の英数字です）".into());
    }
    Ok((format!("https://{a}.r2.cloudflarestorage.com"), None))
}

// ---------------- 接続コード ----------------

#[derive(Serialize, Deserialize)]
struct CodeBody {
    e: String,
    b: String,
    a: String,
    s: String,
    p: String,
    /// RedNote：暗号化の鍵
    #[serde(default, skip_serializing_if = "Option::is_none")]
    k: Option<String>,
}

/// 接続コード（"SN1." または "RN1." ＋ 中身）。RedNote は暗号化の鍵も入る
pub fn make_code(app_tag: &str, cfg: &SyncConfig, key: Option<String>) -> String {
    let body = CodeBody {
        e: cfg.endpoint.clone(),
        b: cfg.bucket.clone(),
        a: cfg.access_key.clone(),
        s: cfg.secret_key.clone(),
        p: cfg.prefix.clone(),
        k: key,
    };
    let json = serde_json::to_vec(&body).expect("code");
    format!("{app_tag}1.{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json))
}

pub fn parse_code(app_tag: &str, code: &str) -> Result<(SyncConfig, Option<String>), String> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let other = if app_tag == "SN" { "RN" } else { "SN" };
    if code.starts_with(&format!("{other}1.")) {
        return Err(if app_tag == "SN" { "これは RedNote の接続コードです" } else { "これは StudyNotes の接続コードです" }.into());
    }
    let rest = code.strip_prefix(&format!("{app_tag}1.")).ok_or("接続コードの形が正しくありません")?;
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(rest)
        .map_err(|_| "接続コードが途中で切れているか、形が正しくありません")?;
    let b: CodeBody = serde_json::from_slice(&raw).map_err(|_| "接続コードの形が正しくありません")?;
    Ok((SyncConfig { endpoint: b.e, bucket: b.b, access_key: b.a, secret_key: b.s, prefix: b.p }, b.k))
}

// ---------------- 端末ごとの状態 ----------------

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct FileState {
    pub etag: String,
    pub md5: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub mtime: u64,
}

#[derive(Serialize, Deserialize, Default)]
pub struct SyncState {
    pub files: BTreeMap<String, FileState>,
    #[serde(default)]
    pub last: Option<String>,
}

pub fn load_state(path: &Path) -> SyncState {
    fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn save_state(path: &Path, st: &SyncState) -> Result<(), String> {
    let json = serde_json::to_string(st).map_err(|e| e.to_string())?;
    crate::vault::write_atomic(path, json.as_bytes())
}

// ---------------- 手元のファイル ----------------

fn md5_hex(b: &[u8]) -> String {
    Md5::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn mtime_of(m: &fs::Metadata) -> u64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// 同期するファイル（ノートフォルダからの相対パス）
pub fn local_files(root: &Path, crypt: bool) -> Vec<String> {
    let mut out = Vec::new();
    if crypt {
        if crate::crypt::config_path(root).is_file() {
            out.push(format!("{}/vault.json", crate::crypt::META_DIR));
        }
        if let Ok(rd) = fs::read_dir(root.join(crate::crypt::DATA_DIR)) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if e.file_type().map(|t| t.is_file()).unwrap_or(false) && n.to_lowercase().ends_with(".sn") {
                    out.push(format!("{}/{n}", crate::crypt::DATA_DIR));
                }
            }
        }
    } else {
        let mut entries = Vec::new();
        crate::vault::walk(root, root, &mut entries);
        out.extend(entries.into_iter().filter(|e| !e.is_dir).map(|e| e.path));
    }
    out.sort();
    out
}

struct Local {
    md5: String,
    size: u64,
    mtime: u64,
}

fn scan_local(root: &Path, crypt: bool, st: &SyncState) -> BTreeMap<String, Local> {
    let mut out = BTreeMap::new();
    for rel in local_files(root, crypt) {
        let abs = root.join(&rel);
        let Ok(meta) = fs::metadata(&abs) else { continue };
        let (size, mtime) = (meta.len(), mtime_of(&meta));
        // 大きさと更新時刻が前回と同じなら、中身は読み直さない
        let md5 = match st.files.get(&rel) {
            Some(f) if f.size == size && f.mtime == mtime && !f.md5.is_empty() => f.md5.clone(),
            _ => match fs::read(&abs) {
                Ok(b) => md5_hex(&b),
                Err(_) => continue,
            },
        };
        out.insert(rel, Local { md5, size, mtime });
    }
    out
}

fn local_meta(root: &Path, rel: &str) -> (u64, u64) {
    fs::metadata(root.join(rel)).map(|m| (m.len(), mtime_of(&m))).unwrap_or((0, 0))
}

/// "日記/今日.md" → "日記/今日 (競合コピー スマホ 2026-12-03 0712).md"。暗号化した data/<id>.sn は同期アプリの競合コピーと同じ形にする
pub fn conflict_name(rel: &str, device: &str, crypt: bool) -> String {
    let stamp = chrono::Local::now().format("%Y-%m-%d %H%M%S");
    let name_start = rel.rfind('/').map(|i| i + 1).unwrap_or(0);
    let (stem, ext) = match rel[name_start..].rfind('.') {
        Some(i) if i > 0 => rel.split_at(name_start + i),
        _ => (rel, ""),
    };
    if crypt {
        format!("{stem} ({device} conflicted copy {stamp}){ext}")
    } else {
        format!("{stem} (競合コピー {device} {stamp}){ext}")
    }
}

#[derive(Serialize, Default, Debug)]
pub struct Summary {
    pub uploaded: usize,
    pub downloaded: usize,
    pub deleted_local: usize,
    pub deleted_remote: usize,
    /// 競合コピーを作ったファイル
    pub conflicts: Vec<String>,
    /// 次の同期でもう一度試すもの（同時に書かれたなど）
    pub retry: usize,
    pub at: String,
}

/// 消すファイルが多すぎるときは止める（設定の間違いで全部消える事故を防ぐ）
const MAX_DELETE_RATIO: f64 = 0.5;
const MAX_DELETE_MIN: usize = 10;

fn too_many(n: usize, total: usize) -> bool {
    n >= MAX_DELETE_MIN && (n as f64) > (total as f64) * MAX_DELETE_RATIO
}

/// 同期を1回行う。trash：手元のファイルを消すときに使う（ごみ箱へ）
pub async fn run(
    root: &Path,
    crypt: bool,
    cfg: &SyncConfig,
    state_path: &Path,
    device: &str,
    trash: &(dyn Fn(&Path) -> Result<(), String> + Send + Sync),
) -> Result<Summary, String> {
    let client = Client::new(cfg.bucket())?;
    let mut st = load_state(state_path);
    let prefix = format!("{}/", cfg.prefix.trim_matches('/'));
    let remote: BTreeMap<String, Object> = client
        .list(&prefix)
        .await?
        .into_iter()
        .filter_map(|o| o.key.strip_prefix(&prefix).map(|k| (k.to_string(), o.clone())))
        .filter(|(k, _)| !k.is_empty() && !k.ends_with('/'))
        .collect();
    let local = scan_local(root, crypt, &st);
    let mut paths: BTreeSet<String> = BTreeSet::new();
    paths.extend(remote.keys().cloned());
    paths.extend(local.keys().cloned());
    paths.extend(st.files.keys().cloned());

    // 先に消す数を数えて、多すぎたら止める
    let del_local = paths
        .iter()
        .filter(|p| matches!((local.get(*p), remote.get(*p), st.files.get(*p)), (Some(l), None, Some(b)) if b.md5 == l.md5))
        .count();
    let del_remote = paths
        .iter()
        .filter(|p| matches!((local.get(*p), remote.get(*p), st.files.get(*p)), (None, Some(r), Some(b)) if b.etag == r.etag))
        .count();
    if too_many(del_local, local.len()) {
        return Err(format!("Cloudflare 側で {del_local} 件のファイルが消えているため、手元のファイルを消す前に同期を止めました。接続先（バケット・置き場所）が正しいか確かめてください"));
    }
    if too_many(del_remote, remote.len()) {
        return Err(format!("手元で {del_remote} 件のファイルが消えているため、Cloudflare 側を消す前に同期を止めました。ノートフォルダが正しいか確かめてください"));
    }

    let mut sum = Summary::default();
    for path in paths {
        let base = st.files.get(&path).cloned();
        let l = local.get(&path);
        let r = remote.get(&path);
        match (l, r) {
            (None, None) => {
                st.files.remove(&path);
            }
            (Some(l), None) => {
                if base.as_ref().map(|b| b.md5 == l.md5).unwrap_or(false) {
                    // ほかの端末で消された → 手元も消す
                    trash(&root.join(&path))?;
                    st.files.remove(&path);
                    sum.deleted_local += 1;
                } else {
                    upload(&client, cfg, root, &path, None, &mut st, &mut sum).await?;
                }
            }
            (None, Some(r)) => {
                if base.as_ref().map(|b| b.etag == r.etag).unwrap_or(false) {
                    // 手元で消した → Cloudflare 側も消す
                    client.delete(&cfg.key_of(&path)).await?;
                    st.files.remove(&path);
                    sum.deleted_remote += 1;
                } else {
                    download(&client, cfg, root, &path, None, &mut st, &mut sum).await?;
                }
            }
            (Some(l), Some(r)) => {
                if l.md5 == r.etag {
                    st.files.insert(path.clone(), FileState { etag: r.etag.clone(), md5: l.md5.clone(), size: l.size, mtime: l.mtime });
                    continue;
                }
                let local_changed = base.as_ref().map(|b| b.md5 != l.md5).unwrap_or(true);
                let remote_changed = base.as_ref().map(|b| b.etag != r.etag).unwrap_or(true);
                match (local_changed, remote_changed) {
                    (true, false) => upload(&client, cfg, root, &path, Some(&r.etag), &mut st, &mut sum).await?,
                    (false, true) => download(&client, cfg, root, &path, Some(&l.md5), &mut st, &mut sum).await?,
                    _ => {
                        // 両方で変わった：相手の版を競合コピーとして手元に置き、手元の版を送る
                        if let Some((body, _)) = client.get(&cfg.key_of(&path)).await? {
                            let copy = conflict_name(&path, device, crypt);
                            crate::vault::write_atomic(&root.join(&copy), &body)?;
                            upload(&client, cfg, root, &copy, None, &mut st, &mut sum).await?;
                            sum.conflicts.push(path.clone());
                        }
                        upload(&client, cfg, root, &path, Some(&r.etag), &mut st, &mut sum).await?;
                    }
                }
            }
        }
    }
    sum.at = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    st.last = Some(sum.at.clone());
    save_state(state_path, &st)?;
    Ok(sum)
}

async fn upload(
    client: &Client,
    cfg: &SyncConfig,
    root: &Path,
    rel: &str,
    if_match: Option<&str>,
    st: &mut SyncState,
    sum: &mut Summary,
) -> Result<(), String> {
    let body = fs::read(root.join(rel)).map_err(|e| format!("読み込めません（{rel}）: {e}"))?;
    let md5 = md5_hex(&body);
    let (size, mtime) = local_meta(root, rel);
    match client.put(&cfg.key_of(rel), body, if_match).await {
        Ok(etag) => {
            let etag = if etag.is_empty() { md5.clone() } else { etag };
            st.files.insert(rel.to_string(), FileState { etag, md5, size, mtime });
            sum.uploaded += 1;
            Ok(())
        }
        // ほかの端末が同時に書いた：次の同期でもう一度比べる
        Err(PutError::Conflict) => {
            sum.retry += 1;
            Ok(())
        }
        Err(PutError::Other(e)) => Err(e),
    }
}

/// expect_local：手元がこの MD5 のときだけ上書きする（同期中に書き換えられていたら次回へ）
async fn download(
    client: &Client,
    cfg: &SyncConfig,
    root: &Path,
    rel: &str,
    expect_local: Option<&str>,
    st: &mut SyncState,
    sum: &mut Summary,
) -> Result<(), String> {
    let Some((body, etag)) = client.get(&cfg.key_of(rel)).await? else {
        sum.retry += 1;
        return Ok(());
    };
    let abs = root.join(rel);
    match expect_local {
        Some(m) => {
            if fs::read(&abs).map(|b| md5_hex(&b)).ok().as_deref() != Some(m) {
                sum.retry += 1;
                return Ok(());
            }
        }
        None => {
            if abs.exists() {
                sum.retry += 1;
                return Ok(());
            }
        }
    }
    let md5 = md5_hex(&body);
    crate::vault::write_atomic(&abs, &body)?;
    let (size, mtime) = local_meta(root, rel);
    st.files.insert(rel.to_string(), FileState { etag: if etag.is_empty() { md5.clone() } else { etag }, md5, size, mtime });
    sum.downloaded += 1;
    Ok(())
}

/// ファイル名に使えるよう、パスから短い名前を作る
pub fn root_hash(root: &Path) -> String {
    use sha2::{Digest as _, Sha256};
    let d = Sha256::digest(root.to_string_lossy().to_lowercase().as_bytes());
    d.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

pub fn config_file(dir: &Path, root: &Path) -> PathBuf {
    dir.join("sync").join(format!("{}.json", root_hash(root)))
}

pub fn state_file(dir: &Path, root: &Path) -> PathBuf {
    dir.join("sync").join(format!("{}.state.json", root_hash(root)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_codes() {
        let cfg = SyncConfig { endpoint: "https://abc.r2.cloudflarestorage.com".into(), bucket: "notes".into(), access_key: "AK".into(), secret_key: "SK/+=".into(), prefix: "rednote".into() };
        let code = make_code("RN", &cfg, Some("KEY".into()));
        assert!(code.starts_with("RN1."));
        let (c2, k) = parse_code("RN", &format!(" {}\n", &code)).unwrap();
        assert_eq!(c2, cfg);
        assert_eq!(k.as_deref(), Some("KEY"));
        assert!(parse_code("SN", &code).unwrap_err().contains("RedNote"));
        assert!(parse_code("RN", &code[..code.len() - 5]).is_err());
        assert_eq!(endpoint_from("0123abcd").unwrap(), ("https://0123abcd.r2.cloudflarestorage.com".to_string(), None));
        assert_eq!(
            endpoint_from(" https://8c1b51.r2.cloudflarestorage.com/notes ").unwrap(),
            ("https://8c1b51.r2.cloudflarestorage.com".to_string(), Some("notes".to_string()))
        );
        assert!(endpoint_from("bad id!").is_err());
    }

    #[test]
    fn conflict_names() {
        assert!(conflict_name("日記/今日.md", "スマホ", false).starts_with("日記/今日 (競合コピー スマホ "));
        assert!(conflict_name("日記/今日.md", "スマホ", false).ends_with(").md"));
        let c = conflict_name("data/0123.sn", "PC", true);
        assert!(c.starts_with("data/0123 (PC conflicted copy ") && c.ends_with(").sn"));
    }

    #[test]
    fn delete_guard() {
        assert!(!too_many(3, 4));
        assert!(too_many(12, 20));
        assert!(!too_many(12, 30));
    }
}

/// 本物の S3 互換サーバーでの確認（SYNC_TEST_ENDPOINT があるときだけ。例 http://127.0.0.1:5055）
#[cfg(test)]
mod live {
    use super::*;

    fn cfg(prefix: &str) -> Option<SyncConfig> {
        let endpoint = std::env::var("SYNC_TEST_ENDPOINT").ok()?;
        Some(SyncConfig { endpoint, bucket: "notes".into(), access_key: "test".into(), secret_key: "test".into(), prefix: prefix.into() })
    }

    async fn make_bucket(c: &SyncConfig) {
        // moto：PUT /notes でバケットを作る
        let b = c.bucket();
        let host = reqwest::Url::parse(&b.endpoint).unwrap();
        let host = format!("{}:{}", host.host_str().unwrap(), host.port().unwrap());
        let mut h = vec![];
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let date = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let auth = crate::s3::sign(&b, "PUT", &host, "/notes", &[], &mut h, empty, &date);
        let mut rb = reqwest::Client::new().put(format!("{}/notes", b.endpoint)).header("authorization", auth);
        for (k, v) in h {
            if k != "host" {
                rb = rb.header(k, v);
            }
        }
        rb.send().await.unwrap();
    }

    fn rm(p: &Path) -> Result<(), String> {
        fs::remove_file(p).map_err(|e| e.to_string())
    }

    fn put(dir: &Path, rel: &str, s: &str) {
        let p = dir.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        // 更新時刻が同じミリ秒にならないように
        std::thread::sleep(std::time::Duration::from_millis(5));
        fs::write(p, s).unwrap();
    }

    async fn sync(dir: &Path, crypt: bool, c: &SyncConfig, name: &str) -> Summary {
        run(dir, crypt, c, &dir.join(format!("../{name}.state.json")), name, &rm).await.unwrap()
    }

    #[test]
    fn two_devices_plain() {
        let Some(c) = cfg(&format!("sn{}", chrono::Utc::now().timestamp_millis())) else { return };
        tauri::async_runtime::block_on(async {
            make_bucket(&c).await;
            let base = tempfile::tempdir().unwrap();
            let a = base.path().join("A");
            let b = base.path().join("B");
            fs::create_dir_all(&a).unwrap();
            fs::create_dir_all(&b).unwrap();
            put(&a, "a.md", "A1");
            put(&a, "日記/2026-12-03.md", "今日");
            put(&a, "attachments/図 1.png", "PNG");
            let s = sync(&a, false, &c, "A").await;
            assert_eq!(s.uploaded, 3, "{s:?}");
            let s = sync(&b, false, &c, "B").await;
            assert_eq!(s.downloaded, 3, "{s:?}");
            assert_eq!(fs::read_to_string(b.join("日記/2026-12-03.md")).unwrap(), "今日");
            // 何も変わらなければ何もしない
            let s = sync(&b, false, &c, "B").await;
            assert_eq!((s.uploaded, s.downloaded), (0, 0));

            // A で編集、B で削除
            put(&a, "a.md", "A2");
            rm(&b.join("日記/2026-12-03.md")).unwrap();
            assert_eq!(sync(&a, false, &c, "A").await.uploaded, 1);
            let s = sync(&b, false, &c, "B").await;
            assert_eq!((s.downloaded, s.deleted_remote), (1, 1), "{s:?}");
            assert_eq!(fs::read_to_string(b.join("a.md")).unwrap(), "A2");
            let s = sync(&a, false, &c, "A").await;
            assert_eq!(s.deleted_local, 1, "{s:?}");
            assert!(!a.join("日記/2026-12-03.md").exists());

            // 両方で同じノートを編集 → 競合コピー
            put(&a, "a.md", "PCで書いた");
            put(&b, "a.md", "スマホで書いた");
            sync(&a, false, &c, "A").await;
            let s = sync(&b, false, &c, "B").await;
            assert_eq!(s.conflicts, vec!["a.md".to_string()], "{s:?}");
            assert_eq!(fs::read_to_string(b.join("a.md")).unwrap(), "スマホで書いた");
            let copy = fs::read_dir(&b).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).find(|n| n.contains("競合コピー")).unwrap();
            assert_eq!(fs::read_to_string(b.join(&copy)).unwrap(), "PCで書いた");
            sync(&a, false, &c, "A").await;
            assert_eq!(fs::read_to_string(a.join("a.md")).unwrap(), "スマホで書いた");
            assert!(a.join(&copy).exists(), "競合コピーも PC に届く");

            // 同じ置き場所を指す別の設定で、全部消えたように見えるとき → 止める
            for i in 0..12 {
                put(&a, &format!("多数/{i}.md"), "x");
            }
            sync(&a, false, &c, "A").await;
            let wrong = SyncConfig { prefix: format!("{}-empty", c.prefix), ..c.clone() };
            let st = base.path().join("A.state.json");
            let err = run(&a, false, &wrong, &st, "A", &rm).await.unwrap_err();
            assert!(err.contains("止めました"), "{err}");
            assert!(a.join("多数/3.md").exists());
        });
    }

    #[test]
    fn conditional_writes_refuse_stale_versions() {
        let Some(c) = cfg("cond") else { return };
        tauri::async_runtime::block_on(async {
            let cl = Client::new(c.bucket()).unwrap();
            let key = format!("cond/{}", chrono::Utc::now().timestamp_millis());
            let e1 = cl.put(&key, b"1".to_vec(), None).await.unwrap();
            assert!(matches!(cl.put(&key, b"x".to_vec(), None).await, Err(PutError::Conflict)), "まだないときだけ書く");
            let e2 = cl.put(&key, b"2".to_vec(), Some(&e1)).await.unwrap();
            assert!(matches!(cl.put(&key, b"3".to_vec(), Some(&e1)).await, Err(PutError::Conflict)), "古い版の上には書かない");
            assert_eq!(cl.get(&key).await.unwrap().unwrap(), (b"2".to_vec(), e2));
            cl.delete(&key).await.unwrap();
        });
    }

    #[test]
    fn rednote_new_device_from_code() {
        let Some(c) = cfg(&format!("rn{}", chrono::Utc::now().timestamp_millis())) else { return };
        tauri::async_runtime::block_on(async {
            make_bucket(&c).await;
            let base = tempfile::tempdir().unwrap();
            let pc = base.path().join("PC");
            let phone = base.path().join("Phone");
            fs::create_dir_all(&pc).unwrap();
            fs::create_dir_all(&phone).unwrap();
            let (mut v, _) = crate::crypt::create(&pc).unwrap();
            v.write("ひみつ/好きな人.md", "名前は内緒".as_bytes()).unwrap();
            let key = v.master_b64();
            let code = make_code("RN", &c, Some(key.clone()));
            let s = sync(&pc, true, &c, "PC").await;
            assert_eq!(s.uploaded, 2, "vault.json と ノート1つ: {s:?}");
            // R2 側には名前も中身も見えない
            let objs = Client::new(c.bucket()).unwrap().list(&format!("{}/", c.prefix)).await.unwrap();
            assert!(objs.iter().all(|o| !o.key.contains("ひみつ") && !o.key.contains("好き")), "{objs:?}");
            // スマホ：接続コードだけで開ける
            let (c2, k2) = parse_code("RN", &code).unwrap();
            sync(&phone, true, &c2, "Phone").await;
            let mut pv = crate::crypt::open_with_key(&phone, &k2.unwrap()).unwrap();
            assert_eq!(pv.read("ひみつ/好きな人.md").unwrap(), "名前は内緒".as_bytes());
            // スマホで書いて PC に届く
            pv.write("日記/今日.md", "スマホから".as_bytes()).unwrap();
            sync(&phone, true, &c2, "Phone").await;
            sync(&pc, true, &c, "PC").await;
            v.scan();
            assert_eq!(v.read("日記/今日.md").unwrap(), "スマホから".as_bytes());
        });
    }
}
