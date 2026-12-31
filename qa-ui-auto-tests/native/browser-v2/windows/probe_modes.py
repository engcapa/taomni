"""Closed set of Windows prototype comparisons with no user-selected navigation."""
from candidate import require

INSTALL_WINDOW = "install-window"
# This comparison has no fixture or signed-candidate entry in MODES.
SDK_NETWORK = "registered-network"
SDK_CONTAINER = "network-appcontainer"
SDK_SERVICE = "network-service-only"
NETWORK_CHECKS = frozenset({SDK_NETWORK, SDK_CONTAINER, SDK_SERVICE})
ISOLATED_WINDOW = "install-profile"
OSR = "install-osr"
WORKBENCH = "install-workbench"
AC_OSR = "install-ac-osr"
AC_WORKBENCH = "install-ac-workbench"
STANDARD_SIGNED = frozenset({AC_OSR, AC_WORKBENCH})
WORKBENCH_MODES = frozenset({WORKBENCH, AC_WORKBENCH})
OFFSCREEN = frozenset({OSR, WORKBENCH, *STANDARD_SIGNED})
ISOLATED = frozenset({ISOLATED_WINDOW, *OFFSCREEN})
INSTALL_MODES = {INSTALL_WINDOW, *ISOLATED}
MODES = ("window", "stop", "deny", "host-window", "host-stop", "host-deny", "host-crash",
         "registered-deny", INSTALL_WINDOW, ISOLATED_WINDOW, OSR, WORKBENCH, AC_OSR, AC_WORKBENCH)


def validate_modes(modes: list[str]) -> None:
    require(0 < len(modes) <= 10 and set(modes) <= set(MODES), "invalid modes")
    require(INSTALL_MODES.isdisjoint(modes) or len(modes) == 1,
            "the installation comparison requires a single installation copy")
    require("registered-deny" not in modes or modes == ["registered-deny"],
            "the pre-registered control requires a separate deny-only run")
