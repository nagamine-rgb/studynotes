// Cloudflare R2 との同期：いつ同期するか・下の状態表示・設定の画面
// 同期するタイミング：開いたとき／保存して少したったとき／アプリに戻ったとき／開いている間は1分ごと
import { ask } from "@tauri-apps/plugin-dialog";
import { api, errorText, isOffline, type SyncInfo } from "./api";
import { modal } from "./dialogs";
import { h, toast } from "./dom";
import { APP_NAME, REDNOTE } from "./flavor";
import { cloudServiceOf } from "./lib/cloudpath";
import { qrSvg, scanButton } from "./qr";
import { settings } from "./settings";

const AFTER_SAVE_MS = 4_000;
const EVERY_MS = 60_000;
const ON_FOCUS_MIN_GAP_MS = 15_000;

class SyncController {
  /** 下の状態表示（同期を設定していないときは隠す） */
  el = h("button", { class: "sync-status", type: "button", title: "クリックで今すぐ同期", hidden: true });
  info: SyncInfo | null = null;
  private running = false;
  private again = false;
  private lastRun = 0;
  private lastError = "";
  private saveTimer = 0;
  private started = false;
  private flushAll: () => Promise<void> = async () => {};
  /** 状態が変わったら呼ぶ（設定画面の表示を更新する） */
  private listeners = new Set<() => void>();

