// 編集画面のライブプレビュー：カーソルのある行だけ記号を見せ、ほかの行は整形して表示する
import { EditorSelection, EditorState, type Range, StateEffect, StateField, type Extension, Transaction, type TransactionSpec } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, WidgetType } from "@codemirror/view";
import { parseLink } from "./lib/links";
import { hiddenFrontEnd, TAG_RE } from "./lib/tags";
import { createImageView } from "./imageview";
import { findTables } from "./lib/table";
import { TableWidget, tableRoom } from "./tablewidget";

export interface LivePreviewOptions {
  linkExists(target: string): boolean;
  /** タグを押したとき（そのタグで絞り込む） */
  openTag(tag: string): void;
  imageSrc(nameOrPath: string): string | null;
  backlinks(): { path: string; label: string; dir: string }[];
  openLink(target: string, heading: string | null, other: boolean): void;
  openBacklink(path: string, other: boolean): void;
  openUrl(url: string): void;
  /** 画像を Windows に関連付けられたアプリで開く */
  openImage(nameOrPath: string): void;
  /** 画像ファイルを attachments に保存して名前を返す（表のセルへの貼り付け用） */
  saveImages(files: File[]): Promise<string[]>;
}

/** フォーカスの有無（フォーカスがないときはどの行も整形表示） */
export const setFocused = StateEffect.define<boolean>();
/** ノートの増減などでリンクの色・バックリンクを描き直す */
export const refreshPreview = StateEffect.define<null>();

/** 本文中の ![[画像]] を探す（ウィジェットの位置から、その行の中で名前が一致するもの） */
function findEmbed(view: EditorView, at: number, name: string): { from: number; to: number } | null {
  const line = view.state.doc.lineAt(Math.min(at, view.state.doc.length));
  for (const m of line.text.matchAll(/!\[\[([^\[\]\n]+)\]\]/g)) {
    if (parseLink(m[1]).target === name) {
      const from = line.from + (m.index ?? 0);
      return { from, to: from + m[0].length };
    }
  }
  return null;
}

class ImageWidget extends WidgetType {
  constructor(
    readonly name: string,
    readonly src: string | null,
    readonly width: string | null,
    readonly opts: LivePreviewOptions,
    readonly editable: boolean, // ![[…]] 形式なら大きさを変えられる
  ) {
    super();
  }
  eq(o: ImageWidget) {
    return o.name === this.name && o.src === this.src && o.width === this.width && o.editable === this.editable;
  }
  toDOM(view: EditorView) {
    const wrap = document.createElement("span");
    wrap.className = "cm-image";
    if (!this.src) {
      wrap.className = "cm-image missing";
      wrap.textContent = `画像が見つかりません: ${this.name}`;
      return wrap;
    }
    // 本文の幅（左右の余白を除く）
    const fullWidth = () => Math.max(120, Math.floor(view.contentDOM.getBoundingClientRect().width - 56));
    const setWidth = (w: number | null) => {
      const r = findEmbed(view, view.posAtDOM(wrap), this.name);
      if (!r) return;
      const insert = `![[${this.name}${w ? `|${w}` : ""}]]`;
      view.dispatch({ changes: { from: r.from, to: r.to, insert } });
    };
    wrap.append(
      createImageView({
        name: this.name,
        src: this.src,
        width: this.width,
        onWidth: this.editable ? setWidth : undefined,
        maxWidth: fullWidth,
        sizes: () => {
          const full = fullWidth();
          return [
            ["小", Math.round(full / 3 / 10) * 10],
            ["中", Math.round((full * 2) / 3 / 10) * 10],
            ["大", null],
          ];
        },
        defaultCss: "100%",
        openImage: (n) => this.opts.openImage(n),
      }),
    );
    return wrap;
  }
  ignoreEvent() {
    return true;
  }
}

class BulletWidget extends WidgetType {
  eq() {
    return true;
  }
  toDOM() {
    const s = document.createElement("span");
    s.className = "cm-bullet";
    s.textContent = "•";
    return s;
  }
}

