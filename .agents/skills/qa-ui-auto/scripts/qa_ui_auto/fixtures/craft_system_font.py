"""Office documents that reference a real installed CJK family and a missing control family."""
from io import BytesIO
import os
from pathlib import Path
import platform
import subprocess
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZIP_DEFLATED

MISSING = "Taomni QA Absent Family"
W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
A = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
IMPLICIT_TEXT = "中文字体回退测试"


def installed_family():
    candidates = [("simsun.ttc", "新宋体"), ("msyh.ttc", "微软雅黑"),
                  ("msjh.ttc", "微軟正黑體"), ("mingliu.ttc", "新細明體")]
    if platform.system() == "Windows":
        folder = Path(os.environ["WINDIR"]) / "Fonts"
        for filename, family in candidates:
            if (folder / filename).is_file():
                return family
    else:
        listed = subprocess.check_output(["fc-list", "--format", "%{family}\n"], encoding="utf-8")
        families = {family.strip() for line in listed.splitlines() for family in line.split(",")}
        for family in [*(f for _, f in candidates), "Noto Sans CJK SC", "WenQuanYi Micro Hei"]:
            if family in families:
                return family
    raise RuntimeError("The system-font regression requires an installed Chinese font family")


def installed_bold_family():
    if platform.system() == "Windows":
        folder = Path(os.environ["WINDIR"]) / "Fonts"
        for filenames, family in [(('msyh.ttc', 'msyhbd.ttc'), "微软雅黑"),
                                  (('segoeui.ttf', 'segoeuib.ttf'), "Segoe UI")]:
            if all((folder / filename).is_file() for filename in filenames):
                return family
        raise RuntimeError("The system-font regression requires an installed regular and bold face")
    return "Noto Sans CJK SC"


def sample(assets, app, family, bold_family):
    word = app == "wordcraft"
    filename = "planning-notes.docx" if word else "illustrated-review.pptx"
    part = "word/document.xml" if word else "ppt/slides/slide1.xml"
    output = BytesIO()
    with ZipFile(assets / filename) as source, ZipFile(output, "w", ZIP_DEFLATED) as dest:
        xml = ET.fromstring(source.read(part))
        ns = W if word else A
        paragraph = next(p for p in xml.iter(ns+"p") if p.find(ns+"r") is not None)
        for run in paragraph.findall(ns+"r"):
            paragraph.remove(run)
        runs = [(family, "本机字体 Installed family", False), (bold_family, " Bold face", True),
                (MISSING, " Missing control", False)]
        for face, label, bold in runs:
            run = ET.SubElement(paragraph, ns+"r")
            props = ET.SubElement(run, ns+"rPr")
            if word:
                ET.SubElement(props, W+"rFonts", {W+name: face for name in ("ascii", "hAnsi", "eastAsia")})
                if bold:
                    ET.SubElement(props, W+"b")
                    ET.SubElement(props, W+"bCs")
            else:
                for name in ("latin", "ea"):
                    ET.SubElement(props, A+name, {"typeface": face})
                if bold:
                    props.set("b", "1")
            ET.SubElement(run, ns+"t").text = label
        for name in source.namelist():
            dest.writestr(name, ET.tostring(xml, encoding="utf-8") if name == part else source.read(name))
    return output.getvalue()


def excel_sample(family, bold_family):
    """Minimal XLSX referencing an installed CJK family, an installed bold family, and a missing control."""
    from xml.sax.saxutils import escape
    f_reg, f_bold, f_miss = escape(family), escape(bold_family), escape(MISSING)
    parts = {
        "[Content_Types].xml": (
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/>'
            '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
            '<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
            '<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>'
            '<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>'
            '</Types>'
        ),
        "_rels/.rels": (
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>'
            '</Relationships>'
        ),
        "xl/workbook.xml": (
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
            'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
            '<sheets><sheet name="Fonts" sheetId="1" r:id="rId1"/></sheets>'
            '</workbook>'
        ),
        "xl/_rels/workbook.xml.rels": (
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>'
            '<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>'
            '<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>'
            '</Relationships>'
        ),
        "xl/styles.xml": (
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
            f'<fonts count="4">'
            f'<font><sz val="11"/><name val="Calibri"/></font>'
            f'<font><sz val="12"/><name val="{f_reg}"/></font>'
            f'<font><b/><sz val="12"/><name val="{f_bold}"/></font>'
            f'<font><sz val="12"/><name val="{f_miss}"/></font>'
            '</fonts>'
            '<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>'
            '<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>'
            '<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>'
            '<cellXfs count="4">'
            '<xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>'
            '<xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/>'
            '<xf numFmtId="0" fontId="2" fillId="0" borderId="0" xfId="0" applyFont="1"/>'
            '<xf numFmtId="0" fontId="3" fillId="0" borderId="0" xfId="0" applyFont="1"/>'
            '</cellXfs>'
            '</styleSheet>'
        ),
        "xl/sharedStrings.xml": (
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="3" uniqueCount="3">'
            '<si><t>本机字体 Installed family</t></si>'
            '<si><t>粗体样式 Bold face</t></si>'
            '<si><t>Missing control</t></si>'
            '</sst>'
        ),
        "xl/worksheets/sheet1.xml": (
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
            '<cols><col min="1" max="1" width="32" customWidth="1"/></cols>'
            '<sheetData>'
            '<row r="1"><c r="A1" t="s" s="1"><v>0</v></c></row>'
            '<row r="2"><c r="A2" t="s" s="2"><v>1</v></c></row>'
            '<row r="3"><c r="A3" t="s" s="3"><v>2</v></c></row>'
            '</sheetData>'
            '</worksheet>'
        ),
    }
    output = BytesIO()
    with ZipFile(output, "w", ZIP_DEFLATED) as dest:
        for name, xml_text in parts.items():
            dest.writestr(name, xml_text.encode("utf-8"))
    return output.getvalue()


