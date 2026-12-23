@echo off
chcp 950 >nul
setlocal
cd /d %~dp0
echo ============================================
echo  YouTube 歌單下載 - 打包單一 exe
echo ============================================
where python >nul 2>nul
if errorlevel 1 (
  echo [錯誤] 找不到 Python，請先安裝 Python 3.10 以上並勾選加入 PATH。
  pause
  exit /b 1
)
echo [1/3] 安裝相依套件（yt-dlp、PyInstaller）...
python -m pip install --upgrade pip
python -m pip install -r requirements.txt pyinstaller
if errorlevel 1 (
  echo [錯誤] 套件安裝失敗，請檢查網路後重試。
  pause
  exit /b 1
)
echo [2/3] PyInstaller 打包中（單一 exe、無主控台視窗）...
python -m PyInstaller --noconfirm --clean --onefile --noconsole --name yt-playlist-downloader --collect-all yt_dlp gui.py
if errorlevel 1 (
  echo [錯誤] 打包失敗，請看上方訊息。
  pause
  exit /b 1
)
echo [3/3] 完成！
echo 產出檔案：dist\yt-playlist-downloader.exe
echo 注意：exe 執行仍需要 ffmpeg（轉檔/嵌入縮圖）與 Node.js（解析用），
echo       請確認兩者已安裝並在 PATH 內，否則部分格式會失敗。
pause
endlocal
