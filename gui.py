"""圖形介面版（Tkinter 深色現代介面，繁中，真分頁）。

分頁：頂部頁籤「搜尋／列表／批量下載」，底部紅色按鈕列
「設定／首頁／幫助／關於」（首頁＝批量下載頁），同一時間只顯示一頁。
Windows 上雙擊 start-gui.bat 或 python gui.py。
"""
import queue
import threading
import tkinter as tk
from pathlib import Path
from tkinter import filedialog, messagebox, ttk

from core import Settings, check_update, expand_playlist, run

BG = "#161111"
CARD = "#201919"
CARD2 = "#2a2020"
LINE = "#3d2c2c"
TEXT = "#f2f2f8"
MUTED = "#9a9ab4"
RED = "#e62117"
RED_DARK = "#8f130d"
VIOLET = "#c62828"
GREEN = "#34d399"
FONT = "Microsoft JhengHei"

# 頁面代號：search 搜尋 / list 列表 / batch 批量下載（首頁）
#           settings 設定 / help 幫助 / about 關於
TOP_TABS = [("search", "搜尋"), ("list", "列表"), ("batch", "批量下載")]
BOTTOM_BTNS = [("settings", "⚙ 設定"), ("batch", "⌂ 首頁"),
               ("help", "？ 幫助"), ("about", "＋ 關於")]


