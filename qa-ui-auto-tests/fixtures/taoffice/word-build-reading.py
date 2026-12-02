"""Generate the Word reading pagination contract fixture."""

from io import BytesIO
from pathlib import Path
import sys
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

from docx import Document
from docx.enum.section import WD_SECTION_START
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from docx.shared import Inches, Pt


def add_field(paragraph, instruction):
    field = OxmlElement("w:fldSimple")
    field.set(qn("w:instr"), instruction)
    field.append(paragraph.add_run("99")._r)
    paragraph._p.append(field)


document = Document()
style = document.styles["Normal"]
style.font.name = "Calibri"
style.font.size = Pt(12)
style.paragraph_format.line_spacing = Pt(24)
style.paragraph_format.space_before = Pt(0)
style.paragraph_format.space_after = Pt(0)
properties = document.core_properties
properties.author = "Taomni QA"
properties.title = "Supplier review and delivery"

section = document.sections[0]
section.page_width = Inches(7)
section.page_height = Inches(7)
section.left_margin = section.right_margin = Inches(1)
section.top_margin = section.bottom_margin = Inches(1)
section.header.paragraphs[0].text = "Supplier review contract"
footer = section.footer.paragraphs[0]
footer.add_run("Page ")
add_field(footer, "PAGE")
footer.add_run(" of ")
add_field(footer, "NUMPAGES")
document.add_paragraph("Approval scope").runs[0].bold = True

scope = document.add_paragraph()
for line in range(1, 20):
    if line > 1:
        scope.add_run().add_break()
    scope.add_run(f"Scope {line:02d} ").bold = True
    scope.add_run("Validate the terms with the procurement team.")

document.add_section(WD_SECTION_START.CONTINUOUS)
document.add_paragraph("Continuous review follows the scope.")
wrap = "A delivery schedule includes dates, quantities, the carrier, and return conditions. "
document.add_paragraph(wrap * 4 + "End of review.")
document.add_page_break()
document.add_paragraph("Explicit break starts dispatch.")

document.add_section(WD_SECTION_START.ODD_PAGE)
document.add_paragraph("Odd section starts on the next odd page.")
document.add_section(WD_SECTION_START.EVEN_PAGE)
document.add_paragraph("Even section follows the review.")

appendix = document.add_section(WD_SECTION_START.NEW_PAGE)
page_num = OxmlElement("w:pgNumType")
page_num.set(qn("w:start"), "9")
appendix._sectPr.insert_element_before(page_num, "w:cols", "w:titlePg", "w:docGrid")
document.add_paragraph("Appendix starts a new sequence.")

output = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).with_name("planning-reading.docx")
original = BytesIO()
document.save(original)
with ZipFile(original) as before, ZipFile(output, "w") as after:
    for name in before.namelist():
        after.writestr(ZipInfo(name), before.read(name), compress_type=ZIP_DEFLATED)
