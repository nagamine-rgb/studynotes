// StudyNotes 本体：画面の組み立てと全体の配線
import "./styles.css";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { errorText } from "./api";
import { AiPanel } from "./aipanel";
import { api } from "./api";
import { openFolderBrowser, openQuickSwitcher, openSettings, pickVaultFolder } from "./dialogs";
import { h, icon, iconButton, toast } from "./dom";
import { activeConflicts, openConflictDialog } from "./conflictui";
import { Explorer } from "./explorer";
import { FormatBar } from "./formatbar";
import { dirName, noteName } from "./lib/links";
import { Pane } from "./pane";
import {
  applyTheme,
  loadSettings,
  loadWorkspace,
  saveSettings,
  saveWorkspace,
  settings,
  workspace,
  type PaneId,
} from "./settings";
import { vault } from "./vault";
import { ask } from "@tauri-apps/plugin-dialog";
import { cloudServiceOf } from "./lib/cloudpath";
import { APP_NAME, diaryDateOf, diaryPath, diaryTemplate, REDNOTE, T, ymd } from "./flavor";
import { DiaryCalendar } from "./calendar";
import { showKeyEntry, showSetup } from "./lock";
import { syncCtl } from "./syncui";
import { afterImport } from "./importui";

const WELCOME_NOTE = `# はじめに

StudyNotes へようこそ。ノートはこのフォルダの中に、普通の .md ファイルとして保存されます。

## 基本
- 左のエクスプローラーでノートを選ぶと開きます。**Ctrl+クリック**で反対側のペインに開きます
- **Ctrl+P** でノート名を検索、**Ctrl+Shift+F** で全文検索
- 入力は自動で保存されます。書式は下のツールバーからも付けられます

## リンク
編集中に [[ と打つとノート名の候補が出ます。例：[[暗記モードの使い方]]（まだないノートは、クリックすると作られます）

## 暗記
==キーワード== のように == で囲むと、暗記モード（**Ctrl+M**）で隠れます。
編集中に文字を選んで **Ctrl+H** を押すと、== を付けたり外したりできます。
{{穴埋め}} も隠れます。暗記モードでは Space で次を表示します。

## 画像
編集中にスクリーンショットを **Ctrl+V** で貼ると、attachments フォルダに保存されます。

## タグ
ノートの上の［＋タグ］を押すと、一度使ったタグが候補に出るので、押すだけで付けられます（新しいタグは名前を打って Enter。# はいりません）。本文に #英語 #歴史/鎌倉 のように書いてもタグになります。左の一覧の下の「タグ」を押すと、そのタグのノートだけに絞り込めます（絞り込み欄に #英語 と打っても同じ）。

## 取り込み
Obsidian のノートは、左の一覧の［↓］（取り込み）でフォルダごと取り込めます。このフォルダにコピーするだけでも読み込まれます。

## AI
上のメニューの「AI」ボタン（**Ctrl+Shift+A**）で、いま開いているノートの誤字チェックや、ノートについての質問ができます。⚙ 設定でAIサービスとAPIキーを選んでください。
`;

const REDNOTE_WELCOME = `# はじめに

RedNote へようこそ。秘密の日記と創作のためのノートです。

## 鍵
- このフォルダのノートと画像は、**ファイル名も含めてすべて暗号化**して保存されます。同期フォルダの中を見ても、名前も中身も分かりません
- 鍵はこの端末に保存されているので、パスコードはいりません

## 取り込み
- このフォルダの中の「取り込み」フォルダに、Obsidian のフォルダや .md・画像を入れておくと、自動で暗号化して取り込みます（取り込めた元のファイルは消えます）
- 左の一覧の［↓］（取り込み）から、フォルダやファイルを選んで取り込むこともできます

## タグ
- ノートの上の［＋タグ］から、候補を押すだけでタグを付けられます（本文に #英語 と書いても同じ）。左の一覧の「タグ」から、そのタグのノートだけに絞り込めます

## 同期
- ⚙ 設定 → 同期 で Cloudflare R2 につなぐと、PC とスマホでノートを同期できます（送る中身も暗号化したまま）
- スマホなどほかの端末では、空のフォルダを選んで［接続コードでつなぐ］に、1台目で表示した**接続コード**を貼ります

## 日記
- 上の［今日の日記］で、今日の日記を開きます（なければ作ります）
- 左上のカレンダーで、日記を書いた日に下線が付きます。日付を押すとその日の日記を開きます

## 書き方
- [[ と打つとノート名の候補が出て、ノート同士をリンクできます。例：[[キャラ設定]]
- ==ネタバレ== のように == で囲むと、［隠す］（**Ctrl+M**）で隠れます
- 行の頭で / を打つと表を入れられます。画像は **Ctrl+V** で貼れます
`;

