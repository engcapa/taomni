# TaOffice fixtures

WinRAR 6.11 created `records.RAR` with `-ma5 -m5 -s` and `legacy.rar` with `-ma4 -m5 -s`. Each archive contains `notes/first.txt` and `notes/second.txt` in a solid block. Each text file contains 32 copies of the UTF-8 string `File open original\nSecond line\n中文\n`, where `\n` represents LF. `locked.rar` uses the RAR5 options with header encryption and fixture password `taoffice-fixture`.

`signed-sample.apk` is a no-code Android package created for Taomni QA with `aapt` and signed with `apksigner` using APK signature schemes v1 and v2. Its only payload asset is `assets/readme.txt`. `signed-library.jar` contains `data/readme.txt` and was created and signed with OpenJDK 25. Both use a disposable fixture certificate. `apksigner verify --min-sdk-version 23` and `jarsigner -verify` accept the corresponding source files. TC-TAOFFICE-115 verifies their original digests after browsing and extraction.

`quarterly.xlsx` includes the `QuarterlyTotals` spreadsheet table over `Totals!A1:C3`. Row 1 matches the table column metadata. Rows 2 and 3 hold text and numeric data plus formulas with cached results. The browser fixture mirrors the edit restrictions. The native case saves and reopens a copy and checks the original header.


`locked-order-form.pdf` is an AES-128 copy of `order-form.pdf` created with pypdf 6.9.1. Its fixture passwords are `open-order` and `owner-order`. The user password permits printing, form filling and screen reader access. The case checks that the saved PDF still requires a password, preserves those permissions and carries the updated Contact value.

