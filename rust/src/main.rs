//! YouTube 歌單下載工具 Rust 版。
//!
//! Windows：egui 深色 GUI（近黑底＋紅色強調，質感對照原版
//! YoutubePlaylistDownloader：頂部真分頁頁籤（搜尋／列表／批量下載／
//! 音樂庫／設定／幫助／關於，每頁只渲染該頁）、紅色標題、中央大紅色
//! 下載按鈕、底部紅色按鈕列、設定頁核取方塊），繁中介面。
//! 非 Windows：CLI（核心邏輯共用 lib.rs），方便在 VM 測試。

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    use std::sync::atomic::AtomicBool;
    use yt_playlist_downloader_rust::{find_tool, ffmpeg_name, run, yt_dlp_name, Event, Settings};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut settings = Settings::default();
    let mut urls = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    settings.output_dir = v.into();
                }
            }
            "--format" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    settings.audio_format = v.clone();
                }
            }
            "--videos" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    settings.parallel_videos = v.parse().unwrap_or(4);
                }
            }
            "--quality" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    settings.quality_tier = v.clone();
                }
            }
            "--no-lyrics" => settings.download_lyrics = false,
            "--playlists" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    settings.parallel_playlists = v.parse().unwrap_or(3);
                }
            }
            "-h" | "--help" => {
                println!("用法：yt-playlist-downloader-rust <歌單網址...> [-o 輸出資料夾] [--format mp3|m4a|opus|best] [--videos N] [--playlists N]");
                return;
            }
            other => urls.push(other.to_string()),
        }
        i += 1;
    }
    if urls.is_empty() {
        eprintln!("用法：yt-playlist-downloader-rust <歌單網址...>（--help 看選項）");
        std::process::exit(2);
    }
    match find_tool(yt_dlp_name()) {
        Some(p) => settings.yt_dlp = p,
        None => {
            eprintln!("找不到 yt-dlp：請把 yt-dlp 放在程式同目錄或 PATH。");
            std::process::exit(1);
        }
    }
    if let Some(ffmpeg) = find_tool(ffmpeg_name()) {
        settings.ffmpeg_dir = ffmpeg.parent().map(|p| p.to_path_buf());
    }
    let cancel = AtomicBool::new(false);
    let stats = run(&urls, &settings, &cancel, &|event| match event {
        Event::PlaylistReady { title, count } => println!("歌單就緒：{title}（{count} 首）"),
        Event::PlaylistFailed { url, error } => println!("歌單解析失敗：{url}（{error}）"),
        Event::Expanded { total } => println!("共 {total} 首，開始下載…"),
        Event::Done { title } => println!("完成：{title}"),
        Event::Skipped { title } => println!("跳過（已下載）：{title}"),
        Event::Retry { title, attempt, wait_secs, .. } => {
            println!("重試：{title}（第 {attempt} 次失敗，等 {wait_secs:.0} 秒）")
        }
        Event::Failed { title, error } => println!("失敗：{title}（{error}）"),
        Event::Log(line) => println!("{line}"),
        Event::Progress { .. }
        | Event::Finished { .. }
        | Event::JobsListed { .. }
        | Event::Started { .. } => {}
    });
    println!(
        "結束：完成 {}、跳過 {}、失敗 {}（共 {}）",
        stats.done, stats.skipped, stats.failed, stats.total
    );
}

#[cfg(windows)]
fn main() -> eframe::Result {
    gui::run()
}

#[cfg(windows)]
mod gui {
    use eframe::egui;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::Arc;
    use yt_playlist_downloader_rust::{
        download_yt_dlp, expand_args, ffmpeg_name, find_tool, parse_expand_output,
        run as run_download, scan_library, yt_dlp_name, Event, LibraryEntry, Settings, Stats,
        VideoJob,
    };

    // ---- 配色（深色近黑底 + 紅色強調，對照原版介面質感）----
    const BG: egui::Color32 = egui::Color32::from_rgb(18, 18, 20);
    const PANEL: egui::Color32 = egui::Color32::from_rgb(30, 30, 34);
    const PANEL_LIGHT: egui::Color32 = egui::Color32::from_rgb(42, 42, 48);
    const BORDER: egui::Color32 = egui::Color32::from_rgb(58, 58, 66);
    const TEXT: egui::Color32 = egui::Color32::from_rgb(238, 238, 240);
    const MUTED: egui::Color32 = egui::Color32::from_rgb(160, 160, 168);
    const RED: egui::Color32 = egui::Color32::from_rgb(204, 0, 0);
    const RED_HOVER: egui::Color32 = egui::Color32::from_rgb(230, 26, 26);
    const RED_DARK: egui::Color32 = egui::Color32::from_rgb(140, 0, 0);
    const GREEN: egui::Color32 = egui::Color32::from_rgb(74, 222, 128);
    const AMBER: egui::Color32 = egui::Color32::from_rgb(252, 211, 77);
    const LOG_BG: egui::Color32 = egui::Color32::from_rgb(10, 10, 12);

    /// 真分頁：每頁只渲染該頁內容（對照原版分頁，不是首頁一頁式）。
    #[derive(PartialEq, Clone, Copy)]
    enum Tab {
        Search,
        List,
        Batch,
        Library,
        Settings,
        Help,
        About,
    }

    /// 搜尋頁「解析預覽」結果（yt-dlp expand 的唯讀清單，不下載）。
    struct SearchPreview {
        url: String,
        title: String,
        count: usize,
        titles: Vec<String>,
    }

    #[derive(Clone, Copy, PartialEq)]
    enum SongState {
        Waiting,
        Downloading,
        Done,
        Skipped,
        Failed,
    }

    struct SongCard {
        job: VideoJob,
        state: SongState,
        frac: f32,
        speed: f64,
    }

    struct App {
        tab: Tab,
        urls: String,
        output_dir: String,
        audio_format: String,
        parallel_videos: usize,
        parallel_playlists: usize,
        embed_thumbnail: bool,
        embed_metadata: bool,
        archive: bool,
        running: bool,
        cancel: Arc<AtomicBool>,
        tx: Sender<Event>,
        rx: Receiver<Event>,
        log: Vec<String>,
        stats: Stats,
        speeds: HashMap<String, f64>,
        yt_dlp_path: Option<PathBuf>,
        ffmpeg_path: Option<PathBuf>,
        downloading_tool: bool,
        quality_tier: String,
        download_lyrics: bool,
        cards: Vec<SongCard>,
        covers: HashMap<String, egui::TextureHandle>,
        cover_tx: Sender<(String, egui::ColorImage)>,
        cover_rx: Receiver<(String, egui::ColorImage)>,
        library: Vec<LibraryEntry>,
        // 搜尋頁狀態
        search_url: String,
        search_running: bool,
        search_result: Option<SearchPreview>,
        search_error: Option<String>,
        search_tx: Sender<Result<SearchPreview, String>>,
        search_rx: Receiver<Result<SearchPreview, String>>,
    }

