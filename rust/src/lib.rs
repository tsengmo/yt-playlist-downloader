//! YouTube 歌單下載核心（Rust 版，對照 ../core.py 的設計）。
//!
//! - 多歌單佇列：多個歌單並行展開、影片交錯進全域池同時下載，
//!   不再一個歌單跑完才跑下一個（原版 shaked6540 版的問題）。
//! - 兩層並行：歌單展開並行數、影片下載總並行數分開可調（預設 3 / 4）。
//! - 穩定性：yt-dlp 內建重試（retries / fragment-retries / extractor-retries）、
//!   `.part` 斷點續傳（--continue）、每歌單封存檔跳過已下載、
//!   整首失敗指數退避重試（403/429 限流 30 秒起跳）。
//! - 下載核心是 yt-dlp 子程序（不是內嵌）：程式先找 exe 同目錄的
//!   yt-dlp.exe / ffmpeg.exe，找不到再找 PATH。yt-dlp 可由 GUI 的
//!   「下載 yt-dlp」按鈕首次下載到 exe 同目錄；ffmpeg 需自行放置
//!   （見 README），誠實標示，不假裝內嵌。

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Settings {
    pub output_dir: PathBuf,
    /// mp3 / m4a / opus / best（best = 轉封裝 m4a 以寫入完整資訊）
    pub audio_format: String,
    pub audio_quality: String,
    pub parallel_playlists: usize,
    pub parallel_videos: usize,
    pub retries: u32,
    pub fragment_retries: u32,
    pub whole_video_retries: u32,
    pub concurrent_fragments: u32,
    pub embed_thumbnail: bool,
    pub embed_metadata: bool,
    pub archive: bool,
    /// 抓字幕轉 .lrc 歌詞 sidecar（有字幕才有；YouTube Music 同步歌詞 yt-dlp 抓不到）
    pub download_lyrics: bool,
    /// 音質分級：best / high / medium / low（影響格式選擇上限與轉檔 VBR，來源上限無法突破）
    pub quality_tier: String,
    /// yt-dlp 執行檔路徑（find_tool 解析後填入）
    pub yt_dlp: PathBuf,
    /// ffmpeg 所在目錄（給 yt-dlp --ffmpeg-location）；None 讓 yt-dlp 自己找 PATH
    pub ffmpeg_dir: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        Settings {
            output_dir: home.join("Music").join("YouTube下載"),
            audio_format: "m4a".to_string(), // 預設對齊原版 M4A
            audio_quality: "0".to_string(),
            parallel_playlists: 3,
            parallel_videos: 4,
            retries: 10,
            fragment_retries: 10,
            whole_video_retries: 3,
            concurrent_fragments: 4,
            embed_thumbnail: true,
            embed_metadata: true,
            archive: true,
            download_lyrics: true,
            quality_tier: "best".to_string(),
            yt_dlp: PathBuf::from(if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" }),
            ffmpeg_dir: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoJob {
    pub playlist_title: String,
    pub playlist_index: usize,
    pub video_id: String,
    pub title: String,
    pub url: String,
    pub index_in_playlist: usize,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub total: usize,
    pub done: usize,
    pub skipped: usize,
    pub failed: usize,
}

#[derive(Debug, Clone)]
pub enum Event {
    PlaylistReady { title: String, count: usize },
    PlaylistFailed { url: String, error: String },
    Expanded { total: usize },
    Progress {
        title: String,
        downloaded: u64,
        total: u64,
        speed: f64,
        attempt: u32,
    },
    Done { title: String },
    Skipped { title: String },
    Retry {
        title: String,
        attempt: u32,
        wait_secs: f64,
        error: String,
    },
    Failed { title: String, error: String },
    Log(String),
    /// 展開完成後的完整歌曲清單（GUI 建歌曲卡片用，順序為交錯後下載順序）
    JobsListed { jobs: Vec<VideoJob> },
    Started { title: String },
    Finished { stats: Stats },
}

/// 整首失敗退避秒數（不含抖動）：限流 30 秒起跳、一般錯誤 5 秒起跳，
/// 每次失敗乘 2。attempt 從 1 起算（第 1 次失敗後等 base 秒）。
pub fn backoff_secs(attempt: u32, rate_limited: bool) -> f64 {
    let base = if rate_limited { 30.0 } else { 5.0 };
    base * 2f64.powi(attempt.saturating_sub(1) as i32)
}

pub fn is_rate_limited(msg: &str) -> bool {
    let m = msg.to_lowercase();
    ["403", "429", "too many requests", "rate limit", "sign in to confirm"]
        .iter()
        .any(|k| m.contains(k))
}

/// 歌單標題轉安全資料夾名（對照 core.py `_safe`）。
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.');
    let truncated: String = trimmed.chars().take(120).collect();
    if truncated.is_empty() {
        "未命名歌單".to_string()
    } else {
        truncated
    }
}

/// 交錯排序：不同歌單的影片輪流進池，多歌單真的同時在下。
pub fn interleave(jobs: &mut [VideoJob]) {
    jobs.sort_by_key(|j| (j.index_in_playlist, j.playlist_index));
}

/// yt-dlp 封存檔格式每行 `youtube <video_id>`；判斷某支是否已下載。
pub fn archive_contains(content: &str, video_id: &str) -> bool {
    content.lines().any(|line| {
        let mut parts = line.split_whitespace();
        matches!(parts.next(), Some("youtube")) && parts.next() == Some(video_id)
    })
}

pub fn archive_path(output_dir: &Path, playlist_title: &str) -> PathBuf {
    output_dir
        .join(safe_name(playlist_title))
        .join(".download-archive.txt")
}

/// 展開歌單用的 yt-dlp 參數：flat 模式 + --print 輸出 TSV，
/// 欄位：playlist_title \t id \t title \t url。
pub fn expand_args(url: &str) -> Vec<String> {
    vec![
        "--flat-playlist".into(),
        "--ignore-errors".into(),
        "--no-warnings".into(),
        "--socket-timeout".into(),
        "30".into(),
        "--print".into(),
        "%(playlist_title)s\t%(id)s\t%(title)s\t%(url)s".into(),
        url.into(),
    ]
}

/// 解析 expand 輸出。單支影片時 playlist_title 為 NA，用影片標題當歌單名。
pub fn parse_expand_output(
    stdout: &str,
    playlist_index: usize,
) -> (String, Vec<VideoJob>) {
    let mut title: Option<String> = None;
    let mut jobs = Vec::new();
    for line in stdout.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 4 || fields[1].is_empty() || fields[1] == "NA" {
            continue;
        }
        if title.is_none() && fields[0] != "NA" && !fields[0].is_empty() {
            title = Some(fields[0].to_string());
        }
        let video_title = if fields[2] == "NA" || fields[2].is_empty() {
            fields[1].to_string()
        } else {
            fields[2].to_string()
        };
        let url = if fields[3] == "NA" || fields[3].is_empty() {
            format!("https://www.youtube.com/watch?v={}", fields[1])
        } else {
            fields[3].to_string()
        };
        jobs.push(VideoJob {
            playlist_title: String::new(), // 下面統一填
            playlist_index,
            video_id: fields[1].to_string(),
            title: video_title,
            url,
            index_in_playlist: 0,
        });
    }
    let playlist_title = title.unwrap_or_else(|| {
        jobs.first()
            .map(|j| j.title.clone())
            .unwrap_or_else(|| "未命名歌單".to_string())
    });
    let multi = jobs.len() > 1;
    for (i, job) in jobs.iter_mut().enumerate() {
        job.playlist_title = playlist_title.clone();
        job.index_in_playlist = if multi { i + 1 } else { 0 };
    }
    (playlist_title, jobs)
}

/// 單首下載的 yt-dlp 參數（對照 core.py `download_one` 的 opts）。
pub fn download_args(s: &Settings, job: &VideoJob) -> Vec<String> {
    let out_dir = s.output_dir.join(safe_name(&job.playlist_title));
    // 檔名對齊原版「歌手 - 歌名」，不出現 NA、不帶 [videoId]。
    let template = out_dir.join("%(artist,creator,uploader,channel|未知歌手)s - %(title)s.%(ext)s");
    let mut args: Vec<String> = vec![
        "-f".into(),
        quality_format_selector(&s.quality_tier).into(),
        "--no-playlist".into(),
        "--no-warnings".into(),
        "--retries".into(),
        s.retries.to_string(),
        "--fragment-retries".into(),
        s.fragment_retries.to_string(),
        "--extractor-retries".into(),
        "5".into(),
        "--continue".into(), // .part 斷點續傳
        "--concurrent-fragments".into(),
        s.concurrent_fragments.to_string(),
        "--socket-timeout".into(),
        "30".into(),
        "--newline".into(),
        "--progress-template".into(),
        "download:PROG\t%(progress.downloaded_bytes)s\t%(progress.total_bytes)s\t%(progress.speed)s"
            .into(),
        "-o".into(),
        template.to_string_lossy().into_owned(),
    ];
    if s.archive {
        args.push("--download-archive".into());
        args.push(
            archive_path(&s.output_dir, &job.playlist_title)
                .to_string_lossy()
                .into_owned(),
        );
    }
    if let Some(dir) = &s.ffmpeg_dir {
        args.push("--ffmpeg-location".into());
        args.push(dir.to_string_lossy().into_owned());
    }
    // best 轉封裝 m4a：webm/opus 原始檔在檔案總管讀不到編號/標題/演出者/專輯。
    let codec = if s.audio_format == "best" { "m4a" } else { &s.audio_format };
    args.push("-x".into());
    args.push("--audio-format".into());
    args.push(codec.into());
    args.push("--audio-quality".into());
    args.push(quality_vbr(&s.quality_tier).into());
    if s.embed_metadata {
        let album = job.playlist_title.replace('%', "%%").replace(':', "\\:");
        for rule in [
            "%(title)s:%(meta_title)s".to_string(),
            "%(artist,creator,uploader,channel|未知歌手)s:%(meta_artist)s".to_string(),
            format!("{album}:%(meta_album)s"),
            format!("{}:%(meta_track)s", job.index_in_playlist.max(1)),
        ] {
            args.push("--parse-metadata".into());
            args.push(rule);
        }
        args.push("--embed-metadata".into());
    }
    // 縮圖嵌入只給 mp3（m4a 嵌入失敗會拖垮整首，core.py 實測結論）
    if s.embed_thumbnail && s.audio_format == "mp3" {
        args.push("--embed-thumbnail".into());
        args.push("--convert-thumbnails".into());
        args.push("jpg".into());
    }
    if s.download_lyrics {
        // 字幕轉 .lrc sidecar；沒字幕的歌就沒有歌詞檔，不影響音訊下載
        args.push("--write-subs".into());
        args.push("--write-auto-subs".into());
        args.push("--sub-langs".into());
        args.push("zh-Hant,zh-TW,zh,en,-live_chat".into());
        args.push("--sub-format".into());
        args.push("lrc/srt/best".into());
        args.push("--convert-subs".into());
        args.push("lrc".into());
    }
    args.push(job.url.clone());
    args
}

/// 解析 `--progress-template` 輸出的 PROG 行：(已下載, 總量, 速度 bytes/s)。
pub fn parse_progress_line(line: &str) -> Option<(u64, u64, f64)> {
    let rest = line.strip_prefix("PROG\t")?;
    let mut it = rest.split('\t');
    let downloaded: u64 = it.next()?.trim().parse().ok()?;
    let total: u64 = it.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    let speed: f64 = it.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0.0);
    Some((downloaded, total, speed))
}


