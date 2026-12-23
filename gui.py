"""圖形介面版（Tkinter，繁中）。Windows 上雙擊 啟動.bat 或 python gui.py。"""
import queue
import threading
import tkinter as tk
from pathlib import Path
from tkinter import filedialog, messagebox, ttk

from core import Settings, run


class App(tk.Tk):
    def __init__(self):
        super().__init__()
        self.title("YouTube 歌單下載（多歌單多線程）")
        self.geometry("860x620")
        self.minsize(720, 500)
        self.events: queue.Queue = queue.Queue()
        self.cancel = threading.Event()
        self.active: dict[str, dict] = {}
        self.done_count = 0
        self.total_count = 0
        self._build()
        self.after(100, self._poll)

    def _build(self):
        pad = {"padx": 10, "pady": 6}
        ttk.Label(self, text="歌單網址（一行一個，可貼多個歌單同時下載）").pack(
            anchor="w", **pad)
        self.urls = tk.Text(self, height=5, font=("Microsoft JhengHei", 11))
        self.urls.pack(fill="x", padx=10)

        row = ttk.Frame(self)
        row.pack(fill="x", **pad)
        ttk.Label(row, text="存檔資料夾").pack(side="left")
        self.out_var = tk.StringVar(
            value=str(Path.home() / "Music" / "YouTube下載"))
        ttk.Entry(row, textvariable=self.out_var, width=44).pack(
            side="left", padx=6)
        ttk.Button(row, text="瀏覽", command=self._browse).pack(side="left")

        row2 = ttk.Frame(self)
        row2.pack(fill="x", **pad)
        ttk.Label(row2, text="格式").pack(side="left")
        self.fmt_var = tk.StringVar(value="mp3")
        ttk.Combobox(row2, textvariable=self.fmt_var, width=8, state="readonly",
                     values=["mp3", "m4a", "opus", "best"]).pack(side="left", padx=6)
        ttk.Label(row2, text="同時歌單").pack(side="left", padx=(12, 0))
        self.pl_var = tk.IntVar(value=3)
        ttk.Spinbox(row2, from_=1, to=10, width=4,
                    textvariable=self.pl_var).pack(side="left", padx=6)
        ttk.Label(row2, text="同時下載").pack(side="left", padx=(12, 0))
        self.vid_var = tk.IntVar(value=4)
        ttk.Spinbox(row2, from_=1, to=16, width=4,
                    textvariable=self.vid_var).pack(side="left", padx=6)
        self.start_btn = ttk.Button(row2, text="開始下載", command=self._start)
        self.start_btn.pack(side="right")
        self.stop_btn = ttk.Button(row2, text="停止", command=self._stop,
                                   state="disabled")
        self.stop_btn.pack(side="right", padx=6)

        self.status = ttk.Label(self, text="待機中", font=("Microsoft JhengHei", 11))
        self.status.pack(anchor="w", **pad)
        self.bar = ttk.Progressbar(self, mode="determinate")
        self.bar.pack(fill="x", padx=10)

        ttk.Label(self, text="紀錄").pack(anchor="w", **pad)
        self.log = tk.Text(self, height=16, font=("Microsoft JhengHei", 10),
                           state="disabled")
        self.log.pack(fill="both", expand=True, padx=10, pady=(0, 10))

    def _browse(self):
        d = filedialog.askdirectory()
        if d:
            self.out_var.set(d)

    def _log(self, msg: str):
        self.log.configure(state="normal")
        self.log.insert("end", msg + "\n")
        self.log.see("end")
        self.log.configure(state="disabled")

    def _start(self):
        urls = [u.strip() for u in self.urls.get("1.0", "end").splitlines()
                if u.strip()]
        if not urls:
            messagebox.showwarning("沒有網址", "請先貼上至少一個歌單網址")
            return
        self.cancel = threading.Event()
        self.active.clear()
        self.done_count = self.total_count = 0
        self.bar["value"] = 0
        self.start_btn.configure(state="disabled")
        self.stop_btn.configure(state="normal")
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
        self._log("停止中…（目前下載會中斷，已完成的保留）")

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
            self._log(f"[歌單] {data['title']}：{data['count']} 首")
        elif kind == "playlist_failed":
            self._log(f"[歌單失敗] {data['url']}：{data['error']}")
        elif kind == "expanded":
            self.total_count = data["total"]
            self.bar["maximum"] = max(1, self.total_count)
            self._log(f"[開始] 共 {self.total_count} 首")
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
            label = {"done": "完成", "skipped": "跳過已下載",
                     "failed": "失敗"}[kind]
            extra = f"：{data['error']}" if kind == "failed" else ""
            self._log(f"[{label}] {data['job'].title}{extra}")
        elif kind == "retry":
            self._log(f"[重試] {data['job'].title}，{data['wait']} 秒後重試")
        elif kind == "finished":
            st = data["stats"]
            self.status.configure(
                text=f"結束：完成 {st.done}、跳過 {st.skipped}、失敗 {st.failed}")
            self._log(f"[結束] 共 {st.total} 首：完成 {st.done}、"
                      f"跳過 {st.skipped}、失敗 {st.failed}")
            self.start_btn.configure(state="normal")
            self.stop_btn.configure(state="disabled")
        elif kind == "fatal":
            self._log(f"[錯誤] {data['error']}")
            self.start_btn.configure(state="normal")
            self.stop_btn.configure(state="disabled")


if __name__ == "__main__":
    App().mainloop()
