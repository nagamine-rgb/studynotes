// RedNote の鍵の画面：はじめて使うフォルダの準備（回復キーを控える）、この端末ではじめて開くときの回復キー入力
// パスコードはない。鍵は端末ごとにアプリの保存場所に置き、同期フォルダの中身は暗号化したまま
import { api, errorText } from "./api";
import { h } from "./dom";
import { scanButton } from "./qr";

interface Options {
  /** 別のフォルダを選ぶ */
  changeFolder(): void;
}

function card(...children: (Node | string | null)[]): HTMLElement {
  const brand = h("div", { class: "lock-brand" }, h("span", { class: "ribbon", "aria-hidden": "true" }), h("strong", {}, "RedNote"));
  const el = h("div", { class: "lock" }, h("div", { class: "lock-card" }, brand, ...children));
  document.body.replaceChildren(el);
  return el;
}

function busy(btn: HTMLButtonElement, on: boolean, label: string): void {
  btn.disabled = on;
  btn.textContent = on ? "準備中…" : label;
}

/** はじめて使う空のフォルダ：暗号化フォルダにして、回復キーを控えてもらう。true で開けた */
export function showSetup(path: string, opts: Options): Promise<boolean> {
  return new Promise((resolve) => {
    const err = h("div", { class: "lock-error", role: "alert" });
    const ok = h("button", { class: "btn primary big", type: "button" }, "新しいノートを始める");
    ok.addEventListener("click", async () => {
      err.textContent = "";
      busy(ok, true, "新しいノートを始める");
      try {
        await api.cryptCreate(path);
        resolve(true);
      } catch (e) {
        err.textContent = errorText(e);
        busy(ok, false, "新しいノートを始める");
      }
    });
    const join = h("button", { class: "btn big", type: "button" }, "接続コードでつなぐ（2台目から）");
    join.addEventListener("click", () => void showJoin(path, opts).then((r) => r && resolve(true)));
    card(
      h("h1", {}, "このフォルダで始める"),
      h("p", { class: "muted" }, "このフォルダのノートと画像は、ファイル名も含めてすべて暗号化して保存します。同期先（Cloudflare など）からは中身も名前も見えません。鍵はこの端末に保存されるので、パスコードはいりません。"),
      err,
      ok,
      h("p", { class: "muted small" }, "ほかの端末ですでに RedNote を使っていて、Cloudflare で同期しているときは："),
      join,
      h("button", { class: "linklike", type: "button", onclick: () => { resolve(false); opts.changeFolder(); } }, "別のフォルダを選ぶ"),
      h("div", { class: "lock-foot muted" }, path),
    );
    ok.focus();
  });
}

/** 新しい端末：空のフォルダに、接続コードで Cloudflare からノートを取ってくる。true で開けた */
function showJoin(path: string, opts: Options): Promise<boolean> {
  return new Promise((resolve) => {
    const input = h("textarea", { class: "input mono sync-code", rows: 4, spellcheck: "false", placeholder: "RN1.…", id: "join-input" });
    const err = h("div", { class: "lock-error", role: "alert" });
    const ok = h("button", { class: "btn primary big", type: "submit" }, "つないでノートを取ってくる");
    const form = h(
      "form",
      { class: "lock-form" },
      h("h1", {}, "接続コードでつなぐ"),
      h("p", { class: "muted" }, "1台目の 設定 → 同期 →［接続コードを表示］のコードを貼るか、QR コードを読み取ってください。Cloudflare にあるノートをこのフォルダに取ってきます。"),
      h("div", { class: "lock-field" }, h("label", { for: "join-input" }, "接続コード"), input),
      scanButton(input, () => form.requestSubmit()),
      err,
      ok,
      h("button", { class: "linklike", type: "button", onclick: () => void showSetup(path, opts).then(resolve) }, "戻る"),
    );
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!input.value.trim()) return;
      err.textContent = "";
      busy(ok, true, "つないでノートを取ってくる");
      try {
        await api.cryptJoin(path, input.value.trim());
        resolve(true);
      } catch (e2) {
        err.textContent = errorText(e2);
        busy(ok, false, "つないでノートを取ってくる");
      }
    });
    card(form, h("div", { class: "lock-foot muted" }, path));
    input.focus();
  });
}

/** この端末ではじめて開くフォルダ：回復キーを入れてもらい、鍵をこの端末に保存する。true で開けた */
export function showKeyEntry(path: string, opts: Options): Promise<boolean> {
  return new Promise((resolve) => {
    const input = h("input", {
      class: "input big mono",
      type: "text",
      autocomplete: "off",
      autocapitalize: "characters",
      spellcheck: "false",
      placeholder: "RN1.…",
      id: "recovery-input",
    });
    const err = h("div", { class: "lock-error", role: "alert" });
    const ok = h("button", { class: "btn primary big", type: "submit" }, "開く");
    const form = h(
      "form",
      { class: "lock-form" },
      h("h1", {}, "この端末ではじめて開きます"),
      h("p", { class: "muted" }, "1台目の 設定 → 同期 →［接続コードを表示］のコードを貼ってください。1回入れると、この端末では次から自動で開きます。"),
      h("div", { class: "lock-field" }, h("label", { for: "recovery-input" }, "接続コード（以前の回復キー・パスコードでも開けます）"), input),
      scanButton(input, () => form.requestSubmit()),
      err,
      ok,
      h("button", { class: "linklike", type: "button", onclick: () => { resolve(false); opts.changeFolder(); } }, "別のフォルダを開く"),
    );
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!input.value.trim()) return;
      err.textContent = "";
      busy(ok, true, "開く");
      try {
        await api.cryptUnlock(path, input.value.trim());
        resolve(true);
      } catch (e2) {
        err.textContent = errorText(e2);
        busy(ok, false, "開く");
        input.select();
      }
    });
    card(form, h("div", { class: "lock-foot muted" }, path));
    input.focus();
  });
}
