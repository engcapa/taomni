"""Generate a Word document with odd and even section starts, decorations, and page number restarts."""

from io import BytesIO
from pathlib import Path
import runpy
import sys
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

from docx import Document
from docx.enum.section import WD_ORIENT, WD_SECTION_START
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from docx.shared import Inches, Pt


here = Path(__file__).resolve().parent
header_box = runpy.run_path(str(here / "word-build-textbox.py"))["box"]
output = Path(sys.argv[1]) if len(sys.argv) == 2 else here / "planning-parity.docx"

document = Document()
normal = document.styles["Normal"]
normal.font.name = "Carlito"
normal.font.size = Pt(11)

sections = [
    (WD_SECTION_START.NEW_PAGE, False, "A", "scope", "Scope and assumptions."),
    (WD_SECTION_START.ODD_PAGE, True, "B", "work", "Work and schedule."),
    (WD_SECTION_START.EVEN_PAGE, True, "C", "review", "Review and decision."),
    (WD_SECTION_START.EVEN_PAGE, False, "D", "release", "Release and handover."),
]

for index, (start, landscape, name, title, description) in enumerate(sections):
    section = document.add_section(start) if index else document.sections[0]
    section.start_type = start
    section.orientation = WD_ORIENT.LANDSCAPE if landscape else WD_ORIENT.PORTRAIT
    section.page_width, section.page_height = (Inches(8), Inches(7)) if landscape else (Inches(7), Inches(8))
    section.left_margin = section.right_margin = Inches(1)
    section.top_margin = section.bottom_margin = Inches(1)
    section.header.is_linked_to_previous = section.footer.is_linked_to_previous = False
    section.header.paragraphs[0].text = f"{name} planning header"
    section.footer.paragraphs[0].text = f"{name} planning footer"
    document.add_heading(f"Section {name} {title}", level=1)
    document.add_paragraph(description)

document.settings.odd_and_even_pages_header_footer = True
review = document.sections[2]
review.even_page_header.is_linked_to_previous = review.even_page_footer.is_linked_to_previous = False
review.even_page_header.paragraphs[0].text = "C planning header on even pages"
review.even_page_footer.paragraphs[0].text = "C planning footer on even pages"
release = document.sections[3]
release.different_first_page_header_footer = True
release.first_page_header.is_linked_to_previous = release.first_page_footer.is_linked_to_previous = False
release.first_page_header.paragraphs[0].text = "D planning header on the first page"
release.first_page_footer.paragraphs[0].text = "D planning footer on the first page"

def page_numbers(section, format, start=None):
    numbering = OxmlElement("w:pgNumType")
    numbering.set(qn("w:fmt"), format)
    if start is not None:
        numbering.set(qn("w:start"), str(start))
    section._sectPr.insert_element_before(numbering, "w:cols", "w:titlePg", "w:docGrid")


def append_field_element(run, name, attribute=None, text=None):
    node = OxmlElement("w:" + name)
    if attribute:
        node.set(qn("w:" + name + "Type"), attribute)
    node.text = text
    run._r.append(node)
    return node


def add_page_field(paragraph, name, simple):
    if simple:
        field = OxmlElement("w:fldSimple")
        field.set(qn("w:instr"), f" {name} ")
        field.append(paragraph.add_run("222")._r)
        paragraph._p.append(field)
        return
    append_field_element(paragraph.add_run(), "fldChar", "begin")
    instruction = append_field_element(paragraph.add_run(), "instrText", text=f" {name} \\* MERGEFORMAT ")
    instruction.set(qn("xml:space"), "preserve")
    append_field_element(paragraph.add_run(), "fldChar", "separate")
    paragraph.add_run("111")
    append_field_element(paragraph.add_run(), "fldChar", "end")


first, schedule, review, release = document.sections
page_numbers(first, "lowerRoman", 5)
page_numbers(schedule, "decimal", 8)
page_numbers(review, "decimal")
page_numbers(release, "upperRoman", 8)
for footer, simple in (
    (first.footer, False),
    (schedule.footer, True),
    (review.even_page_footer, False),
    (release.first_page_footer, True),
):
    paragraph = footer.paragraphs[0]
    paragraph.add_run(" Section page ")
    add_page_field(paragraph, "PAGE", simple)
    paragraph.add_run(" of ")
    add_page_field(paragraph, "NUMPAGES", not simple)


boxes = {
    str(document.sections[0].header.part.partname).lstrip("/"): "A",
    str(review.even_page_header.part.partname).lstrip("/"): "C",
}
original = BytesIO()
document.save(original)
with ZipFile(original) as source, ZipFile(output, "w") as archive:
    for name in source.namelist():
        content = source.read(name)
        if name in boxes:
            letter = boxes[name]
            box = header_box(f"{letter} planning", 100 + ord(letter), 300, 18, 176, 36)
            content = content.replace(b"</w:hdr>", box.encode("utf-8") + b"</w:hdr>")
        archive.writestr(ZipInfo(name), content, compress_type=ZIP_DEFLATED)
