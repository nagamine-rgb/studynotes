// StudyNotes と RedNote の違い（同じソースから2つのアプリを作る）
// RedNote：秘密の日記・創作ノート。フォルダ全体を暗号化する（鍵は端末ごとに保存。パスコードなし）。
const query = typeof location !== "undefined" ? new URLSearchParams(location.search) : new URLSearchParams();

/** RedNote として動くか（ビルド時の VITE_FLAVOR=rednote。ブラウザでの確認用に ?rednote でも） */
export const REDNOTE = import.meta.env.VITE_FLAVOR === "rednote" || query.has("rednote");

export const APP_NAME = REDNOTE ? "RedNote" : "StudyNotes";

/** 画面の言葉 */
export const T = REDNOTE
  ? {
      mask: "隠す",
      maskOn: "隠す ON",
      maskMode: "隠す表示",
      maskTitle: "キーワード・ネタバレを隠して表示（Ctrl+M）",
      maskEnd: "隠す表示を終える（Ctrl+M）",
      maskHint: "Ctrl+M：隠す",
      maskSection: "隠す表示",
    }
  : {
      mask: "暗記",
      maskOn: "暗記 ON",
      maskMode: "暗記モード",
      maskTitle: "暗記モード（Ctrl+M）",
      maskEnd: "暗記モードを終える（Ctrl+M）",
      maskHint: "Ctrl+M：暗記",
      maskSection: "暗記モード",
    };

/** 日記の置き場所：日記/2026-11/2026-11-29.md */
export const DIARY_DIR = "日記";

const WEEK = ["日", "月", "火", "水", "木", "金", "土"];

export function ymd(d: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

export function diaryPath(d: Date): string {
  const s = ymd(d);
  return `${DIARY_DIR}/${s.slice(0, 7)}/${s}.md`;
}

export function diaryTemplate(d: Date): string {
  return `# ${d.getFullYear()}年${d.getMonth() + 1}月${d.getDate()}日（${WEEK[d.getDay()]}）\n\n`;
}

/** ノート名が 2026-11-29 の形なら、その日の日記とみなす */
export function diaryDateOf(path: string): string | null {
  const m = /(?:^|\/)(\d{4}-\d{2}-\d{2})\.md$/i.exec(path);
  return m ? m[1] : null;
}
