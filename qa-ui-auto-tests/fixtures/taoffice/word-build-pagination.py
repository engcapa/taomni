"""Generate the two-section Chinese Word pagination fixture."""
from pathlib import Path
import sys

from docx import Document
from docx.enum.section import WD_SECTION_START
from docx.oxml import OxmlElement
from docx.oxml.ns import qn
from docx.shared import Inches, Pt


def section_page(section):
    section.page_width = Inches(7)
    section.page_height = Inches(8)
    section.left_margin = section.right_margin = Inches(1)
    section.top_margin = section.bottom_margin = Inches(0.85)


def body_fonts(style):
    style.font.name = "Carlito"
    properties = style.element.get_or_add_rPr()
    fonts = properties.rFonts
    if fonts is None:
        fonts = OxmlElement("w:rFonts")
        properties.insert(0, fonts)
    fonts.set(qn("w:eastAsia"), "Noto Sans SC")


document = Document()
properties = document.core_properties
properties.title = "采购审批与交付验收"
properties.author = "Taomni QA"
properties.subject = "Word pagination and bilingual review"
normal = document.styles["Normal"]
body_fonts(normal)
normal.font.size = Pt(11)
normal.paragraph_format.line_spacing = 1.5
normal.paragraph_format.space_after = Pt(10)
normal.paragraph_format.keep_together = True
body_fonts(document.styles["Heading 1"])
section_page(document.sections[0])
document.sections[0].header.paragraphs[0].text = "Taomni QA · 合同分页"
document.add_heading("第一节 · 采购审批", level=1)

clause = "采购订单须列明货物名称、数量、交付日期和付款条件。审批人应核对供货文件与预算，在提交之前注明例外事项。"
for number in range(1, 13):
    paragraph = document.add_paragraph()
    paragraph.add_run(f"采购条款 {number:02} · ").bold = True
    paragraph.add_run(clause * 2)
    paragraph.add_run(" PO-2026")

section_page(document.add_section(WD_SECTION_START.NEW_PAGE))
document.add_heading("第二节 · 交付与验收", level=1)
document.add_paragraph("交付记录由采购人与验收人共同签字。承运人须保留交货凭证和货物包装上的批次编号。")
document.add_paragraph("验收单据应与采购合同一并归档。验收发现差异时，供应商须提交处理意见。")
document.save(Path(sys.argv[1]))
