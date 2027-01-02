# Offline checks for the s33/d1slash audit driver: parse only, no GUI, network, or real app.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$files = @((Join-Path $PSScriptRoot 'audit-windows.ps1'), (Join-Path $PSScriptRoot 'audit_s33_slash.ps1'))
foreach ($f in $files) {
  $bytes = [IO.File]::ReadAllBytes($f)
  if ($bytes.Length -lt 3 -or $bytes[0] -ne 0xEF -or $bytes[1] -ne 0xBB -or $bytes[2] -ne 0xBF) {
    throw "missing UTF-8 BOM: $f"
  }
  $tokens = $null; $errors = $null
  [void][System.Management.Automation.Language.Parser]::ParseFile($f, [ref]$tokens, [ref]$errors)
  if ($errors.Count -ne 0) { throw ("parse errors in {0}: {1}" -f $f, $errors[0].Message) }
}
. (Join-Path $PSScriptRoot 'audit_s33_slash.ps1')
if ((Get-S33OnlyTokens '').Count -ne 0) { throw 'empty alias tokens' }
if (-not (Test-S33AliasRequested 'd1slash')) { throw 'd1slash not recognized' }
if (Test-S33AliasRequested 's33') { throw 'old s33 must not trigger d1slash' }
if (Test-S33AliasRequested 's3') { throw 'old s3 prefix must not trigger d1slash' }
if (Test-S33AliasRequested '') { throw 'default must not trigger d1slash' }
if (-not (Test-S33AliasRequested 's03,d1slash')) { throw 'mixed token should reach initialize and be rejected there' }
Initialize-S33SlashAlias '' '' $PSScriptRoot
if ($script:S33SlashOnly) { throw 'default should leave alias off' }
Initialize-S33SlashAlias 's33' '' $PSScriptRoot
if ($script:S33SlashOnly) { throw 'old s33 should leave alias off' }
$old = @($env:GITHUB_ACTIONS, $env:RUNNER_ENVIRONMENT, $env:RUNNER_OS)
function Restore-S33Env {
  if ($null -eq $old[0]) { Remove-Item Env:\GITHUB_ACTIONS -ErrorAction SilentlyContinue } else { $env:GITHUB_ACTIONS = $old[0] }
  if ($null -eq $old[1]) { Remove-Item Env:\RUNNER_ENVIRONMENT -ErrorAction SilentlyContinue } else { $env:RUNNER_ENVIRONMENT = $old[1] }
  if ($null -eq $old[2]) { Remove-Item Env:\RUNNER_OS -ErrorAction SilentlyContinue } else { $env:RUNNER_OS = $old[2] }
}
try {
  $env:GITHUB_ACTIONS = 'true'; $env:RUNNER_ENVIRONMENT = 'github-hosted'; $env:RUNNER_OS = 'Windows'
  Initialize-S33SlashAlias 'd1slash' '' $PSScriptRoot
} catch { $wallErr = $_.Exception.Message } finally {
  Restore-S33Env
}
if (-not $wallErr -or $wallErr -notmatch '壁纸') { throw 'missing wallpaper was not rejected' }
$wall = Join-Path (Split-Path $PSScriptRoot -Parent) 'design-reference\wallpaper.jpg'
try {
  $env:GITHUB_ACTIONS = 'true'; $env:RUNNER_ENVIRONMENT = 'github-hosted'; $env:RUNNER_OS = 'Windows'
  Initialize-S33SlashAlias 'd1slash' $wall $PSScriptRoot
  if (-not $script:S33SlashOnly) { throw 'alias did not turn on' }
  Initialize-S33SlashAlias 'd1slash,s03' $wall $PSScriptRoot
  throw 'mixed alias was accepted'
} catch { if ($_.Exception.Message -notmatch '单独调度') { throw } } finally { Restore-S33Env }
Initialize-S33SlashAlias '' '' $PSScriptRoot
try {
  $env:GITHUB_ACTIONS = 'false'; $env:RUNNER_ENVIRONMENT = ''; $env:RUNNER_OS = ''
  Initialize-S33SlashAlias 'd1slash' '' $PSScriptRoot
  throw 'non-CI alias was accepted'
} catch { if ($_.Exception.Message -notmatch 'GitHub') { throw } } finally {
  Restore-S33Env
}
# Stub readiness checks: main window must be PID/HWND visible and real-sized, bounded polling, no fixed post-start sleep.
$s33Path = Join-Path $PSScriptRoot 'audit_s33_slash.ps1'
$s33Src = [IO.File]::ReadAllText($s33Path)
if ($s33Src -notmatch 'function S33MainWindow' -or $s33Src -notmatch 'function S33Foreground') { throw 'missing bounded readiness helpers' }
if ($s33Src -match 'Start-App\s*\r?\n\s*MoveTo 120 700\s*\r?\n\s*Start-Sleep') { throw 'fixed sleep after Start-App' }
if ($s33Src -match 'Start-Sleep -Milliseconds 500') { throw 'fixed 500ms readiness sleep must stay removed' }
$stub = @'
using System;
namespace Audit {
  public static class W {
    public struct RECT { public int Left, Top, Right, Bottom; }
    public static int Calls = 0;
    public static int Mode = 1;
    public static int ReadyAfter = 3;
    public static IntPtr NamedWindow(uint pid, string title) {
      Calls++;
      if (pid != 4242 || title != "悬浮球") return IntPtr.Zero;
      if (Mode == 0) return new IntPtr(0x10);
      if (Calls < ReadyAfter) return new IntPtr(0x10);
      return new IntPtr(0x20);
    }
    public static bool IsWindowVisible(IntPtr h) { return h == new IntPtr(0x10) || h == new IntPtr(0x20); }
    public static bool GetWindowRect(IntPtr h, out RECT r) {
      r = new RECT();
      if (h == new IntPtr(0x20)) { r.Right = 120; r.Bottom = 120; }
      else { r.Right = 16; r.Bottom = 16; }
      return true;
    }
    public static IntPtr GetForegroundWindow() { return IntPtr.Zero; }
  }
}
'@
Add-Type -TypeDefinition $stub
$script:appPid = 4242
[Audit.W]::Mode = 1; [Audit.W]::ReadyAfter = 3; [Audit.W]::Calls = 0
$main = S33MainWindow 1500
if ($main -ne [IntPtr]0x20) { throw 'bounded readiness did not wait for real main window' }
if ([Audit.W]::Calls -lt 3) { throw 'readiness did not poll until main window was ready' }
[Audit.W]::Mode = 0; [Audit.W]::Calls = 0
try {
  [void](S33MainWindow 350)
  throw 'helper 16x16 window was accepted as main window'
} catch {
  if ($_.Exception.Message -notmatch '主窗') { throw }
}
Write-Host 'ok audit_s33_offline.ps1'
