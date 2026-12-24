$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$python = Join-Path (Get-Location) ".venv\Scripts\python.exe"
if (-not (Test-Path $python)) {
    python -m venv .venv
    if ($LASTEXITCODE -ne 0) {
        throw "Could not create the Python build environment."
    }
}

& $python -m pip install -r requirements.txt "pyinstaller>=6.15,<7"
if ($LASTEXITCODE -ne 0) {
    throw "Could not install Python packaging dependencies."
}

$vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
$vsInstallPath = if (Test-Path $vswhere) {
    & $vswhere -latest -products "*" -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
}
if (-not $vsInstallPath) {
    throw "Visual Studio Build Tools with the C++ workload are required."
}

$vsDevCmd = Join-Path $vsInstallPath "Common7\Tools\VsDevCmd.bat"
if (-not ("Pitoceli.NativePath" -as [type])) {
    Add-Type -Namespace Pitoceli -Name NativePath -MemberDefinition '[System.Runtime.InteropServices.DllImport("kernel32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode, SetLastError = true)] public static extern uint GetShortPathName(string longPath, System.Text.StringBuilder shortPath, uint bufferSize);'
}

$vsDevCmdBuffer = New-Object System.Text.StringBuilder 4096
$vsDevCmdLength = [Pitoceli.NativePath]::GetShortPathName($vsDevCmd, $vsDevCmdBuffer, $vsDevCmdBuffer.Capacity)
$projectBuffer = New-Object System.Text.StringBuilder 4096
$projectLength = [Pitoceli.NativePath]::GetShortPathName((Get-Location).Path, $projectBuffer, $projectBuffer.Capacity)
if ($vsDevCmdLength -eq 0 -or $projectLength -eq 0) {
    throw "Could not resolve paths for the Visual Studio build environment."
}

$vsDevCmdShort = $vsDevCmdBuffer.ToString()
$projectPathShort = $projectBuffer.ToString()
if ($vsDevCmdShort -match "\s" -or $projectPathShort -match "\s") {
    throw "Windows short paths are unavailable. Run this from Developer PowerShell for Visual Studio."
}

$env:Path = "$(Join-Path $env:USERPROFILE '.cargo\bin');$env:Path"
$buildCommand = "call $vsDevCmdShort -arch=x64 -host_arch=x64 >nul && cd /d $projectPathShort && cargo build --release --locked"
& $env:ComSpec /c $buildCommand
if ($LASTEXITCODE -ne 0) {
    throw "The Rust application could not be built."
}

$pyInstallerDist = Join-Path (Get-Location) "dist\pyinstaller"
$packageDir = Join-Path (Get-Location) "dist\package"
$workerPackageDir = Join-Path $packageDir "pitoceli-worker"
if (Test-Path $pyInstallerDist) {
    Remove-Item -LiteralPath $pyInstallerDist -Recurse -Force
}
if (Test-Path $packageDir) {
    Remove-Item -LiteralPath $packageDir -Recurse -Force
}

& $python -m PyInstaller --noconfirm --clean --onedir --name pitoceli-worker `
    --distpath $pyInstallerDist --workpath target\pyinstaller --specpath target\pyinstaller `
    --collect-all pip `
    python\worker.py
if ($LASTEXITCODE -ne 0) {
    throw "The bundled Python worker could not be built."
}

New-Item -ItemType Directory -Path $workerPackageDir -Force | Out-Null
Copy-Item -LiteralPath "target\release\pitoceli.exe" -Destination $packageDir
Copy-Item -Path (Join-Path $pyInstallerDist "pitoceli-worker\*") -Destination $workerPackageDir -Recurse

& $python tests\test_packaged_worker.py (Join-Path $workerPackageDir "pitoceli-worker.exe")
if ($LASTEXITCODE -ne 0) {
    throw "The packaged Python worker did not pass its smoke test."
}

$versionLine = Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"' | Select-Object -First 1
if (-not $versionLine) {
    throw "Could not read the Pitoceli version from Cargo.toml."
}
$version = $versionLine.Matches[0].Groups[1].Value
$innoCompiler = Get-Command iscc.exe -ErrorAction SilentlyContinue
if ($innoCompiler) {
    $iscc = $innoCompiler.Source
} else {
    $isccCandidates = @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    )
    $iscc = $isccCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $iscc) {
    throw "Install Inno Setup 6 to create the Windows installer."
}

& $iscc "/DAppVersion=$version" "packaging\pitoceli.iss"
if ($LASTEXITCODE -ne 0) {
    throw "Inno Setup could not create the installer."
}

Write-Output "Installer created: dist\installer\Pitoceli-Setup-$version.exe"
