"""YouTube 歌單下載核心（yt-dlp 版）。

設計重點（對照原版 YoutubePlaylistDownloader 的問題）：
- 多歌單佇列：多個歌單同時展開、同時下載，不再一個歌單跑完才跑下一個。
- 兩層並行：歌單展開並行數、影片下載總並行數分開可調，避免打爆 YouTube 限流。
- 穩定性：yt-dlp 內建重試（retries / fragment_retries / extractor_retries）、
  斷點續傳（.part + continuedl）、下載封存檔（archive）跳過已下載、
  整首失敗指數退避重試（403/429 限流時拉長等待）。
- 進度彙總：每個影片事件回報，呼叫端（CLI/GUI）自行彙總顯示。
"""
from __future__ import annotations

import os
import random
import threading
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Iterable, Optional

import yt_dlp

VERSION = "1.0.2"


def check_update():
    """查 GitHub 最新版；有新版回 (版號, 下載連結)，否則 None。失敗安靜略過。"""
    import json, urllib.request
    try:
        req = urllib.request.Request(
            "https://api.github.com/repos/tsengmo/yt-playlist-downloader/releases/latest",
            headers={"User-Agent": "yt-playlist-downloader/" + VERSION})
        with urllib.request.urlopen(req, timeout=3) as r:
            d = json.load(r)
        tag = (d.get("tag_name") or "").lstrip("v")
        if tag and tuple(map(int, tag.split("."))) > tuple(map(int, VERSION.split("."))):
            return tag, d.get("html_url") or "https://github.com/tsengmo/yt-playlist-downloader/releases/latest"
    except Exception:
        pass
    return None


@dataclass
class Settings:
    output_dir: Path = Path.home() / "Music" / "YouTube下載"
    audio_format: str = "m4a"  # 預設對齊原版 M4A；mp3 / m4a / opus
    audio_quality: str = "0"           # ffmpeg VBR，0 最佳
    parallel_playlists: int = 3        # 同時展開/處理的歌單數
    parallel_videos: int = 4           # 全域同時下載影片總數上限
    retries: int = 10                  # yt-dlp 單次請求重試
    fragment_retries: int = 10
    whole_video_retries: int = 3       # 整首失敗（403/429/逾時）退避重試次數
    concurrent_fragments: int = 4      # 單首分段並行（DASH）
    embed_thumbnail: bool = True
    embed_metadata: bool = True
    archive: bool = True               # 用封存檔跳過已下載（斷點/重跑不重下）
    js_runtime: Optional[str] = None   # 例 "node"；None 讓 yt-dlp 自動偵測


@dataclass
class VideoJob:
    playlist_title: str
    playlist_index: int
    video_id: str
    title: str
    url: str
    index_in_playlist: int = 0


@dataclass
class Stats:
    total: int = 0
    done: int = 0
    skipped: int = 0
    failed: int = 0
    bytes_downloaded: int = 0
    failures: list = field(default_factory=list)
    _lock: threading.Lock = field(default_factory=threading.Lock, repr=False)

    def bump(self, **kw):
        with self._lock:
            for k, v in kw.items():
                setattr(self, k, getattr(self, k) + v)


EventFn = Callable[[str, dict], None]


def _base_opts(s: Settings) -> dict:
    opts = {
        "quiet": True,
        "noprogress": True,
        "no_warnings": True,
        "retries": s.retries,
        "fragment_retries": s.fragment_retries,
        "extractor_retries": 5,
        "continuedl": True,                 # .part 斷點續傳
        "concurrent_fragment_downloads": s.concurrent_fragments,
        "socket_timeout": 30,
        "ignoreerrors": False,
        "noplaylist": True,
    }
    if s.js_runtime:
        opts["js_runtimes"] = {s.js_runtime: {}}
    return opts


def expand_playlist(url: str, s: Settings) -> tuple[str, list[dict]]:
    """展開歌單/頻道/單支影片，回傳 (標題, 影片清單)。flat 模式，快。"""
    opts = _base_opts(s)
    opts.update({"extract_flat": "in_playlist", "skip_download": True,
                 "noplaylist": False, "ignoreerrors": True})
    with yt_dlp.YoutubeDL(opts) as ydl:
        info = ydl.extract_info(url, download=False)
    if info is None:
        raise RuntimeError(f"無法解析：{url}")
    entries = info.get("entries")
    if entries is None:  # 單支影片
        return info.get("title", "單支影片"), [info]
    videos = [e for e in entries if e and e.get("id")]
    return info.get("title") or "未命名歌單", videos


def _is_rate_limited(err: Exception) -> bool:
    msg = str(err).lower()
    return any(k in msg for k in ("403", "429", "too many requests",
                                  "rate limit", "sign in to confirm"))


