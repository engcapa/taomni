"""Synthetic Linux launch fixtures and checks shared with the outer observer."""

from hashlib import sha256
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import re
import threading


PENDING = b"no selection"
PAGES = ("Cold %20 #.html", "Next %20 #.htm")
SAMPLES = (("cold", 0), ("warm", 1), ("recovered", 1), ("first-again", 0), ("second-again", 1))


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def digest(data):
    return sha256(data).hexdigest()


def bodies(port):
    require(type(port) is int and 1024 <= port <= 65535, "Missing local control port")
    return [
        (f'<!doctype html>\n<title>Test title</title>\n<h1>{marker}</h1>\n'
         f'<img src="http://127.0.0.1:{port}/asset">\n'
         '<script>document.title="rendered"</script>\n').encode()
        for marker in ("cold-marker", "warm-marker")
    ]


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.send_response(204 if self.path == "/control" else 404)
        self.end_headers()


class Site(ThreadingHTTPServer):
    """Even a connection without a completed HTTP request invalidates the sample."""

    def __init__(self):
        self.accepted = 0
        super().__init__(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.serve_forever, daemon=True)

    def get_request(self):
        result = super().get_request()
        self.accepted += 1
        return result

    def __enter__(self):
        self.thread.start()
        try:
            self.control()
            self.no_traffic()
            return self
        except BaseException:
            self.stop()
            raise

    def control(self):
        connection = HTTPConnection(*self.server_address, timeout=5)
        try:
            connection.request("GET", "/control")
            response = connection.getresponse()
            require(response.status == 204 and response.read() == b"", "Control site failed")
        finally:
            connection.close()

    def no_traffic(self):
        require(self.accepted == 1, "Unexpected connection to the synthetic asset origin")

    def stop(self):
        self.shutdown()
        self.thread.join(5)
        self.server_close()
        require(not self.thread.is_alive(), "Origin observer did not stop")

    def __exit__(self, *args):
        self.stop()


def birth(pid, stat):
    """Linux stat fields 4 and 22. A task name itself can contain spaces and ')'."""
    before, separator, rest = stat.rpartition(") ")
    fields = rest.split()
    require(separator and before.startswith(f"{pid} (") and len(fields) >= 20,
            "Unexpected process identity")
    parent, started = int(fields[1]), int(fields[19])
    require(fields[0] in {"R", "S", "D"} and parent > 0 and started > 0, "Inactive process")
    return parent, started


def safe_images(policy, names):
    cef = re.compile(policy["pattern"], re.IGNORECASE)
    files = set(policy["files"])
    require(files and policy["pattern"], "Missing image exclusion list")
    require(not any(cef.search(name) or name.casefold() in files for name in names),
            "Found an unexpected browser image")


def editor_ready(rows, page, data):
    tabs = [row["tab"] for row in rows if row.get("selected") is True]
    editors = [row["editor"] for row in rows if "editor" in row]
    save = [row["saveEnabled"] for row in rows if "saveEnabled" in row]
    # WebKit exposes one final paragraph boundary through AT-SPI. The
    # clipboard, by contrast, must match the exact bytes including the EOF.
    return (tabs == [page] and len(editors) == 1 and editors[0] in (digest(data), digest(data + b"\n"))
            and len(save) == 1 and save[0] is False)


def clipboard(expected, read, settle):
    for _ in range(40):
        value = read()
        if value != PENDING:
            require(value == expected, "Copied source differs from the original file")
            return digest(value)
        settle()
    raise ValueError("Clipboard never changed")


def inspect_receipt(record, binary, profile):
    require(record["binary"] == binary and record["profile"] == profile, "Unexpected application")
    expected = [digest(body) for body in bodies(record["port"])]
    require(record["files"] == expected, "Original probe files changed")
    for field in ("handoffExit", "exit", "remaining"):
        require(type(record[field]) is int and record[field] == 0, "Application did not exit cleanly")
    require(record["choices"] == ["Cancel", "Exit"], "Exit decision missing")
    counts = record["connections"]
    require(counts == [1, 1, 2] and all(type(n) is int for n in counts), "Connection count changed")
    rows = record["measurements"]
    require(len(rows) == len(SAMPLES), "Missing file observation")
    for row, (phase, page) in zip(rows, SAMPLES, strict=True):
        for key in ("app", "window", "applicationCount", "mappedImages", "contentChildren", "networkChildren"):
            require(type(row[key]) is int and row[key] > 0, "Missing positive process control")
        require(row["applicationCount"] == 1 and row["app"] == rows[0]["app"]
                and row["window"] == rows[0]["window"], "Changed application owner")
        require(row["phase"] == phase and row["source"] == expected[page], "Changed active source")

def inspect_editor(rows, index, data, *, cold):
    names = [row["tab"] for row in rows if "tab" in row and row["tab"] in PAGES]
    expected = [PAGES[0]] if cold else list(PAGES)
    require(sorted(names) == sorted(expected) and editor_ready(rows, PAGES[index], data[index]),
            "Unexpected tabs, active source or dirty status")


def inspect_dialog(rows):
    labels = [(kind, name) for kind, name, _ in rows]
    for expected in (("dialog", "Exit"), ("button", "Exit"), ("button", "Cancel")):
        require(labels.count(expected) == 1, "Missing or ambiguous exit control")
