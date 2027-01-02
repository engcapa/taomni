# Local plugin QA

Use this procedure for local development of any Taomni plugin. It does not
require a production signing key, a GitHub release or a change to the updater
key. Keep native execution serial per test environment.

## Choose the package path

| Input | Local path |
| --- | --- |
| Registered native, frontend-only or mixed module | Stage a complete unsigned payload for this OS and architecture. Use `local_module_qa.py` below. |
| Plugin with sidecars, additional runtimes or platform-specific staging | Apply the module's existing build and inventory checks before using the same local tool. Missing dependencies block that module. |
| Tao Browser with CEF | Use its isolated campaign below. The extra engine inventory, process and version checks remain mandatory. |
| Historical release, signed catalogue, updater, OS trust or production release test | Use the corresponding GitHub workflow and genuine artifacts. A local QA result supplies no release evidence. |

Production plugins must be built, signed and published through GitHub's
[Release Bundle](../../../../.github/workflows/release.yml),
[single module](../../../../.github/workflows/release-modules.yml) or
[batch module](../../../../.github/workflows/release-modules-batch.yml) workflows.
Never give a local signer a production key or send local packages, sidecars,
temporary roots, QA binaries or receipts to a production workflow or registry.
Rebuild from the reviewed source revision. Keep the installed application's
profile, trust configuration and version pointers untouched.

## Prepare an unsigned payload

Use a clean checkout with the repository toolchain, desktop prerequisites,
`pnpm install` and a private Python environment. From the repository root
install `.agents/skills/qa-ui-auto/requirements-ci.txt`. Run as an ordinary
user, outside CI and without signing credentials. Keep staging and report
directories private. Record `git rev-parse HEAD` and any uncommitted changes.

Follow [the unsigned staging action](../../../../.github/actions/qa-unsigned-module/action.yml)
for the module and platform. Build declared hosts with locked dependencies,
build packaged renderers with their production Vite configs, and include all
required sidecars. For Windows stage the real executable and its matching
manifest name. A payload is a directory containing the reviewed `module.json`
and its complete runtime tree. Do not supply an archive, a signing key,
a symlinked development checkout or a live installed directory.

For example, on Linux x86_64 the small Hello module uses a static frontend.
Run the following in a Bash shell with the QA virtual environment activated.

```bash
set -euo pipefail
umask 077
scripts="$PWD/.agents/skills/qa-ui-auto/scripts"
staging="$(mktemp -d)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/src-tauri/target}"
cargo build --release --locked --manifest-path src-tauri/Cargo.toml \
  -p taomni-hello-plugin --bin taomni-hello-plugin
cp -R src-tauri/plugins/hello-plugin/{module.json,frontend} "$staging/"
cp "$CARGO_TARGET_DIR/release/taomni-hello-plugin" "$staging/"
python -B "$scripts/local_module_qa.py" --payload "$staging" --open
```

Repeat `--payload` for other staged modules at their registered versions.
Omit `--open` to build and verify the pairing without opening a desktop.
The helper prints the fresh private directory and each offline archive.
Never run two builds against the same QA target concurrently. A subsequent
build can replace that target's QA binary.

## Verify the actual install

1. For each module the local tool generates an in-memory key and signs the
   archive in the local QA signature domain. It creates a detached sidecar and
   binds the module, version, native platform, archive digest and public key to
   this QA build. No private key is persisted or accepted as input.
2. The modular QA overlay adds `local-qa-module-trust` to a Release-profile
   measurement build with debug assertions and ID `com.taomni.app.qa`.
   The feature is off by default. A different archive, production Core,
   production profile, browser comparison or official trust gate must reject
   the local signature. Never add an exception to make a case pass.
3. With `--open`, the tool starts the paired desktop using fresh QA data,
   config and cache roots. In Settings open the module store and choose the
   offline installation action. Select the archive beside its matching
   `.minisig`. Confirm the identity, version and permissions. Install, enable
   and exercise the actual entry point. Let Core verify the signature, files,
   manifest and runtime. Never seed `active.json` or copy a staged payload into
   an installed profile.
4. For automation, use the same QA binary and recorded build inputs, a
   disposable runner-owned profile and real installer steps. Run affected
   native cases serially. Keep official `signed-*` cases on their original
   trust path. Do not substitute a local input, inject a verifier or report
   a manual launch as an automated pass.
5. Keep the revision, platform, runner, build identity, archive fingerprints,
   exact case IDs, case digests, summary, runner receipt and relevant failures.
   An entry in `local-qa.json` proves pairing only. Separately report build,
   Core installation, execution, skipped hardware and release validation.
   Close owned processes before removing only the run's temporary data.
   Rebuild without local pins for other suites. Never export them globally.

## Tao Browser's additional checks

Use a clean Linux checkout, a separate virtual environment with the base
requirements followed by `qa-ui-auto-tests/native/browser-v2/compat/requirements.txt`,
and [the comparison prerequisites](../../../../qa-ui-auto-tests/ci/README.md#tao-browser-comparisons).
The following uses the stock authenticated relay and private origins. It
requires a private filesystem supporting POSIX modes, isolated user/network
namespaces, the native drivers, Xvfb, D-Bus, a keyring and Fcitx 5.

```bash
set -euo pipefail
umask 077
campaign="$PWD/qa-ui-auto-tests/native/browser-v2/compat/campaign.py"
work="$(mktemp -d)"
mkdir -m 700 "$work/sdk" "$work/host"
python -B "$campaign" relay --local --include TC-BV2-COMPAT-019 \
  --output "$work/report" --cache "$work/sdk" --target "$work/host"
```

The campaign builds the engine, host and renderer, generates disposable
signatures, verifies installation through the Core fixture, compiles the
comparison pins into a matching QA Core and checks its runner receipt. It
creates the output directory itself. Reuse `--reuse-stage` only at the same
source commit with matching group and SDK. The separate namespace SDK path
requires `--namespace-kit` and the independently verified `--kit-sha256`.
Keep controlled, media, public and diagnostic groups separate. Public and
diagnostic campaigns require independent explicit authorization. Each
unsandboxed launch still requires confirmation. Never count relay checks as
Chrome-default transport evidence.
