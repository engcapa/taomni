"""Case-local observation of one Browser stub log per real app document."""
from __future__ import annotations

from urllib.parse import urlsplit

from .deadline import BudgetedPage
from .steps import StepError

SNAPSHOT = """() => ({epoch: performance.timeOrigin,
  requests: window.__taomniBrowserQa?.requests ?? null})"""


def origin(url):
    parts = urlsplit(url)
    return parts.scheme, parts.hostname, parts.port


def identity(resource):
    # BudgetedPage wraps each property access afresh. Use the underlying
    # reference only for identity, retaining the wrapper for actual calls.
    return resource._target if isinstance(resource, BudgetedPage) else resource


class History:
    def __init__(self, ctx):
        self.context = ctx.page.context
        self.origin = origin(ctx.cfg["app"]["base_url"])
        self.documents = {}

    def capture(self, page):
        if page.is_closed() or origin(page.url) != self.origin:
            return
        raw = page.evaluate(SNAPSHOT)
        if not isinstance(raw, dict) or not isinstance(raw.get("epoch"), (float, int)):
            raise StepError("Malformed browser request projection")
        key = (identity(page), raw["epoch"])
        requests = raw.get("requests")
        if requests is None and key not in self.documents:
            # A shell that has not mounted a browser yet has no projection.
            return
        if not isinstance(requests, list) or any(
                not isinstance(entry, dict) or not isinstance(entry.get("url"), str)
                or not isinstance(entry.get("ts"), (int, float)) for entry in requests):
            raise StepError("Browser request projection is malformed")
        # The producer evicts older entries after the 256th observation.
        # Exact counts cannot be proven at that boundary.
        if len(requests) >= 256:
            raise StepError("Browser request projection reached capacity")
        previous = self.documents.get(key, [])
        if requests[:len(previous)] != previous:
            raise StepError("Browser request projection was rewritten")
        self.documents[key] = requests

    def read(self, ctx):
        if identity(ctx.page.context) is not identity(self.context):
            raise StepError("Browser request observation cannot cross a case context")
        for page in self.context.pages:
            self.capture(ctx.page if page is identity(ctx.page) else page)
        if not self.documents:
            raise StepError("No browser request observation is available")
        return [{"url": item["url"]} for log in self.documents.values() for item in log]


def observe(ctx):
    history = getattr(ctx, "_browser_request_history", None)
    if history is None:
        ctx._browser_request_history = history = History(ctx)
    return history.read(ctx)


def capture_before_close(ctx):
    history = getattr(ctx, "_browser_request_history", None)
    if history is not None:
        history.capture(ctx.page)