/// 音質分級 → yt-dlp 格式選擇器。YouTube 音訊來源上限約 opus 160k / m4a 128k，
/// 分級只能往下選，不能變出比來源更高的音質（誠實標示）。
pub fn quality_format_selector(tier: &str) -> &'static str {
    match tier {
        "high" => "bestaudio[abr<=160]/bestaudio/best",
        "medium" => "bestaudio[abr<=96]/bestaudio/best",
        "low" => "bestaudio[abr<=64]/bestaudio/best",
        _ => "bestaudio/best",
    }
}

/// 音質分級 → ffmpeg VBR 等級（0 最佳）。
pub fn quality_vbr(tier: &str) -> &'static str {
    match tier {
        "high" => "2",
        "medium" => "5",
        "low" => "9",
        _ => "0",
    }
}

impl VideoJob {
    /// 封面縮圖網址（YouTube 固定格式，不需 API）。
    pub fn thumbnail_url(&self) -> String {
        format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", self.video_id)
    }
}

/// 本機音樂庫一首歌（掃描輸出資料夾得到）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryEntry {
    pub playlist: String,
    pub title: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub has_lyrics: bool,
}

const AUDIO_EXTS: [&str; 6] = ["mp3", "m4a", "opus", "ogg", "webm", "flac"];

