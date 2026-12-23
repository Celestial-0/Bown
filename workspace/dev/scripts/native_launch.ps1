# SPDX-License-Identifier: MIT OR Apache-2.0
# Capture only this fixture's window. No mouse/keyboard input or foreground activation.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$WorkingDirectory,
    [Parameter(Mandatory)][string]$EvidenceDirectory,
    [switch]$ExpectMissingResource
)
$ErrorActionPreference = 'Stop'
$Executable = (Resolve-Path -LiteralPath $Executable).Path
$WorkingDirectory = (Resolve-Path -LiteralPath $WorkingDirectory).Path
$EvidenceDirectory = (Resolve-Path -LiteralPath $EvidenceDirectory).Path

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class BownFixtureWindow {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int command);
    private delegate bool EnumProc(IntPtr h, IntPtr p);
    [DllImport("user32.dll")] private static extern bool EnumWindows(EnumProc callback, IntPtr p);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] private static extern int GetWindowText(IntPtr h, StringBuilder text, int count);
    public static IntPtr FindFixture(uint processId) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, p) => {
            uint owner; GetWindowThreadProcessId(h, out owner);
            if (owner != processId) return true;
            var title = new StringBuilder(256); GetWindowText(h, title, title.Capacity);
            if (title.ToString() != "Bown GPUI release fixture") return true;
            found = h; return false;
        }, IntPtr.Zero);
        return found;
    }
    public static uint ForegroundProcessId() {
        uint owner; GetWindowThreadProcessId(GetForegroundWindow(), out owner); return owner;
    }
    [DllImport("dwmapi.dll")] public static extern int DwmFlush();
}
'@

$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = [Security.Principal.WindowsPrincipal]::new($identity)
$elevated = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if ($elevated) { throw 'Run native qualification with a standard, non-elevated token.' }

$start = [Diagnostics.ProcessStartInfo]::new()
$start.FileName = $Executable
$start.WorkingDirectory = $WorkingDirectory
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
# STARTF_USESHOWWINDOW suppresses the backend's initial activating ShowWindow.
# The exact owned window is then shown with SW_SHOWNOACTIVATE below.
$start.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$start.StandardOutputEncoding = [Text.Encoding]::UTF8
$start.StandardErrorEncoding = [Text.Encoding]::UTF8
# No Cargo, Visual Studio, SDK or checkout entries in the child PATH.
$start.Environment['PATH'] = "$env:SystemRoot\System32;$env:SystemRoot"
foreach ($name in @($start.Environment.Keys)) {
    if ($name -match '^(CARGO|RUST|GPUI|VSINSTALLDIR|VCINSTALLDIR|VSCMD|WindowsSdk|INCLUDE$|LIB$|LIBPATH$)') {
        $start.Environment.Remove($name) | Out-Null
    }
}

$foregroundBefore = [BownFixtureWindow]::GetForegroundWindow()
$process = [Diagnostics.Process]::Start($start)
$stdout = $process.StandardOutput.ReadToEndAsync()
$stderr = $process.StandardError.ReadToEndAsync()
$record = [ordered]@{
    timestampUtc = [DateTime]::UtcNow.ToString('o')
    executable = $Executable
    executableSha256 = (Get-FileHash -LiteralPath $Executable -Algorithm SHA256).Hash.ToLowerInvariant()
    workingDirectory = $WorkingDirectory
    path = $start.Environment['PATH']
    elevated = $elevated
    processId = $process.Id
    missingResourceExpected = [bool]$ExpectMissingResource
}
try {
    if ($ExpectMissingResource) {
        if (-not $process.WaitForExit(15000)) { throw 'Missing-resource launch did not exit.' }
        $record.exitCode = $process.ExitCode
        if ($record.exitCode -ne 2) { throw "Expected exit 2, got $($record.exitCode)." }
    } else {
        if (-not $process.WaitForInputIdle(30000)) { throw 'GUI did not become idle in 30 seconds.' }
        $process.Refresh()
        if ($process.HasExited) { throw "GUI exited early: $($process.ExitCode)." }
        $handle = [BownFixtureWindow]::FindFixture($process.Id)
        if ($handle -eq [IntPtr]::Zero) { throw 'Fixture has no native top-level window.' }
        [BownFixtureWindow]::ShowWindow($handle, 4) | Out-Null
        $record.windowTitle = 'Bown GPUI release fixture'
        $record.windowVisible = [BownFixtureWindow]::IsWindowVisible($handle)
        if (-not $record.windowVisible) { throw 'Fixture window is not marked visible by Windows.' }
        $record.foregroundUnchanged = [BownFixtureWindow]::GetForegroundWindow() -eq $foregroundBefore
        $record.fixtureHasForeground = [BownFixtureWindow]::ForegroundProcessId() -eq $process.Id
        if ($record.fixtureHasForeground) { throw 'Fixture unexpectedly acquired foreground focus.' }
        [BownFixtureWindow]::DwmFlush() | Out-Null
        $rect = [BownFixtureWindow+Rect]::new()
        if (-not [BownFixtureWindow]::GetWindowRect($handle, [ref]$rect)) { throw 'GetWindowRect failed.' }
        $record.windowWidth = $rect.Right - $rect.Left
        $record.windowHeight = $rect.Bottom - $rect.Top
        $bitmap = [Drawing.Bitmap]::new($record.windowWidth, $record.windowHeight)
        $graphics = [Drawing.Graphics]::FromImage($bitmap)
        $dc = $graphics.GetHdc()
        try {
            $record.printWindowSucceeded = [BownFixtureWindow]::PrintWindow($handle, $dc, 2)
        } finally {
            $graphics.ReleaseHdc($dc)
            $graphics.Dispose()
        }
        try {
            $bitmap.Save((Join-Path $EvidenceDirectory 'window.png'), [Drawing.Imaging.ImageFormat]::Png)
        } finally { $bitmap.Dispose() }
        # PrintWindow success alone is not proof of rendering: inspect window.png.
        $process.Modules | ForEach-Object {
            [ordered]@{ name = $_.ModuleName; path = $_.FileName; version = $_.FileVersionInfo.FileVersion }
        } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $EvidenceDirectory 'loaded-modules.json') -Encoding utf8
        [BownFixtureWindow]::PostMessage($handle, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
        if (-not $process.WaitForExit(10000)) { throw 'Fixture did not exit after WM_CLOSE.' }
        $record.exitCode = $process.ExitCode
        if ($record.exitCode -ne 0) { throw "GUI closed with exit $($record.exitCode)." }
    }
} finally {
    if (-not $process.HasExited) {
        # Only the process started by this invocation is eligible for cleanup.
        $process.Kill()
        $process.WaitForExit()
    }
    $stdout.GetAwaiter().GetResult() | Set-Content -LiteralPath (Join-Path $EvidenceDirectory 'stdout.txt') -Encoding utf8
    $stderrText = $stderr.GetAwaiter().GetResult()
    $stderrText | Set-Content -LiteralPath (Join-Path $EvidenceDirectory 'stderr.txt') -Encoding utf8
    $record | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $EvidenceDirectory 'launch.json') -Encoding utf8
    $process.Dispose()
}
if ($ExpectMissingResource -and $stderrText -notmatch 'required external resource unavailable') {
    throw 'Missing-resource diagnostic was absent.'
}
$record | ConvertTo-Json -Depth 4
