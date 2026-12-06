"""Provide the real QA workbook and its corresponding browser RPC fixture."""
import hashlib
from io import BytesIO
import json
from zipfile import ZipFile


def fixtures(assets, values, forecast=False):
    name = "forecast.xlsx" if forecast else "quarterly.xlsx"
    data = (assets / name).read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    totals = [
        (0, 0, "Product"), (0, 1, "Q4"), (0, 2, "Q5"), (1, 0, "Keyboard"),
        (1, 1, "12"), (1, 2, "24", "B2*2"), (2, 0, "Monitor"), (2, 1, "8"),
        (2, 2, "16", "B3*2"), (34, 1, "Next page"), (34, 12, "Beyond L"),
    ]
    inventory = [
        (0, 0, "Region"), (0, 1, "Available"), (1, 0, "上海"), (1, 1, "TRUE"),
        (1, 2, "2026-11-27 00:00:00"),
    ]

    if forecast:
        inventory.extend([(1, 3, "40", "SUM(Totals!C2:C3)"), (1, 4, "Ready", 'IF(D2>40,"Review","Ready")')])

    def sheet(rows, columns, items):
        cells = []
        for row, column, value, *formula in items:
            cell = {"row": row, "column": column, "value": value}
            if items is totals and row == 0:
                cell["tableMetadata"] = True
            elif formula:
                cell["formula"] = formula[0]
            else:
                cell["editType"] = "number" if value.isdigit() else "text"
            cells.append(cell)
        return {"rows": rows, "columns": columns, "cells": cells}

    values["taoffice_workbook_sha"] = digest
    values["taoffice_workbook_model"] = json.dumps({
        "hash": digest, "sheets": {"Totals": sheet(35, 13, totals), "Inventory": sheet(2, 5 if forecast else 3, inventory)},
    }, ensure_ascii=False)
    return {name: data, "broken.xlsx": b"This is not an Excel workbook."}


def recovery_fixture(assets, values):
    """Retain the quarterly formulas in a workbook eligible for in-place saves."""
    output = BytesIO()
    omitted = {"xl/tables/table1.xml", "xl/worksheets/_rels/sheet1.xml.rels"}
    with ZipFile(assets / "quarterly.xlsx") as source, ZipFile(output, "w") as target:
        for part in source.infolist():
            name = part.filename
            if name in omitted:
                continue
            data = source.read(part)
            if name == "xl/worksheets/sheet1.xml":
                data = data.replace(b'<tableParts count="1"><tablePart r:id="rId1"/></tableParts>', b'')
            elif name == "[Content_Types].xml":
                data = data.replace(
                    b'<Override PartName="/xl/tables/table1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"/>',
                    b'',
                )
            target.writestr(part, data)
    workbook = output.getvalue()
    values["taoffice_workbook_sha"] = hashlib.sha256(workbook).hexdigest()
    return {"quarterly.xlsx": workbook}


def legacy_fixtures(assets, values):
    files = {"broken-legacy.xlsb": b"This file is not an XLSB workbook."}
    models = []
    for format in ("xls", "xlsb", "ods"):
        name = f"legacy-orders.{format}"
        data = (assets / name).read_bytes()
        digest = hashlib.sha256(data).hexdigest()
        files[name] = data
        values[f"taoffice_{format}_sha"] = digest
        orders = [
            (0, 0, "Item"), (0, 1, "Units"), (0, 2, "Amount"),
            (1, 0, "Pencils"), (1, 1, "7"), (1, 2, "21"),
            (2, 0, "Notebook"), (2, 1, "5"), (2, 2, "15"), (34, 12, "Far corner"),
        ]
        sheets = {
            "Orders": {"rows": 35, "columns": 13, "cells": [
                {"row": row, "column": column, "value": value} for row, column, value in orders
            ]},
            "Stock": {"rows": 2, "columns": 2, "cells": [
                {"row": row, "column": column, "value": value}
                for row, column, value in ((0, 0, "Warehouse"), (0, 1, "In stock"), (1, 0, "上海"), (1, 1, "TRUE"))
            ]},
        }
        if format != "xlsb":
            sheets["Orders"]["cells"][5]["formula"] = "B2*3" if format == "xls" else "[.B2]*3"
        models.append({"hash": digest, "format": format, "sheets": sheets})
    values["taoffice_workbook_model"] = json.dumps(models, ensure_ascii=False)
    return files


def macro_fixture(assets, values):
    name = "macro-workbook.xlsm"
    data = (assets / name).read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    values["taoffice_macro_excel_sha"] = digest
    values["taoffice_workbook_model"] = json.dumps({
        "hash": digest,
        "sheets": {
            "Sheet1": {"rows": 1, "columns": 1, "cells": [
                {"row": 0, "column": 0, "value": "This is a macro workbook"},
            ]},
            "Sheet2": {"rows": 1, "columns": 1, "cells": []},
            "Sheet3": {"rows": 1, "columns": 1, "cells": []},
        },
    })
    return {name: data}