/// 掃描輸出資料夾（歌單子資料夾一層）列出已下載歌曲，含 .lrc 歌詞標記。
pub fn scan_library(output_dir: &Path) -> Vec<LibraryEntry> {
    let mut entries = Vec::new();
    let Ok(playlists) = std::fs::read_dir(output_dir) else {
        return entries;
    };
    for playlist in playlists.flatten() {
        let dir = playlist.path();
        if !dir.is_dir() {
            continue;
        }
        let playlist_name = playlist.file_name().to_string_lossy().into_owned();
        let Ok(files) = std::fs::read_dir(&dir) else { continue };
        for file in files.flatten() {
            let path = file.path();
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if !AUDIO_EXTS.contains(&ext.as_str()) {
                continue;
            }
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            // 檔名格式「001 - 標題 [video_id]」→ 顯示標題去掉序號與 id
            let title = stem
                .rsplit_once(" [")
                .map(|(t, _)| t.to_string())
                .unwrap_or_else(|| stem.clone());
            let title = title
                .split_once(" - ")
                .filter(|(n, _)| n.chars().all(|c| c.is_ascii_digit()))
                .map(|(_, t)| t.to_string())
                .unwrap_or(title);
            entries.push(LibraryEntry {
                playlist: playlist_name.clone(),
                title,
                has_lyrics: path.with_extension("lrc").is_file(),
                size_bytes: file.metadata().map(|m| m.len()).unwrap_or(0),
                path,
            });
        }
    }
    entries.sort_by(|a, b| (&a.playlist, &a.title).cmp(&(&b.playlist, &b.title)));
    entries
}

