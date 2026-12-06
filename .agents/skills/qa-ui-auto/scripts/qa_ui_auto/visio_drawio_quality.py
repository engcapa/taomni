"""Read TaOffice output independently of the Visio renderer."""
from math import isclose, isfinite
from pathlib import Path
from xml.etree import ElementTree as ET

from .steps import StepError


def close(actual, expected):
    return all(isclose(value, target, abs_tol=0.15) for value, target in zip(actual, expected, strict=True))


def styles(cell):
    return dict(part.split("=", 1) for part in cell.get("style", "").split(";") if "=" in part)


def inspect_visio_drawio(path, kind):
    document = ET.fromstring(Path(path).read_bytes())
    expected = {
        "visio-drawio-all": ["Routing overview", "Delivery details"],
        "visio-drawio-current": ["Delivery details"],
        "visio-drawio-legacy": ["Page-1"],
    }[kind]
    diagrams = document.findall("diagram")
    if document.tag != "mxfile" or [page.get("name") for page in diagrams] != expected:
        raise StepError("Visio export lost the selected pages or their names")
    results = []
    for page in diagrams:
        name = page.get("name")
        model = page.find("mxGraphModel")
        cells = model.findall("./root/mxCell") if model is not None else []
        by_id = {cell.get("id"): cell for cell in cells}
        if len(by_id) != len(cells) or not {"0", "1"}.issubset(by_id):
            raise StepError(f"{name}: missing graph root or duplicate cell IDs")
        size = [float(model.get(key, "nan")) for key in ("pageWidth", "pageHeight")]
        if not close(size, (793.701, 1122.52) if name == "Page-1" else (768, 384)):
            raise StepError(f"{name}: exported page size differs from Visio")
        if model.get("adaptiveColors") != "none":
            raise StepError(f"{name}: draw.io theme must preserve the source palette")
        labels, edges, rectangles = [], [], []
        for cell in cells[2:]:
            geometry = cell.find("mxGeometry")
            style = styles(cell)
            if cell.get("parent") not in by_id or geometry is None or style.get("shape") == "image":
                raise StepError(f"{name}: fixture must contain editable vector cells with valid parent geometry")
            for node in geometry.iter():
                if any(not isfinite(float(node.get(key))) for key in ("x", "y", "width", "height") if key in node.attrib):
                    raise StepError(f"{name}: invalid coordinates in Visio export")
            if cell.get("edge") == "1":
                edges.append(cell)
            elif style.get("shape") == "text" and cell.get("vertex") == "1":
                labels.append(cell.get("value", ""))
            elif style.get("shape") == "rectangle" and cell.get("vertex") == "1":
                rectangles.append(cell)
        if name == "Page-1":
            arrow_edges = sum(any(styles(cell).get(end, "none") != "none" for end in ("startArrow", "endArrow")) for cell in edges)
            if len(labels) < 60 or len(edges) != 43 or arrow_edges < 30:
                raise StepError("Binary Visio export lost editable line markers or labels")
        else:
            expected_labels = ("Routing intake", "Queue") if name == "Routing overview" else ("Routing approval", "Delivery")
            expected_color = "#dae8fb" if name == "Routing overview" else "#dfeddb"
            if not all(any(label in value for value in labels) for label in expected_labels):
                raise StepError(f"{name}: missing editable labels")
            colors = {styles(cell).get("fillColor") for cell in rectangles}
            if colors != {expected_color, "#f2efd7"} or len(edges) != 1:
                raise StepError(f"{name}: source node colors or connector were lost")
            edge = edges[0]
            if styles(edge).get("rounded") != "0":
                raise StepError("The draw.io application must preserve the original corner geometry")
            if name == "Routing overview":
                start = next(cell for cell in rectangles if styles(cell)["fillColor"] == "#dae8fb")
                end = next(cell for cell in rectangles if styles(cell)["fillColor"] == "#f2efd7")
                group = by_id.get(end.get("parent"))
                if styles(group).get("shape") != "group" or edge.get("source") != start.get("id") or edge.get("target") != group.get("id"):
                    raise StepError("Glued connector is detached from its original geometry or group")
                points = [(float(point.get("x")), float(point.get("y"))) for point in edge.findall("mxGeometry/Array/mxPoint")]
                corners = [(345.6, 192), (345.6, 115.2), (422.4, 115.2), (422.4, 192)]
                if len(points) != len(corners) or not all(close(point, corner) for point, corner in zip(points, corners)):
                    raise StepError("Glued connector lost its four original waypoints")
            elif any(edge.get(key) for key in ("source", "target")):
                raise StepError("Unglued connector unexpectedly attached to a neighboring shape")
        results.append(dict(page=name, pageSize=size, labels=len(labels), edges=len(edges), rectangles=len(rectangles)))
    return dict(pages=results)


