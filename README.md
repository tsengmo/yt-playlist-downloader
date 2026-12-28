# YouTube 歌單多線程下載工具（yt-playlist-downloader）

[下載最新版](https://github.com/tsengmo/yt-playlist-downloader/releases/latest) · [所有版本](https://github.com/tsengmo/yt-playlist-downloader/releases)

Windows 免安裝 exe，下載後雙擊即用。校驗檔案完整性（PowerShell）：

```powershell
Get-FileHash .\yt-playlist-downloader-1.0.2-win-x64.exe -Algorithm SHA256
```

與 Release 附的 `SHA256SUMS` 比對一致再執行。程式啟動時會查 GitHub 新版並提示，不會自動下載執行。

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
| 格式 | M4A（原版預設） | 預設 M4A 對齊原版；可選 mp3/opus，三格式（M4A/MP3/Opus）都嵌入封面縮圖與 metadata |
| 檔名/資訊 | 歌手 - 歌名、編號/標題/演出者/專輯 | 同原版：檔名「歌手 - 歌名」，標籤寫入編號（歌單順序）/標題/演出者/專輯（原音樂專輯，缺失才退歌單名），檔案總管可顯示 |

並行數不要開太高：同時下載 4 首＋分段 4 是平衡點，開太高更容易被
YouTube 限流（403），反而變慢。

## v1.0.2（2026-12-24）

- 修封面：v1.0.1 只嵌 MP3 封面，預設 M4A 沒封面；v1.0.2 三格式都嵌封面（轉 JPG 嵌入）。
- 注意：已用舊版下載過的歌會被 `.download-archive.txt` 跳過、封面不會自動補；要補封面請刪該歌單資料夾內的 `.download-archive.txt` 後重跑，或下載到新資料夾。

## 下載（Windows exe，免安裝）

到 [Releases](https://github.com/tsengmo/yt-playlist-downloader/releases/latest)
下載 `yt-playlist-downloader-1.0.2-win-x64.exe`，雙擊就能用。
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

GUI：黑底紅真分頁介面（Electron／Tkinter／Rust 三版一致）：頂部頁籤
「搜尋／列表／批量下載」，底部紅色按鈕列「設定／首頁／幫助／關於」
（Rust 版另有音樂庫頁）。批量下載頁中央大輸入框＋大紅下載按鈕，
一行貼一個歌單網址，可貼多個；列表頁看統計卡、每首進度與紀錄；
搜尋頁貼網址先解析預覽（歌單標題/首數/歌名）再加入批量下載；
格式、同時歌單數、同時下載數在設定頁調整；有停止按鈕
（已完成的保留，未完成的下次重跑會續傳/跳過）。

## 打包成單一 exe

Release 的 exe 是 Electron 版（原始碼在 `electron/`），用
electron-builder portable 交叉打包，內嵌 yt-dlp.exe＋ffmpeg.exe，
免安裝、免 Python。Python 版也可用 `build-exe.bat` 在 Windows 上
以 PyInstaller 打包（產出需 ffmpeg 與 Node.js 在 PATH 內）。

並行數建議：同時下載 4 首＋分段 4 是平衡點；開太高更容易被
YouTube 限流（403/429），反而變慢。網路穩、歌單多時可試 6，
出現大量 403 就調回 3–4。

## Rust 版（已停出，不再發布）

2026-12-23 定案：只維護 Electron 分頁版，Rust 版不再出新版、不放 Release。以下為歷史紀錄。

### Rust 版（rust/，v0.1.1，歷史）

用 Rust + egui 重寫一版，功能對照 Python/Electron 版，介面合併原版
黑底紅質感與音樂 App 式乾淨卡片：深色近黑底、紅色強調、頂部頁籤
（批量下載／音樂庫／設定／幫助／關於）、中央大紅色下載按鈕、底部紅色
按鈕列，歌曲以卡片列表呈現（封面縮圖、每首進度、✓ 已下載標記）。

功能：多歌單並行展開＋交錯進全域池（預設同時 4 首）、整首指數退避
重試（403/429 限流 30 秒起跳）、`.part` 續傳、每歌單封存檔跳過、
格式 mp3/m4a/opus、音質分級（最高／高／中／低，影響來源格式
上限與轉檔 VBR；YouTube 音訊來源上限約 opus 160k，選最高也不會
超過來源）、嵌入 metadata 與封面（mp3）、歌詞 `.lrc` sidecar
（抓字幕轉換，有字幕才有）、本機音樂庫清單（掃描輸出資料夾，
含已下載與歌詞標記）、停止按鈕、總進度/總速度。

### 與 BitChord 做法的差異

BitChord 是 YouTube Music client，走 YouTube Music API（InnerTube）
直接取串流播放與離線下載，能拿到 YT Music 的專輯封面、同步歌詞與
音質分級串流。本工具不刻 InnerTube：串流解析交給 yt-dlp 子程序，
穩定性靠 yt-dlp 跟 YouTube 改版賽跑的更新速度。借用的是設計概念
（離線下載、封面/metadata 嵌入、歌詞 sidecar、已下載標記、音樂庫、
音質分級），不是它的 API 做法。做不到的明說：

- **YouTube Music 同步歌詞抓不到**：yt-dlp 只能抓影片字幕轉 `.lrc`，
  沒字幕的歌就沒有歌詞檔，自動字幕也可能不準。
- **音質上限是來源上限**：分級只能往下選，變不出比來源更高的音質。
- 封面是影片縮圖（hqdefault），不是 YT Music 專輯封面原圖。

### yt-dlp / ffmpeg 取得方式（非內嵌）

Rust 版 exe **不內嵌** yt-dlp 與 ffmpeg（Electron 版才有內嵌）。
程式先找 exe 同目錄的 `yt-dlp.exe` / `ffmpeg.exe`，找不到再找 PATH：

- yt-dlp：設定頁有「下載 yt-dlp.exe 到本程式同目錄」按鈕，首次執行
  按一下即可（從 yt-dlp 官方 GitHub Release 下載）；或自行下載
  [yt-dlp.exe](https://github.com/yt-dlp/yt-dlp/releases/latest) 放同目錄。
- ffmpeg：到 [gyan.dev](https://www.gyan.dev/ffmpeg/builds/) 下載
  ffmpeg-release-essentials，把 `ffmpeg.exe` 放到本程式同目錄
  （轉檔/嵌入封面/歌詞轉換需要）。

### 建置

```bat
cd rust
cargo build --release
```

Windows 實機建置產出 `target\release\yt-playlist-downloader-rust.exe`。
VM 交叉編譯（需 mingw-w64）：

```bash
cargo build --release --target x86_64-pc-windows-gnu
```

非 Windows 時同一個 binary 是 CLI：
`yt-playlist-downloader-rust <歌單網址...> [-o 資料夾] [--format mp3] [--quality best|high|medium|low] [--videos N] [--playlists N] [--no-lyrics]`。

### 與 Python / Electron 版差異

| 項目 | Electron 版 | Python 版 | Rust 版 |
|---|---|---|---|
| exe 大小 | 約 145 MB（內嵌 yt-dlp+ffmpeg） | 需 Python 環境 | 單一 exe（數 MB 級），yt-dlp/ffmpeg 外部放置 |
| 下載核心 | 內嵌 yt-dlp 子程序 | yt-dlp Python 函式庫 | yt-dlp 子程序 |
| 歌詞 .lrc | 無 | 無 | 有（字幕轉換） |
| 音樂庫清單 | 無 | 無 | 有 |
| 音質分級 | 無 | 無 | 有 |
| 歌曲卡片/封面 | 有（深色介面） | Tkinter 深色介面 | 有（黑底紅卡片） |

實測（2026-12-23，VM）：`cargo test` 16/16 通過（退避、封存、
交錯排程、參數組裝、歌詞改名、音樂庫掃描、音質分級）；
`cargo check --target x86_64-pc-windows-gnu` 通過；Linux CLI 實下載
一支公開影片 mp3 成功（含 `.lrc` 歌詞檔產出與改名），重跑由封存檔
跳過。Windows 實機 GUI 尚未開啟驗證。


## 檔案

- `core.py` — 下載核心（兩層並行、重試、封存、進度事件）
- `cli.py` — 命令列介面
- `gui.py` — Tkinter 圖形介面（繁中）
- `start-gui.bat` — Windows 啟動（Big5/CP950）
- `build-exe.bat` — Windows 打包單一 exe（Big5/CP950）
- `requirements.txt`
- `electron/` — Electron 版 GUI 原始碼（Release exe 由此打包）
- `rust/` — Rust 版（egui GUI + yt-dlp 子程序核心，見上方 Rust 版段落）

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
- Rust 版 Windows GUI 尚未在實機開啟驗證（VM 交叉編譯＋核心實下載驗證，見 Rust 版段落）。

## 授權與說明

- 本專案為個人自用工具，與原專案
  [shaked6540/YoutubePlaylistDownloader](https://github.com/shaked6540/YoutubePlaylistDownloader)
  無關，未使用其程式碼；下載核心為 [yt-dlp](https://github.com/yt-dlp/yt-dlp)
  （Unlicense），轉檔使用 ffmpeg。
- 請只下載你有權下載的內容，並遵守 YouTube 服務條款與著作權法；
  使用者自行承擔使用責任。
