#requires -Version 5.1
# FlashLauncher end-to-end UI smoke test (real desktop session required).
#
# Usage:
#   powershell -ExecutionPolicy Bypass -File tests\ui_smoke.ps1 [-Exe <path>]
#
# Covers: popup show/filter/launch/hide, single instance re-show, calculator
# clipboard copy, global hotkey toggle, blur auto-hide, partial "Settings" keyword,
# Settings validation + add directory + hotkey/max-results/recursive edits,
# config persistence, new hotkey registration, close/reopen settings.

param(
    [string]$Exe = ''
)

$ErrorActionPreference = 'Stop'
$RepoRoot = Split-Path -Parent $PSScriptRoot
if (-not $Exe) {
    $rel = Join-Path $RepoRoot 'target\release\flashlauncher.exe'
    $dbg = Join-Path $RepoRoot 'target\debug\flashlauncher.exe'
    if (Test-Path $rel) { $Exe = $rel } elseif (Test-Path $dbg) { $Exe = $dbg } else { throw 'flashlauncher.exe not built' }
}
if (-not (Test-Path $Exe)) { throw "exe not found: $Exe" }
$Fixtures = Join-Path $RepoRoot 'tests\fixtures'
$Marker = Join-Path $Fixtures 'target\marker.txt'

Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public class FLUi {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, StringBuilder sb, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr h, StringBuilder sb, int n);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);

  public static IntPtr FindVisible(uint wantPid, string className, string titleContains) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint pid; GetWindowThreadProcessId(h, out pid);
      if (pid == wantPid && IsWindowVisible(h)) {
        var c = new StringBuilder(128); GetClassNameW(h, c, 128);
        var t = new StringBuilder(256); GetWindowTextW(h, t, 256);
        bool classOk = className == null || c.ToString() == className;
        bool titleOk = titleContains == null
            || (titleContains == "<empty>" ? t.Length == 0 : t.ToString().Contains(titleContains));
        if (classOk && titleOk) { found = h; return false; }
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
"@
[FLUi]::SetProcessDPIAware() | Out-Null

$script:pass = 0
$script:fail = 0
function Check([string]$name, [bool]$cond, [string]$detail = '') {
    if ($cond) { $script:pass++; Write-Output ("PASS " + $name + $(if ($detail) { "  ($detail)" } else { '' })) }
    else { $script:fail++; Write-Output ("FAIL " + $name + $(if ($detail) { "  ($detail)" } else { '' })) }
}
function Stop-App {
    Get-Process flashlauncher -ErrorAction SilentlyContinue | ForEach-Object { try { $_.Kill() } catch {} }
    Start-Sleep -Milliseconds 400
}
function Wait-Window([uint32]$pidValue, [string]$cls, [string]$title, [int]$timeoutMs = 5000) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $timeoutMs) {
        $h = [FLUi]::FindVisible($pidValue, $cls, $title)
        if ($h -ne [IntPtr]::Zero) { return $h }
        Start-Sleep -Milliseconds 100
    }
    return [IntPtr]::Zero
}
function Wait-WindowGone([uint32]$pidValue, [string]$cls, [string]$title, [int]$timeoutMs = 5000) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $timeoutMs) {
        $h = [FLUi]::FindVisible($pidValue, $cls, $title)
        if ($h -eq [IntPtr]::Zero) { return $true }
        Start-Sleep -Milliseconds 100
    }
    return $false
}
function Focus-Window([IntPtr]$h, [int]$timeoutMs = 3000) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $timeoutMs) {
        [FLUi]::SetForegroundWindow($h) | Out-Null
        if ([FLUi]::GetForegroundWindow() -eq $h) {
            # GPUI finishes activation/focus one frame after the window becomes visible.
            Start-Sleep -Milliseconds 350
            return $true
        }
        Start-Sleep -Milliseconds 100
    }
    return $false
}
function Send-Keys([string]$keys, [int]$waitMs = 400) {
    [System.Windows.Forms.SendKeys]::SendWait($keys)
    Start-Sleep -Milliseconds $waitMs
}
function Click-Logical([IntPtr]$h, [double]$lx, [double]$ly) {
    $pt = New-Object FLUi+POINT
    $pt.X = 0; $pt.Y = 0
    [FLUi]::ClientToScreen($h, [ref]$pt) | Out-Null
    $scale = [FLUi]::GetDpiForWindow($h) / 96.0
    $x = [int]($pt.X + $lx * $scale)
    $y = [int]($pt.Y + $ly * $scale)
    [FLUi]::SetCursorPos($x, $y) | Out-Null
    Start-Sleep -Milliseconds 100
    [FLUi]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 60
    [FLUi]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 300
}
function Select-All-Type([string]$text) {
    Send-Keys '^a' 120
    Send-Keys $text 250
}

