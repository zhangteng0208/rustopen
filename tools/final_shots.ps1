$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$exe = "$root\target\release\rustopen.exe"
$json = "$env:APPDATA\RustOpen\settings.json"

function Write-Settings([string]$theme, [string]$backdrop = "plain") {
  $dir = Split-Path $json
  if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
  $obj = [ordered]@{
    ui_theme = $theme; code_theme = "warm"; mono_font = "Consolas"; mono_size = 13.5
    ui_font = "Segoe UI"; ui_size = 14.0; show_line_numbers = $true; tab_size = 4
    wrap = $false; image_backdrop = $backdrop; outline_open = $false; preview_open = $true
    show_whitespace = $false
  }
  [IO.File]::WriteAllText($json, ($obj | ConvertTo-Json), (New-Object System.Text.UTF8Encoding($false)))
}

function Shot([string]$name, [string[]]$files, [switch]$Settings, [string]$theme = "light", [string]$backdrop = "plain") {
  Get-Process rustopen -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Milliseconds 900
  Write-Settings $theme $backdrop
  if ($Settings) { $env:RN_SETTINGS = "1" } else { Remove-Item Env:\RN_SETTINGS -ErrorAction SilentlyContinue }
  Start-Process $exe -ArgumentList $files | Out-Null
  Start-Sleep -Seconds 9
  & powershell -NoProfile -File "$root\tools\shot.ps1" -Out "$root\docs\$name" -PrintWindow
  Get-Process rustopen -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Milliseconds 800
}

Shot "ui-light.png" @("$root\samples\demo.rs")
Shot "ui-markdown.png" @("$root\samples\notes.md")
# ui-image.png 打开的是 brand 里那张 1600×1180 的标识海报；
# 拍完后需要在窗口里 Ctrl+滚轮 缩到 60%，整张图才落在可视区内（本脚本不模拟滚轮）。
Shot "ui-image.png" @("$root\brand\rustopen-brand.png") -backdrop plain
Shot "settings-light.png" @("$root\samples\demo.rs") -Settings
Shot "settings-dark.png" @("$root\samples\demo.rs") -Settings -theme dark
Shot "ui-dark.png" @("$root\samples\demo.rs") -theme dark
Write-Settings "light"
"done"