class App {
  root = h("div", { id: "app" });
  panes: Record<PaneId, Pane>;
  explorer: Explorer;
  ai: AiPanel;
  format: FormatBar;
  private aiBtn: HTMLButtonElement;
  private statusMsg = h("span", { class: "status-msg" }, "準備完了");
  private statusCount = h("span", { class: "status-count" });
  private vaultLabel = h("span", { class: "vault-label" });
  private splitBtn: HTMLButtonElement;
  private panesEl: HTMLElement;
  private divider: HTMLElement;
  private explorerWrap: HTMLElement;
  private unlisten: (() => void) | null = null;
  private backdrop: HTMLElement;

  /** mobile = スマホ版（1パネル・AIなし・エクスプローラーは引き出し） */
  constructor(readonly mobile = false) {
    const host = {
      openLink: (from: Pane, target: string, heading: string | null, other: boolean) => void this.openLink(from, target, heading, other),
      openPath: (from: Pane, path: string, other: boolean) => {
        workspace.active = from.id;
        void this.openPath(path, other);
      },
      activate: (id: PaneId) => this.activate(id),
      changed: () => this.paneChanged(),
      textChanged: (p: Pane, c: { from: number; to: number; insertedLength: number }[]) => {
        // 同じノートをもう一方のペインでも開いていれば、そちらにも反映する
        const other = this.other(p.id);
        if (other.path && other.path === p.path) other.syncFrom(p);
        this.ai.textChanged(p, c);
      },
      issueAction: (p: Pane, id: number, a: "accept" | "ignore") => this.ai.issueAction(p, id, a),
      setStatus: (m: string) => (this.statusMsg.textContent = m),
      openTag: (tag: string) => {
        // エクスプローラーを出して、そのタグで絞り込む
        this.showExplorer();
        this.explorer.showTag(tag);
      },
    };
    this.panes = { L: new Pane("L", host), R: new Pane("R", host) };
    this.explorer = new Explorer({
      mobile: this.mobile,
      openConflicts: () => this.openConflicts(),
      openPath: (p, other, line) => void this.openPath(p, other, line),
      activePaths: () => (Object.values(this.panes) as Pane[]).filter((p) => this.visible(p.id)).map((p) => p.path).filter((p): p is string => !!p),
      renamed: (map) => {
        this.ai.renamed(map);
        for (const p of Object.values(this.panes)) p.renamed(map);
        this.refreshPreviews();
        this.paneChanged();
      },
      removed: (path) => {
        for (const p of Object.values(this.panes)) p.removed(path);
        this.refreshPreviews();
        this.paneChanged();
      },
    });
    this.ai = new AiPanel({
      setOpen: (open) => {
        this.root.classList.toggle("ai-open", open);
        this.aiBtn.setAttribute("aria-pressed", String(open));
        if (open && settings.ai.collapseExplorer && workspace.explorerVisible) {
          this.root.classList.add("explorer-auto-hidden");
        }
        if (!open) this.root.classList.remove("explorer-auto-hidden");
      },
      openSettings: () => this.openSettings(),
      activePane: () => this.active,
      panesShowing: (path) => (Object.values(this.panes) as Pane[]).filter((p) => p.path === path),
      openLink: (from, target, other) => void this.openLink(from, target, null, other),
      isSplit: () => workspace.split,
    });
    this.format = new FormatBar({ activePane: () => this.active });
    this.aiBtn = h("button", { class: "btn ai-toggle", type: "button", title: "AI：チェックとチャット（Ctrl+Shift+A）", onclick: () => this.ai.toggle() }, icon("sparkle", 15), "AI");

    this.splitBtn = h("button", { class: "btn", type: "button", title: "1画面 ⇔ 2画面（Ctrl+\\）", onclick: () => this.toggleSplit() }, icon("split", 15), "2画面");
    const toolbar = h(
      "header",
      { class: "toolbar" },
      iconButton("sidebar", "エクスプローラーの表示切替（Ctrl+Shift+E）", () => this.toggleExplorer()),
      h("div", { class: "brand" }, REDNOTE ? h("span", { class: "ribbon", "aria-hidden": "true" }) : null, h("strong", {}, APP_NAME), this.vaultLabel),
      h("div", { class: "spacer" }),
      REDNOTE ? h("button", { class: "btn", type: "button", title: "今日の日記を開く（なければ作る）", onclick: () => void this.openDiary(new Date(), false) }, icon("calendar", 15), "今日の日記") : null,
      h("button", { class: "btn", type: "button", title: "新規ノート（Ctrl+N）", onclick: () => void this.newNote() }, icon("plus", 15), "新規"),
      h("button", { class: "btn", type: "button", title: "ノート名で検索（Ctrl+P）", onclick: () => this.quickOpen() }, icon("search", 15), "検索", h("kbd", {}, "Ctrl+P")),
      this.splitBtn,
      this.aiBtn,
      iconButton("settings", "設定（Ctrl+,）", () => this.openSettings()),
    );
    if (REDNOTE) {
      const cal = new DiaryCalendar({ open: (d, other) => void this.openDiary(d, other) }, this.mobile);
      this.explorer.el.prepend(cal.el);
    }
    const explorerResizer = h("div", { class: "resizer", role: "separator", "aria-orientation": "vertical", title: "ドラッグで幅を変更" });
    this.explorerWrap = h("div", { class: "explorer-wrap" }, this.explorer.el, explorerResizer);
    this.divider = h("div", { class: "pane-divider", role: "separator", "aria-orientation": "vertical", title: "ドラッグで幅を変更／ダブルクリックで半分ずつ" });
    this.panesEl = h("main", { class: "panes" }, this.panes.L.el, this.divider, this.panes.R.el);
    const status = h(
      "footer",
      { class: "statusbar" },
      this.statusMsg,
      this.statusCount,
      syncCtl.el,
      h("span", { class: "spacer" }),
      h("span", { class: "hints" }, `Ctrl+クリック：反対側に開く ・ ${T.maskHint} ・ Ctrl+H：キーワード ・ Ctrl+Shift+A：AI`),
    );
    const center = h("div", { class: "center" }, this.panesEl, this.format.el);
    this.backdrop = h("div", { class: "drawer-backdrop", onclick: () => this.closeDrawer() });
    this.root.append(toolbar, h("div", { class: "workspace" }, this.explorerWrap, this.backdrop, center, this.ai.el), status);
    if (mobile) this.root.classList.add("mobile");

    this.dragResize(explorerResizer, (x) => {
      workspace.explorerWidth = Math.min(480, Math.max(180, x));
      this.applyLayout();
    });
    // AIパネルは左端をドラッグして幅を変える（ダブルクリックで元の幅）
    const aiResizer = h("div", { class: "resizer ai-resizer", role: "separator", "aria-orientation": "vertical", title: "ドラッグで幅を変更／ダブルクリックで元の幅" });
    this.ai.el.prepend(aiResizer);
    this.dragResize(aiResizer, (x) => {
      workspace.aiWidth = Math.round(Math.min(Math.max(280, window.innerWidth - x), Math.max(320, window.innerWidth * 0.6)));
      this.applyLayout();
    });
    aiResizer.addEventListener("dblclick", () => {
      workspace.aiWidth = 360;
      this.applyLayout();
      saveWorkspace();
    });
    this.dragResize(this.divider, (x) => {
      const r = this.panesEl.getBoundingClientRect();
      workspace.ratio = Math.min(0.8, Math.max(0.2, (x - r.left) / r.width));
      this.applyLayout();
    });
    this.divider.addEventListener("dblclick", () => {
      workspace.ratio = 0.5;
      this.applyLayout();
      saveWorkspace();
    });
    vault.onChange(() => {
      this.statusCount.textContent = `${vault.notes.size}ノート`;
    });
  }

