# s34b「回答收藏与只读卡」专用审计驱动。
# 仅由显式 Only 别名 d1fav 触发，内部场景编号 s34b；只允许 GitHub 托管 Windows runner。
# 复制 exe 到独立便携目录，只连本次 127.0.0.1 假模型桩，真实打开合成回答、点击收藏、进入历史收藏列表并打开只读卡；
# 只操作本次主 HWND，不碰系统剪贴板、真实模型、删除或其他真实数据。
$script:S34bOnly = $false
$script:S34bMain = [IntPtr]::Zero

function Get-S34bOnlyTokens([string]$only) {
  if (-not $only) { return @() }
  return @($only.Split(',') | ForEach-Object { $_.Trim() } | Where-Object { $_ })
}

function Test-S34bAliasRequested([string]$only) {
  return @((Get-S34bOnlyTokens $only) | Where-Object { $_ -ieq 'd1fav' }).Count -gt 0
}

function Initialize-S34bFavAlias([string]$only, [string]$wallpaper, [string]$toolsRoot) {
  $script:S34bOnly = $false
  $tokens = @(Get-S34bOnlyTokens $only)
  if (-not ($tokens | Where-Object { $_ -ieq 'd1fav' })) { return }
  if ($tokens.Count -ne 1) { throw 'd1fav 必须单独调度，不能与 s34b/s34/s3 或其他场景混录' }
  if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'd1fav 仅限 GitHub 托管 Windows runner'
  }
  if (-not $wallpaper) { throw 'd1fav 必须指定同原型壁纸' }
  $actual = (Resolve-Path -LiteralPath $wallpaper -ErrorAction Stop).Path
  $expected = (Resolve-Path -LiteralPath (Join-Path (Split-Path $toolsRoot) 'design-reference\wallpaper.jpg') -ErrorAction Stop).Path
  if ($actual -ne $expected) { throw 'd1fav 必须指定同原型壁纸' }
  $script:S34bOnly = $true
}

function S34bWait([scriptblock]$probe, [string]$missing, [int]$ms = 5000) {
  $clock = [Diagnostics.Stopwatch]::StartNew()
  do {
    $value = & $probe
    if ($value) { return $value }
    Start-Sleep -Milliseconds 100
  } while ($clock.ElapsedMilliseconds -lt $ms)
  throw $missing
}

function S34bFind([string]$name = '', [switch]$Prefix, [switch]$Contains, [string[]]$ContainsAll = @(),
                  [string[]]$Controls = @(), [switch]$NeedFocus, [int]$ms = 6000) {
  return S34bWait {
    $hw = D2Window '悬浮球'
    if ($script:S34bMain -ne [IntPtr]::Zero -and $hw -ne $script:S34bMain) { return }
    if ($hw -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($hw)) { return }
    try {
      $window = [System.Windows.Automation.AutomationElement]::FromHandle($hw)
      foreach ($el in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) {
        $cur = $el.Current
        if (-not $cur.IsEnabled -or $cur.IsOffscreen) { continue }
        $ct = $cur.ControlType.ProgrammaticName
        if ($ct -in 'ControlType.ToolTip', 'ControlType.Window') { continue }
        if ($Controls.Count -and @($Controls | Where-Object { "ControlType.$_" -ceq $ct }).Count -eq 0) { continue }
        $label = [string]$cur.Name
        if (-not $label) { continue }
        if ($ContainsAll.Count) {
          $ok = $true
          foreach ($t in $ContainsAll) { if (-not $label.Contains($t)) { $ok = $false; break } }
          if (-not $ok) { continue }
        } elseif ($Prefix) {
          if (-not $label.StartsWith($name)) { continue }
        } elseif ($Contains) {
          if (-not $label.Contains($name)) { continue }
        } elseif ($label -cne $name) { continue }
        if ($NeedFocus -and -not $cur.HasKeyboardFocus) { continue }
        $pt = New-Object System.Windows.Point
        if (-not $el.TryGetClickablePoint([ref]$pt)) {
          $r = $cur.BoundingRectangle
          if ($r.IsEmpty -or $r.Width -lt 1 -or $r.Height -lt 1) { continue }
          $pt = New-Object System.Windows.Point(($r.X + $r.Width / 2), ($r.Y + $r.Height / 2))
        }
        $x = [int]$pt.X; $y = [int]$pt.Y
        if ([Audit.W]::RootAt($x, $y) -ne $hw -or [Audit.W]::PidAt($x, $y) -ne $script:appPid) { continue }
        return @{ x = $x; y = $y; hwnd = $hw; el = $el; name = $label; control = $ct }
      }
    } catch [System.Windows.Automation.ElementNotAvailableException] { }
      catch [System.Runtime.InteropServices.COMException] { }
  } "未验：主窗内未找到可用的控件「$name」" $ms
}

function S34bFindText([string]$text, [int]$ms = 6000) {
  try { return S34bFind $text -Contains -Controls @('Text') -ms $ms } catch { }
  return S34bFind $text -Contains -ms $ms
}

