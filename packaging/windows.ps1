param(
    [string]$Binary = "$PSScriptRoot\..\perekin.exe",
    [string]$Version = $env:PEREKIN_VERSION,
    [string]$Output = "$PSScriptRoot\..\Perekin-Setup.exe"
)
$ErrorActionPreference = 'Stop'
if (!$Version) {
    $Version = (Select-String -Path "$PSScriptRoot\..\Cargo.toml" -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
}
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw 'Expected a numeric release version' }
$Binary = (Resolve-Path -LiteralPath $Binary).Path
$Output = [IO.Path]::GetFullPath($Output)
if ($Output -eq $Binary) { throw 'Installer and input binary must be different files' }
$tools = Join-Path ([IO.Path]::GetTempPath()) ("PerekinBuild-" + [guid]::NewGuid().ToString('N'))
$previous = $env:NSISDIR
try {
    [void](New-Item $tools -ItemType Directory)
    $archive = Join-Path $tools 'nsis.tar.gz'
    $url = 'https://github.com/electron-userland/electron-builder-binaries/releases/download/nsis%402.0.4/nsis-bundle-3.13.tar.gz'
    Invoke-WebRequest -Uri $url -OutFile $archive
    if ((Get-FileHash $archive).Hash -ne 'c18e9ad9684cf4c5bbd7b768cbf1b056d40771d7bd9ae1b513346452decf89d2') {throw 'NSIS checksum mismatch'}
    tar -xzf $archive -C $tools nsis-bundle/windows
    if ($LASTEXITCODE) {throw 'NSIS extraction failed'}
    $env:NSISDIR = Join-Path $tools 'nsis-bundle\windows'
    & "$env:NSISDIR\makensis.exe" /V3 /INPUTCHARSET UTF8 "/DVERSION=$Version" "/DBINARY=$Binary" "/DOUTPUT=$Output" "$PSScriptRoot\windows.nsi"
    if ($LASTEXITCODE -or !(Test-Path -LiteralPath $Output)) {throw 'Installer build failed'}
} finally {
    $env:NSISDIR = $previous
    if ((Test-Path -LiteralPath $tools) -and (Split-Path (Resolve-Path $tools) -Parent) -eq ([IO.Path]::GetTempPath()).TrimEnd('\') -and (Split-Path $tools -Leaf) -match '^PerekinBuild-[a-f0-9]{32}$') {
        Remove-Item -LiteralPath $tools -Recurse -Force
    }
}
