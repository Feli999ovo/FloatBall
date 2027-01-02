# s33「斜杠技能药丸」专用审计驱动。
# 仅由显式 Only 别名 d1slash 触发，内部场景编号 s33；只允许 GitHub 托管 Windows runner。
# 使用独立便携配置（仅主控技能 + 本地假模型），不读取真实数据；真实键盘按 /，真实鼠标选择并移除药丸，不发送消息。
$script:S33SlashOnly = $false

function Get-S33OnlyTokens([string]$only) {
  if (-not $only) { return @() }
  return @($only.Split(',') | ForEach-Object { $_.Trim() } | Where-Object { $_ })
}

function Test-S33AliasRequested([string]$only) {
  return @((Get-S33OnlyTokens $only) | Where-Object { $_ -ieq 'd1slash' }).Count -gt 0
}

function Initialize-S33SlashAlias([string]$only, [string]$wallpaper, [string]$toolsRoot) {
  $script:S33SlashOnly = $false
  $tokens = @(Get-S33OnlyTokens $only)
  if (-not ($tokens | Where-Object { $_ -ieq 'd1slash' })) { return }
  if ($tokens.Count -ne 1) { throw 'd1slash 必须单独调度，不能与 s33/s3 或其他场景混录' }
  if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'd1slash 仅限 GitHub 托管 Windows runner'
  }
  if (-not $wallpaper) { throw 'd1slash 必须指定同原型壁纸' }
  $actual = (Resolve-Path -LiteralPath $wallpaper -ErrorAction Stop).Path
  $expected = (Resolve-Path -LiteralPath (Join-Path (Split-Path $toolsRoot) 'design-reference\wallpaper.jpg') -ErrorAction Stop).Path
  if ($actual -ne $expected) { throw 'd1slash 必须指定同原型壁纸' }
  $script:S33SlashOnly = $true
}

function S33Wait([scriptblock]$probe, [string]$missing, [int]$ms = 5000) {
  $clock = [Diagnostics.Stopwatch]::StartNew()
  do {
    $value = & $probe
    if ($value) { return $value }
    Start-Sleep -Milliseconds 100
  } while ($clock.ElapsedMilliseconds -lt $ms)
  throw $missing
}

function S33MainWindow([int]$ms = 12000) {
  return S33Wait {
    $hw = [Audit.W]::NamedWindow([uint32]$script:appPid, '悬浮球')
    if ($hw -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($hw)) { return }
    $r = New-Object Audit.W+RECT
    if (-not [Audit.W]::GetWindowRect($hw, [ref]$r)) { return }
    if (($r.Right - $r.Left) -lt 80 -or ($r.Bottom - $r.Top) -lt 80) { return }
    $hw
  } 's33 主窗不存在或不可见' $ms
}

function S33Foreground([IntPtr]$hwnd, [string]$missing, [int]$ms = 2500) {
  return S33Wait {
    if ([Audit.W]::GetForegroundWindow() -eq $hwnd) { return $true }
  } $missing $ms
}

function S33Find([string]$name, [switch]$Prefix, [switch]$NeedFocus, [int]$ms = 6000) {
  return S33Wait {
    $hw = [Audit.W]::NamedWindow([uint32]$script:appPid, '悬浮球')
    if ($hw -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($hw)) { return }
    try {
      $window = [System.Windows.Automation.AutomationElement]::FromHandle($hw)
      $condition = if ($Prefix) {
        [System.Windows.Automation.Condition]::TrueCondition
      } else {
        New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name)
      }
      foreach ($el in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
        $cur = $el.Current
        if (-not $cur.IsEnabled -or $cur.IsOffscreen) { continue }
        if ($cur.ControlType.ProgrammaticName -in 'ControlType.Text', 'ControlType.ToolTip') { continue }
        $label = [string]$cur.Name
        if ($Prefix) { if (-not $label.StartsWith($name)) { continue } } elseif ($label -cne $name) { continue }
        if ($NeedFocus -and -not $cur.HasKeyboardFocus) { continue }
        $pt = New-Object System.Windows.Point
        if (-not $el.TryGetClickablePoint([ref]$pt)) {
          $r = $cur.BoundingRectangle
          if ($r.IsEmpty -or $r.Width -lt 1 -or $r.Height -lt 1) { continue }
          $pt = New-Object System.Windows.Point(($r.X + $r.Width / 2), ($r.Y + $r.Height / 2))
        }
        $x = [int]$pt.X; $y = [int]$pt.Y
        if ([Audit.W]::RootAt($x, $y) -ne $hw -or [Audit.W]::PidAt($x, $y) -ne $script:appPid) { continue }
        return @{ x = $x; y = $y; hwnd = $hw; el = $el; name = $label }
      }
    } catch [System.Windows.Automation.ElementNotAvailableException] { }
  } "窗口「悬浮球」内未找到可用的控件「$name」" $ms
}

