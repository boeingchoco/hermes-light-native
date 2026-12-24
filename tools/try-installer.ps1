# Installs the built setup silently, starts the app, takes a picture of it, starts it a second time, and removes it again.
# Meant for a throwaway Windows (CI). It refuses to run where Hermes Light Native is installed or has saved data.
param(
    [Parameter(Mandatory)] [string] $Dist,
    [Parameter(Mandatory)] [string] $Out
)
$ErrorActionPreference = 'Stop'
$program = "$env:LOCALAPPDATA\Programs\HermesLightNative"
$data = "$env:APPDATA\HermesLightNative"
$exe = "$program\hermes-light-native.exe"
$uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\HermesLightNative'

function Check([string] $what, [bool] $ok) {
    if (-not $ok) { throw "FAILED: $what" }
    Write-Host "ok: $what"
}

function Wait-Until([int] $seconds, [scriptblock] $test) {
    $end = (Get-Date).AddSeconds($seconds)
    while ((Get-Date) -lt $end) {
        if (& $test) { return $true }
        Start-Sleep -Milliseconds 200
    }
    return $false
}

function Save-Screen([string] $path) {
    Add-Type -AssemblyName System.Windows.Forms, System.Drawing
    $area = [System.Windows.Forms.SystemInformation]::VirtualScreen
    $picture = [System.Drawing.Bitmap]::new($area.Width, $area.Height)
    $canvas = [System.Drawing.Graphics]::FromImage($picture)
    $canvas.CopyFromScreen($area.Location, [System.Drawing.Point]::Empty, $area.Size)
    $picture.Save($path)
    $canvas.Dispose(); $picture.Dispose()
}

if ((Test-Path $program) -or (Test-Path $data)) { throw 'Hermes Light Native is on this PC already. Not touching it.' }
New-Item -ItemType Directory -Force $Out | Out-Null
$setup = (Get-Item "$Dist\Hermes-Light-Native-Setup-*-x64.exe").FullName

try {
    $run = Start-Process $setup -ArgumentList '/S' -Wait -PassThru
    Check 'the installer ends without an error' ($run.ExitCode -eq 0)
    Check 'the program is installed' (Test-Path $exe)
    Check 'the licences are installed' (Test-Path "$program\licenses\THIRD-PARTY.txt")
    Check 'the start menu has a shortcut' (Test-Path "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Hermes Light Native.lnk")
    Check 'Windows lists it for removal' (Test-Path $uninstall)

    $started = Get-Date
    $app = Start-Process $exe -PassThru
    $shown = Wait-Until 30 { $app.Refresh(); $app.HasExited -or $app.MainWindowHandle -ne 0 }
    Check 'a window opens' ($shown -and -not $app.HasExited)
    Write-Host "window after $([int]((Get-Date) - $started).TotalMilliseconds) ms, title '$($app.MainWindowTitle)'"
    Start-Sleep -Seconds 4
    Save-Screen "$Out\first-start.png"
    $app.Refresh()
    Check 'it keeps running' (-not $app.HasExited)
    Write-Host "memory: $([int]($app.PrivateMemorySize64 / 1MB)) MB private, $([int]($app.WorkingSet64 / 1MB)) MB working set"

    $second = Start-Process $exe -PassThru
    Check 'a second start hands over and ends' ($second.WaitForExit(10000))
    $app.Refresh()
    Check 'the first window is still there' (-not $app.HasExited)

    $busy = Start-Process $setup -ArgumentList '/S' -Wait -PassThru
    Check 'the installer does not replace a running program' ($busy.ExitCode -eq 2)

    [void] $app.CloseMainWindow()
    Check 'closing the window ends the program' ($app.WaitForExit(10000))
    Check 'it ends without an error' ($app.ExitCode -eq 0)

    $again = Start-Process $setup -ArgumentList '/S' -Wait -PassThru
    Check 'installing over it works' ($again.ExitCode -eq 0)

    # The uninstaller copies itself away and returns at once; "_?=" would leave it behind.
    Start-Process "$program\uninstall.exe" -ArgumentList '/S' -Wait
    Check 'the program folder is gone' (Wait-Until 20 { -not (Test-Path $program) })
    Check 'the entry for removal is gone' (-not (Test-Path $uninstall))
    Check 'a silent removal keeps the saved data' (Test-Path $data)
}
finally {
    if (Test-Path "$data\logs") { Copy-Item "$data\logs\*" $Out }
    Get-Process hermes-light-native -ErrorAction SilentlyContinue | Stop-Process -Force
    Get-ChildItem $Out | Format-Table Name, Length
    Get-Content "$Out\app.log" -ErrorAction SilentlyContinue | Select-Object -Last 40
}
