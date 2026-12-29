"""Closed set of Windows prototype comparisons with no user-selected navigation."""
from candidate import require

INSTALL_WINDOW = "install-window"
MODES = ("window", "stop", "deny", "host-window", "host-stop", "host-deny", "host-crash",
         "registered-deny", INSTALL_WINDOW)


def validate_modes(modes: list[str]) -> None:
    require(0 < len(modes) <= 10 and set(modes) <= set(MODES), "invalid modes")
    require(INSTALL_WINDOW not in modes or modes == [INSTALL_WINDOW],
            "the installation comparison requires a single installation copy")
    require("registered-deny" not in modes or modes == ["registered-deny"],
            "the pre-registered control requires a separate deny-only run")