class CheckboxWidget extends WidgetType {
  constructor(
    readonly checked: boolean,
    readonly pos: number, // "[ ]" の中の文字の位置
  ) {
    super();
  }
  eq(o: CheckboxWidget) {
    return o.checked === this.checked && o.pos === this.pos;
  }
  toDOM(view: EditorView) {
    const box = document.createElement("input");
    box.type = "checkbox";
    box.className = "cm-task";
    box.checked = this.checked;
    box.addEventListener("mousedown", (e) => {
      e.preventDefault();
      view.dispatch({ changes: { from: this.pos, to: this.pos + 1, insert: this.checked ? " " : "x" } });
    });
    return box;
  }
  ignoreEvent() {
    return true;
  }
}

class HrWidget extends WidgetType {
  eq() {
    return true;
  }
  toDOM() {
    const s = document.createElement("span");
    s.className = "cm-hr";
    return s;
  }
}

/** バックリンクの一覧を開いているか（全ノート共通） */
let backlinksOpen = false;

class BacklinksWidget extends WidgetType {
  constructor(
    readonly items: { path: string; label: string; dir: string }[],
    readonly open: (path: string, other: boolean) => void,
  ) {
    super();
  }
  eq(o: BacklinksWidget) {
    return JSON.stringify(o.items) === JSON.stringify(this.items);
  }
  toDOM() {
    // 1行だけの控えめな表示。押すと一覧を開く（開いたかどうかはノートを替えても覚えておく）
    const box = document.createElement("div");
    box.className = "cm-backlinks";
    const toggle = document.createElement("button");
    toggle.type = "button";
    toggle.className = "backlinks-toggle";
    const list = document.createElement("div");
    list.className = "backlinks-list";
    const paint = () => {
      toggle.textContent = `↩ バックリンク ${this.items.length}件 ${backlinksOpen ? "▾" : "▸"}`;
      toggle.setAttribute("aria-expanded", String(backlinksOpen));
      toggle.title = "このノートへリンクしているノート";
      list.hidden = !backlinksOpen;
    };
    toggle.addEventListener("mousedown", (e) => e.preventDefault());
    toggle.addEventListener("click", () => {
      backlinksOpen = !backlinksOpen;
      paint();
    });
    for (const it of this.items) {
      const a = document.createElement("a");
      a.href = "#";
      a.className = "bl";
      a.title = it.path;
      a.textContent = it.label;
      if (it.dir) {
        const d = document.createElement("span");
        d.className = "muted";
        d.textContent = `  ${it.dir}`;
        a.append(d);
      }
      a.addEventListener("mousedown", (e) => {
        e.preventDefault();
        this.open(it.path, e.ctrlKey || e.metaKey);
      });
      list.append(a);
    }
    paint();
    box.append(toggle, list);
    return box;
  }
  // ボタンとリンク以外（行の空いているところ）を押したときは、ふつうにエディタへ（文末にカーソル）
  ignoreEvent(e: Event) {
    return !!(e.target as HTMLElement | null)?.closest?.("button, a");
  }
}

const hide = Decoration.replace({});
const IMAGE_EXT = /\.(png|jpe?g|gif|webp|svg|bmp)$/i;

interface Span {
  from: number;
  to: number;
}

function overlaps(spans: Span[], from: number, to: number): boolean {
  return spans.some((s) => from < s.to && s.from < to);
}

/** 隠しているフロントマターの後ろ（本文の始まり）。隠していなければ 0 */
function frontEndOf(state: EditorState): number {
  const doc = state.doc;
  if (doc.lines < 2 || doc.line(1).text.trim() !== "---") return 0;
  const end = hiddenFrontEnd(doc.sliceString(0, Math.min(doc.length, 20000)));
  // 閉じの --- の後ろに改行がない（本文の行がない）ときは隠さない
  return end > 0 && doc.sliceString(end - 1, end) === "\n" ? end : 0;
}

/** 隠したフロントマターの中にカーソルが入ったり、一部だけ消されたりしないようにする */
const guardHiddenFront = EditorState.transactionFilter.of((tr: Transaction): TransactionSpec | readonly TransactionSpec[] => {
  if (tr.docChanged && tr.annotation(Transaction.userEvent) !== undefined) {
    const oldEnd = frontEndOf(tr.startState);
    if (oldEnd > 0) {
      let partial = false;
      tr.changes.iterChangedRanges((fromA, toA) => {
        if (fromA < oldEnd && !(fromA === 0 && toA >= oldEnd)) partial = true;
      });
      if (partial) return [];
    }
  }
  if (!tr.docChanged && !tr.selection) return tr;
  const end = frontEndOf(tr.state);
  if (!end) return tr;
  const sel = tr.newSelection.main;
  if (!sel.empty || sel.head >= end) return tr;
  return [tr, { selection: EditorSelection.cursor(end), sequential: true }];
});

