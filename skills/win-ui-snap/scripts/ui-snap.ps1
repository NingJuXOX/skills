#Requires -Version 5.1
<#
.SYNOPSIS
    以 DPI 感知方式无打扰截取 Windows 桌面程序顶层窗口 PNG。

.DESCRIPTION
    默认启用离屏模式（OffScreen）：通过 CreateProcess STARTUPINFO 将新启动的窗口
    直接定位到虚拟屏幕可视区域之外并禁用激活（SW_SHOWNOACTIVATE），捕获窗口后立即
    再次钉在屏外并保护/恢复原前台焦点，再用 PrintWindow(PW_RENDERFULLCONTENT) 截取
    完整 Direct2D/DWM 合成画面，避免遮挡桌面或打断用户当前工作。
    截屏完成后仅关闭本次启动的进程，绝不误杀其他同名实例。

.EXAMPLE
    powershell -NoProfile -File .\scripts\ui-snap.ps1 -Exe .\app.exe -Out .\snap.png
    pwsh -NoProfile -File .\scripts\ui-snap.ps1 -Exe .\app.exe -Arguments @('--demo') -WaitMs 1200
    pwsh -NoProfile -File .\scripts\ui-snap.ps1 -Exe .\app.exe -OnScreen
    pwsh -NoProfile -File .\scripts\ui-snap.ps1 -ProcessId 12345 -Out .\existing.png
#>
param(
    [string]$Exe,
    [int]$ProcessId = 0,
    [string]$Out = (Join-Path ([System.IO.Path]::GetTempPath()) 'ui-snap.png'),
    [string[]]$Arguments = @(),
    [int]$WaitMs = 900,
    [int]$TimeoutMs = 10000,
    [switch]$OnScreen,
    [switch]$KeepOpen
)

$ErrorActionPreference = 'Stop'

if ($ProcessId -le 0 -and [string]::IsNullOrWhiteSpace($Exe)) {
    Write-Error 'Must specify either -Exe <path> or -ProcessId <pid>.'
    exit 2
}
if (-not [string]::IsNullOrWhiteSpace($Exe) -and -not (Test-Path -LiteralPath $Exe -PathType Leaf)) {
    Write-Error "Executable not found: $Exe"
    exit 2
}

Add-Type -AssemblyName System.Drawing

