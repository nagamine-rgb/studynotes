// 接続コードの QR コード：PC で表示し、スマホのカメラで読み取る
import qrcode from "qrcode-generator";
import { api, errorText } from "./api";
import { h, toast } from "./dom";

/** QR コードの絵（SVG）。誤り訂正 M・大きさは自動 */
export function qrSvg(text: string): HTMLElement {
  const qr = qrcode(0, "M");
  qr.addData(text, "Byte");
  qr.make();
  const box = h("div", { class: "qr-box", role: "img", "aria-label": "接続コードの QR コード" });
  box.innerHTML = qr.createSvgTag({ cellSize: 4, margin: 4, scalable: true });
  return box;
}

let android: Promise<boolean> | null = null;

/** この端末で QR コードを読み取れるか（Android 版だけ） */
export function canScan(): Promise<boolean> {
  android ??= api.platform().then((p) => p === "android").catch(() => false);
  return android;
}

/** カメラで QR コードを読み取る。やめたときは null */
export async function scanQr(): Promise<string | null> {
  const { scan, Format, checkPermissions, requestPermissions } = await import("@tauri-apps/plugin-barcode-scanner");
  let p = await checkPermissions();
  if (p !== "granted") p = await requestPermissions();
  if (p !== "granted") throw new Error("カメラの使用が許可されていません（設定 → アプリ → 権限 で許可できます）");
  const r = await scan({ formats: [Format.QRCode], windowed: false });
  return r?.content?.trim() || null;
}

/** 「QR コードを読み取る」ボタン（読み取れたら input に入れて onRead を呼ぶ）。Android 以外では何も出さない */
export function scanButton(input: HTMLInputElement | HTMLTextAreaElement, onRead?: () => void): HTMLElement {
  const btn = h("button", { class: "btn big", type: "button", hidden: true }, "QR コードを読み取る");
  void canScan().then((ok) => (btn.hidden = !ok));
  btn.addEventListener("click", async () => {
    try {
      const text = await scanQr();
      if (!text) return;
      input.value = text;
      onRead?.();
    } catch (e) {
      toast(`読み取れませんでした: ${errorText(e)}`, "error");
    }
  });
  return btn;
}