def pdf_sample():
    """Minimal valid PDF referencing an unembedded Adobe-GB1 CJK font and an absent control font."""
    stream = b"BT /F1 18 Tf 48 720 Td <4E2D65875B574F53> Tj /F2 12 Tf 0 -32 Td (Missing control) Tj ET"
    objects = [
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
        b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n",
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R /F2 7 0 R >> >> /Contents 8 0 R >>\nendobj\n",
        b"4 0 obj\n<< /Type /Font /Subtype /Type0 /BaseFont /SimSun /Encoding /UniGB-UTF16-H /DescendantFonts [5 0 R] >>\nendobj\n",
        b"5 0 obj\n<< /Type /Font /Subtype /CIDFontType2 /BaseFont /SimSun /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 2 >> /FontDescriptor 6 0 R /DW 1000 >>\nendobj\n",
        b"6 0 obj\n<< /Type /FontDescriptor /FontName /SimSun /Flags 4 /FontBBox [0 -141 1000 859] /ItalicAngle 0 /Ascent 859 /Descent -141 /CapHeight 684 /StemV 80 >>\nendobj\n",
        b"7 0 obj\n<< /Type /Font /Subtype /TrueType /BaseFont /TaomniQAAbsentFamily /Encoding /WinAnsiEncoding >>\nendobj\n",
        f"8 0 obj\n<< /Length {len(stream)} >>\nstream\n".encode("ascii") + stream + b"\nendstream\nendobj\n",
    ]
    buf = bytearray(b"%PDF-1.4\n")
    offsets = [0]
    for obj in objects:
        offsets.append(len(buf))
        buf.extend(obj)
    xref_pos = len(buf)
    buf.extend(f"xref\n0 {len(offsets)}\n0000000000 65535 f \n".encode("ascii"))
    for off in offsets[1:]:
        buf.extend(f"{off:010d} 00000 n \n".encode("ascii"))
    buf.extend(f"trailer\n<< /Size {len(offsets)} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n".encode("ascii"))
    return bytes(buf)


def implicit_word_sample(assets):
    """Keep the original Calibri theme and let the text inherit its font."""
    output = BytesIO()
    with ZipFile(assets / "planning-notes.docx") as source, ZipFile(output, "w", ZIP_DEFLATED) as dest:
        document = ET.fromstring(source.read("word/document.xml"))
        body = document.find(W + "body")
        for node in list(body):
            if node.tag != W + "sectPr":
                body.remove(node)
        paragraph = ET.Element(W + "p")
        run = ET.SubElement(paragraph, W + "r")
        ET.SubElement(ET.SubElement(run, W + "rPr"), W + "sz", {W + "val": "48"})
        ET.SubElement(run, W + "t").text = IMPLICIT_TEXT
        body.insert(0, paragraph)

        styles = ET.fromstring(source.read("word/styles.xml"))
        for props in styles.iter(W + "rPr"):
            for fonts in props.findall(W + "rFonts"):
                props.remove(fonts)
        theme = ET.fromstring(source.read("word/theme/theme1.xml"))
        for family in theme.iter(A + "fontScheme"):
            for group in family:
                for face in list(group):
                    if face.tag == A + "font":
                        group.remove(face)
                    elif face.tag == A + "ea":
                        face.set("typeface", "")
        parts = {"word/document.xml": document, "word/styles.xml": styles, "word/theme/theme1.xml": theme}
        for name in source.namelist():
            dest.writestr(name, ET.tostring(parts[name], encoding="utf-8") if name in parts else source.read(name))
    return output.getvalue()
