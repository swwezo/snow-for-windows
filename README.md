# ❄ Snow for Windows

Snow falls on your desktop and piles up on your open windows and the taskbar.

- **Fling or shake a window** — the snow flies off.
- **Brush it away** with your cursor.
- **Click-through** — it never gets in your way. Hides itself in fullscreen games and videos.
- Works on **every monitor**, each with its own taskbar.
- Tray menu: Light / Normal / Blizzard, pause, clear all snow (a gust of wind), hide from screenshots & streams, start with Windows.

## Will it slow down my PC?

No. Measured by the automatic test on every build (a GitHub test machine with **no graphics card**, the worst case):
**~2% of one CPU core** while snowing, **~155 MB** of memory as Task Manager shows it.
It caps itself at 60 fps (30 on battery), and it **stops completely** in fullscreen games and videos, on the lock screen and when paused.

## Download

**[⬇ SnowForWindows-Setup.exe](../../releases/latest/download/SnowForWindows-Setup.exe)** — Windows 10/11, 64-bit, free.

Windows may show *"Windows protected your PC"* — the app isn't code-signed yet. Click **More info → Run anyway**.
Prefer no installer? Grab `SnowForWindows.exe` from the [latest release](../../releases/latest).

Uninstall: Settings → Apps → Snow for Windows.

## Is it safe?

- **No accounts, no analytics, no tracking.** The app sends nothing anywhere. The only link inside it (tray → *More from swwezo*) opens Instagram in your browser when you click it. (On older Windows 10 without Microsoft Edge WebView2, the installer downloads it from Microsoft once.)
- **No admin rights.** It installs just for your user and writes only its own settings file (`%APPDATA%\com.swwezo.snow`). *Start with Windows* is off until you turn it on.
- **Open code, built by GitHub.** Every download on the Releases page is built from the code in this repo by GitHub Actions — you can read exactly what it does.
- **Out of your way.** Clicks go straight through the snow, and it hides itself in fullscreen games and videos.

## Made by swwezo

Seen it in the video? Follow for part 2 and more desktop toys — **@swwezo** on Instagram, YouTube and TikTok.

---
© 2026 swwezo. All rights reserved.
