# Run with PowerShell 7 from the repository root under background_job.py.
# The job recorder appends the independent EXITCODE line. No desktop or
# browser process is ever launched through this controller.
[CmdletBinding(DefaultParameterSetName = "Observe")]
param(
    [Parameter(Mandatory)][ValidateRange(1,9999)][int]$Session,
    [Parameter(Mandatory,ParameterSetName="Observe")][ValidateRange(1,9999)][int]$Build,
    [Parameter(Mandatory,ParameterSetName="Observe")][ValidatePattern('^[A-Fa-f0-9]{64}$')][string]$Sha256,
    [Parameter(ParameterSetName="Observe")][switch]$ConfirmedKernelObservation,
    [Parameter(Mandatory,ParameterSetName="Signal")]
    [ValidatePattern('^(start [1-9][0-9]{0,3}|end [1-9][0-9]{0,3}|quit)$')][string]$Signal
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or ![Environment]::Is64BitProcess) { throw 'Windows x64 required' }
$principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
if ($principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Keep the controller and QA desktop at ordinary user integrity'
}
$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../../../..'))
if ((Get-Location).Path -ne $root) { throw 'Run from the repository root' }
function Assert-OrdinaryEntry([string]$Path, [bool]$Directory) {
    $entry = Get-Item -LiteralPath $Path -Force
    if ($entry.PSIsContainer -ne $Directory -or
            ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw 'Unexpected local QA entry'
    }
}
$reports = Join-Path $root 'qa-ui-auto-report'
$base = Join-Path $reports '_local'
Assert-OrdinaryEntry $reports $true
Assert-OrdinaryEntry $base $true
$request = Join-Path $base "bv2-etw-$Session.request"
if ($PSCmdlet.ParameterSetName -eq "Signal") {
    $staging = "$request.$([Guid]::NewGuid().ToString('N'))"
    $file = [IO.File]::Open($staging, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
    try { $file.Write([Text.Encoding]::ASCII.GetBytes($Signal)) } finally { $file.Dispose() }
    try { [IO.File]::Move($staging, $request) } finally {
        if ([IO.File]::Exists($staging)) { [IO.File]::Delete($staging) }
    }
    return
}

$folder = Join-Path $base "bv2-etw$Build"
$program = Join-Path $folder 'bv2-endpoint-observer.exe'
Assert-OrdinaryEntry $folder $true
Assert-OrdinaryEntry $program $false
if (Test-Path -LiteralPath $request) { throw 'Stale observer request' }
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class ObserverPipeClient {
    [DllImport("kernel32.dll", SetLastError=true)]
    public static extern bool GetNamedPipeClientProcessId(
        Microsoft.Win32.SafeHandles.SafePipeHandle pipe, out uint pid);
}
'@

function Send-ReportNumber([uint32]$Number) {
    $pipe.Write([BitConverter]::GetBytes($Number), 0, 4)
    $pipe.Flush()
}
function Receive-ObserverLines([string]$Until) {
    while ($true) {
        $read = $reader.ReadLineAsync()
        if (!$read.Wait(20000)) { throw 'Timed out reading observer' }
        $line = $read.Result
        if ($null -eq $line) { throw 'Observer pipe closed too early' }
        Write-Output $line
        if ($line -match '^control [1-9]') { throw 'Observer control failed' }
        if ($line -cmatch $Until) { return }
    }
}

$nonce = [Guid]::NewGuid().ToString('N')
$options = [IO.Pipes.PipeOptions]::Asynchronous -bor [IO.Pipes.PipeOptions]::CurrentUserOnly
$pipe = [IO.Pipes.NamedPipeServerStream]::new("TaomniCefQa-$nonce",
    [IO.Pipes.PipeDirection]::InOut, 1, [IO.Pipes.PipeTransmissionMode]::Byte, $options, 65536, 65536)
$lease = $null
$reader = $null
try {
    # Keep the checked file open without write/delete sharing through exit.
    $lease = [IO.File]::Open($program, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
    $hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($lease))
    if ($hash -cne $Sha256.ToUpperInvariant()) { throw 'Wrong observer executable' }
    Write-Output "OBSERVER_SHA256 $hash"
    $launch = @{FilePath=$program; ArgumentList=@('--watch',$nonce,$PID)
        WorkingDirectory=$root; WindowStyle='Hidden'; PassThru=$true}
    if ($ConfirmedKernelObservation) { $launch.Verb = 'RunAs' }
    $connected = $pipe.WaitForConnectionAsync()
    $process = Start-Process @launch
    [uint32]$peer = 0
    if (!$connected.Wait(12000) -or
            ![ObserverPipeClient]::GetNamedPipeClientProcessId($pipe.SafePipeHandle, [ref]$peer) -or
            $peer -ne $process.Id) { throw 'Unverified observer connection' }
    $reader = [IO.StreamReader]::new($pipe)
    Receive-ObserverLines '^control 0$'
    $deadline = [DateTime]::UtcNow.AddMinutes(14)
    $active = 0
    $seen = [Collections.Generic.HashSet[int]]::new()
    while ([DateTime]::UtcNow -lt $deadline) {
        if ($process.HasExited) { throw 'Observer exited before quit' }
        if (![IO.File]::Exists($request)) { Start-Sleep -Milliseconds 160; continue }
        Assert-OrdinaryEntry $request $false
        if ((Get-Item -LiteralPath $request).Length -gt 16) { throw 'Oversized observer request' }
        $command = [IO.File]::ReadAllText($request)
        Remove-Item -LiteralPath $request
        if (!$active -and $command -ceq 'quit') { break }
        if (!$active -and $command -cmatch '^start ([1-9][0-9]{0,3})$') {
            $active = [int]$Matches[1]
            if (!$seen.Add($active)) { throw 'Repeated report ID' }
            Send-ReportNumber $active
            Receive-ObserverLines "^ready $active$"
        } elseif ($active -and $command -ceq "end $active") {
            Send-ReportNumber 0
            Receive-ObserverLines "^completed $active [05] [05]$"
            $active = 0
            if ($seen.Count -eq 8) { break }
        } else { throw 'Unexpected observer request' }
    }
    if ($active -or [DateTime]::UtcNow -ge $deadline) { throw 'Unfinished watch' }
    if ($seen.Count -lt 8) { Send-ReportNumber 0 }
    if (!$process.WaitForExit(18000)) { throw 'Observer exit timeout' }
    Write-Output "WATCH_EXIT $($process.ExitCode)"
    exit $process.ExitCode
} finally {
    if ($reader) { $reader.Dispose() }
    $pipe.Dispose()
    if ($lease) { $lease.Dispose() }
}
