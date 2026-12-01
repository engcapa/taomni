"""Generate the continuous two-section Word layout fixture."""
from pathlib import Path
import sys

from docx import Document
from docx.enum.section import WD_SECTION_START
from docx.shared import Inches, Pt


document = Document()
normal = document.styles["Normal"]
normal.font.name = "Carlito"
normal.font.size = Pt(11)
first = document.sections[0]
first.page_width, first.page_height = Inches(7), Inches(8)
first.left_margin = first.right_margin = Inches(1)
first.top_margin = first.bottom_margin = Inches(1)
first.header.paragraphs[0].text = "Quarterly planning"

document.add_heading("Section A: Project scope", level=1)
document.add_paragraph("The scope remains on a portrait page.")
document.add_section(WD_SECTION_START.CONTINUOUS)
document.add_heading("Section B: Work schedule", level=1)
document.add_paragraph("The schedule may use a landscape page.")
table = document.add_table(rows=2, cols=2)
for row, values in zip(table.rows, [("Task", "Owner"), ("Planning", "Dana")]):
    for cell, value in zip(row.cells, values):
        cell.text = value

document.save(Path(sys.argv[1]))
