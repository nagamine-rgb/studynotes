// ノートの上の「タグの帯」：# を打たずに、候補を押すだけでタグを付け外しする
// ・付けたタグはノート先頭の tags:（フロントマター）に書く（Obsidian と同じ。編集画面では隠す）
// ・本文に書いた #タグ も並べる（× はなし。本文を直す）
// ・候補は「同じフォルダでよく使う → 最近付けた → よく使う」の順
import { h } from "./dom";
import { dirName } from "./lib/links";
import { extractTags, frontmatterTagList, normalizeTag, setFrontmatterTags } from "./lib/tags";
import { vault } from "./vault";

export interface TagBarHost {
  /** 今のノートのパス */
  path(): string | null;
  /** 今の本文（保存前のものも含む） */
  text(): string;
  /** 本文を書き換える（元に戻すの対象になるように、エディタ経由で） */
  change(c: { from: number; to: number; insert: string }): void;
  /** タグで一覧を絞り込む */
  openTag(tag: string): void;
}

const RECENT_KEY = "recentTags";
const SHOWN = 12;

function loadRecent(): string[] {
  try {
    const v = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((x) => typeof x === "string") : [];
  } catch {
    return [];
  }
}

function pushRecent(tag: string): void {
  const list = [tag, ...loadRecent().filter((t) => t.toLowerCase() !== tag.toLowerCase())].slice(0, 30);
  try {
    localStorage.setItem(RECENT_KEY, JSON.stringify(list));
  } catch {
    /* 使えなくてもよい */
  }
}