    impl App {
        fn new(cc: &eframe::CreationContext<'_>) -> Self {
            setup_fonts(&cc.egui_ctx);
            setup_style(&cc.egui_ctx);
            let (tx, rx) = channel();
            let (cover_tx, cover_rx) = channel();
            let (search_tx, search_rx) = channel();
            let defaults = Settings::default();
            App {
                tab: Tab::Batch,
                urls: String::new(),
                output_dir: defaults.output_dir.to_string_lossy().into_owned(),
                audio_format: "mp3".to_string(),
                parallel_videos: 4,
                parallel_playlists: 3,
                embed_thumbnail: true,
                embed_metadata: true,
                archive: true,
                running: false,
                cancel: Arc::new(AtomicBool::new(false)),
                tx,
                rx,
                log: vec!["在「批量下載」貼上歌單網址（一行一個，可貼多個），按紅色下載按鈕開始；進度與紀錄在「列表」頁。".to_string()],
                stats: Stats::default(),
                speeds: HashMap::new(),
                yt_dlp_path: find_tool(yt_dlp_name()),
                ffmpeg_path: find_tool(ffmpeg_name()),
                downloading_tool: false,
                quality_tier: "best".to_string(),
                download_lyrics: true,
                cards: Vec::new(),
                covers: HashMap::new(),
                cover_tx,
                cover_rx,
                library: Vec::new(),
                search_url: String::new(),
                search_running: false,
                search_result: None,
                search_error: None,
                search_tx,
                search_rx,
            }
        }

        fn push_log(&mut self, line: String) {
            self.log.push(line);
            if self.log.len() > 500 {
                self.log.drain(0..100);
            }
        }

        fn poll(&mut self, ctx: &egui::Context) {
            while let Ok(result) = self.search_rx.try_recv() {
                self.search_running = false;
                match result {
                    Ok(preview) => {
                        self.search_error = None;
                        self.search_result = Some(preview);
                    }
                    Err(error) => {
                        self.search_result = None;
                        self.search_error = Some(error);
                    }
                }
            }
            while let Ok((id, image)) = self.cover_rx.try_recv() {
                let handle = ctx.load_texture(format!("cover-{id}"), image, egui::TextureOptions::LINEAR);
                self.covers.insert(id, handle);
            }
            while let Ok(event) = self.rx.try_recv() {
                match event {
                    Event::PlaylistReady { title, count } => {
                        self.push_log(format!("歌單就緒：{title}（{count} 首）"))
                    }
                    Event::PlaylistFailed { url, error } => {
                        self.push_log(format!("歌單解析失敗：{url}（{error}）"))
                    }
                    Event::Expanded { total } => {
                        self.stats = Stats { total, ..Default::default() };
                        self.push_log(format!("共 {total} 首，開始下載…"));
                    }
                    Event::JobsListed { jobs } => {
                        self.cards = jobs
                            .iter()
                            .map(|job| SongCard {
                                job: job.clone(),
                                state: SongState::Waiting,
                                frac: 0.0,
                                speed: 0.0,
                            })
                            .collect();
                        self.fetch_covers(&jobs);
                    }
                    Event::Started { title } => {
                        if let Some(card) = self.cards.iter_mut().find(|c| c.job.title == title) {
                            card.state = SongState::Downloading;
                        }
                    }
                    Event::Progress { title, downloaded, total, speed, .. } => {
                        if let Some(card) = self.cards.iter_mut().find(|c| c.job.title == title) {
                            card.state = SongState::Downloading;
                            card.speed = speed;
                            if total > 0 {
                                card.frac = downloaded as f32 / total as f32;
                            }
                        }
                        self.speeds.insert(title, speed);
                    }
                    Event::Done { title } => {
                        self.stats.done += 1;
                        if let Some(card) = self.cards.iter_mut().find(|c| c.job.title == title) {
                            card.state = SongState::Done;
                            card.frac = 1.0;
                        }
                        self.speeds.remove(&title);
                        self.push_log(format!("完成：{title}"));
                    }
                    Event::Skipped { title } => {
                        self.stats.skipped += 1;
                        if let Some(card) = self.cards.iter_mut().find(|c| c.job.title == title) {
                            card.state = SongState::Skipped;
                            card.frac = 1.0;
                        }
                        self.speeds.remove(&title);
                        self.push_log(format!("跳過（已下載）：{title}"));
                    }
                    Event::Retry { title, attempt, wait_secs, error } => self.push_log(format!(
                        "重試：{title}（第 {attempt} 次失敗，等 {wait_secs:.0} 秒；{error}）"
                    )),
                    Event::Failed { title, error } => {
                        self.stats.failed += 1;
                        if let Some(card) = self.cards.iter_mut().find(|c| c.job.title == title) {
                            card.state = SongState::Failed;
                        }
                        self.speeds.remove(&title);
                        self.push_log(format!("失敗：{title}（{error}）"));
                    }
                    Event::Log(line) => {
                        if line == "__tool_done__" {
                            self.downloading_tool = false;
                            self.yt_dlp_path = find_tool(yt_dlp_name());
                        } else {
                            self.push_log(line);
                        }
                    }
                    Event::Finished { stats } => {
                        self.stats = stats;
                        self.running = false;
                        self.speeds.clear();
                        self.push_log(format!(
                            "結束：完成 {}、跳過 {}、失敗 {}（共 {}）",
                            stats.done, stats.skipped, stats.failed, stats.total
                        ));
                    }
                }
            }
        }

        fn start(&mut self, ctx: &egui::Context) {
            let urls: Vec<String> = self
                .urls
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            if urls.is_empty() {
                self.push_log("請先貼上至少一個歌單網址。".to_string());
                return;
            }
            self.yt_dlp_path = find_tool(yt_dlp_name());
            self.ffmpeg_path = find_tool(ffmpeg_name());
            let Some(yt_dlp) = self.yt_dlp_path.clone() else {
                self.push_log(
                    "找不到 yt-dlp.exe：到「設定」頁按「下載 yt-dlp.exe」，或自行放到本程式同目錄。"
                        .to_string(),
                );
                self.tab = Tab::Settings;
                return;
            };
            if self.audio_format != "best" && self.ffmpeg_path.is_none() {
                self.push_log(
                    "警告：找不到 ffmpeg.exe，轉檔會失敗。請把 ffmpeg.exe 放到本程式同目錄（設定頁有說明）。"
                        .to_string(),
                );
            }
            let mut settings = Settings::default();
            settings.output_dir = PathBuf::from(self.output_dir.trim());
            settings.audio_format = self.audio_format.clone();
            settings.parallel_videos = self.parallel_videos;
            settings.parallel_playlists = self.parallel_playlists;
            settings.quality_tier = self.quality_tier.clone();
            settings.download_lyrics = self.download_lyrics;
            settings.embed_thumbnail = self.embed_thumbnail;
            settings.embed_metadata = self.embed_metadata;
            settings.archive = self.archive;
            settings.yt_dlp = yt_dlp;
            settings.ffmpeg_dir = self
                .ffmpeg_path
                .as_ref()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()));

