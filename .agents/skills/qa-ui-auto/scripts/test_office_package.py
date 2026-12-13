import zipfile
import pytest
from pathlib import Path

from qa_ui_auto.office_package import check_package
from qa_ui_auto.steps import StepError


@pytest.mark.parametrize("index", ["0", "1", "-1", "2"])
def test_replacement_must_reach_the_target_cell(tmp_path, index):
    file = tmp_path / "copy.xlsx"
    ns = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    sheet = "xl/worksheets/sheet1.xml"
    with zipfile.ZipFile(file, "w") as out:
        out.writestr("xl/sharedStrings.xml", f'<sst xmlns="{ns}"><si><t>Keyboard</t></si>'
                     '<si><r><t>键</t></r><r><t>盘</t></r></si></sst>')
        out.writestr(sheet, f'<worksheet xmlns="{ns}"><sheetData><row r="2">'
                     f'<c r="A2" t="s"><v>{index}</v></c></row></sheetData></worksheet>')
    check = {"part": sheet, "cell": "A2", "text": "键盘"}
    args = {"shared_string_cells": [check]}
    if index == "1":
        assert check_package(file, file, args) == [check]
    else:
        with pytest.raises(StepError, match="A2"):
            check_package(file, file, args)


def _write_pptx(path: Path, *, order=("rId2", "rId1"), hidden_slides=frozenset(), notes=None):
    notes = notes or {"slide1": "Original note", "slide2": "Duplicated note"}
    with zipfile.ZipFile(path, "w") as zf:
        zf.writestr(
            "_rels/.rels",
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/>'
            "</Relationships>",
        )
        sld_ids = "".join(
            f'<p:sldId id="{256 + idx}" r:id="{rid}"/>' for idx, rid in enumerate(order)
        )
        zf.writestr(
            "ppt/presentation.xml",
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" '
            'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
            f"<p:sldIdLst>{sld_ids}</p:sldIdLst></p:presentation>",
        )
        zf.writestr(
            "ppt/_rels/presentation.xml.rels",
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/>'
            '<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="/ppt/slides/slide2.xml"/>'
            "</Relationships>",
        )
        zf.writestr("ppt/media/image1.png", b"\x89PNG\r\n\x1a\nfake")
        for idx, name in enumerate(("slide1", "slide2"), 1):
            show_attr = ' show="0"' if name in hidden_slides else ""
            zf.writestr(
                f"ppt/slides/{name}.xml",
                '<?xml version="1.0" encoding="UTF-8"?>'
                f'<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" '
                f'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"{show_attr}>'
                "<p:cSld><p:spTree>"
                f"<p:sp><p:txBody><a:p><a:r><a:t>Caption {idx}</a:t></a:r></a:p></p:txBody></p:sp>"
                "<p:grpSp><p:pic/></p:grpSp>"
                "</p:spTree></p:cSld></p:sld>",
            )
            rel_target = f"../notesSlides/notesSlide{idx}.xml" if idx == 2 else f"/ppt/notesSlides/notesSlide{idx}.xml"
            zf.writestr(
                f"ppt/slides/_rels/{name}.xml.rels",
                '<?xml version="1.0" encoding="UTF-8"?>'
                '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                f'<Relationship Id="rIdN" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide" Target="{rel_target}"/>'
                "</Relationships>",
            )
            zf.writestr(
                f"ppt/notesSlides/notesSlide{idx}.xml",
                '<?xml version="1.0" encoding="UTF-8"?>'
                '<p:notes xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" '
                'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">'
                f"<p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>{notes[name]}</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:notes>",
            )


def test_check_package_resolves_reordered_slides_by_opc_relationships(tmp_path):
    reference = tmp_path / "ref.pptx"
    saved = tmp_path / "saved.pptx"
    _write_pptx(reference, order=("rId1", "rId2"))
    _write_pptx(saved, order=("rId2", "rId1"), hidden_slides={"slide2"})

    observed = check_package(
        saved,
        reference,
        {
            "file": "saved.pptx",
            "preserve_parts": ["ppt/media/image1.png"],
            "slide_count": 2,
            "slides": [
                {
                    "index": 1,
                    "hidden": True,
                    "notes": ["Duplicated note"],
                    "xml": [{"xpath": ".//p:sp/p:txBody/a:p/a:r/a:t", "values": ["Caption 2"]}],
                    "node_counts": [{"xpath": ".//p:pic", "count": 1}, {"xpath": ".//p:grpSp", "count": 1}],
                },
                {
                    "index": 2,
                    "hidden": False,
                    "notes": ["Original note"],
                },
            ],
        },
    )
    assert observed[1]["slide_count"] == 2
    assert observed[1]["order"] == ["ppt/slides/slide2.xml", "ppt/slides/slide1.xml"]
    assert observed[2]["part"] == "ppt/slides/slide2.xml"
    assert observed[2]["hidden"] is True
    assert observed[3]["part"] == "ppt/slides/slide1.xml"
    assert observed[3]["hidden"] is False


def test_check_package_rejects_wrong_slide_visibility_or_notes(tmp_path):
    reference = tmp_path / "ref.pptx"
    saved = tmp_path / "saved.pptx"
    _write_pptx(reference, order=("rId1", "rId2"))
    _write_pptx(saved, order=("rId2", "rId1"), hidden_slides={"slide1"})

    with pytest.raises(StepError, match=r"Slide 1 \(ppt/slides/slide2\.xml\) @show"):
        check_package(saved, reference, {"file": "saved.pptx", "slides": [{"index": 1, "hidden": True}]})

    with pytest.raises(StepError, match=r"Slide 2 \(ppt/slides/slide1\.xml\) @show"):
        check_package(saved, reference, {"file": "saved.pptx", "slides": [{"index": 2, "hidden": False}]})

    with pytest.raises(StepError, match=r"Slide 1 \(ppt/slides/slide2\.xml\) notes"):
        check_package(saved, reference, {"file": "saved.pptx", "slides": [{"index": 1, "notes": ["Original note"]}]})


def test_top_level_picture_order_includes_groups_and_ignores_metadata():
    from qa_ui_auto.fixtures.file_open_files import TAOFFICE_ASSETS

    source = TAOFFICE_ASSETS / "54542_cropped_bitmap.pptx"
    order = ["6", "5", "7", "8", "9", "10", "11", "12", "4"]
    args = {"slides": [{"index": 1, "object_order": order}]}
    assert check_package(source, source, args)[0]["object_order"] == order

    # Keep the picture order the same while moving the last picture above the group.
    args["slides"][0]["object_order"] = [*order[:-2], "4", "12"]
    with pytest.raises(StepError, match="object order"):
        check_package(source, source, args)
