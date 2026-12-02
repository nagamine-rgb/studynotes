//! RedNote の暗号化フォルダ。
//!
//! - ノートも画像もフォルダ名も、すべて暗号化して `data/<ランダムな名前>.sn` に保存する。
//!   本当のパス（フォルダ/ファイル名）は、ファイルの中に暗号化して入れる。外からは名前も中身も分からない。
//! - 鍵：ランダムなマスター鍵（32バイト）で暗号化し、マスター鍵はパスコードと回復キーでそれぞれ包んで
//!   `.rednote/vault.json` に置く。パスコードからの鍵は Argon2id（総当たりに時間がかかる）で作る。
//! - 暗号：XChaCha20-Poly1305（改ざんされると復号に失敗する）。
//! - 同期アプリの競合コピー（同じパスを持つファイルが2つ）は「名前 (競合コピー 2).md」として見せる。
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

pub const META_DIR: &str = ".rednote";
pub const DATA_DIR: &str = "data";
const CONFIG: &str = "vault.json";
const EXT: &str = "sn";
const MAGIC: &[u8; 8] = b"REDNOTE1";
const NONCE: usize = 24;
const KEY_AAD: &[u8] = b"rednote-master-key";

type Key = Zeroizing<[u8; 32]>;

fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

fn unb64(s: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|_| "設定ファイルが壊れています".to_string())
}

fn random<const N: usize>() -> [u8; N] {
    use chacha20poly1305::aead::rand_core::RngCore;
    let mut b = [0u8; N];
    OsRng.fill_bytes(&mut b);
    b
}

// ---------------- 鍵 ----------------

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Kdf {
    pub alg: String,
    pub m: u32,
    pub t: u32,
    pub p: u32,
    pub salt: String,
}

impl Kdf {
    #[cfg(test)]
    fn new(m: u32, t: u32) -> Self {
        Kdf { alg: "argon2id".into(), m, t, p: 1, salt: b64(&random::<16>()) }
    }
}


#[derive(Serialize, Deserialize)]
struct Config {
    format: String,
    version: u32,
    /// フォルダの識別名（端末ごとに鍵を保存するときの名前）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    /// 回復キーで包んだマスター鍵
    recovery: String,
    /// 鍵が正しいかを確かめるための値
    #[serde(default, skip_serializing_if = "Option::is_none")]
    check: Option<String>,
    /// 以前の版（v0.1）：パスコードで包んだマスター鍵。このパスコードでも開ける
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kdf: Option<Kdf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pass: Option<String>,
}

const CHECK: &[u8] = b"rednote-key-check";

fn make_check(master: &[u8; 32]) -> String {
    b64(&seal_raw(master, CHECK, KEY_AAD))
}

fn verify(cfg: &Config, master: &[u8; 32]) -> bool {
    let Some(c) = &cfg.check else { return false };
    unb64(c).ok().and_then(|d| open_raw(master, &d, KEY_AAD)).as_deref() == Some(CHECK)
}

fn cfg_id(cfg: &Config) -> String {
    cfg.id
        .clone()
        .or_else(|| cfg.kdf.as_ref().map(|k| k.salt.clone()))
        .unwrap_or_else(|| cfg.recovery.chars().take(32).collect())
}

fn derive(pass: &str, kdf: &Kdf) -> Result<Key, String> {
    if kdf.alg != "argon2id" {
        return Err("対応していない形式です".into());
    }
    let params = Params::new(kdf.m, kdf.t, kdf.p, Some(32)).map_err(|e| e.to_string())?;
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(pass.as_bytes(), &unb64(&kdf.salt)?, out.as_mut())
        .map_err(|e| e.to_string())?;
    Ok(out)
}

fn cipher(key: &[u8; 32]) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(key.into())
}

fn seal_raw(key: &[u8; 32], plain: &[u8], aad: &[u8]) -> Vec<u8> {
    let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
    let ct = cipher(key)
        .encrypt(&nonce, Payload { msg: plain, aad })
        .expect("暗号化に失敗");
    let mut out = nonce.to_vec();
    out.extend_from_slice(&ct);
    out
}

