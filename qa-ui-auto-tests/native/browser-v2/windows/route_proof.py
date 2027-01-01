"""Offline validation for signed Windows engine network receipts."""
from candidate import VERSION, bootstrap, require
from probe_modes import ENGINE_RELAY
from receipt_archive import read_bytes
from tab_workload import TABS, verify_tabs
import re


def verify_routes(events, relay):
    expected = {"http", "ws-rtc-disabled", "rejected-handshake"}
    if not relay:
        tabs = ["tab-" + str(i) for i in range(2, TABS + 1)]
        require([e for e in events if e.startswith("tab-")] == tabs, "unexpected tab traffic")
        expected.update(tabs)
    if relay:
        destinations = {"proxy-http", "proxy-tls", "proxy-reject", "proxy-refused", "proxy-ws-dns"}
        expected |= destinations | {"proxy-authenticated", "proxy-challenge", "https"}
        requests = [i for i, event in enumerate(events) if event in destinations]
        require(events[:1] == ["proxy-challenge"] and events.count("proxy-challenge") <= 5
                and events.count("proxy-authenticated") == len(requests)
                and all(i > 0 and events[i - 1] == "proxy-authenticated" for i in requests)
                and events.count("proxy-ws-dns") == 1 and events.count("ws-rtc-disabled") == 1
                and events.index("proxy-ws-dns") < events.index("ws-rtc-disabled"),
                "missing authenticated relay or proxied WebSocket DNS proof")
    require(set(events) == expected and events.count("http") == 1 and events.count("ws-rtc-disabled") == 1
            and events.index("http") < events.index("ws-rtc-disabled") < events.index("rejected-handshake")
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
        require(type(record.get("relayAnswers")) is int
                and record["relayAnswers"] == record["origins"].count("proxy-challenge"),
                "missing native challenge response")
        require(record["tls"]["restored"] is True
                and re.fullmatch("[0-9A-F]{64}", record["tls"]["certificateSha256"]),
                "unconfirmed HTTPS restoration")
    else:
        verify_tabs(record["tabs"])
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