/// yt-dlp 字幕檔名是「標題 [id].zh-Hant.lrc」，播放器認同名 .lrc：
/// 把含 [video_id] 的 .lrc 改名去掉語言後綴。回傳改名後的路徑。
pub fn rename_lyrics_sidecar(out_dir: &Path, video_id: &str) -> Option<PathBuf> {
    let marker = format!("[{video_id}]");
    let files = std::fs::read_dir(out_dir).ok()?;
    for file in files.flatten() {
        let path = file.path();
        let name = file.file_name().to_string_lossy().into_owned();
        if name.contains(&marker) && name.ends_with(".lrc") {
            // 去掉 ".<lang>.lrc" 的語言段，保留「標題 [id].lrc」
            if let Some(pos) = name.rfind(&format!("{marker}.")) {
                let target = out_dir.join(format!("{}.lrc", &name[..pos + marker.len()]));
                if target != path && std::fs::rename(&path, &target).is_ok() {
                    return Some(target);
                }
                return Some(path);
            }
            return Some(path);
        }
    }
    None
}

/// 找工具執行檔：先 exe 同目錄，再 PATH。找不到回 None。
pub fn find_tool(name: &str) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn yt_dlp_name() -> &'static str {
    if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" }
}

pub fn ffmpeg_name() -> &'static str {
    if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" }
}