export function buildDecorations(state: EditorState, focused: boolean, opts: LivePreviewOptions): DecorationSet {
  const out: Range<Decoration>[] = [];
  const doc = state.doc;
  // カーソル・選択範囲がかかっている行は記号をそのまま見せる
  const active = new Set<number>();
  if (focused) {
    for (const r of state.selection.ranges) {
      const a = doc.lineAt(r.from).number;
      const b = doc.lineAt(r.to).number;
      for (let n = a; n <= b; n++) active.add(n);
    }
  }
  let inFence = false;
  let inFront = doc.lines > 1 && doc.line(1).text.trim() === "---";
  // タグだけのフロントマターは隠す（ノートの上のタグの帯で扱う）
  let start = 1;
  const hiddenEnd = frontEndOf(state);
  if (hiddenEnd > 0) {
    const last = doc.lineAt(hiddenEnd - 1);
    out.push(Decoration.replace({ block: true }).range(0, last.to));
    start = last.number + 1;
    inFront = false;
  }
  // 表はいつもマス目で表示する（中身はセルを直接クリックして編集）
  const lines: string[] = [];
  for (let n = 1; n <= doc.lines; n++) lines.push(doc.line(n).text);
  const tables = new Map(findTables(lines).map((t) => [t.startLine, t]));
  for (let n = start; n <= doc.lines; n++) {
    const line = doc.line(n);
    const text = line.text;
    const isActive = active.has(n);
    const lineDeco = (cls: string) => out.push(Decoration.line({ class: cls }).range(line.from));

    if (inFront) {
      lineDeco("cm-frontmatter");
      if (n > 1 && text.trim() === "---") inFront = false;
      continue;
    }
    const table = !inFence ? tables.get(n) : undefined;
    if (table) {
      const last = doc.line(table.endLine);
      const source = doc.sliceString(line.from, last.to);
      out.push(Decoration.replace({ widget: new TableWidget(source, table.model, opts), block: true }).range(line.from, last.to));
      n = table.endLine;
      continue;
    }
    if (/^\s*(```|~~~)/.test(text)) {
      inFence = !inFence;
      lineDeco("cm-codeblock cm-fence");
      continue;
    }
    if (inFence) {
      lineDeco("cm-codeblock");
      continue;
    }

    let bodyStart = 0; // 行頭の記号を除いた本文の開始位置（行内の相対位置）
    const h = /^(#{1,6})\s+/.exec(text);
    const quote = /^>\s?/.exec(text);
    const task = /^(\s*)[-*+] \[( |x|X)\] /.exec(text);
    const bullet = !task ? /^(\s*)([-*+]) /.exec(text) : null;
    if (h) {
      lineDeco(`cm-h${h[1].length}`);
      if (!isActive) out.push(hide.range(line.from, line.from + h[0].length));
      bodyStart = h[0].length;
    } else if (quote) {
      lineDeco("cm-quote");
      if (!isActive) out.push(hide.range(line.from, line.from + quote[0].length));
      bodyStart = quote[0].length;
    } else if (/^\s*(-{3,}|\*{3,}|_{3,})\s*$/.test(text)) {
      if (!isActive) out.push(Decoration.replace({ widget: new HrWidget() }).range(line.from, line.to));
      continue;
    } else if (task) {
      const checked = task[2] !== " ";
      lineDeco(`cm-li${checked ? " cm-done" : ""}`);
      if (!isActive) {
        const s = line.from + task[1].length;
        out.push(Decoration.replace({ widget: new CheckboxWidget(checked, s + 3) }).range(s, line.from + task[0].length));
      }
      bodyStart = task[0].length;
    } else if (bullet) {
      lineDeco("cm-li");
      if (!isActive) {
        const s = line.from + bullet[1].length;
        out.push(Decoration.replace({ widget: new BulletWidget() }).range(s, s + 1));
      }
      bodyStart = bullet[0].length;
    }

    // 行内の書式
    const body = text.slice(bodyStart);
    const base = line.from + bodyStart;
    const code: Span[] = [];
    for (const m of body.matchAll(/`([^`\n]+)`/g)) {
      const s = base + (m.index ?? 0);
      const e = s + m[0].length;
      code.push({ from: s, to: e });
      out.push(Decoration.mark({ class: "cm-inline-code" }).range(s, e));
      if (!isActive) out.push(hide.range(s, s + 1), hide.range(e - 1, e));
    }
    const taken: Span[] = [...code];
    const each = (re: RegExp, fn: (s: number, e: number, m: RegExpMatchArray) => void) => {
      for (const m of body.matchAll(re)) {
        const s = base + (m.index ?? 0);
        const e = s + m[0].length;
        if (overlaps(code, s, e)) continue;
        fn(s, e, m);
      }
    };
    // タグ #英語 #歴史/鎌倉
    each(TAG_RE, (s, e, m) => {
      out.push(Decoration.mark({ class: "cm-tag", attributes: { "data-tag": m[2].replace(/\/+$/, ""), title: `#${m[2]} で絞り込む` } }).range(s + m[1].length, e));
    });
    // 画像 ![[名前|幅]] と ![説明](パス)
    each(/!\[\[([^\[\]\n]+)\]\]/g, (s, e, m) => {
      taken.push({ from: s, to: e });
      const p = parseLink(m[1]);
      if (!IMAGE_EXT.test(p.target)) {
        out.push(Decoration.mark({ class: "cm-embed" }).range(s, e));
        return;
      }
      const width = p.alias && /^\d+$/.test(p.alias) ? p.alias : null;
      const widget = new ImageWidget(p.target, opts.imageSrc(p.target), width, opts, true);
      if (isActive) {
        out.push(Decoration.mark({ class: "cm-embed" }).range(s, e));
        out.push(Decoration.widget({ widget, block: true, side: 1 }).range(line.to));
      } else out.push(Decoration.replace({ widget }).range(s, e));
    });
    each(/!\[([^\]\n]*)\]\(([^)\s]+)\)/g, (s, e, m) => {
      taken.push({ from: s, to: e });
      const url = m[2];
      const src = /^https?:\/\//i.test(url) ? url : opts.imageSrc(decodeURIComponent(url));
      const widget = new ImageWidget(/^https?:/i.test(url) ? url : decodeURIComponent(url), src, null, opts, false);
      if (isActive) out.push(Decoration.widget({ widget, block: true, side: 1 }).range(line.to));
      else out.push(Decoration.replace({ widget }).range(s, e));
    });
    // リンク [[ノート名#見出し|表示名]]
    each(/\[\[([^\[\]\n]+)\]\]/g, (s, e, m) => {
      if (overlaps(taken, s, e)) return;
      taken.push({ from: s, to: e });
      const p = parseLink(m[1]);
      const ok = opts.linkExists(p.target);
      const cls = `cm-wl${ok ? "" : " cm-missing"}${isActive ? "" : " cm-rendered"}`;
      const attrs = { "data-target": p.target, "data-heading": p.heading ?? "", title: ok ? "クリックで開く／Ctrl+クリックで反対側に開く" : "まだないノートです。クリックで作成" };
      if (isActive) {
        out.push(Decoration.mark({ class: cls, attributes: attrs }).range(s, e));
        return;
      }
      // 表示名があれば「ノート名|」も隠す
      const innerStart = s + 2;
      const shownFrom = p.alias ? innerStart + m[1].lastIndexOf("|") + 1 : innerStart;
      out.push(hide.range(s, shownFrom));
      out.push(Decoration.mark({ class: cls, attributes: attrs }).range(shownFrom, e - 2));
      out.push(hide.range(e - 2, e));
    });
    // 外部リンク [文字](URL)
    each(/\[([^\]\n]+)\]\(([^)\s]+)\)/g, (s, e, m) => {
      if (overlaps(taken, s, e)) return;
      taken.push({ from: s, to: e });
      const attrs = { "data-href": m[2], title: `${m[2]}（Ctrl+クリックで開く）` };
      if (isActive) {
        out.push(Decoration.mark({ class: "cm-link", attributes: attrs }).range(s, e));
        return;
      }
      out.push(hide.range(s, s + 1));
      out.push(Decoration.mark({ class: "cm-link cm-rendered", attributes: attrs }).range(s + 1, s + 1 + m[1].length));
      out.push(hide.range(s + 1 + m[1].length, e));
    });
    // 強調系：記号を隠して見た目だけ付ける
    const pair = (re: RegExp, open: number, cls: string) =>
      each(re, (s, e) => {
        if (overlaps(taken, s, s + open) || overlaps(taken, e - open, e)) return;
        out.push(Decoration.mark({ class: cls }).range(s, e));
        if (!isActive) out.push(hide.range(s, s + open), hide.range(e - open, e));
      });
    pair(/==([^=\n]+)==/g, 2, "cm-hl");
    pair(/\{\{([^{}\n]+)\}\}/g, 2, "cm-cloze");
    pair(/\*\*([^*\n]+)\*\*/g, 2, "cm-strong");
    pair(/~~([^~\n]+)~~/g, 2, "cm-strike");
    pair(/(?<![*\w])\*(?!\s)([^*\n]+?)\*(?![*\w])/g, 1, "cm-em");
    pair(/(?<![_\w])_(?!\s)([^_\n]+?)_(?![_\w])/g, 1, "cm-em");
  }
  // 末尾にバックリンク（0件なら何も出さない）
  const bl = opts.backlinks();
  if (bl.length) out.push(Decoration.widget({ widget: new BacklinksWidget(bl, opts.openBacklink), block: true, side: 1 }).range(doc.length));
  return Decoration.set(out, true);
}