if (-not ('WinUiSnapNative' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class WinUiSnapNative {
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct STARTUPINFO {
        public uint cb;
        public string lpReserved;
        public string lpDesktop;
        public string lpTitle;
        public int dwX;
        public int dwY;
        public int dwXSize;
        public int dwYSize;
        public uint dwXCountChars;
        public uint dwYCountChars;
        public uint dwFillAttribute;
        public uint dwFlags;
        public short wShowWindow;
        public short cbReserved2;
        public IntPtr lpReserved2;
        public IntPtr hStdInput;
        public IntPtr hStdOutput;
        public IntPtr hStdError;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct PROCESS_INFORMATION {
        public IntPtr hProcess;
        public IntPtr hThread;
        public uint dwProcessId;
        public uint dwThreadId;
    }

    public const uint STARTF_USESHOWWINDOW = 0x00000001;
    public const uint STARTF_USEPOSITION   = 0x00000004;
    public const short SW_SHOWNOACTIVATE   = 4;

    public static readonly IntPtr HWND_BOTTOM = new IntPtr(1);
    public const uint SWP_NOSIZE         = 0x0001;
    public const uint SWP_NOACTIVATE     = 0x0010;
    public const uint SWP_FRAMECHANGED   = 0x0020;
    public const uint SWP_NOOWNERZORDER  = 0x0200;

    public const int GWL_EXSTYLE         = -20;
    public const int WS_EX_TOOLWINDOW    = 0x00000080;
    public const int WS_EX_NOACTIVATE    = 0x08000000;

    public const uint LSFW_LOCK          = 1;
    public const uint LSFW_UNLOCK        = 2;

    public const int SM_XVIRTUALSCREEN  = 76;
    public const int SM_YVIRTUALSCREEN  = 77;
    public const int SM_CXVIRTUALSCREEN = 78;
    public const int SM_CYVIRTUALSCREEN = 79;

    [DllImport("user32.dll")]
    public static extern bool SetProcessDpiAwarenessContext(IntPtr value);

    [DllImport("user32.dll")]
    public static extern int GetSystemMetrics(int nIndex);

    [DllImport("user32.dll")]
    public static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool LockSetForegroundWindow(uint uLockCode);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetWindowLongW(IntPtr hWnd, int nIndex);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int SetWindowLongW(IntPtr hWnd, int nIndex, int dwNewLong);

    [DllImport("user32.dll")]
    public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

    [DllImport("user32.dll")]
    public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);

    [DllImport("user32.dll")]
    public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdcBlt, uint nFlags);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern bool CreateProcessW(
        string lpApplicationName,
        string lpCommandLine,
        IntPtr lpProcessAttributes,
        IntPtr lpThreadAttributes,
        bool bInheritHandles,
        uint dwCreationFlags,
        IntPtr lpEnvironment,
        string lpCurrentDirectory,
        ref STARTUPINFO lpStartupInfo,
        out PROCESS_INFORMATION lpProcessInformation
    );

    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool CloseHandle(IntPtr hObject);

    public static uint StartProcess(string exePath, string commandLine, string workDir, bool offScreen, int offX, int offY) {
        STARTUPINFO si = new STARTUPINFO();
        si.cb = (uint)Marshal.SizeOf(typeof(STARTUPINFO));
        if (offScreen) {
            si.dwFlags = STARTF_USEPOSITION | STARTF_USESHOWWINDOW;
            si.dwX = offX;
            si.dwY = offY;
            si.wShowWindow = SW_SHOWNOACTIVATE;
        }
        PROCESS_INFORMATION pi;
        bool ok = CreateProcessW(
            exePath,
            commandLine,
            IntPtr.Zero,
            IntPtr.Zero,
            false,
            0,
            IntPtr.Zero,
            workDir,
            ref si,
            out pi
        );
        if (!ok) {
            int err = Marshal.GetLastWin32Error();
            throw new System.ComponentModel.Win32Exception(err, "CreateProcessW failed (Win32 error " + err + ")");
        }
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
        return pi.dwProcessId;
    }

    public static IntPtr FindLargestVisibleWindow(uint targetPid, out int width, out int height) {
        IntPtr best = IntPtr.Zero;
        long bestArea = 0;
        int bestW = 0;
        int bestH = 0;

        EnumWindows((hwnd, _) => {
            uint pid;
            GetWindowThreadProcessId(hwnd, out pid);
            if (pid != targetPid || !IsWindowVisible(hwnd)) {
                return true;
            }
            RECT r;
            if (!GetWindowRect(hwnd, out r)) {
                return true;
            }
            int w = r.Right - r.Left;
            int h = r.Bottom - r.Top;
            if (w <= 32 || h <= 32) {
                return true;
            }
            long area = (long)w * h;
            if (area > bestArea) {
                bestArea = area;
                best = hwnd;
                bestW = w;
                bestH = h;
            }
            return true;
        }, IntPtr.Zero);

        width = bestW;
        height = bestH;
        return best;
    }
}
'@
}

# PER_MONITOR_AWARE_V2 (-4) so GetWindowRect and PrintWindow use native physical pixels.
[void][WinUiSnapNative]::SetProcessDpiAwarenessContext([IntPtr](-4))

function Quote-WinArg([string]$a) {
    if ($null -eq $a -or $a.Length -eq 0) { return '""' }
    if ($a -notmatch '[\s"]') { return $a }
    $escaped = $a -replace '(\\*)"', '$1$1\"'
    $escaped = $escaped -replace '(\\+)$', '$1$1'
    return '"' + $escaped + '"'
}

