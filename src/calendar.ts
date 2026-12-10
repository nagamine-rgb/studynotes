// RedNote：エクスプローラー上部の日記カレンダー（日記のある日に下線。押すとその日の日記を開く／作る）
import { h, icon } from "./dom";
import { diaryDateOf, ymd } from "./flavor";
import { vault } from "./vault";

const OPEN_KEY = "rednote.calendarOpen";
const WEEK = ["日", "月", "火", "水", "木", "金", "土"];

export class DiaryCalendar {
  el: HTMLElement;
  private month: Date;
  private title = h("strong", { class: "cal-title" });
  private grid = h("div", { class: "cal-grid", role: "grid" });
  private count = h("div", { class: "cal-count muted" });

  private toggle = h("button", { class: "cal-toggle", type: "button" });

  /** mobile のときは最初は閉じておく（狭い画面でエクスプローラーを押しのけないように） */
  constructor(private host: { open(date: Date, other: boolean): void }, mobile = false) {
    const now = new Date();
    this.month = new Date(now.getFullYear(), now.getMonth(), 1);
    const nav = (d: number, label: string) =>
      h("button", { class: "cal-nav", type: "button", "aria-label": label, title: label, onclick: () => this.shift(d) }, d < 0 ? "‹" : "›");
    this.toggle.append(icon("chevron", 14), this.title);
    this.el = h(
      "section",
      { class: "calendar", "aria-label": "日記カレンダー" },
      h("div", { class: "cal-head" }, this.toggle, h("span", { class: "cal-navs" }, nav(-1, "前の月"), nav(1, "次の月"))),
      this.grid,
      this.count,
    );
    this.toggle.addEventListener("click", () => this.setOpen(!this.open));
    let saved: string | null = null;
    try {
      saved = localStorage.getItem(OPEN_KEY);
    } catch {
      /* 使えなくてもよい */
    }
    this.setOpen(saved === null ? !mobile : saved === "1", false);
    vault.onChange(() => this.render());
    this.render();
  }

  open = true;

  /** カレンダーを開く／閉じる（閉じると月の見出し1行だけ） */
  setOpen(open: boolean, remember = true): void {
    this.open = open;
    this.el.classList.toggle("closed", !open);
    this.toggle.setAttribute("aria-expanded", String(open));
    this.toggle.title = open ? "カレンダーを閉じる" : "カレンダーを開く";
    if (open) {
      // 開いたときは今月を見せる
      const now = new Date();
      this.month = new Date(now.getFullYear(), now.getMonth(), 1);
    }
    this.render();
    if (remember) {
      try {
        localStorage.setItem(OPEN_KEY, open ? "1" : "0");
      } catch {
        /* 使えなくてもよい */
      }
    }
  }

  private shift(d: number): void {
    this.month = new Date(this.month.getFullYear(), this.month.getMonth() + d, 1);
    this.render();
  }

  render(): void {
    const y = this.month.getFullYear();
    const m = this.month.getMonth();
    this.title.textContent = this.open ? `${y}年 ${m + 1}月` : "日記カレンダー";
    const written = new Set<string>();
    for (const p of vault.notes.keys()) {
      const d = diaryDateOf(p);
      if (d) written.add(d);
    }
    const today = ymd(new Date());
    const cells: HTMLElement[] = WEEK.map((w, i) => h("span", { class: `cal-w${i === 0 ? " sun" : i === 6 ? " sat" : ""}` }, w));
    const first = new Date(y, m, 1).getDay();
    for (let i = 0; i < first; i++) cells.push(h("span", {}));
    const days = new Date(y, m + 1, 0).getDate();
    let n = 0;
    for (let d = 1; d <= days; d++) {
      const date = new Date(y, m, d);
      const key = ymd(date);
      const has = written.has(key);
      if (has) n++;
      const b = h(
        "button",
        {
          type: "button",
          class: `cal-day${has ? " has" : ""}${key === today ? " today" : ""}`,
          title: has ? `${key} の日記を開く（Ctrl+クリックで反対側）` : `${key} の日記を書く`,
          "data-date": key,
        },
        String(d),
      );
      b.addEventListener("click", (e) => this.host.open(date, e.ctrlKey || e.metaKey));
      cells.push(b);
    }
    this.grid.replaceChildren(...cells);
    this.count.textContent = n ? `下線＝日記あり（この月 ${n}日分）` : "日付を押すと、その日の日記を書けます";
  }
}