function S33Absent([string]$name, [switch]$Prefix, [int]$ms = 4000) {
  $clock = [Diagnostics.Stopwatch]::StartNew()
  do {
    $hw = [Audit.W]::NamedWindow([uint32]$script:appPid, '悬浮球')
    if ($hw -eq [IntPtr]::Zero -or -not [Audit.W]::IsWindowVisible($hw)) { throw 's33 主窗不可见' }
    $found = $false
    try {
      $window = [System.Windows.Automation.AutomationElement]::FromHandle($hw)
      $condition = if ($Prefix) {
        [System.Windows.Automation.Condition]::TrueCondition
      } else {
        New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name)
      }
      foreach ($el in $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
        $cur = $el.Current
        if (-not $cur.IsEnabled -or $cur.IsOffscreen) { continue }
        if ($cur.ControlType.ProgrammaticName -in 'ControlType.Text', 'ControlType.ToolTip') { continue }
        $label = [string]$cur.Name
        if ($Prefix) { if (-not $label.StartsWith($name)) { continue } } elseif ($label -cne $name) { continue }
        $r = $cur.BoundingRectangle
        if ($r.IsEmpty -or $r.Width -lt 1 -or $r.Height -lt 1) { continue }
        $found = $true; break
      }
    } catch [System.Windows.Automation.ElementNotAvailableException] { }
    if (-not $found) { return $true }
    Start-Sleep -Milliseconds 100
  } while ($clock.ElapsedMilliseconds -lt $ms)
  throw "s33 控件「$name」在操作后仍可见"
}

function S33Value($el) {
  try {
    $pattern = $el.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    return $pattern.Current.Value
  } catch { return $null }
}

function S33Click($point, [string]$mark = '') {
  MoveTo $point.x $point.y
  Start-Sleep -Milliseconds 120
  if ([Audit.W]::RootAt($point.x, $point.y) -ne $point.hwnd -or [Audit.W]::PidAt($point.x, $point.y) -ne $script:appPid) {
    throw 's33 目标控件被遮住、位置已变化或不属于本次程序窗口，拒绝点击'
  }
  LDown
  Start-Sleep -Milliseconds 90
  if ($mark) { M $mark }
  LUp
}

function Invoke-S33SlashAudit {
  if (-not $script:S33SlashOnly) { return }
  Add-Type -AssemblyName WindowsBase, UIAutomationClient, UIAutomationTypes -ErrorAction Stop
  if ($SW -ne 1024 -or $SH -ne 768) { throw 'd1slash 需要与原型一致的 1024×768 桌面' }
  $sceneId = 's33_斜杠技能药丸'
  $title = '斜杠技能药丸（真实键盘 / → 选择周报写法 → 移除）'
  $ExeDir = Join-Path $work ('s33-' + [Guid]::NewGuid().ToString('N'))
  $ExeFull = Join-Path $ExeDir 'floatball.exe'
  $data = Join-Path $ExeDir 'data'; $cfg = Join-Path $data 'config.json'
  $appLog = Join-Path $data 'logs\floatball.log'
  $prepErr = $null
  try {
    New-Item -ItemType Directory -Force $data | Out-Null
    Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $ExeFull
    & $py (Join-Path $PSScriptRoot 'audit_s33_config.py') $cfg ($BX - 60) ($BY - 60) | Out-Null
    if ($LASTEXITCODE -ne 0) { throw '初始化 s33 独立便携配置失败' }
    Start-App
    MoveTo 120 700
    $main = S33MainWindow 12000
    $orb = S33Find '悬浮球' -Prefix 12000
    if ($orb.hwnd -ne $main) { throw 's33 小球控件不属于本次主窗' }
    if ([Audit.W]::PidAt($BX, $BY) -ne $script:appPid) { throw 's33 小球落点不属于本次程序窗口' }
    Click $BX $BY
    $ask = S33Find '输入问题' -NeedFocus 7000
    [void](S33Foreground $main 's33 输入框聚焦后主窗不在前台，拒绝发送真实按键' 2500)
    $v = S33Value $ask.el
    if ($null -ne $v -and $v -ne '') { throw "s33 输入框初始内容非空：$v" }
    Note $sceneId ("准备：主窗 HWND={0} PID={1}，真实点击小球展开后输入框自然聚焦，初始内容为空。" -f $main, $script:appPid)
  } catch { $prepErr = $_.Exception.Message }
  try {
    Scene $sceneId $title 'full' 25 300 {
      if ($prepErr) { throw $prepErr }
      $main = S33MainWindow 4000
      $ask = S33Find '输入问题' -NeedFocus 2000
      [void](S33Foreground $main 's33 录制开始时主窗不在前台，拒绝发送真实按键' 2500)
      M 'slash'
      Key 0xBF
      $opt = S33Find '周报写法' -Prefix 4000
      Start-Sleep -Milliseconds 450
      M 'options'
      S33Click $opt 'select_skill'
      $pill = S33Find '移除技能「周报写法」' 4000
      $askPill = S33Find '输入问题（用技能：周报写法）' 2000
      [void](S33Absent '周报写法' -Prefix 2000)
      $v = S33Value $askPill.el
      if ($null -ne $v -and $v -ne '') { throw "s33 选中技能后输入框未清空：$v" }
      Start-Sleep -Milliseconds 450
      M 'pill'
      S33Click $pill 'remove_skill'
      $askDone = S33Find '输入问题' 4000
      [void](S33Absent '移除技能「周报写法」' 2000)
      [void](S33Absent '周报写法' -Prefix 2000)
      $v = S33Value $askDone.el
      if ($null -ne $v -and $v -ne '') { throw "s33 移除药丸后输入框不为空：$v" }
      Start-Sleep -Milliseconds 450
      M 'removed'
      Note $sceneId ("核对：真实按键 / 后 UIA 出现候选「{0}」；真实鼠标点击（落点归属主窗 HWND={1} PID={2}）选中药丸并出现移除按钮；点击移除后按钮与候选消失，输入框标签恢复「输入问题」；全程未按回车发送，未向模型发问。" -f $opt.name, $main, $script:appPid)
    }
  } finally {
    Stop-D2App
    if (Test-Path -LiteralPath $appLog) { Copy-Item -LiteralPath $appLog -Destination (Join-Path $Out ($sceneId + '.log')) }
  }
}