  private dragResize(handle: HTMLElement, onMove: (x: number) => void): void {
    handle.addEventListener("pointerdown", (e) => {
      e.preventDefault();
      handle.setPointerCapture(e.pointerId);
      document.body.classList.add("resizing");
      const move = (ev: PointerEvent) => onMove(ev.clientX);
      const up = () => {
        handle.removeEventListener("pointermove", move);
        handle.removeEventListener("pointerup", up);
        document.body.classList.remove("resizing");
        saveWorkspace();
      };
      handle.addEventListener("pointermove", move);
      handle.addEventListener("pointerup", up);
    });
  }

  visible(id: PaneId): boolean {
    return workspace.split || workspace.active === id;
  }

  get active(): Pane {
    return this.panes[workspace.active];
  }

  other(id: PaneId): Pane {
    return this.panes[id === "L" ? "R" : "L"];
  }

  applyLayout(): void {
    this.root.classList.toggle("split", workspace.split);
    this.root.classList.toggle("explorer-hidden", !workspace.explorerVisible);
    this.root.style.setProperty("--explorer-w", `${workspace.explorerWidth}px`);
    this.root.style.setProperty("--ai-w", `${workspace.aiWidth}px`);
    this.root.style.setProperty("--ratio", String(workspace.ratio));
    for (const p of Object.values(this.panes)) {
      p.el.classList.toggle("active", p.id === workspace.active && workspace.split);
      p.el.hidden = !this.visible(p.id);
    }
    this.splitBtn.setAttribute("aria-pressed", String(workspace.split));
  }

