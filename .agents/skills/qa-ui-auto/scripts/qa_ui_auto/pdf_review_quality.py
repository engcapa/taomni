"""Compare page order, rotation and the sticky note in a saved PDF review."""
from pypdf import PasswordType, PdfReader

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


def inspect_draft_form(path):
    """The unencrypted order-form fixture after a draft-recovered Contact edit."""
    reader = PdfReader(path, strict=True)
    if reader.is_encrypted:
        raise StepError("The recovered draft form must stay unencrypted")
    values = {name: str(field.get("/V", "")) for name, field in reader.get_fields().items()}
    if values != {"Contact": "Contact from draft", "Approved": "/Off", "Region": "West"}:
        raise StepError(f"Unexpected draft form values: {values!r}")
    pages = [{"text": page.extract_text().strip(), "rotate": page.rotation} for page in reader.pages]
    if pages != [
        {"text": "Purchase request\nContact\nApproved", "rotate": 0},
        {"text": "Delivery details\nDelivery region", "rotate": 0},
    ]:
        raise StepError(f"The recovered draft changed the original pages: {pages!r}")
    return {"fields": values, "pages": pages}


def inspect_filled_form(path):
    """The order-form fixture after filling Contact, Approved and Region on the canvas."""
    reader = PdfReader(path, strict=True)
    if reader.is_encrypted:
        raise StepError("The filled form copy must stay unencrypted")
    values = {name: str(field.get("/V", "")) for name, field in reader.get_fields().items()}
    if values != {"Contact": "Avery", "Approved": "/Yes", "Region": "North"}:
        raise StepError(f"Unexpected filled form values: {values!r}")
    pages = [{"text": page.extract_text().strip(), "rotate": page.rotation} for page in reader.pages]
    if pages != [
        {"text": "Purchase request\nContact\nApproved", "rotate": 0},
        {"text": "Delivery details\nDelivery region", "rotate": 0},
    ]:
        raise StepError(f"The filled form changed the original pages: {pages!r}")
    return {"fields": values, "pages": pages}


def inspect_markup(path, expected_subtypes):
    """Text-markup annotations on the report fixture's second page."""
    reader = PdfReader(path, strict=True)
    observed = []
    for page in reader.pages:
        subtypes = []
        for ref in page.get("/Annots", []):
            annotation = ref.get_object()
            subtypes.append(str(annotation.get("/Subtype", "")))
        observed.append(sorted(subtypes))
    expected = [[], sorted(expected_subtypes)]
    if observed != expected:
        raise StepError(f"PDF text markup expected {expected!r}, observed {observed!r}")
    quads = []
    for ref in reader.pages[1].get("/Annots", []):
        annotation = ref.get_object()
        points = annotation.get("/QuadPoints")
        quads.append(len(points) if points is not None else 0)
    if any(count < 16 or count % 8 for count in quads):
        raise StepError(f"Each two-line mark must carry at least two complete quads: {quads!r}")
    return {"annotations": observed, "quadPoints": quads}


def inspect_redacted_review(path):
    """The encrypted redaction-review fixture after applying redactions and saving."""
    reader = PdfReader(path, strict=True)
    if not reader.is_encrypted:
        raise StepError("The redacted review must stay encrypted")
    if reader.decrypt("qa-review-open") != PasswordType.USER_PASSWORD:
        raise StepError("The original review password must still open the rewritten PDF")
    texts = [page.extract_text() for page in reader.pages]
    if any("REVIEW-SENSITIVE-TEXT-4C81" in text for text in texts):
        raise StepError(f"The sensitive text survived redaction: {texts!r}")
    if "Keep this appointment" not in texts[0] or "Keep this second page" not in texts[1]:
        raise StepError(f"Redaction changed the retained page text: {texts!r}")
    values = {name: str(field.get("/V", "")) for name, field in reader.get_fields().items()}
    if values != {"ReviewContact": "Confirmed reviewer"}:
        raise StepError(f"Unexpected review form values after redaction save: {values!r}")
    return {"fields": values, "pages": [text.strip() for text in texts]}


def inspect_split_part(path):
    """Page one of the order-form fixture as its own split file."""
    reader = PdfReader(path, strict=True)
    texts = [page.extract_text().strip() for page in reader.pages]
    if texts != ["Purchase request\nContact\nApproved"]:
        raise StepError(f"The split part must hold only page one: {texts!r}")
    values = {name: str(field.get("/V", "")) for name, field in (reader.get_fields() or {}).items()}
    if values.get("Contact") != "Rowan":
        raise StepError(f"The split part lost the Contact field value: {values!r}")
    return {"pages": texts, "fields": values}


def inspect_extracted_part(path):
    """Page two of the order-form fixture as its own extracted file."""
    reader = PdfReader(path, strict=True)
    texts = [page.extract_text().strip() for page in reader.pages]
    if texts != ["Delivery details\nDelivery region"]:
        raise StepError(f"The extracted part must hold only page two: {texts!r}")
    return {"pages": texts}


def inspect_form(path, contact, *, protected):
    reader = PdfReader(path, strict=True)
    if reader.is_encrypted != protected:
        raise StepError("The saved form changed its encryption state")
    protection = {}
    if protected:
        if reader.decrypt("invalid-password") != PasswordType.NOT_DECRYPTED:
            raise StepError("The saved form accepted the wrong password")
        if reader.decrypt("open-order") != PasswordType.USER_PASSWORD:
            raise StepError("The original form password must still open a restricted session")
        # The fixture grants form filling and restricts general edits and page assembly.
        permissions = int(reader.user_access_permissions)
        if permissions != 4294964164:
            raise StepError(f"The saved form changed the fixture permissions to {permissions}")
        encryption = reader.trailer["/Encrypt"]
        if (encryption["/V"], encryption["/R"], encryption["/CF"]["/StdCF"]["/CFM"]) != (4, 4, "/AESV2"):
            raise StepError("The saved form changed its AES-128 protection")
        protection = {"permissions": permissions, "encryption": "AES-128"}
    values = {name: str(field.get("/V", "")) for name, field in reader.get_fields().items()}
    if values != {"Contact": contact, "Approved": "/Off" if protected else "/Yes", "Region": "West"}:
        raise StepError(f"Unexpected saved form values: {values!r}")
    pages = [{"text": page.extract_text().strip(), "rotate": page.rotation} for page in reader.pages]
    if pages != [
        {"text": "Purchase request\nContact\nApproved", "rotate": 0},
        {"text": "Delivery details\nDelivery region", "rotate": 0},
    ]:
        raise StepError(f"The saved form changed the original pages: {pages!r}")
    return {**protection, "fields": values, "pages": pages}