function Test-ImageLooksBlank([System.Drawing.Bitmap]$bmp) {
    $stepX = [Math]::Max(1, [int]($bmp.Width / 24))
    $stepY = [Math]::Max(1, [int]($bmp.Height / 24))
    $first = $bmp.GetPixel(0, 0).ToArgb()
    for ($y = 0; $y -lt $bmp.Height; $y += $stepY) {
        for ($x = 0; $x -lt $bmp.Width; $x += $stepX) {
            if ($bmp.GetPixel($x, $y).ToArgb() -ne $first) {
                return $false
            }
        }
    }
    return $true
}

$outFull = [System.IO.Path]::GetFullPath($Out)
$outDir = Split-Path -Parent $outFull
if ($outDir -and -not (Test-Path -LiteralPath $outDir)) {
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null
}

$offScreenMode = (-not $OnScreen.IsPresent) -and ($ProcessId -le 0)
$vLeft  = [WinUiSnapNative]::GetSystemMetrics([WinUiSnapNative]::SM_XVIRTUALSCREEN)
$vWidth = [WinUiSnapNative]::GetSystemMetrics([WinUiSnapNative]::SM_CXVIRTUALSCREEN)
$vTop   = [WinUiSnapNative]::GetSystemMetrics([WinUiSnapNative]::SM_YVIRTUALSCREEN)
$offX   = $vLeft + $vWidth + 1600
$offY   = $vTop

$prevFg = [WinUiSnapNative]::GetForegroundWindow()
$fgLocked = $false
$spawned = $false
$proc = $null
$targetPid = [uint32]$ProcessId

if ($offScreenMode) {
    # 锁定前台焦点切换（不影响用户主动点击/Alt+Tab，finally 块保证解锁）
    $fgLocked = [WinUiSnapNative]::LockSetForegroundWindow([WinUiSnapNative]::LSFW_LOCK)
}

if ($ProcessId -le 0) {
    $exeFull = (Resolve-Path -LiteralPath $Exe).Path
    $workDir = Split-Path -Parent $exeFull
    $cmdParts = @((Quote-WinArg $exeFull))
    foreach ($a in $Arguments) {
        $cmdParts += (Quote-WinArg $a)
    }
    $cmdLine = $cmdParts -join ' '
    $targetPid = [WinUiSnapNative]::StartProcess($exeFull, $cmdLine, $workDir, $offScreenMode, $offX, $offY)
    $proc = [System.Diagnostics.Process]::GetProcessById([int]$targetPid)
    $spawned = $true
} else {
    $proc = [System.Diagnostics.Process]::GetProcessById($ProcessId)
}

