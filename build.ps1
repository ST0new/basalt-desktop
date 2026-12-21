param(
    [switch]$Offline
)

$ErrorActionPreference = 'Stop'
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch {}

$projectDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$outPath = Join-Path $projectDir 'BasaltSimpleLauncher.exe'
$builtPath = Join-Path $projectDir 'target\release\basalt-desktop.exe'

Push-Location -LiteralPath $projectDir
try {
    $cargoArgs = @('build', '--release')
    if ($Offline) { $cargoArgs += '--offline' }

    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Rust 编译失败，退出码 $LASTEXITCODE"
    }
} finally {
    Pop-Location
}

if (-not (Test-Path -LiteralPath $builtPath -PathType Leaf)) {
    throw "未找到编译产物：$builtPath"
}

# 沿用旧启动器的文件名，替换为新的 Rust 可执行文件。
Copy-Item -LiteralPath $builtPath -Destination $outPath -Force

Write-Host ""
Write-Host "编译成功: $outPath" -ForegroundColor Green
Get-Item -LiteralPath $outPath | Select-Object Name, Length, LastWriteTime | Format-List