  activate(id: PaneId): void {
    if (workspace.active === id) return;
    workspace.active = id;
    this.applyLayout();
    this.paneChanged();
  }

  paneChanged(): void {
    for (const p of Object.values(this.panes)) {
      workspace.panes[p.id] = { path: p.path, masked: p.masked };
      this.ai.syncEditor(p);
    }
    this.ai.refresh();
    this.root.classList.toggle("active-masked", this.active.masked);
    saveWorkspace();
    this.explorer.render();
    const path = this.active.path;
    document.title = path ? `${noteName(path)} - ${APP_NAME}` : APP_NAME;
  }

  refreshPreviews(): void {
    for (const p of Object.values(this.panes)) p.update();
  }

  /** スマホ版：Android の戻るボタンで前のノートに戻れるよう、履歴に積む */
  private pushHistory(): void {
    if (this.mobile) history.pushState({ studynotes: true }, "");
  }

  openConflicts(): void {
    this.closeDrawer();
    openConflictDialog({
      openPath: (p) => void this.openPath(p, false),
      afterChange: (changed, removed, renamed) => {
        if (renamed) for (const p of Object.values(this.panes)) p.renamed(renamed);
        for (const p of Object.values(this.panes)) {
          for (const r of removed) p.removed(r);
          if (p.path && changed.includes(p.path)) void p.externalChange();
        }
        this.refreshPreviews();
        this.paneChanged();
        this.knownConflicts = new Set(activeConflicts().map((c) => c.path));
      },
    });
  }

