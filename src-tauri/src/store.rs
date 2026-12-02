//! ノートフォルダの保存先。StudyNotes は普通のファイル（Plain）、RedNote は暗号化フォルダ（Crypt）。
//! どちらも「ノートフォルダ内の相対パス（/ 区切り）」で読み書きする。
use crate::crypt::CryptVault;
use crate::paths::resolve;
use crate::vault::{walk, write_atomic, Entry};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const PLAIN_META: &str = ".studynote";

#[derive(Clone)]
pub enum Store {
    Plain(PathBuf),
    Crypt(Arc<Mutex<CryptVault>>),
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Store {
    pub fn root(&self) -> PathBuf {
        match self {
            Store::Plain(r) => r.clone(),
            Store::Crypt(v) => locked(v).root().to_path_buf(),
        }
    }

    pub fn is_crypt(&self) -> bool {
        matches!(self, Store::Crypt(_))
    }

    pub fn list(&self) -> Vec<Entry> {
        match self {
            Store::Plain(root) => {
                let mut out = Vec::new();
                walk(root, root, &mut out);
                out
            }
            Store::Crypt(v) => locked(v)
                .list()
                .into_iter()
                .map(|e| Entry { name: e.path.rsplit('/').next().unwrap_or("").to_string(), path: e.path, is_dir: e.is_dir })
                .collect(),
        }
    }

    pub fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        match self {
            Store::Plain(root) => fs::read(resolve(root, path)?).map_err(|e| format!("読み込めません: {e}")),
            Store::Crypt(v) => locked(v).read(path),
        }
    }

    pub fn read_string(&self, path: &str) -> Result<String, String> {
        String::from_utf8(self.read(path)?).map_err(|_| "読み込めません: 文字コードが UTF-8 ではありません".to_string())
    }

    pub fn write(&self, path: &str, data: &[u8]) -> Result<(), String> {
        match self {
            Store::Plain(root) => write_atomic(&resolve(root, path)?, data),
            Store::Crypt(v) => locked(v).write(path, data),
        }
    }

    pub fn create(&self, path: &str, data: &[u8]) -> Result<(), String> {
        match self {
            Store::Plain(root) => {
                let abs = resolve(root, path)?;
                if abs.exists() {
                    return Err("同じ名前のノートがすでにあります".into());
                }
                write_atomic(&abs, data)
            }
            Store::Crypt(v) => locked(v).create(path, data),
        }
    }

    pub fn exists(&self, path: &str) -> bool {
        match self {
            Store::Plain(root) => resolve(root, path).map(|p| p.exists()).unwrap_or(false),
            Store::Crypt(v) => locked(v).exists(path),
        }
    }

    pub fn mkdir(&self, path: &str) -> Result<(), String> {
        match self {
            Store::Plain(root) => {
                let abs = resolve(root, path)?;
                if abs.exists() {
                    return Err("同じ名前のフォルダがすでにあります".into());
                }
                fs::create_dir_all(abs).map_err(|e| format!("フォルダを作れません: {e}"))
            }
            Store::Crypt(v) => locked(v).mkdir(path),
        }
    }

    pub fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        match self {
            Store::Plain(root) => {
                let a = resolve(root, from)?;
                let b = resolve(root, to)?;
                if !a.exists() {
                    return Err("元のファイルが見つかりません".into());
                }
                // Windows は大文字小文字を区別しないので、表記だけ変える場合は同一とみなす
                let same = a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase();
                if b.exists() && !same {
                    return Err("同じ名前がすでにあります".into());
                }
                if let Some(parent) = b.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                fs::rename(a, b).map_err(|e| format!("名前を変更できません: {e}"))
            }
            Store::Crypt(v) => locked(v).rename(from, to),
        }
    }

    pub fn delete(&self, path: &str) -> Result<(), String> {
        match self {
            Store::Plain(root) => {
                let abs = resolve(root, path)?;
                if abs == *root {
                    return Err("ノートフォルダ自体は削除できません".into());
                }
                remove_to_trash(root, PLAIN_META, &abs)
            }
            Store::Crypt(v) => {
                let (root, files) = {
                    let mut g = locked(v);
                    (g.root().to_path_buf(), g.take_for_delete(path)?)
                };
                for f in files {
                    remove_to_trash(&root, crate::crypt::META_DIR, &f)?;
                }
                Ok(())
            }
        }
    }

    pub fn workspace_load(&self) -> Option<String> {
        match self {
            Store::Plain(root) => fs::read_to_string(root.join(PLAIN_META).join("workspace.json")).ok(),
            Store::Crypt(v) => locked(v).load_meta("workspace").and_then(|b| String::from_utf8(b).ok()),
        }
    }

    pub fn workspace_save(&self, json: &str) -> Result<(), String> {
        match self {
            Store::Plain(root) => write_atomic(&root.join(PLAIN_META).join("workspace.json"), json.as_bytes()),
            Store::Crypt(v) => locked(v).save_meta("workspace", json.as_bytes()),
        }
    }

    /// ファイルの変更通知（実パス）を、画面に知らせるノートのパスにする
    pub fn changed_paths(&self, abs: &Path) -> Vec<String> {
        match self {
            Store::Plain(root) => crate::watcher::changed_path(root, abs).into_iter().collect(),
            Store::Crypt(v) => locked(v).on_fs_change(abs),
        }
    }
}

#[cfg(not(target_os = "android"))]
pub(crate) fn remove_to_trash(_root: &Path, _meta: &str, abs: &Path) -> Result<(), String> {
    trash::delete(abs).map_err(|e| format!("ごみ箱に移せません: {e}"))
}

/// Android にはごみ箱がないので、ノートフォルダ内の .studynote/trash（RedNote は .rednote/trash）に移す
#[cfg(target_os = "android")]
pub(crate) fn remove_to_trash(root: &Path, meta: &str, abs: &Path) -> Result<(), String> {
    let dir = root.join(meta).join("trash");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
    fs::rename(abs, dir.join(format!("{stamp}_{name}"))).map_err(|e| format!("削除できません: {e}"))
}
