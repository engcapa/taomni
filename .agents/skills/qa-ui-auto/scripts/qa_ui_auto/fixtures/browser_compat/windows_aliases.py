"""Private Ethernet loopback for controlled origins on a disposable Windows VM.

Chromium omits IF_TYPE_SOFTWARE_LOOPBACK from its Windows interface list.
Use a newly created Microsoft KM-TEST adapter. Never update drivers by HWID,
alter an existing NIC, add a gateway or change firewall/AppContainer rules.
"""
from __future__ import annotations

from contextlib import contextmanager
import ctypes as ct
import os
from pathlib import Path
import re
import uuid

from .lab_access import IP, V6, hosted, powershell
from .package import check


DWORD, PTR, WSTR = ct.c_uint32, ct.c_void_p, ct.c_wchar_p
GUID = DWORD * 4
NET_CLASS = uuid.UUID("4d36e972-e325-11ce-bfc1-08002be10318")
SPDIT_COMPATDRIVER = 2


class Device(ct.Structure):
    _fields_ = [("size", DWORD), ("guid", GUID), ("instance", DWORD), ("reserved", ct.c_size_t)]


class Parameters(ct.Structure):
    _fields_ = [("size", DWORD), ("flags", DWORD), ("extra", DWORD), ("parent", PTR),
                ("handler", PTR), ("context", PTR), ("queue", PTR), ("data", ct.c_size_t),
                ("reserved", DWORD), ("path", ct.c_wchar * 260)]


class Driver(ct.Structure):
    _fields_ = [("size", DWORD), ("kind", DWORD), ("reserved", ct.c_size_t),
                ("name", ct.c_wchar * 256), ("manufacturer", ct.c_wchar * 256),
                ("provider", ct.c_wchar * 256), ("date", DWORD * 2), ("version", ct.c_uint64)]


def _function(library, name, types, result=ct.c_int):
    fn = getattr(library, name)
    fn.argtypes, fn.restype = types, result
    return fn


def _require(library, name, types, *args):
    if not _function(library, name, types)(*args):
        check(False, f"Windows comparison adapter {name} failed ({ct.get_last_error()})")


@contextmanager
def _quiet(api):
    change = _function(api, "SetupSetNonInteractiveMode", [ct.c_int])
    previous = change(1)
    try:
        yield
    finally:
        change(previous)


def _configure_driver(api, newdev, devices, dev, path):
    params = Parameters(ct.sizeof(Parameters))
    _require(api, "SetupDiGetDeviceInstallParamsW", [PTR, PTR, PTR], devices, dev, ct.byref(params))
    params.flags |= 0x10000 | 0x800000  # DI_ENUMSINGLEINF | DI_QUIETINSTALL
    params.path = str(path)
    _require(api, "SetupDiSetDeviceInstallParamsW", [PTR, PTR, PTR], devices, dev, ct.byref(params))
    _require(api, "SetupDiBuildDriverInfoList", [PTR, PTR, DWORD], devices, dev, SPDIT_COMPATDRIVER)
    try:
        driver = Driver(ct.sizeof(Driver))
        _require(api, "SetupDiEnumDriverInfoW", [PTR, PTR, DWORD, DWORD, PTR],
                 devices, dev, SPDIT_COMPATDRIVER, 0, ct.byref(driver))
        check(driver.kind == SPDIT_COMPATDRIVER and driver.provider in ("Microsoft", "Microsoft Corporation"),
              "Unexpected loopback driver")
        reboot = ct.c_int()
        _require(newdev, "DiInstallDevice", [PTR, PTR, PTR, PTR, DWORD, PTR],
                 None, devices, dev, ct.byref(driver), 0, ct.byref(reboot))
        check(not reboot.value, "Windows comparison adapter needs a restart")
    finally:
        _require(api, "SetupDiDestroyDriverInfoList", [PTR, PTR, DWORD], devices, dev, SPDIT_COMPATDRIVER)


