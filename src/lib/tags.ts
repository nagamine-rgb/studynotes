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