  /** 新しい競合コピーが現れたら知らせる */
  private knownConflicts = new Set<string>();
  private checkConflicts(): void {
    const now = activeConflicts().map((c) => c.path);
    const fresh = now.filter((p) => !this.knownConflicts.has(p));
    this.knownConflicts = new Set(now);
    if (fresh.length) toast(`同期アプリの競合コピーが ${fresh.length}件 見つかりました。エクスプローラー上部の「⚠ 競合コピー」から確認できます`, "error");
  }

  closeDrawer(): void {
    this.root.classList.remove("drawer-open");
  }

  /** Android の戻るボタン */
  onBack(): void {
    if (document.querySelector(".overlay")) {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      history.pushState({ studynotes: true }, "");
      return;
    }
    if (this.root.classList.contains("drawer-open")) {
      this.closeDrawer();
      history.pushState({ studynotes: true }, "");
      return;
    }
    if (this.active.masked) {
      this.active.setMasked(false);
      history.pushState({ studynotes: true }, "");
      return;
    }
    void this.active.goBack();
  }

  async openPath(path: string, other: boolean, line?: number): Promise<void> {
    if (this.mobile) {
      other = false;
      this.closeDrawer();
    }
    const prev = this.active.path;
    let target = this.active;
    if (other) {
      target = this.other(workspace.active);
      if (!workspace.split) workspace.split = true;
    }
    workspace.active = target.id;
    this.applyLayout();
    await target.open(path, { line });
    if (path !== prev) this.pushHistory();
    workspace.recent = [path, ...workspace.recent.filter((p) => p !== path)].slice(0, 20);
    this.explorer.reveal(path);
    this.paneChanged();
  }

  async openLink(from: Pane, target: string, heading: string | null, other: boolean): Promise<void> {
    if (this.mobile) other = false;
    this.pushHistory();
    const resolved = vault.resolve(target, from.path);
    const pane = other ? this.other(from.id) : from;
    if (other && !workspace.split) workspace.split = true;
    workspace.active = pane.id;
    this.applyLayout();
    if (resolved) {
      await pane.open(resolved, { heading });
    } else {
      // まだないノート：リンク元と同じフォルダ（フォルダ付きならその場所）に作る
      const folder = target.includes("/") ? dirName(target) : dirName(from.path ?? "");
      try {
        const p = await vault.createNote(folder, target.includes("/") ? target.slice(target.lastIndexOf("/") + 1) : target);
        await pane.open(p, { focus: true });
        toast(`「${noteName(p)}」を作成しました`);
        this.refreshPreviews();
      } catch (e) {
        toast(errorText(e), "error");
      }
    }
    if (pane.path) workspace.recent = [pane.path, ...workspace.recent.filter((p) => p !== pane.path)].slice(0, 20);
    this.paneChanged();
    pane.focus();
  }

  async newNote(name = "無題のノート"): Promise<void> {
    const folder = vault.folderOf(this.active.path);
    try {
      const p = await vault.createNote(folder, name);
      await this.openPath(p, false);
      this.active.focusEnd();
      this.refreshPreviews();
    } catch (e) {
      toast(errorText(e), "error");
    }
  }

  quickOpen(): void {
    openQuickSwitcher(
      (p, other) => void this.openPath(p, other),
      (name) => void this.newNote(name),
    );
  }

  toggleSplit(): void {
    workspace.split = !workspace.split;
    this.applyLayout();
    this.paneChanged();
    if (workspace.split && !this.other(workspace.active).path) {
      // 右側が空なら、最近のノートを出しておく
      const next = workspace.recent.find((p) => p !== this.active.path && vault.notes.has(p));
      if (next) void this.other(workspace.active).open(next);
    }
  }

  private inboxStarted = false;
  private inboxBusy = false;

  /** RedNote：取り込み口（取り込み フォルダ）に入れたノートを、暗号化して取り込む */
  private startInbox(): void {
    const check = async () => {
      if (this.inboxBusy) return;
      this.inboxBusy = true;
      try {
        const s = await api.importInbox();
        if (s && (s.notes || s.images)) await afterImport(s);
      } catch (e) {
        toast(`取り込み口: ${errorText(e)}`, "error");
      } finally {
        this.inboxBusy = false;
      }
    };
    void check();
    if (this.inboxStarted) return;
    this.inboxStarted = true;
    window.setInterval(() => !document.hidden && void check(), 60_000);
    window.addEventListener("focus", () => void check());
    document.addEventListener("visibilitychange", () => !document.hidden && void check());
  }

