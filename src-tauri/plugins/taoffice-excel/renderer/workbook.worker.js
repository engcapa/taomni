import { initWasm } from "@betteroffice/xlsx";
import { workbookBandStats } from "./workbookBand.js";
import { captureWorkbookBand, pasteWorkbookBand } from "./workbookBandClipboard.js";
import { MAX_BATCH_CELLS, WorkbookSession } from "./workbookSession.js";

let session;

self.onmessage = async ({ data }) => {
  const { id, operation, input } = data;
  try {
    let output;
    switch (operation) {
      case "open":
        if (session) throw new Error("The worker already owns a workbook.");
        await initWasm(new Uint8Array(input.wasm), { png: false });
        session = new WorkbookSession(new Uint8Array(input.bytes));
        output = session.describe();
        break;
      case "view": output = session.view(input); break;
      case "bandStats": output = workbookBandStats(session, input); break;
      case "captureBand": output = captureWorkbookBand(session, input, MAX_BATCH_CELLS); break;
      case "pasteBand": output = pasteWorkbookBand(session, input, MAX_BATCH_CELLS); break;
      case "clearBand": output = session.clearBand(input); break;
      case "apply": output = session.apply(input); break;
      case "pasteSelection": output = session.pasteSelection(input); break;
      case "findNext": output = session.findNext(input); break;
      case "replaceText": output = session.replaceText(input); break;
      case "format": output = session.format(input); break;
      case "style": output = session.style(input); break;
      case "freeze": output = session.freeze(input); break;
      case "mergeCells": output = session.mergeCells(input); break;
      case "resize": output = session.resize(input); break;
      case "setRowHeight": output = session.setRowHeight(input); break;
      case "setRowsHidden": output = session.setRowsHidden(input); break;
      case "setColumnsHidden": output = session.setColumnsHidden(input); break;
      case "mutateRowsOrColumns": output = session.mutateRowsOrColumns(input); break;
      case "mutateSheet": output = session.mutateSheet(input); break;
      case "toggleFilter": output = session.toggleFilter(input); break;
      case "filterValues": output = session.filterValues(input); break;
      case "applyColumnFilter": output = session.applyColumnFilter(input); break;
      case "insertColumnChart": output = session.insertColumnChart(input); break;
      case "createTable": output = session.createTable(input); break;
      case "pivotOptions": output = session.pivotOptions(input); break;
      case "createPivot": output = session.createPivot(input); break;
      case "refreshPivot": output = session.refreshPivot(input); break;
      case "sortOptions": output = session.sortOptions(input); break;
      case "sortRows": output = session.sortRows(input); break;
      case "history": output = session.move(input); break;
      case "save": {
        const bytes = session.save(input);
        const buffer = bytes.slice().buffer;
        self.postMessage({ id, output: buffer }, [buffer]);
        return;
      }
      default: throw new Error("Unknown workbook operation.");
    }
    self.postMessage({ id, output });
  } catch (failure) {
    self.postMessage({ id, error: failure?.message ?? String(failure) });
  }
};
