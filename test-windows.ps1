$ErrorActionPreference = 'Stop'
$root = Join-Path ([System.IO.Path]::GetTempPath()) ("perekin-" + [guid]::NewGuid().ToString("N"))
$hostDir = Join-Path $root "pc"
$clientDir = Join-Path $root "mac"
$previous = $env:PEREKIN_DIR
function Start-PerekinTest($dir,$argument) {
    $env:PEREKIN_DIR=$dir
    $app=Start-Process -FilePath "$PSScriptRoot\perekin.exe" -WindowStyle Hidden -ArgumentList $argument -PassThru
    Start-Sleep -Seconds 2
    $app.Refresh()
    if($app.HasExited -or !$app.MainWindowHandle){throw "No window for $argument"}
    return $app
}
function Close-PerekinTest($app){
    if($app -and !$app.HasExited){
        [void]$app.CloseMainWindow()
        if(!$app.WaitForExit(6000)){throw "App did not close"}
    }
}
function Add-PerekinSample($dir,$sample){
    $id=[guid]::NewGuid().ToString('N')
    $entry=Join-Path $dir $id
    [void](New-Item $entry -ItemType Directory -Force)
    $sample | Set-Content "$entry\data" -NoNewline -Encoding utf8NoBOM
    @{id=$id;name="text.txt";text=$sample;size=$sample.Length;time=12345} | ConvertTo-Json | Set-Content "$entry\meta.json" -Encoding utf8NoBOM
    return $id
}
$pc=$null
$mac=$null
try{
    $one=Add-PerekinSample $hostDir 'pc-offline'
    $two=Add-PerekinSample $clientDir 'mac-offline'
    $pc=Start-PerekinTest $hostDir '--local'
    $pair=Get-Content "$hostDir\pair.json" -Raw | ConvertFrom-Json
    $pair.host='127.0.0.1'
    $pair|ConvertTo-Json|Set-Content "$clientDir\pair.json" -Encoding utf8NoBOM
    $mac=Start-PerekinTest $clientDir '--client'
    if((Get-Content "$clientDir\$one\data") -ne 'pc-offline' -or (Get-Content "$hostDir\$two\data") -ne 'mac-offline'){throw 'Invalid data'}
    Close-PerekinTest $mac
    $three=Add-PerekinSample $clientDir 'after-restart'
    $mac=Start-PerekinTest $clientDir '--client'
    if((Get-Content "$hostDir\$three\data") -ne 'after-restart'){throw 'Reconnect failed'}
    "PASS - two desktop processes, two-way replication, client restart"
}finally{
    Close-PerekinTest $mac
    Close-PerekinTest $pc
    $env:PEREKIN_DIR=$previous
    if((Split-Path (Resolve-Path $root) -Parent) -eq ([System.IO.Path]::GetTempPath()).TrimEnd('\') -and (Split-Path $root -Leaf) -match '^perekin-[a-f0-9]{32}$'){
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}
