// タグ（Obsidian と同じ書き方）
// ・本文の #英語 #歴史/鎌倉（# の前は行頭か空白など。数字だけは × 例 #1）
// ・ノートの先頭の --- で囲んだ部分（フロントマター）の tags: / tag:
// ・コード（` ` や ``` ```）の中は数えない。大文字小文字は区別しない

/** 本文中のタグ（m[1] が前の文字、m[2] がタグ名） */
export const TAG_RE = /(^|[\s（「『【、。,，(])#([\p{L}\p{N}_\-/]*[\p{L}_\-][\p{L}\p{N}_\-/]*)/gu;

function clean(tag: string): string {
  return tag.replace(/^#/, "").replace(/\/+$/, "").trim();
}

/** フロントマター（先頭の --- 〜 ---）の行数。なければ 0 */
export function frontmatterLines(text: string): number {
  const lines = text.split("\n");
  if (lines.length < 2 || lines[0].trim() !== "---") return 0;
  for (let i = 1; i < lines.length; i++) if (lines[i].trim() === "---" || lines[i].trim() === "...") return i + 1;
  return 0;
}

function frontmatterTags(lines: string[]): string[] {
  const out: string[] = [];
  for (let i = 0; i < lines.length; i++) {
    const m = /^(tags?|aliases_tags)\s*:\s*(.*)$/i.exec(lines[i]);
    if (!m || m[1].toLowerCase() === "aliases_tags") continue;
    const rest = m[2].trim();
    if (rest) {
      // tags: [a, b] ／ tags: a, b ／ tags: a b
      out.push(...rest.replace(/^\[|\]$/g, "").split(/[,\s]+/).map((t) => t.replace(/^["']|["']$/g, "")));
    } else {
      // tags:
      //   - a
      for (let j = i + 1; j < lines.length && /^\s*-\s+/.test(lines[j]); j++) out.push(lines[j].replace(/^\s*-\s+/, "").replace(/^["']|["']$/g, ""));
    }
  }
  return out.map(clean).filter(Boolean);
}

/** ノートのタグ（表記は最初に出てきたもの。重複なし） */
export function extractTags(text: string): string[] {
  const seen = new Map<string, string>();
  const add = (t: string) => {
    const c = clean(t);
    if (c && !/^\d+$/.test(c) && !seen.has(c.toLowerCase())) seen.set(c.toLowerCase(), c);
  };
  const lines = text.split("\n");
  const fm = frontmatterLines(text);
  if (fm) frontmatterTags(lines.slice(1, fm - 1)).forEach(add);
  let fence = false;
  for (let i = fm; i < lines.length; i++) {
    const line = lines[i];
    if (/^\s*(```|~~~)/.test(line)) {
      fence = !fence;
      continue;
    }
    if (fence) continue;
    const noCode = line.replace(/`[^`]*`/g, (s) => " ".repeat(s.length));
    for (const m of noCode.matchAll(TAG_RE)) add(m[2]);
  }
  return [...seen.values()];
}

/** tag が want と同じか、want の下の階層か（#歴史 で #歴史/鎌倉 も） */
export function tagMatches(tag: string, want: string): boolean {
  const t = tag.toLowerCase();
  const w = clean(want).toLowerCase();
  return t === w || t.startsWith(`${w}/`);
}

// ── タグの帯（ノートの上でタグを付け外しする）用 ──

const TAG_KEY = /^tags?\s*:/i;
const LIST_ITEM = /^\s*-\s+/;

/** フロントマターの後ろ（本文の始まり）の位置。フロントマターがなければ 0 */
export function frontmatterEnd(text: string): number {
  const fm = frontmatterLines(text);
  if (!fm) return 0;
  const lines = text.split("\n", fm);
  const end = lines.reduce((n, l) => n + l.length + 1, 0);
  return Math.min(end, text.length);
}

/** フロントマターがタグだけか（そのときは編集画面で隠し、帯で扱う） */
export function frontmatterOnlyTags(text: string): boolean {
  const fm = frontmatterLines(text);
  if (!fm) return false;
  const body = text.split("\n", fm).slice(1, fm - 1);
  return body.some((l) => TAG_KEY.test(l)) && body.every((l) => !l.trim() || TAG_KEY.test(l) || LIST_ITEM.test(l));
}

/** 編集画面で隠すフロントマターの後ろ（本文の始まり）。隠さないなら 0 */
export function hiddenFrontEnd(text: string): number {
  return frontmatterOnlyTags(text) ? frontmatterEnd(text) : 0;
}

/** フロントマターの tags: に書かれたタグ */
export function frontmatterTagList(text: string): string[] {
  const fm = frontmatterLines(text);
  if (!fm) return [];
  const seen = new Set<string>();
  return frontmatterTags(text.split("\n", fm).slice(1, fm - 1)).filter((t) => !seen.has(t.toLowerCase()) && seen.add(t.toLowerCase()));
}

/** 入力された言葉をタグ名にする（# は不要。空白は _ に。使えない文字は除く）。タグにできなければ null */
export function normalizeTag(input: string): string | null {
  const t = input
    .trim()
    .replace(/^#+/, "")
    .replace(/\s+/g, "_")
    .replace(/[^\p{L}\p{N}_\-/]/gu, "")
    .replace(/\/{2,}/g, "/")
    .replace(/^\/+|\/+$/g, "");
  if (!t || /^[\d/]+$/.test(t)) return null;
  return t;
}

/** フロントマターの tags: を tags に書き換える変更（ほかの項目は残す。空になればフロントマターごと消す） */
export function setFrontmatterTags(text: string, tags: string[]): { from: number; to: number; insert: string } {
  const fm = frontmatterLines(text);
  const body = fm ? text.split("\n", fm).slice(1, fm - 1) : [];
  const kept: string[] = [];
  let at = -1;
  for (let i = 0; i < body.length; i++) {
    if (TAG_KEY.test(body[i])) {
      if (at < 0) at = kept.length;
      if (!body[i].replace(TAG_KEY, "").trim()) while (i + 1 < body.length && LIST_ITEM.test(body[i + 1])) i++;
      continue;
    }
    kept.push(body[i]);
  }
  if (tags.length) kept.splice(at < 0 ? kept.length : at, 0, "tags:", ...tags.map((t) => `  - ${t}`));
  const end = fm ? frontmatterEnd(text) : 0;
  const insert = kept.some((l) => l.trim()) ? `---\n${kept.join("\n")}\n---\n` : "";
  return { from: 0, to: end, insert };
}
