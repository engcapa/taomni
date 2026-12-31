"""Offline validation for signed Windows engine network receipts."""
from candidate import VERSION, bootstrap, require
from probe_modes import ENGINE_RELAY
from receipt_archive import read_bytes
import re


def verify_routes(events, relay):
    expected = {"http", "rejected-handshake"}
    if relay:
        expected |= {"proxy-http", "proxy-tls", "https", "proxy-reject", "proxy-refused"}
    require(set(events) == expected and events.count("http") == 1
            and (not relay or (events.count("https") == 1 and events.count("proxy-http") == 1
                               and events.index("proxy-http") < events.index("http")
                               and events.index("proxy-tls") < events.index("https"))),
            "unexpected traffic or incomplete loopback proof")


def check_routes(record, events):
    relay = record["mode"] == ENGINE_RELAY
    require(record.get("cef") == VERSION and events == [
        bootstrap(VERSION), "check network", "check gpu", "navigation failed",
        "navigation failed", "closed", "shutdown", "normal-exit"], "incomplete engine events")
    verify_routes(record["origins"], relay)
    require(record.get("blockedDestinations") == [], "unexpected proxy destinations")
    if relay:
        require(record["tls"]["restored"] is True
                and re.fullmatch("[0-9A-F]{64}", record["tls"]["certificateSha256"]),
                "unconfirmed HTTPS restoration")
    else:
        require("tls" not in record and "secure" not in record, "unexpected HTTPS approval")


def verify_pixels(directory, record, report):
    colors = {"plain": b"\x53\x39\x15\xff"}
    if record["mode"] == ENGINE_RELAY:
        colors["secure"] = b"\x34\x43\x30\xff"
    require(set(record["productionFrames"]) == colors.keys() and
            {p.name for p in directory.glob("*.bgra")} == {key + ".bgra" for key in colors},
            "wrong engine frames")
    for key, color in colors.items():
        name = key + ".bgra"
        data = read_bytes(directory / name, report)
        require(data == color * (800 * 500) and report["sha256"][name] == record["productionFrames"][key],
                "unexpected engine pixels")
