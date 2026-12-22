# Records the README tour: debug build, isolated data dir, DevTools port 9223.
# Then: python scripts/demo/build.py 1.6 15 1280 70 docs/media/tour.webp  (needs Pillow; reads %TEMP%\devres-demo)
$out = "$env:TEMP\devres-demo"
New-Item -ItemType Directory -Force $out | Out-Null
$data = "$env:TEMP\devres-test"
$env:DEVRES_DATA_DIR = $data
$env:WEBVIEW2_USER_DATA_FOLDER = "$data\webview"
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9223 --disable-features=CalculateNativeWinOcclusion"
Get-Process devres -EA 0 | ? { $_.Path -like "$PSScriptRoot\..\..\*" -or $_.Path -like 'E:\ProjectDev\*' } | Stop-Process -Force
$p = Start-Process "$PSScriptRoot\..\..\app\src-tauri\target\debug\devres.exe" -PassThru
Start-Sleep 12
node "$PSScriptRoot\record.mjs" $out
Stop-Process -Id $p.Id -Force