function S34bClick($point, [string]$mark = '', [string[]]$forbid = @('取消收藏', '删除')) {
  if ($point.hwnd -ne $script:S34bMain) { throw '未验：目标控件不属于本次主窗' }
  MoveTo $point.x $point.y
  Start-Sleep -Milliseconds 120
  if ([Audit.W]::RootAt($point.x, $point.y) -ne $point.hwnd -or [Audit.W]::PidAt($point.x, $point.y) -ne $script:appPid) {
    throw "未验：$mark 落点被遮住、位置已变化或不属于本次程序窗口"
  }
  $hit = [System.Windows.Automation.AutomationElement]::FromPoint((New-Object System.Windows.Point($point.x, $point.y)))
  if ($hit) {
    $hn = ([string]$hit.Current.Name).Trim()
    foreach ($f in $forbid) { if ($hn -ceq $f) { throw "未验：$mark 落点命中禁止控件「$f」，拒绝点击" } }
  }
  LDown
  Start-Sleep -Milliseconds 90
  if ($mark) { M $mark }
  LUp
}

function S34bReady([string]$logPath, [int]$ms = 15000) {
  $gate = @{ reason = '等待程序初始化' }
  try {
    $main = S34bWait {
      if ($script:proc.HasExited) { throw "便携程序提前退出，exit=$($script:proc.ExitCode)" }
      $gate.reason = '未创建本次便携日志'
      if (-not [IO.File]::Exists($logPath)) { return }
      $text = Get-Content -LiteralPath $logPath -Raw -Encoding UTF8
      if ($text -notmatch '透镜底图探测：' -or $text -notmatch '透镜底图 \d+×\d+：共 \d+ms，窗口不进截图') {
        $gate.reason = '等待透镜底图探测'; return
      }
      $gate.reason = '等待技能库预建'
      $skills = D2Window '技能库'
      if ($text -notmatch '技能库窗口预先建好' -or $skills -eq [IntPtr]::Zero -or [Audit.W]::IsWindowVisible($skills)) { return }
      $h = D2Window '悬浮球'
      $gate.reason = "主窗未就绪 HWND=$h"
      if ($h -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($h)) { return }
      return $h
    } '启动准备超时' $ms
  } catch { throw "未验：$($_.Exception.Message)；$($gate.reason)" }
  Start-Sleep -Milliseconds 700
  return $main
}

