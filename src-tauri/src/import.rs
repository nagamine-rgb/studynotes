//! ほかのアプリ（Obsidian など）のノートを取り込む。
//! - フォルダを選ぶと、中のフォルダ構成ごと「取り込み先/フォルダ名/…」に入れる。ファイルを選ぶとそのまま入れる
//! - .md と画像だけ。「.」で始まる名前（.obsidian・.trash・.git など）は取り込まない
//! - 文字コードは UTF-8（BOM は外す）。UTF-8 でなければ Shift_JIS として読み、UTF-8 にする
//! - 同じ名前があれば「名前 2」にして上書きしない
//! - RedNote は保存先が暗号化フォルダなので、取り込むと同時に暗号化される
use crate::store::Store;
use crate::vault::IMAGE_EXTS;
use serde::Serialize;
use std::fs;
use std::path::Path;

#[derive(Serialize, Default, Debug)]
pub struct ImportSummary {
    pub notes: usize,
    pub images: usize,
    /// 取り込まなかったファイル（PDF など）
    pub skipped: usize,
    /// 同じ名前があったので名前を変えたもの
    pub renamed: usize,
    /// 文字コードを Shift_JIS から変えたもの
    pub converted: usize,
    pub errors: Vec<String>,
    /// 取り込みに成功した元のファイル（取り込み口の後片付けに使う）
    #[serde(skip)]
    pub done: Vec<std::path::PathBuf>,
}

fn ext_of(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// バイト列を UTF-8 の文字列に（UTF-8 でなければ Shift_JIS として読む）。2つ目は変換したか
pub fn decode_text(b: &[u8]) -> (String, bool) {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    match std::str::from_utf8(b) {
        Ok(s) => (s.replace("\r\n", "\n"), false),
        Err(_) => {
            let (s, _, _) = encoding_rs::SHIFT_JIS.decode(b);
            (s.replace("\r\n", "\n"), true)
        }
    }
}

/// 空いている名前（"a/b.md" があれば "a/b 2.md"、"a/b 3.md" …）
fn unique(store: &Store, rel: &str) -> (String, bool) {
    if !store.exists(rel) {
        return (rel.to_string(), false);
    }
    let name_start = rel.rfind('/').map(|i| i + 1).unwrap_or(0);
    let (stem, ext) = match rel[name_start..].rfind('.') {
        Some(i) if i > 0 => rel.split_at(name_start + i),
        _ => (rel, ""),
    };
    let mut n = 2;
    loop {
        let c = format!("{stem} {n}{ext}");
        if !store.exists(&c) {
            return (c, true);
        }
        n += 1;
    }
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{}/{name}", dir.trim_end_matches('/'))
    }
}

fn import_file(store: &Store, src: &Path, dest_rel: &str, sum: &mut ImportSummary) {
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = ext_of(&name);
    let is_note = ext == "md" || ext == "markdown";
    let is_image = IMAGE_EXTS.contains(&ext.as_str());
    if !is_note && !is_image {
        sum.skipped += 1;
        return;
    }
    let bytes = match fs::read(src) {
        Ok(b) => b,
        Err(e) => {
            if sum.errors.len() < 20 {
                sum.errors.push(format!("{name}: {e}"));
            }
            return;
        }
    };
    let target = if ext == "markdown" { format!("{}.md", dest_rel.trim_end_matches(".markdown")) } else { dest_rel.to_string() };
    let (target, renamed) = unique(store, &target);
    let data = if is_note {
        let (text, converted) = decode_text(&bytes);
        if converted {
            sum.converted += 1;
        }
        text.into_bytes()
    } else {
        bytes
    };
    match store.create(&target, &data) {
        Ok(()) => {
            if renamed {
                sum.renamed += 1;
            }
            if is_note {
                sum.notes += 1;
            } else {
                sum.images += 1;
            }
            sum.done.push(src.to_path_buf());
        }
        Err(e) => {
            if sum.errors.len() < 20 {
                sum.errors.push(format!("{name}: {e}"));
            }
        }
    }
}

fn import_dir(store: &Store, src: &Path, dest_rel: &str, sum: &mut ImportSummary) {
    let Ok(rd) = fs::read_dir(src) else {
        sum.errors.push(format!("フォルダを読めません: {}", src.display()));
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue; // .obsidian・.trash・.git など
        }
        let path = e.path();
        let rel = join(dest_rel, &name);
        if path.is_dir() {
            import_dir(store, &path, &rel, sum);
        } else {
            import_file(store, &path, &rel, sum);
        }
    }
}

/// paths（フォルダかファイル）を、ノートフォルダの dest（"" は一番上）に取り込む
pub fn import_paths(store: &Store, paths: &[String], dest: &str) -> ImportSummary {
    let mut sum = ImportSummary::default();
    let root = store.root();
    for p in paths {
        let src = Path::new(p);
        // 自分のノートフォルダの中から取り込むと終わらなくなる
        if let (Ok(a), Ok(b)) = (fs::canonicalize(src), fs::canonicalize(&root)) {
            if a.starts_with(&b) && !store.is_crypt() {
                sum.errors.push("ノートフォルダの中のファイルは取り込めません（もう読み込まれています）".into());
                continue;
            }
        }
        let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if src.is_dir() {
            let (rel, _) = unique(store, &join(dest, &name));
            import_dir(store, src, &rel, &mut sum);
        } else if src.is_file() {
            import_file(store, src, &join(dest, &name), &mut sum);
        }
    }
    sum
}

