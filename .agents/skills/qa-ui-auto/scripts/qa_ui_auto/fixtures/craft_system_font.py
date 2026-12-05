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


def sample(assets, app, family):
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
        for face, label in [(family, "本机字体 Installed family"), (MISSING, " Missing control")]:
            run = ET.SubElement(paragraph, ns+"r")
            props = ET.SubElement(run, ns+"rPr")
            if word:
                ET.SubElement(props, W+"rFonts", {W+name: face for name in ("ascii", "hAnsi", "eastAsia")})
            else:
                for name in ("latin", "ea"):
                    ET.SubElement(props, A+name, {"typeface": face})
            ET.SubElement(run, ns+"t").text = label
        for name in source.namelist():
            dest.writestr(name, ET.tostring(xml, encoding="utf-8") if name == part else source.read(name))
    return output.getvalue()