def download_one(job: VideoJob, s: Settings, on_event: EventFn,
                 cancel: threading.Event) -> str:
    """下載單首，回傳 done / skipped / failed。整首退避重試。"""
    out_dir = s.output_dir / _safe(job.playlist_title)
    out_dir.mkdir(parents=True, exist_ok=True)
    archive_file = out_dir / ".download-archive.txt"

    last_err: Optional[Exception] = None
    for attempt in range(1, s.whole_video_retries + 1):
        if cancel.is_set():
            return "failed"
        downloaded = {"bytes": 0}

        def hook(d):
            if cancel.is_set():
                raise yt_dlp.utils.DownloadCancelled()
            if d["status"] == "downloading":
                total = d.get("total_bytes") or d.get("total_bytes_estimate") or 0
                on_event("progress", {
                    "job": job, "downloaded": d.get("downloaded_bytes", 0),
                    "total": total, "speed": d.get("speed") or 0,
                    "attempt": attempt})
            elif d["status"] == "finished":
                downloaded["bytes"] = d.get("downloaded_bytes", 0)

        opts = _base_opts(s)
        opts.update({
            "format": "bestaudio/best",
            # 檔名對齊原版「歌手 - 歌名」：artist 拿不到時退 creator/uploader/channel，
            # 都沒有給「未知歌手」，不出現 NA、不帶 [videoId] 後綴。
            "outtmpl": str(out_dir / "%(artist,creator,uploader,channel|未知歌手)s - %(track,title)s.%(ext)s"),
            "progress_hooks": [hook],
            "postprocessors": _postprocessors(s, job),
            "writethumbnail": s.embed_thumbnail,
        })
        if s.archive:
            opts["download_archive"] = str(archive_file)
        try:
            with yt_dlp.YoutubeDL(opts) as ydl:
                ret = ydl.download([job.url])
            if downloaded["bytes"] == 0 and s.archive:
                on_event("skipped", {"job": job})
                return "skipped"
            on_event("done", {"job": job, "bytes": downloaded["bytes"]})
            return "done"
        except yt_dlp.utils.DownloadCancelled:
            return "failed"
        except Exception as e:  # noqa: BLE001 - 彙總回報，不讓單首拖垮整批
            last_err = e
            if attempt < s.whole_video_retries:
                wait = (30 if _is_rate_limited(e) else 5) * (2 ** (attempt - 1))
                wait += random.uniform(0, 3)
                on_event("retry", {"job": job, "attempt": attempt,
                                   "wait": round(wait, 1), "error": str(e)[:200]})
                if cancel.wait(wait):
                    return "failed"
    on_event("failed", {"job": job, "error": str(last_err)[:300]})
    return "failed"


def _postprocessors(s: Settings, job: VideoJob) -> list:
    pp = []
    codec = s.audio_format if s.audio_format in ("mp3", "opus") else "m4a"
    pp.append({"key": "FFmpegExtractAudio",
               "preferredcodec": codec,
               "preferredquality": s.audio_quality})
    if s.embed_metadata:
        # 對齊原版 TagMusicFile：專輯取原音樂專輯（yt-dlp album 欄位）；
        # 拿不到 album 時才 fallback 歌單名（原版 TagFileBasedOnTitle）。
        from yt_dlp.postprocessor.metadataparser import MetadataParserPP
        interp = MetadataParserPP.Actions.INTERPRET
        fallback = job.playlist_title.replace("%", "%%").replace(":", "\\:")
        pp.append({"key": "MetadataParser", "when": "pre_process", "actions": [
            (interp, "%(track,title)s", "%(meta_title)s"),
            (interp, "%(artist,creator,uploader,channel|未知歌手)s", "%(meta_artist)s"),
            (interp, f"%(album|{fallback})s", "%(meta_album)s"),
            (interp, str(max(1, job.index_in_playlist)), "%(meta_track)s"),
        ]})
        pp.append({"key": "FFmpegMetadata", "add_metadata": True})
    if s.embed_thumbnail:
        pp.append({"key": "FFmpegThumbnailsConvertor", "format": "jpg"})
        pp.append({"key": "EmbedThumbnail"})
    return pp


def _safe(name: str) -> str:
    for c in '<>:"/\\|?*':
        name = name.replace(c, "_")
    return name.strip().rstrip(".")[:120] or "未命名歌單"


def run(urls: Iterable[str], s: Settings, on_event: EventFn,
        cancel: Optional[threading.Event] = None) -> Stats:
    """主入口：多歌單並行展開 → 全域影片池並行下載。"""
    cancel = cancel or threading.Event()
    stats = Stats()
    urls = [u.strip() for u in urls if u and u.strip()]
    jobs: list[VideoJob] = []

    # 第一層：歌單並行展開
    with ThreadPoolExecutor(max_workers=max(1, s.parallel_playlists)) as ex:
        futs = {ex.submit(expand_playlist, u, s): (i, u)
                for i, u in enumerate(urls)}
        for fut in as_completed(futs):
            idx, url = futs[fut]
            try:
                title, videos = fut.result()
            except Exception as e:  # noqa: BLE001
                on_event("playlist_failed", {"url": url, "error": str(e)[:300]})
                continue
            on_event("playlist_ready", {"title": title, "count": len(videos),
                                        "url": url})
            for vi, v in enumerate(videos, 1):
                jobs.append(VideoJob(
                    playlist_title=title, playlist_index=idx,
                    video_id=v["id"], title=v.get("title") or v["id"],
                    url=v.get("url") or f"https://www.youtube.com/watch?v={v['id']}",
                    index_in_playlist=vi if len(videos) > 1 else 0))
    stats.total = len(jobs)
    on_event("expanded", {"total": stats.total})

    # 交錯排序：讓不同歌單的影片輪流進池，多歌單真的同時在下
    jobs.sort(key=lambda j: (j.index_in_playlist, j.playlist_index))

    # 第二層：全域影片池
    with ThreadPoolExecutor(max_workers=max(1, s.parallel_videos)) as ex:
        futs = {ex.submit(download_one, j, s, on_event, cancel): j
                for j in jobs}
        for fut in as_completed(futs):
            result = fut.result()
            if result == "done":
                stats.bump(done=1)
            elif result == "skipped":
                stats.bump(skipped=1)
            else:
                stats.bump(failed=1)
                stats.failures.append(futs[fut].title)
    on_event("finished", {"stats": stats})
    return stats
