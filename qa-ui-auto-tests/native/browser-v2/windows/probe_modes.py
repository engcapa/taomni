"""Closed set of Windows prototype comparisons with no user-selected navigation."""
from candidate import require

INSTALL_WINDOW = "install-window"
# This comparison has no fixture or signed-candidate entry in MODES.
SDK_NETWORK = "registered-network"
SDK_CONTAINER = "network-appcontainer"
SDK_SERVICE = "network-service-only"
SDK_OSR = "network-ac-osr"
SDK_DIRECT = "network-ac-d3d11"
SDK_OFFSCREEN = frozenset({SDK_DIRECT, SDK_OSR})
NETWORK_CHECKS = frozenset({SDK_NETWORK, SDK_CONTAINER, SDK_SERVICE, *SDK_OFFSCREEN})
ISOLATED_WINDOW = "install-profile"
OSR = "install-osr"
WORKBENCH = "install-workbench"
AC_OSR = "install-ac-osr"
AC_WORKBENCH = "install-ac-workbench"
AC12_OSR = "install-ac12-osr"
AC12_WORKBENCH = "install-ac12-workbench"
D3D11_ON_12 = frozenset({SDK_OSR, AC12_OSR, AC12_WORKBENCH})
ENGINE_DIRECT = "install-ac-engine"
ENGINE_RELAY = "install-ac-relay"
ENGINE_MODES = frozenset({ENGINE_DIRECT, ENGINE_RELAY})
STANDARD_SIGNED = frozenset({AC_OSR, AC_WORKBENCH, AC12_OSR, AC12_WORKBENCH, *ENGINE_MODES})
WORKBENCH_MODES = frozenset({WORKBENCH, AC_WORKBENCH, AC12_WORKBENCH})
OFFSCREEN = frozenset({OSR, WORKBENCH, *STANDARD_SIGNED})
ISOLATED = frozenset({ISOLATED_WINDOW, *OFFSCREEN})
INSTALL_MODES = {INSTALL_WINDOW, *ISOLATED}
BLANK_STARTUP = frozenset({ISOLATED_WINDOW, OSR, *SDK_OFFSCREEN})
STARTUP_DIRECTORY = ISOLATED | SDK_OFFSCREEN
OFFSCREEN_RENDERING = OFFSCREEN | SDK_OFFSCREEN
MODES = ("window", "stop", "deny", "host-window", "host-stop", "host-deny", "host-crash",
         "registered-deny", INSTALL_WINDOW, ISOLATED_WINDOW, OSR, WORKBENCH, AC_OSR, AC_WORKBENCH,
         AC12_OSR, AC12_WORKBENCH, ENGINE_DIRECT, ENGINE_RELAY)


def validate_modes(modes: list[str]) -> None:
    require(0 < len(modes) <= 10 and set(modes) <= set(MODES), "invalid modes")
    require(INSTALL_MODES.isdisjoint(modes) or len(modes) == 1,
            "the installation comparison requires a single installation copy")
    require("registered-deny" not in modes or modes == ["registered-deny"],
            "the pre-registered control requires a separate deny-only run")