/** 候補の順番（同じフォルダでよく使う → 最近付けた → よく使う）。have は付いているタグ */
export function suggestTags(path: string | null, have: string[], query: string): string[] {
  const has = new Set(have.map((t) => t.toLowerCase()));
  const q = query.trim().replace(/^#+/, "").toLowerCase();
  const all = vault.allTags();
  const names = new Map(all.map((t) => [t.name.toLowerCase(), t.name]));
  const folder = path ? dirName(path) : null;
  const local = new Map<string, number>();
  if (folder !== null) {
    for (const p of vault.notes.keys()) {
      if (p === path || dirName(p) !== folder) continue;
      for (const t of vault.tagsOf(p)) local.set(t.toLowerCase(), (local.get(t.toLowerCase()) ?? 0) + 1);
    }
  }
  const order: string[] = [];
  const add = (k: string) => {
    if (!order.includes(k)) order.push(k);
  };
  [...local.entries()].sort((a, b) => b[1] - a[1]).forEach(([k]) => add(k));
  loadRecent().forEach((t) => {
    const k = t.toLowerCase();
    if (!names.has(k)) names.set(k, t);
    add(k);
  });
  all.forEach((t) => add(t.name.toLowerCase()));
  return order
    .filter((k) => !has.has(k) && names.has(k))
    .filter((k) => !q || k.includes(q))
    .sort((a, b) => (q ? Number(!a.startsWith(q)) - Number(!b.startsWith(q)) : 0))
    .map((k) => names.get(k)!);
}

export class TagBar {
  el: HTMLElement;
  private chips = h("div", { class: "tagbar-chips" });
  private addBtn = h("button", { class: "tagbar-add", type: "button", title: "タグを付ける" }, "＋タグ");
  private picker = h("div", { class: "tagbar-picker", hidden: "" });
  private input = h("input", {
    class: "input tagbar-input",
    type: "text",
    placeholder: "タグ名（# はいりません）",
    spellcheck: "false",
    autocomplete: "off",
    enterkeyhint: "done",
  }) as HTMLInputElement;
  private list = h("div", { class: "tagbar-suggest" });
  private lastKey = "";

  constructor(private host: TagBarHost) {
    const done = h("button", { class: "btn small", type: "button", onclick: () => this.close() }, "完了");
    this.picker.append(h("div", { class: "tagbar-row" }, this.input, done), this.list);
    this.el = h("div", { class: "tagbar" }, h("div", { class: "tagbar-line" }, this.chips, this.addBtn), this.picker);
    this.addBtn.addEventListener("click", () => (this.picker.hidden ? this.openPicker() : this.close()));
    this.input.addEventListener("input", () => this.renderSuggest());
    this.input.addEventListener("keydown", (e) => {
      if (e.isComposing) return;
      if (e.key === "Enter") {
        e.preventDefault();
        if (this.input.value.trim()) this.addTyped();
        else this.close();
      } else if (e.key === "Escape") {
        e.preventDefault();
        this.close();
      } else if (e.key === "Backspace" && !this.input.value) {
        // 空欄で Backspace：最後に付けたタグを外す
        const fm = frontmatterTagList(this.host.text());
        if (fm.length) this.remove(fm[fm.length - 1]);
      }
    });
    // 帯の外を押したら閉じる
    document.addEventListener("mousedown", (e) => {
      if (!this.picker.hidden && !this.el.contains(e.target as Node)) this.close(false);
    });
  }

  /** 本文が変わったとき・ノートを開いたとき */
  render(force = false): void {
    const path = this.host.path();
    this.el.hidden = !path;
    if (!path) {
      this.close(false);
      return;
    }
    const text = this.host.text();
    const fm = frontmatterTagList(text);
    const fmSet = new Set(fm.map((t) => t.toLowerCase()));
    const inline = extractTags(text).filter((t) => !fmSet.has(t.toLowerCase()));
    const key = `${path}\n${fm.join("\n")}\n\n${inline.join("\n")}`;
    if (key !== this.lastKey || force) {
      this.lastKey = key;
      const chip = (tag: string, removable: boolean) => {
        const c = h(
          "span",
          { class: `tagbar-chip${removable ? "" : " inline"}`, title: removable ? `#${tag} で絞り込み` : `#${tag}（本文に書いたタグ）で絞り込み` },
          h("button", { class: "tagbar-name", type: "button", onclick: () => this.host.openTag(tag) }, `#${tag}`),
        );
        if (removable) c.append(h("button", { class: "tagbar-x", type: "button", title: "このタグを外す", "aria-label": `${tag} を外す`, onclick: () => this.remove(tag) }, "×"));
        return c;
      };
      this.chips.replaceChildren(...fm.map((t) => chip(t, true)), ...inline.map((t) => chip(t, false)));
      this.el.classList.toggle("empty", !fm.length && !inline.length);
    }
    if (!this.picker.hidden) this.renderSuggest();
  }

  private current(): string[] {
    return extractTags(this.host.text());
  }

  openPicker(): void {
    this.picker.hidden = false;
    this.addBtn.classList.add("on");
    this.input.value = "";
    this.renderSuggest();
    this.input.focus();
  }

  close(clear = true): void {
    this.picker.hidden = true;
    this.addBtn.classList.remove("on");
    if (clear) this.input.value = "";
  }

  private renderSuggest(): void {
    const q = this.input.value;
    const items = suggestTags(this.host.path(), this.current(), q).slice(0, SHOWN);
    const typed = normalizeTag(q);
    const els: HTMLElement[] = items.map((t) =>
      h("button", { class: "tagbar-cand", type: "button", onclick: () => this.add(t) }, `#${t}`),
    );
    if (typed && !items.some((t) => t.toLowerCase() === typed.toLowerCase()) && !this.current().some((t) => t.toLowerCase() === typed.toLowerCase())) {
      els.push(h("button", { class: "tagbar-cand new", type: "button", onclick: () => this.addTyped() }, `＋ 新しいタグ「${typed}」`));
    }
    if (!els.length) {
      els.push(
        h("span", { class: "muted tagbar-hint" }, q.trim() ? (typed ? "もう付いています" : "このままではタグにできません（数字だけなど）") : "タグ名を打って Enter。一度付けたタグは、ここに候補として出ます"),
      );
    }
    this.list.replaceChildren(...els);
  }

  private addTyped(): void {
    const t = normalizeTag(this.input.value);
    if (!t) return;
    this.add(t);
  }

  add(tag: string): void {
    const text = this.host.text();
    const fm = frontmatterTagList(text);
    if (!this.current().some((t) => t.toLowerCase() === tag.toLowerCase())) {
      this.host.change(setFrontmatterTags(text, [...fm, tag]));
      pushRecent(tag);
    }
    this.input.value = "";
    this.render();
    if (!this.picker.hidden) {
      this.renderSuggest();
      this.input.focus();
    }
  }

  remove(tag: string): void {
    const text = this.host.text();
    const fm = frontmatterTagList(text);
    this.host.change(setFrontmatterTags(text, fm.filter((t) => t.toLowerCase() !== tag.toLowerCase())));
    this.render();
  }
}
