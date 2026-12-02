// RedNote の鍵の画面：はじめて使うフォルダの準備（回復キーを控える）、この端末ではじめて開くときの回復キー入力
// パスコードはない。鍵は端末ごとにアプリの保存場所に置き、同期フォルダの中身は暗号化したまま
import { api, errorText } from "./api";
import { h } from "./dom";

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

/** 回復キーを表示して控えてもらう（作ったとき・作り直したとき） */
export function recoveryKeyView(key: string, done: () => void, doneLabel = "控えたので始める"): HTMLElement[] {
  const check = h("input", { type: "checkbox" });
  const go = h("button", { class: "btn primary big", type: "button", disabled: true }, doneLabel);
  check.addEventListener("change", () => (go.disabled = !check.checked));
  const copy = h("button", { class: "btn", type: "button" }, "コピー");
  copy.addEventListener("click", () => {
    void navigator.clipboard?.writeText(key);
    copy.textContent = "コピーしました";
  });
  go.addEventListener("click", done);
  return [
    h("div", { class: "recovery-key" }, h("code", {}, key), copy),
    h("label", { class: "check" }, check, "回復キーを控えました"),
    go,
  ];
}

/** はじめて使う空のフォルダ：暗号化フォルダにして、回復キーを控えてもらう。true で開けた */
export function showSetup(path: string, opts: Options): Promise<boolean> {
  return new Promise((resolve) => {
    const err = h("div", { class: "lock-error", role: "alert" });
    const ok = h("button", { class: "btn primary big", type: "button" }, "このフォルダで始める");
    ok.addEventListener("click", async () => {
      err.textContent = "";
      busy(ok, true, "このフォルダで始める");
      try {
        const key = await api.cryptCreate(path);
        card(
          h("h1", {}, "回復キーを控えてください"),
          h(
            "p",
            { class: "muted" },
            "ほかの端末（スマホなど）でこのフォルダを開くときに、最初の1回だけこの回復キーを入力します。紙に書くなどして、ノートとは別の場所に保管してください。この画面を閉じると表示されません（設定から作り直すことはできます）。",
          ),
          ...recoveryKeyView(key, () => resolve(true)),
        );
      } catch (e) {
        err.textContent = errorText(e);
        busy(ok, false, "このフォルダで始める");
      }
    });
    card(
      h("h1", {}, "このフォルダで始める"),
      h("p", { class: "muted" }, "このフォルダのノートと画像は、ファイル名も含めてすべて暗号化して保存します。同期先（Dropbox など）からは中身も名前も見えません。"),
      h("p", { class: "muted" }, "鍵はこの端末に保存されるので、毎回パスコードを入れる必要はありません。"),
      err,
      ok,
      h("button", { class: "linklike", type: "button", onclick: () => { resolve(false); opts.changeFolder(); } }, "別のフォルダを選ぶ"),
      h("div", { class: "lock-foot muted" }, path),
    );
    ok.focus();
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
      placeholder: "XXXX-XXXX-…",
      id: "recovery-input",
    });
    const err = h("div", { class: "lock-error", role: "alert" });
    const ok = h("button", { class: "btn primary big", type: "submit" }, "開く");
    const form = h(
      "form",
      { class: "lock-form" },
      h("h1", {}, "この端末ではじめて開きます"),
      h("p", { class: "muted" }, "このフォルダを作ったときに控えた回復キーを入力してください。1回入れると、この端末では次から自動で開きます。"),
      h("div", { class: "lock-field" }, h("label", { for: "recovery-input" }, "回復キー（以前パスコードを決めたフォルダは、そのパスコードでも開けます）"), input),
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