def _new_adapter(stack):
    def system(name):
        return ct.WinDLL(name, winmode=0x800, use_last_error=True)  # LOAD_LIBRARY_SEARCH_SYSTEM32

    check(_function(system("shell32"), "IsUserAnAdmin", [])(),
          "Windows comparison requires existing administrative rights on a disposable runner")
    api, newdev = system("setupapi"), system("newdev")
    root = ct.create_unicode_buffer(260)
    length = _function(system("kernel32"), "GetSystemWindowsDirectoryW", [PTR, DWORD], DWORD)(root, len(root))
    check(0 < length < len(root) and Path(root.value) == Path(os.environ["SystemRoot"]),
          "Invalid Windows system directory")
    path = Path(root.value) / "INF/netloop.inf"
    check(path.is_file() and path.resolve(strict=True) == path, "Missing in-box loopback driver")
    guid, name = GUID(), ct.create_unicode_buffer(256)
    _require(api, "SetupDiGetINFClassW", [WSTR, PTR, PTR, DWORD, PTR],
             str(path), ct.byref(guid), name, len(name), None)
    check(uuid.UUID(bytes_le=bytes(guid)) == NET_CLASS and name.value == "Net", "Wrong loopback class")
    devices = _function(api, "SetupDiCreateDeviceInfoList", [PTR, PTR], PTR)(ct.byref(guid), None)
    check(devices and devices != PTR(-1).value, "Cannot create Windows comparison device list")
    stack.callback(_require, api, "SetupDiDestroyDeviceInfoList", [PTR], devices)
    data = Device(ct.sizeof(Device))
    dev = ct.byref(data)

    instance = ct.create_unicode_buffer(256)

    def remove():
        with _quiet(api):
            # Retain the very same HDEVINFO and SP_DEVINFO_DATA. Never look up
            # a device to uninstall by its friendly name, index or hardware ID.
            reboot = ct.c_int()
            _require(newdev, "DiUninstallDevice", [PTR, PTR, PTR, DWORD, PTR],
                     None, devices, dev, 0, ct.byref(reboot))
            check(not reboot.value, "Windows comparison adapter removal needs a restart")
        if instance.value:
            _removed(instance.value.upper())

    with _quiet(api):
        _require(api, "SetupDiCreateDeviceInfoW", [PTR, WSTR, PTR, WSTR, PTR, DWORD, PTR],
                 devices, "Net", ct.byref(guid), None, None, 1, dev)  # DICD_GENERATE_ID
        hwid = ct.create_unicode_buffer("*MSLOOP\0")  # REG_MULTI_SZ
        _require(api, "SetupDiSetDeviceRegistryPropertyW", [PTR, PTR, DWORD, PTR, DWORD],
                 devices, dev, 1, hwid, ct.sizeof(hwid))  # SPDRP_HARDWAREID
        _require(api, "SetupDiCallClassInstaller", [DWORD, PTR, PTR], 0x19, devices, dev)  # DIF_REGISTERDEVICE
        stack.callback(remove)
        _require(api, "SetupDiGetDeviceInstanceIdW", [PTR, PTR, PTR, DWORD, PTR],
                 devices, dev, instance, len(instance), None)
        _configure_driver(api, newdev, devices, dev, path)
    return instance.value.upper()


def _identity(instance):
    check(re.fullmatch(r"ROOT\\NET\\[0-9]{4}", instance), "Unexpected comparison device identity")
    return "$instance = '" + instance + "'\n"


def _removed(instance):
    output = powershell(_identity(instance) + r"""
    for ($i = 0; $i -lt 24; $i++) {
        $live = @(Get-NetAdapter -IncludeHidden | Where-Object { $_.PnPDeviceID -eq $instance })
        $ips = @(Get-NetIPAddress -PolicyStore ActiveStore | Where-Object {
                [ipaddress]$_.IPAddress -in @([ipaddress]'""" + IP + r"""',[ipaddress]'""" + V6 + r"""')
        })
        if (!$live.Count -and !$ips.Count) { 'removed'; return }
        Start-Sleep -Milliseconds 250
    }
    """)
    check(output == "removed", "Windows lab retained its adapter or origin addresses")