/// RedNote の「取り込み口」フォルダ（ノートフォルダの中の 取り込み）
pub const INBOX: &str = "取り込み";

/// 取り込み口の中身を取り込み、取り込めた元のファイルは消す（平文を残さないため、ごみ箱にも入れない）
pub fn import_inbox(store: &Store) -> Option<ImportSummary> {
    let inbox = store.root().join(INBOX);
    let items: Vec<String> = fs::read_dir(&inbox)
        .ok()?
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path().to_string_lossy().into_owned())
        .collect();
    if items.is_empty() {
        return None;
    }
    let mut sum = ImportSummary::default();
    for item in &items {
        let p = Path::new(item);
        if p.is_dir() {
            // 取り込み口に入れたフォルダは、その名前のフォルダとして取り込む
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let (rel, _) = unique(store, &name);
            import_dir(store, p, &rel, &mut sum);
        } else {
            import_file(store, p, &p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), &mut sum);
        }
    }
    for f in &sum.done {
        let _ = fs::remove_file(f);
    }
    // 空になったフォルダを片付ける（取り込み口そのものは残す）
    fn prune(dir: &Path) {
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                if e.path().is_dir() {
                    prune(&e.path());
                    let _ = fs::remove_dir(e.path());
                }
            }
        }
    }
    prune(&inbox);
    Some(sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn obsidian_vault(dir: &Path) {
        fs::create_dir_all(dir.join(".obsidian")).unwrap();
        fs::write(dir.join(".obsidian/app.json"), "{}").unwrap();
        fs::create_dir_all(dir.join("英語/文法")).unwrap();
        fs::create_dir_all(dir.join("添付")).unwrap();
        fs::write(dir.join("英語/単語.md"), "\u{FEFF}# 単語\r\n#英語 [[文法/仮定法]]\r\n").unwrap();
        fs::write(dir.join("英語/文法/仮定法.md"), "---\ntags: [文法]\n---\n本文").unwrap();
        let (sjis, _, _) = encoding_rs::SHIFT_JIS.encode("昔のメモ");
        fs::write(dir.join("古いメモ.md"), sjis).unwrap();
        fs::write(dir.join("添付/図.png"), [137, 80, 78, 71]).unwrap();
        fs::write(dir.join("資料.pdf"), "pdf").unwrap();
    }

    #[test]
    fn imports_obsidian_vault_into_plain_folder() {
        let src = tempfile::tempdir().unwrap();
        let src = src.path().join("MyVault");
        obsidian_vault(&src);
        let dst = tempfile::tempdir().unwrap();
        let store = Store::Plain(dst.path().to_path_buf());
        fs::write(dst.path().join("x.md"), "").unwrap();
        let s = import_paths(&store, &[src.to_string_lossy().into_owned()], "");
        assert_eq!((s.notes, s.images, s.skipped, s.converted), (3, 1, 1, 1), "{s:?}");
        assert_eq!(fs::read_to_string(dst.path().join("MyVault/英語/単語.md")).unwrap(), "# 単語\n#英語 [[文法/仮定法]]\n");
        assert_eq!(fs::read_to_string(dst.path().join("MyVault/古いメモ.md")).unwrap(), "昔のメモ");
        assert!(dst.path().join("MyVault/添付/図.png").exists());
        assert!(!dst.path().join("MyVault/.obsidian").exists());
        // もう一度取り込むと、別のフォルダ（MyVault 2）に入る
        let s2 = import_paths(&store, &[src.to_string_lossy().into_owned()], "");
        assert_eq!(s2.notes, 3);
        assert!(dst.path().join("MyVault 2/英語/単語.md").exists());
        // ファイルだけ・同じ名前は「 2」
        let one = src.join("英語/単語.md").to_string_lossy().into_owned();
        import_paths(&store, &[one.clone()], "");
        let s3 = import_paths(&store, &[one], "");
        assert_eq!(s3.renamed, 1);
        assert!(dst.path().join("単語 2.md").exists());
    }

    #[test]
    fn rednote_inbox_encrypts_and_removes_plaintext() {
        let dst = tempfile::tempdir().unwrap();
        let (v, _) = crate::crypt::create(dst.path()).unwrap();
        let store = Store::Crypt(Arc::new(Mutex::new(v)));
        let inbox = dst.path().join(INBOX);
        obsidian_vault(&inbox.join("MyVault"));
        fs::write(inbox.join("ひとつ.md"), "秘密").unwrap();
        let s = import_inbox(&store).unwrap();
        assert_eq!((s.notes, s.images), (4, 1), "{s:?}");
        assert_eq!(store.read_string("ひとつ.md").unwrap(), "秘密");
        assert_eq!(store.read_string("MyVault/英語/文法/仮定法.md").unwrap(), "---\ntags: [文法]\n---\n本文");
        // 取り込めたものは消え、取り込まなかったもの（PDF・.obsidian）だけ残る
        assert!(!inbox.join("ひとつ.md").exists());
        assert!(!inbox.join("MyVault/英語").exists());
        assert!(inbox.join("MyVault/資料.pdf").exists());
        assert!(inbox.exists());
        assert!(import_inbox(&Store::Plain(tempfile::tempdir().unwrap().path().to_path_buf())).is_none());
    }
}
