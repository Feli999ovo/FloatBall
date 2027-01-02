# Offline checks for D1 history-row UIA point selection: parse and pure geometry only.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$win = Join-Path $PSScriptRoot 'audit-windows.ps1'
$bytes = [IO.File]::ReadAllBytes($win)
if ($bytes.Length -lt 3 -or $bytes[0] -ne 0xEF -or $bytes[1] -ne 0xBB -or $bytes[2] -ne 0xBF) {
  throw 'missing UTF-8 BOM: audit-windows.ps1'
}
$tokens = $null; $errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile($win, [ref]$tokens, [ref]$errors)
if ($errors.Count -ne 0) { throw ("parse errors in audit-windows.ps1: {0}" -f $errors[0].Message) }
$fn = $ast.Find({
  param($n)
  $n -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $n.Name -eq 'D1HistoryPick'
}, $true)
if (-not $fn) { throw 'missing D1HistoryPick helper' }
Invoke-Expression $fn.Extent.Text

$row = @{ left = 680; top = 323; right = 1000; bottom = 365 }
$list = @{ left = 675; top = 305; right = 1005; bottom = 336 }
$window = @{ left = 656; top = 4; right = 1020; bottom = 442 }
$titles = @(@{ left = 685; top = 331; right = 750; bottom = 349 })
$buttons = @(@{ left = 968; top = 327; right = 994; bottom = 353 })

# 行中心在列表可见区之外；落点必须夹在行/列表/主窗交集内，仍留在标题左半区。
$pick = D1HistoryPick $row $list $window $titles $buttons
if ($pick.reason) { throw "clipped row should have a visible point: $($pick.reason)" }
if ($pick.y -lt 323 -or $pick.y -ge 336) { throw "pick y not in visible row/list intersection: $($pick.y)" }
if ($pick.x -lt 685 -or $pick.x -ge 750) { throw "pick x not in visible title left area: $($pick.x)" }

# 删除按钮覆盖落点时必须拒绝。
$bad = D1HistoryPick $row $list $window $titles @(@{ left = 675; top = 320; right = 800; bottom = 340 })
if ($bad.reason -notmatch '按钮') { throw 'button overlap was not rejected' }

# 列表视口只剩不足 4px 时不能猜坐标。
$tiny = D1HistoryPick $row @{ left = 675; top = 305; right = 1005; bottom = 325 } $window $titles $buttons
if ($tiny.reason -notmatch '可见区域不足') { throw 'too-small visible intersection was not rejected' }

# 主窗裁剪也参与可见交集。
$clipped = D1HistoryPick $row $list @{ left = 656; top = 4; right = 1020; bottom = 330 } $titles $buttons
if ($clipped.reason -or $clipped.y -ge 330) { throw "window clip was ignored: $($clipped.y) $($clipped.reason)" }

# 没有单独 Text 标题时，仍取行左半区可见点，不取行中心。
$noTitle = D1HistoryPick $row $list $window @() $buttons
if ($noTitle.reason) { throw "merged-name row should still pick: $($noTitle.reason)" }
if ($noTitle.y -lt 323 -or $noTitle.y -ge 336 -or $noTitle.x -ge 840) { throw "merged-name fallback point invalid: $($noTitle.x),$($noTitle.y)" }

$winSrc = [IO.File]::ReadAllText($win)
foreach ($token in @(
  'function D1HistoryPoint {',
  '[System.Windows.Automation.ControlType]::List',
  '[System.Windows.Automation.AutomationElement]::FromPoint($pt)',
  'if ($node.Equals($item)) { $inside = $true; break }',
  'if (-not $inside) { return }',
  'if ($role -eq ''ControlType.Button'') { $diag.reason = ''落点命中按钮，拒绝点击''; return }',
  'if ($role -eq ''ControlType.Text'' -and $hitName -cne ''d1 history'')',
  "M 'listed'",
  "M 'reopen'",
  "M 'restored'",
  'Initialize-S32UndoAlias $Only $Wallpaper $PSScriptRoot',
  'Initialize-S34bFavAlias $Only $Wallpaper $PSScriptRoot',
  'Initialize-S33SlashAlias $Only $Wallpaper $PSScriptRoot',
  '$d1Keys = @(''s31'', ''s34'')',
  'if ($script:S32UndoOnly) { Invoke-S32UndoAudit }',
  'if ($script:S34bOnly) { Invoke-S34bFavAudit }',
  'if ($script:S33SlashOnly) { Invoke-S33SlashAudit }'
)) {
  if (-not $winSrc.Contains($token)) { throw "missing source invariant: $token" }
}
Write-Host 'ok audit_d1_offline.ps1'
