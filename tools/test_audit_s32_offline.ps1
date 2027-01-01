# Offline checks for the s32/d1undo audit driver: parse only, no GUI, network, or real app.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$files = @((Join-Path $PSScriptRoot 'audit-windows.ps1'), (Join-Path $PSScriptRoot 'audit_s32_undo.ps1'))
foreach ($f in $files) {
  $bytes = [IO.File]::ReadAllBytes($f)
  if ($bytes.Length -lt 3 -or $bytes[0] -ne 0xEF -or $bytes[1] -ne 0xBB -or $bytes[2] -ne 0xBF) {
    throw "missing UTF-8 BOM: $f"
  }
  $tokens = $null; $errors = $null
  [void][System.Management.Automation.Language.Parser]::ParseFile($f, [ref]$tokens, [ref]$errors)
  if ($errors.Count -ne 0) { throw ("parse errors in {0}: {1}" -f $f, $errors[0].Message) }
}
. (Join-Path $PSScriptRoot 'audit_s32_undo.ps1')
if ((Get-S32OnlyTokens '').Count -ne 0) { throw 'empty alias tokens' }
if (-not (Test-S32AliasRequested 'd1undo')) { throw 'd1undo not recognized' }
if (Test-S32AliasRequested 's32') { throw 'old s32 must not trigger d1undo' }
if (Test-S32AliasRequested 's3') { throw 'old s3 prefix must not trigger d1undo' }
if (Test-S32AliasRequested '') { throw 'default must not trigger d1undo' }
if (-not (Test-S32AliasRequested 's03,d1undo')) { throw 'mixed token should reach initialize and be rejected there' }
Initialize-S32UndoAlias '' '' $PSScriptRoot
if ($script:S32UndoOnly) { throw 'default should leave alias off' }
Initialize-S32UndoAlias 's32' '' $PSScriptRoot
if ($script:S32UndoOnly) { throw 'old s32 should leave alias off' }
$old = @($env:GITHUB_ACTIONS, $env:RUNNER_ENVIRONMENT, $env:RUNNER_OS)
function Restore-S32Env {
  if ($null -eq $old[0]) { Remove-Item Env:\GITHUB_ACTIONS -ErrorAction SilentlyContinue } else { $env:GITHUB_ACTIONS = $old[0] }
  if ($null -eq $old[1]) { Remove-Item Env:\RUNNER_ENVIRONMENT -ErrorAction SilentlyContinue } else { $env:RUNNER_ENVIRONMENT = $old[1] }
  if ($null -eq $old[2]) { Remove-Item Env:\RUNNER_OS -ErrorAction SilentlyContinue } else { $env:RUNNER_OS = $old[2] }
}
try {
  $env:GITHUB_ACTIONS = 'true'; $env:RUNNER_ENVIRONMENT = 'github-hosted'; $env:RUNNER_OS = 'Windows'
  Initialize-S32UndoAlias 'd1undo' '' $PSScriptRoot
} catch { $wallErr = $_.Exception.Message } finally {
  Restore-S32Env
}
if (-not $wallErr -or $wallErr -notmatch '壁纸') { throw 'missing wallpaper was not rejected' }
$wall = Join-Path (Split-Path $PSScriptRoot -Parent) 'design-reference\wallpaper.jpg'
try {
  $env:GITHUB_ACTIONS = 'true'; $env:RUNNER_ENVIRONMENT = 'github-hosted'; $env:RUNNER_OS = 'Windows'
  Initialize-S32UndoAlias 'd1undo' $wall $PSScriptRoot
  if (-not $script:S32UndoOnly) { throw 'alias did not turn on' }
  Initialize-S32UndoAlias 'd1undo,s03' $wall $PSScriptRoot
  throw 'mixed alias was accepted'
} catch { if ($_.Exception.Message -notmatch '单独调度') { throw } } finally { Restore-S32Env }
Initialize-S32UndoAlias '' '' $PSScriptRoot
try {
  $env:GITHUB_ACTIONS = 'false'; $env:RUNNER_ENVIRONMENT = ''; $env:RUNNER_OS = ''
  Initialize-S32UndoAlias 'd1undo' '' $PSScriptRoot
  throw 'non-CI alias was accepted'
} catch { if ($_.Exception.Message -notmatch 'GitHub') { throw } } finally {
  Restore-S32Env
}
Write-Host 'ok audit_s32_offline.ps1'
