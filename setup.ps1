$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

$env:Path = "$(Join-Path $env:USERPROFILE '.cargo\bin');$env:Path"

$vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
if (-not (Test-Path $vswhere)) {
    throw "Visual Studio Build Tools with the C++ workload are required."
}

$vsInstallPath = & $vswhere -latest -products "*" -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vsInstallPath) {
    throw "Install the Visual C++ build tools workload for Visual Studio 2022 or later."
}

$vsDevCmd = Join-Path $vsInstallPath "Common7\Tools\VsDevCmd.bat"
if (-not ("Pitoceli.NativePath" -as [type])) {
    Add-Type -Namespace Pitoceli -Name NativePath -MemberDefinition '[System.Runtime.InteropServices.DllImport("kernel32.dll", CharSet = System.Runtime.InteropServices.CharSet.Unicode, SetLastError = true)] public static extern uint GetShortPathName(string longPath, System.Text.StringBuilder shortPath, uint bufferSize);'
}

$vsDevCmdBuffer = New-Object System.Text.StringBuilder 4096
$vsDevCmdLength = [Pitoceli.NativePath]::GetShortPathName($vsDevCmd, $vsDevCmdBuffer, $vsDevCmdBuffer.Capacity)
if ($vsDevCmdLength -eq 0) {
    throw "Could not resolve the Visual Studio developer command script."
}
$vsDevCmdShort = $vsDevCmdBuffer.ToString()
if ($vsDevCmdShort -match "\s") {
    throw "Windows short paths are unavailable for Visual Studio. Run this from Developer PowerShell for Visual Studio."
}

$projectPathBuffer = New-Object System.Text.StringBuilder 4096
$projectPathLength = [Pitoceli.NativePath]::GetShortPathName($PSScriptRoot, $projectPathBuffer, $projectPathBuffer.Capacity)
if ($projectPathLength -eq 0) {
    throw "Could not resolve the Pitoceli project directory."
}
$projectPathShort = $projectPathBuffer.ToString()
if ($projectPathShort -match "\s") {
    throw "Windows short paths are unavailable for the project directory. Run this from Developer PowerShell for Visual Studio."
}

if (-not (Test-Path ".venv\Scripts\python.exe")) {
    python -m venv .venv
}

& ".venv\Scripts\python.exe" -m pip install --upgrade pip
& ".venv\Scripts\python.exe" -m pip install -r requirements.txt

$command = "call $vsDevCmdShort -arch=x64 -host_arch=x64 >nul && cd /d $projectPathShort && cargo run --release"
& $env:ComSpec /c $command
if ($LASTEXITCODE -ne 0) {
    throw "Pitoceli could not be built or started (exit code $LASTEXITCODE)."
}
