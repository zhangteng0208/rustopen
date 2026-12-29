$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$exe = "$root\target\release\rustopen.exe"
$json = "$env:APPDATA\RustOpen\settings.json"

function Write-Settings([string]$codeTheme = "warm", [string]$backdrop = "plain") {
  $dir = Split-Path $json
  if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
  $obj = [ordered]@{
    code_theme = $codeTheme; mono_font = "Consolas"; mono_size = 13.5
    ui_font = "Segoe UI"; ui_size = 14.0; show_line_numbers = $true; tab_size = 4
    wrap = $false; image_backdrop = $backdrop; outline_open = $false; preview_open = $true
    show_whitespace = $false; update_on_start = $false; run_in_background = $false
  }
  [IO.File]::WriteAllText($json, ($obj | ConvertTo-Json), (New-Object System.Text.UTF8Encoding($false)))
}

function Shot([string]$name, [string[]]$files, [switch]$Settings, [string]$codeTheme = "warm", [string]$backdrop = "plain") {
  Get-Process rustopen -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Milliseconds 900
  Write-Settings $codeTheme $backdrop
  if ($Settings) { $startArgs = @("--settings") } else { $startArgs = $files }
  Start-Process $exe -ArgumentList $startArgs | Out-Null
  Start-Sleep -Seconds 4
  & powershell -NoProfile -File "$root\tools\shot.ps1" -Out "$root\docs\$name" -PrintWindow -HoverX 50 -HoverY 50 -Wait 800
  Get-Process rustopen -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Milliseconds 800
}

Shot "ui-main.png" @("$root\samples\demo.rs")
Shot "titlebar-spacex.png" @("-1")
Shot "ui-markdown.png" @("$root\samples\notes.md")
# ui-image.png 打开的是 brand 里那张 1600×980 的标识海报；
# 拍完后需要在窗口里 Ctrl+滚轮 缩到 64%，整张图才落在可视区内（本脚本不模拟滚轮）。
Shot "ui-image.png" @("$root\brand\rustopen-brand.png") -backdrop plain
Shot "settings-appearance.png" @() -Settings
Shot "settings-appearance-preview.png" @() -Settings -codeTheme dracula
# ui-update.png 需在「设置 → 更新」手动点一次「检查并下载」后截图，展示真实检查结果。