  listen(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  constructor() {
    this.el.addEventListener("click", () => void this.run(true));
  }

  get configured(): boolean {
    return !!this.info?.configured;
  }

  /** ノートフォルダを開いた後に呼ぶ */
  async start(flushAll: () => Promise<void>): Promise<void> {
    this.flushAll = flushAll;
    await this.refreshInfo();
    if (!this.started) {
      this.started = true;
      window.addEventListener("notes-saved", () => {
        clearTimeout(this.saveTimer);
        this.saveTimer = window.setTimeout(() => void this.run(), AFTER_SAVE_MS);
      });
      window.setInterval(() => !document.hidden && void this.run(), EVERY_MS);
      const onBack = () => {
        if (!document.hidden && Date.now() - this.lastRun > ON_FOCUS_MIN_GAP_MS) void this.run();
      };
      // ネットが戻ったら同期
      window.addEventListener("online", () => void this.run());
      document.addEventListener("visibilitychange", onBack);
      window.addEventListener("focus", onBack);
    }
    void this.run();
  }

  async refreshInfo(): Promise<void> {
    this.info = await api.syncInfo().catch(() => null);
    this.render(this.info?.last ? `同期済み ${this.info.last.slice(11)}` : "同期");
    for (const fn of this.listeners) fn();
  }

  private render(text: string, state: "ok" | "busy" | "error" = "ok"): void {
    this.el.hidden = !this.configured;
    this.el.textContent = text;
    this.el.dataset.state = state;
  }

  /** 同期する。manual は利用者が押したとき（結果を知らせる） */
  async run(manual = false): Promise<void> {
    if (!this.configured) return;
    if (this.running) {
      this.again = true;
      return;
    }
    this.running = true;
    this.lastRun = Date.now();
    this.render("同期中…", "busy");
    try {
      await this.flushAll();
      const s = await api.syncNow();
      if (!s) return void (await this.refreshInfo());
      this.lastError = "";
      if (this.info) this.info.last = s.at;
      this.render(`同期済み ${s.at.slice(11)}`);
      for (const fn of this.listeners) fn();
      if (s.conflicts.length) {
        toast(`同じノートが両方の端末で変更されていたので、競合コピーを作りました：${s.conflicts.map((p) => p.split("/").pop()).join("、")}`, "error");
      } else if (manual) {
        const parts = [s.uploaded && `送った ${s.uploaded}`, s.downloaded && `受け取った ${s.downloaded}`, (s.deleted_local || s.deleted_remote) && `削除 ${s.deleted_local + s.deleted_remote}`].filter(Boolean);
        toast(parts.length ? `同期しました（${parts.join("・")}）` : "同期しました（変更なし）");
      }
    } catch (e) {
      const t = errorText(e);
      if (t === "BUSY") return;
      if (isOffline(e)) {
        // ネットにつながらないだけ：自動の同期では知らせず、表示だけ変えて、つながったらやり直す
        this.render("オフライン", "error");
        this.el.title = `${t}\nネットにつながると自動で同期します（クリックでもう一度）`;
        if (manual) toast(`同期できません：${t}`, "error");
        return;
      }
      this.render("同期できません", "error");
      this.el.title = `${t}\nクリックでもう一度同期`;
      if (manual || t !== this.lastError) toast(`同期できません: ${t}`, "error");
      this.lastError = t;
    } finally {
      this.running = false;
      if (this.again) {
        this.again = false;
        void this.run();
      }
    }
  }
}

export const syncCtl = new SyncController();

/** 接続コードを表示する */
export function showCodeDialog(code: string, first = false): void {
  const copy = h("button", { class: "btn", type: "button" }, "コピー");
  copy.addEventListener("click", () => {
    void navigator.clipboard?.writeText(code);
    copy.textContent = "コピーしました";
  });
  // QR コード：押したときだけ出す（人に見られないように）
  const qrArea = h("div", { class: "qr-area" });
  const qrBtn = h("button", { class: "btn primary", type: "button" }, "QR コードで表示");
  qrBtn.addEventListener("click", () => {
    if (qrArea.childElementCount) {
      qrArea.replaceChildren();
      qrBtn.textContent = "QR コードで表示";
      return;
    }
    qrArea.replaceChildren(
      qrSvg(code),
      h("p", { class: "muted small" }, `スマホの ${APP_NAME} で［接続コードでつなぐ］→［QR コードを読み取る］を押し、この QR コードを写してください。`),
    );
    qrBtn.textContent = "QR コードを隠す";
  });
  const body = h(
    "div",
    { class: "sync-form" },
    h("div", { class: "modal-head" }, h("h2", {}, first ? "つながりました" : "接続コード"), h("button", { class: "btn", type: "button", onclick: () => m.close() }, "閉じる")),
    h(
      "p",
      { class: "muted small" },
      REDNOTE
        ? "ほかの端末（スマホなど）で RedNote を初めて開くとき、空のフォルダを選んで「接続コードでつなぐ」にこのコードを貼ります。暗号化の鍵も入っているので、パスワードと同じように人に見せないでください。"
        : `ほかの端末（スマホなど）の ${APP_NAME} で、設定 → 同期 →［接続コードでつなぐ］にこのコードを貼ります。Cloudflare のキーが入っているので、人に見せないでください。`,
    ),
    h("div", { class: "inline" }, qrBtn),
    qrArea,
    h("div", { class: "recovery-key" }, h("code", {}, code), copy),
    h("p", { class: "muted small" }, "この画面は、設定 → 同期 →［接続コードを表示］からいつでも開けます。"),
  );
  const m = modal("接続コード", body);
}

/** ノートフォルダがクラウドの同期フォルダの中なら、注意書き */
function cloudWarning(): HTMLElement | null {
  const service = cloudServiceOf(settings.vaultPath);
  if (!service) return null;
  return h(
    "p",
    { class: "sync-warning", role: "note" },
    `今のノートフォルダは ${service} の同期フォルダの中のようです。Cloudflare 同期と二重になると、競合が増えたりファイルが消えたりするおそれがあります。${service} の外にフォルダを作り直してから同期するのがおすすめです。`,
  );
}

/** 1台目：Cloudflare R2 の情報を入れて設定する */
export function setupDialog(done: () => void): void {
  const field = (label: string, input: HTMLInputElement, note?: string) =>
    h("label", { class: "sync-field" }, h("span", {}, label), input, note ? h("span", { class: "muted small" }, note) : null);
  const mk = (attrs: Record<string, string>) => h("input", { class: "input", spellcheck: "false", autocomplete: "off", ...attrs });
  const account = mk({ placeholder: "32桁の英数字" });
  const bucket = mk({ placeholder: "例 notes" });
  const ak = mk({});
  const sk = mk({ type: "password" });
  const prefix = mk({ value: REDNOTE ? "rednote" : "studynotes" });
  const err = h("div", { class: "lock-error", role: "alert" });
  const ok = h("button", { class: "btn primary", type: "submit" }, "つないで保存");
  const form = h(
    "form",
    { class: "sync-form" },
    h("div", { class: "modal-head" }, h("h2", {}, "Cloudflare R2 で同期する"), h("button", { class: "btn", type: "button", onclick: () => m.close() }, "閉じる")),
    cloudWarning(),
    h(
      "ol",
      { class: "muted small sync-steps" },
      h("li", {}, "Cloudflare のダッシュボード → R2 で、バケットを1つ作る（例 notes）"),
      h("li", {}, "R2 →［API トークンを管理］→ トークンを作る。権限は「オブジェクトの読み取りと書き込み」、対象はそのバケット"),
      h("li", {}, "表示された「アクセスキーID」「シークレットアクセスキー」と、R2 の画面にある「アカウントID」を下に入れる"),
    ),
    field("アカウントID", account, "R2 のバケットの設定画面にある S3 API の URL（https://…cloudflarestorage.com/バケット名）をそのまま貼っても大丈夫です"),
    field("バケット名", bucket),
    field("アクセスキーID", ak),
    field("シークレットアクセスキー", sk),
    field("置き場所（フォルダ名）", prefix, "バケットの中のこの名前のフォルダに置きます。StudyNotes と RedNote で同じバケットを使うときは、別の名前にしてください"),
    err,
    h("div", { class: "inline" }, ok),
  );
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    err.textContent = "";
    ok.disabled = true;
    ok.textContent = "接続を確かめています…";
    try {
      const code = await api.syncSetup(account.value, bucket.value, ak.value, sk.value, prefix.value);
      m.close();
      await syncCtl.refreshInfo();
      done();
      showCodeDialog(code, true);
      void syncCtl.run(true);
    } catch (e2) {
      err.textContent = errorText(e2);
      ok.disabled = false;
      ok.textContent = "つないで保存";
    }
  });
  const m = modal("Cloudflare R2 で同期する", form);
  account.focus();
}

