"""Reduce the disposable Windows Chrome preflight to fixed, origin-scoped categories."""
from __future__ import annotations

import json

from .chrome_startup import _ERRORS
from .lab_access import IP, V6, TLS


_STAGES = {
    "URL_REQUEST_START_JOB": "request",
    "PROXY_RESOLUTION_SERVICE_RESOLVED_PROXY_LIST": "proxyResolved",
    "HOST_RESOLVER_MANAGER_REQUEST": "resolver",
    "HOST_RESOLVER_MANAGER_HOSTS_HIT": "hosts",
    "HOST_RESOLVER_MANAGER_CACHE_HIT": "cache",
    "DNS_TRANSACTION": "dnsQuery",
    "TCP_CONNECT": "tcp",
    "TCP_CONNECT_ATTEMPT": "attempt",
    "SSL_CONNECT": "tls",
    "HTTP_TRANSACTION_SEND_REQUEST": "send",
    "HTTP_TRANSACTION_READ_HEADERS": "receive",
}


def _events(data):
    # The reference process is retired even on a failed request. The last
    # event or array may be incomplete. Only decode complete JSON objects.
    decoder = json.JSONDecoder()
    names, offset = decoder.raw_decode(data, data.index("{", data.index('"constants"')))
    types = {code: _STAGES[name] for name, code in names["logEventTypes"].items() if name in _STAGES}
    offset = data.index("[", data.index('"events"', offset)) + 1
    while offset < len(data):
        if data[offset] in " \r\n\t,":
            offset += 1
            continue
        if data[offset] != "{":
            break
        try:
            row, offset = decoder.raw_decode(data, offset)
        except ValueError:
            break
        yield types.get(row.get("type")), row["source"]["id"], row.get("params") or {}


def _summary(data, host):
    rows = list(_events(data))
    names = {host, f"{host}:{TLS}", f"https://{host}:{TLS}"}
    addresses = {f"{IP}:{TLS}": "ipv4", f"[{V6}]:{TLS}": "ipv6"}
    matched = set()
    for _, source, info in rows:
        if (info.get("host") in names or info.get("hostname") in names
                or str(info.get("url", "")).startswith(f"https://{host}:{TLS}/")
                or info.get("address") in addresses
                or any(item in addresses for item in info.get("address_list", []))):
            matched.add(source)
    stages, errors, targets = set(), set(), set()
    for stage, source, info in rows:
        if source not in matched:
            continue
        if stage:
            stages.add(stage)
        if stage == "attempt" and "address" in info:
            targets.add(addresses.get(info.get("address"), "other"))
        error = info.get("net_error")
        if type(error) is int and error < 0:
            errors.add(_ERRORS.get(error, "other"))
    return dict(stages=sorted(stages), failures=sorted(errors), attempts=sorted(targets))


def classify(path, host):
    # Never persist raw URLs, cookies, endpoints, process arguments or errors.
    # The enclosing TemporaryDirectory owns the file even if launch fails.
    try:
        with path.open("rb") as stream:
            limit = 8 * 1024 * 1024
            data = stream.read(limit + 1)
            if len(data) > limit:
                return {"status": "oversize"}
        return _summary(data.decode("utf-8", errors="replace"), host)
    except (OSError, AttributeError, KeyError, TypeError, ValueError, RecursionError):
        return {"status": "unavailable"}
    finally:
        path.unlink(missing_ok=True)
