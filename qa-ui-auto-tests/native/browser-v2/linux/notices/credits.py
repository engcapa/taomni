"""Extract review records from the pinned Chromium notices without rendering HTML."""
from __future__ import annotations

from collections import Counter
from dataclasses import dataclass
import hashlib
from html.parser import HTMLParser

from distribution import index_hash, require


# Literal text hints, not SPDX identifiers or evidence of linkage / applicability.
PHRASES = {
    "generalPublicLicense": "gnu general public license",
    "lesserGeneralPublicLicense": "gnu lesser general public license",
    "mozillaPublicLicense": "mozilla public license",
    "patentLicense": "patent license",
}


@dataclass(frozen=True)
class Credit:
    title: str
    text: str

    def entry(self, ordinal: int) -> dict:
        encoded = self.text.encode("utf-8")
        normalized = self.text.casefold()
        return {
            "ordinal": ordinal,
            "title": self.title,
            "textBytes": len(encoded),
            "textSha256": hashlib.sha256(encoded).hexdigest(),
            "mentions": sorted(name for name, phrase in PHRASES.items() if phrase in normalized),
        }


class Credits(HTMLParser):
    """Accept one title and one license pre per Chromium product, in order."""

    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.entries: list[dict] = []
        self.sections: list[str] = []
        self.fields: dict[str, str] | None = None
        self.active = ""
        self.parts: list[str] = []

    def handle_starttag(self, tag: str, attrs):
        require(not self.active, "nested markup in notice text")
        style = dict(attrs).get("class", "")
        if tag == "div":
            if style == "product":
                require(self.fields is None, "nested product")
                self.fields = {}
            elif style == "license":
                require(self.sections[-1:] == ["product"] and list(self.fields or {}) == ["span"],
                        "orphan or out-of-order license")
            else:
                require(self.fields is None, "unexpected product section")
            self.sections.append(style)
        elif tag == "span" and style == "title":
            require(self.sections[-1:] == ["product"] and self.fields == {}, "misplaced title")
            self.active = tag
        elif tag == "pre":
            require(self.sections[-1:] == ["license"] and list(self.fields or {}) == ["span"],
                    "misplaced license text")
            self.active = tag

    def handle_endtag(self, tag: str):
        if self.active:
            require(tag == self.active and self.fields is not None, "truncated notice field")
            value = "".join(self.parts)
            require(value.strip() and "\x00" not in value, "empty or invalid field")
            if tag == "span":
                require(value == value.strip() and value.isprintable(), "invalid product title")
            self.fields[tag] = value
            self.parts.clear()
            self.active = ""
        elif tag == "div":
            require(self.sections, "orphan closing tag")
            section = self.sections.pop()
            if section == "license":
                require("pre" in (self.fields or {}), "missing license text")
            elif section == "product":
                require(self.fields and list(self.fields) == ["span", "pre"], "incomplete product")
                credit = Credit(self.fields["span"], self.fields["pre"])
                self.entries.append(credit.entry(len(self.entries) + 1))
                self.fields = None

    def handle_data(self, data: str):
        if self.active:
            self.parts.append(data)

    def handle_comment(self, data: str):
        require(not self.active, "comment in notice field")

    def finish(self) -> dict:
        self.close()
        require(self.entries and not self.sections and self.fields is None and not self.active,
                "empty or truncated credits")
        titles = Counter(row["title"] for row in self.entries)
        mentions = Counter(key for row in self.entries for key in row["mentions"])
        return {
            "entries": len(self.entries),
            "titles": len(titles),
            "repeated": {key: count for key, count in titles.items() if count > 1},
            "mentions": dict(mentions),
            "entriesSha256": index_hash(self.entries),
            "records": self.entries,
        }


def extract(payload: bytes) -> dict:
    parser = Credits()
    parser.feed(payload.decode("utf-8", errors="strict"))
    return parser.finish()