Stop-App
if (Test-Path $Marker) { Remove-Item $Marker -Force }
$Tmp = Join-Path $env:TEMP ("flashlauncher-ui-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $Tmp | Out-Null
$Cfg = Join-Path $Tmp 'flashlauncher.ini'
$Usage = Join-Path $Tmp 'flashlauncher.usage'
$ini = "[Launcher]`r`nDirectory=$Fixtures`r`nHotkey=Ctrl+Alt+Space`r`nMaxResults=200`r`nRecursive=1`r`n"
[System.IO.File]::WriteAllText($Cfg, $ini, (New-Object System.Text.UTF8Encoding($false)))

try {
    $proc = Start-Process -FilePath $Exe -ArgumentList '--config', $Cfg, '--dir', $Fixtures, '--show' -PassThru
    $procId = [uint32]$proc.Id
    $popup = Wait-Window $procId 'Zed::Window' '<empty>'
    Check 'A1 popup shown on startup (--show)' ($popup -ne [IntPtr]::Zero)
    Check 'A2 process alive' ([bool](Get-Process -Id $procId -ErrorAction SilentlyContinue))

    Focus-Window $popup | Out-Null
    Send-Keys 'marker' 500
    Send-Keys '{ENTER}' 1400
    Check 'A3 Enter launched MarkerTest.exe' (Test-Path $Marker)
    Check 'A4 popup hidden after launch' (Wait-WindowGone $procId 'Zed::Window' '<empty>' 2500)
    Check 'A5 process alive after launch' ([bool](Get-Process -Id $procId -ErrorAction SilentlyContinue))
    $usageText = if (Test-Path $Usage) { Get-Content $Usage -Raw } else { '' }
    Check 'A6 usage count persisted for launched target' ($usageText -match '(?m)^1\t.*markertest\.exe\r?$') $usageText
    if (Test-Path $Marker) { Remove-Item $Marker -Force }

    $second = Start-Process -FilePath $Exe -ArgumentList '--config', $Cfg -PassThru
    $second.WaitForExit(5000) | Out-Null
    Check 'B1 second instance exits' ($second.HasExited -and $second.ExitCode -eq 0)
    $popup2 = Wait-Window $procId 'Zed::Window' '<empty>' 4000
    Check 'B2 second instance re-shows existing popup' ($popup2 -ne [IntPtr]::Zero)

    Set-Clipboard -Value 'SENTINEL_NOT_THE_ANSWER'
    Focus-Window $popup2 | Out-Null
    Send-Keys '2{+}3*4' 600
    Send-Keys '{ENTER}' 700
    $clip = (Get-Clipboard -Raw).Trim()
    Check 'C1 calculator Enter copies result to clipboard' ($clip -eq '14') ("clip=$clip")
    Check 'C2 popup stays open after copying result' ([FLUi]::FindVisible($procId, 'Zed::Window', '<empty>') -ne [IntPtr]::Zero)
    Send-Keys '{ESC}' 500
    Check 'C3 Esc hides popup' (Wait-WindowGone $procId 'Zed::Window' '<empty>' 2500)

    Send-Keys '^% ' 800
    $hot1 = [FLUi]::FindVisible($procId, 'Zed::Window', '<empty>')
    Check 'D1 hotkey shows popup' ($hot1 -ne [IntPtr]::Zero)
    Focus-Window $hot1 | Out-Null
    # Default list: recently used Calculator (count 1) ties MarkerTest; "calculator"
    # sorts before "markertest.exe", so Enter re-copies the last result.
    Set-Clipboard -Value 'SENTINEL_CALC_ROW'
    Send-Keys '{ENTER}' 700
    $clipRow = (Get-Clipboard -Raw).Trim()
    Check 'D1b default list reuses Calculator target and copies last result' ($clipRow -eq '14') ("clip=$clipRow")
    Check 'D1c popup stays open after Calculator target copy' ([FLUi]::FindVisible($procId, 'Zed::Window', '<empty>') -ne [IntPtr]::Zero)
    $usageText = if (Test-Path $Usage) { Get-Content $Usage -Raw } else { '' }
    Check 'D1d Calculator target usage count incremented' ($usageText -match '(?m)^2\t::calculator\r?$') $usageText
    Check 'D1e Calculator last expression/result persisted' ($usageText -match '(?m)^calc\t2\+3\*4\t14\r?$') $usageText
    Send-Keys '^% ' 700
    Check 'D2 hotkey toggles popup closed' (Wait-WindowGone $procId 'Zed::Window' '<empty>' 2500)

    # Settings command from the input box.
    Send-Keys '^% ' 800
    $popup3 = Wait-Window $procId 'Zed::Window' '<empty>' 3000
    Focus-Window $popup3 | Out-Null
    Send-Keys 'SETT' 500
    Send-Keys '{ENTER}' 1200
    $settings = Wait-Window $procId 'Zed::Window' 'Settings' 4000
    Check 'E1 typing partial case-insensitive SETT + Enter opens Settings window' ($settings -ne [IntPtr]::Zero)
    Check 'E2 popup hidden when Settings opens' ([FLUi]::FindVisible($procId, 'Zed::Window', '<empty>') -eq [IntPtr]::Zero)
    $usageText = if (Test-Path $Usage) { Get-Content $Usage -Raw } else { '' }
    Check 'E2b Settings usage count persisted' ($usageText -match '(?m)^1\t::settings\r?$') $usageText

    Focus-Window $settings | Out-Null
    # Invalid hotkey (no modifier) must be rejected and keep the window open.
    Click-Logical $settings 607 410
    Select-All-Type 'K'
    Click-Logical $settings 722 707
    Start-Sleep -Milliseconds 500
    Check 'E3 invalid hotkey keeps Settings open' ([FLUi]::FindVisible($procId, 'Zed::Window', 'Settings') -ne [IntPtr]::Zero)

    # Fix hotkey, set MaxResults=50, add C:\Windows, disable recursion, save.
    Click-Logical $settings 607 410
    Select-All-Type 'Ctrl{+}Shift{+}Space'
    Click-Logical $settings 676 488
    Select-All-Type '50'
    Click-Logical $settings 721 566      # recursive toggle -> off
    Click-Logical $settings 313 281      # add-directory input
    Send-Keys 'C:\Windows' 250
    Click-Logical $settings 634 281      # Add button
    Start-Sleep -Milliseconds 400
    Click-Logical $settings 722 707      # Save
    Check 'E4 Settings closes after successful save' (Wait-WindowGone $procId 'Zed::Window' 'Settings' 4000)
    $iniText = if (Test-Path $Cfg) { Get-Content $Cfg -Raw } else { '' }
    Check 'E5 INI has extra directory' ($iniText -match '(?m)^ExtraDirectory=C:\\Windows\r?$') $iniText
    Check 'E6 INI has new hotkey' ($iniText -match '(?m)^Hotkey=Ctrl\+Shift\+Space\r?$')
    Check 'E7 INI has MaxResults=50' ($iniText -match '(?m)^MaxResults=50\r?$')
    Check 'E8 INI has Recursive=0' ($iniText -match '(?m)^Recursive=0\r?$')
    Check 'E9 app alive after save' ([bool](Get-Process -Id $procId -ErrorAction SilentlyContinue))

    # New hotkey must be registered dynamically.
    Send-Keys '^+ ' 800
    $hot2 = [FLUi]::FindVisible($procId, 'Zed::Window', '<empty>')
    Check 'F1 new hotkey shows popup' ($hot2 -ne [IntPtr]::Zero)
    Send-Keys '^+ ' 700
    Check 'F2 new hotkey hides popup' (Wait-WindowGone $procId 'Zed::Window' '<empty>' 2500)

    # Blur auto-hide.
    Send-Keys '^+ ' 800
    $popup4 = Wait-Window $procId 'Zed::Window' '<empty>' 3000
    $notepad = Start-Process notepad -PassThru
    Start-Sleep -Milliseconds 900
    [FLUi]::SetForegroundWindow($notepad.MainWindowHandle) | Out-Null
    Check 'G1 popup auto-hides on focus loss' (Wait-WindowGone $procId 'Zed::Window' '<empty>' 3000)
    Stop-Process -Id $notepad.Id -Force -ErrorAction SilentlyContinue

    # Close Settings with X, reopen, close with Esc.
    Send-Keys '^+ ' 800
    $p5 = Wait-Window $procId 'Zed::Window' '<empty>' 3000
    Focus-Window $p5 | Out-Null
    Send-Keys 'sett' 400
    Send-Keys '{ENTER}' 1200
    $settings2 = Wait-Window $procId 'Zed::Window' 'Settings' 4000
    Focus-Window $settings2 | Out-Null
    Click-Logical $settings2 757 18      # close (X) caption button
    Check 'H1 Settings closes via titlebar X' (Wait-WindowGone $procId 'Zed::Window' 'Settings' 3000)
    Check 'H2 app alive after X close' ([bool](Get-Process -Id $procId -ErrorAction SilentlyContinue))

    Send-Keys '^+ ' 800
    $p6 = Wait-Window $procId 'Zed::Window' '<empty>' 3000
    Focus-Window $p6 | Out-Null
    Send-Keys 'tings' 400
    Send-Keys '{ENTER}' 1200
    $settings3 = Wait-Window $procId 'Zed::Window' 'Settings' 4000
    Check 'H3 Settings reopens after X close' ($settings3 -ne [IntPtr]::Zero)
    Focus-Window $settings3 | Out-Null
    Send-Keys '{ESC}' 700
    Check 'H4 Settings closes via Esc' (Wait-WindowGone $procId 'Zed::Window' 'Settings' 3000)
    Check 'H5 app alive at end' ([bool](Get-Process -Id $procId -ErrorAction SilentlyContinue))
}
finally {
    Stop-App
    Remove-Item -Recurse -Force $Tmp -ErrorAction SilentlyContinue
    if (Test-Path $Marker) { Remove-Item $Marker -Force -ErrorAction SilentlyContinue }
}

Write-Output ""
Write-Output ("===== UI smoke: " + $script:pass + " passed, " + $script:fail + " failed =====")
if ($script:fail -gt 0) { exit 1 } else { exit 0 }
