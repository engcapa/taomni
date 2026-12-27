# Only the foreground native dialog owned by this exact verified QA client.
param(
  [Parameter(Mandatory=$true)][long]$OwnerHandle,
  [Parameter(Mandatory=$true)][int]$OwnerPid,
  [Parameter(Mandatory=$true)][ValidateRange(1024,65535)][int]$Port
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,WindowsBase
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class OriginDialog {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern IntPtr GetWindow(IntPtr h, uint command);
    [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
}
"@
$title = 'Allow one development origin for this preview?'
$message = "Identity: Default`nOrigin: http://127.0.0.1:$Port`nOnly this local document may use this scheme, host and port. No other origin, proxy, file or system permission is granted. Closing the document or blocking its network ends the grant."
$owner = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$OwnerHandle)
if ($owner.Current.ProcessId -ne $OwnerPid) { exit 2 }
for ($attempt=0; $attempt -lt 40; $attempt++) {
  Start-Sleep -Milliseconds 100
  $h = [OriginDialog]::GetForegroundWindow()
  if ($h -eq [IntPtr]::Zero -or [OriginDialog]::GetWindow($h,4).ToInt64() -ne $OwnerHandle) { continue }
  $dialog = [System.Windows.Automation.AutomationElement]::FromHandle($h)
  if ($dialog.Current.ProcessId -ne $OwnerPid -or $dialog.Current.Name -cne $title -or $dialog.Current.ClassName -ne '#32770') { exit 3 }
  $nodes = $dialog.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
  $match = @($nodes | Where-Object { $_.Current.Name -and $_.Current.Name.Replace("`r","") -ceq $message })
  if ($match.Count -ne 1) { exit 4 }
  # Win10 exposes rfd TaskDialog buttons as CCPushButton panes. Match
  # the exact affirmative/cancel control pair, not the default button.
  $buttons = @($nodes | Where-Object { $_.Current.ClassName -eq 'CCPushButton' })
  $yes = @($buttons | Where-Object { $_.Current.AutomationId -ceq 'CommandButton_1000' -and $_.Current.Name -ceq 'Allow this origin' })
  $no = @($buttons | Where-Object { $_.Current.AutomationId -ceq 'CommandButton_1001' -and $_.Current.Name -ceq 'Cancel' })
  if ($buttons.Count -ne 2 -or $yes.Count -ne 1 -or $no.Count -ne 1) { exit 7 }
  if (!$yes[0].Current.IsEnabled -or $yes[0].Current.IsOffscreen) { exit 8 }
  if ([OriginDialog]::GetForegroundWindow() -ne $h -or [OriginDialog]::GetWindow($h,4).ToInt64() -ne $OwnerHandle) { exit 5 }
  $pattern = $null
  if ($yes[0].TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
    $pattern.Invoke()
  } else {
    # TDM_CLICK_BUTTON targets only this TaskDialog and its verified action.
    [void][OriginDialog]::SendMessageW($h,1126,[IntPtr]1000,[IntPtr]::Zero)
  }
  [Console]::WriteLine('approved')
  exit 0
}
exit 6