            self.cancel.store(false, Ordering::Relaxed);
            self.running = true;
            // 開始下載後自動切到「列表」頁看進度彙總、歌曲卡片與紀錄。
            self.tab = Tab::List;
            self.cards.clear();
            self.stats = Stats::default();
            self.speeds.clear();
            let cancel = Arc::clone(&self.cancel);
            let tx = self.tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let tx_event = tx.clone();
                let ctx_event = ctx.clone();
                run_download(&urls, &settings, &cancel, &move |event| {
                    let _ = tx_event.send(event);
                    ctx_event.request_repaint();
                });
                ctx.request_repaint();
            });
        }

        /// 搜尋頁：背景呼叫 yt-dlp expand 解析單一網址，只預覽不下載。
        /// 找不到 yt-dlp 或解析失敗都誠實顯示錯誤，不假裝有結果。
        fn start_search_preview(&mut self, ctx: &egui::Context) {
            if self.search_running {
                return;
            }
            let url = self.search_url.trim().to_string();
            if url.is_empty() {
                self.search_result = None;
                self.search_error = Some("請先貼上一個歌單或影片網址。".to_string());
                return;
            }
            self.yt_dlp_path = find_tool(yt_dlp_name());
            let Some(yt_dlp) = self.yt_dlp_path.clone() else {
                self.search_result = None;
                self.search_error = Some(
                    "找不到 yt-dlp.exe，無法解析預覽。請到「設定」頁按「下載 yt-dlp.exe」，或自行放到本程式同目錄後再試。"
                        .to_string(),
                );
                return;
            };
            self.search_running = true;
            self.search_error = None;
            self.search_result = None;
            let tx = self.search_tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let result = std::process::Command::new(&yt_dlp)
                    .args(expand_args(&url))
                    .output()
                    .map_err(|e| format!("無法執行 yt-dlp（{}）：{e}", yt_dlp.display()))
                    .and_then(|output| {
                        let stdout = String::from_utf8_lossy(&output.stdout);
                        let (title, jobs) = parse_expand_output(&stdout, 0);
                        if jobs.is_empty() {
                            let stderr = String::from_utf8_lossy(&output.stderr);
                            let tail: String = stderr
                                .lines()
                                .last()
                                .unwrap_or("yt-dlp 沒有回傳任何歌曲")
                                .chars()
                                .take(300)
                                .collect();
                            Err(format!("解析失敗：{tail}"))
                        } else {
                            Ok(SearchPreview {
                                url: url.clone(),
                                title,
                                count: jobs.len(),
                                titles: jobs.iter().take(50).map(|j| j.title.clone()).collect(),
                            })
                        }
                    });
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        }

        /// 把搜尋頁網址加入批量下載輸入（已存在就不重複加），並切到批量下載頁。
        fn add_search_to_batch(&mut self) {
            let url = self.search_url.trim().to_string();
            if url.is_empty() {
                self.search_error = Some("請先貼上一個歌單或影片網址。".to_string());
                return;
            }
            if !self.urls.lines().any(|line| line.trim() == url) {
                if !self.urls.is_empty() && !self.urls.ends_with('\n') {
                    self.urls.push('\n');
                }
                self.urls.push_str(&url);
                self.urls.push('\n');
            }
            self.tab = Tab::Batch;
        }

        fn download_tool(&mut self, ctx: &egui::Context) {
            if self.downloading_tool {
                return;
            }
            self.downloading_tool = true;
            self.push_log("下載 yt-dlp.exe 中（從 GitHub yt-dlp 官方 Release）…".to_string());
            let tx = self.tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let dest_dir = std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                    .unwrap_or_else(|| PathBuf::from("."));
                match download_yt_dlp(&dest_dir) {
                    Ok(path) => {
                        let _ = tx.send(Event::Log(format!("yt-dlp.exe 已下載：{}", path.display())));
                    }
                    Err(e) => {
                        let _ = tx.send(Event::Log(format!("下載 yt-dlp.exe 失敗：{e}")));
                    }
                }
                let _ = tx.send(Event::Log("__tool_done__".to_string()));
                ctx.request_repaint();
            });
        }

        /// 背景抓封面縮圖（i.ytimg.com 固定網址，curl 下載 + image 解碼）。
        /// 只抓前 80 首避免大歌單打爆；抓不到就顯示紅色音符磚。
        fn fetch_covers(&self, jobs: &[VideoJob]) {
            let tx = self.cover_tx.clone();
            let targets: Vec<(String, String)> = jobs
                .iter()
                .take(80)
                .filter(|j| !self.covers.contains_key(&j.video_id))
                .map(|j| (j.video_id.clone(), j.thumbnail_url()))
                .collect();
            if targets.is_empty() {
                return;
            }
            std::thread::spawn(move || {
                for (id, url) in targets {
                    let Ok(output) = std::process::Command::new("curl.exe")
                        .args(["-sL", "--max-time", "10", &url])
                        .output()
                    else {
                        continue;
                    };
                    if let Ok(img) = image::load_from_memory(&output.stdout) {
                        let thumb = img.thumbnail(112, 63).to_rgba8();
                        let (w, h) = (thumb.width() as usize, thumb.height() as usize);
                        let color = egui::ColorImage::from_rgba_unmultiplied(
                            [w, h],
                            thumb.as_raw(),
                        );
                        if tx.send((id, color)).is_err() {
                            return;
                        }
                    }
                }
            });
        }

        fn total_speed(&self) -> f64 {
            self.speeds.values().sum()
        }
    }

    fn setup_fonts(ctx: &egui::Context) {
        // egui 預設字型沒有中文，載入 Windows 內建微軟正黑體
        for path in [
            r"C:\Windows\Fonts\msjh.ttc",
            r"C:\Windows\Fonts\msjh.ttf",
            r"C:\Windows\Fonts\mingliu.ttc",
        ] {
            if let Ok(bytes) = std::fs::read(path) {
                let mut fonts = egui::FontDefinitions::default();
                fonts
                    .font_data
                    .insert("msjh".to_owned(), egui::FontData::from_owned(bytes).into());
                for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    fonts.families.entry(family).or_default().insert(0, "msjh".to_owned());
                }
                ctx.set_fonts(fonts);
                return;
            }
        }
    }

    fn setup_style(ctx: &egui::Context) {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG;
        visuals.window_fill = PANEL;
        visuals.extreme_bg_color = LOG_BG;
        visuals.faint_bg_color = PANEL;
        visuals.override_text_color = Some(TEXT);
        visuals.selection.bg_fill = RED;
        visuals.selection.stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
        visuals.hyperlink_color = RED_HOVER;
        visuals.window_corner_radius = egui::CornerRadius::same(10);
        visuals.window_stroke = egui::Stroke::new(1.0, BORDER);
        visuals.widgets.noninteractive.bg_fill = PANEL;
        visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0, TEXT);
        visuals.widgets.noninteractive.corner_radius = egui::CornerRadius::same(6);
        visuals.widgets.inactive.bg_fill = PANEL_LIGHT;
        visuals.widgets.inactive.weak_bg_fill = PANEL_LIGHT;
        visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0, TEXT);
        visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(6);
        visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(56, 56, 64);
        visuals.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(56, 56, 64);
        visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
        visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(6);
        visuals.widgets.active.bg_fill = RED;
        visuals.widgets.active.weak_bg_fill = RED;
        visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
        visuals.widgets.active.corner_radius = egui::CornerRadius::same(6);
        visuals.widgets.open.bg_fill = PANEL_LIGHT;
        visuals.widgets.open.corner_radius = egui::CornerRadius::same(6);
        ctx.set_visuals(visuals);
        ctx.all_styles_mut(|style| {
            use egui::{FontFamily, FontId, TextStyle};
            style.text_styles.insert(TextStyle::Heading, FontId::new(24.0, FontFamily::Proportional));
            style.text_styles.insert(TextStyle::Body, FontId::new(15.0, FontFamily::Proportional));
            style.text_styles.insert(TextStyle::Button, FontId::new(15.0, FontFamily::Proportional));
            style.text_styles.insert(TextStyle::Small, FontId::new(12.5, FontFamily::Proportional));
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(14.0, 8.0);
        });
    }

    fn red_button(ui: &mut egui::Ui, text: &str, size: egui::Vec2, font: f32) -> egui::Response {
        ui.add(
            egui::Button::new(
                egui::RichText::new(text).size(font).strong().color(egui::Color32::WHITE),
            )
            .fill(RED)
            .stroke(egui::Stroke::new(1.0, RED_DARK))
            .corner_radius(egui::CornerRadius::same(8))
            .min_size(size),
        )
    }

    fn tab_button(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
        let (fill, color) = if selected {
            (RED, egui::Color32::WHITE)
        } else {
            (PANEL_LIGHT, MUTED)
        };
        ui.add(
            egui::Button::new(egui::RichText::new(label).size(15.0).strong().color(color))
                .fill(fill)
                .corner_radius(egui::CornerRadius::same(6))
                .min_size(egui::vec2(96.0, 36.0)),
        )
    }

    /// 底部紅色按鈕列：目前頁面用亮紅＋白框＋● 明顯標示。
    fn bottom_button(ui: &mut egui::Ui, label: &str, size: egui::Vec2, selected: bool) -> egui::Response {
        let (fill, stroke, text) = if selected {
            (
                RED_HOVER,
                egui::Stroke::new(2.0, egui::Color32::WHITE),
                format!("● {label}"),
            )
        } else {
            (RED, egui::Stroke::new(1.0, RED_DARK), label.to_string())
        };
        ui.add(
            egui::Button::new(
                egui::RichText::new(text).size(15.0).strong().color(egui::Color32::WHITE),
            )
            .fill(fill)
            .stroke(stroke)
            .corner_radius(egui::CornerRadius::same(8))
            .min_size(size),
        )
    }

    fn quality_label(tier: &str) -> &str {
        match tier {
            "high" => "高",
            "medium" => "中",
            "low" => "低",
            _ => "最高",
        }
    }

    fn human_speed(bytes_per_sec: f64) -> String {
        if bytes_per_sec >= 1_048_576.0 {
            format!("{:.1} MB/s", bytes_per_sec / 1_048_576.0)
        } else if bytes_per_sec >= 1024.0 {
            format!("{:.0} KB/s", bytes_per_sec / 1024.0)
        } else {
            format!("{:.0} B/s", bytes_per_sec)
        }
    }

    impl eframe::App for App {
        fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
            let ctx = ui.ctx().clone();
            self.poll(&ctx);
            if self.running || self.search_running {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::same(18)))
                .show(ui, |ui| {
                    // ---- 紅色標題 ----
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, egui::CornerRadius::same(10), RED);
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "▶",
                            egui::FontId::proportional(22.0),
                            egui::Color32::WHITE,
                        );
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new("YouTube 歌單下載工具")
                                    .size(24.0)
                                    .strong()
                                    .color(RED_HOVER),
                            );
                            ui.label(
                                egui::RichText::new("Rust 版 · 多歌單同時下載 · 整首退避重試 · 封存跳過")
                                    .size(12.5)
                                    .color(MUTED),
                            );
                        });
                    });
                    ui.add_space(6.0);

                    // ---- 頂部頁籤（真分頁，每頁只渲染該頁）----
                    ui.horizontal_wrapped(|ui| {
                        if tab_button(ui, "搜尋", self.tab == Tab::Search).clicked() {
                            self.tab = Tab::Search;
                        }
                        if tab_button(ui, "列表", self.tab == Tab::List).clicked() {
                            self.tab = Tab::List;
                        }
                        if tab_button(ui, "批量下載", self.tab == Tab::Batch).clicked() {
                            self.tab = Tab::Batch;
                        }
                        if tab_button(ui, "音樂庫", self.tab == Tab::Library).clicked() {
                            self.tab = Tab::Library;
                            self.library = scan_library(std::path::Path::new(self.output_dir.trim()));
                        }
                        if tab_button(ui, "設定", self.tab == Tab::Settings).clicked() {
                            self.tab = Tab::Settings;
                        }
                        if tab_button(ui, "幫助", self.tab == Tab::Help).clicked() {
                            self.tab = Tab::Help;
                        }
                        if tab_button(ui, "關於", self.tab == Tab::About).clicked() {
                            self.tab = Tab::About;
                        }
                    });
                    ui.separator();

                    // ---- 內容（保留底部按鈕列高度）----
                    let content_height = (ui.available_height() - 64.0).max(200.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), content_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| match self.tab {
                            Tab::Search => self.search_ui(ui, &ctx),
                            Tab::List => self.list_ui(ui),
                            Tab::Batch => self.batch_ui(ui, &ctx),
                            Tab::Library => self.library_ui(ui),
                            Tab::Settings => self.settings_ui(ui, &ctx),
                            Tab::Help => self.help_ui(ui),
                            Tab::About => self.about_ui(ui),
                        },
                    );

                    // ---- 底部紅色按鈕列（設定/首頁/音樂庫/幫助/關於，首頁=批量下載頁）----
                    ui.separator();
                    ui.horizontal(|ui| {
                        let w = (ui.available_width() - 32.0) / 5.0;
                        if bottom_button(ui, "設定", egui::vec2(w, 42.0), self.tab == Tab::Settings).clicked() {
                            self.tab = Tab::Settings;
                        }
                        if bottom_button(ui, "首頁", egui::vec2(w, 42.0), self.tab == Tab::Batch).clicked() {
                            self.tab = Tab::Batch;
                        }
                        if bottom_button(ui, "音樂庫", egui::vec2(w, 42.0), self.tab == Tab::Library).clicked() {
                            self.tab = Tab::Library;
                            self.library = scan_library(std::path::Path::new(self.output_dir.trim()));
                        }
                        if bottom_button(ui, "幫助", egui::vec2(w, 42.0), self.tab == Tab::Help).clicked() {
                            self.tab = Tab::Help;
                        }
                        if bottom_button(ui, "關於", egui::vec2(w, 42.0), self.tab == Tab::About).clicked() {
                            self.tab = Tab::About;
                        }
                    });
                });
        }
    }

    impl App {
        /// 搜尋頁：貼單一網址解析預覽（唯讀，不下載），確認後加入批量下載。
        fn search_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
            ui.label(egui::RichText::new("搜尋 / 解析預覽").size(18.0).strong().color(RED_HOVER));
            ui.label(
                egui::RichText::new(
                    "貼上單一歌單或影片網址，先看歌單標題、首數與前 50 首歌名，確認後再加入批量下載。解析只讀清單，不會下載。",
                )
                .color(MUTED),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.search_url)
                    .desired_width(f32::INFINITY)
                    .font(egui::FontId::proportional(16.0))
                    .hint_text("https://www.youtube.com/playlist?list=…"),
            );
            ui.horizontal(|ui| {
                let parse = ui.add_enabled(
                    !self.search_running,
                    egui::Button::new(
                        egui::RichText::new(if self.search_running { "解析中…" } else { "解析預覽" })
                            .size(16.0)
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(RED)
                    .stroke(egui::Stroke::new(1.0, RED_DARK))
                    .corner_radius(egui::CornerRadius::same(8))
                    .min_size(egui::vec2(180.0, 46.0)),
                );
                if parse.clicked() {
                    self.start_search_preview(ctx);
                }
                let add = ui.add_enabled(
                    !self.search_url.trim().is_empty(),
                    egui::Button::new(
                        egui::RichText::new("加入批量下載").size(16.0).strong(),
                    )
                    .fill(PANEL_LIGHT)
                    .corner_radius(egui::CornerRadius::same(8))
                    .min_size(egui::vec2(180.0, 46.0)),
                );
                if add.clicked() {
                    self.add_search_to_batch();
                }
                if self.search_running {
                    ui.spinner();
                    ui.label(egui::RichText::new("呼叫 yt-dlp 解析中…").color(AMBER));
                }
            });

            if let Some(error) = &self.search_error {
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(egui::Stroke::new(1.0, RED))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(error).color(RED_HOVER));
                    });
            }

            if let Some(preview) = &self.search_result {
                ui.separator();
                ui.label(
                    egui::RichText::new(format!("{}（{} 首）", preview.title, preview.count))
                        .size(17.0)
                        .strong(),
                );
                ui.label(
                    egui::RichText::new(&preview.url).size(12.5).color(MUTED),
                );
                if preview.count > preview.titles.len() {
                    ui.label(
                        egui::RichText::new(format!(
                            "只顯示前 {} 首（共 {} 首）",
                            preview.titles.len(),
                            preview.count
                        ))
                        .size(12.5)
                        .color(MUTED),
                    );
                }
                egui::ScrollArea::vertical()
                    .id_salt("search-preview-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        for (i, title) in preview.titles.iter().enumerate() {
                            ui.label(format!("{:>3}. {}", i + 1, title));
                        }
                    });
            } else if !self.search_running && self.search_error.is_none() {
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("還沒有預覽結果。貼上網址後按「解析預覽」。")
                        .color(MUTED),
                );
            }
        }

        /// 批量下載頁（首頁）：只放中央大輸入框、大紅開始按鈕、停止與一行唯讀摘要。
        /// 格式/音質/並行/輸出資料夾等設定控件都在「設定」頁，這裡不重複。
        fn batch_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
            // 整頁可捲動：小視窗高度時大輸入框+按鈕+摘要不會壓到底部按鈕列。
            egui::ScrollArea::vertical()
                .id_salt("batch-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
            ui.add_space(10.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new("批量下載").size(20.0).strong().color(RED_HOVER),
                );
                ui.label(
                    egui::RichText::new("歌單網址一行一個，可貼多個歌單同時下載")
                        .color(MUTED),
                );
            });
            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::multiline(&mut self.urls)
                    .desired_rows(10)
                    .desired_width(f32::INFINITY)
                    .font(egui::FontId::proportional(16.0))
                    .hint_text(
                        "https://www.youtube.com/playlist?list=…\nhttps://www.youtube.com/playlist?list=…",
                    ),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let big_w = (ui.available_width() - 140.0).max(200.0);
                let start = red_button(
                    ui,
                    if self.running { "下載中…（進度在「列表」頁）" } else { "▶ 開始下載" },
                    egui::vec2(big_w, 60.0),
                    21.0,
                );
                if start.clicked() && !self.running {
                    self.start(ctx);
                }
                let stop = ui.add_enabled(
                    self.running,
                    egui::Button::new(egui::RichText::new("■ 停止").size(16.0).strong())
                        .fill(PANEL_LIGHT)
                        .corner_radius(egui::CornerRadius::same(8))
                        .min_size(egui::vec2(120.0, 60.0)),
                );
                if stop.clicked() {
                    self.cancel.store(true, Ordering::Relaxed);
                    self.push_log("停止中…（已完成的保留，未完成的下次重跑會續傳/跳過）".to_string());
                }
            });
            ui.add_space(4.0);
            // 一行唯讀狀態摘要（要改到「設定」頁）
            egui::Frame::new()
                .fill(PANEL)
                .stroke(egui::Stroke::new(1.0, BORDER))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "格式 {} · 音質 {} · 同時下載 {} 首 · 輸出資料夾 {}",
                            self.audio_format,
                            quality_label(&self.quality_tier),
                            self.parallel_videos,
                            self.output_dir
                        ))
                        .size(13.5)
                        .color(MUTED),
                    );
                });
            if let Some(last) = self.log.last() {
                ui.label(egui::RichText::new(last).size(13.0).color(AMBER));
            }
            ui.label(
                egui::RichText::new("開始後會自動切到「列表」頁看每首進度與紀錄；格式、音質、輸出資料夾在「設定」頁改。")
                    .size(12.5)
                    .color(MUTED),
            );
                });
        }

        /// 列表頁：進度彙總＋歌曲卡片列表＋紀錄（原首頁下半部整段搬來）。
        fn list_ui(&mut self, ui: &mut egui::Ui) {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("下載列表").size(18.0).strong().color(RED_HOVER),
                );
                if self.running {
                    ui.spinner();
                    ui.label(egui::RichText::new("下載中").color(AMBER));
                    if ui.button("■ 停止").clicked() {
                        self.cancel.store(true, Ordering::Relaxed);
                        self.push_log(
                            "停止中…（已完成的保留，未完成的下次重跑會續傳/跳過）".to_string(),
                        );
                    }
                }
            });

            // ---- 進度彙總 ----
            let finished = self.stats.done + self.stats.skipped + self.stats.failed;
            let frac = if self.stats.total > 0 {
                finished as f32 / self.stats.total as f32
            } else {
                0.0
            };
            ui.add(
                egui::ProgressBar::new(frac)
                    .fill(RED)
                    .text(format!("{finished} / {}", self.stats.total))
                    .desired_height(22.0),
            );
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("完成 {}", self.stats.done)).color(GREEN));
                ui.label(egui::RichText::new(format!("跳過 {}", self.stats.skipped)).color(MUTED));
                ui.label(egui::RichText::new(format!("失敗 {}", self.stats.failed)).color(RED_HOVER));
                ui.label(
                    egui::RichText::new(format!(
                        "下載中 {} 首 · 總速度 {}",
                        self.speeds.len(),
                        human_speed(self.total_speed())
                    ))
                    .color(AMBER),
                );
            });

            if self.cards.is_empty() && !self.running {
                ui.label(
                    egui::RichText::new(
                        "還沒有下載任務。到「批量下載」貼上歌單網址按開始，或先到「搜尋」解析預覽。",
                    )
                    .color(MUTED),
                );
                if red_button(ui, "去批量下載", egui::vec2(180.0, 42.0), 15.0).clicked() {
                    self.tab = Tab::Batch;
                }
            }

            // ---- 歌曲卡片列表（封面、每首進度、已下載標記）----
            let remaining = ui.available_height();
            let cards_height = if self.cards.is_empty() {
                0.0
            } else {
                (remaining - 170.0).max(110.0)
            };
            if !self.cards.is_empty() {
                egui::ScrollArea::vertical()
                    .id_salt("song-cards")
                    .max_height(cards_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        for card in &self.cards {
                            egui::Frame::new()
                                .fill(PANEL)
                                .stroke(egui::Stroke::new(1.0, BORDER))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        // 封面縮圖（抓不到顯示紅色音符磚）
                                        if let Some(tex) = self.covers.get(&card.job.video_id) {
                                            ui.add(
                                                egui::Image::new(tex)
                                                    .fit_to_exact_size(egui::vec2(84.0, 47.0))
                                                    .corner_radius(6),
                                            );
                                        } else {
                                            let (rect, _) = ui.allocate_exact_size(
                                                egui::vec2(84.0, 47.0),
                                                egui::Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                rect,
                                                egui::CornerRadius::same(6),
                                                RED_DARK,
                                            );
                                            ui.painter().text(
                                                rect.center(),
                                                egui::Align2::CENTER_CENTER,
                                                "♪",
                                                egui::FontId::proportional(24.0),
                                                egui::Color32::WHITE,
                                            );
                                        }
                                        ui.vertical(|ui| {
                                            ui.label(
                                                egui::RichText::new(&card.job.title)
                                                    .size(14.5)
                                                    .strong(),
                                            );
                                            let (state_text, state_color) = match card.state {
                                                SongState::Waiting => ("等待中".to_string(), MUTED),
                                                SongState::Downloading => (
                                                    format!(
                                                        "下載中 {:.0}% · {}",
                                                        card.frac * 100.0,
                                                        human_speed(card.speed)
                                                    ),
                                                    AMBER,
                                                ),
                                                SongState::Done => ("✓ 已下載".to_string(), GREEN),
                                                SongState::Skipped => {
                                                    ("✓ 已下載（跳過）".to_string(), GREEN)
                                                }
                                                SongState::Failed => ("✗ 失敗".to_string(), RED_HOVER),
                                            };
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(&card.job.playlist_title)
                                                        .size(12.0)
                                                        .color(MUTED),
                                                );
                                                ui.label(
                                                    egui::RichText::new(state_text)
                                                        .size(12.0)
                                                        .color(state_color),
                                                );
                                            });
                                            ui.add(
                                                egui::ProgressBar::new(card.frac)
                                                    .fill(RED)
                                                    .desired_height(6.0),
                                            );
                                        });
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    });
            }

            // ---- 紀錄 ----
            ui.label(egui::RichText::new("紀錄").size(14.0).strong().color(MUTED));
            let log_height = (ui.available_height() - 12.0).max(70.0);
            egui::Frame::new()
                .fill(LOG_BG)
                .stroke(egui::Stroke::new(1.0, BORDER))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("log-scroll")
                        .max_height(log_height)
                        .auto_shrink([false, false])
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            for line in &self.log {
                                ui.label(egui::RichText::new(line).size(13.5).color(TEXT));
                            }
                        });
                });
        }

        fn settings_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
            egui::ScrollArea::vertical()
                .id_salt("settings-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("下載設定").size(18.0).strong().color(RED_HOVER));
                    ui.horizontal(|ui| {
                        ui.label("輸出資料夾");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.output_dir)
                                .desired_width(ui.available_width() - 90.0),
                        );
                    });
                    ui.label("格式（決定存成哪種檔案、要不要轉檔）");
                    for (fmt, label, note) in [
                        (
                            "mp3",
                            "MP3 ★推薦（相容／嵌封面優先）",
                            "相容性最好，幾乎所有播放器、車機都能播；需 ffmpeg 轉檔，音質略降、檔案通常較大；可嵌入封面縮圖。",
                        ),
                        (
                            "m4a",
                            "M4A",
                            "AAC 編碼，相容性好（Apple 裝置與多數播放器）；需 ffmpeg 轉檔，檔案大小中等；不嵌入封面。",
                        ),
                        (
                            "opus",
                            "OPUS",
                            "來源約 160k 等級，音質好、檔案小；需 ffmpeg 轉檔，相容性較低，部分車機／舊播放器不支援；不嵌入封面。",
                        ),
                        (
                            "best",
                            "best（最佳音質）★推薦（音質優先）",
                            "原始串流直接存檔、不轉檔，音質最好（沒有二次損失）；檔案大小依來源（常見 .webm／.m4a），能不能播看播放器支援；不嵌入封面。",
                        ),
                    ] {
                        ui.radio_value(&mut self.audio_format, fmt.to_string(), label);
                        ui.indent(fmt, |ui| {
                            ui.label(egui::RichText::new(note).size(12.5).color(MUTED));
                        });
                    }
                    egui::Frame::new()
                        .fill(PANEL)
                        .stroke(egui::Stroke::new(1.0, BORDER))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(
                                    "推薦怎麼選：音質優先選 best（最佳音質）——不轉檔、不再損失；\
                                     相容／嵌封面優先選 MP3——到處都能播又能嵌封面，代價是轉檔音質略降、檔案較大。\
                                     M4A／OPUS 介於兩者之間，看你的播放裝置支援哪種。",
                                )
                                .size(13.0)
                                .color(AMBER),
                            );
                            ui.label(
                                egui::RichText::new(
                                    "注意：格式 ≠ 下方的「音質分級」。格式決定檔案類型與要不要轉檔；\
                                     音質分級決定抓多高碼率的來源（轉檔時也影響轉檔品質）。\
                                     best＋最高＝原始最高碼率、不轉檔。",
                                )
                                .size(12.5)
                                .color(MUTED),
                            );
                        });
                    ui.checkbox(&mut self.embed_thumbnail, "嵌入縮圖（僅 mp3）");
                    ui.checkbox(&mut self.embed_metadata, "嵌入 metadata（標題/演出者等）");
                    ui.checkbox(&mut self.archive, "封存檔跳過已下載（重跑不重下）");
                    ui.checkbox(
                        &mut self.download_lyrics,
                        "歌詞 .lrc sidecar（抓字幕轉換；沒字幕的歌就沒有，YouTube Music 同步歌詞抓不到）",
                    );
                    ui.horizontal(|ui| {
                        ui.label("音質分級");
                        for (tier, label) in
                            [("best", "最高"), ("high", "高"), ("medium", "中"), ("low", "低")]
                        {
                            ui.radio_value(&mut self.quality_tier, tier.to_string(), label);
                        }
                    });
                    ui.label(
                        egui::RichText::new(
                            "音質分級影響來源格式上限與轉檔品質；YouTube 音訊來源上限約 opus 160k，選最高也不會超過來源。",
                        )
                        .size(12.5)
                        .color(MUTED),
                    );
                    ui.horizontal(|ui| {
                        ui.label("同時展開歌單");
                        ui.add(egui::Slider::new(&mut self.parallel_playlists, 1..=6).text("個"));
                    });
                    ui.horizontal(|ui| {
                        ui.label("同時下載影片");
                        ui.add(egui::Slider::new(&mut self.parallel_videos, 1..=8).text("首"));
                    });
                    ui.label(
                        egui::RichText::new(
                            "並行數不要開太高：同時 4 首是平衡點，開太高更容易被 YouTube 限流（403/429），反而變慢。",
                        )
                        .size(12.5)
                        .color(MUTED),
                    );
                    ui.add_space(8.0);
                    ui.separator();
                    ui.label(egui::RichText::new("外部工具（非內嵌，誠實說明）").size(18.0).strong().color(RED_HOVER));
                    ui.label(
                        "本程式呼叫 yt-dlp 子程序下載、ffmpeg 轉檔，兩者都不是內嵌在 exe 裡。\
                         程式先找 exe 同目錄，再找 PATH。",
                    );
                    match &self.yt_dlp_path {
                        Some(p) => {
                            ui.label(egui::RichText::new(format!("yt-dlp：{}", p.display())).color(GREEN));
                        }
                        None => {
                            ui.label(egui::RichText::new("yt-dlp：找不到").color(RED_HOVER));
                        }
                    }
                    match &self.ffmpeg_path {
                        Some(p) => {
                            ui.label(egui::RichText::new(format!("ffmpeg：{}", p.display())).color(GREEN));
                        }
                        None => {
                            ui.label(
                                egui::RichText::new(
                                    "ffmpeg：找不到（轉檔需要；請到 gyan.dev 下載 ffmpeg-release-essentials，\
                                     把 ffmpeg.exe 放到本程式同目錄）",
                                )
                                .color(AMBER),
                            );
                        }
                    }
                    ui.horizontal(|ui| {
                        if red_button(
                            ui,
                            if self.downloading_tool { "下載中…" } else { "下載 yt-dlp.exe 到本程式同目錄" },
                            egui::vec2(320.0, 42.0),
                            14.0,
                        )
                        .clicked()
                        {
                            self.download_tool(ctx);
                        }
                        if ui.button("重新偵測工具").clicked() {
                            self.yt_dlp_path = find_tool(yt_dlp_name());
                            self.ffmpeg_path = find_tool(ffmpeg_name());
                        }
                    });
                });
        }

        fn library_ui(&mut self, ui: &mut egui::Ui) {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("本機音樂庫（{} 首）", self.library.len()))
                        .size(18.0)
                        .strong()
                        .color(RED_HOVER),
                );
                if ui.button("重新掃描").clicked() {
                    self.library = scan_library(std::path::Path::new(self.output_dir.trim()));
                }
            });
            ui.label(
                egui::RichText::new(format!("掃描資料夾：{}", self.output_dir))
                    .size(12.5)
                    .color(MUTED),
            );
            if self.library.is_empty() {
                ui.label("還沒有已下載的歌。下載完成後回來這裡看，或確認輸出資料夾路徑。");
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("library-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    for entry in &self.library {
                        egui::Frame::new()
                            .fill(PANEL)
                            .stroke(egui::Stroke::new(1.0, BORDER))
                            .corner_radius(egui::CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::vec2(48.0, 48.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter()
                                        .rect_filled(rect, egui::CornerRadius::same(8), RED_DARK);
                                    ui.painter().text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "♪",
                                        egui::FontId::proportional(22.0),
                                        egui::Color32::WHITE,
                                    );
                                    ui.vertical(|ui| {
                                        ui.label(
                                            egui::RichText::new(&entry.title).size(14.5).strong(),
                                        );
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new(&entry.playlist)
                                                    .size(12.0)
                                                    .color(MUTED),
                                            );
                                            ui.label(
                                                egui::RichText::new("✓ 已下載")
                                                    .size(12.0)
                                                    .color(GREEN),
                                            );
                                            if entry.has_lyrics {
                                                ui.label(
                                                    egui::RichText::new("歌詞 .lrc")
                                                        .size(12.0)
                                                        .color(AMBER),
                                                );
                                            }
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{:.1} MB",
                                                    entry.size_bytes as f64 / 1_048_576.0
                                                ))
                                                .size(12.0)
                                                .color(MUTED),
                                            );
                                        });
                                    });
                                });
                            });
                        ui.add_space(4.0);
                    }
                });
        }

        fn help_ui(&mut self, ui: &mut egui::Ui) {
            egui::ScrollArea::vertical()
                .id_salt("help-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("使用說明").size(18.0).strong().color(RED_HOVER));
                    for line in [
                        "1.（可選）先到「搜尋」貼單一網址按「解析預覽」看歌單內容，再按「加入批量下載」。",
                        "2. 在「批量下載」貼上歌單網址，一行一個，可一次貼多個歌單。",
                        "3. 格式（mp3/m4a/opus/best；best 不轉檔）、音質、同時下載數（預設 4）與輸出資料夾在「設定」頁選。",
                        "4. 按紅色「開始下載」，會自動切到「列表」頁看每首進度、封面與紀錄。多個歌單會同時展開、交錯下載，不是跑完一個才下一個。",
                        "5. 中斷後重跑同一批網址：已下載的由封存檔跳過，未完成的 .part 續傳。",
                        "6. 遇到 403/429 限流會自動退避重試（30 秒起跳），不用手動重按。",
                        "7. 首次使用若找不到 yt-dlp.exe，到「設定」頁一鍵下載；ffmpeg 需自行放置（設定頁有說明）。下載完的歌在「音樂庫」頁看。",
                        "請只下載你有權下載的內容，並遵守 YouTube 服務條款與著作權法。",
                    ] {
                        ui.label(line);
                    }
                });
        }

        fn about_ui(&mut self, ui: &mut egui::Ui) {
            ui.label(egui::RichText::new("關於").size(18.0).strong().color(RED_HOVER));
            ui.label("YouTube 歌單下載工具 Rust 版 v0.1.0");
            ui.label(
                "以 yt-dlp 為核心重寫，解決原版 YoutubePlaylistDownloader 的單線程與無重試問題：\
                 多歌單同時下載、全域並行池、整首指數退避重試、封存跳過、.part 續傳。",
            );
            ui.label("與 Python / Electron 版功能對照，差異在 README 的 Rust 版段落。");
            ui.label(
                egui::RichText::new("下載核心 yt-dlp（Unlicense）、轉檔 ffmpeg；本程式不內嵌兩者，見設定頁。")
                    .color(MUTED),
            );
        }
    }

    /// 程式圖示（64x64 程序繪製，與 assets/icon.ico 黑底紅版一致）：
    /// 黑色圓角底、中央紅色圓角矩形＋白色播放三角、
    /// 右下白色圓環徽章＋紅色向下箭頭。
    fn make_icon() -> egui::IconData {
        let size = 64usize;
        let mut rgba = vec![0u8; size * size * 4];
        // 點是否在圓角矩形 [x0,x1]x[y0,y1]（圓角半徑 r）內
        let in_rounded = |cx: f32, cy: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
            let nx = cx.clamp(x0 + r, x1 - r);
            let ny = cy.clamp(y0 + r, y1 - r);
            (cx - nx) * (cx - nx) + (cy - ny) * (cy - ny) <= r * r
        };
        for y in 0..size {
            for x in 0..size {
                let idx = (y * size + x) * 4;
                let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                // 黑色圓角底（外框外透明）
                if !in_rounded(cx, cy, 0.0, 0.0, 64.0, 64.0, 13.0) {
                    continue;
                }
                // 底色近黑；最外圈一圈淡邊，深色工作列上才看得出輪廓
                let mut color = if in_rounded(cx, cy, 1.5, 1.5, 62.5, 62.5, 12.0) {
                    (18, 16, 18)
                } else {
                    (130, 95, 95)
                };
                // 中央紅色圓角矩形
                if in_rounded(cx, cy, 9.0, 20.0, 48.0, 44.0, 7.0) {
                    color = (220, 26, 32);
                }
                // 白色播放三角：頂點 (25,26) (25,38) (36,32)
                if cx >= 25.0 && cx <= 36.0 && (cy - 32.0).abs() <= (36.0 - cx) * 6.0 / 11.0 {
                    color = (255, 255, 255);
                }
                // 右下徽章：白環＋黑底圓（圓心 (46,46)、外半徑 12.5、環厚 2）
                let badge_dist =
                    ((cx - 46.0) * (cx - 46.0) + (cy - 46.0) * (cy - 46.0)).sqrt();
                if badge_dist <= 12.5 {
                    color = if badge_dist >= 10.5 {
                        (255, 255, 255)
                    } else {
                        (18, 16, 18)
                    };
                    // 紅色向下箭頭：圓頭直桿＋三角箭頭
                    let in_shaft = (43.8..=48.2).contains(&cx) && (39.5..=47.5).contains(&cy);
                    let in_cap =
                        (cx - 46.0) * (cx - 46.0) + (cy - 39.5) * (cy - 39.5) <= 2.2 * 2.2;
                    let in_head = (46.5..=52.5).contains(&cy)
                        && (cx - 46.0).abs() <= 52.5 - cy;
                    if in_shaft || in_cap || in_head {
                        color = (220, 26, 32);
                    }
                    // 箭頭下方白色托盤線
                    if (41.0..=51.0).contains(&cx) && (53.8..=55.2).contains(&cy) {
                        color = (255, 255, 255);
                    }
                }
                rgba[idx] = color.0;
                rgba[idx + 1] = color.1;
                rgba[idx + 2] = color.2;
                rgba[idx + 3] = 255;
            }
        }
        egui::IconData { rgba, width: size as u32, height: size as u32 }
    }

    pub fn run() -> eframe::Result {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("YouTube 歌單下載工具 Rust 版 v0.1.0")
                .with_inner_size([920.0, 720.0])
                .with_min_inner_size([640.0, 540.0])
                .with_icon(make_icon()),
            ..Default::default()
        };
        eframe::run_native(
            "YouTube 歌單下載工具 Rust 版",
            options,
            Box::new(|cc| Ok(Box::new(App::new(cc)))),
        )
    }
}
