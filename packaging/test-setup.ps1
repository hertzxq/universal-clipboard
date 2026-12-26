# Run only on a fresh Windows CI runner. Leave any existing installation alone.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'This smoke test requires a hosted GitHub Actions runner.'
}
$dir = Join-Path $env:LOCALAPPDATA 'Programs\Perekin'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Perekin'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Перекинь.lnk'
if ((Test-Path $dir) -or (Test-Path $key) -or (Test-Path $shortcut)) { throw 'Existing installation' }
Add-Type -AssemblyName System.Drawing
function Assert-PerekinIcon([string]$Path) {
    $icon = [System.Drawing.Icon]::ExtractAssociatedIcon((Resolve-Path $Path).Path)
    $image = $icon.ToBitmap()
    try {
        $center = $image.GetPixel([int]($image.Width / 2), [int]($image.Height / 2))
        if ($center.B -lt 180 -or $center.R -gt 140 -or $center.G -gt 140) {
            throw "Perekin icon missing in $Path"
        }
    } finally {
        $image.Dispose()
        $icon.Dispose()
    }
}
Assert-PerekinIcon .\Perekin-Windows.exe
Assert-PerekinIcon .\Perekin-Setup.exe
$setup = Start-Process -FilePath '.\Perekin-Setup.exe' -ArgumentList '/S' -WindowStyle Hidden -Wait -PassThru
if ($setup.ExitCode -or !(Test-Path $shortcut) -or !(Test-Path $key)) { throw 'Setup failed' }
if ((Get-FileHash "$dir\perekin.exe").Hash -ne (Get-FileHash '.\Perekin-Windows.exe').Hash) { throw 'Binary mismatch' }
$remove = Start-Process -FilePath "$dir\Uninstall.exe" -ArgumentList '/S' -WindowStyle Hidden -Wait -PassThru
if ($remove.ExitCode -or (Test-Path $shortcut) -or (Test-Path $key) -or (Test-Path "$dir\perekin.exe")) {
    throw 'Uninstall failed'
}
