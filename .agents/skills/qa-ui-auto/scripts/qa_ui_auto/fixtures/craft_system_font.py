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
