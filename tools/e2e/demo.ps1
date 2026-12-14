# Демо для README: настоящий снег поверх настоящих окон на раннере GitHub (1024x768).
# Тёмные обои, Блокнот и Проводник; снег копится, окно трясём, курсор смахивает, окно бросаем.
# Итог: demo.mp4 и demo.gif в папке $Out. Ошибки здесь не валят сборку (шаг continue-on-error).
param([string]$Exe, [string]$Out = 'e2e-demo')
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class D {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool SystemParametersInfoW(uint a, uint p, string v, uint f);
}
"@
[D]::SetProcessDPIAware() | Out-Null
$scr = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds

# обои: ночное небо (градиент), чтобы снег читался
$wp = Join-Path $Out 'wallpaper.bmp'
$bmp = New-Object Drawing.Bitmap $scr.Width, $scr.Height
$g = [Drawing.Graphics]::FromImage($bmp)
$br = New-Object Drawing.Drawing2D.LinearGradientBrush((New-Object Drawing.Point(0, 0)), (New-Object Drawing.Point(0, $scr.Height)), [Drawing.Color]::FromArgb(14, 20, 48), [Drawing.Color]::FromArgb(44, 62, 110))
$g.FillRectangle($br, 0, 0, $scr.Width, $scr.Height)
$g.Dispose(); $bmp.Save($wp, [Drawing.Imaging.ImageFormat]::Bmp); $bmp.Dispose()
[D]::SystemParametersInfoW(20, 0, $wp, 3) | Out-Null

# закрыть всё, что осталось от автотеста
Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($Exe)) -ErrorAction SilentlyContinue | Stop-Process -Force
Get-Process powershell -ErrorAction SilentlyContinue | Where-Object { $_.Id -ne $PID -and $_.MainWindowTitle -ne '' } | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 1

function WaitWin($class, $title) {
  for ($i = 0; $i -lt 40; $i++) { $h = [D]::FindWindowW($class, $title); if ($h -ne [IntPtr]::Zero) { return $h }; Start-Sleep -Milliseconds 250 }
  [IntPtr]::Zero
}
$NOZ = 0x0004; $NOACT = 0x0010

# Проводник и Блокнот
Start-Process explorer.exe 'C:\Windows'
$ex = WaitWin 'CabinetWClass' $null
if ($ex -ne [IntPtr]::Zero) { [D]::SetWindowPos($ex, [IntPtr]::Zero, 430, 300, 540, 330, $NOZ) | Out-Null }
$txt = Join-Path $env:TEMP 'Let it snow.txt'
Set-Content $txt "Snow for Windows`r`n`r`nSnow piles up on your open windows.`r`nShake or fling a window and it flies off.`r`nBrush it away with your cursor.`r`n`r`nClicks go straight through." -Encoding UTF8
Start-Process notepad.exe $txt
$np = WaitWin 'Notepad' $null
if ($np -ne [IntPtr]::Zero) { [D]::SetWindowPos($np, [IntPtr]::Zero, 70, 170, 470, 280, $NOZ) | Out-Null; [D]::SetForegroundWindow($np) | Out-Null }
[D]::SetCursorPos($scr.Width - 60, $scr.Height - 120) | Out-Null
Start-Sleep -Seconds 2

$env:SNOW_TEST = '1'
Start-Process $Exe
Start-Sleep -Seconds 12

$ff = Get-Command ffmpeg -ErrorAction SilentlyContinue
if (-not $ff) { Write-Host 'ffmpeg нет — демо не записано'; exit 0 }
$mp4 = Join-Path $Out 'demo.mp4'
$rec = Start-Process ffmpeg -ArgumentList '-y', '-loglevel', 'error', '-f', 'gdigrab', '-framerate', '30', '-t', '17', '-i', 'desktop', '-pix_fmt', 'yuv420p', '-crf', '18', $mp4 -PassThru -WindowStyle Hidden
Start-Sleep -Seconds 3

# тряска Блокнота
$x0 = 70; $y0 = 170
for ($k = 0; $k -lt 12; $k++) {
  $dx = if ($k % 2 -eq 0) { 70 } else { -70 }
  [D]::SetWindowPos($np, [IntPtr]::Zero, $x0 + $dx, $y0, 0, 0, 0x0001 -bor $NOZ -bor $NOACT) | Out-Null
  Start-Sleep -Milliseconds 40
}
[D]::SetWindowPos($np, [IntPtr]::Zero, $x0, $y0, 0, 0, 0x0001 -bor $NOZ -bor $NOACT) | Out-Null
Start-Sleep -Seconds 3

# курсор смахивает снег с Проводника
for ($i = 0; $i -le 45; $i++) { [D]::SetCursorPos(440 + $i * 11, 300 - 7) | Out-Null; Start-Sleep -Milliseconds 18 }
[D]::SetCursorPos($scr.Width - 60, $scr.Height - 120) | Out-Null
Start-Sleep -Seconds 3

# бросок Проводника вверх-влево и плавный возврат
for ($k = 1; $k -le 9; $k++) { [D]::SetWindowPos($ex, [IntPtr]::Zero, 430 - $k * 28, 300 - $k * 14, 0, 0, 0x0001 -bor $NOZ -bor $NOACT) | Out-Null; Start-Sleep -Milliseconds 16 }
Start-Sleep -Seconds 1
for ($k = 9; $k -ge 0; $k--) { [D]::SetWindowPos($ex, [IntPtr]::Zero, 430 - $k * 28, 300 - $k * 14, 0, 0, 0x0001 -bor $NOZ -bor $NOACT) | Out-Null; Start-Sleep -Milliseconds 60 }
$rec.WaitForExit(30000) | Out-Null

# GIF для README: 12 кадров/с, 640 px, своя палитра
$gif = Join-Path $Out 'demo.gif'
& ffmpeg -y -loglevel error -i $mp4 -vf 'fps=12,scale=640:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=128:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle' $gif
Get-ChildItem $Out | ForEach-Object { Write-Host ("{0} {1:n0} КБ" -f $_.Name, ($_.Length / 1KB)) }
Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($Exe)) -ErrorAction SilentlyContinue | Stop-Process -Force