/// 首次執行下載 yt-dlp 到指定目錄（用系統內建 curl；Windows 10+ 內建 curl.exe）。
/// 這是「下載」不是內嵌：檔案會落在 exe 同目錄，使用者看得到、也能自行更新。
pub fn download_yt_dlp(dest_dir: &Path) -> Result<PathBuf, String> {
    let dest = dest_dir.join(yt_dlp_name());
    let url = if cfg!(windows) {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe"
    } else {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp"
    };
    let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
    let status = Command::new(curl)
        .args(["-L", "--fail", "-o"])
        .arg(&dest)
        .arg(url)
        .status()
        .map_err(|e| format!("無法執行 {curl}：{e}"))?;
    if !status.success() {
        return Err(format!("下載 yt-dlp 失敗（{curl} 結束碼 {status}）"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
    }
    Ok(dest)
}

// ---- 並行執行 ----

struct Semaphore {
    state: Mutex<usize>,
    cond: Condvar,
    max: usize,
}

impl Semaphore {
    fn new(max: usize) -> Self {
        Semaphore { state: Mutex::new(0), cond: Condvar::new(), max: max.max(1) }
    }
    fn acquire(&self) {
        let mut n = self.state.lock().unwrap();
        while *n >= self.max {
            n = self.cond.wait(n).unwrap();
        }
        *n += 1;
    }
    fn release(&self) {
        let mut n = self.state.lock().unwrap();
        *n = n.saturating_sub(1);
        self.cond.notify_one();
    }
}

fn jitter_secs() -> f64 {
    // 0~3 秒抖動，避免多首同時重試一起打 YouTube。用時間奈秒當亂源即可。
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    (nanos % 3000) as f64 / 1000.0
}

fn sleep_interruptible(secs: f64, cancel: &AtomicBool) -> bool {
    let mut remaining = secs;
    while remaining > 0.0 {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        let step = remaining.min(0.25);
        std::thread::sleep(Duration::from_secs_f64(step));
        remaining -= step;
    }
    !cancel.load(Ordering::Relaxed)
}

fn expand_playlist(
    url: &str,
    playlist_index: usize,
    s: &Settings,
) -> Result<(String, Vec<VideoJob>), String> {
    let output = Command::new(&s.yt_dlp)
        .args(expand_args(url))
        .output()
        .map_err(|e| format!("無法執行 yt-dlp（{}）：{e}", s.yt_dlp.display()))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let (title, jobs) = parse_expand_output(&stdout, playlist_index);
    if jobs.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: String = stderr.lines().last().unwrap_or("無法解析").chars().take(300).collect();
        return Err(tail);
    }
    Ok((title, jobs))
}

enum Outcome {
    Done,
    Skipped,
    Failed,
}

fn download_one(
    job: &VideoJob,
    s: &Settings,
    cancel: &AtomicBool,
    on_event: &(dyn Fn(Event) + Sync),
) -> Outcome {
    let out_dir = s.output_dir.join(safe_name(&job.playlist_title));
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        on_event(Event::Failed { title: job.title.clone(), error: format!("無法建立資料夾：{e}") });
        return Outcome::Failed;
    }
    // 封存檔已有就直接跳過（yt-dlp 也會跳，但先判才能正確計數）
    if s.archive {
        if let Ok(content) = std::fs::read_to_string(archive_path(&s.output_dir, &job.playlist_title)) {
            if archive_contains(&content, &job.video_id) {
                on_event(Event::Skipped { title: job.title.clone() });
                return Outcome::Skipped;
            }
        }
    }

    on_event(Event::Started { title: job.title.clone() });
    let mut last_error = String::new();
    for attempt in 1..=s.whole_video_retries.max(1) {
        if cancel.load(Ordering::Relaxed) {
            return Outcome::Failed;
        }
        match run_yt_dlp_once(job, s, attempt, cancel, on_event) {
            Ok(()) => {
                if s.download_lyrics {
                    rename_lyrics_sidecar(&out_dir, &job.video_id);
                }
                on_event(Event::Done { title: job.title.clone() });
                return Outcome::Done;
            }
            Err(e) => {
                if cancel.load(Ordering::Relaxed) {
                    return Outcome::Failed;
                }
                last_error = e;
                if attempt < s.whole_video_retries.max(1) {
                    let wait = backoff_secs(attempt, is_rate_limited(&last_error)) + jitter_secs();
                    on_event(Event::Retry {
                        title: job.title.clone(),
                        attempt,
                        wait_secs: wait,
                        error: last_error.chars().take(200).collect(),
                    });
                    if !sleep_interruptible(wait, cancel) {
                        return Outcome::Failed;
                    }
                }
            }
        }
    }
    on_event(Event::Failed {
        title: job.title.clone(),
        error: last_error.chars().take(300).collect(),
    });
    Outcome::Failed
}

