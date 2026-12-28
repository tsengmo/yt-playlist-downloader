"""命令列版：python cli.py <歌單網址...> [選項]"""
import argparse
import sys
import threading
from pathlib import Path

from core import Settings, check_update, run


def fmt_bytes(n: float) -> str:
    for unit in ("B", "KB", "MB", "GB"):
        if n < 1024:
            return f"{n:.1f}{unit}"
        n /= 1024
    return f"{n:.1f}TB"


def main() -> int:
    p = argparse.ArgumentParser(description="YouTube 歌單下載（多歌單多線程）")
    p.add_argument("urls", nargs="+", help="歌單/頻道/影片網址，可多個")
    p.add_argument("-o", "--output", default=str(Path.home() / "Music" / "YouTube下載"))
    p.add_argument("-f", "--format", default="m4a",
                   choices=["mp3", "m4a", "opus"])
    p.add_argument("--playlists", type=int, default=3, help="同時處理歌單數")
    p.add_argument("--videos", type=int, default=4, help="同時下載影片總數")
    p.add_argument("--js-runtime", default=None, help="例：node")
    a = p.parse_args()
    threading.Thread(target=lambda: (lambda u: u and print(f"[更新] 新版 v{u[0]}：{u[1]}"))(check_update()), daemon=True).start()

    s = Settings(output_dir=Path(a.output), audio_format=a.format,
                 parallel_playlists=a.playlists, parallel_videos=a.videos,
                 js_runtime=a.js_runtime)
    active: dict[str, dict] = {}
    lock = threading.Lock()

    def on_event(kind, data):
        with lock:
            if kind == "playlist_ready":
                print(f"[歌單] {data['title']}：{data['count']} 首")
            elif kind == "playlist_failed":
                print(f"[歌單失敗] {data['url']}：{data['error']}")
            elif kind == "expanded":
                print(f"[開始] 共 {data['total']} 首，並行 {s.parallel_videos} 首")
            elif kind == "progress":
                job = data["job"]
                active[job.video_id] = data
                total_speed = sum(d["speed"] for d in active.values())
                pct = (data["downloaded"] * 100 // data["total"]
                       if data["total"] else 0)
                print(f"\r  下載中 {len(active)} 首，總速 {fmt_bytes(total_speed)}/s"
                      f"｜{job.title[:40]} {pct}%   ", end="", flush=True)
            elif kind == "done":
                active.pop(data["job"].video_id, None)
                print(f"\n[完成] {data['job'].title}（{fmt_bytes(data['bytes'])}）")
            elif kind == "skipped":
                print(f"\n[跳過已下載] {data['job'].title}")
            elif kind == "retry":
                print(f"\n[重試] {data['job'].title} 第 {data['attempt']} 次失敗，"
                      f"{data['wait']} 秒後重試：{data['error']}")
            elif kind == "failed":
                active.pop(data["job"].video_id, None)
                print(f"\n[失敗] {data['job'].title}：{data['error']}")
            elif kind == "finished":
                st = data["stats"]
                print(f"\n[結束] 共 {st.total} 首：完成 {st.done}、"
                      f"跳過 {st.skipped}、失敗 {st.failed}")
                if st.failures:
                    print("失敗清單：" + "、".join(st.failures))

    stats = run(a.urls, s, on_event)
    return 1 if stats.failed else 0


if __name__ == "__main__":
    sys.exit(main())
