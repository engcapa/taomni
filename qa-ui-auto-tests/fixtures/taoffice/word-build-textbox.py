"""Add anchored Word text boxes to the planning document fixture."""

from pathlib import Path
from zipfile import ZipFile


HERE = Path(__file__).resolve().parent
EMU_PER_POINT = 12700


def body(text):
    return (
        "<w:txbxContent><w:p><w:r><w:t>" + text +
        "</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t xml:space='preserve'> note</w:t></w:r></w:p></w:txbxContent>"
    )


def drawing(text, identifier, left, top, width, height):
    x, y, cx, cy = (n * EMU_PER_POINT for n in (left, top, width, height))
    return f"""
<w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="251659264"
 behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">
 <wp:simplePos x="0" y="0"/>
 <wp:positionH relativeFrom="page"><wp:posOffset>{x}</wp:posOffset></wp:positionH>
 <wp:positionV relativeFrom="page"><wp:posOffset>{y}</wp:posOffset></wp:positionV>
 <wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/>
 <wp:wrapNone/><wp:docPr id="{identifier}" name="{text}"/><wp:cNvGraphicFramePr/>
 <a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
  <a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape">
   <wps:wsp><wps:cNvSpPr txBox="1"/>
    <wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>
     <a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/>
     <a:ln w="12700"><a:solidFill><a:srgbClr val="59769C"/></a:solidFill></a:ln>
    </wps:spPr><wps:txbx>{body(text)}</wps:txbx>
    <wps:bodyPr lIns="91440" tIns="45720" rIns="91440" bIns="45720"><a:noAutofit/></wps:bodyPr>
   </wps:wsp>
  </a:graphicData>
 </a:graphic>
</wp:anchor></w:drawing>
"""


def vml(text, identifier, left, top, width, height):
    geometry = (
        f"position:absolute;margin-left:{left}pt;margin-top:{top}pt;width:{width}pt;height:{height}pt;"
        "mso-position-horizontal-relative:page;mso-position-vertical-relative:page"
    )
    return f"""
<w:pict><v:shape id="TaOfficeTextBox{identifier}" coordsize="21600,21600"
 style="{geometry}" strokecolor="#59769C" filled="f" path="m,l21600,0,21600,21600,0,21600xe">
 <v:textbox inset="7.2pt,3.6pt,7.2pt,3.6pt">{body(text)}</v:textbox>
</v:shape></w:pict>
"""


def box(text, identifier, left, top, width, height):
    geometry = (text, identifier, left, top, width, height)
    return (
        '<w:p><w:r><mc:AlternateContent><mc:Choice Requires="wps">' + drawing(*geometry) +
        "</mc:Choice><mc:Fallback>" + vml(*geometry) + "</mc:Fallback></mc:AlternateContent></w:r></w:p>"
    )


def build():
    replacements = {
        "word/document.xml": (
            '<w:p><w:r><w:br w:type="page"/></w:r></w:p>',
            box("Body textbox", 41, 144, 340, 205, 53) + box("Separate textbox", 42, 144, 430, 205, 53),
        ),
        "word/header1.xml": ("</w:hdr>", box("Header textbox", 43, 315, 22, 176, 36)),
    }
    with ZipFile(HERE / "planning-notes.docx") as before, ZipFile(HERE / "planning-textboxes.docx", "w") as output:
        for member in before.infolist():
            data = before.read(member)
            if member.filename in replacements:
                marker, insertion = replacements[member.filename]
                document = data.decode("utf-8")
                if document.count(marker) != 1:
                    raise ValueError(f"Missing insertion marker in {member.filename}")
                data = document.replace(marker, insertion + marker).encode("utf-8")
            output.writestr(member, data)


if __name__ == "__main__":
    build()