fn run_yt_dlp_once(
    job: &VideoJob,
    s: &Settings,
    attempt: u32,
    cancel: &AtomicBool,
    on_event: &(dyn Fn(Event) + Sync),
) -> Result<(), String> {
    let mut child: Child = Command::new(&s.yt_dlp)
        .args(download_args(s, job))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("無法執行 yt-dlp（{}）：{e}", s.yt_dlp.display()))?;

    // stderr 收集最後幾行當錯誤訊息
    let stderr_tail = Arc::new(Mutex::new(Vec::<String>::new()));
    let stderr_thread = child.stderr.take().map(|stderr| {
        let tail = Arc::clone(&stderr_tail);
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut t = tail.lock().unwrap();
                t.push(line);
                if t.len() > 5 {
                    t.remove(0);
                }
            }
        })
    });

    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                break;
            }
            if let Some((downloaded, total, speed)) = parse_progress_line(&line) {
                on_event(Event::Progress {
                    title: job.title.clone(),
                    downloaded,
                    total,
                    speed,
                    attempt,
                });
            }
        }
    }
    let status = child.wait().map_err(|e| format!("yt-dlp 等待失敗：{e}"))?;
    if let Some(t) = stderr_thread {
        let _ = t.join();
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("已停止".to_string());
    }
    if status.success() {
        Ok(())
    } else {
        let tail = stderr_tail.lock().unwrap();
        Err(tail
            .last()
            .cloned()
            .unwrap_or_else(|| format!("yt-dlp 結束碼 {status}")))
    }
}

