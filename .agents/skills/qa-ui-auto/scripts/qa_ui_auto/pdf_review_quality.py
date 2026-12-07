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
