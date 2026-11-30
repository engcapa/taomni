# Visio QA fixtures

`visio-routing.vsdx` contains the Routing overview and Delivery details pages. Both pages contain a connector between two labeled rectangles and contain the word Routing. Each page has unique text so the test can check navigation, search, and the exported page independently. Regenerate it with `python qa-ui-auto-tests/fixtures/taoffice/visio-build-routing.py`.

The application cases use `visio-routing-office.vsdx` under that visible name.
Microsoft Visio 16.0.14334.21048 created its complete 13-part package, with the
same page sizes, labels, shape IDs and positions. Position/color formulas are
replaced with their native literal values so the supported simple-shape editor
can change them. Preserve Visio's default page namespace when serializing these
fixture constants: libvisio currently renders a prefixed `ns0:` page as blank.
Visio read-only reopen and native page exports validate this complete fixture
and the copy produced by the unchanged TaOffice writer; see
`docs-feature/taoffice-research/visio-native-reopen.json` for hashes and values.
The smaller eight-part file remains a structural unit input and is rejected by
Microsoft Visio; it is not original-application compatibility evidence.

`visio-legacy.vsd` is `Visio11FormatLine.vsd` from the libvisio 0.1.12 test corpus. It exercises line shapes and end markers in a binary Microsoft Visio 11 drawing. The upstream source archive includes the original fixture and the MPL 2.0 license. [libvisio 0.1.12 source archive](https://dev-www.libreoffice.org/src/libvisio/libvisio-0.1.12.tar.xz)

The file-open fixture creates `visio-damaged.vsdx` with invalid document bytes for the preview recovery case.

`visio-glued-routing.vsdx` derives from `visio-routing-office.vsdx` via
`visio-build-routing.py`. The first page adds four connector waypoints and
explicit ShapeSheet glue to both neighboring shapes. The second page retains
the unglued line and tests that export preserves free endpoints.