fn open_raw(key: &[u8; 32], data: &[u8], aad: &[u8]) -> Option<Vec<u8>> {
    if data.len() < NONCE + 16 {
        return None;
    }
    let (n, ct) = data.split_at(NONCE);
    cipher(key).decrypt(XNonce::from_slice(n), Payload { msg: ct, aad }).ok()
}

fn wrap(kek: &[u8; 32], master: &[u8; 32]) -> String {
    b64(&seal_raw(kek, master, KEY_AAD))
}

fn unwrap_key(kek: &[u8; 32], s: &str) -> Option<Key> {
    let v = open_raw(kek, &unb64(s).ok()?, KEY_AAD)?;
    let mut k = Zeroizing::new([0u8; 32]);
    if v.len() != 32 {
        return None;
    }
    k.copy_from_slice(&v);
    Some(k)
}

// 回復キー：32バイトを Base32 で表示（4文字ずつ区切る）
const B32: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789"; // 紛らわしい I O 0 1 を使わない

pub fn recovery_to_text(key: &[u8; 32]) -> String {
    let mut bits = 0u32;
    let mut n = 0;
    let mut s = String::new();
    for &b in key.iter() {
        bits = (bits << 8) | b as u32;
        n += 8;
        while n >= 5 {
            n -= 5;
            s.push(B32[((bits >> n) & 31) as usize] as char);
        }
    }
    if n > 0 {
        s.push(B32[((bits << (5 - n)) & 31) as usize] as char);
    }
    s.as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("-")
}

pub fn recovery_from_text(text: &str) -> Option<Key> {
    let mut bits = 0u32;
    let mut n = 0;
    let mut out = Vec::new();
    for ch in text.chars().filter(|c| c.is_ascii_alphanumeric()) {
        let c = ch.to_ascii_uppercase();
        let v = B32.iter().position(|&b| b as char == c)? as u32;
        bits = (bits << 5) | v;
        n += 5;
        if n >= 8 {
            n -= 8;
            out.push(((bits >> n) & 0xff) as u8);
        }
    }
    if out.len() != 32 {
        return None;
    }
    let mut k = Zeroizing::new([0u8; 32]);
    k.copy_from_slice(&out);
    Some(k)
}

// ---------------- フォルダの判定・作成・解除 ----------------

pub fn config_path(root: &Path) -> PathBuf {
    root.join(META_DIR).join(CONFIG)
}

/// "vault"（RedNote のフォルダ）・"empty"（空：新しく作れる）・"other"（ほかのファイルがある）
pub fn probe(root: &Path) -> &'static str {
    if config_path(root).is_file() {
        return "vault";
    }
    let Ok(rd) = fs::read_dir(root) else { return "other" };
    let busy = rd.flatten().any(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        !(n.starts_with('.') || n.eq_ignore_ascii_case("desktop.ini") || n.eq_ignore_ascii_case("thumbs.db"))
    });
    if busy {
        "other"
    } else {
        "empty"
    }
}

fn write_config(root: &Path, cfg: &Config) -> Result<(), String> {
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    crate::vault::write_atomic(&config_path(root), json.as_bytes())
}

fn read_config(root: &Path) -> Result<Config, String> {
    let s = fs::read_to_string(config_path(root)).map_err(|_| "RedNote のフォルダではありません".to_string())?;
    let cfg: Config = serde_json::from_str(&s).map_err(|_| "設定ファイルが壊れています".to_string())?;
    if cfg.format != "rednote-vault" {
        return Err("RedNote のフォルダではありません".into());
    }
    Ok(cfg)
}

/// フォルダの識別名（端末ごとの鍵の保存に使う）
pub fn vault_id(root: &Path) -> Result<String, String> {
    Ok(cfg_id(&read_config(root)?))
}

