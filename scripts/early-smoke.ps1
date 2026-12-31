param([Parameter(Mandatory)][string]$Archive)

$ErrorActionPreference = 'Stop'
$place = Join-Path ([IO.Path]::GetTempPath()) "early-smoke-$(Get-Random)"
Expand-Archive -Path $Archive -DestinationPath $place
$exe = (Get-ChildItem $place -Recurse -Filter malakt-mahoz.exe | Select-Object -First 1).FullName
$env:MALAKT_MAHOZ_DATA = Join-Path $place 'data'
$title = "zr8w$(Get-Random)"

function Invoke-App {
    $output = & $exe @args | Out-String
    if ($LASTEXITCODE -ne 0) { throw "コマンドが失敗しました: $args" }
    $output
}

function Assert-Running {
    $app.Refresh()
    if ($app.HasExited) { throw "アプリが終了しました。終了コード: $($app.ExitCode)" }
}

$app = Start-Process $exe -PassThru
try {
    $until = (Get-Date).AddSeconds(90)
    do {
        Start-Sleep -Seconds 1
        Assert-Running
        if ((Get-Date) -gt $until) { throw 'ウィンドウが開きません。' }
    } until ($app.MainWindowHandle -ne 0)

    Invoke-App call create_task (@{ title = $title } | ConvertTo-Json -Compress) | Out-Null
    if (-not (Invoke-App tasks --all).Contains($title)) { throw '作ったタスクが一覧にありません。' }

    Start-Sleep -Seconds 20
    Assert-Running
    if (-not $app.Responding) { throw 'ウィンドウが応答しません。' }
}
finally {
    if (-not $app.HasExited) { taskkill /T /F /PID $app.Id | Out-Null }
}
Write-Output '起動と操作の確認が通りました。'
