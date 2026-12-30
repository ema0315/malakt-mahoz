param([string]$Zip, [string]$Old, [string]$New)
$ErrorActionPreference = 'Stop'

$dir = Join-Path $env:LOCALAPPDATA 'Programs\Malakt Mahoz'
$exe = Join-Path $dir 'malakt-mahoz.exe'
$shortcut = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Malakt Mahoz.lnk'
$data = Join-Path $env:LOCALAPPDATA 'malakt-mahoz\q7xk2mvp.txt'
$unpacked = Join-Path ([IO.Path]::GetTempPath()) 'msi-check-q7xk2mvp'
Remove-Item -LiteralPath $unpacked -Recurse -Force -ErrorAction SilentlyContinue
Expand-Archive -LiteralPath $Zip -DestinationPath $unpacked -Force
$files = Get-ChildItem -LiteralPath (Get-ChildItem -LiteralPath $unpacked -Directory).FullName -File

function Check([bool]$ok, [string]$what) {
    if (-not $ok) { throw "確認に失敗しました: $what" }
    Write-Host "確認できました: $what"
}
function Msi([string]$action, [string]$package) {
    $run = Start-Process msiexec.exe -ArgumentList @($action, "`"$package`"", '/qn', '/norestart') -Wait -PassThru
    Write-Host "msiexec $action の終了コード: $($run.ExitCode)"
    return $run.ExitCode
}
function Same {
    foreach ($file in $files) {
        $installed = Join-Path $dir $file.Name
        if (-not (Test-Path -LiteralPath $installed)) { return $false }
        if ((Get-FileHash -LiteralPath $installed).Hash -ne (Get-FileHash -LiteralPath $file.FullName).Hash) { return $false }
    }
    return $true
}
function Entries {
    @(Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -eq 'Malakt Mahoz' })
}
function OnPath {
    ([string][Environment]::GetEnvironmentVariable('Path', 'User') -split ';') -contains $dir
}

New-Item -ItemType Directory -Force -Path (Split-Path $data), $dir | Out-Null
Set-Content -LiteralPath $data -Value 'k92cvb'
foreach ($file in $files) { Set-Content -LiteralPath (Join-Path $dir $file.Name) -Value 'k3vd' }

Check ((Msi '/i' $Old) -eq 0) 'zip で入れた場所にインストールする'
Check (Same) 'msi の中身に置き換わる'
Check (Test-Path -LiteralPath $shortcut) 'スタートメニューにショートカットがある'
Check (OnPath) 'PATH に入る'
Check ((Entries).Count -eq 1) 'アプリの一覧に 1 件ある'

$app = Start-Process -FilePath $exe -PassThru
Start-Sleep -Seconds 10
Check (-not $app.HasExited) '起動する'
Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith("$dir\") } | Stop-Process -Force
Start-Sleep -Seconds 2

Move-Item -LiteralPath $exe -Destination (Join-Path $dir '.malakt-mahoz.exe.old') -Force
Set-Content -LiteralPath $exe -Value 'w8pz'
$updated = (Get-FileHash -LiteralPath $exe).Hash
Check ((Msi '/fa' $Old) -ne 0) '修復は断る'
Check ((Get-FileHash -LiteralPath $exe).Hash -eq $updated) '更新したファイルは修復で戻らない'

Check ((Msi '/i' $New) -eq 0) '新しい msi で上書きする'
Check (Same) '上書きで中身が置き換わる'
Check ((Entries).Count -eq 1) '上書きのあともアプリの一覧は 1 件'
$version = (Entries)[0].DisplayVersion
Check ((Msi '/i' $Old) -ne 0) '古い msi は断る'
Check ((Entries)[0].DisplayVersion -eq $version) '古い msi のあともバージョンは変わらない'

Check ((Msi '/x' $New) -eq 0) 'アンインストールする'
Check (-not (Test-Path -LiteralPath $dir)) 'インストール先がなくなる'
Check (-not (Test-Path -LiteralPath $shortcut)) 'ショートカットがなくなる'
Check (-not (OnPath)) 'PATH から外れる'
Check ((Entries).Count -eq 0) 'アプリの一覧から消える'
Check (Test-Path -LiteralPath $data) 'ユーザーのデータは残る'
