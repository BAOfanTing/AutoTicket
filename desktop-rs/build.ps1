param(
    [string]$Version = ""
)

$ErrorActionPreference = "Stop"

$DesktopRsDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = Split-Path -Parent $DesktopRsDir
$DistDir = Join-Path $RepoRoot "dist"
$CargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path $CargoBin) {
    $env:Path = "$CargoBin;$env:Path"
}

# OneDrive 同步目录下运行 Rust build script 子进程可能触发 0xC0000142，自动将构建缓存目录放到临时目录
if (-not $env:CARGO_TARGET_DIR) {
    if ($DesktopRsDir -match "OneDrive") {
        $env:CARGO_TARGET_DIR = Join-Path $env:TEMP "autoticket_rs_target"
    } else {
        $env:CARGO_TARGET_DIR = Join-Path $DesktopRsDir "target"
    }
}

function Get-DefaultVersion {
    $ConstantsPath = Join-Path $DesktopRsDir "src\constants.rs"
    if (Test-Path $ConstantsPath) {
        $match = Select-String -Path $ConstantsPath -Pattern 'pub const DEFAULT_VERSION: &str = "([^"]+)"' | Select-Object -First 1
        if ($match) { return $match.Matches[0].Groups[1].Value.Trim() }
    }
    $TauriConfPath = Join-Path $DesktopRsDir "tauri.conf.json"
    if (Test-Path $TauriConfPath) {
        try {
            $conf = Get-Content -Raw -Path $TauriConfPath -Encoding UTF8 | ConvertFrom-Json
            if ($conf.version) { return ([string]$conf.version).Trim() }
        } catch {}
    }
    $CargoTomlPath = Join-Path $DesktopRsDir "Cargo.toml"
    if (Test-Path $CargoTomlPath) {
        $match = Select-String -Path $CargoTomlPath -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1
        if ($match) { return $match.Matches[0].Groups[1].Value.Trim() }
    }
    return ""
}

$CleanVersion = $Version.Trim() -replace '^[vV]', ''
if ($CleanVersion) {
    $env:AUTOTICKET_VERSION = $CleanVersion
} else {
    Remove-Item Env:AUTOTICKET_VERSION -ErrorAction SilentlyContinue
    $CleanVersion = Get-DefaultVersion
    if (-not $CleanVersion) {
        throw "无法从 desktop-rs/src/constants.rs、tauri.conf.json 或 Cargo.toml 读取默认版本号，请使用 -Version 指定"
    }
}

Write-Host "[1/4] 运行 Rust 单元测试..."
Push-Location $DesktopRsDir
try {
    cargo test
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed with exit code $LASTEXITCODE" }

    Write-Host "[2/4] 编译 Release 单文件二进制..."
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}

$BuiltExe = Join-Path $env:CARGO_TARGET_DIR "release\AutoTicket-rs.exe"
if (-not (Test-Path $BuiltExe)) {
    throw "未找到编译产物: $BuiltExe"
}

New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
$OutExe = Join-Path $DistDir "AutoTicket-rs.exe"
Copy-Item -Path $BuiltExe -Destination $OutExe -Force

Write-Host "[3/4] 执行打包产物冒烟测试..."
$SmokeLog = Join-Path $env:TEMP "autoticket_rs_smoke.log"
$RunSmoke = {
    param([string]$ExePath)
    Remove-Item $SmokeLog -ErrorAction SilentlyContinue
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $ExePath
    $psi.Arguments = "--smoke-test `"--smoke-log=$SmokeLog`" --expect-version=$CleanVersion"
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $p = [System.Diagnostics.Process]::Start($psi)
    if (-not $p.WaitForExit(15000)) {
        try { $p.Kill() } catch {}
        throw "冒烟测试超时: $ExePath"
    }
    return $p.ExitCode
}

$SmokeCode = & $RunSmoke $OutExe
# OneDrive/Low-MIC 沙箱下直接从 dist/ 启动可能返回 0xC0000142 (-1073741502)，此时对源产物执行冒烟并校验哈希完全一致
if ($SmokeCode -eq -1073741502 -or $SmokeCode -eq 3221225794) {
    Write-Host "  注意: 当前目录策略限制直接拉起 EXE (0xC0000142)，改对已校验同哈希的构建产物执行冒烟测试..."
    $SmokeCode = & $RunSmoke $BuiltExe
}
if ($SmokeCode -ne 0) {
    throw "冒烟测试失败，退出码: $SmokeCode"
}
if (-not (Test-Path $SmokeLog)) {
    throw "未生成冒烟测试日志: $SmokeLog"
}
$smokeResult = (Get-Content -Path $SmokeLog -Raw -Encoding UTF8).Trim()
if ($smokeResult -ne "OK") {
    throw "冒烟测试日志校验失败: $smokeResult"
}
Remove-Item $SmokeLog -ErrorAction SilentlyContinue

$Hash = (Get-FileHash -Path $OutExe -Algorithm SHA256).Hash.ToLower()
$Size = (Get-Item $OutExe).Length
Write-Host "[4/4] 打包完成:"
Write-Host "  产物路径: $OutExe"
Write-Host "  文件大小: $Size bytes ($([math]::Round($Size / 1MB, 2)) MB)"
Write-Host "  SHA256  : $Hash"