  /** エクスプローラーを出す（スマホは引き出し） */
  showExplorer(): void {
    if (this.mobile) {
      if (!this.root.classList.contains("drawer-open")) this.toggleExplorer();
      return;
    }
    this.root.classList.remove("explorer-auto-hidden");
    if (!workspace.explorerVisible) this.toggleExplorer();
  }

  toggleExplorer(): void {
    if (this.mobile) {
      this.root.classList.toggle("drawer-open");
      if (this.root.classList.contains("drawer-open")) this.pushHistory();
      return;
    }
    if (this.root.classList.contains("explorer-auto-hidden")) {
      this.root.classList.remove("explorer-auto-hidden");
      return;
    }
    workspace.explorerVisible = !workspace.explorerVisible;
    this.applyLayout();
    saveWorkspace();
  }

  openSettings(): void {
    openSettings({
      changeVault: () => void this.chooseVault(),
      changed: () => this.refreshPreviews(),
      mobile: this.mobile,
    });
  }

  async chooseVault(): Promise<void> {
    if (this.mobile) {
      openFolderBrowser(settings.vaultPath ?? "/storage/emulated/0", (p) => void this.confirmFolder(p));
      return;
    }
    const p = await pickVaultFolder();
    if (p) await this.confirmFolder(p);
  }

  /** 選んだフォルダがクラウドの同期フォルダの中なら、注意してから開く */
  private async confirmFolder(path: string): Promise<void> {
    const service = cloudServiceOf(path);
    if (service) {
      const ok = await ask(
        `このフォルダは ${service} の同期フォルダの中のようです。\n\n${APP_NAME} の Cloudflare 同期を使うときは、${service} の同期と二重になり、競合が増えたりファイルが消えたりするおそれがあります。\n\nOneDrive・Dropbox などの外（例：C:\\Notes）に作るのがおすすめです。Cloudflare 同期を使わず ${service} だけで同期するなら、このままで大丈夫です。`,
        { title: APP_NAME, kind: "warning", okLabel: "このまま使う", cancelLabel: "選び直す" },
      );
      if (!ok) return this.chooseVault();
    }
    await this.openVault(path);
  }

  /** RedNote：フォルダを開ける（初めてなら暗号化フォルダにする・この端末で初めてなら回復キー）。false なら開けなかった */
  private async ensureUnlocked(path: string): Promise<boolean> {
    let kind: string;
    try {
      kind = await api.cryptProbe(path);
    } catch (e) {
      toast(errorText(e), "error");
      showWelcome(this);
      return false;
    }
    const opts = { changeFolder: () => void this.chooseVault() };
    if (kind === "vault") {
      // この端末に鍵があればそのまま開く。なければ回復キーを入れてもらう
      try {
        await api.cryptOpen(path);
        return true;
      } catch (e) {
        if (errorText(e) !== "NEED_KEY") {
          toast(errorText(e), "error");
          showWelcome(this);
          return false;
        }
        return showKeyEntry(path, opts);
      }
    }
    if (kind === "empty") return showSetup(path, opts);
    toast("RedNote では、空のフォルダか RedNote で作ったフォルダを選んでください（ほかのファイルが入っています）", "error");
    showWelcome(this);
    return false;
  }