/// 新しい暗号化フォルダを作る。戻り値は（開いたフォルダ, 回復キーの文字列）
pub fn create(root: &Path) -> Result<(CryptVault, String), String> {
    if probe(root) != "empty" {
        return Err("空のフォルダを選んでください".into());
    }
    let master: Key = Zeroizing::new(random::<32>());
    let recovery: Key = Zeroizing::new(random::<32>());
    let cfg = Config {
        format: "rednote-vault".into(),
        version: 2,
        id: Some(random::<16>().iter().map(|x| format!("{x:02x}")).collect()),
        recovery: wrap(&recovery, &master),
        check: Some(make_check(&master)),
        kdf: None,
        pass: None,
    };
    fs::create_dir_all(root.join(DATA_DIR)).map_err(|e| format!("フォルダを作れません: {e}"))?;
    write_config(root, &cfg)?;
    let text = recovery_to_text(&recovery);
    Ok((CryptVault::new(root, master)?, text))
}

/// この端末に保存してある鍵で開く
pub fn open_with_key(root: &Path, key_b64: &str) -> Result<CryptVault, String> {
    let cfg = read_config(root)?;
    let raw = unb64(key_b64)?;
    if raw.len() != 32 {
        return Err("鍵が壊れています".into());
    }
    let mut master: Key = Zeroizing::new([0u8; 32]);
    master.copy_from_slice(&raw);
    if !verify(&cfg, &master) {
        return Err("鍵が合いません".into());
    }
    CryptVault::new(root, master)
}

/// 回復キー（以前の版で作ったフォルダはパスコードでも）で開く
pub fn unlock(root: &Path, secret: &str) -> Result<CryptVault, String> {
    let mut cfg = read_config(root)?;
    let mut master = recovery_from_text(secret).and_then(|rk| unwrap_key(&rk, &cfg.recovery));
    if master.is_none() {
        if let (Some(kdf), Some(pass)) = (&cfg.kdf, &cfg.pass) {
            let kek = derive(secret, kdf)?;
            master = unwrap_key(&kek, pass);
        }
    }
    let master = master.ok_or_else(|| {
        if cfg.pass.is_some() { "回復キー（またはパスコード）が違います" } else { "回復キーが違います" }.to_string()
    })?;
    if cfg.check.is_none() || cfg.id.is_none() {
        cfg.id = Some(cfg_id(&cfg));
        cfg.check = Some(make_check(&master));
        write_config(root, &cfg)?;
    }
    CryptVault::new(root, master)
}

// ---------------- 暗号化フォルダの中身 ----------------

#[derive(Serialize, Deserialize, Clone)]
struct Header {
    /// 本当のパス（"日記/2026-11/2026-11-29.md"）
    p: String,
    /// フォルダなら true
    #[serde(default)]
    d: bool,
}

#[derive(Clone, Debug)]
struct Item {
    path: String,
    file: String,
    dir: bool,
}

pub struct Entry {
    pub path: String,
    pub is_dir: bool,
}

pub struct CryptVault {
    root: PathBuf,
    key: Key,
    /// 小文字のパス → 項目
    items: BTreeMap<String, Item>,
    /// data/ のファイル名 → 小文字のパス
    by_file: HashMap<String, String>,
}

fn lower(p: &str) -> String {
    p.to_lowercase()
}

fn is_under(path: &str, dir: &str) -> bool {
    let p = lower(path);
    let d = lower(dir);
    p == d || p.starts_with(&format!("{d}/"))
}

/// "a/b.md" → ("a/b", ".md")
fn split_ext(path: &str) -> (&str, &str) {
    let name_start = path.rfind('/').map(|i| i + 1).unwrap_or(0);
    match path[name_start..].rfind('.') {
        Some(i) if i > 0 => path.split_at(name_start + i),
        _ => (path, ""),
    }
}

/// RedNote が付けたままの名前（32桁の16進＋.sn）か。違えば同期アプリが付けた競合コピーの名前
fn is_plain_id(file: &str) -> bool {
    file.len() == 32 + 1 + EXT.len() && file.ends_with(&format!(".{EXT}")) && file[..32].bytes().all(|b| b.is_ascii_hexdigit())
}