export function livePreview(opts: LivePreviewOptions): Extension {
  const field = StateField.define<{ focused: boolean; deco: DecorationSet }>({
    create: (state) => ({ focused: false, deco: buildDecorations(state, false, opts) }),
    update(value, tr) {
      let focused = value.focused;
      let dirty = tr.docChanged || tr.selection !== undefined;
      for (const e of tr.effects) {
        if (e.is(setFocused)) {
          dirty = dirty || e.value !== focused;
          focused = e.value;
        }
        if (e.is(refreshPreview)) dirty = true;
      }
      if (!dirty) return value;
      return { focused, deco: buildDecorations(tr.state, focused, opts) };
    },
    provide: (f) => EditorView.decorations.from(f, (v) => v.deco),
  });
  return [
    field,
    guardHiddenFront,
    tableRoom,
    EditorView.domEventHandlers({
      focus: (_e, view) => {
        queueMicrotask(() => view.dispatch({ effects: setFocused.of(true) }));
        return false;
      },
      blur: (_e, view) => {
        queueMicrotask(() => view.dispatch({ effects: setFocused.of(false) }));
        return false;
      },
      mousedown: (e, view) => {
        if (e.button !== 0) return false;
        const el = e.target as HTMLElement;
        const mod = e.ctrlKey || e.metaKey;
        // タグ：カーソルのない行ではクリックで絞り込み（カーソルのある行では Ctrl+クリック）
        const tag = el.closest<HTMLElement>(".cm-tag");
        if (tag) {
          const line = view.state.doc.lineAt(view.posAtDOM(tag)).number;
          const cur = view.state.doc.lineAt(view.state.selection.main.head).number;
          if (mod || !view.hasFocus || line !== cur) {
            e.preventDefault();
            opts.openTag(tag.dataset.tag ?? "");
            return true;
          }
        }
        const wl = el.closest<HTMLElement>(".cm-wl");
        // 整形表示中のリンクはクリックで開く。記号が見えている（編集中の）行では Ctrl+クリックで反対側に開く
        if (wl && (mod || wl.classList.contains("cm-rendered"))) {
          e.preventDefault();
          opts.openLink(wl.dataset.target ?? "", wl.dataset.heading || null, mod);
          return true;
        }
        const ln = el.closest<HTMLElement>(".cm-link");
        if (ln && (mod || ln.classList.contains("cm-rendered"))) {
          e.preventDefault();
          const href = ln.dataset.href ?? "";
          if (/^https?:\/\//i.test(href)) opts.openUrl(href);
          return true;
        }
        return false;
      },
    }),
  ];
}