def _attach(instance):
    # The first WMI query can block on runner device inventory while PnP is
    # registering the driver. Bound setup separately from all browser deadlines.
    # Resolve the held instance anew for each write. Dispatcher-assigned names
    # and indices are not authority to mutate any interface.
    output = powershell(_identity(instance) + r"""
    try {
    function PrivateAdapter {
        $nic = @(Get-NetAdapter -IncludeHidden | Where-Object { $_.PnPDeviceID -eq $instance })
        if ($nic.Count -ne 1 -or $nic[0].Status -ne 'Up') { return }
        $n = $nic[0]
        if ($n.InterfaceType -ne 6 -or $n.ifIndex -le 1 -or !$n.InterfaceGuid -or
            $n.InterfaceDescription -notmatch '^Microsoft KM-TEST Loopback Adapter( #[0-9]+)?$') {
            throw 'Wrong comparison adapter'
        }
        if (Get-NetRoute | Where-Object {
              $_.InterfaceIndex -eq $n.ifIndex -and $_.DestinationPrefix -in @('0.0.0.0/0','::/0')
            }) { throw 'Comparison adapter acquired a default route' }
        return $n
    }
    for ($i = 0; $i -lt 30; $i++) {
        $owner = PrivateAdapter
        if ($owner) { break }
        Start-Sleep -Milliseconds 250
    }
    if (!$owner) { throw 'Missing comparison adapter' }
    $driver = @(Get-CimInstance Win32_PnPSignedDriver | Where-Object { $_.DeviceID -eq $instance })
    if ($driver.Count -ne 1 -or !$driver[0].IsSigned -or $driver[0].InfName -ne 'netloop.inf' -or
        $driver[0].DriverProviderName -notin @('Microsoft','Microsoft Corporation')) {
        throw 'Missing Microsoft in-box signature'
    }
    function OwnedIndex {
        $n = PrivateAdapter
        if (!$n -or $n.ifIndex -ne $owner.ifIndex -or $n.InterfaceGuid -ne $owner.InterfaceGuid) {
            throw 'Changed comparison adapter'
        }
        return $n.ifIndex
    }
    $aliases = @{'""" + IP + r"""'=32; '""" + V6 + r"""'=128}
    foreach ($addr in $aliases.Keys) {
        if (Get-NetIPAddress | Where-Object { [ipaddress]$_.IPAddress -eq [ipaddress]$addr }) {
            throw 'Comparison address already in use'
        }
        New-NetIPAddress -InterfaceIndex (OwnedIndex) -IPAddress $addr -PrefixLength $aliases[$addr] -PolicyStore ActiveStore | Out-Null
    }
    for ($i = 0; $i -lt 24; $i++) {
        $index = OwnedIndex
        $all = @(Get-NetIPAddress -PolicyStore ActiveStore)
        $count = 0
        foreach ($addr in $aliases.Keys) {
            $a = @($all | Where-Object { [ipaddress]$_.IPAddress -eq [ipaddress]$addr })
            if ($a.Count -eq 1 -and $a[0].InterfaceIndex -eq $index -and
                $a[0].PrefixLength -eq $aliases[$addr] -and $a[0].AddressState -eq 'Preferred') { $count++ }
        }
        if ($count -eq 2) { 'ready'; return }
        Start-Sleep -Milliseconds 250
    }
    throw 'Comparison addresses did not become ready'
    } catch {
        'failure-' + $_.InvocationInfo.ScriptLineNumber
    }
    """, timeout=90)
    reason = output if re.fullmatch(r"failure-[0-9]{1,3}", output) else "unknown"
    check(output == "ready", "Windows comparison adapter setup failed at " + reason)


def install(stack):
    check(os.name == "nt" and hosted() and not os.getenv("TAOMNI_QA_BROWSER_PUBLIC"),
          "Only isolated Windows comparisons can own a virtual adapter")
    # Removing the held virtual device also removes its ActiveStore addresses,
    # including a partial setup where only the first address was assigned.
    _attach(_new_adapter(stack))