impl CryptVault {
    fn new(root: &Path, key: Key) -> Result<Self, String> {
        let mut v = CryptVault { root: root.to_path_buf(), key, items: BTreeMap::new(), by_file: HashMap::new() };
        fs::create_dir_all(v.data_dir()).map_err(|e| format!("フォルダを作れません: {e}"))?;
        v.scan();
        Ok(v)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn data_dir(&self) -> PathBuf {
        self.root.join(DATA_DIR)
    }

    /// この端末に保存する鍵
    pub fn master_b64(&self) -> String {
        b64(self.key.as_ref())
    }

    /// 新しい回復キーを作る（前の回復キーは使えなくなる）
    pub fn new_recovery(&self) -> Result<String, String> {
        let mut cfg = read_config(&self.root)?;
        let rk: Key = Zeroizing::new(random::<32>());
        cfg.recovery = wrap(&rk, &self.key);
        write_config(&self.root, &cfg)?;
        Ok(recovery_to_text(&rk))
    }

    fn seal(&self, h: &Header, body: &[u8]) -> Vec<u8> {
        let hjson = serde_json::to_vec(h).expect("header");
        let hct = seal_raw(&self.key, &hjson, MAGIC);
        let bct = seal_raw(&self.key, body, &hct[..NONCE]); // 本体を見出しに結びつける
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&(hct.len() as u32).to_le_bytes());
        out.extend_from_slice(&hct);
        out.extend_from_slice(&bct);
        out
    }

    fn read_header(&self, file: &Path) -> Option<Header> {
        let mut f = fs::File::open(file).ok()?;
        let mut head = [0u8; 12];
        f.read_exact(&mut head).ok()?;
        if &head[..8] != MAGIC {
            return None;
        }
        let len = u32::from_le_bytes(head[8..12].try_into().ok()?) as usize;
        if len > 64 * 1024 {
            return None;
        }
        let mut hct = vec![0u8; len];
        f.read_exact(&mut hct).ok()?;
        serde_json::from_slice(&open_raw(&self.key, &hct, MAGIC)?).ok()
    }

    fn open_blob(&self, data: &[u8]) -> Option<(Header, Vec<u8>)> {
        if data.len() < 12 || &data[..8] != MAGIC {
            return None;
        }
        let len = u32::from_le_bytes(data[8..12].try_into().ok()?) as usize;
        let hct = data.get(12..12 + len)?;
        let h: Header = serde_json::from_slice(&open_raw(&self.key, hct, MAGIC)?).ok()?;
        let body = open_raw(&self.key, data.get(12 + len..)?, &hct[..NONCE])?;
        Some((h, body))
    }