def edited_pages(path):
    document = ET.fromstring(Path(path).read_bytes())
    pages = document.findall("diagram")
    if [page.get("name") for page in pages] != ["Routing", "Delivery notes"]:
        raise StepError("The edited draw.io copy lost its pages.")
    return [page.find("mxGraphModel") for page in pages]


def inspect_edited_drawio(path):
    first, second = edited_pages(path)
    source = first.find("./root/object[@id='intake']")
    if source is None or source.get("label") != "Release intake" or source.get("reference") != "custom-ref":
        raise StepError("The edited label or custom object property was lost.")
    cell = source.find("mxCell")
    move = cell.find("mxGeometry")
    if not close((float(move.get("x")), float(move.get("width"))), (48, 165)):
        raise StepError("The edited object lost its original geometry.")
    palette = styles(cell)
    if any(palette.get(key) != value for key, value in {
        "fillColor": "#dae8fc", "strokeColor": "#6c8ebf", "strokeWidth": "2", "rounded": "1",
    }.items()):
        raise StepError("The edited fill or original shape style was lost.")
    delivery = first.find("./root/mxCell[@id='delivery']")
    edge = first.find("./root/mxCell[@id='route']")
    notes = second.find("./root/mxCell[@id='notes']")
    if delivery is None or delivery.get("value") != "<b>Delivery</b>" or styles(delivery).get("gradientColor") != "#82b366":
        raise StepError("The unchanged ellipse style or rich label was lost.")
    if edge is None or (edge.get("source"), edge.get("target"), styles(edge).get("dashed")) != ("intake", "delivery", "1"):
        raise StepError("The connector lost a source, target or line style.")
    if notes is None or notes.get("parent") != "group" or styles(notes).get("shape") != "note":
        raise StepError("The originally compressed page lost the grouped shape.")
    return {"pages": 2, "editedShapes": 1, "attachedConnectors": 1}


def inspect_added_shape(path):
    first, second = edited_pages(path)
    original = {"0", "1", "intake", "delivery", "route", "accepted"}
    added = [cell for cell in first.findall("./root/mxCell") if cell.get("id") not in original]
    if len(added) != 1 or added[0].get("vertex") != "1":
        raise StepError("The added rectangle is missing in the saved draw.io graph.")
    if second.find("./root/mxCell[@id='notes']") is None:
        raise StepError("The second page's notes are missing.")
    return {"pages": 2, "addedShape": added[0].get("id")}


def inspect_vsdx(path):
    import zipfile

    ns = {"v": "http://schemas.microsoft.com/office/visio/2012/main"}
    with zipfile.ZipFile(path) as file:
        pages = ET.fromstring(file.read("visio/pages/pages.xml"))
        if [page.get("Name") for page in pages] != ["Routing", "Delivery notes"]:
            raise StepError("The VSDX pages changed or are missing.")
        first = ET.fromstring(file.read("visio/pages/page1.xml"))
        second = ET.fromstring(file.read("visio/pages/page2.xml"))
    shapes = first.findall("./v:Shapes/v:Shape", ns)
    labels = {node.text for node in first.findall(".//v:Text", ns)}
    if "Delivery" not in labels or not labels.intersection({"Routing intake", "Release intake"}):
        raise StepError("The VSDX lost editable shape text.")
    links = first.findall("./v:Connects/v:Connect", ns)
    if {entry.get("FromCell") for entry in links} != {"BeginX", "EndX"}:
        raise StepError("The VSDX lost draw.io connector endpoints.")
    if len({entry.get("ToSheet") for entry in links}) != 2 or any(
        entry.get("ToSheet") not in {shape.get("ID") for shape in shapes} for entry in links
    ):
        raise StepError("The VSDX connection points at the wrong objects.")
    if len(shapes) < 3 or len(second.findall(".//v:Shape", ns)) < 2:
        raise StepError("The VSDX has missing editable geometry.")
    anchored = [shape for shape in shapes if shape.findtext("v:Text", namespaces=ns) == "Accepted"]
    if len(anchored) != 1:
        raise StepError("The VSDX lost the connector's relative label.")
    cells = {cell.get("N"): cell.get("V") for cell in anchored[0].findall("v:Cell", ns)}
    position = [float(cells.get(name, "nan")) * 96 for name in ("PinX", "PinY")]
    if not all(isclose(value, expected, abs_tol=1) for value, expected in zip(position, (270.5, 370), strict=True)):
        raise StepError(f"The connector's relative label moved to {position}.")
    return {"pages": 2, "shapes": len(shapes), "connectedEndpoints": len(links), "labelPinPx": position}
