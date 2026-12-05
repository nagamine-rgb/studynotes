// ノートフォルダが、OneDrive・Dropbox などクラウドの同期フォルダの中にあるかを、パスから推測する
// （アプリの Cloudflare 同期と二重になって競合やファイルの消失が起きやすいため、選ぶときに注意を出す）

const SERVICES: [RegExp, string][] = [
  [/(^|[\\/])onedrive( - [^\\/]+)?([\\/]|$)/i, "OneDrive"],
  [/(^|[\\/])dropbox( \([^\\/]+\))?([\\/]|$)/i, "Dropbox"],
  [/(^|[\\/])(google ?drive|マイドライブ|my drive)([\\/]|$)/i, "Google ドライブ"],
  [/(^|[\\/])(icloud ?drive|iclouddrive)([\\/]|$)/i, "iCloud Drive"],
  [/(^|[\\/])box( sync)?([\\/]|$)/i, "Box"],
  [/(^|[\\/])(foldersync)([\\/]|$)/i, "FolderSync"],
];

/** クラウドの同期フォルダの中なら、そのサービス名 */
export function cloudServiceOf(path: string | null | undefined): string | null {
  if (!path) return null;
  for (const [re, name] of SERVICES) if (re.test(path)) return name;
  return null;
}