try {
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
    $hwnd = [IntPtr]::Zero
    $w = 0
    $h = 0

    while ([DateTime]::UtcNow -lt $deadline) {
        if ($proc.HasExited) {
            throw "Process exited before showing a visible window (exit code $($proc.ExitCode))."
        }
        $hwnd = [WinUiSnapNative]::FindLargestVisibleWindow($targetPid, [ref]$w, [ref]$h)
        if ($hwnd -ne [IntPtr]::Zero) {
            break
        }
        Start-Sleep -Milliseconds 20
    }

    if ($hwnd -eq [IntPtr]::Zero) {
        throw "Timed out after ${TimeoutMs}ms waiting for a visible window from PID $targetPid."
    }

    if ($offScreenMode) {
        # 仅在截完即关的离屏模式下附加 WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW，防任务栏闪烁与二次抢焦点
        if (-not $KeepOpen) {
            $exStyle = [WinUiSnapNative]::GetWindowLongW($hwnd, [WinUiSnapNative]::GWL_EXSTYLE)
            $newStyle = $exStyle -bor [WinUiSnapNative]::WS_EX_NOACTIVATE -bor [WinUiSnapNative]::WS_EX_TOOLWINDOW
            [void][WinUiSnapNative]::SetWindowLongW($hwnd, [WinUiSnapNative]::GWL_EXSTYLE, $newStyle)
        }
        # Pin off-screen immediately in case the app centered itself on startup, and restore user focus.
        $flags = [WinUiSnapNative]::SWP_NOSIZE -bor [WinUiSnapNative]::SWP_NOACTIVATE -bor [WinUiSnapNative]::SWP_NOOWNERZORDER -bor [WinUiSnapNative]::SWP_FRAMECHANGED
        [void][WinUiSnapNative]::SetWindowPos($hwnd, [WinUiSnapNative]::HWND_BOTTOM, $offX, $offY, 0, 0, $flags)
        if ($prevFg -ne [IntPtr]::Zero -and [WinUiSnapNative]::GetForegroundWindow() -eq $hwnd) {
            [void][WinUiSnapNative]::SetForegroundWindow($prevFg)
        }
    }

    if ($WaitMs -gt 0) {
        $waitEnd = [DateTime]::UtcNow.AddMilliseconds($WaitMs)
        while ([DateTime]::UtcNow -lt $waitEnd) {
            if ($offScreenMode -and $prevFg -ne [IntPtr]::Zero -and [WinUiSnapNative]::GetForegroundWindow() -eq $hwnd) {
                [void][WinUiSnapNative]::SetForegroundWindow($prevFg)
            }
            Start-Sleep -Milliseconds 50
        }
    }

    # Re-query bounds after settling in case initial DPI adjustment resized the window.
    $hwnd = [WinUiSnapNative]::FindLargestVisibleWindow($targetPid, [ref]$w, [ref]$h)
    if ($hwnd -eq [IntPtr]::Zero -or $w -le 0 -or $h -le 0) {
        throw 'Window disappeared before capture.'
    }

    if ($offScreenMode) {
        $flags = [WinUiSnapNative]::SWP_NOSIZE -bor [WinUiSnapNative]::SWP_NOACTIVATE -bor [WinUiSnapNative]::SWP_NOOWNERZORDER
        [void][WinUiSnapNative]::SetWindowPos($hwnd, [WinUiSnapNative]::HWND_BOTTOM, $offX, $offY, 0, 0, $flags)
    }

    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $looksBlank = $false
    try {
        $gfx = [System.Drawing.Graphics]::FromImage($bmp)
        try {
            $hdc = $gfx.GetHdc()
            try {
                # PW_RENDERFULLCONTENT (2) captures Direct2D / DWM-composited frames even off-screen.
                $ok = [WinUiSnapNative]::PrintWindow($hwnd, $hdc, 2)
                if (-not $ok) {
                    $ok = [WinUiSnapNative]::PrintWindow($hwnd, $hdc, 0)
                }
                if (-not $ok) {
                    throw "PrintWindow failed for HWND 0x$($hwnd.ToString('X'))."
                }
            } finally {
                $gfx.ReleaseHdc($hdc)
            }
        } finally {
            $gfx.Dispose()
        }
        $looksBlank = Test-ImageLooksBlank $bmp
        $bmp.Save($outFull, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $bmp.Dispose()
    }

    $modeTag = if ($ProcessId -gt 0) { 'existing' } elseif ($offScreenMode) { 'offscreen' } else { 'onscreen' }
    if ($looksBlank -and $offScreenMode) {
        Write-Warning "Captured image appears uniform/blank in offscreen mode; some frameworks pause rendering off-screen. Retry with -OnScreen if needed."
    }
    Write-Output "OK $outFull ${w}x${h} mode=$modeTag blank=$looksBlank"
} finally {
    if ($fgLocked) {
        [void][WinUiSnapNative]::LockSetForegroundWindow([WinUiSnapNative]::LSFW_UNLOCK)
    }
    if ($spawned -and -not $KeepOpen -and $null -ne $proc -and -not $proc.HasExited) {
        try {
            [void]$proc.CloseMainWindow()
            [void]$proc.WaitForExit(1000)
        } catch {
        }
        if (-not $proc.HasExited) {
            Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
        }
    }
}