- `planning-notes.docx` is a two-page Word fixture with a header, footer, an italic paragraph with a bold run, and a table. The cases edit the mixed-format paragraph and a table cell, then verify the styled run and surrounding document.
- LibreOffice Writer 24.2.7.2 exported `legacy-notes.doc`, `legacy-notes.odt` and `legacy-notes.rtf` from `planning-notes.docx`. Each fixture has the same body, table and second-page text. The DOC export uses the Microsoft Word 97 filter.
- `macro-notes.docm` and `macro-workbook.xlsm` are the Apache POI `SimpleMacro` fixtures, copyright 2003–2026 The Apache Software Foundation, under Apache License 2.0. The Word sample contains one paragraph and a VBA project. The Excel sample contains three sheets, a shared string in Sheet1 A1 and a VBA project. The cases preview those contents and compare source digests. [DOCM source](https://github.com/apache/poi/blob/52401ba0d834014c098a60873f24022ee401df3f/test-data/document/SimpleMacro.docm) · [XLSM source](https://github.com/apache/poi/blob/52401ba0d834014c098a60873f24022ee401df3f/test-data/spreadsheet/SimpleMacro.xlsm) · [License text](../../../src-tauri/vendor/wry/LICENSE-APACHE) · [Upstream notice](https://github.com/apache/poi/blob/52401ba0d834014c098a60873f24022ee401df3f/legal/NOTICE)
- `rollout.mppx` is an MSPDI fixture with a summary task, a milestone, a predecessor and one resource assignment. Native coverage opens these bytes as `rollout.xml`.
- `project-edited.xlsx` is TaOffice Project’s export of `shift-plan.mppx` with Tasks!C2 set to 16, Tasks!D2 set to December 1, 2026 at 08:00, and Dependencies!D4 set to 2 working hours. LibreOffice 26.2.7 recalculated and saved it. The successor starts December 4 at 10:00 and finishes at 15:00.
- `shift-plan.mppx` includes a calendar exception on December 2, a finish-to-start dependency and an independent task with a baseline. Native coverage opens and saves the schedule as MSPDI XML.
- `linked-tasks.mpp` is the MPXJ Project 2000 task-links fixture at commit `63cdc4e8dd9eaa4c7b87158dcbd5fda77a04b671`, blob `4111f5350671a0adaf7330e1ccc728321bc1a10f`. It exercises eight predecessor links in a binary MPP9 file. The Project host rejection test uses these bytes to verify export-only routing. [Upstream fixture](https://github.com/joniles/mpxj/blob/63cdc4e8dd9eaa4c7b87158dcbd5fda77a04b671/junit/data/generated/task-links/task-links-project2000-mpp9.mpp)
- `linked-tasks.mpx` and `exchange-de.mpx` contain original MPXJ test data at the same revision. The first is the Project 98 task-links export. The second uses German field definitions and signed predecessor lag. Browser cases use a two-task projection of the latter file from `exchange-preview.xml`. Native tests import the source bytes. [Project 98 task links](https://github.com/joniles/mpxj/blob/63cdc4e8dd9eaa4c7b87158dcbd5fda77a04b671/junit/data/generated/task-links/task-links-project98.mpx) · [German MPX](https://github.com/joniles/mpxj/blob/63cdc4e8dd9eaa4c7b87158dcbd5fda77a04b671/junit/data/sample.de.mpx)
- `rollout-replay.webm` contains 12 seconds of VP8 test footage at 160 × 90. FFmpeg encoded the source as MPEG-4 v2 in AVI and converted it to WebM for playback checks.
- `rollout-compatible.mkv` wraps the same VP8 frames in Matroska and adds a synthetic 440 Hz Opus track. It exercises audio and video retention in compatible playback.

`forecast.xlsx` extends the quarterly workbook with a cross-sheet SUM and a dependent text-valued IF in Inventory. Changing Totals!B2 from 12 to 15.5 changes Totals!C2 to 31, Inventory!D2 to 47 and Inventory!E2 to Review.

`shift-work.mppx` adds named resources and two assignments to the holiday-aware shift plan. It exercises new tasks, dependency recalculation and resource assignment round trips.

`ppt-review.pptx` contains two slides with mixed text runs, table cells, notes and chart content. The first slide has a gap in its drawing IDs. Regenerate it with `node qa-ui-auto-tests/fixtures/taoffice/ppt-build-review.mjs <pptxgenjs_helpers-directory>`. The edit checks compare the saved slide and the original OPC parts.

`media-edit.webm` and `media-legacy.*` use synthetic test patterns and tones. The browser case trims the VP8/Opus WebM fixture. The native cases open AVI, FLV, WMV and RealMedia, and save a resized H.264/AAC copy of the AVI.

Microsoft PowerPoint on Windows exported legacy-review.ppt (PowerPoint 97–2003) and legacy-review.odp from ppt-review.pptx. Both have two slides with the quarterly review and delivery appendix.

Visio fixture inputs and provenance are documented in [visio-sources.md](visio-sources.md).

`visio-routing-office.vsdx` was created and reopened with Microsoft Visio 16.0
build 14334.21048. It has two 8-by-4-inch pages, the original routing labels,
three shapes per page, and explicit position/color constants. Creator metadata
is Taomni QA. The native application accepted the complete package and a copy
edited by TaOffice (second-page shape 3 text, PinX, fill and line color), with
unchanged file hashes after read-only reopening. Cases 041/042/057/058 use these
bytes under the visible name `visio-routing.vsdx`. The smaller original fixture
remains a structural codec unit input; Microsoft Visio rejected that original
and its saved copy because required package parts were missing or invalid.

- `illustrated-review.docx` and `illustrated-review.pptx` share a 96 × 64 four-color PNG. The Word file places the image between two text runs. The slide refers to its image through an absolute OPC relationship with an escaped space.
- `VariousPictures.docx` and `54542_cropped_bitmap.pptx` are Apache POI regression documents from commit `f63b77bb7497d950073969f9d418f2270dd87edd`. They exercise five mixed-format illustrations and nested rotated groups of cropped pictures. Copyright The Apache Software Foundation. [Word source](https://github.com/apache/poi/blob/f63b77bb7497d950073969f9d418f2270dd87edd/test-data/document/VariousPictures.docx) · [PowerPoint source](https://github.com/apache/poi/blob/f63b77bb7497d950073969f9d418f2270dd87edd/test-data/slideshow/54542_cropped_bitmap.pptx) · [Apache License 2.0](../../../src-tauri/vendor/wry/LICENSE-APACHE) · [Upstream notice](https://github.com/apache/poi/blob/f63b77bb7497d950073969f9d418f2270dd87edd/legal/NOTICE)

- `Bug66263-table.docx` contains an unlocked structured document tag wrapping a table row. Copyright The Apache Software Foundation, Apache License 2.0. [Apache POI source](https://github.com/apache/poi/blob/f63b77bb7497d950073969f9d418f2270dd87edd/test-data/document/Bug66263-table.docx)
- `project-costs.docx` contains a banded five-column cost table with Spanish and English text and merged totals cells. `SalesTemplate.xlsx` contains two named sales tables across three sheets. Both are unmodified Office Add-in samples. Copyright Microsoft Corporation, MIT license. [Word original](https://github.com/OfficeDev/Office-Add-in-samples/blob/1949ed75bb19b9aaab4c37267e87598b398f1c3c/Samples/word-document-assembly/assets/project-costs.docx) · [Excel original](https://github.com/OfficeDev/Office-Add-in-samples/blob/1949ed75bb19b9aaab4c37267e87598b398f1c3c/Samples/excel-insert-file/SalesTemplate.xlsx) · [License](microsoft-office-samples-LICENSE)
