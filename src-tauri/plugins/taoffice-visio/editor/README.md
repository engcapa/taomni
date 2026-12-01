# diagrams.net editor assets

The editor build uses diagrams.net 29.6.6, revision `22173aeefc0fb7a5145f255b5536ca54fe775e92`. The build script checks the source archive SHA-256 before reading any assets. Set `TAOMNI_DRAWIO_ARCHIVE` to reuse a local copy of that archive.

The frontend receipt covers the sandbox document, offline resource ZIP, and upstream license. Only the Visio signed module contains these assets. The host fetches the ZIP through the verified module path and transfers it to the opaque iframe. The frame resolves shapes, stencils, icons, fonts and translations from that archive.

The iframe owns the diagrams.net model and editing actions. The host receives whole-diagram snapshots and handles the file chooser, version history, drafts, commit and conversion. Core API version 1 stays compatible with versions that supply only same-format copy access. [Upstream source](https://github.com/jgraph/drawio/tree/22173aeefc0fb7a5145f255b5536ca54fe775e92)
