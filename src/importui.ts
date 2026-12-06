// 取り込み（Obsidian など）：フォルダ／ファイルを選んで、ノートフォルダに取り込む
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { api, errorText, type ImportSummary } from "./api";
import { modal, openFolderBrowser } from "./dialogs";
import { h, toast } from "./dom";
import { REDNOTE } from "./flavor";
import { vault } from "./vault";

export function summaryText(s: ImportSummary): string {
  const parts = [`ノート ${s.notes}件`, `画像 ${s.images}件`];
  if (s.renamed) parts.push(`同じ名前があったので名前を変えた ${s.renamed}件`);
  if (s.converted) parts.push(`文字コードを UTF-8 に変えた ${s.converted}件`);
  if (s.skipped) parts.push(`取り込まなかったファイル（PDF など） ${s.skipped}件`);
  return `取り込みました：${parts.join("・")}`;
}

/** 取り込みの結果を知らせて、一覧を読み直す */
export async function afterImport(s: ImportSummary): Promise<void> {
  await vault.reload();
  toast(summaryText(s));
  if (s.errors.length) toast(`取り込めなかったもの：${s.errors.slice(0, 3).join("／")}${s.errors.length > 3 ? " ほか" : ""}`, "error");
}

/** dest（ノートフォルダの中の場所。"" は一番上）に取り込む画面 */
export function openImportDialog(dest: string, mobile: boolean): void {
  const status = h("div", { class: "muted small", role: "status" });
  const run = async (paths: string[]) => {
    if (!paths.length) return;
    status.textContent = "取り込んでいます…（ノートが多いと少し時間がかかります）";
    buttons.forEach((b) => (b.disabled = true));
    try {
      const s = await api.importPaths(paths, dest);
      m.close();
      await afterImport(s);
    } catch (e) {
      status.textContent = errorText(e);
      buttons.forEach((b) => (b.disabled = false));
    }
  };
  const pickFolder = h("button", { class: "btn primary", type: "button" }, "フォルダを選ぶ（Obsidian の保管庫ごと）");
  pickFolder.addEventListener("click", async () => {
    if (mobile) {
      openFolderBrowser("/storage/emulated/0", (p) => void run([p]));
      return;
    }
    const p = await openDialog({ directory: true, title: "取り込むフォルダ（Obsidian の保管庫など）" });
    if (typeof p === "string") void run([p]);
  });
  const pickFiles = h("button", { class: "btn", type: "button", hidden: mobile }, "ファイルを選ぶ（.md・画像）");
  pickFiles.addEventListener("click", async () => {
    const p = await openDialog({
      multiple: true,
      title: "取り込むファイル",
      filters: [{ name: "ノート・画像", extensions: ["md", "markdown", "png", "jpg", "jpeg", "gif", "webp", "svg", "bmp"] }],
    });
    const list = Array.isArray(p) ? p : typeof p === "string" ? [p] : [];
    void run(list);
  });
  const buttons = [pickFolder, pickFiles];
  const body = h(
    "div",
    { class: "sync-form" },
    h("div", { class: "modal-head" }, h("h2", {}, "取り込み（Obsidian など）"), h("button", { class: "btn", type: "button", onclick: () => m.close() }, "閉じる")),
    h("p", { class: "small" }, `取り込み先：${dest ? `「${dest}」フォルダ` : "ノートフォルダの一番上"}`),
    h(
      "ul",
      { class: "muted small sync-steps" },
      h("li", {}, "フォルダを選ぶと、中のフォルダ構成ごと、そのフォルダ名で取り込みます（.obsidian などの設定は取り込みません）"),
      h("li", {}, "ノート（.md）と画像だけを取り込みます。[[リンク]]・![[画像]]・#タグ・==ハイライト== はそのまま使えます"),
      h("li", {}, "同じ名前があるときは「名前 2」にして、上書きしません。元のファイルはそのまま残ります"),
      REDNOTE ? h("li", {}, "取り込むと同時に暗号化します。取り込めたのを確かめてから、元のファイルを消してください") : null,
    ),
    h("div", { class: "inline" }, ...buttons),
    status,
  );
  const m = modal("取り込み", body);
}
