# MFA Authenticator host

`taomni-plugin-mfa` runs the MFA engine through the official SDK and
operation-scoped core services. The manifest declares both a native host and
a packaged renderer. Core selects the authoritative profile after migration.
A missing, disabled or unverified module cannot answer an Agent request.

The SDK acquires profile/data leases before constructing the store. The host
owns only `plugins/mfa/data/mfa.db`, preserves schema v1/AAD/OTP behavior, and
rejects linked store paths and future schemas. It never opens `taomni.db` or
`vault.db`, receives a master password, or caches a data key across operations.
Every key request uses the fixed `mfa.data-key-v1` ID and the current admitted
operation. Empty initialization requires its own exclusive core permit. Export
and reset accept scoped single-use core grants.

Business commands share a serial store actor. An outer transaction checks
cancellation before its final commit. Engine batches use nested savepoints.
Snapshot prepare drains and freezes that actor, and export uses its existing
SQLite connection without calling Vault or initializing an unused database.
Release resumes writes. Startup reopens an existing store so backup works
before the first business command after a host restart.

Run the unit checks locally.

```sh
cargo test --manifest-path src-tauri/Cargo.toml -p taomni-mfa-api -p taomni-mfa-engine -p taomni-plugin-mfa --lib --locked
node --test scripts/modular-boundaries.test.mjs
```

`.github/workflows/qa-modular-upgrade.yml` owns actual process execution.

- Four release-target builds and dependency boundaries with runner-native unit tests.
- Three-platform `taomni-host-gates` targets `mfa` (5 scenarios) and
  `mfa_snapshot` (2), with `TAOMNI_MFA_PLUGIN_BIN` bound to the built host.
- Linux `vault::plugin_access::mfa_host_tests` (3), using the persisted
  production Vault, real password verification, restart/rekey/lock and repair.

`qa-modular-mfa-install.yml`, called by the upgrade workflow, adds four-target
official signing and three native-architecture installed-registry gates. These
use the production pinned key, install the actual package, invoke scoped
operations, check persisted HOTP/fixed keys through disable/reinstall and
coordinated Vault transitions, reject installed-code tampering, and assert the
host holds/releases its OS data lease. The dedicated core test feature rejects
the ordinary unit signing key. This new gate still requires matching GitHub
execution evidence.

The process tests are ignored by default and only compiled locally. Receipts
remain limited to their selected scenarios. Intel macOS installed execution,
system signing/notarization, whole-app UI routing, installed-monolith upgrade
and the final feasibility gates are separate work.

## Private Linux SSH authentication

Version 0.1.4 adds `mfa_ssh_totp_v1` for the native Agent broker. The module
checks the registered account, pinned issuer, SSH principal, time window and
one-time recipient inside the write transaction. Only a six-digit TOTP for a
30-second period with at least 16 bytes of secret material qualifies. HOTP,
next-window generation and automatic retries are unavailable on this path.
The last-use time is monotonic. A normal use in the same window blocks the
broker until a new window and a fresh user decision. The ordinary MFA panel
keeps its own code-view and HOTP commands.

The only response is sealed for this challenge with the
[rustls HPKE implementation](https://docs.rs/rustls/0.23.44/rustls/crypto/hpke/trait.Hpke.html).
Signed package verification, a pinned process and the scoped Vault operation
provide the trusted transport. The renderer cannot choose the recipient.
Host responses, application logs and SSH errors must never contain the
plaintext factor. See the [operator contract and evidence requirements](../../../docs-feature/taomni-agent-platform/rounds-746-750.md).
The dedicated Linux `ssh-broker` gate requires matching release-signed input.
The browser case TC-AGENT-180 checks the main-window decision surface.
