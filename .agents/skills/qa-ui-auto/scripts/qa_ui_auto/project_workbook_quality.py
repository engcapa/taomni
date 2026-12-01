"""Read the release shift plan workbook independently of the product codec."""
from base64 import b64decode
from datetime import date
import hashlib
from math import isclose
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from .steps import StepError


def require(condition, message):
    if not condition:
        raise StepError(message)


def inspect_project_workbook(path):
    epoch = date(1899, 12, 30)
    first_day = (date(2026, 12, 1) - epoch).days
    review_day = (date(2026, 12, 3) - epoch).days
    with ZipFile(path) as archive:
        require(archive.testzip() is None, "Project workbook is damaged")
        workbook = ET.fromstring(archive.read("xl/workbook.xml"))
        relationships = ET.fromstring(archive.read("xl/_rels/workbook.xml.rels"))
        targets = {part.get("Id"): part.get("Target") for part in relationships}
        sheets = {}
        sheet_states = {}
        for sheet in workbook.findall("./{*}sheets/{*}sheet"):
            name = sheet.get("name")
            relation = sheet.get("{http://schemas.openxmlformats.org/officeDocument/2006/relationships}id")
            sheets[name] = ET.fromstring(archive.read("xl/" + targets[relation]))
            sheet_states[name] = sheet.get("state", "visible")
    require(sheet_states == {
        "Tasks": "visible", "Gantt": "visible", "Dependencies": "visible", "Instructions": "visible",
        "Project data": "hidden", "Work intervals": "hidden", "Schedule": "hidden",
    }, "Project workbook lost the editable sheets or scheduling data")
    require(workbook.find("{*}calcPr").get("calcMode") == "auto", "Project workbook must recalculate after edits")

    def cells(name):
        return {cell.get("r"): cell for cell in sheets[name].findall("./{*}sheetData/{*}row/{*}c")}

    def value(cell):
        return cell.findtext("{*}v", cell.findtext("./{*}is/{*}t", ""))

    tasks = cells("Tasks")
    for row, uid, name, hours in ((2, "1", "Stage the release", "8"),
                                   (3, "2", "Release review", "4"),
                                   (4, "3", "Send release notes", "2")):
        require([value(tasks[f"{col}{row}"]) for col in "ABC"] == [uid, name, hours], f"Wrong task inputs in row {row}")
        require(all(tasks[f"{col}{row}"].find("{*}f") is None for col in "BCDE"), f"Task inputs in row {row} must be editable")
        require(all("Schedule!" in tasks[f"{col}{row}"].findtext("{*}f", "") for col in "FGH"), f"Wrong schedule references in row {row}")
    start, finish = [float(value(tasks[cell])) for cell in ("F3", "G3")]
    require(isclose(start, review_day + 8 / 24, abs_tol=1e-9, rel_tol=0)
            and isclose(finish, review_day + 12 / 24, abs_tol=1e-9, rel_tol=0),
            "The cached schedule lost the project holiday")

    dependencies = cells("Dependencies")
    require([value(dependencies[f"{col}4"]) for col in "ABCDE"] == ["2", "1", "FS", "0", "Work hours"],
            "Project workbook changed the editable predecessor")
    gantt = cells("Gantt")
    require([value(gantt["B4"]), value(gantt["C4"])] == [value(tasks["F3"]), value(tasks["G3"])]
            and "Tasks!F3" in gantt["B4"].findtext("{*}f", "") and "Tasks!G3" in gantt["C4"].findtext("{*}f", ""),
            "The Gantt row must follow the scheduled dates")
    rules = sheets["Gantt"].findall("{*}conditionalFormatting")
    require(len(rules) == 2 and all(rule.get("sqref", "").startswith("D3:")
                                    and "$B3" in rule.findtext(".//{*}formula", "")
                                    and "$C3" in rule.findtext(".//{*}formula", "") for rule in rules),
            "The Gantt sheet lost its duration or milestone rule")

    intervals = [int(value(cell)) for key, cell in cells("Work intervals").items() if key.startswith("B") and key != "B1"]
    days = {begin // 86_400_000 for begin in intervals}
    require({first_day, review_day}.issubset(days) and first_day + 1 not in days, "Working intervals include the maintenance day")
    baseline = list(cells("Project data").values())
    require(value(baseline[0]) == "TaOffice Project XLSX 1", "The workbook lost the round-trip format marker")
    saved = b"".join(b64decode(value(cell), validate=True) for cell in baseline[1:])
    source = Path("qa-ui-auto-tests/fixtures/taoffice/shift-plan.mppx").read_bytes()
    require(saved.replace(b"\r\n", b"\n") == source.replace(b"\r\n", b"\n"),
            "The embedded baseline differs from the original project")
    return {"taskCount": 3, "predecessor": [1, 2], "successorStart": start, "successorFinish": finish,
            "workingIntervals": len(intervals), "ganttRules": len(rules), "embeddedProjectSha256": hashlib.sha256(saved).hexdigest()}
