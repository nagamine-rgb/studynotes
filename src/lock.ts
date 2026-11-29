// RedNote のロック画面：はじめての設定（パスコード＋回復キー）、パスコードで開く、回復キーで開く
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

function field(label: string, input: HTMLInputElement): HTMLElement {
  const id = `f${Math.random().toString(36).slice(2, 8)}`;
  input.id = id;
  return h("div", { class: "lock-field" }, h("label", { for: id }, label), input);
}

function passInput(autocomplete: string): HTMLInputElement {
  return h("input", { class: "input big", type: "password", autocomplete, spellcheck: "false" });
}

function busy(btn: HTMLButtonElement, on: boolean, label: string): void {
  btn.disabled = on;
  btn.textContent = on ? "確認中…" : label;
}

/** パスコードの強さの目安 */
export function strengthNote(p: string): string {
  if (p.length < 6) return "6文字以上にしてください";
  const kinds = [/[0-9]/, /[a-z]/, /[A-Z]/, /[^0-9a-zA-Z]/].filter((r) => r.test(p)).length;
  if (/^\d+$/.test(p) && p.length < 10) return "数字だけだと、ファイルを手に入れた人に総当たりで破られるおそれがあります。英字を混ぜるか10桁以上がおすすめです";
  if (p.length >= 12 || (p.length >= 8 && kinds >= 2)) return "じゅうぶんな強さです";
  return "もう少し長くすると安心です";
}

/** はじめて使うフォルダ：パスコードを決め、回復キーを控えてもらう。true で開けた */
export function showSetup(path: string, opts: Options): Promise<boolean> {
  return new Promise((resolve) => {
    const p1 = passInput("new-password");
    const p2 = passInput("new-password");
    const note = h("div", { class: "lock-note" }, "6文字以上。英字と数字を混ぜると安心です");
    const err = h("div", { class: "lock-error", role: "alert" });
    const ok = h("button", { class: "btn primary big", type: "submit" }, "このパスコードで始める");
    p1.addEventListener("input", () => (note.textContent = strengthNote(p1.value)));
    const form = h(
      "form",
      { class: "lock-form" },
      h("h1", {}, "パスコードを決める"),
      h("p", { class: "muted" }, "このフォルダのノートと画像は、ファイル名も含めてすべて暗号化して保存します。開くときはこのパスコードが必要です。"),
      field("パスコード", p1),
      note,
      field("もう一度", p2),
      err,
      ok,
      h("button", { class: "linklike", type: "button", onclick: () => { resolve(false); opts.changeFolder(); } }, "別のフォルダを選ぶ"),
    );
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      err.textContent = "";
      if (p1.value !== p2.value) return void (err.textContent = "2つのパスコードが一致しません");
      busy(ok, true, "このパスコードで始める");
      try {
        const recovery = await api.cryptCreate(path, p1.value);
        await showRecovery(recovery);
        resolve(true);
      } catch (e2) {
        err.textContent = errorText(e2);
        busy(ok, false, "このパスコードで始める");
      }
    });
    card(form);
    p1.focus();
  });
}

/** 回復キーを1回だけ表示する */
function showRecovery(key: string): Promise<void> {
  return new Promise((resolve) => {
    const done = h("input", { type: "checkbox" });
    const go = h("button", { class: "btn primary big", type: "button", disabled: true }, "控えたので始める");
    done.addEventListener("change", () => (go.disabled = !done.checked));
    const copy = h("button", { class: "btn", type: "button" }, "コピー");
    copy.addEventListener("click", () => {
      void navigator.clipboard?.writeText(key);
      copy.textContent = "コピーしました";
    });
    go.addEventListener("click", () => resolve());
    card(
      h("h1", {}, "回復キーを控えてください"),
      h("p", { class: "muted" }, "パスコードを忘れたときは、この回復キーでだけ開けます。紙に書くなどして、ノートとは別の場所に保管してください。この画面を閉じると二度と表示されません。"),
      h("div", { class: "recovery-key" }, h("code", {}, key), copy),
      h("label", { class: "check" }, done, "回復キーを控えました"),
      go,
    );
    go.focus();
  });
}

/** パスコードで開く。true で開けた */
export function showUnlock(path: string, opts: Options): Promise<boolean> {
  return new Promise((resolve) => {
    const pass = passInput("current-password");
    const err = h("div", { class: "lock-error", role: "alert" });
    const ok = h("button", { class: "btn primary big", type: "submit" }, "開く");
    const form = h(
      "form",
      { class: "lock-form" },
      h("h1", {}, "パスコードを入力"),
      field("パスコード", pass),
      err,
      ok,
      h(
        "div",
        { class: "lock-links" },
        h("button", { class: "linklike", type: "button", onclick: () => void showRecover(path).then((r) => r && resolve(true)) }, "パスコードを忘れたとき"),
        h("button", { class: "linklike", type: "button", onclick: () => { resolve(false); opts.changeFolder(); } }, "別のフォルダを開く"),
      ),
    );
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      if (!pass.value) return;
      err.textContent = "";
      busy(ok, true, "開く");
      try {
        await api.cryptUnlock(path, pass.value);
        resolve(true);
      } catch (e2) {
        err.textContent = errorText(e2);
        busy(ok, false, "開く");
        pass.select();
      }
    });
    card(form, h("div", { class: "lock-foot muted" }, path));
    pass.focus();
  });
}

/** 回復キーで開き、新しいパスコードを決める */
function showRecover(path: string): Promise<boolean> {
  return new Promise((resolve) => {
    const key = h("input", { class: "input big mono", type: "text", autocomplete: "off", spellcheck: "false", placeholder: "XXXX-XXXX-…" });
    const p1 = passInput("new-password");
    const p2 = passInput("new-password");
    const err = h("div", { class: "lock-error", role: "alert" });
    const ok = h("button", { class: "btn primary big", type: "submit" }, "回復キーで開く");
    const form = h(
      "form",
      { class: "lock-form" },
      h("h1", {}, "回復キーで開く"),
      field("回復キー", key),
      field("新しいパスコード", p1),
      field("もう一度", p2),
      err,
      ok,
      h("button", { class: "linklike", type: "button", onclick: () => void showUnlock(path, { changeFolder: () => resolve(false) }).then(resolve) }, "パスコード入力に戻る"),
    );
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      err.textContent = "";
      if (p1.value !== p2.value) return void (err.textContent = "2つのパスコードが一致しません");
      busy(ok, true, "回復キーで開く");
      try {
        await api.cryptRecover(path, key.value, p1.value);
        resolve(true);
      } catch (e2) {
        err.textContent = errorText(e2);
        busy(ok, false, "回復キーで開く");
      }
    });
    card(form);
    key.focus();
  });
}
