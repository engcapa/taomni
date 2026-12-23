# Read only a known static fixture ID beneath the already owned WebView host.
# No invocation, focus/scroll, DOM script, app input, page data or raw errors.
param([Parameter(Mandatory=$true)][long]$ChildHandle, [Parameter(Mandatory=$true)][string]$Anchor)
$ErrorActionPreference='Stop'
function Result([string]$State) { [Console]::WriteLine((@{state=$State} | ConvertTo-Json -Compress)); exit 0 }
if ($ChildHandle -le 0 -or $Anchor -notmatch '^qa-fixture-link-[a-z0-9-]{1,96}$') { Result 'invalid' }
$resolved = $false
try {
  Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase
  $root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$ChildHandle)
  if ($null -eq $root) { Result 'no-provider' }
  $condition = [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::AutomationIdProperty,$Anchor)
  $found = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)
  if ($found.Count -eq 0) { Result 'not-exposed' }
  if ($found.Count -ne 1) { Result 'ambiguous' }
  $resolved = $true
  $element = $found[0]
  if ($element.Current.ControlType -ne [System.Windows.Automation.ControlType]::Hyperlink -or $element.Current.IsOffscreen -or -not $element.Current.IsEnabled) { Result 'not-usable' }
  $bounds = $element.Current.BoundingRectangle
  if ($bounds.IsEmpty -or $bounds.Width -le 0 -or $bounds.Height -le 0) { Result 'not-usable' }
  $x = [int][Math]::Round($bounds.X + $bounds.Width/2); $y = [int][Math]::Round($bounds.Y + $bounds.Height/2)
  $at = [System.Windows.Automation.AutomationElement]::FromPoint([System.Windows.Point]::new($x,$y))
  $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
  for ($i=0; $null -ne $at -and $i -lt 12; $i++) {
    if ([System.Windows.Automation.Automation]::Compare($at,$element)) {
      [Console]::WriteLine((@{state='exact';x=$x;y=$y} | ConvertTo-Json -Compress)); exit 0
    }
    if ([System.Windows.Automation.Automation]::Compare($at,$root)) { break }
    $at = $walker.GetParent($at)
  }
  Result 'occluded'
} catch { if ($resolved) { Result 'stale' }; Result 'no-provider' }
