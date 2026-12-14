# Автотест «Snow for Windows» на настоящей Windows (GitHub Actions, windows-latest, без видеокарты):
#  1) поверх обычного окна запускается снег (SNOW_TEST=1 — сугробы сразу и быстрое накопление);
#  2) клик в кнопку под снегом должен пройти насквозь;
#  3) окно трясём и бросаем — снег должен слететь (скриншоты до/после), курсор смахивает;
#  4) развёрнутое окно не ловит весь снег у верха экрана — снежинки долетают вниз, до панели задач;
#  5) полноэкранное окно — снег прячется (и почти не ест процессор), закрыли — снова виден;
#  6) повторный запуск exe не плодит второй снег; настройки сохраняются;
#  7) скриншоты, видео экрана, CPU/память (как в диспетчере задач), кадры/с из самой страницы (snow_log.txt).
param([string]$Exe, [string]$Out = 'e2e-snow')
$ErrorActionPreference = 'Stop'
(Get-Process -Id $PID).PriorityClass = 'High'
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class U {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  public static void Click(int x, int y) { SetCursorPos(x, y); mouse_event(2, 0, 0, 0, UIntPtr.Zero); mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
}
"@
[U]::SetProcessDPIAware() | Out-Null
$scr = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$log = New-Object System.Collections.Generic.List[string]
function Say($m) { $log.Add($m); Write-Host $m }
function Shot($name) {
  try {
    $bmp = New-Object Drawing.Bitmap $scr.Width, $scr.Height
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($scr.Location, [Drawing.Point]::Empty, $scr.Size)
    $bmp.Save((Join-Path $Out "$name.png"), [Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
  } catch { Write-Host "скриншот $name не снят: $_" }
}
# сколько «снежных» (почти белых) пикселей в полосе над верхней кромкой окна-мишени
function SnowPx {
  $x = $r.L + 10; $y = $r.T - 34; $w = $r.R - $r.L - 20; $h = 40
  if ($w -le 0 -or $y -lt 0) { return -1 }
  $bmp = New-Object Drawing.Bitmap $w, $h
  $g = [Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($x, $y, 0, 0, (New-Object Drawing.Size($w, $h)))
  $n = 0
  for ($i = 0; $i -lt $w; $i += 2) { for ($j = 0; $j -lt $h; $j += 2) { $c = $bmp.GetPixel($i, $j); if ($c.R -gt 215 -and $c.G -gt 220 -and $c.B -gt 228) { $n++ } } }
  $g.Dispose(); $bmp.Dispose(); $n
}
function Clicks { $f = Join-Path $Out 'clicks.txt'; if (Test-Path $f) { [int](Get-Content $f) } else { 0 } }
function SnowWin { [U]::FindWindowW([NullString]::Value, 'Snow') }
function SnowVisible { $h = SnowWin; ($h -ne [IntPtr]::Zero) -and [U]::IsWindowVisible($h) }
$PName = [IO.Path]::GetFileNameWithoutExtension($Exe)
# только наши процессы: сама программа + её WebView2 (у них в командной строке папка данных com.swwezo.snow)
$procs = {
  $ids = @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { $_.CommandLine -like '*com.swwezo.snow*' } | ForEach-Object { $_.ProcessId })
  @(Get-Process -Name $PName -ErrorAction SilentlyContinue) + @($ids | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue })
}
$cores = [Environment]::ProcessorCount
function CpuWindow($sec) {
  $ps = & $procs; $a = (($ps | ForEach-Object { $_.TotalProcessorTime.TotalSeconds }) | Measure-Object -Sum).Sum
  $t = Get-Date; Start-Sleep -Seconds $sec
  $ps = & $procs; $b = (($ps | ForEach-Object { $_.TotalProcessorTime.TotalSeconds }) | Measure-Object -Sum).Sum
  $mem = (($ps | Measure-Object -Property WorkingSet64 -Sum).Sum) / 1MB
  $priv = (($ps | Measure-Object -Property PrivateMemorySize64 -Sum).Sum) / 1MB
  $dt = ((Get-Date) - $t).TotalSeconds
  # «Память» в диспетчере задач = частный рабочий набор (Working Set - Private)
  $ids = @($ps | ForEach-Object { $_.Id })
  $tm = ((Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object { $ids -contains [int]$_.IDProcess } | Measure-Object -Property WorkingSetPrivate -Sum).Sum) / 1MB
  [pscustomobject]@{ cpu_pct_all_cores = [math]::Round(100 * ($b - $a) / $dt / $cores, 1); cpu_pct_one_core = [math]::Round(100 * ($b - $a) / $dt, 1); mem_mb = [math]::Round($mem, 1); priv_mb = [math]::Round($priv, 1); tm_mb = [math]::Round($tm, 1); n = $ps.Count }
}
# последняя строка замеров страницы (snow_log.txt: «метка-окна {json}»)
function LastLog {
  $f = Join-Path $Out 'snow_log.txt'
  if (-not (Test-Path $f)) { return $null }
  $line = Get-Content $f | Where-Object { $_ -match '"fps"' } | Select-Object -Last 1
  if (-not $line) { return $null }
  ($line.Substring($line.IndexOf('{'))) | ConvertFrom-Json
}

Say "Экран: $($scr.Width)x$($scr.Height), ядер: $cores, видеокарты нет (программная отрисовка)"

# окно-мишень (кнопка-счётчик кликов)
Start-Process powershell -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$PSScriptRoot\target.ps1", '-Out', $Out
for ($i = 0; $i -lt 60 -and -not (Test-Path (Join-Path $Out 'target.txt')); $i++) { Start-Sleep -Milliseconds 250 }
$tp = (Get-Content (Join-Path $Out 'target.txt')).Split(','); $script:tx = [int]$tp[0]; $script:ty = [int]$tp[1]
$target = [U]::FindWindowW([NullString]::Value, 'Проверка кликов')
# мишень пониже, чтобы над ней было место для сугроба
[U]::SetWindowPos($target, [IntPtr]::Zero, 300, 260, 0, 0, 0x0001 -bor 0x0004) | Out-Null
Start-Sleep -Milliseconds 400
$p = (Get-Content (Join-Path $Out 'target.txt')).Split(',')
$r = New-Object U+RECT; [U]::GetWindowRect($target, [ref]$r) | Out-Null
$script:tx = $r.L + 280; $script:ty = $r.T + 160
Say "мишень: $($r.L),$($r.T) — $($r.R),$($r.B)"

# снег
$env:SNOW_TEST = '1'
$env:SNOW_LOG = Join-Path $Out 'snow_log.txt'
$t0 = Get-Date
Start-Process $Exe
$ok = $false
for ($i = 0; $i -lt 120; $i++) { if (SnowVisible) { $ok = $true; break }; Start-Sleep -Milliseconds 250 }
Say ("окно снега появилось: {0} за {1:n1} с" -f $ok, ((Get-Date) - $t0).TotalSeconds)
Start-Sleep -Seconds 10
Shot '1_snow_on_window'

# клик насквозь
$before = Clicks
[U]::Click($script:tx, $script:ty); Start-Sleep -Milliseconds 700
$clickOk = (Clicks) -gt $before
Say ("клик сквозь снег: {0}" -f $(if ($clickOk) { 'прошёл' } else { 'НЕ прошёл' }))
Start-Sleep -Seconds 4
Shot '2_before_shake'
$snowBefore = SnowPx

# видео экрана на всё время тряски/броска/курсора
$ff = Get-Command ffmpeg -ErrorAction SilentlyContinue
$rec = $null
if ($ff) {
  $rec = Start-Process ffmpeg -ArgumentList '-y', '-loglevel', 'error', '-f', 'gdigrab', '-framerate', '20', '-t', '16', '-i', 'desktop', '-vf', 'scale=960:-2', '-pix_fmt', 'yuv420p', (Join-Path $Out 'screen.mp4') -PassThru -WindowStyle Hidden
  Start-Sleep -Seconds 1
}

# тряска: окно резко влево-вправо
$x0 = $r.L; $y0 = $r.T
for ($k = 0; $k -lt 10; $k++) {
  $dx = if ($k % 2 -eq 0) { 90 } else { -90 }
  [U]::SetWindowPos($target, [IntPtr]::Zero, $x0 + $dx, $y0, 0, 0, 0x0001 -bor 0x0004 -bor 0x0010) | Out-Null
  Start-Sleep -Milliseconds 35
}
[U]::SetWindowPos($target, [IntPtr]::Zero, $x0, $y0, 0, 0, 0x0001 -bor 0x0004 -bor 0x0010) | Out-Null
Start-Sleep -Milliseconds 300
Shot '3_shake_flying'
Start-Sleep -Seconds 2
Shot '4_after_shake'
$snowAfter = SnowPx
$shakeOk = $snowBefore -gt 50 -and $snowAfter -lt $snowBefore * 0.5
Say ("тряска: снега над окном было {0}, стало {1} — {2}" -f $snowBefore, $snowAfter, $(if ($shakeOk) { 'слетел' } else { 'НЕ слетел' }))

# снова насыпаться, потом курсор по кромке окна
Start-Sleep -Seconds 4
for ($i = 0; $i -le 40; $i++) { [U]::SetCursorPos($r.L + 20 + $i * 12, $r.T - 6) | Out-Null; Start-Sleep -Milliseconds 16 }
Start-Sleep -Milliseconds 400
Shot '5_cursor_brush'

# бросок окна вверх-влево
for ($k = 1; $k -le 8; $k++) {
  [U]::SetWindowPos($target, [IntPtr]::Zero, $x0 - $k * 30, $y0 - $k * 12, 0, 0, 0x0001 -bor 0x0004 -bor 0x0010) | Out-Null
  Start-Sleep -Milliseconds 16
}
Start-Sleep -Milliseconds 250
Shot '6_fling'
if ($rec) { $rec.WaitForExit(20000) | Out-Null }

# нагрузка в покое (снег идёт, окна стоят)
$cpu = CpuWindow 15
# окно-мишень стоит перед консолями и ниже их кромки — снег должен копиться и на нём
[U]::GetWindowRect($target, [ref]$r) | Out-Null
$snowRegrow = SnowPx
$regrowOk = $snowRegrow -gt 50
Say ("после броска снег на мишени снова копится: {0} ({1})" -f $regrowOk, $snowRegrow)
Say ("нагрузка 15 с: {0}% всех ядер ({1}% одного ядра), память как в диспетчере задач {2} МБ (рабочий набор {3} МБ, частная {4} МБ, процессов {5})" -f $cpu.cpu_pct_all_cores, $cpu.cpu_pct_one_core, $cpu.tm_mb, $cpu.mem_mb, $cpu.priv_mb, $cpu.n)
# бюджет: даже без видеокарты снег не должен есть больше 15 % одного ядра
$cpuOk = $cpu.cpu_pct_one_core -lt 15
if (-not $cpuOk) { Say 'НАГРУЗКА ВЫШЕ БЮДЖЕТА (15 % одного ядра)' }

# развёрнутое окно: снег не должен весь оседать на его кромке у самого верха — снежинки летят вниз
[U]::SetForegroundWindow($target) | Out-Null
[U]::ShowWindow($target, 3) | Out-Null
Start-Sleep -Seconds 12
Shot '6b_maximized'
$tid = ('{0:x}' -f $target.ToInt64())
$L = LastLog
$low = if ($L) { [int]$L.low } else { -1 }
$noLand = $false
if ($L) { foreach ($e in $L.ledges) { if ([string]$e[0] -eq $tid) { $noLand = ([int]$e[7] -eq 1) } } }
$maxOk = $low -gt 25 -and $noLand
Say ("развёрнутое окно: снежинок в нижней половине экрана {0}, окно не копит снег: {1} — {2}" -f $low, $noLand, $(if ($maxOk) { 'снег летит вниз' } else { 'ПРОБЛЕМА' }))
[U]::ShowWindow($target, 9) | Out-Null
Start-Sleep -Seconds 2

# полный экран — снег прячется
$fs = Start-Process powershell -ArgumentList '-NoProfile', '-Command', @'
Add-Type -AssemblyName System.Windows.Forms
$f = New-Object Windows.Forms.Form
$f.Text = 'Fullscreen test'; $f.FormBorderStyle = 'None'; $f.WindowState = 'Maximized'; $f.BackColor = 'Black'; $f.TopMost = $true
$f.Add_Shown({ $f.Activate() })
[Windows.Forms.Application]::Run($f)
'@ -PassThru
Start-Sleep -Seconds 3
$fsWin = [U]::FindWindowW([NullString]::Value, 'Fullscreen test'); if ($fsWin -ne [IntPtr]::Zero) { [U]::SetForegroundWindow($fsWin) | Out-Null }
Start-Sleep -Seconds 2
$hidden = -not (SnowVisible)
Shot '7_fullscreen'
Say ("полный экран — снег спрятан: {0}" -f $hidden)
$cpuFs = CpuWindow 8
Say ("нагрузка в полном экране: {0}% одного ядра" -f $cpuFs.cpu_pct_one_core)
Stop-Process -Id $fs.Id -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 2
$back = SnowVisible
Say ("после полного экрана снег вернулся: {0}" -f $back)
Shot '8_back'

# повторный запуск: второй снег не появляется, первый жив
Start-Process $Exe
Start-Sleep -Seconds 4
$n = @(Get-Process -Name $PName -ErrorAction SilentlyContinue).Count
$single = $n -eq 1 -and (SnowVisible)
Say ("повторный запуск: процессов {0}, снег на месте — {1}" -f $n, $(if ($single) { 'ок' } else { 'ПРОБЛЕМА' }))
Shot '9_second_launch'
$prefs = Join-Path $env:APPDATA 'com.swwezo.snow\settings.json'
$prefsOk = Test-Path $prefs
Say ("настройки сохранены: {0} {1}" -f $prefsOk, $(if ($prefsOk) { Get-Content $prefs -Raw } else { '' }))
$errs = @(Get-Content (Join-Path $Out 'snow_log.txt') -ErrorAction SilentlyContinue | Where-Object { $_ -match '"error"' })
Say ("ошибок в странице: {0}" -f $errs.Count)
$errs | Select-Object -First 3 | ForEach-Object { Say $_ }

$alive = @(Get-Process -Name $PName -ErrorAction SilentlyContinue).Count -gt 0
Say "процесс жив: $alive"
Get-Process -Name $PName -ErrorAction SilentlyContinue | Stop-Process -Force
$log | Set-Content (Join-Path $Out 'report.txt') -Encoding utf8
if (-not $ok -or -not $clickOk -or -not $alive -or -not $shakeOk -or -not $regrowOk -or -not $hidden -or -not $back -or -not $maxOk -or -not $single -or -not $prefsOk -or -not $cpuOk -or $errs.Count -gt 0) { Write-Host 'ПРОВАЛ'; exit 1 }