class App(tk.Tk):
    def __init__(self):
        super().__init__()
        self.title("YouTube 歌單下載（多歌單多線程）")
        self.geometry("920x940")
        self.minsize(760, 620)
        self.configure(bg=BG)
        self.events: queue.Queue = queue.Queue()
        self.cancel = threading.Event()
        self.active: dict[str, dict] = {}
        self.active_rows: dict[str, dict] = {}
        self.counts = {"done": 0, "skipped": 0, "failed": 0, "total": 0}
        self.current_page = "batch"
        self.parsed_url = ""
        self._style()
        self._build()
        self.show_page("batch")
        self.after(100, self._poll)

    # ---------- 樣式 ----------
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
        st.configure("Song.Horizontal.TProgressbar", troughcolor="#12121c",
                     background=RED, bordercolor=LINE, thickness=8)

    def _card(self, parent, title, hint="", expand=False):
        outer = tk.Frame(parent, bg=LINE)
        outer.pack(fill="both" if expand else "x", expand=expand,
                   padx=18, pady=(0, 12))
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

    # ---------- 版面 ----------
    def _build(self):
        # 設定變數先建好，各頁共用
        self.out_var = tk.StringVar(
            value=str(Path.home() / "Music" / "YouTube下載"))
        self.fmt_var = tk.StringVar(value="m4a")
        self.pl_var = tk.IntVar(value=3)
        self.vid_var = tk.IntVar(value=4)
        for var in (self.out_var, self.fmt_var, self.pl_var, self.vid_var):
            var.trace_add("write", lambda *_: self._refresh_summary())

        head = tk.Frame(self, bg=BG)
        head.pack(fill="x", padx=18, pady=(18, 14))
        tk.Label(head, text="▶", bg=RED, fg="#ffffff",
                 font=(FONT, 20, "bold"), width=3, height=2).pack(side="left")
        titles = tk.Frame(head, bg=BG)
        titles.pack(side="left", padx=(14, 0))
        ttk.Label(titles, text="YouTube 歌單下載",
                  style="Title.TLabel").pack(anchor="w")
        ttk.Label(titles, text="多歌單同時下載・自動重試・斷點續傳・跳過已下載",
                  style="Sub.TLabel").pack(anchor="w", pady=(3, 0))
        tk.Label(head, text="核心 yt-dlp", bg=CARD2, fg=GREEN,
                 font=(FONT, 10), padx=11, pady=5).pack(side="right")

        # 頂部頁籤（可點切換）
        tabs = tk.Frame(self, bg=BG)
        tabs.pack(fill="x", padx=18, pady=(0, 12))
        self.tab_labels = {}
        for page, label in TOP_TABS:
            lbl = tk.Label(tabs, text=label, bg=BG, fg="#d8c8c8",
                           font=(FONT, 13), cursor="hand2", padx=2, pady=2)
            lbl.pack(side="left", padx=(0, 22))
            lbl.bind("<Button-1>", lambda _e, p=page: self.show_page(p))
            self.tab_labels[page] = lbl

        # 底部紅色按鈕列先 pack side=bottom，確保不被頁面內容擠出視窗
        bottom = tk.Frame(self, bg=BG)
        bottom.pack(side="bottom", fill="x", padx=18, pady=(2, 14))

        # 頁面容器：六頁疊在同一格，show_page 只 raise 一頁
        container = tk.Frame(self, bg=BG)
        container.pack(fill="both", expand=True)
        container.rowconfigure(0, weight=1)
        container.columnconfigure(0, weight=1)
        self.pages = {}
        for name in ("search", "list", "batch", "settings", "help", "about"):
            page = tk.Frame(container, bg=BG)
            page.grid(row=0, column=0, sticky="nsew")
            self.pages[name] = page
        self._build_search(self.pages["search"])
        self._build_list(self.pages["list"])
        self._build_batch(self.pages["batch"])
        self._build_settings(self.pages["settings"])
        self._build_help(self.pages["help"])
        self._build_about(self.pages["about"])

        # 底部紅色按鈕（可點切換）
        self.bottom_btns = {}
        for i, (page, label) in enumerate(BOTTOM_BTNS):
            btn = tk.Button(bottom, text=label, bg=RED, fg="#ffffff",
                            activebackground=RED_DARK, activeforeground="#ffffff",
                            font=(FONT, 11, "bold"), relief="flat", bd=0,
                            highlightthickness=0,
                            padx=16, pady=7, cursor="hand2",
                            command=lambda p=page: self.show_page(p))
            btn.pack(side="left", padx=(0 if i == 0 else 10, 0))
            self.bottom_btns.setdefault(page, []).append(btn)

    def show_page(self, name):
        """切換分頁：只顯示一頁，更新頁籤與底部按鈕的 active 樣式。"""
        self.current_page = name
        self.pages[name].tkraise()
        for page, lbl in self.tab_labels.items():
            if page == name:
                lbl.configure(fg="#ff2a1f", font=(FONT, 13, "bold"))
            else:
                lbl.configure(fg="#d8c8c8", font=(FONT, 13))
        for page, btns in self.bottom_btns.items():
            for btn in btns:
                btn.configure(bg=RED_DARK if page == name else RED)
        if name == "batch":
            self._refresh_summary()

    # ---------- 批量下載頁（首頁） ----------
    def _build_batch(self, page):
        body = self._card(page, "歌單網址", "一行一個，可貼多個歌單同時下載",
                          expand=True)
        self.urls = tk.Text(body, height=10, font=(FONT, 12), bg="#12121c",
                            fg=TEXT, insertbackground=TEXT, relief="flat",
                            highlightthickness=1, highlightbackground=LINE,
                            highlightcolor=VIOLET, padx=11, pady=9)
        self.urls.pack(fill="both", expand=True)
        self.summary = tk.Label(page, text="", bg=BG, fg=MUTED,
                                font=(FONT, 10), wraplength=860,
                                justify="left")
        self.summary.pack(anchor="w", padx=18, pady=(0, 10))
        actions = tk.Frame(page, bg=BG)
        actions.pack(fill="x", padx=18, pady=(0, 12))
        self.start_btn = ttk.Button(actions, text="⬇  開始下載",
                                    style="Start.TButton", command=self._start)
        self.start_btn.pack(side="left", fill="x", expand=True)
        self.stop_btn = ttk.Button(actions, text="停止", style="Stop.TButton",
                                   command=self._stop, state="disabled")
        self.stop_btn.pack(side="left", padx=(12, 0))
        self._refresh_summary()

    def _refresh_summary(self):
        if not hasattr(self, "summary"):
            return
        try:
            pl, vid = self.pl_var.get(), self.vid_var.get()
        except tk.TclError:
            pl = vid = "?"
        self.summary.configure(
            text=f"格式 {self.fmt_var.get()}｜同時歌單 {pl}｜同時下載 {vid} 首"
                 f"｜存檔資料夾：{self.out_var.get()}"
                 f"　（到設定頁修改）")

    # ---------- 列表頁 ----------
    def _build_list(self, page):
        stats = tk.Frame(page, bg=BG)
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

        self.bar = ttk.Progressbar(page, mode="determinate",
                                   style="Bar.Horizontal.TProgressbar")
        self.bar.pack(fill="x", padx=18)
        status_row = tk.Frame(page, bg=BG)
        status_row.pack(fill="x", padx=18, pady=(5, 10))
        self.status = tk.Label(status_row, text="尚未開始", bg=BG, fg=MUTED,
                               font=(FONT, 10))
        self.status.pack(side="left")
        self.stop_btn2 = ttk.Button(status_row, text="停止下載",
                                    style="Stop.TButton", command=self._stop,
                                    state="disabled")
        self.stop_btn2.pack(side="right")

        body_active = self._card(page, "下載中", "每首進度與速度")
        self.active_box = tk.Frame(body_active, bg=CARD)
        self.active_box.pack(fill="x")
        self.active_empty = tk.Label(self.active_box, text="目前沒有下載中的歌曲",
                                     bg=CARD, fg=MUTED, font=(FONT, 10))
        self.active_empty.pack(anchor="w", pady=4)

        body_log = self._card(page, "紀錄", expand=True)
        self.log = tk.Text(body_log, height=7, font=(FONT, 10), bg="#0b0b12",
                           fg=TEXT, relief="flat", highlightthickness=1,
                           highlightbackground=LINE, padx=12, pady=10,
                           state="disabled")
        self.log.pack(fill="both", expand=True)
        for tag, color in [("ok", GREEN), ("skip", "#60a5fa"),
                           ("err", "#f87171"), ("retry", "#fbbf24"),
                           ("info", "#c4b5fd")]:
            self.log.tag_configure(tag, foreground=color)

    def _render_active(self, data):
        """用 progress 事件資料渲染/更新一首下載中歌曲。"""
        job = data["job"]
        row = self.active_rows.get(job.video_id)
        if row is None:
            self.active_empty.pack_forget()
            frame = tk.Frame(self.active_box, bg=CARD)
            frame.pack(fill="x", pady=(0, 8))
            top = tk.Frame(frame, bg=CARD)
            top.pack(fill="x")
            name = tk.Label(top, text=f"♪ {job.title}", bg=CARD, fg=TEXT,
                            font=(FONT, 11), anchor="w")
            name.pack(side="left", fill="x", expand=True)
            pct = tk.Label(top, text="", bg=CARD, fg=MUTED, font=(FONT, 10))
            pct.pack(side="right")
            bar = ttk.Progressbar(frame, mode="determinate", maximum=100,
                                  style="Song.Horizontal.TProgressbar")
            bar.pack(fill="x", pady=(3, 0))
            row = {"frame": frame, "pct": pct, "bar": bar}
            self.active_rows[job.video_id] = row
        total = data.get("total") or 0
        pct = min(100.0, data.get("downloaded", 0) / total * 100) if total else 0
        speed = data.get("speed") or 0
        spd = f"｜{speed / 1048576:.2f} MiB/s" if speed else ""
        row["pct"].configure(text=f"{pct:.0f}%{spd}")
        row["bar"]["value"] = pct

    def _remove_active(self, video_id):
        self.active.pop(video_id, None)
        row = self.active_rows.pop(video_id, None)
        if row:
            row["frame"].destroy()
        if not self.active_rows:
            self.active_empty.pack(anchor="w", pady=4)

    def _clear_active(self):
        for video_id in list(self.active_rows):
            self._remove_active(video_id)
        self.active.clear()

    # ---------- 搜尋頁 ----------
    def _build_search(self, page):
        body = self._card(page, "解析預覽", "貼單一歌單或單支影片網址，先看內容再下載")
        row = tk.Frame(body, bg=CARD)
        row.pack(fill="x")
        self.search_var = tk.StringVar()
        entry = ttk.Entry(row, textvariable=self.search_var)
        entry.pack(side="left", fill="x", expand=True)
        entry.bind("<Return>", lambda _e: self._search())
        self.search_btn = ttk.Button(row, text="解析預覽",
                                     style="Start.TButton",
                                     command=self._search)
        self.search_btn.pack(side="left", padx=(10, 0))
        self.search_status = tk.Label(body, text="尚未解析", bg=CARD,
                                      fg=MUTED, font=(FONT, 10),
                                      wraplength=820, justify="left")
        self.search_status.pack(anchor="w", pady=(10, 0))

        body2 = self._card(page, "預覽結果", expand=True)
        self.preview = tk.Text(body2, height=12, font=(FONT, 11),
                               bg="#0b0b12", fg=TEXT, relief="flat",
                               highlightthickness=1,
                               highlightbackground=LINE, padx=12, pady=10,
                               state="disabled")
        self.preview.pack(fill="both", expand=True)
        self.add_btn = ttk.Button(page, text="加入批量下載",
                                  style="Start.TButton",
                                  command=self._add_to_batch, state="disabled")
        self.add_btn.pack(fill="x", padx=18, pady=(0, 12))

    def _search(self):
        url = self.search_var.get().strip()
        if not url:
            messagebox.showwarning("沒有網址", "請先貼上歌單或影片網址")
            return
        self.parsed_url = ""
        self.add_btn.configure(state="disabled")
        self.search_btn.configure(state="disabled")
        self.search_status.configure(text="解析中…（背景執行，請稍候）",
                                     fg=MUTED)
        self._set_preview("")
        s = self._settings()
        threading.Thread(target=self._search_worker, args=(url, s),
                         daemon=True).start()

    def _search_worker(self, url, s):
        try:
            title, videos = expand_playlist(url, s)
            self.events.put(("search_done",
                             {"url": url, "title": title, "videos": videos}))
        except Exception as e:  # noqa: BLE001 - 顯示給使用者
            self.events.put(("search_failed",
                             {"url": url, "error": str(e)[:300]}))

    def _set_preview(self, text):
        self.preview.configure(state="normal")
        self.preview.delete("1.0", "end")
        if text:
            self.preview.insert("1.0", text)
        self.preview.configure(state="disabled")

    def _show_search_result(self, url, title, videos):
        self.parsed_url = url
        self.search_status.configure(
            text=f"歌單「{title}」共 {len(videos)} 首"
                 + ("（僅顯示前 50 首）" if len(videos) > 50 else ""),
            fg=GREEN)
        lines = [f"{i:3d}. {v.get('title') or v.get('id') or '（無標題）'}"
                 for i, v in enumerate(videos[:50], 1)]
        self._set_preview("\n".join(lines) or "（沒有可下載的影片）")
        self.add_btn.configure(
            state="normal" if videos else "disabled")

    def _add_to_batch(self):
        if not self.parsed_url:
            return
        existing = self.urls.get("1.0", "end").strip()
        self.urls.insert("end", ("\n" if existing else "")
                         + self.parsed_url + "\n")
        self.show_page("batch")

    # ---------- 設定頁 ----------
    def _build_settings(self, page):
        body = self._card(page, "下載設定")
        ttk.Label(body, text="存檔資料夾", style="Muted.TLabel").pack(anchor="w")
        row = tk.Frame(body, bg=CARD)
        row.pack(fill="x", pady=(5, 12))
        ttk.Entry(row, textvariable=self.out_var).pack(
            side="left", fill="x", expand=True)
        ttk.Button(row, text="瀏覽", style="Ghost.TButton",
                   command=self._browse).pack(side="left", padx=(10, 0))

        row2 = tk.Frame(body, bg=CARD)
        row2.pack(fill="x")
        ttk.Label(row2, text="音訊格式", style="Muted.TLabel").grid(
            row=0, column=0, sticky="w")
        ttk.Label(row2, text="同時歌單", style="Muted.TLabel").grid(
            row=0, column=1, sticky="w", padx=(24, 0))
        ttk.Label(row2, text="同時下載（首）", style="Muted.TLabel").grid(
            row=0, column=2, sticky="w", padx=(24, 0))
        ttk.Combobox(row2, textvariable=self.fmt_var, width=12,
                     state="readonly",
                     values=["mp3", "m4a", "opus"]).grid(
            row=1, column=0, pady=(5, 0))
        ttk.Spinbox(row2, from_=1, to=10, width=7,
                    textvariable=self.pl_var).grid(
            row=1, column=1, pady=(5, 0), padx=(24, 0))
        ttk.Spinbox(row2, from_=1, to=16, width=7,
                    textvariable=self.vid_var).grid(
            row=1, column=2, pady=(5, 0), padx=(24, 0))
        # 音訊格式對照：音質／檔案大小／相容性＋明確推薦
        fmt_box = tk.Frame(body, bg=CARD2, highlightthickness=1,
                           highlightbackground=LINE)
        fmt_box.pack(fill="x", pady=(14, 0))
        tk.Label(fmt_box, text="音訊格式怎麼選？（音質／檔案大小／相容性）",
                 bg=CARD2, fg="#ff2a1f", font=(FONT, 11, "bold"),
                 anchor="w").pack(fill="x", padx=14, pady=(11, 8))
        fmt_rows = [
            ("opus", "", TEXT,
             "約160k，音質好、檔案小；但部分播放器、車機不支援，"
             "檔案總管可能不顯示資訊欄。適合在意檔案大小的人。"),
            ("m4a（預設）", "★ 推薦：與原版同格式", GREEN,
             "AAC 編碼，音質與檔案大小均衡，編號／標題／演出者／專輯"
             "完整寫入，檔案總管顯示與原版一致。"),
            ("mp3", "★ 推薦：相容／封面優先", GREEN,
             "相容性最好，幾乎所有播放器、車機、音響都能播，"
             "且可內嵌封面與標籤；缺點是需要轉檔，音質略降，"
             "檔案通常比 opus／m4a 大。"),
        ]
        desc_labels = []
        for name, badge, badge_color, desc in fmt_rows:
            row = tk.Frame(fmt_box, bg=CARD2)
            row.pack(fill="x", padx=14, pady=(0, 8))
            name_box = tk.Frame(row, bg=CARD2)
            name_box.pack(side="left", anchor="n")
            tk.Label(name_box, text=name, bg=CARD2, fg=TEXT, width=19,
                     font=(FONT, 11, "bold"), anchor="w",
                     wraplength=165, justify="left").pack(fill="x")
            if badge:
                tk.Label(name_box, text=badge, bg=CARD2, fg=badge_color,
                         width=19, font=(FONT, 10, "bold"), anchor="w",
                         wraplength=165, justify="left").pack(fill="x")
            desc_lbl = tk.Label(row, text=desc, bg=CARD2, fg=MUTED,
                                font=(FONT, 10), anchor="w",
                                wraplength=600, justify="left")
            desc_lbl.pack(side="left", fill="x", expand=True, padx=(10, 0))
            desc_labels.append(desc_lbl)
        conclusion = tk.Label(
            fmt_box,
            text="結論：預設 m4a 與原版同格式；"
                 "要到處都能播、要封面選 mp3。"
                 "opus 省空間但相容性低，m4a 適合 Apple 裝置。",
            bg=CARD2, fg=TEXT, font=(FONT, 10, "bold"),
            anchor="w", wraplength=800, justify="left")
        conclusion.pack(fill="x", padx=14, pady=(2, 12))

        def _fmt_resize(event):
            # 換行寬度跟著視窗走，窄視窗不截斷、寬視窗不拉長版面
            desc_w = max(280, event.width - 215)
            for lbl in desc_labels:
                if int(lbl.cget("wraplength")) != desc_w:
                    lbl.configure(wraplength=desc_w)
            concl_w = max(280, event.width - 28)
            if int(conclusion.cget("wraplength")) != concl_w:
                conclusion.configure(wraplength=concl_w)
        fmt_box.bind("<Configure>", _fmt_resize)

        ttk.Label(body, text="⚠ 並行開太高容易被 YouTube 限流（403），"
                             "同時下載 4 首是平衡點。重跑會自動跳過已下載。",
                  style="Muted.TLabel", wraplength=820,
                  justify="left").pack(anchor="w", pady=(12, 0))
        ttk.Label(body, text="設定修改後下一次下載生效，"
                             "批量下載頁會同步顯示摘要。",
                  style="Muted.TLabel", wraplength=820,
                  justify="left").pack(anchor="w", pady=(8, 0))

    # ---------- 幫助 / 關於 ----------
    def _text_page(self, page, title, lines):
        body = self._card(page, title)
        for line in lines:
            tk.Label(body, text=line, bg=CARD, fg=TEXT, font=(FONT, 11),
                     wraplength=820, justify="left", anchor="w").pack(
                fill="x", pady=(0, 8))

    def _build_help(self, page):
        self._text_page(page, "幫助", [
            "1. 「搜尋」頁：貼單一歌單或單支影片網址，按「解析預覽」先看歌單標題與歌名，確認後按「加入批量下載」。",
            "2. 「批量下載」頁（首頁）：一行貼一個歌單網址，可貼多個同時下載，按大紅色「開始下載」。",
            "3. 開始後自動切到「列表」頁：看完成／跳過／失敗統計、總進度、每首下載進度與紀錄。",
            "4. 「設定」頁：改存檔資料夾、音訊格式（mp3／m4a／opus）、同時歌單與同時下載數。",
            "5. 中斷或重跑會自動跳過已下載（封存檔）、續傳未完成（斷點續傳），失敗會退避重試。",
            "6. 同時下載 4 首是平衡點，開太高容易被 YouTube 限流（403／429）；被限流時程式會拉長等待自動重試。",
            "7. 下載中可按「停止」中斷，已完成的檔案會保留，下次重跑接著下。",
        ])

    def _build_about(self, page):
        self._text_page(page, "關於", [
            "YouTube 歌單下載工具（多歌單多線程）",
            "核心：yt-dlp＋ffmpeg",
            "功能：多歌單同時下載、整首退避重試、斷點續傳、封存跳過已下載、"
            "搜尋頁解析預覽、列表頁即時進度。",
            "格式：mp3／m4a／opus，皆寫入編號／標題／演出者／專輯（原音樂專輯）標籤。",
            "請只下載你有權利保存的內容。",
        ])

    # ---------- 下載流程 ----------
    def _browse(self):
        d = filedialog.askdirectory()
        if d:
            self.out_var.set(d)

    def _settings(self) -> Settings:
        def _int(var, default):
            try:
                return max(1, int(var.get()))
            except (tk.TclError, ValueError):
                return default
        return Settings(output_dir=Path(self.out_var.get()),
                        audio_format=self.fmt_var.get(),
                        parallel_playlists=_int(self.pl_var, 3),
                        parallel_videos=_int(self.vid_var, 4))

    def _log(self, msg: str, tag: str = ""):
        self.log.configure(state="normal")
        self.log.insert("end", msg + "\n", tag)
        self.log.see("end")
        self.log.configure(state="disabled")

    def _set_stats(self, done, skipped, failed, total):
        self.counts = {"done": done, "skipped": skipped,
                       "failed": failed, "total": total}
        for key, var in self.stat_vars.items():
            var.set(str(self.counts[key]))
        fin = done + skipped + failed
        self.bar["maximum"] = max(1, total)
        self.bar["value"] = fin
        pct = round(fin / total * 100) if total else 0
        self.status.configure(
            text=f"進度 {fin} / {total}（{pct}%）" if total else "尚未開始")

    def _set_running(self, running: bool):
        self.start_btn.configure(state="disabled" if running else "normal")
        state = "normal" if running else "disabled"
        self.stop_btn.configure(state=state)
        self.stop_btn2.configure(state=state)

    def _start(self):
        urls = [u.strip() for u in self.urls.get("1.0", "end").splitlines()
                if u.strip()]
        if not urls:
            messagebox.showwarning("沒有網址", "請先貼上至少一個歌單網址")
            return
        self.cancel = threading.Event()
        self._clear_active()
        self._set_stats(0, 0, 0, 0)
        self._set_running(True)
        self._log("展開歌單中…", "info")
        s = self._settings()
        threading.Thread(target=self._worker, args=(urls, s),
                         daemon=True).start()
        self.show_page("list")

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
        if kind == "search_done":
            self.search_btn.configure(state="normal")
            self._show_search_result(data["url"], data["title"],
                                     data["videos"])
        elif kind == "search_failed":
            self.search_btn.configure(state="normal")
            self.parsed_url = ""
            self.add_btn.configure(state="disabled")
            self.search_status.configure(
                text=f"✗ 解析失敗：{data['error']}", fg="#f87171")
            self._set_preview("")
        elif kind == "playlist_ready":
            self._log(f"歌單「{data['title']}」共 {data['count']} 首", "info")
        elif kind == "playlist_failed":
            self._log(f"✗ 歌單解析失敗 {data['url']}：{data['error']}", "err")
        elif kind == "expanded":
            c = self.counts
            self._set_stats(c["done"], c["skipped"], c["failed"],
                            data["total"])
            self._log(f"總共 {data['total']} 首，開始下載", "info")
        elif kind == "progress":
            self.active[data["job"].video_id] = data
            self._render_active(data)
            speed = sum(d["speed"] for d in self.active.values()) / 1048576
            fin = (self.counts["done"] + self.counts["skipped"]
                   + self.counts["failed"])
            self.status.configure(
                text=f"下載中 {len(self.active)} 首｜總速 {speed:.2f} MiB/s｜"
                     f"完成 {fin}/{self.counts['total']}")
        elif kind in ("done", "skipped", "failed"):
            self._remove_active(data["job"].video_id)
            c = dict(self.counts)
            c[kind] += 1
            self._set_stats(c["done"], c["skipped"], c["failed"], c["total"])
            label = {"done": "✓", "skipped": "↷ 已下載跳過",
                     "failed": "✗"}[kind]
            tag = {"done": "ok", "skipped": "skip", "failed": "err"}[kind]
            extra = f"：{data['error']}" if kind == "failed" else ""
            self._log(f"{label} {data['job'].title}{extra}", tag)
        elif kind == "retry":
            self._log(f"⟳ {data['job'].title}，{data['wait']} 秒後重試", "retry")
        elif kind == "finished":
            st = data["stats"]
            self._clear_active()
            self._set_stats(st.done, st.skipped, st.failed, st.total)
            self._log(f"全部結束：完成 {st.done}、跳過 {st.skipped}、"
                      f"失敗 {st.failed}", "info")
            self._set_running(False)
        elif kind == "fatal":
            self._log(f"✗ {data['error']}", "err")
            self._set_running(False)


if __name__ == "__main__":
    app = App()
    def _upd():
        u = check_update()
        if u:
            app.after(0, lambda: messagebox.showinfo(
                "有新版", f"新版 v{u[0]} 已發布：\n{u[1]}\n\n請自行下載更新，程式不會自動下載執行。"))
    threading.Thread(target=_upd, daemon=True).start()
    app.mainloop()