  /** RedNote：その日の日記を開く（なければ作る） */
  async openDiary(date: Date, other: boolean): Promise<void> {
    const key = ymd(date);
    let path = vault.notePaths().find((p) => diaryDateOf(p) === key) ?? null;
    const created = !path;
    if (!path) {
      try {
        const target = diaryPath(date);
        const dir = target.slice(0, target.lastIndexOf("/"));
        path = await vault.createNote(dir, key, diaryTemplate(date));
      } catch (e) {
        toast(errorText(e), "error");
        return;
      }
    }
    await this.openPath(path, other);
    this.explorer.reveal(path);
    this.closeDrawer();
    // 新しく作った日記は、見出しの下から書き始める
    if (created) (this.active.path === path ? this.active : Object.values(this.panes).find((p) => p.path === path))?.focusEnd();
  }

  async openVault(path: string): Promise<void> {
    for (const p of Object.values(this.panes)) await p.flush();
    if (REDNOTE && !(await this.ensureUnlocked(path))) return;
    try {
      await vault.open(path);
    } catch (e) {
      toast(errorText(e), "error");
      showWelcome(this);
      return;
    }
    settings.vaultPath = path;
    saveSettings();
    await loadWorkspace();
    if (this.mobile) {
      workspace.split = false;
      workspace.active = "L";
    }
    this.vaultLabel.textContent = vault.root;
    if (vault.notes.size === 0) {
      try {
        await vault.createNote("", "はじめに", REDNOTE ? REDNOTE_WELCOME : WELCOME_NOTE);
        workspace.panes.L = { path: "はじめに.md", masked: false };
      } catch {
        /* 無視 */
      }
    }
    document.body.replaceChildren(this.root);
    this.applyLayout();
    for (const id of ["L", "R"] as PaneId[]) {
      const st = workspace.panes[id];
      const p = st.path && vault.notes.has(st.path) ? st.path : null;
      await this.panes[id].open(p, { history: false, masked: !!st.masked });
    }
    if (!this.panes.L.path && !this.panes.R.path) {
      const first = workspace.recent.find((p) => vault.notes.has(p)) ?? vault.notePaths()[0];
      if (first) await this.panes.L.open(first, { history: false });
    }
    this.explorer.refresh();
    for (const p of Object.values(this.panes)) if (p.path) this.explorer.reveal(p.path);
    this.paneChanged();
    this.unlisten?.();
    this.unlisten = await listen<string[]>("vault-changed", (e) => void this.onExternalChange(e.payload));
    this.knownConflicts = new Set();
    this.checkConflicts();
    if (REDNOTE) this.startInbox();
    void syncCtl.start(() => this.flushAll());
  }


  private async onExternalChange(paths: string[]): Promise<void> {
    const updated = new Set(await vault.refresh(paths));
    for (const p of Object.values(this.panes)) {
      if (p.path && (updated.has(p.path) || !vault.notes.has(p.path))) await p.externalChange();
    }
    this.refreshPreviews();
    this.checkConflicts();
  }

  async flushAll(): Promise<void> {
    for (const p of Object.values(this.panes)) await p.flush();
  }

  handleKey(e: KeyboardEvent): void {
    if (e.isComposing || e.keyCode === 229) return; // 日本語変換中
    // 再読み込みで編集中の内容を失わないように
    if (e.key === "F5" || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "r")) {
      e.preventDefault();
      return;
    }
    if (document.querySelector(".overlay")) return; // ダイアログ表示中
    const mod = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    const inText = (e.target as HTMLElement).closest("input, textarea, select, .cm-editor") !== null;
    const run = (fn: () => void) => {
      e.preventDefault();
      e.stopPropagation();
      fn();
    };
    if (mod && !e.shiftKey && k === "p") return run(() => this.quickOpen());
    if (mod && e.shiftKey && k === "f") return run(() => this.explorer.toggleSearch(true));
    if (mod && !e.shiftKey && k === "n") return run(() => void this.newNote());
    if (mod && !e.shiftKey && k === "m") return run(() => this.active.toggleMask());
    if (mod && (k === "\\" || e.code === "IntlYen" || e.code === "Backslash")) return run(() => this.toggleSplit());
    if (mod && k === "tab") return run(() => workspace.split && this.activate(this.other(workspace.active).id));
    if (mod && e.shiftKey && k === "e") return run(() => this.toggleExplorer());
    if (mod && e.shiftKey && k === "a") return run(() => this.ai.toggle());
    if (mod && k === ",") return run(() => this.openSettings());
    if (e.altKey && k === "arrowleft") return run(() => void this.active.goBack());
    if (e.altKey && k === "arrowright") return run(() => void this.active.goForward());
    if (k === "escape" && this.ai.isOpen && !inText) return run(() => this.ai.close());
    if (k === " " && !inText && this.active.masked) return run(() => this.active.revealNext());
    if (mod && k === "s") return run(() => void this.flushAll()); // 癖で押しても困らないように
  }
}

