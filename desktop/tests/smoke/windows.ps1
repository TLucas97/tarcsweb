$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms, UIAutomationClient, UIAutomationTypes

function Save-DesktopCapture($name, $format) {
    $bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bitmap = [System.Drawing.Bitmap]::new($bounds.Width, $bounds.Height)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
        $bitmap.Save((Join-Path $env:TARCSWEB_SMOKE_DIR $name), $format)
    } finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
}

$exe = (Resolve-Path sidecar/tarcsweb-desktop.exe).Path
& $exe --register-notifications
if ($LASTEXITCODE -ne 0) { throw 'The installer registration command failed' }

$env:TARCSWEB_SMOKE_DIR = (Resolve-Path smoke).Path
$desktop = [System.Windows.Automation.AutomationElement]::RootElement
$message = [System.Windows.Automation.PropertyCondition]::new(
    [System.Windows.Automation.AutomationElement]::NameProperty, 'This is a debug toast.')
$captured = $false
$reported = $false
$deadline = [DateTime]::UtcNow.AddSeconds(62)
$app = Start-Process -FilePath $exe -NoNewWindow -PassThru
# Windows PowerShell needs the handle open before exit to read ExitCode.
$null = $app.Handle
try {
    while (!$app.HasExited -and [DateTime]::UtcNow -lt $deadline) {
        if (!$reported -and (Test-Path smoke/smoke.json)) {
            Save-DesktopCapture 'screenshot.png' ([System.Drawing.Imaging.ImageFormat]::Png)
            $reported = $true
        }
        if (!$captured) {
            $text = $desktop.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $message)
            if ($text -and !$text.Current.IsOffscreen) {
                # Let the shell finish sliding the banner into place.
                Start-Sleep -Milliseconds 400
                if (!$text.Current.IsOffscreen -and !$text.Current.BoundingRectangle.IsEmpty) {
                    Save-DesktopCapture 'toast.jpg' ([System.Drawing.Imaging.ImageFormat]::Jpeg)
                    $captured = $true
                }
            }
        }
        if ($reported -and $captured) { break }
        Start-Sleep -Milliseconds 100
    }
    if (!$app.WaitForExit(6000)) { throw 'The app did not exit' }
    if ($app.ExitCode -ne 0) { throw "The app exited with $($app.ExitCode)" }
    if (!$reported) { throw 'The app exited before the window capture' }
    if (!$captured) { Write-Output '::warning::Windows did not show the smoke toast on screen' }
} finally {
    if (!$app.HasExited) { $app.Kill() }
}
