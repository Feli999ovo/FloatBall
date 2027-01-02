# Offline checks for the s34b/d1fav audit driver: parse only, no GUI, network, or real app.
$ErrorActionPreference = 'Stop'
$files = @((Join-Path $PSScriptRoot 'audit-windows.ps1'), (Join-Path $PSScriptRoot 'audit_s34b_fav.ps1'))
foreach ($f in $files) {
  $bytes = [IO.File]::ReadAllBytes($f)
  if ($bytes.Length -lt 3 -or $bytes[0] -ne 0xEF -or $bytes[1] -ne 0xBB -or $bytes[2] -ne 0xBF) {
    throw "missing UTF-8 BOM: $f"
  }
  $tokens = $null; $errors = $null
  [void][System.Management.Automation.Language.Parser]::ParseFile($f, [ref]$tokens, [ref]$errors)
  if ($errors.Count -ne 0) { throw ("parse errors in {0}: {1}" -f $f, $errors[0].Message) }
}
. (Join-Path $PSScriptRoot 'audit_s34b_fav.ps1')
if ((Get-S34bOnlyTokens '').Count -ne 0) { throw 'empty alias tokens' }
if (-not (Test-S34bAliasRequested 'd1fav')) { throw 'd1fav not recognized' }
if (Test-S34bAliasRequested 's34b') { throw 'old s34b must not trigger d1fav' }
if (Test-S34bAliasRequested 's34') { throw 'old s34 prefix must not trigger d1fav' }
if (Test-S34bAliasRequested 's3') { throw 'old s3 prefix must not trigger d1fav' }
if (Test-S34bAliasRequested '') { throw 'default must not trigger d1fav' }
if (-not (Test-S34bAliasRequested 's03,d1fav')) { throw 'mixed token should reach initialize and be rejected there' }
Initialize-S34bFavAlias '' '' $PSScriptRoot
if ($script:S34bOnly) { throw 'default should leave alias off' }
Initialize-S34bFavAlias 's34b' '' $PSScriptRoot
if ($script:S34bOnly) { throw 'old s34b should leave alias off' }
Initialize-S34bFavAlias 's34' '' $PSScriptRoot
if ($script:S34bOnly) { throw 'old s34 should leave alias off' }
Initialize-S34bFavAlias 's3' '' $PSScriptRoot
if ($script:S34bOnly) { throw 'old s3 should leave alias off' }
$old = @($env:GITHUB_ACTIONS, $env:RUNNER_ENVIRONMENT, $env:RUNNER_OS)
function Restore-S34bEnv {
  if ($null -eq $old[0]) { Remove-Item Env:\GITHUB_ACTIONS -ErrorAction SilentlyContinue } else { $env:GITHUB_ACTIONS = $old[0] }
  if ($null -eq $old[1]) { Remove-Item Env:\RUNNER_ENVIRONMENT -ErrorAction SilentlyContinue } else { $env:RUNNER_ENVIRONMENT = $old[1] }
  if ($null -eq $old[2]) { Remove-Item Env:\RUNNER_OS -ErrorAction SilentlyContinue } else { $env:RUNNER_OS = $old[2] }
}
try {
  $env:GITHUB_ACTIONS = 'true'; $env:RUNNER_ENVIRONMENT = 'github-hosted'; $env:RUNNER_OS = 'Windows'
  Initialize-S34bFavAlias 'd1fav' '' $PSScriptRoot
} catch { $wallErr = $_.Exception.Message } finally {
  Restore-S34bEnv
}
if (-not $wallErr -or $wallErr -notmatch '壁纸') { throw 'missing wallpaper was not rejected' }
$wall = Join-Path (Split-Path $PSScriptRoot -Parent) 'design-reference\wallpaper.jpg'
try {
  $env:GITHUB_ACTIONS = 'true'; $env:RUNNER_ENVIRONMENT = 'github-hosted'; $env:RUNNER_OS = 'Windows'
  Initialize-S34bFavAlias 'd1fav' $wall $PSScriptRoot
  if (-not $script:S34bOnly) { throw 'alias did not turn on' }
  Initialize-S34bFavAlias 'd1fav,s03' $wall $PSScriptRoot
  throw 'mixed alias was accepted'
} catch { if ($_.Exception.Message -notmatch '单独调度') { throw } } finally { Restore-S34bEnv }
Initialize-S34bFavAlias '' '' $PSScriptRoot
try {
  $env:GITHUB_ACTIONS = 'false'; $env:RUNNER_ENVIRONMENT = ''; $env:RUNNER_OS = ''
  Initialize-S34bFavAlias 'd1fav' '' $PSScriptRoot
  throw 'non-CI alias was accepted'
} catch { if ($_.Exception.Message -notmatch 'GitHub') { throw } } finally {
  Restore-S34bEnv
}
Write-Host 'ok audit_s34b_offline.ps1'
