"""Compare page order, rotation and the sticky note in a saved PDF review."""
from pypdf import PdfReader

from .steps import StepError


def inspect(path, *, reordered):
    pages = []
    for page in PdfReader(path).pages:
        notes = []
        for ref in page.get("/Annots", []):
            annotation = ref.get_object()
            if annotation.get("/Subtype") == "/Text":
                notes.append(str(annotation.get("/Contents", "")))
        pages.append({
            "text": page.extract_text().strip(),
            "rotation": page.rotation % 360,
            "notes": notes,
        })
    expected = [{"text": "Quarterly report", "rotation": 90, "notes": ["Check contract totals"]}]
    if reordered:
        expected.insert(0, {"text": "Revenue by region\nReport notes", "rotation": 0, "notes": []})
    if pages != expected:
        raise StepError(f"PDF review did not retain the expected pages, rotation and note: {pages!r}")
    return {"pages": pages}
