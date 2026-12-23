"""圖形介面版（Tkinter 深色現代介面，繁中）。Windows 上雙擊 start-gui.bat 或 python gui.py。"""
import queue
import threading
import tkinter as tk
from pathlib import Path
from tkinter import filedialog, messagebox, ttk

from core import Settings, run

BG = "#161111"
CARD = "#201919"
CARD2 = "#2a2020"
LINE = "#3d2c2c"
TEXT = "#f2f2f8"
MUTED = "#9a9ab4"
RED = "#e62117"
VIOLET = "#c62828"
GREEN = "#34d399"
FONT = "Microsoft JhengHei"


class App(tk.Tk):
    def __init__(self):
        super().__init__()
        self.title("YouTube 歌單下載（多歌單多線程）")
        self.geometry("920x1040")
        self.minsize(760, 600)
        self.configure(bg=BG)
        self.events: queue.Queue = queue.Queue()
        self.cancel = threading.Event()
        self.active: dict[str, dict] = {}
        self.done_count = 0
        self.total_count = 0
        self._style()
        self._build()
        self.after(100, self._poll)

    def _style(self):
        st = ttk.Style(self)
        st.theme_use("clam")
        st.configure(".", background=BG, foreground=TEXT, font=(FONT, 11))
        st.configure("TFrame", background=BG)
        st.configure("Card.TFrame", background=CARD, relief="flat")
        st.configure("TLabel", background=BG, foreground=TEXT)
        st.configure("Card.TLabel", background=CARD, foreground=TEXT)
        st.configure("Muted.TLabel", background=CARD, foreground=MUTED,
                     font=(FONT, 10))
        st.configure("Title.TLabel", background=BG, foreground="#ff2a1f",
                     font=(FONT, 20, "bold"))
        st.configure("Sub.TLabel", background=BG, foreground=MUTED,
                     font=(FONT, 11))
        st.configure("H2.TLabel", background=CARD, foreground=TEXT,
                     font=(FONT, 12, "bold"))
        st.configure("TEntry", fieldbackground="#12121c", foreground=TEXT,
                     bordercolor=LINE, insertcolor=TEXT, padding=7)
        st.configure("TCombobox", fieldbackground="#12121c", foreground=TEXT,
                     bordercolor=LINE, arrowcolor=TEXT, padding=6)
        st.map("TCombobox", fieldbackground=[("readonly", "#12121c")],
               foreground=[("readonly", TEXT)])
        st.configure("TSpinbox", fieldbackground="#12121c", foreground=TEXT,
                     bordercolor=LINE, arrowcolor=TEXT, padding=6)
        st.configure("Ghost.TButton", background=CARD2, foreground=TEXT,
                     bordercolor=LINE, padding=(16, 9), font=(FONT, 11))
        st.map("Ghost.TButton", background=[("active", "#2c2c44")])
        st.configure("Start.TButton", background=RED, foreground="#ffffff",
                     borderwidth=0, padding=(20, 13),
                     font=(FONT, 14, "bold"))
        st.map("Start.TButton", background=[("active", "#e02e42"),
                                            ("disabled", "#5a2a33")])
        st.configure("Stop.TButton", background="#3a1620", foreground="#fca5a5",
                     bordercolor="#7f1d2d", padding=(22, 13),
                     font=(FONT, 12, "bold"))
        st.map("Stop.TButton", background=[("active", "#4a1c29"),
                                           ("disabled", "#241318")])
        st.configure("Bar.Horizontal.TProgressbar", troughcolor="#12121c",
                     background=VIOLET, bordercolor=LINE, thickness=14)

    def _card(self, parent, title, hint="", expand=False):
        outer = tk.Frame(parent, bg=LINE)
        outer.pack(fill="both" if expand else "x", expand=expand, padx=18, pady=(0, 12))
        card = tk.Frame(outer, bg=CARD)
        card.pack(fill="both", expand=True, padx=1, pady=1)
        head = tk.Frame(card, bg=CARD)
        head.pack(fill="x", padx=16, pady=(13, 8))
        tk.Label(head, text="▦", bg="#2a2145", fg="#c4b5fd",
                 font=(FONT, 12), width=3).pack(side="left")
        tk.Label(head, text=title, bg=CARD, fg=TEXT,
                 font=(FONT, 12, "bold")).pack(side="left", padx=(9, 0))
        if hint:
            tk.Label(head, text=hint, bg=CARD, fg=MUTED,
                     font=(FONT, 10)).pack(side="left", padx=(8, 0))
        body = tk.Frame(card, bg=CARD)
        body.pack(fill="both", expand=True, padx=16, pady=(0, 15))
        return body

    def _build(self):
        head = tk.Frame(self, bg=BG)
        head.pack(fill="x", padx=18, pady=(18, 14))
        tk.Label(head, text="▶", bg=RED, fg="#ffffff",
                 font=(FONT, 20, "bold"), width=3, height=2).pack(side="left")
        titles = tk.Frame(head, bg=BG)
        titles.pack(side="left", padx=(14, 0))
        ttk.Label(titles, text="YouTube 歌單下載", style="Title.TLabel").pack(anchor="w")
        ttk.Label(titles, text="多歌單同時下載・自動重試・斷點續傳・跳過已下載",
                  style="Sub.TLabel").pack(anchor="w", pady=(3, 0))
        tk.Label(head, text="核心 yt-dlp", bg=CARD2, fg=GREEN,
                 font=(FONT, 10), padx=11, pady=5).pack(side="right")

        tabs = tk.Frame(self, bg=BG)
        tabs.pack(fill="x", padx=18, pady=(0, 12))
        for label, active in [("搜尋", False), ("列表", False), ("批量下載", True)]:
            tk.Label(tabs, text=label, bg=BG,
                     fg="#ff2a1f" if active else "#d8c8c8",
                     font=(FONT, 13, "bold" if active else "normal")).pack(
                side="left", padx=(0, 22))
        body1 = self._card(self, "歌單網址", "一行一個，可貼多個歌單同時下載")
        self.urls = tk.Text(body1, height=3, font=(FONT, 11), bg="#12121c",
                            fg=TEXT, insertbackground=TEXT, relief="flat",
                            highlightthickness=1, highlightbackground=LINE,
                            highlightcolor=VIOLET, padx=11, pady=9)
        self.urls.pack(fill="x")

        body2 = self._card(self, "下載設定")
        ttk.Label(body2, text="存檔資料夾", style="Muted.TLabel").pack(anchor="w")
        row = tk.Frame(body2, bg=CARD)
        row.pack(fill="x", pady=(5, 12))
        self.out_var = tk.StringVar(
            value=str(Path.home() / "Music" / "YouTube下載"))
        ttk.Entry(row, textvariable=self.out_var).pack(
            side="left", fill="x", expand=True)
        ttk.Button(row, text="瀏覽", style="Ghost.TButton",
                   command=self._browse).pack(side="left", padx=(10, 0))

        row2 = tk.Frame(body2, bg=CARD)
        row2.pack(fill="x")
        for label, widget in ():
            pass
        ttk.Label(row2, text="音訊格式", style="Muted.TLabel").grid(
            row=0, column=0, sticky="w")
        ttk.Label(row2, text="同時歌單", style="Muted.TLabel").grid(
            row=0, column=1, sticky="w", padx=(24, 0))
        ttk.Label(row2, text="同時下載（首）", style="Muted.TLabel").grid(
            row=0, column=2, sticky="w", padx=(24, 0))
        self.fmt_var = tk.StringVar(value="mp3")
        ttk.Combobox(row2, textvariable=self.fmt_var, width=12, state="readonly",
                     values=["mp3", "m4a", "opus", "best"]).grid(
            row=1, column=0, pady=(5, 0))
        self.pl_var = tk.IntVar(value=3)
        ttk.Spinbox(row2, from_=1, to=10, width=7,
                    textvariable=self.pl_var).grid(
            row=1, column=1, pady=(5, 0), padx=(24, 0))
        self.vid_var = tk.IntVar(value=4)
        ttk.Spinbox(row2, from_=1, to=16, width=7,
                    textvariable=self.vid_var).grid(
            row=1, column=2, pady=(5, 0), padx=(24, 0))
        ttk.Label(body2, text="⚠ 並行開太高容易被 YouTube 限流（403），"
                              "同時下載 4 首是平衡點。重跑會自動跳過已下載。",
                  style="Muted.TLabel").pack(anchor="w", pady=(12, 0))

        actions = tk.Frame(self, bg=BG)
        actions.pack(fill="x", padx=18, pady=(2, 12))
        self.start_btn = ttk.Button(actions, text="⬇  開始下載",
                                    style="Start.TButton", command=self._start)
        self.start_btn.pack(side="left", fill="x", expand=True)
        self.stop_btn = ttk.Button(actions, text="停止", style="Stop.TButton",
                                   command=self._stop, state="disabled")
        self.stop_btn.pack(side="left", padx=(12, 0))

        stats = tk.Frame(self, bg=BG)
        stats.pack(fill="x", padx=18, pady=(0, 10))
        self.stat_vars = {}
        for i, (key, label, color) in enumerate([
                ("done", "完成", GREEN), ("skipped", "跳過已下載", "#60a5fa"),
                ("failed", "失敗", RED), ("total", "總共", "#c4b5fd")]):
            cell = tk.Frame(stats, bg=CARD, highlightthickness=1,
                            highlightbackground=LINE)
            cell.grid(row=0, column=i, sticky="ew",
                      padx=(0 if i == 0 else 6, 0 if i == 3 else 6))
            stats.columnconfigure(i, weight=1)
            var = tk.StringVar(value="0")
            self.stat_vars[key] = var
            tk.Label(cell, textvariable=var, bg=CARD, fg=color,
                     font=(FONT, 22, "bold")).pack(pady=(9, 0))
            tk.Label(cell, text=label, bg=CARD, fg=MUTED,
                     font=(FONT, 10)).pack(pady=(0, 9))

        self.bar = ttk.Progressbar(self, mode="determinate",
                                   style="Bar.Horizontal.TProgressbar")
        self.bar.pack(fill="x", padx=18)
        self.status = tk.Label(self, text="尚未開始", bg=BG, fg=MUTED,
                               font=(FONT, 10))
        self.status.pack(anchor="e", padx=18, pady=(5, 10))

        body3 = self._card(self, "紀錄", expand=True)
        self.log = tk.Text(body3, height=7, font=(FONT, 10), bg="#0b0b12",
                           fg=TEXT, relief="flat", highlightthickness=1,
                           highlightbackground=LINE, padx=12, pady=10,
                           state="disabled")
        self.log.pack(fill="both", expand=True)
        bottom = tk.Frame(self, bg=BG)
        bottom.pack(fill="x", padx=18, pady=(0, 14))
        for label in ["⚙ 設定"]:
            tk.Label(bottom, text=label, bg=RED, fg="#ffffff",
                     font=(FONT, 11, "bold"), padx=16, pady=7).pack(side="left")
        tk.Label(bottom, text="⌂ 首頁", bg=RED, fg="#ffffff",
                 font=(FONT, 11, "bold"), padx=16, pady=7).pack(side="left", padx=(140, 0))
        for label in ["＋ 關於", "? 幫助"]:
            tk.Label(bottom, text=label, bg=RED, fg="#ffffff",
                     font=(FONT, 11, "bold"), padx=16, pady=7).pack(side="right", padx=(10, 0))
        for tag, color in [("ok", GREEN), ("skip", "#60a5fa"),
                           ("err", "#f87171"), ("retry", "#fbbf24"),
                           ("info", "#c4b5fd")]:
            self.log.tag_configure(tag, foreground=color)

    def _browse(self):
        d = filedialog.askdirectory()
        if d:
            self.out_var.set(d)

    def _log(self, msg: str, tag: str = ""):
        self.log.configure(state="normal")
        self.log.insert("end", msg + "\n", tag)
        self.log.see("end")
        self.log.configure(state="disabled")

    def _set_stats(self, done, skipped, failed, total):
        self.stat_vars["done"].set(str(done))
        self.stat_vars["skipped"].set(str(skipped))
        self.stat_vars["failed"].set(str(failed))
        self.stat_vars["total"].set(str(total))
        fin = done + skipped + failed
        self.bar["maximum"] = max(1, total)
        self.bar["value"] = fin
        pct = round(fin / total * 100) if total else 0
        self.status.configure(
            text=f"進度 {fin} / {total}（{pct}%）" if total else "尚未開始")

    def _start(self):
        urls = [u.strip() for u in self.urls.get("1.0", "end").splitlines()
                if u.strip()]
        if not urls:
            messagebox.showwarning("沒有網址", "請先貼上至少一個歌單網址")
            return
        self.cancel = threading.Event()
        self.active.clear()
        self.done_count = self.total_count = 0
        self._set_stats(0, 0, 0, 0)
        self.start_btn.configure(state="disabled")
        self.stop_btn.configure(state="normal")
        self._log("展開歌單中…", "info")
        s = Settings(output_dir=Path(self.out_var.get()),
                     audio_format=self.fmt_var.get(),
                     parallel_playlists=self.pl_var.get(),
                     parallel_videos=self.vid_var.get())
        threading.Thread(target=self._worker, args=(urls, s),
                         daemon=True).start()

    def _worker(self, urls, s):
        try:
            run(urls, s, lambda k, d: self.events.put((k, d)), self.cancel)
        except Exception as e:  # noqa: BLE001
            self.events.put(("fatal", {"error": str(e)}))

    def _stop(self):
        self.cancel.set()
        self._log("停止中…（目前下載會中斷，已完成的保留）", "retry")

    def _poll(self):
        try:
            while True:
                kind, data = self.events.get_nowait()
                self._handle(kind, data)
        except queue.Empty:
            pass
        self.after(100, self._poll)

    def _handle(self, kind, data):
        if kind == "playlist_ready":
            self._log(f"歌單「{data['title']}」共 {data['count']} 首", "info")
        elif kind == "playlist_failed":
            self._log(f"✗ 歌單解析失敗 {data['url']}：{data['error']}", "err")
        elif kind == "expanded":
            self.total_count = data["total"]
            self._set_stats(0, 0, 0, self.total_count)
            self._log(f"總共 {self.total_count} 首，開始下載", "info")
        elif kind == "progress":
            self.active[data["job"].video_id] = data
            speed = sum(d["speed"] for d in self.active.values()) / 1048576
            self.status.configure(
                text=f"下載中 {len(self.active)} 首｜總速 {speed:.2f} MiB/s｜"
                     f"完成 {self.done_count}/{self.total_count}")
        elif kind in ("done", "skipped", "failed"):
            self.active.pop(data["job"].video_id, None)
            self.done_count += 1
            self.bar["value"] = self.done_count
            label = {"done": "✓", "skipped": "↷ 已下載跳過",
                     "failed": "✗"}[kind]
            tag = {"done": "ok", "skipped": "skip", "failed": "err"}[kind]
            extra = f"：{data['error']}" if kind == "failed" else ""
            self._log(f"{label} {data['job'].title}{extra}", tag)
        elif kind == "retry":
            self._log(f"⟳ {data['job'].title}，{data['wait']} 秒後重試", "retry")
        elif kind == "finished":
            st = data["stats"]
            self._set_stats(st.done, st.skipped, st.failed, st.total)
            self._log(f"全部結束：完成 {st.done}、跳過 {st.skipped}、"
                      f"失敗 {st.failed}", "info")
            self.start_btn.configure(state="normal")
            self.stop_btn.configure(state="disabled")
        elif kind == "fatal":
            self._log(f"✗ {data['error']}", "err")
            self.start_btn.configure(state="normal")
            self.stop_btn.configure(state="disabled")


if __name__ == "__main__":
    App().mainloop()