function showWelcome(app: App): void {
  const pick = h("button", { class: "btn primary big", type: "button" }, "ノートフォルダを選ぶ");
  pick.addEventListener("click", () => void app.chooseVault());
  const cloudNote = h(
    "p",
    { class: "welcome-note" },
    app.mobile
      ? "FolderSync などで同期しているフォルダは選ばないでください（アプリの同期と二重になります）。"
      : "Cloudflare で同期するときは、OneDrive・Dropbox・Google ドライブなどの同期フォルダの外（例：C:\\Notes）に作ってください。Windows の「ドキュメント」が OneDrive の中になっていることもあります。",
  );
  document.body.replaceChildren(
    h(
      "div",
      { class: "welcome" },
      REDNOTE
        ? h("div", { class: "welcome-card" }, h("h1", {}, "RedNote"), h("p", {}, "秘密の日記と創作のノート"), h("p", { class: "muted" }, "ノートを保存するフォルダを選んでください。はじめて使うときは空のフォルダを選びます。中身はファイル名も含めてすべて暗号化され、RedNote 以外では読めません。"), cloudNote, pick)
        : h("div", { class: "welcome-card" }, h("h1", {}, "StudyNotes"), h("p", {}, "シンプルな学習用ノート"), h("p", { class: "muted" }, app.mobile ? "ノートを保存するフォルダを選んでください。ほかの端末と同期するときは、新しい空のフォルダを選んで、あとで 設定 → 同期 でつなぎます。" : "ノートを保存するフォルダを選んでください。中のノートは普通の .md ファイルなので、ほかのアプリでも開けます。"), cloudNote, pick),
    ),
  );
  pick.focus();
}

async function main(): Promise<void> {
  if (REDNOTE) {
    document.body.classList.add("flavor-rednote");
    document.title = APP_NAME;
  }
  await loadSettings();
  applyTheme();
  window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", applyTheme);
  // スマホ版かどうか（ブラウザでの確認用に ?mobile でも切り替えられる）
  const platform = await api.platform().catch(() => "other");
  const mobile = platform === "android" || new URLSearchParams(location.search).has("mobile");
  const app = new App(mobile);
  if (mobile) {
    history.replaceState({ studynotes: true }, "");
    window.addEventListener("popstate", () => app.onBack());
  }
  window.addEventListener("keydown", (e) => app.handleKey(e), true);
  // ブラウザ既定の右クリックメニューは入力欄以外で出さない
  window.addEventListener("contextmenu", (e) => {
    if (!(e.target as HTMLElement).closest("input, textarea, .cm-editor, .note")) e.preventDefault();
  });
  // ノート外へのファイルのドロップでページが開いてしまうのを防ぐ
  window.addEventListener("dragover", (e) => e.preventDefault());
  window.addEventListener("drop", (e) => e.preventDefault());
  const win = getCurrentWindow();
  // 閉じる前に入力中のノートを保存する。保存に失敗しても閉じられるようにする
  // （閉じる処理自体は capabilities の core:window:allow-destroy が必要）
  void win.onCloseRequested(async () => {
    try {
      await Promise.race([app.flushAll(), new Promise((r) => setTimeout(r, 3000))]);
    } catch {
      /* 保存エラーはトーストで通知済み */
    }
  });
  if (settings.vaultPath) await app.openVault(settings.vaultPath);
  else showWelcome(app);
}

void main();
