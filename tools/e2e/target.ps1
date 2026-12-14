# Обычное окно «под» салютом: кнопка-счётчик. Каждый клик пишется в файл —
# так автотест видит, дошёл ли клик сквозь прозрачное окно салюта.
param([string]$Out)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
# на раннере нет видеокарты: салют рисуется процессором и забирает оба ядра — тест и мишень не должны «задыхаться»
(Get-Process -Id $PID).PriorityClass = 'High'
[System.Windows.Forms.Application]::EnableVisualStyles()

$f = New-Object Windows.Forms.Form
$f.Text = 'Проверка кликов'
$f.StartPosition = 'Manual'
$f.Location = New-Object Drawing.Point(40, 40)
$f.Size = New-Object Drawing.Size(560, 330)
$f.BackColor = [Drawing.Color]::FromArgb(246, 247, 251)

$b = New-Object Windows.Forms.Button
$b.Text = 'Кликов: 0'
$b.Font = New-Object Drawing.Font('Segoe UI', 22)
$b.Size = New-Object Drawing.Size(460, 170)
$b.Location = New-Object Drawing.Point(40, 50)
$f.Controls.Add($b)

$global:n = 0
$b.Add_Click({
  $global:n++
  $b.Text = "Кликов: $global:n"
  Set-Content -Path (Join-Path $Out 'clicks.txt') -Value $global:n
})
$f.Add_Shown({
  $p = $b.PointToScreen((New-Object Drawing.Point([int]($b.Width / 2), [int]($b.Height / 2))))
  Set-Content -Path (Join-Path $Out 'target.txt') -Value "$($p.X),$($p.Y)"
})
[System.Windows.Forms.Application]::Run($f)