/** 2台目以降：接続コードでつなぐ */
export function joinDialog(done: () => void): void {
  const input = h("textarea", { class: "input mono sync-code", rows: 4, spellcheck: "false", placeholder: REDNOTE ? "RN1.…" : "SN1.…" });
  const err = h("div", { class: "lock-error", role: "alert" });
  const ok = h("button", { class: "btn primary", type: "submit" }, "つなぐ");
  const form = h(
    "form",
    { class: "sync-form" },
    h("div", { class: "modal-head" }, h("h2", {}, "接続コードでつなぐ"), h("button", { class: "btn", type: "button", onclick: () => m.close() }, "閉じる")),
    cloudWarning(),
    h("p", { class: "muted small" }, "1台目の 設定 → 同期 →［接続コードを表示］のコードを貼るか、QR コードを読み取ってください。つないだ後、Cloudflare にあるノートがこのフォルダに届きます。"),
    input,
    scanButton(input, () => form.requestSubmit()),
    err,
    h("div", { class: "inline" }, ok),
  );
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (!input.value.trim()) return;
    err.textContent = "";
    ok.disabled = true;
    ok.textContent = "つないでいます…";
    try {
      await api.syncJoin(input.value);
      m.close();
      await syncCtl.refreshInfo();
      done();
      void syncCtl.run(true);
    } catch (e2) {
      err.textContent = errorText(e2);
      ok.disabled = false;
      ok.textContent = "つなぐ";
    }
  });
  const m = modal("接続コードでつなぐ", form);
  input.focus();
}

/** 設定画面の「同期」の中身 */
export function syncSettings(): HTMLElement {
  const box = h("div", { class: "sync-settings" });
  const draw = () => {
    const i = syncCtl.info;
    // 設定画面を閉じたあとは更新しない
    if (!box.isConnected && box.childElementCount) return void unlisten();
    if (!i?.configured) {
      box.replaceChildren(
        h("div", { class: "muted small" }, "Cloudflare R2（無料枠あり）を使って、PC とスマホのノートを直接同期します。FolderSync などは使わなくなります。"),
        cloudWarning() ?? "",
        h(
          "div",
          { class: "inline" },
          h("button", { class: "btn primary", type: "button", onclick: () => setupDialog(draw) }, "新しく設定…（1台目）"),
          h("button", { class: "btn", type: "button", onclick: () => joinDialog(draw) }, "接続コードでつなぐ…（2台目から）"),
        ),
      );
      return;
    }
    box.replaceChildren(
      h("div", { class: "small" }, `Cloudflare R2：${i.bucket} / ${i.prefix}`, h("span", { class: "muted" }, i.last ? `　最後の同期 ${i.last}` : "　まだ同期していません")),
      h(
        "div",
        { class: "inline" },
        h("button", { class: "btn primary", type: "button", onclick: () => void syncCtl.run(true) }, "今すぐ同期"),
        h("button", { class: "btn", type: "button", onclick: () => void api.syncCode().then((c) => showCodeDialog(c)).catch((e) => toast(errorText(e), "error")) }, "接続コードを表示…"),
        h(
          "button",
          {
            class: "btn",
            type: "button",
            onclick: async () => {
              const yes = await ask("この端末の同期をやめますか？\n\nノートはこの端末にも Cloudflare にも残ります。あとで接続コードでつなぎ直せます。", { title: APP_NAME, kind: "warning" });
              if (!yes) return;
              await api.syncDisconnect();
              await syncCtl.refreshInfo();
              draw();
            },
          },
          "この端末の同期をやめる",
        ),
      ),
    );
  };
  const unlisten = syncCtl.listen(draw);
  draw();
  return box;
}
