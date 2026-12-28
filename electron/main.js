// YouTube 歌單多線程下載工具 — Electron 版（exe 內嵌 yt-dlp.exe + ffmpeg.exe）
// 邏輯對照 Python 版 core.py：歌單並行展開 → 影片交錯進全域池 → 整首退避重試。
const { app, BrowserWindow, ipcMain, dialog, shell } = require('electron');
const { spawn } = require('child_process');
const path = require('path');
const fs = require('fs');

let win = null;
let cancelled = false;
const children = new Set();

function binPath(name) {
  const base = app.isPackaged ? process.resourcesPath : __dirname;
  return path.join(base, 'bin', name);
}
function send(type, data) { if (win && !win.isDestroyed()) win.webContents.send('event', { type, ...data }); }
function safe(name) {
  return (name || '未命名歌單').replace(/[<>:\"/\\|?*]/g, '_').trim().replace(/\.+$/, '').slice(0, 120) || '未命名歌單';
}
function runProc(args, opts = {}) {
  return new Promise((resolve) => {
    const env = { ...process.env, ELECTRON_RUN_AS_NODE: '1' };
    const p = spawn(binPath('yt-dlp.exe'), args, { env, windowsHide: true, ...opts });
    children.add(p);
    let out = '', err = '';
    p.stdout.on('data', d => { out += d; if (opts.onLine) d.toString().split(/\r?\n/).forEach(l => l && opts.onLine(l)); });
    p.stderr.on('data', d => { err += d; });
    p.on('error', e => { children.delete(p); resolve({ code: -1, out, err: String(e) }); });
    p.on('close', code => { children.delete(p); resolve({ code, out, err }); });
  });
}
const baseArgs = s => [
  '--no-warnings', '--retries', '10', '--fragment-retries', '10',
  '--extractor-retries', '5', '--continue', '--concurrent-fragments', '4',
  '--socket-timeout', '30', '--ffmpeg-location', path.dirname(binPath('ffmpeg.exe')),
  '--js-runtimes', `node:${process.execPath}`,
];
async function expand(url, s) {
  const r = await runProc([...baseArgs(s), '--flat-playlist', '-J', '--ignore-errors', url]);
  if (r.code !== 0 && !r.out) throw new Error((r.err || '無法解析').slice(0, 300));
  const info = JSON.parse(r.out);
  if (!info.entries) return { title: info.title || '單支影片', videos: [info] };
  return { title: info.title || '未命名歌單', videos: info.entries.filter(e => e && e.id) };
}
async function downloadOne(job, s) {
  const outDir = path.join(s.outputDir, safe(job.playlistTitle));
  fs.mkdirSync(outDir, { recursive: true });
  const tmpl = '%(artist,creator,uploader,channel|未知歌手)s - %(track,title)s.%(ext)s';
  for (let attempt = 1; attempt <= 3; attempt++) {
    if (cancelled) return 'failed';
    const args = [...baseArgs(s), '--no-playlist', '-f', 'bestaudio/best',
      '-o', path.join(outDir, tmpl), '--newline',
      '--download-archive', path.join(outDir, '.download-archive.txt'),
      '--progress-template', 'download:PROG %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.speed)s'];
    args.push('-x', '--audio-format', ['mp3','opus'].includes(s.format) ? s.format : 'm4a', '--audio-quality', '0');
    const esc = v => String(v).replace(/%/g, '%%').replace(/:/g, '\\:');
    // 對齊原版 TagMusicFile：專輯取原音樂專輯（yt-dlp album 欄位，源自
    // Auto-generated 描述）；拿不到 album 時才 fallback 歌單名（原版
    // TagFileBasedOnTitle 行為）。標題取 track（歌名），缺失退影片標題。
    args.push('--parse-metadata', '%(track,title)s:%(meta_title)s',
      '--parse-metadata', '%(artist,creator,uploader,channel|未知歌手)s:%(meta_artist)s',
      '--parse-metadata', `%(album|${esc(job.playlistTitle)})s:%(meta_album)s`,
      '--parse-metadata', `${Math.max(1, job.index || 1)}:%(meta_track)s`,
      '--embed-metadata');
    // 封面三格式都嵌（v1.0.1 只嵌 mp3，預設 m4a 沒封面是 bug）；轉 jpg 確保 m4a covr 相容
    args.push('--embed-thumbnail', '--convert-thumbnails', 'jpg');
    args.push(job.url);
    let sawDownload = false;
    const r = await runProc(args, { onLine: line => {
      const m = line.match(/^PROG (\d+) (\S+) (\S+)/);
      if (m) { sawDownload = true; send('progress', { key: job.key, id: job.id, title: job.title, downloaded: +m[1], total: parseFloat(m[2]) || 0, speed: parseFloat(m[3]) || 0 }); }
      if (/has already been recorded in the archive/.test(line)) sawDownload = false;
    }});
    if (cancelled) return 'failed';
    if (r.code === 0) { send(sawDownload ? 'done' : 'skipped', { key: job.key, id: job.id, title: job.title }); return sawDownload ? 'done' : 'skipped'; }
    const errText = (r.err + r.out).slice(-400);
    if (attempt < 3) {
      const limited = /403|429|too many requests|rate limit|sign in to confirm/i.test(errText);
      const wait = (limited ? 30 : 5) * Math.pow(2, attempt - 1) + Math.random() * 3;
      send('retry', { key: job.key, title: job.title, attempt, wait: Math.round(wait) });
      await new Promise(res => setTimeout(res, wait * 1000));
    } else send('failed', { key: job.key, id: job.id, title: job.title, error: errText.slice(0, 200) });
  }
  return 'failed';
}
async function pool(items, n, fn) {
  const results = []; let i = 0;
  await Promise.all(Array.from({ length: Math.max(1, n) }, async () => {
    while (i < items.length && !cancelled) { const idx = i++; results[idx] = await fn(items[idx]); }
  }));
  return results;
}
ipcMain.handle('pick-folder', async () => {
  const r = await dialog.showOpenDialog(win, { properties: ['openDirectory', 'createDirectory'] });
  return r.canceled ? null : r.filePaths[0];
});
ipcMain.handle('default-dir', () => path.join(app.getPath('music'), 'YouTube下載'));
ipcMain.handle('preview', async (_e, url) => {
  const { title, videos } = await expand(String(url).trim(), {});
  return {
    title, count: videos.length,
    videos: videos.slice(0, 100).map(v => ({ title: v.title || v.id, id: v.id || '' })),
  };
});
ipcMain.handle('start', async (_e, s) => {
  cancelled = false;
  const urls = s.urls.filter(u => u.trim());
  let jobs = [];
  await pool(urls.map((u, i) => ({ u, i })), s.parallelPlaylists, async ({ u, i }) => {
    try {
      const { title, videos } = await expand(u, s);
      send('playlist_ready', { title, count: videos.length });
      videos.forEach((v, vi) => jobs.push({
        playlistTitle: title, playlistIndex: i, title: v.title || v.id,
        id: v.id || '', key: `${i}-${vi}-${v.id || vi}`,
        url: v.url || `https://www.youtube.com/watch?v=${v.id}`,
        index: videos.length > 1 ? vi + 1 : 0,
      }));
    } catch (e) { send('playlist_failed', { url: u, error: String(e).slice(0, 200) }); }
  });
  jobs.sort((a, b) => (a.index - b.index) || (a.playlistIndex - b.playlistIndex));
  jobs.forEach(j => send('queued', { key: j.key, id: j.id, title: j.title, playlist: j.playlistTitle }));
  send('expanded', { total: jobs.length });
  const stats = { total: jobs.length, done: 0, skipped: 0, failed: 0 };
  await pool(jobs, s.parallelVideos, async job => {
    const r = await downloadOne(job, s);
    stats[r === 'done' ? 'done' : r === 'skipped' ? 'skipped' : 'failed']++;
    send('stats', { ...stats });
  });
  send('finished', { ...stats, cancelled });
  return stats;
});
ipcMain.handle('stop', () => {
  cancelled = true;
  for (const p of children) { try { p.kill(); } catch (_) {} }
});
function createWindow() {
  win = new BrowserWindow({
    width: 960, height: 880, minWidth: 760, minHeight: 600,
    title: 'YouTube 歌單下載（多歌單多線程）',
    webPreferences: { nodeIntegration: true, contextIsolation: false },
  });
  win.removeMenu();
  win.webContents.setWindowOpenHandler(({ url }) => {
    if (url.startsWith('http')) shell.openExternal(url);
    return { action: 'deny' };
  });
  win.loadFile(path.join(__dirname, 'index.html'));
}
async function checkUpdate() {
  try {
    const r = await fetch('https://api.github.com/repos/tsengmo/yt-playlist-downloader/releases/latest',
      { headers: { 'User-Agent': 'yt-playlist-downloader' }, signal: AbortSignal.timeout(3000) });
    if (!r.ok) return;
    const d = await r.json();
    const tag = String(d.tag_name || '').replace(/^v/, '');
    const cur = app.getVersion();
    const newer = tag.split('.').map(Number).some((n, i) => n > (cur.split('.').map(Number)[i] || 0));
    if (tag && newer) {
      const { response } = await dialog.showMessageBox(win, {
        type: 'info', title: '有新版', buttons: ['開啟下載頁', '稍後'],
        message: `新版 v${tag} 已發布`, detail: '請自行下載更新，程式不會自動下載執行。',
      });
      if (response === 0) shell.openExternal(d.html_url || 'https://github.com/tsengmo/yt-playlist-downloader/releases/latest');
    }
  } catch (_) { /* 失敗安靜略過 */ }
}
app.whenReady().then(() => { createWindow(); checkUpdate(); });
app.on('window-all-closed', () => app.quit());
