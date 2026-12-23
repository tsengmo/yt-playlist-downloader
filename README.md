# YouTube 歌單多線程下載工具（yt-playlist-downloader）

以 yt-dlp 為核心重寫，解決原版
[shaked6540/YoutubePlaylistDownloader](https://github.com/shaked6540/YoutubePlaylistDownloader)
的穩定性與單線程問題。

## 原版架構與問題（2026-12-23 檢視原始碼）

- .NET 8 WPF + MahApps.Metro，核心用 **YoutubeExplode 6.6.4** 解析串流。
- **單線程下載**：`DownloadPage.StartDownloadingWithConverting` 用 `for` 迴圈逐首
  `await CopyToAsync`，一個歌單一首下完才下一首；多個歌單也是序列處理
  （`SequenceDownload` 逐個 await）。只有 ffmpeg 轉檔部分有部分並行。
- **無重試**：單首失敗只寫 log（`Errors.txt`），403/429 限流直接算失敗，
  不會退避重試；中斷後重跑靠 SkipExisting 比對檔名，沒有封存檔機制。
- YoutubeExplode 跟 YouTube 改版賽跑，串流解析一壞就整批不能下，
  更新頻率不如 yt-dlp。

## 新版做法

| 項目 | 原版 | 新版 |
|---|---|---|
| 解析核心 | YoutubeExplode | yt-dlp（更新快、社群大） |
| 多歌單 | 序列，一個跑完才下一個 | 歌單並行展開＋影片交錯進全域池，多歌單同時下 |
| 單歌單內 | 逐首序列 | 全域並行數可調（預設 4 首） |
| 單首分段 | 無 | DASH 分段並行（預設 4） |
| 重試 | 無，失敗寫 log | 請求/分段重試 10 次＋整首指數退避重試 3 次（403/429 等 30 秒起跳） |
| 斷點/重跑 | 比對檔名跳過 | `.part` 續傳＋每歌單封存檔 `.download-archive.txt` 跳過已下載 |
| 進度 | 單首進度條 | 彙總：下載中首數、總速度、完成/跳過/失敗計數 |
| 格式 | 多格式轉檔＋自動標籤 | mp3/m4a/opus/best，嵌入縮圖（mp3）與 metadata |

並行數不要開太高：同時下載 4 首＋分段 4 是平衡點，開太高更容易被
YouTube 限流（403），反而變慢。

## 下載（Windows exe，免安裝）

到 [Releases](https://github.com/tsengmo/yt-playlist-downloader/releases/latest)
下載 `yt-playlist-downloader-1.0.0-win-x64.exe`，雙擊就能用。
exe 內嵌 yt-dlp 與 ffmpeg，不需要另外裝 Python／ffmpeg／Node.js。

## 使用方式（Python 版）

需求：Python 3.10+、ffmpeg（轉檔/嵌入縮圖用）、建議裝 Node.js
（yt-dlp 解析 YouTube 需要 JS runtime，沒裝部分格式會缺）。

```bat
pip install -r requirements.txt
python gui.py
```

或命令列（多個歌單網址直接並排）：

```bat
python cli.py "歌單網址1" "歌單網址2" -o D:\Music --videos 4 --playlists 3
```

GUI：深色現代介面（卡片式、統計卡、進度條、每首下載進度、彩色紀錄）。
一行貼一個歌單網址，可貼多個；格式、同時歌單數、同時下載數可調；
有停止按鈕（已完成的保留，未完成的下次重跑會續傳/跳過）。

## 打包成單一 exe

Release 的 exe 是 Electron 版（原始碼在 `electron/`），用
electron-builder portable 交叉打包，內嵌 yt-dlp.exe＋ffmpeg.exe，
免安裝、免 Python。Python 版也可用 `build-exe.bat` 在 Windows 上
以 PyInstaller 打包（產出需 ffmpeg 與 Node.js 在 PATH 內）。

並行數建議：同時下載 4 首＋分段 4 是平衡點；開太高更容易被
YouTube 限流（403/429），反而變慢。網路穩、歌單多時可試 6，
出現大量 403 就調回 3–4。

## 檔案

- `core.py` — 下載核心（兩層並行、重試、封存、進度事件）
- `cli.py` — 命令列介面
- `gui.py` — Tkinter 圖形介面（繁中）
- `start-gui.bat` — Windows 啟動（Big5/CP950）
- `build-exe.bat` — Windows 打包單一 exe（Big5/CP950）
- `requirements.txt`
- `electron/` — Electron 版 GUI 原始碼（Release exe 由此打包）

## 實測紀錄（2026-12-23，VM）

- 兩支公開影片當兩個「歌單」並行下載（--playlists 2 --videos 2，mp3）：
  完成 2/2。其中一首真的遇到 **HTTP 403**，退避 32 秒重試後成功，
  證明限流重試路徑有效。
- 同指令重跑：2 首全部由封存檔跳過，7.5 秒結束（首次 74 秒）。
- 實測抓到並修正：m4a 縮圖嵌入失敗會拖垮整首 → 縮圖嵌入改 mp3 專用；
  yt-dlp 進度列印干擾 → 關閉 noprogress；失敗計數重複 → 修正。

## 未驗證

- GUI 已在 VM 截圖驗證版面（Electron 渲染＋Tkinter Xvfb）；Windows 實機開啟待確認。
- 真實大歌單（數百首）未測；展開用 flat 模式，理論上快，限流行為同單首。
- Release exe 已在 VM 交叉打包產出（145 MB），但尚未在 Windows 實機開啟驗證。

## 授權與說明

- 本專案為個人自用工具，與原專案
  [shaked6540/YoutubePlaylistDownloader](https://github.com/shaked6540/YoutubePlaylistDownloader)
  無關，未使用其程式碼；下載核心為 [yt-dlp](https://github.com/yt-dlp/yt-dlp)
  （Unlicense），轉檔使用 ffmpeg。
- 請只下載你有權下載的內容，並遵守 YouTube 服務條款與著作權法；
  使用者自行承擔使用責任。