    /// data/ の全ファイルの見出しを読み、パスの一覧を作り直す
    pub fn scan(&mut self) {
        self.items.clear();
        self.by_file.clear();
        let Ok(rd) = fs::read_dir(self.data_dir()) else { return };
        let mut files: Vec<String> = rd
            .flatten()
            .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.to_lowercase().ends_with(&format!(".{EXT}")))
            .collect();
        // RedNote が付けた名前を先に（競合コピーより元のファイルを優先）
        files.sort_by(|a, b| is_plain_id(b).cmp(&is_plain_id(a)).then(a.cmp(b)));
        for f in files {
            let abs = self.data_dir().join(&f);
            if let Some(h) = self.read_header(&abs) {
                self.add(h, f);
            }
        }
    }

    fn add(&mut self, h: Header, file: String) -> String {
        let mut path = h.p.trim_matches('/').to_string();
        if self.items.contains_key(&lower(&path)) {
            if h.d {
                return lower(&path); // 同じフォルダが2つあっても1つとして扱う
            }
            let (stem, ext) = split_ext(&h.p);
            let mut n = 2;
            loop {
                path = format!("{stem} (競合コピー {n}){ext}");
                if !self.items.contains_key(&lower(&path)) {
                    break;
                }
                n += 1;
            }
        }
        let key = lower(&path);
        self.by_file.insert(file.clone(), key.clone());
        self.items.insert(key.clone(), Item { path, file, dir: h.d });
        key
    }

    fn remove_item(&mut self, key: &str) -> Option<Item> {
        let it = self.items.remove(key)?;
        self.by_file.remove(&it.file);
        Some(it)
    }

    /// フォルダ（明示的に作ったもの＋ファイルの親フォルダ）
    fn dirs(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for it in self.items.values() {
            if it.dir {
                out.insert(it.path.clone());
            }
            let mut p = it.path.as_str();
            while let Some(i) = p.rfind('/') {
                p = &p[..i];
                out.insert(p.to_string());
            }
        }
        out
    }

    pub fn exists(&self, path: &str) -> bool {
        let k = lower(path.trim_matches('/'));
        self.items.contains_key(&k) || self.dirs().iter().any(|d| lower(d) == k)
    }

    pub fn is_dir(&self, path: &str) -> bool {
        let k = lower(path.trim_matches('/'));
        self.dirs().iter().any(|d| lower(d) == k)
    }

    pub fn list(&self) -> Vec<Entry> {
        let mut out: Vec<Entry> = self.dirs().into_iter().map(|p| Entry { path: p, is_dir: true }).collect();
        out.extend(self.items.values().filter(|i| !i.dir).map(|i| Entry { path: i.path.clone(), is_dir: false }));
        // 親フォルダ → 中身の順（名前順の深さ優先）
        out.sort_by(|a, b| a.path.split('/').cmp(b.path.split('/')));
        out
    }

    pub fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let it = self
            .items
            .get(&lower(path.trim_matches('/')))
            .filter(|i| !i.dir)
            .ok_or_else(|| "読み込めません: ファイルが見つかりません".to_string())?;
        let data = fs::read(self.data_dir().join(&it.file)).map_err(|e| format!("読み込めません: {e}"))?;
        self.open_blob(&data)
            .map(|(_, b)| b)
            .ok_or_else(|| "読み込めません: ファイルが壊れているか、鍵が違います".to_string())
    }

    fn new_file_name() -> String {
        let b = random::<16>();
        let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
        format!("{hex}.{EXT}")
    }

    /// 書き込み（なければ作る）。戻り値は保存したファイルの実パス
    pub fn write(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
        let path = path.trim_matches('/').to_string();
        let key = lower(&path);
        let file = match self.items.get(&key) {
            Some(it) if it.dir => return Err("同じ名前のフォルダがあります".into()),
            Some(it) => it.file.clone(),
            None => Self::new_file_name(),
        };
        let blob = self.seal(&Header { p: path.clone(), d: false }, data);
        crate::vault::write_atomic(&self.data_dir().join(&file), &blob)?;
        if !self.items.contains_key(&key) {
            self.by_file.insert(file.clone(), key.clone());
            self.items.insert(key, Item { path, file, dir: false });
        }
        Ok(())
    }

    pub fn create(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
        if self.exists(path) {
            return Err("同じ名前のノートがすでにあります".into());
        }
        self.write(path, data)
    }

    pub fn mkdir(&mut self, path: &str) -> Result<(), String> {
        if self.exists(path) {
            return Err("同じ名前のフォルダがすでにあります".into());
        }
        let path = path.trim_matches('/').to_string();
        let file = Self::new_file_name();
        let blob = self.seal(&Header { p: path.clone(), d: true }, b"");
        crate::vault::write_atomic(&self.data_dir().join(&file), &blob)?;
        self.add(Header { p: path, d: true }, file);
        Ok(())
    }

    /// 名前の変更・移動（フォルダなら中身ごと）
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        let from = from.trim_matches('/').to_string();
        let to = to.trim_matches('/').to_string();
        if !self.exists(&from) {
            return Err("元のファイルが見つかりません".into());
        }
        if self.exists(&to) && lower(&from) != lower(&to) {
            return Err("同じ名前がすでにあります".into());
        }
        let moving: Vec<Item> = self.items.values().filter(|i| is_under(&i.path, &from)).cloned().collect();
        let was_implicit_dir = moving.iter().all(|i| lower(&i.path) != lower(&from));
        for it in &moving {
            let new_path = format!("{to}{}", &it.path[from.len()..]);
            let abs = self.data_dir().join(&it.file);
            let data = fs::read(&abs).map_err(|e| format!("名前を変更できません: {e}"))?;
            let (_, body) = self.open_blob(&data).ok_or_else(|| "名前を変更できません: ファイルが壊れています".to_string())?;
            let blob = self.seal(&Header { p: new_path.clone(), d: it.dir }, &body);
            crate::vault::write_atomic(&abs, &blob)?;
            self.remove_item(&lower(&it.path));
            self.by_file.insert(it.file.clone(), lower(&new_path));
            self.items.insert(lower(&new_path), Item { path: new_path, file: it.file.clone(), dir: it.dir });
        }
        // 中身のない「暗黙のフォルダ」はない。空のフォルダを移動したときは新しく作る
        if moving.is_empty() && was_implicit_dir {
            self.mkdir(&to)?;
        }
        Ok(())
    }

    /// 削除（フォルダなら中身ごと）。消すファイルの実パスを返す（ごみ箱へ移すのは呼び出し側）
    pub fn take_for_delete(&mut self, path: &str) -> Result<Vec<PathBuf>, String> {
        let path = path.trim_matches('/').to_string();
        if path.is_empty() {
            return Err("ノートフォルダ自体は削除できません".into());
        }
        if !self.exists(&path) {
            return Err("ファイルが見つかりません".into());
        }
        let keys: Vec<String> = self.items.values().filter(|i| is_under(&i.path, &path)).map(|i| lower(&i.path)).collect();
        let mut out = Vec::new();
        for k in keys {
            if let Some(it) = self.remove_item(&k) {
                out.push(self.data_dir().join(it.file));
            }
        }
        Ok(out)
    }

    /// 暗号化した小さな設定（作業状態など）を .rednote/ に保存・読み込みする
    pub fn save_meta(&self, name: &str, data: &[u8]) -> Result<(), String> {
        let blob = self.seal(&Header { p: format!(".meta/{name}"), d: false }, data);
        crate::vault::write_atomic(&self.root.join(META_DIR).join(format!("{name}.{EXT}")), &blob)
    }

    pub fn load_meta(&self, name: &str) -> Option<Vec<u8>> {
        let data = fs::read(self.root.join(META_DIR).join(format!("{name}.{EXT}"))).ok()?;
        self.open_blob(&data).map(|(_, b)| b)
    }

    /// ファイルの変更通知を受けて一覧を更新し、変わった（本当の）パスを返す
    pub fn on_fs_change(&mut self, abs: &Path) -> Vec<String> {
        if abs.parent() != Some(self.data_dir().as_path()) {
            return vec![];
        }
        let Some(file) = abs.file_name().map(|n| n.to_string_lossy().into_owned()) else { return vec![] };
        if !file.to_lowercase().ends_with(&format!(".{EXT}")) {
            return vec![];
        }
        let mut changed = Vec::new();
        if let Some(old) = self.by_file.get(&file).cloned() {
            if let Some(it) = self.remove_item(&old) {
                changed.push(it.path);
            }
        }
        if abs.is_file() {
            if let Some(h) = self.read_header(abs) {
                let key = self.add(h, file);
                if let Some(it) = self.items.get(&key) {
                    changed.push(it.path.clone());
                }
            }
        }
        changed.dedup();
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fast(root: &Path, _pass: &str) -> (CryptVault, String) {
        create(root).unwrap()
    }

    #[test]
    fn device_key_recovery_and_old_passcode() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(probe(d.path()), "empty");
        let (mut v, rk) = create(d.path()).unwrap();
        assert_eq!(probe(d.path()), "vault");
        v.write("日記/2026-11/2026-11-29.md", "# 秘密の話".as_bytes()).unwrap();
        let key = v.master_b64();
        drop(v);
        // この端末の鍵で開く
        let v = open_with_key(d.path(), &key).unwrap();
        assert_eq!(v.read("日記/2026-11/2026-11-29.md").unwrap(), "# 秘密の話".as_bytes());
        assert!(open_with_key(d.path(), &b64(&[7u8; 32])).is_err());
        // 新しい端末：回復キーで開く（小文字・空白区切りでも）
        assert!(unlock(d.path(), "AAAA-BBBB").is_err());
        let v2 = unlock(d.path(), &rk.replace('-', " ").to_lowercase()).unwrap();
        assert_eq!(v2.master_b64(), key);
        // 回復キーを作り直すと、前のものは使えない
        let rk2 = v2.new_recovery().unwrap();
        assert!(unlock(d.path(), &rk).is_err());
        assert!(unlock(d.path(), &rk2).is_ok());
        assert!(create(d.path()).is_err());
    }

    #[test]
    fn old_vault_opens_with_passcode_once() {
        // v0.1 の形（パスコードあり・確かめ用の値なし）
        let d = tempfile::tempdir().unwrap();
        let master = random::<32>();
        let rk = random::<32>();
        let kdf = Kdf::new(1024, 1);
        let kek = derive("himitsu42", &kdf).unwrap();
        let cfg = Config { format: "rednote-vault".into(), version: 1, id: None, recovery: wrap(&rk, &master), check: None, kdf: Some(kdf), pass: Some(wrap(&kek, &master)) };
        fs::create_dir_all(d.path().join(DATA_DIR)).unwrap();
        write_config(d.path(), &cfg).unwrap();
        let id_before = vault_id(d.path()).unwrap();
        // 確かめ用の値がないので、端末の鍵だけでは開かない
        assert!(open_with_key(d.path(), &b64(&master)).is_err());
        assert!(unlock(d.path(), "wrong-pass").is_err());
        let v = unlock(d.path(), "himitsu42").unwrap();
        assert_eq!(vault_id(d.path()).unwrap(), id_before);
        assert!(open_with_key(d.path(), &v.master_b64()).is_ok());
        assert!(unlock(d.path(), &recovery_to_text(&rk)).is_ok());
    }

    #[test]
    fn names_and_contents_are_hidden() {
        let d = tempfile::tempdir().unwrap();
        let (mut v, _) = fast(d.path(), "secret123");
        v.write("ひみつ/好きな人.md", "名前は内緒".as_bytes()).unwrap();
        v.write("attachments/写真.png", &[137, 80, 78, 71, 1, 2, 3]).unwrap();
        v.mkdir("創作").unwrap();
        let mut seen = Vec::new();
        for e in walkdir(d.path()) {
            seen.push(e.to_string_lossy().into_owned());
            if e.is_file() {
                let bytes = fs::read(&e).unwrap();
                for needle in ["好きな人", "名前は内緒", "ひみつ", "創作", "写真"] {
                    assert!(!contains(&bytes, needle.as_bytes()), "{needle} が {e:?} に見える");
                }
                assert!(!contains(&bytes, &[137, 80, 78, 71, 1, 2, 3]));
            }
        }
        assert!(seen.iter().all(|p| !p.contains("好き") && !p.contains("ひみつ") && !p.contains("創作")), "{seen:?}");
        let paths: Vec<_> = v.list().into_iter().map(|e| (e.path, e.is_dir)).collect();
        assert_eq!(
            paths,
            vec![
                ("attachments".to_string(), true),
                ("attachments/写真.png".to_string(), false),
                ("ひみつ".to_string(), true),
                ("ひみつ/好きな人.md".to_string(), false),
                ("創作".to_string(), true)
            ]
        );
    }

    #[test]
    fn rename_folder_and_delete() {
        let d = tempfile::tempdir().unwrap();
        let (mut v, _) = fast(d.path(), "secret123");
        v.write("創作/長編/第1章.md", b"a").unwrap();
        v.write("創作/長編/第2章.md", b"b").unwrap();
        v.write("創作/メモ.md", b"c").unwrap();
        v.rename("創作/長編", "創作/星降る図書館").unwrap();
        assert_eq!(v.read("創作/星降る図書館/第2章.md").unwrap(), b"b");
        assert!(!v.exists("創作/長編"));
        assert!(v.create("創作/メモ.md", b"x").is_err());
        assert!(v.rename("創作/メモ.md", "創作/星降る図書館/第1章.md").is_err());
        let gone = v.take_for_delete("創作/星降る図書館").unwrap();
        assert_eq!(gone.len(), 2);
        assert!(!v.exists("創作/星降る図書館/第1章.md"));
        assert!(v.exists("創作/メモ.md"));
        // 開き直しても同じ
        let files_before = fs::read_dir(d.path().join(DATA_DIR)).unwrap().count();
        assert_eq!(files_before, 3); // 消した2つのファイルはまだ残っている（ごみ箱へ移すのは呼び出し側）
    }

    #[test]
    fn conflict_copies_show_up_as_copies() {
        let d = tempfile::tempdir().unwrap();
        let (mut v, _) = fast(d.path(), "secret123");
        v.write("日記/今日.md", b"PC").unwrap();
        let file = v.items.values().next().unwrap().file.clone();
        let stem = file.trim_end_matches(".sn");
        // Dropbox が作る競合コピー
        fs::copy(
            d.path().join(DATA_DIR).join(&file),
            d.path().join(DATA_DIR).join(format!("{stem} (Taro's conflicted copy 2026-11-30).sn")),
        )
        .unwrap();
        v.scan();
        let paths: Vec<_> = v.list().into_iter().filter(|e| !e.is_dir).map(|e| e.path).collect();
        assert_eq!(paths, vec!["日記/今日 (競合コピー 2).md", "日記/今日.md"]);
        assert_eq!(v.read("日記/今日 (競合コピー 2).md").unwrap(), b"PC");
        // 競合コピーを採用：元を消して、コピーを元の名前に
        v.take_for_delete("日記/今日.md").unwrap();
        v.rename("日記/今日 (競合コピー 2).md", "日記/今日.md").unwrap();
        assert_eq!(v.read("日記/今日.md").unwrap(), b"PC");
    }

    #[test]
    fn fs_change_maps_to_real_paths() {
        let d = tempfile::tempdir().unwrap();
        let (mut v, _) = fast(d.path(), "secret123");
        v.write("a.md", b"1").unwrap();
        let file = v.items.values().next().unwrap().file.clone();
        let abs = d.path().join(DATA_DIR).join(&file);
        // ほかの端末で名前が変わった
        let other = unlock_fast_clone(&v);
        let blob = other.seal(&Header { p: "b.md".into(), d: false }, b"2");
        fs::write(&abs, blob).unwrap();
        let mut changed = v.on_fs_change(&abs);
        changed.sort();
        assert_eq!(changed, vec!["a.md", "b.md"]);
        assert_eq!(v.read("b.md").unwrap(), b"2");
        fs::remove_file(&abs).unwrap();
        assert_eq!(v.on_fs_change(&abs), vec!["b.md"]);
        assert!(!v.exists("b.md"));
    }

    #[test]
    fn recovery_text_roundtrip() {
        let k = random::<32>();
        let t = recovery_to_text(&k);
        assert_eq!(*recovery_from_text(&t).unwrap(), k);
        assert_eq!(*recovery_from_text(&t.replace('-', " ").to_lowercase()).unwrap(), k);
    }

    #[test]
    fn meta_is_encrypted() {
        let d = tempfile::tempdir().unwrap();
        let (v, _) = fast(d.path(), "secret123");
        v.save_meta("workspace", "{\"recent\":[\"ひみつ.md\"]}".as_bytes()).unwrap();
        assert_eq!(v.load_meta("workspace").unwrap(), "{\"recent\":[\"ひみつ.md\"]}".as_bytes());
        let raw = fs::read(d.path().join(META_DIR).join("workspace.sn")).unwrap();
        assert!(!contains(&raw, "ひみつ".as_bytes()));
    }

    fn unlock_fast_clone(v: &CryptVault) -> CryptVault {
        CryptVault { root: v.root.clone(), key: v.key.clone(), items: BTreeMap::new(), by_file: HashMap::new() }
    }

    fn contains(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    fn walkdir(p: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for e in fs::read_dir(p).unwrap().flatten() {
            let path = e.path();
            out.push(path.clone());
            if path.is_dir() {
                out.extend(walkdir(&path));
            }
        }
        out
    }
}