function Invoke-S34bFavAudit {
  if (-not $script:S34bOnly) { return }
  Add-Type -AssemblyName WindowsBase, UIAutomationClient, UIAutomationTypes -ErrorAction Stop
  if ($SW -ne 1024 -or $SH -ne 768) { throw 'd1fav 需要与原型一致的 1024×768 桌面' }
  $sceneId = 's34b_回答收藏与只读卡'
  $title = '本地合成回答 → 收藏 → 历史收藏列表 → 只读卡'
  $answer = 'S34b synthetic favorite answer'
  $port = 8766
  $ExeDir = Join-Path $work ('s34b-' + [Guid]::NewGuid().ToString('N'))
  $ExeFull = Join-Path $ExeDir 'floatball.exe'
  $data = Join-Path $ExeDir 'data'; $cfg = Join-Path $data 'config.json'
  $appLog = Join-Path $data 'logs\floatball.log'
  $mockLog = Join-Path $Out 's34b_mock.log'
  $mockScript = Join-Path $PSScriptRoot 'audit_s34b_mock.py'
  $s34bMock = $null
  $prepErr = $null
  $script:S34bMain = [IntPtr]::Zero
  try {
    if (-not (Test-Path -LiteralPath $mockScript -PathType Leaf)) { throw '未验：缺少 s34b 本地假模型脚本' }
    New-Item -ItemType Directory -Force $data | Out-Null
    Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $ExeFull
    & $py (Join-Path $PSScriptRoot 'audit_s34b_config.py') $cfg ($BX - 60) ($BY - 60) $port | Out-Null
    if ($LASTEXITCODE -ne 0) { throw '未验：初始化 s34b 独立便携配置失败' }
    [IO.File]::WriteAllText((Join-Path $data 'shortcut-defaults-notified'), '', (New-Object Text.UTF8Encoding($false)))
    $s34bMock = Start-Process -FilePath $py -ArgumentList @("`"$mockScript`"", $port, "`"$mockLog`"") -PassThru -WindowStyle Hidden
    $mockErr = '未确认本次 127.0.0.1 桩监听'
    for ($k = 0; $k -lt 20; $k++) {
      Start-Sleep -Milliseconds 500
      if ($s34bMock.HasExited) { break }
      if (Get-NetTCPConnection -State Listen -LocalAddress '127.0.0.1' -LocalPort $port -OwningProcess $s34bMock.Id -ErrorAction SilentlyContinue) { $mockErr = ''; break }
    }
    if ($mockErr) { throw "未验：$mockErr（PID=$($s34bMock.Id)）" }
    Start-App; MoveTo 120 700
    $main = S34bReady $appLog
    $script:S34bMain = $main
    Note $sceneId ("准备：仅本次便携目录 PID={0} 主窗 HWND={1}，已确认 127.0.0.1:{2} 桩归属本次 PID={3}；未读取真实数据。" -f $script:appPid, $main, $port, $s34bMock.Id)
    $ball = S34bFind '悬浮球：点一下打开，拖动换位置，右键更多' -Controls @('Button') -ms 8000
    $rect = New-Object Audit.W+RECT
    if ($ball.hwnd -ne $main -or -not [Audit.W]::GetWindowRect($main, [ref]$rect) -or
        ($rect.Right - $rect.Left) -ne 120 -or ($rect.Bottom - $rect.Top) -ne 120 -or
        [Math]::Abs($ball.x - $rect.Left - 60) -gt 8 -or [Math]::Abs($ball.y - $rect.Top - 60) -gt 8) {
      throw '未验：主窗收起态尺寸或球心不符'
    }
    S34bClick $ball
    $box = S34bFind '输入问题' -NeedFocus -ms 7000
    if ($box.hwnd -ne $main -or [Audit.W]::GetForegroundWindow() -ne $main) { throw '未验：输入框未在原主窗聚焦' }
    TypeText 'd1 history'
    Start-Sleep -Milliseconds 150
    if ([Audit.W]::GetForegroundWindow() -ne $main) { throw '未验：输入后焦点离开原主窗' }
    Key 0x0D
    $ans = S34bFindText $answer 12000
    if (-not $ans.name.Contains($answer)) { throw "未验：合成回答文本不符：$($ans.name)" }
    Start-Sleep -Milliseconds 800
    MoveTo $ans.x $ans.y; Start-Sleep -Milliseconds 300
    [void](S34bFind '收藏' -Controls @('Button') -ms 4000)
  } catch { $prepErr = $_.Exception.Message }
  try {
    Scene $sceneId $title 'full' 25 300 {
      if ($prepErr) { throw $prepErr }
      if (-not $s34bMock -or $s34bMock.HasExited) { throw '未验：本次 127.0.0.1 桩已退出' }
      $main = D2Window '悬浮球'
      if ($main -ne $script:S34bMain -or $main -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($main)) {
        throw '未验：录制开始时原主窗不可见或已变化'
      }
      $ans = S34bFindText $answer 4000
      if (-not $ans.name.Contains($answer)) { throw "未验：当前回答不是合成回答：$($ans.name)" }
      MoveTo $ans.x $ans.y; Start-Sleep -Milliseconds 250
      $star = S34bFind '收藏' -Controls @('Button') -ms 4000
      S34bClick $star 'star'
      $starred = S34bFind '已收藏' -Controls @('Button') -ms 5000
      Note $sceneId ("star：主窗 HWND={0} PID={1}，点击「收藏」({2},{3}) 后按钮变为「{4}」。" -f $main, $script:appPid, $star.x, $star.y, $starred.name)
      Start-Sleep -Milliseconds 600
      M 'starred'
      $hist = S34bFind '历史记录' -Controls @('Button') -ms 4000
      S34bClick $hist 'history'
      $tab = S34bFind '收藏' -Controls @('TabItem', 'Button') -ms 5000
      Start-Sleep -Milliseconds 450
      S34bClick $tab 'favorites'
      $source = S34bFindText '来自「d1 history」' 6000
      if (-not $source.name.Contains('来自「d1 history」')) { throw '未验：历史收藏列表未出现来源条目' }
      Start-Sleep -Milliseconds 450
      M 'listed'
      S34bClick $source 'read_fav'
      $roSrc = S34bFind '当前对话' -ContainsAll @('来自「d1 history」', '当前对话') -ms 6000
      $roTxt = S34bFindText $answer 5000
      if (-not $roTxt.name.Contains($answer)) { throw "未验：只读卡正文不符：$($roTxt.name)" }
      $back = S34bFind '返回收藏' -Contains -Controls @('Button') -ms 3000
      Start-Sleep -Milliseconds 450
      M 'readonly'
      Note $sceneId ("核对：仅操作原主窗 HWND={0} PID={1}；收藏列表来源「{2}」；只读卡来源「{3}」，正文与合成回答一致，返回按钮「{4}」。未动剪贴板、未删除数据、未连真实模型。" -f $main, $script:appPid, $source.name, $roSrc.name, $back.name)
    }
  } finally {
    if ($s34bMock -and -not $s34bMock.HasExited) { Stop-Process -Id $s34bMock.Id -Force -ErrorAction SilentlyContinue }
    Stop-D2App
    if (Test-Path -LiteralPath $appLog) { Copy-Item -LiteralPath $appLog -Destination (Join-Path $Out ($sceneId + '.log')) }
  }
}