/// 主入口：多歌單並行展開 → 交錯 → 全域影片池並行下載。
pub fn run(
    urls: &[String],
    s: &Settings,
    cancel: &AtomicBool,
    on_event: &(dyn Fn(Event) + Sync),
) -> Stats {
    let urls: Vec<String> = urls
        .iter()
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty())
        .collect();

    // 第一層：歌單並行展開
    let expand_sem = Arc::new(Semaphore::new(s.parallel_playlists));
    let jobs: Arc<Mutex<Vec<VideoJob>>> = Arc::new(Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for (idx, url) in urls.iter().enumerate() {
            let sem = Arc::clone(&expand_sem);
            let jobs = Arc::clone(&jobs);
            scope.spawn(move || {
                sem.acquire();
                let result = expand_playlist(url, idx, s);
                sem.release();
                match result {
                    Ok((title, mut expanded)) => {
                        on_event(Event::PlaylistReady { title, count: expanded.len() });
                        jobs.lock().unwrap().append(&mut expanded);
                    }
                    Err(e) => on_event(Event::PlaylistFailed { url: url.clone(), error: e }),
                }
            });
        }
    });

    let mut jobs = Arc::try_unwrap(jobs)
        .map(|m| m.into_inner().unwrap())
        .unwrap_or_default();
    interleave(&mut jobs);
    let mut stats = Stats { total: jobs.len(), ..Default::default() };
    on_event(Event::Expanded { total: stats.total });
    on_event(Event::JobsListed { jobs: jobs.clone() });

    // 第二層：全域影片池（worker 數 = parallel_videos）
    let queue = Arc::new(Mutex::new(VecDeque::from(jobs)));
    let counters = Arc::new(Mutex::new(Stats::default()));
    let workers = s.parallel_videos.max(1);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let queue = Arc::clone(&queue);
            let counters = Arc::clone(&counters);
            scope.spawn(move || loop {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                let job = queue.lock().unwrap().pop_front();
                let Some(job) = job else { return };
                match download_one(&job, s, cancel, on_event) {
                    Outcome::Done => counters.lock().unwrap().done += 1,
                    Outcome::Skipped => counters.lock().unwrap().skipped += 1,
                    Outcome::Failed => counters.lock().unwrap().failed += 1,
                }
            });
        }
    });

    let c = *counters.lock().unwrap();
    stats.done = c.done;
    stats.skipped = c.skipped;
    stats.failed = c.failed;
    on_event(Event::Finished { stats });
    stats
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(playlist_index: usize, index_in_playlist: usize, id: &str) -> VideoJob {
        VideoJob {
            playlist_title: format!("歌單{playlist_index}"),
            playlist_index,
            video_id: id.to_string(),
            title: format!("歌 {id}"),
            url: format!("https://www.youtube.com/watch?v={id}"),
            index_in_playlist,
        }
    }

    #[test]
    fn backoff_rate_limited_starts_at_30() {
        assert_eq!(backoff_secs(1, true), 30.0);
        assert_eq!(backoff_secs(2, true), 60.0);
        assert_eq!(backoff_secs(3, true), 120.0);
    }

    #[test]
    fn backoff_normal_starts_at_5() {
        assert_eq!(backoff_secs(1, false), 5.0);
        assert_eq!(backoff_secs(2, false), 10.0);
    }

    #[test]
    fn rate_limit_detection() {
        assert!(is_rate_limited("HTTP Error 403: Forbidden"));
        assert!(is_rate_limited("HTTP Error 429: Too Many Requests"));
        assert!(is_rate_limited("Sign in to confirm you're not a bot"));
        assert!(!is_rate_limited("Video unavailable"));
    }

    #[test]
    fn safe_name_replaces_illegal_chars() {
        assert_eq!(safe_name("a/b:c*d?e"), "a_b_c_d_e");
        assert_eq!(safe_name("  歌單.  "), "歌單");
        assert_eq!(safe_name(""), "未命名歌單");
        assert_eq!(safe_name("///"), "___");
    }

    #[test]
    fn interleave_round_robins_playlists() {
        let mut jobs = vec![
            job(0, 1, "a1"), job(0, 2, "a2"), job(0, 3, "a3"),
            job(1, 1, "b1"), job(1, 2, "b2"),
        ];
        interleave(&mut jobs);
        let ids: Vec<&str> = jobs.iter().map(|j| j.video_id.as_str()).collect();
        assert_eq!(ids, ["a1", "b1", "a2", "b2", "a3"]);
    }

    #[test]
    fn archive_lookup() {
        let content = "youtube abc123\nyoutube xyz789\n";
        assert!(archive_contains(content, "abc123"));
        assert!(archive_contains(content, "xyz789"));
        assert!(!archive_contains(content, "abc12"));
        assert!(!archive_contains("", "abc123"));
    }

    #[test]
    fn download_args_mp3_has_thumbnail_and_archive() {
        let mut s = Settings::default();
        s.audio_format = "mp3".to_string();
        let args = download_args(&s, &job(0, 1, "abc123"));
        let joined = args.join(" ");
        assert!(joined.contains("--audio-format mp3"));
        assert!(joined.contains("--embed-thumbnail"));
        assert!(joined.contains("--download-archive"));
        assert!(joined.contains("--continue"));
        assert!(joined.contains("--concurrent-fragments 4"));
        assert!(joined.contains("%(artist,creator,uploader,channel|未知歌手)s - %(title)s"));
        assert!(joined.contains("%(meta_track)s"));
        assert!(joined.contains("%(meta_album)s"));
    }

    #[test]
    fn download_args_best_remuxes_m4a_for_metadata() {
        let mut s = Settings::default();
        s.audio_format = "best".to_string();
        let args = download_args(&s, &job(0, 0, "abc123"));
        let joined = args.join(" ");
        assert!(joined.contains("--audio-format m4a"));
        assert!(joined.contains("%(meta_artist)s"));
        assert!(!args.iter().any(|a| a == "--embed-thumbnail"));
    }

    #[test]
    fn download_args_m4a_no_thumbnail() {
        let mut s = Settings::default();
        s.audio_format = "m4a".to_string();
        let args = download_args(&s, &job(0, 1, "abc123"));
        assert!(args.iter().any(|a| a == "--audio-format"));
        assert!(!args.iter().any(|a| a == "--embed-thumbnail"));
    }

    #[test]
    fn progress_line_parsing() {
        assert_eq!(
            parse_progress_line("PROG\t1048576\t4194304\t524288.5"),
            Some((1048576, 4194304, 524288.5))
        );
        assert_eq!(parse_progress_line("PROG\t100\tNA\tNA"), Some((100, 0, 0.0)));
        assert_eq!(parse_progress_line("[download] 50%"), None);
    }

    #[test]
    fn expand_output_parsing_playlist() {
        let out = "我的歌單\tabc123\t第一首\thttps://www.youtube.com/watch?v=abc123\n\
                   我的歌單\txyz789\t第二首\tNA\n";
        let (title, jobs) = parse_expand_output(out, 2);
        assert_eq!(title, "我的歌單");
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].index_in_playlist, 1);
        assert_eq!(jobs[1].index_in_playlist, 2);
        assert_eq!(jobs[1].url, "https://www.youtube.com/watch?v=xyz789");
        assert_eq!(jobs[0].playlist_index, 2);
    }

    #[test]
    fn quality_tiers() {
        assert_eq!(quality_format_selector("best"), "bestaudio/best");
        assert!(quality_format_selector("medium").contains("abr<=96"));
        assert_eq!(quality_vbr("best"), "0");
        assert_eq!(quality_vbr("low"), "9");
    }

    #[test]
    fn lyrics_args_present() {
        let s = Settings::default();
        let args = download_args(&s, &job(0, 1, "abc123"));
        assert!(args.iter().any(|a| a == "--write-subs"));
        assert!(args.iter().any(|a| a == "--convert-subs"));
    }

    #[test]
    fn library_scan_and_lyrics_rename() {
        let base = std::env::temp_dir().join(format!("ytlib-test-{}", std::process::id()));
        let dir = base.join("我的歌單");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("001 - 第一首 [abc123].mp3"), b"x").unwrap();
        std::fs::write(dir.join("001 - 第一首 [abc123].zh-Hant.lrc"), b"[00:01]hi").unwrap();
        std::fs::write(dir.join(".download-archive.txt"), b"youtube abc123").unwrap();
        let renamed = rename_lyrics_sidecar(&dir, "abc123").unwrap();
        assert!(renamed.ends_with("001 - 第一首 [abc123].lrc"));
        let lib = scan_library(&base);
        assert_eq!(lib.len(), 1);
        assert_eq!(lib[0].title, "第一首");
        assert_eq!(lib[0].playlist, "我的歌單");
        assert!(lib[0].has_lyrics);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn thumbnail_url_format() {
        assert_eq!(
            job(0, 1, "abc123").thumbnail_url(),
            "https://i.ytimg.com/vi/abc123/hqdefault.jpg"
        );
    }

    #[test]
    fn expand_output_parsing_single_video() {
        let out = "NA\tabc123\t單支影片\thttps://www.youtube.com/watch?v=abc123\n";
        let (title, jobs) = parse_expand_output(out, 0);
        assert_eq!(title, "單支影片");
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].index_in_playlist, 0);
    }
}
