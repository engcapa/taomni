# Taomni 已完成功能清单

<!-- feature
id: F-CALC-1
status: partial
area: tools/calculator
components: [CalculatorView, CalculatorKeypad, CalculatorProgrammer, CalculatorConverter]
files:
  - src-tauri/plugins/calculator/module.json
  - src-tauri/plugins/calculator/renderer/CalculatorView.tsx
  - src-tauri/plugins/calculator/renderer/CalculatorRatesDialog.tsx
  - src-tauri/plugins/calculator/src/main.rs
  - src-tauri/src/commands/plugin_rates.rs
  - src/components/plugins/ReferenceRateNetworkSettings.tsx
  - src/lib/calculatorTab.ts
  - src/components/sidebar/ToolsPanel.tsx
controls:
  - id: open-tools
    selector: '[data-testid="sidebar-tool-calculator"]'
    kind: interactive
  - id: open-menu
    selector: '[data-testid="context-menu-item-calculator"]'
    kind: interactive
    optional: true
  - id: workspace
    selector: '[data-testid="calculator"]'
    kind: display
  - id: mode
    selector: '[data-testid="calculator-mode"]'
    kind: interactive
  - id: expression
    selector: '[data-testid="calculator-expression"]'
    kind: interactive
  - id: result
    selector: '[data-testid="calculator-result"]'
    kind: display
    optional: true
  - id: history
    selector: '[data-testid="calculator-history"]'
    kind: display
    optional: true
  - id: recall
    selector: '[data-testid="calculator-history-entry"]'
    kind: interactive
  - id: error
    selector: '[data-testid="calculator-error"]'
    kind: display
  - id: options
    selector: '[data-testid="calculator-options"]'
    kind: interactive
  - id: options-menu
    selector: '[data-testid="calculator-options-menu"]'
    kind: display
  - id: preferences
    selector: '[data-testid="calculator-options-preferences"]'
    kind: interactive
  - id: number-format
    selector: '[data-testid="calculator-number-format"]'
    kind: display
  - id: copy
    selector: '[data-testid="calculator-options-copy"]'
    kind: interactive
  - id: keypad
    selector: '[data-testid="calculator-keypad"]'
    kind: display
  - id: key-four
    selector: '[data-testid="calculator-key-4"]'
    kind: interactive
  - id: key-two
    selector: '[data-testid="calculator-key-2"]'
    kind: display
  - id: key-equals
    selector: '[data-testid="calculator-key-equals"]'
    kind: interactive
  - id: more
    selector: '[data-testid="calculator-more"]'
    kind: interactive
  - id: converter
    selector: '[data-testid="calculator-conversion-result"]'
    kind: display
  - id: source
    selector: '[data-testid="calculator-unit-source"]'
    kind: interactive
  - id: target
    selector: '[data-testid="calculator-unit-target"]'
    kind: interactive
    optional: true
  - id: swap
    selector: '[data-testid="calculator-unit-swap"]'
    kind: interactive
  - id: base
    selector: '[data-testid="calculator-base"]'
    kind: interactive
  - id: bases
    selector: '[data-testid="calculator-base-conversions"]'
    kind: display
  - id: bits
    selector: '[data-testid="calculator-bits"]'
    kind: display
  - id: lowest-bit
    selector: '[data-testid="calculator-bit-0"]'
    kind: interactive
  - id: payment
    selector: '[data-testid="calculator-more-pmt"]'
    kind: interactive
  - id: principal
    selector: '[data-testid="calculator-finance-principal"]'
    kind: interactive
  - id: rate
    selector: '[data-testid="calculator-finance-rate"]'
    kind: interactive
  - id: periods
    selector: '[data-testid="calculator-finance-periods"]'
    kind: interactive
  - id: calculate-payment
    selector: '[data-testid="calculator-finance-submit"]'
    kind: interactive
  - id: exchange-rates
    selector: '[data-testid="calculator-rates"]'
    kind: interactive
  - id: rate-date
    selector: '[data-testid="calculator-rate-date"]'
    kind: display
  - id: rates-modal
    selector: '[data-testid="calculator-rate-dialog"]'
    kind: display
  - id: rates-close
    selector: '[data-testid="calculator-close-rates"]'
    kind: interactive
  - id: rates-proxy
    selector: '[data-testid="calculator-rate-proxy-mode"]'
    kind: interactive
  - id: rates-proxy-status
    selector: '[data-testid="calculator-rate-proxy-status"]'
    kind: display
  - id: rates-update
    selector: '[data-testid="calculator-rate-refresh"]'
    kind: interactive
  - id: rates-cancel
    selector: '[data-testid="calculator-rate-cancel"]'
    kind: interactive
  - id: rates-progress
    selector: '[data-testid="calculator-rate-progress"]'
    kind: display
  - id: rates-error
    selector: '[data-testid="calculator-rate-error"]'
    kind: display
  - id: enable
    selector: '[data-testid="module-action-enable-calculator"]'
    kind: interactive
  - id: disable
    selector: '[data-testid="module-action-disable-calculator"]'
    kind: interactive
  - id: open-installed
    selector: '[data-testid="module-action-open-calculator-calculator"]'
    kind: display
-->

## Tools 计算器

在一个独立签名模块中提供基本、科学、财务、程序员和纯键盘模式。


<!-- feature
id: F-Modules-1
status: partial
area: modules/core-startup
components: [PluginRegistry, MigrationJournal]
files:
  - src/lib/pluginRegistry.ts
  - src/components/settings/ModuleMarketplace.tsx
  - src/components/settings/ModuleSocksCapRecovery.tsx
  - src/components/statusbar/SocksCapRecoveryStatus.tsx
  - src/lib/sockscap/useRecoveryStatus.ts
  - src/components/plugins/ModuleReleaseNotice.tsx
  - src/stores/moduleMarketplaceStore.ts
  - src/lib/ipc/plugin.ts
  - src-tauri/src/commands/plugin_marketplace.rs
  - src-tauri/src/plugin/marketplace.rs
  - src-tauri/src/plugin/release_state.rs
  - src/lib/pluginDataContract.ts
  - src/lib/pluginLoader.ts
  - src/lib/pluginFrontendHost.ts
  - src/lib/pluginTabs.ts
  - src/lib/pluginTabPersistence.ts
  - src/stores/pluginFrontendStore.ts
  - src/components/plugins/PluginTabPane.tsx
  - src/components/plugins/PluginUnavailablePane.tsx
  - src/components/plugins/ModuleTabActions.tsx
  - src/lib/moduleStore.ts
  - src/stores/moduleStore.ts
  - src/stores/moduleInstallStore.ts
  - src/stores/moduleNetworkStore.ts
  - src/stores/moduleDownloadStore.ts
  - src/components/settings/ModuleOfflineInstall.tsx
  - src/components/settings/ModuleNetworkSettings.tsx
  - src/components/settings/ModuleDownloads.tsx
  - src-tauri/src/commands/plugin_network.rs
  - src-tauri/src/plugin/network.rs
  - src-tauri/src/plugin/mod.rs
  - src-tauri/src/plugin/host.rs
  - src-tauri/src/plugin/install.rs
  - src-tauri/src/plugin/data_contract.rs
  - src-tauri/src/plugin/retained_data.rs
  - src-tauri/src/plugin/uninstallation.rs
  - src-tauri/src/plugin/migration.rs
  - src-tauri/src/plugin/migration_preflight.rs
  - src-tauri/src/migrate.rs
  - src-tauri/src/plugin/migration_database.rs
  - src-tauri/src/plugin/migration_source.rs
controls:
  - id: module-marketplace
    selector: '[data-testid="module-marketplace"]'
    kind: display
  - id: module-marketplace-search
    selector: '[data-testid="module-marketplace-search"]'
    kind: interactive
  - id: module-marketplace-refresh
    selector: '[data-testid="module-marketplace-refresh"]'
    kind: interactive
  - id: module-marketplace-source-toggle
    selector: '[data-testid="module-marketplace-source-toggle"]'
    kind: interactive
  - id: module-marketplace-source
    selector: '[data-testid="module-marketplace-source"]'
    kind: interactive
  - id: module-marketplace-loading
    selector: '[data-testid="module-marketplace-loading"]'
    kind: display
    optional: true # transient catalog request; mounted ownership tests verify pending state
  - id: module-marketplace-error
    selector: '[data-testid="module-marketplace-error"]'
    aliases:
    - 'xpath=//*[@data-testid="module-marketplace-error"][contains(., "older than the highest seen")]'
    kind: display
  - id: module-marketplace-checked
    selector: '[data-testid="module-marketplace-checked"]'
    kind: display
  - id: module-marketplace-empty
    selector: '[data-testid="module-marketplace-empty"]'
    kind: display
  - id: module-marketplace-card
    selector: '[data-testid="module-marketplace-card"]'
    kind: display
  - id: module-marketplace-installed
    selector: '[data-testid="module-marketplace-installed"]'
    kind: display
  - id: module-marketplace-unavailable
    selector: '[data-testid="module-marketplace-unavailable"]'
    kind: display
    optional: true # native platform support depends on the signed feed; mounted unit covers missing platform assets
  - id: module-marketplace-task
    selector: '[data-testid="module-marketplace-task"]'
    kind: display
  - id: module-marketplace-action-error
    selector: '[data-testid="module-marketplace-action-error"]'
    kind: display
    optional: true # native command failure is covered by store unit; UI tamper flow also covers catalog errors
  - id: module-marketplace-current
    selector: '[data-testid="module-marketplace-current"]'
    kind: display
    aliases:
    - '[data-module-id="taomni-plugin-rdp-client"] [data-testid="module-marketplace-current"]'
    - '[data-module-id="taomni-plugin-rdp-server"] [data-testid="module-marketplace-current"]'
    - '[data-module-id="taomni-plugin-vnc-client"] [data-testid="module-marketplace-current"]'
    - '[data-module-id="taomni-plugin-vnc-server"] [data-testid="module-marketplace-current"]'
    - '[data-module-id="taomni-plugin-servers"] [data-testid="module-marketplace-current"]'
    - '[data-module-id="taomni-plugin-sockscap"] [data-testid="module-marketplace-current"]'
    - '[data-module-id="taomni-plugin-screenshot"] [data-testid="module-marketplace-current"]'
    - '[data-module-id="taomni-plugin-ai-voice-local"] [data-testid="module-marketplace-current"]'
    - '[data-module-id="taomni-plugin-mail"] [data-testid="module-marketplace-current"]'
  - id: module-marketplace-mfa-current
    selector: '[data-module-id="taomni-plugin-mfa"] [data-testid="module-marketplace-current"]'
    kind: display
  - id: module-marketplace-update
    selector: '[data-testid="module-marketplace-update"]'
    kind: display
    aliases:
    - '[data-module-id="taomni-plugin-rdp-client"] [data-testid="module-marketplace-update"]'
    - '[data-module-id="taomni-plugin-rdp-server"] [data-testid="module-marketplace-update"]'
    - '[data-module-id="taomni-plugin-vnc-client"] [data-testid="module-marketplace-update"]'
    - '[data-module-id="taomni-plugin-vnc-server"] [data-testid="module-marketplace-update"]'
    - '[data-module-id="taomni-plugin-mfa"] [data-testid="module-marketplace-update"]'
    - '[data-module-id="taomni-plugin-servers"] [data-testid="module-marketplace-update"]'
    - '[data-module-id="taomni-plugin-sockscap"] [data-testid="module-marketplace-update"]'
    - '[data-module-id="taomni-plugin-screenshot"] [data-testid="module-marketplace-update"]'
    - '[data-module-id="taomni-plugin-ai-voice-local"] [data-testid="module-marketplace-update"]'
    - '[data-module-id="taomni-plugin-mail"] [data-testid="module-marketplace-update"]'
  - id: module-marketplace-new
    selector: '[data-testid="module-marketplace-new"]'
    kind: display
  - id: module-release-notice
    selector: '[data-testid="module-release-notice"]'
    kind: display
  - id: module-release-new
    selector: '[data-testid="module-release-new"]'
    kind: display
  - id: module-release-new-item
    selector: '[data-testid="module-release-new-item"]'
    kind: display
  - id: module-release-mfa
    selector: '[data-testid="module-release-mfa"]'
    kind: display
  - id: module-release-open-store
    selector: '[data-testid="module-release-open-store"]'
    kind: interactive
  - id: module-release-later
    selector: '[data-testid="module-release-later"]'
    kind: interactive
  - id: module-release-legacy
    selector: '[data-testid="module-release-legacy"]'
    kind: display
    optional: true # automatic installation can complete before the next rendered frame
  - id: module-marketplace-provision
    selector: '[data-testid="module-marketplace-provision"]'
    kind: interactive
    optional: true # signed transfer interruption is also covered by shared download controls
  - id: module-marketplace-mail-import-failed
    selector: '[data-testid="module-marketplace-mail-import-failed"]'
    kind: display
  - id: module-marketplace-review
    selector: '[data-testid="module-marketplace-review"]'
    kind: interactive
    aliases:
    - '[data-module-id="taomni-plugin-rdp-client"] [data-testid="module-marketplace-review"]'
    - '[data-module-id="taomni-plugin-rdp-server"] [data-testid="module-marketplace-review"]'
    - '[data-module-id="taomni-plugin-vnc-client"] [data-testid="module-marketplace-review"]'
    - '[data-module-id="taomni-plugin-vnc-server"] [data-testid="module-marketplace-review"]'
    - '[data-module-id="taomni-plugin-mfa"] [data-testid="module-marketplace-review"]'
    - '[data-module-id="taomni-plugin-servers"] [data-testid="module-marketplace-review"]'
    - '[data-module-id="taomni-plugin-sockscap"] [data-testid="module-marketplace-review"]'
    - '[data-module-id="taomni-plugin-screenshot"] [data-testid="module-marketplace-review"]'
    - '[data-module-id="taomni-plugin-ai-voice-local"] [data-testid="module-marketplace-review"]'
    - '[data-module-id="taomni-plugin-mail"] [data-testid="module-marketplace-review"]'
  - id: module-marketplace-download
    selector: '[data-testid="module-marketplace-download"]'
    kind: interactive
    aliases:
    - '[data-module-id="taomni-plugin-rdp-client"] [data-testid="module-marketplace-download"]'
    - '[data-module-id="taomni-plugin-rdp-server"] [data-testid="module-marketplace-download"]'
    - '[data-module-id="taomni-plugin-vnc-client"] [data-testid="module-marketplace-download"]'
    - '[data-module-id="taomni-plugin-vnc-server"] [data-testid="module-marketplace-download"]'
    - '[data-module-id="taomni-plugin-mfa"] [data-testid="module-marketplace-download"]'
    - '[data-module-id="taomni-plugin-servers"] [data-testid="module-marketplace-download"]'
    - '[data-module-id="taomni-plugin-sockscap"] [data-testid="module-marketplace-download"]'
    - '[data-module-id="taomni-plugin-screenshot"] [data-testid="module-marketplace-download"]'
    - '[data-module-id="taomni-plugin-ai-voice-local"] [data-testid="module-marketplace-download"]'
    - '[data-module-id="taomni-plugin-mail"] [data-testid="module-marketplace-download"]'
  - id: module-network-settings
    selector: '[data-testid="module-network-settings"]'
    kind: display
  - id: module-network-mode
    selector: '[data-testid="module-network-mode"]'
    kind: interactive
  - id: module-network-custom
    selector: '[data-testid="module-network-custom"]'
    kind: display
  - id: module-network-save-status
    selector: '[data-testid="module-network-save-status"]'
    kind: display
  - id: module-network-retry
    selector: '[data-testid="module-network-retry"]'
    kind: interactive
  - id: module-downloads
    selector: '[data-testid="module-downloads"]'
    kind: display
  - id: module-downloads-empty
    selector: '[data-testid="module-downloads-empty"]'
    kind: display
  - id: module-downloads-error
    selector: '[data-testid="module-downloads-error"]'
    kind: display
    optional: true # transient native IPC failure; retained-task unit regression
  - id: module-download-recovery-error
    selector: '[data-testid="module-download-recovery-error"]'
    kind: display
  - id: module-download-task
    selector: '[data-testid="module-download-task"]'
    kind: display
  - id: module-download-phase
    selector: '[data-testid="module-download-phase"]'
    aliases:
      - '[data-testid="module-download-task"][data-download-id="preview-known"][data-phase="downloading"] [data-testid="module-download-phase"]'
    kind: display
  - id: module-download-progress
    selector: '[data-testid="module-download-progress"]'
    aliases:
      - '[data-testid="module-download-task"][data-download-id="preview-known"] [data-testid="module-download-progress"]'
      - '[data-testid="module-download-task"][data-download-id="preview-unknown"] [data-testid="module-download-progress"]'
    kind: display
  - id: module-download-bytes
    selector: '[data-testid="module-download-bytes"]'
    aliases:
      - '[data-testid="module-download-task"][data-download-id="preview-known"] [data-testid="module-download-bytes"]'
      - '[data-testid="module-download-task"][data-download-id="qa-module-download"] [data-testid="module-download-bytes"]'
    kind: display
  - id: module-download-error
    selector: '[data-testid="module-download-error"]'
    aliases:
      - '[data-testid="module-download-task"][data-download-id="preview-unknown"] [data-testid="module-download-error"]'
      - '[data-testid="module-download-task"][data-download-id="qa-module-download"] [data-testid="module-download-error"]'
    kind: display
  - id: module-download-cancel
    selector: '[data-testid="module-download-cancel"]'
    aliases:
      - '[data-testid="module-download-task"][data-download-id="preview-known"] [data-testid="module-download-cancel"]'
      - '[data-testid="module-download-task"][data-download-id="qa-module-download"] [data-testid="module-download-cancel"]'
    kind: interactive
  - id: module-download-resume
    selector: '[data-testid="module-download-resume"]'
    aliases:
      - '[data-testid="module-download-task"][data-download-id="preview-known"] [data-testid="module-download-resume"]'
      - '[data-testid="module-download-task"][data-download-id="preview-unknown"] [data-testid="module-download-resume"]'
      - '[data-testid="module-download-task"][data-download-id="qa-module-download"] [data-testid="module-download-resume"]'
    kind: interactive
  - id: module-download-forget
    selector: '[data-testid="module-download-forget"]'
    aliases:
      - '[data-testid="module-download-task"][data-download-id="preview-known"] [data-testid="module-download-forget"]'
      - '[data-testid="module-download-task"][data-download-id="preview-unknown"] [data-testid="module-download-forget"]'
      - '[data-testid="module-download-task"][data-download-id="qa-module-download"] [data-testid="module-download-forget"]'
    kind: interactive
  - id: removed-lanchat-context-entry
    selector: '[data-testid="context-menu-item-lan-chat"]'
    kind: display
  - id: removed-lanchat-welcome-entry
    selector: '[data-testid="welcome-open-lanchat"]'
    kind: display
  - id: removed-lanchat-home-card
    selector: '[data-testid="tao-home-lan-chat"]'
    kind: display
  - id: module-store-panel
    selector: '[data-testid="module-store-panel"]'
    kind: display
  - id: status-sockscap-recovery
    selector: '[data-testid="status-sockscap-recovery"]'
    kind: interactive
    optional: true
  - id: module-sockscap-recovery
    selector: '[data-testid="module-sockscap-recovery"]'
    kind: display
    optional: true
  - id: module-sockscap-recover
    selector: '[data-testid="module-sockscap-recover"]'
    kind: interactive
    optional: true
  - id: module-store-core-api
    selector: '[data-testid="module-store-core-api"]'
    kind: display
  - id: module-store-empty
    selector: '[data-testid="module-store-empty"]'
    kind: display
  - id: module-store-catalog-error
    selector: '[data-testid="module-store-catalog-error"]'
    kind: display
  - id: module-store-loading
    selector: '[data-testid="module-store-loading"]'
    kind: display
  - id: module-upgrade-status
    selector: '[data-testid="module-upgrade-status"]'
    kind: display
  - id: module-upgrade-candidates
    selector: '[data-testid="module-upgrade-candidates"]'
    aliases:
      - '[data-testid="module-upgrade-candidates"] li'
    kind: display
  - id: module-upgrade-empty
    selector: '[data-testid="module-upgrade-empty"]'
    kind: display
  - id: module-upgrade-error
    selector: '[data-testid="module-upgrade-error"]'
    kind: display
  - id: module-upgrade-migrate
    selector: '[data-testid="module-upgrade-migrate"]'
    aliases:
      - '[data-testid="module-upgrade-migrate"]:not([disabled])'
    kind: interactive
  - id: module-upgrade-pending
    selector: '[data-testid="module-upgrade-pending"]'
    kind: display
  - id: module-upgrade-retained
    selector: '[data-testid="module-upgrade-retained"]'
    kind: display
  - id: module-upgrade-mfa-open
    selector: '[data-testid="module-upgrade-mfa-open"]'
    kind: interactive
  - id: module-upgrade-mfa-form
    selector: '[data-testid="module-upgrade-mfa-form"]'
    kind: display
  - id: module-upgrade-mfa-archive
    selector: '[data-testid="module-upgrade-mfa-archive"]'
    kind: interactive
  - id: module-upgrade-mfa-signature
    selector: '[data-testid="module-upgrade-mfa-signature"]'
    kind: interactive
  - id: module-upgrade-mfa-choose-archive
    selector: '[data-testid="module-upgrade-mfa-choose-archive"]'
    kind: interactive
  - id: module-upgrade-mfa-choose-signature
    selector: '[data-testid="module-upgrade-mfa-choose-signature"]'
    kind: interactive
  - id: module-upgrade-mfa-password
    selector: '[data-testid="module-upgrade-mfa-password"]'
    kind: interactive
  - id: module-upgrade-mfa-submit
    selector: '[data-testid="module-upgrade-mfa-submit"]'
    aliases:
      - '[data-testid="module-upgrade-mfa-submit"][disabled]'
      - '[data-testid="module-upgrade-mfa-submit"]:not([disabled])'
    kind: interactive
  - id: module-upgrade-mfa-cancel
    selector: '[data-testid="module-upgrade-mfa-cancel"]'
    kind: interactive
  - id: module-upgrade-mfa-error
    selector: '[data-testid="module-upgrade-mfa-error"]'
    kind: display
  - id: module-upgrade-mfa-result
    selector: '[data-testid="module-upgrade-mfa-result"]'
    aliases:
      - '[data-testid="module-upgrade-mfa-result"][data-state="complete"]'
    kind: display
  - id: module-offline-install
    selector: '[data-testid="module-offline-install"]'
    kind: display
  - id: module-offline-archive
    selector: '[data-testid="module-offline-archive"]'
    kind: interactive
  - id: module-offline-choose
    selector: '[data-testid="module-offline-choose"]'
    kind: interactive
  - id: module-offline-signature
    selector: '[data-testid="module-offline-signature"]'
    kind: interactive
  - id: module-offline-submit
    selector: '[data-testid="module-offline-submit"]'
    kind: interactive
  - id: module-offline-error
    selector: '[data-testid="module-offline-error"]'
    kind: display
  - id: module-offline-status
    selector: '[data-testid="module-offline-status"]'
    kind: display
  - id: module-offline-refresh-error
    selector: '[data-testid="module-offline-refresh-error"]'
    kind: display
  - id: module-version-hello-plugin
    selector: '[data-testid="module-version-hello-plugin"]'
    kind: display
  - id: module-status-hello-plugin
    selector: '[data-testid="module-status-hello-plugin"]'
    kind: display
  - id: module-action-rollback-hello-plugin
    selector: '[data-testid="module-action-rollback-hello-plugin"]'
    kind: interactive
    aliases:
    - '[data-testid="module-action-rollback-rdp-client"]'
    - '[data-testid="module-action-rollback-rdp-client"]:enabled'
    - '[data-testid="module-action-rollback-rdp-server"]'
    - '[data-testid="module-action-rollback-rdp-server"]:enabled'
    - '[data-testid="module-action-rollback-vnc-client"]'
    - '[data-testid="module-action-rollback-vnc-client"]:enabled'
    - '[data-testid="module-action-rollback-vnc-server"]'
    - '[data-testid="module-action-rollback-vnc-server"]:enabled'
    - '[data-testid="module-action-rollback-mfa"]'
    - '[data-testid="module-action-rollback-servers"]'
    - '[data-testid="module-action-rollback-sockscap"]'
    - '[data-testid="module-action-rollback-screenshot"]'
    - '[data-testid="module-action-rollback-ai-voice-local"]'
    - '[data-testid="module-action-rollback-mail"]'
  - id: module-action-enable-hello-plugin
    selector: '[data-testid="module-action-enable-hello-plugin"]'
    kind: interactive
    aliases:
    - '[data-testid="module-action-enable-mfa"]'
    - '[data-testid="module-action-enable-vnc-client"]'
    - '[data-testid="module-action-enable-vnc-server"]'
    - '[data-testid="module-action-enable-rdp-client"]'
    - '[data-testid="module-action-enable-rdp-server"]'
    - '[data-testid="module-action-enable-servers"]'
    - '[data-testid="module-action-enable-mail"]'
    - '[data-testid="module-action-enable-screenshot"]'
    - '[data-testid="module-action-enable-ai-voice-local"]'
    - '[data-testid="module-action-enable-sockscap"]'
    - '[data-testid="module-action-enable-taoffice-video"]'
    - '[data-testid="module-action-enable-taoffice-pdf"]'
    - '[data-testid="module-action-enable-taoffice-excel"]'
    - '[data-testid="module-action-enable-taoffice-word"]'
    - '[data-testid="module-action-enable-taoffice-project"]'
    - '[data-testid="module-action-enable-taoffice-ppt"]'
    - '[data-testid="module-action-enable-taoffice-visio"]'
    - '[data-testid="module-action-enable-taoffice-image"]'
  - id: module-status-mfa
    selector: '[data-testid="module-status-mfa"]'
    kind: display
  - id: module-action-disable-hello-plugin
    selector: '[data-testid="module-action-disable-hello-plugin"]'
    kind: interactive
    aliases:
    - '[data-testid="module-action-disable-mfa"]'
    - '[data-testid="module-action-disable-vnc-client"]'
    - '[data-testid="module-action-disable-vnc-server"]'
    - '[data-testid="module-action-disable-rdp-client"]'
    - '[data-testid="module-action-disable-rdp-server"]'
    - '[data-testid="module-action-disable-servers"]'
    - '[data-testid="module-action-disable-mail"]'
    - '[data-testid="module-action-disable-screenshot"]'
    - '[data-testid="module-action-disable-ai-voice-local"]'
    - '[data-testid="module-action-disable-sockscap"]'
    - '[data-testid="module-action-disable-taoffice-video"]'
    - '[data-testid="module-action-disable-taoffice-pdf"]'
    - '[data-testid="module-action-disable-taoffice-excel"]'
    - '[data-testid="module-action-disable-taoffice-word"]'
    - '[data-testid="module-action-disable-taoffice-project"]'
    - '[data-testid="module-action-disable-taoffice-ppt"]'
    - '[data-testid="module-action-disable-taoffice-visio"]'
    - '[data-testid="module-action-disable-taoffice-image"]'
  - id: module-action-uninstall-hello-plugin
    selector: '[data-testid="module-action-uninstall-hello-plugin"]'
    kind: interactive
    aliases:
    - '[data-testid="module-action-uninstall-rdp-client"]:enabled'
    - '[data-testid="module-action-uninstall-rdp-server"]:enabled'
    - '[data-testid="module-action-uninstall-vnc-client"]:enabled'
    - '[data-testid="module-action-uninstall-vnc-server"]:enabled'
    - '[data-testid="module-action-uninstall-mfa"]'
    - '[data-testid="module-action-uninstall-mail"]'
    - '[data-testid="module-action-uninstall-servers"]'
    - '[data-testid="module-action-uninstall-sockscap"]'
    - '[data-testid="module-action-uninstall-screenshot"]'
    - '[data-testid="module-action-uninstall-ai-voice-local"]'
    - '[data-testid="module-action-uninstall-${fixture.module_roster_remove}"]'
  - id: module-action-install-hello-plugin
    selector: '[data-testid="module-action-install-hello-plugin"]'
    kind: interactive
    aliases:
    - '[data-testid="module-action-install-rdp-client"]'
    - '[data-testid="module-action-install-rdp-server"]'
    - '[data-testid="module-action-install-vnc-client"]'
    - '[data-testid="module-action-install-vnc-server"]'
    - '[data-testid="module-action-install-mfa"]'
    - '[data-testid="module-action-install-mail"]'
    - '[data-testid="module-action-install-servers"]'
    - '[data-testid="module-action-install-sockscap"]'
    - '[data-testid="module-action-install-screenshot"]'
    - '[data-testid="module-action-install-ai-voice-local"]'
    - '[data-testid="module-action-install-${fixture.module_roster_remove}"]'
  - id: module-delete-data-hello-plugin
    selector: '[data-testid="module-delete-data-hello-plugin"]'
    kind: interactive
  - id: module-data-retained-hello-plugin
    selector: '[data-testid="module-data-retained-hello-plugin"]'
    kind: display
    aliases:
    - '[data-testid="module-data-retained-rdp-client"]'
    - '[data-testid="module-data-retained-rdp-server"]'
    - '[data-testid="module-data-retained-vnc-client"]'
    - '[data-testid="module-data-retained-vnc-server"]'
    - '[data-testid="module-data-retained-mfa"]'
    - '[data-testid="module-data-retained-servers"]'
    - '[data-testid="module-data-retained-sockscap"]'
    - '[data-testid="module-data-retained-mail"]'
  - id: module-action-open-hello-plugin
    selector: '[data-testid="module-action-open-hello-plugin-hello-plugin"]'
    kind: interactive
  - id: plugin-tab-panel
    selector: '[data-testid="plugin-tab-panel"]'
    kind: display
  - id: plugin-tab-unavailable
    selector: '[data-testid="plugin-tab-unavailable"]'
    aliases:
      - '[data-plugin-slug="rdp-client"] [data-testid="plugin-tab-unavailable"][data-reason="missing"]'
      - '[data-plugin-slug="rdp-server"] [data-testid="plugin-tab-unavailable"][data-reason="disabled"]'
      - '[data-plugin-slug="rdp-server"] [data-testid="plugin-tab-unavailable"][data-reason="missing"]'
      - '[data-plugin-slug="vnc-client"] [data-testid="plugin-tab-unavailable"][data-reason="missing"]'
      - '[data-plugin-slug="vnc-server"] [data-testid="plugin-tab-unavailable"][data-reason="disabled"]'
      - '[data-plugin-slug="vnc-server"] [data-testid="plugin-tab-unavailable"][data-reason="missing"]'
      - '[data-plugin-slug="vnc-client"] [data-testid="plugin-tab-unavailable"][data-reason="disabled"]'
      - '[data-plugin-slug="rdp-client"] [data-testid="plugin-tab-unavailable"][data-reason="disabled"]'
      - '[data-plugin-slug="mfa"] [data-testid="plugin-tab-unavailable"][data-reason="missing"]'
      - '[data-plugin-slug="sockscap"] [data-testid="plugin-tab-unavailable"][data-reason="disabled"]'
      - '[data-plugin-slug="sockscap"] [data-testid="plugin-tab-unavailable"][data-reason="missing"]'
      - '[data-plugin-slug="mail"][data-plugin-kind="account"] [data-testid="plugin-tab-unavailable"][data-reason="disabled"]'
      - '[data-plugin-slug="mail"][data-plugin-kind="account"] [data-testid="plugin-tab-unavailable"][data-reason="missing"]'
      - '[data-plugin-slug="mail"][data-plugin-kind="unified"] [data-testid="plugin-tab-unavailable"][data-reason="disabled"]'
    kind: display
  - id: plugin-tab-error
    selector: '[data-testid="plugin-tab-error"]'
    kind: display
  - id: plugin-tab-retry
    selector: '[data-testid="plugin-tab-retry"]'
    kind: interactive
  - id: plugin-tab-settings
    selector: '[data-testid="plugin-tab-settings"]'
    aliases:
      - '[data-plugin-slug="vnc-client"] [data-testid="plugin-tab-settings"]'
      - '[data-plugin-slug="rdp-client"] [data-testid="plugin-tab-settings"]'
      - '[data-plugin-slug="sockscap"] [data-testid="plugin-tab-settings"]'
      - '[data-plugin-slug="mail"] [data-testid="plugin-tab-settings"]'
    kind: interactive
  - id: plugin-tab-loading
    selector: '[data-testid="plugin-tab-loading"]'
    kind: display
    optional: true # transient while the independent ESM is being fetched
  - id: hello-plugin-view
    selector: '[data-testid="hello-plugin-view"]'
    kind: display
  - id: hello-plugin-value
    selector: '[data-testid="hello-plugin-value"]'
    kind: interactive
  - id: hello-plugin-save
    selector: '[data-testid="hello-plugin-save"]'
    kind: interactive
  - id: hello-plugin-values
    selector: '[data-testid="hello-plugin-values"]'
    kind: display
  - id: hello-plugin-empty
    selector: '[data-testid="hello-plugin-empty"]'
    kind: display
  - id: hello-plugin-error
    selector: '[data-testid="hello-plugin-error"]'
    kind: display
    optional: true # shown only when an actual module request fails
  - id: hello-plugin-entry
    selector: '[data-testid="hello-plugin-entry"]'
    kind: display
-->

模块化运行时的可选插件扫描、manifest 校验、前端 chunk 加载、宿主监督、版本目录安装状态机和单体升级 journal 已建立基础契约；LanChat 已从产品、迁移和备份范围删除，模块商店设置入口已接入 native registry 的明确状态和旧版本升级预检状态，下载服务和具体插件迁移仍按设计文档 M0–M3 逐批交付。升级预检按实际记录区分 RDP/VNC/Servers，`server_configs` 按小写 `rdp` / `vnc` 分别归属 `rdp-server` / `vnc-server`，其余配置保留 `servers`；空表和 SSH 会话不推荐模块。`TC-MODULES-028/029` 分别覆盖混合服务端真实 SQLite/IPC 和明确 browser 模型、三项 pending、原配置与正常重启；同模块的多类旧数据仅列一次推荐，`TC-MODULES-030/031` 覆盖 RDP/VNC 会话与 RDP pin 的两个推荐、三项独立 pending，以及 native 原 pin/session 字节、正常重启和 browser reload；`TC-MODULES-025/026` 分别覆盖真实只读/pending/restart 与明确 browser 模型；`TC-MODULES-027` 仅在 GitHub 安装固定哈希的正式 0.5.10 并运行两次，由旧 binary 创建 schema，再以合成 SSH/VNC 行验证候选核心预检和 pending。027 独立核对完整旧会话与实际历史 chat/WAL 字节；Windows 旧 GUI-subsystem 进程明确作为强停恢复输入，候选核心重启必须正常退出并精确确认单个 Settings tab。此用例不代表候选安装包替换、真实 MFA exporter、激活或回滚已经通过。核心启动、删除、模块商店与升级预检回归见 `TC-MODULES-001`–`TC-MODULES-005`；`TC-MODULES-006` 保留 browser/native 未可信离线包拒绝，`TC-MODULES-007` 用生产固定公钥和 GitHub 官方签名 artifact 验证真实安装、宿主调用、启禁、重开、重启重验、篡改拒绝与卸载，并用独立 OS 非阻塞锁检查真实宿主 writer lease 的持有/释放；core 退出后 profile lease 的归属由三端真实进程 gate 另行证明。`TC-MODULES-008` 验证核心便签跨 renderer reload 与 registry 同时可用，`TC-MODULES-009` 验证 native 正常退出重启后便签和 registry 恢复，并只读真实 profile metadata，断言正常重启保留同一 generation。`TC-MODULES-010` 覆盖默认卸载取消/确认、原始数据和定位记录跨正常重启保留、可信重装不改数据、显式删除及重开设置后的真实状态；定位记录不授予执行/密钥权限，备份路径只能位于自身 data 子树。`TC-MODULES-011` 通过真实禁用和卸载后的手工任务，独立核验 v2 模块归档、SQLite WAL、源数据不变及正常重启；它不代表运行中 snapshot 协议或三态原生还原通过。`TC-MODULES-012` 验证官方签名 SDK 宿主真实写入、持有 writer 锁时的两次运行中快照、释放后继续写入与正常重启后的数据；独立核验归档 SQLite/WAL、hash、generation 与源字节，仍不代表真实 MFA 迁出或 applied restore。新用例未执行前不代表成功证据。

动态前端基础接入主窗和独立 WebView：共享 React SDK、owner-scoped IPC、仅 locator 的保存恢复、启禁撤销、缺失占位和重试。`TC-MODULES-016` 验证官方签名 ESM/相对资源、真实 host 写入、非活动草稿、reload、分离窗启禁同步和回挂；`TC-MODULES-017` 以明确 browser-only model 覆盖同类 renderer 流程，不代表验签或原生存储；`TC-MODULES-018` 独立篡改已安装前端，验证原生协议拒绝、错误隔离及恢复原字节后重试。它们尚待 matching runner，不将 MFA 产品入口迁出或 TASK-007 全部验收记为完成。

`TC-MODULES-027/040` 从真实安装的单体版打开旧 profile。027 自动安装 Hello 和 MFA，同时复核待迁移的 VNC journal 和旧文件。040 的日常回归使用 Hello 和 MFA。指定同源码的 `first_release_run` 后，040 自动安装该平台的全部首发业务模块，在商店卸载 Mail，重启后逐件核对剩余模块、下载次数、原有会话和历史文件。`TC-MODULES-041/045` 分别在 browser 和 native 检查新模块提示、名称和说明、稍后处理与之后主动安装。045 使用两份正式公钥可验证的 QA 目录，独立核对提示记录、实际请求、包摘要和 active 版本。

`TC-MODULES-046` 从旧配置直接打开后续签名目录，核对 MFA 自动安装，以及新增的 Hello 在用户确认前只展示名称和说明。随后确认安装 Hello，核对两份包与版本指针。

`TC-MODULES-047` 用含待应用备份的旧配置启动。检查原会话名称已从备份恢复，再核对首发签名目录的两份模块均自动安装。

`TC-MODULES-048` 从正式 Linux 旧版界面取得真实加密 MFA 和 Vault 数据，以 v2 暂存格式验证新配置启动恢复。用例核对已恢复的模块数据库摘要、模块缺失提示、正式签名包安装和启用，以及原账号的 HOTP 续号。

`TC-MODULES-049/050` 覆盖旧 Mail 会话的模块推荐。Native 核对多个账号只产生一条 pending 记录、原会话和自定义缓存保留，以及正常重启和重试后的 journal。Browser 核对重新加载设置后仍可处理同一条推荐。

Mail 的签名离线升级另由 GitHub 专项覆盖。用例在旧格式配置中准备默认和自定义缓存，验证配置占用拒绝、旧文件保留、迁移 journal 以及已安装宿主读取两份缓存。

Mail 宿主的跨进程用例还覆盖迁移后的完整归档原信。宿主按归档索引读取模块数据目录内的对象，校验原件后提供正文，并在重开后复核同一份原件。

Mail 0.1.23 的 TC-MODULES-079 通过阅读区发送临时接受邀请与已读回执，核对 SMTP 信封、原事件 UID、原邮件 Message-ID 和 IMAP 的已处理标志。TC-MAIL-INVITE-01 与 TC-MAIL-RECEIPT-01 在 Browser 和 Native 检查对应的可见状态及回复类型。

Mail 宿主跨进程用例在一份草稿写入期间提交第二份，核对单请求限制、重试及重开后的两份记录。TC-MODULES-077 在原生应用比对模块目录与旧缓存中的草稿，核对停用、重启宿主与投递后的同一行。TC-MODULES-078 验证模块启停后发件箱条目、收件人和发送时间。模板和发件箱的桌面入口由 `TC-MAIL-TEMPLATE-01` 和 `TC-MAIL-OUTBOX-01` 覆盖。

`TC-MODULES-052` 检查首次自动准备 Mail 后，商店展示下次启动导入的状态。Browser 刷新后状态保留，签名升级专项通过真实启动应用迁移。

`TC-MODULES-007/010/040/042` 观察真实版本目录删除。010 还确认取消永久删除时签名包和业务数据原样保留，确认后数据和定位记录消失。042 校验存在更新时卸载会释放宿主、清理所有版本并保留业务数据。043 使用浏览器模型检查取消永久删除和卸载后只提供主动安装。独立签名业务模块的双版本在线更新和离线安装、禁用和启用状态下的回滚、握手失败恢复、卸载与重装由 `TC-MODULES-103`（MFA）和 `TC-MODULES-107`–`115` 覆盖。`TC-MODULES-112/113` 检查 VNC/RDP 会话、分离窗口与输入，`TC-MODULES-114/115` 检查 RDP/VNC 服务端配置与监听释放。VNC Server 在 Linux 使用 `x11vnc`，在 Windows 和 macOS 的托管环境检查外部服务或系统共享指引。

原生还原确认的自动重启由 `TC-MODULES-033/034/035` 在 Linux、Windows 和 macOS 覆盖运行、禁用与卸载保留数据三态。用例通过界面创建配对备份，变更模块数据、HOTP 和主密码，再用原生还原对话框拒绝旧密码、接受当前密码。探针观察旧进程正常退出、新进程 PID 和启动时间、可执行文件和 QA 隔离目录，再连接应用重启后的 WebView。还原后核验模块行、active 指针、generation、writer lease、原密码和 HOTP 755224。Browser `TC-BACKUP-RESTORE-001` 覆盖确认、密码错误和重复提交。独立 signed MFA 宿主在运行、禁用与卸载保留数据三态下的自动还原重启由 `TC-MODULES-104/105/106` 在 Linux、Windows 和 macOS 覆盖，核验配对 v2 备份、旧主密码拒止、`generation` 递增、`active.json` 不变与重启后 HOTP 连续性。

> 本文档基于当前仓库代码、稳定 `data-testid` 目录和自动化用例维护，**仅记录已实现并接入主流程的功能**。架构与现状索引见 `DESIGN.md`、`IMPLEMENTATION_PLAN.md`。
> 标记说明：
> - ✅ 已完成
> - 🟡 已部分完成（关键路径可用，仍有未覆盖的能力，列出具体范围）
> - 未完成的能力不写入本文档（详见各 plan 文档的待办项）
> 当前对照版本：以本仓库 `package.json` 的 `0.4.9` 为准；下方历史版本记录仅用于追溯用例来源。

---

## 1. 应用框架与主界面

### 1.10 WebView 退出检测与有限恢复 🟡

<!-- feature
id: F1.10
status: partial
area: main/recovery
components: [RecoveryWorkspace, RecoveryTerminalOutput, RecoveryBackgroundStatus, AppCrash]
files:
  - src/main.tsx
  - src/lib/runtimeRecovery.ts
  - src/lib/recoveryTerminal.ts
  - src/lib/recoveryPolicy.ts
  - src/lib/frontendDiagnostics.ts
  - src/components/recovery/AppCrash.tsx
  - src/components/recovery/RecoveryWorkspace.tsx
  - src/components/recovery/RecoveryTerminalOutput.tsx
  - src/components/recovery/RecoveryBackgroundStatus.tsx
  - src-tauri/src/app_exit.rs
  - src-tauri/src/screenshot/recovery_file.rs
  - src-tauri/src/webview_recovery/mod.rs
  - src-tauri/src/webview_recovery/lifecycle.rs
  - src-tauri/src/webview_recovery/diagnostics.rs
  - src-tauri/src/webview_recovery/frontend_diagnostics.rs
controls:
  - id: recovery-page
    selector: '[data-testid="recovery-page"]'
    kind: display
  - id: recovery-view-menu
    selector: '[data-testid="recovery-view-menu"]'
    kind: interactive
  - id: recovery-zoom-in
    selector: '[data-testid="recovery-zoom-in"]'
    kind: interactive
  - id: recovery-zoom-out
    selector: '[data-testid="recovery-zoom-out"]'
    kind: interactive
  - id: recovery-zoom-reset
    selector: '[data-testid="recovery-zoom-reset"]'
    kind: interactive
  - id: recovery-background-refresh
    selector: '[data-testid="recovery-background-refresh"]'
    kind: interactive
  - id: recovery-background-status
    selector: '[data-testid="recovery-background-status"]'
    kind: display
  - id: recovery-workspace
    selector: '[data-testid="recovery-workspace"]'
    kind: display
  - id: recovery-handshake
    selector: '[data-testid="recovery-handshake"]'
    kind: display
  - id: recovery-limitations
    selector: '[data-testid="recovery-limitations"]'
    kind: display
  - id: recovery-missing
    selector: '[data-testid="recovery-missing"]'
    kind: display
  - id: recovery-tab
    selector: '[data-testid="recovery-tab"]'
    kind: interactive
  - id: recovery-detail
    selector: '[data-testid="recovery-detail"]'
    kind: display
  - id: recovery-kind
    selector: '[data-testid="recovery-kind"]'
    kind: display
  - id: recovery-policy
    selector: '[data-testid="recovery-policy"]'
    kind: display
  - id: recovery-terminal-id
    selector: '[data-testid="recovery-terminal-id"]'
    kind: display
  - id: recovery-unknown
    selector: '[data-testid="recovery-unknown"]'
    kind: display
  - id: recovery-mail-warning
    selector: '[data-testid="recovery-mail-warning"]'
    kind: display
  - id: recovery-observe
    selector: '[data-testid="recovery-observe"]'
    kind: interactive
  - id: recovery-output-status
    selector: '[data-testid="recovery-output-status"]'
    kind: display
  - id: recovery-output
    selector: '[data-testid="recovery-output"]'
    kind: display
  - id: app-crash
    selector: '[data-testid="app-crash"]'
    kind: display
  - id: app-crash-title
    selector: '[data-testid="app-crash-title"]'
    kind: display
  - id: app-crash-description
    selector: '[data-testid="app-crash-description"]'
    kind: display
  - id: app-crash-next-step
    selector: '[data-testid="app-crash-next-step"]'
    kind: display
  - id: app-crash-reload
    selector: '[data-testid="app-crash-reload"]'
    kind: interactive
  - id: app-crash-reload-cooldown
    selector: '[data-testid="app-crash-reload-cooldown"]'
    kind: display
  - id: app-crash-copy
    selector: '[data-testid="app-crash-copy"]'
    kind: interactive
  - id: app-crash-copy-status
    selector: '[data-testid="app-crash-copy-status"]'
    kind: display
  - id: app-crash-detail
    selector: '[data-testid="app-crash-detail"]'
    kind: display
-->

原生 main/普通分离/SFTP 监听退出，保留后台并撤销受影响输出订阅；
手动重试先完成实例/代次握手，恢复标签说明，可只读接回原终端后续输出。
白屏时启用系统标题栏，关闭按钮可再次打开原生重试/保留后台/安全退出选项；
退出复用 SocksCap 清理，录屏收尾后保存到持久目录并提示路径。
后台工具状态支持显式查询 Servers、隧道、SocksCap，无自动轮询或启动操作。
所有业务页恢复期间不挂载，21种标签都有受限说明，不重发 SQL/邮件/传输/AI/宏。
自动重载、交互式终端画面和客户端自动重连未启用；原生、性能、三端用例未执行。
用例与限制见 `docs-issue/webview-renderer-crash-recovery/test-cases.md`。

### 1.1 工程基座 ✅
- Tauri 2 + React 19 + TypeScript + Vite 桌面工程已搭建
- Rust 后端模块拆分：`terminal / session / filebrowser / tunnel / appearance / config / state`
- 前端目录拆分：`components / layouts / lib / stores / hooks / stubs / types`
- 同时支持 **Tauri 桌面打包模式** 与 **Vite 浏览器开发预览模式**（通过 `TAURI_ENV_PLATFORM` 自动切换 stub/真实后端）

### 1.11 Tao Home 聊天首页 🟡

<!-- feature
id: F1.11
status: partial
area: tao/home
components:
- TaoHomeHost
- TaoAiChat
- DockRow
- HistoryPopover
- SearchPanel
files:
- src/components/tao/home/TaoHomeHost.tsx
- src/components/tao/home/DockRow.tsx
- src/components/tao/home/HistoryPopover.tsx
- src/components/tao/home/threadHistoryStorage.ts
- src/components/tao/home/useThreadHistory.ts
- src/components/tao/ai-chat/TaoAiChat.tsx
- src/components/tao/ai-chat/Composer.tsx
- src/components/tao/ai-chat/TopBar.tsx
- src/components/tao/ai-chat/SidePanel.tsx
- src/components/tao/ai-chat/sidePanelTabs.tsx
- src/components/tao/ai-chat/useSidePanelResize.ts
- src/components/tao/ai-chat/useChatFeedScroll.ts
- src/components/tao/ai-chat/actionLifecycle.ts
- src/components/tao/ai-chat/HandoffControls.tsx
- src/components/tao/ai-chat/handoff.ts
- src/components/tao/home/SuggestionRow.tsx
- src/components/tao/search/SearchPanel.tsx
- src/styles/taoHome.css
- src/styles/taoHomeLayout.css
- src/styles/taoHistory.css
controls:
- id: tao-home-history-refresh
  selector: '[data-testid="tao-home-history-refresh"]'
  kind: interactive
- id: tao-home-history-loading
  selector: '[data-testid="tao-home-history-loading"]'
  kind: display
  optional: true
- id: tao-home-history-error
  selector: '[data-testid="tao-home-history-error"]'
  kind: display
  optional: true
- id: tao-home-provider
  selector: '[data-testid="tao-home-provider"]'
  kind: interactive
- id: tao-home-reasoning-effort
  selector: '[data-testid="tao-home-reasoning-effort"]'
  kind: interactive
  optional: true
- id: tao-home-capability-model-deepseek-flash
  selector: '[data-testid="tao-home-capability-model-deepseek-flash"]'
  kind: interactive
  optional: true
- id: tao-home-capability-model-deepseek-v4.1-flash
  selector: '[data-testid="tao-home-capability-model-deepseek-v4.1-flash"]'
  kind: interactive
  optional: true
- id: tao-home-handoff-confirm
  selector: '[data-testid="tao-home-handoff-confirm"]'
  kind: interactive
  optional: true
- id: tao-home-handoff-return
  selector: '[data-testid="tao-home-handoff-return"]'
  kind: interactive
  optional: true
- id: tao-home-message-codex
  selector: '[data-testid="tao-home-message-codex"]'
  kind: interactive
  optional: true
- id: tao-home-message-claude
  selector: '[data-testid="tao-home-message-claude"]'
  kind: interactive
  optional: true
- id: tao-home-message-acp
  selector: '[data-testid="tao-home-message-acp"]'
  kind: interactive
  optional: true
- id: tao-home-action-card
  selector: '[data-testid="tao-home-action-card"]'
  kind: interactive
  optional: true
- id: tao-home-action-result
  selector: '[data-testid="tao-home-action-result"]'
  kind: display
  optional: true
- id: tao-home-action-content
  selector: '[data-testid="tao-home-action-content"]'
  kind: display
  optional: true
- id: tao-home-action-undo
  selector: '[data-testid="tao-home-action-undo"]'
  kind: interactive
  optional: true
- id: tao-home-action-stop
  selector: '[data-testid="tao-home-action-stop"]'
  kind: interactive
  optional: true
- id: tao-home-host
  selector: '[data-testid="tao-home-host"]'
  kind: display
- id: tao-home-topbar
  selector: '[data-testid="tao-home-topbar"]'
  kind: display
- id: tao-home-mode-ask
  selector: '[data-testid="tao-home-mode-ask"]'
  kind: interactive
- id: tao-home-mode-do
  selector: '[data-testid="tao-home-mode-do"]'
  kind: interactive
- id: tao-home-mode-research
  selector: '[data-testid="tao-home-mode-research"]'
  kind: interactive
- id: tao-home-connect-card
  selector: '[data-testid="tao-home-connect-card"]'
  kind: display
- id: tao-home-open-settings
  selector: '[data-testid="tao-home-open-settings"]'
  kind: interactive
- id: tao-settings-heading
  selector: '#tao-settings-heading'
  kind: display
- id: tao-home-composer
  selector: '[data-testid="tao-home-composer"]'
  kind: display
- id: tao-home-feed
  selector: '[data-testid="tao-home-feed"]'
  kind: display
- id: tao-home-markdown-reply
  selector: '[data-testid="tao-home-markdown-reply"]'
  aliases: ['.tao-home-message.assistant:nth-child(4) .tao-home-message-markdown']
  kind: display
  optional: true
- id: tao-home-markdown-heading
  selector: '[data-testid="tao-home-markdown-reply"] h2'
  kind: display
  optional: true
- id: tao-home-message-user
  selector: '[data-testid="tao-home-message-user"]'
  kind: display
  optional: true
- id: tao-home-composer-input
  selector: '[data-testid="tao-home-composer-input"]'
  kind: interactive
- id: tao-home-binding-bar
  selector: '[data-testid="tao-home-binding-bar"]'
  kind: display
- id: tao-home-dock-row
  selector: '[data-testid="tao-home-dock-row"]'
  kind: display
- id: tao-home-history
  selector: '[data-testid="tao-home-history"]'
  kind: interactive
- id: tao-home-history-popover
  selector: '[data-testid="tao-home-history-popover"]'
  kind: display
- id: tao-home-history-delete
  selector: '[data-testid="tao-home-history-delete"]'
  kind: interactive
- id: tao-home-history-restore
  selector: '[data-testid="tao-home-history-restore"]'
  kind: interactive
- id: tao-home-history-tab-chat
  selector: '[data-testid="tao-home-history-tab-chat"]'
  kind: interactive
- id: tao-home-history-tab-sessions
  selector: '[data-testid="tao-home-history-tab-sessions"]'
  kind: interactive
- id: tao-home-history-tab-workspaces
  selector: '[data-testid="tao-home-history-tab-workspaces"]'
  kind: interactive
- id: tao-home-history-tab-directories
  selector: '[data-testid="tao-home-history-tab-directories"]'
  kind: interactive
- id: tao-home-history-search
  selector: '[data-testid="tao-home-history-search"]'
  kind: interactive
- id: tao-home-local-terminal
  selector: '[data-testid="tao-home-local-terminal"]'
  kind: interactive
- id: tao-home-wsl
  selector: '[data-testid="tao-home-wsl"]'
  # Conditional native control: when WSL is unavailable the required behavior
  # is absence, so the availability case covers it as a display control. A
  # platform fixture with a real distro can promote this to an interaction
  # check without making unsupported browser runs claim a click.
  kind: display
  optional: true
- id: tao-home-new-session
  selector: '[data-testid="tao-home-new-session"]'
  kind: interactive
- id: tao-home-new-workspace
  selector: '[data-testid="tao-home-new-workspace"]'
  kind: interactive
- id: tao-home-dock-more
  selector: '[data-testid="tao-home-dock-more"]'
  kind: interactive
- id: tao-home-search
  selector: '[data-testid="tao-home-search"]'
  kind: interactive
- id: tao-home-search-panel
  selector: '[data-testid="tao-home-search-panel"]'
  kind: display
- id: tao-home-search-input
  selector: '[data-testid="tao-home-search-input"]'
  kind: interactive
- id: tao-home-demo-toggle
  selector: '[data-testid="tao-home-demo-toggle"]'
  kind: interactive
- id: tao-home-new-chat
  selector: '[data-testid="tao-home-new-chat"]'
  kind: interactive
- id: tao-home-side-toggle
  selector: '[data-testid="tao-home-side-toggle"]'
  kind: interactive
- id: tao-home-capabilities
  selector: '[data-testid="tao-home-capabilities"]'
  kind: interactive
- id: tao-home-plus
  selector: '[data-testid="tao-home-plus"]'
  kind: interactive
- id: tao-home-voice
  selector: '[data-testid="tao-home-voice"]'
  kind: interactive
- id: tao-home-shell-menu
  selector: '[data-testid="tao-home-shell-menu"]'
  kind: interactive
- id: tao-home-shell-options
  selector: '[data-testid="tao-home-shell-options"]'
  kind: interactive
- id: tao-home-history-sort
  selector: '[data-testid="tao-home-history-sort"]'
  kind: interactive
- id: tao-home-history-sort-options
  selector: '[data-testid="tao-home-history-sort-options"]'
  kind: display
- id: tao-home-side-panel
  selector: '[data-testid="tao-home-side-panel"]'
  kind: display
- id: tao-home-files
  selector: '[data-testid="tao-home-files"]'
  kind: display
- id: tao-home-workflows
  selector: '[data-testid="tao-home-workflows"]'
  kind: display
- id: tao-home-speech
  selector: '[data-testid="tao-home-speech"]'
  kind: display
- id: tao-home-binding-workspace
  selector: '[data-testid="tao-home-binding-workspace"]'
  kind: interactive
- id: tao-home-binding-option
  selector: '[data-testid="tao-home-binding-option"]'
  aliases:
  - 'xpath=(//*[@data-testid="tao-home-binding-option"])[1]'
  - 'xpath=(//*[@data-testid="tao-home-binding-option"])[2]'
  kind: interactive
- id: tao-home-context-chips
  selector: '[data-testid="tao-home-context-chips"]'
  kind: display
- id: tao-home-binding-cite
  selector: '[data-testid="tao-home-binding-cite"]'
  kind: interactive
- id: tao-home-binding-unbind
  selector: '[data-testid="tao-home-binding-unbind"]'
  kind: interactive
- id: tao-home-popup
  selector: '[role="dialog"]'
  kind: display
- id: tao-home-popup-attach-file
  selector: '[role="dialog"] button:has-text("Attach file")'
  kind: interactive
- id: tao-home-popup-workflows
  selector: '[role="dialog"] button:has-text("Skills / workflows")'
  kind: interactive
- id: tao-home-popup-thinking
  selector: '[role="dialog"] button:has-text("Thinking")'
  kind: interactive
- id: tao-home-popup-web
  selector: '[role="dialog"] button:has-text("Web")'
  kind: interactive
- id: tao-home-popup-shell-home
  selector: 'xpath=//*[@role="dialog"]//button[normalize-space(.)="Open home directory"]'
  kind: interactive
- id: tao-home-send
  selector: '[data-testid="tao-home-send"]'
  kind: interactive
- id: tao-home-stop
  selector: '[data-testid="tao-home-stop"]'
  kind: interactive
- id: tao-home-message-list
  selector: '[data-testid="tao-home-message-list"]'
  kind: display
- id: tao-home-message-assistant
  selector: '[data-testid="tao-home-message-assistant"]'
  kind: display
- id: tao-home-message-edit
  selector: '[data-testid="tao-home-message-edit"]'
  kind: interactive
- id: tao-home-message-regenerate
  selector: '[data-testid="tao-home-message-regenerate"]'
  kind: interactive
- id: tao-home-message-branch
  selector: '[data-testid="tao-home-message-branch"]'
  kind: interactive
- id: tao-home-error-state
  selector: '[data-testid="tao-home-error-state"]'
  kind: display
- id: tao-home-retry
  selector: '[data-testid="tao-home-retry"]'
  kind: interactive
- id: tao-home-vault-locked
  selector: '[data-testid="tao-home-vault-locked"]'
  kind: display
- id: tao-home-vault-dismiss
  selector: '[data-testid="tao-home-vault-dismiss"]'
  kind: interactive
- id: tao-home-vault-notice
  selector: '[data-testid="tao-home-vault-notice"]'
  kind: display
- id: tao-home-vault-unlock
  selector: '[data-testid="tao-home-vault-unlock"]'
  kind: interactive
- id: tao-home-continue
  selector: '[data-testid="tao-home-continue"]'
  kind: interactive
- id: tao-home-regenerate
  selector: '[data-testid="tao-home-regenerate"]'
  kind: interactive
  optional: true
- id: tao-home-stopped-state
  selector: '[data-testid="tao-home-stopped-state"]'
  kind: display
  optional: true
- id: tao-settings
  selector: '[data-testid="tao-settings"]'
  kind: display
- id: tao-settings-provider
  selector: '[data-testid="tao-settings-provider"]'
  kind: interactive
- id: tao-settings-model
  selector: '[data-testid="tao-settings-model"]'
  kind: interactive
- id: tao-settings-cost
  selector: '[data-testid="tao-settings-cost"]'
  kind: interactive
- id: tao-privacy-summary
  selector: '[data-testid="tao-privacy-summary"]'
  kind: display
  optional: true
- id: tao-settings-thinking
  selector: '[data-testid="tao-settings-thinking"]'
  kind: interactive
  optional: true
- id: tao-settings-web
  selector: '[data-testid="tao-settings-web"]'
  kind: interactive
  optional: true
- id: tao-search-sources
  selector: '[data-testid="tao-search-sources"]'
  kind: interactive
  optional: true
- id: tao-search-sources-menu
  selector: '[data-testid="tao-search-sources-menu"]'
  kind: display
  optional: true
- id: tao-search-source-sql
  selector: '[data-testid="tao-search-source-sql"]'
  kind: interactive
  optional: true
- id: tao-search-source-groups
  selector: '[data-testid="tao-search-source-groups"]'
  kind: interactive
  optional: true
- id: tao-search-source-file_contents
  selector: '[data-testid="tao-search-source-file_contents"]'
  kind: interactive
  optional: true
- id: llm-add-custom-provider
  selector: '[data-testid="llm-add-custom-provider"]'
  kind: interactive
  optional: true
- id: llm-custom-toggle
  selector: '[data-testid="llm-custom-toggle"]'
  kind: interactive
  optional: true
- id: llm-custom-fields
  selector: '[data-testid="llm-custom-fields"]'
  kind: display
  optional: true
- id: llm-custom-name
  selector: '[data-testid="llm-custom-name"]'
  kind: interactive
  optional: true
- id: llm-custom-protocol
  selector: '[data-testid="llm-custom-protocol"]'
  kind: interactive
  optional: true
- id: llm-custom-add-model
  selector: '[data-testid="llm-custom-add-model"]'
  kind: interactive
  optional: true
- id: llm-custom-model-row
  selector: '[data-testid="llm-custom-model-row"]'
  kind: display
  optional: true
- id: llm-custom-model-id
  selector: '[data-testid="llm-custom-model-id"]'
  kind: interactive
  optional: true
- id: llm-custom-context
  selector: '[data-testid="llm-custom-context"]'
  kind: interactive
  optional: true
- id: llm-custom-max-output
  selector: '[data-testid="llm-custom-max-output"]'
  kind: interactive
  optional: true
- id: llm-custom-multimodal
  selector: '[data-testid="llm-custom-multimodal"]'
  kind: interactive
  optional: true
- id: llm-custom-native-search
  selector: '[data-testid="llm-custom-native-search"]'
  kind: interactive
  optional: true
- id: llm-custom-default-model
  selector: '[data-testid="llm-custom-default-model"]'
  kind: interactive
  optional: true
- id: llm-custom-remove-model
  selector: '[data-testid="llm-custom-remove-model"]'
  kind: interactive
  optional: true
- id: llm-custom-remove
  selector: '[data-testid="llm-custom-remove"]'
  kind: interactive
  optional: true
- id: llm-custom-effort-high
  selector: '[data-testid="llm-custom-effort-high"]'
  kind: interactive
  optional: true
- id: llm-custom-effort-xhigh
  selector: '[data-testid="llm-custom-effort-xhigh"]'
  kind: interactive
  optional: true
- id: tao-settings-tts
  selector: '[data-testid="tao-settings-tts"]'
  kind: interactive
- id: tao-home-model
  selector: '[data-testid="tao-home-model"]'
  kind: interactive
- id: tao-shared-provider-proxy
  selector: '[data-provider="deepseek-app"] [data-testid="llm-proxy-mode"]'
  kind: interactive
- id: tao-shared-provider-row
  selector: '[data-provider="deepseek-app"] > div'
  kind: interactive
- id: tao-local-provider-row
  selector: '[data-provider="local"] > div'
  kind: interactive
- id: tao-local-provider-model
  selector: '[data-provider="local"] [data-testid="llm-provider-model"]'
  kind: interactive
- id: tao-file-choose
  selector: '[data-testid="tao-home-file-choose"]'
  kind: interactive
  optional: true
- id: tao-file-context-chip
  selector: '.tao-home-context-chip'
  kind: display
  optional: true
- id: retired-tao-settings-save
  selector: '[data-testid="tao-settings-save"]'
  kind: interactive
  optional: true
- id: retired-tao-settings-key
  selector: '[data-testid="tao-settings-key"]'
  kind: interactive
  optional: true
- id: tao-shared-config-status
  selector: '[data-testid="llm-providers-status"]'
  kind: display
- id: tao-home-capabilities-dialog
  selector: '[role="dialog"][aria-label="模型与能力"]'
  kind: display
- id: tao-home-capability-model-v4
  selector: '[role="dialog"][aria-label="模型与能力"] button:has-text("deepseek-v4-pro")'
  kind: interactive
- id: tao-home-history-row
  selector: '[data-testid="tao-home-history-row"]'
  kind: interactive
- id: tao-home-context-preview
  selector: '.tao-home-context-preview'
  kind: display
- id: tao-home-capability-model-deepseek-v4-pro
  selector: '[data-testid="tao-home-capability-model-deepseek-v4-pro"]'
  kind: interactive
- id: tao-home-capability-thinking
  selector: '[data-testid="tao-home-capability-thinking"]'
  kind: interactive
- id: tao-home-capability-web
  selector: '[data-testid="tao-home-capability-web"]'
  kind: interactive
- id: tao-home-context-attach
  selector: '[data-testid="tao-home-context-attach"]'
  kind: interactive
- id: tao-home-context-workflows
  selector: '[data-testid="tao-home-context-workflows"]'
  kind: interactive
- id: tao-home-suggestions
  selector: '[data-testid="tao-home-suggestions"]'
  kind: display
- id: tao-home-side-tab-sources
  selector: '[data-testid="tao-home-side-tab-sources"]'
  kind: interactive
- id: tao-home-side-tab-files
  selector: '[data-testid="tao-home-side-tab-files"]'
  kind: interactive
- id: tao-home-side-tab-artifacts
  selector: '[data-testid="tao-home-side-tab-artifacts"]'
  kind: interactive
- id: tao-home-side-tab-workflows
  selector: '[data-testid="tao-home-side-tab-workflows"]'
  kind: interactive
- id: tao-home-side-tab-voice
  selector: '[data-testid="tao-home-side-tab-voice"]'
  kind: interactive
- id: tao-home-side-tab-archive
  selector: '[data-testid="tao-home-side-tab-archive"]'
  kind: interactive
- id: tao-home-side-tab-memory
  selector: '[data-testid="tao-home-side-tab-memory"]'
  kind: interactive
- id: tao-home-side-tab-skills
  selector: '[data-testid="tao-home-side-tab-skills"]'
  kind: interactive
- id: tao-home-side-resize
  selector: '[data-testid="tao-home-side-resize"]'
  kind: interactive
- id: tao-home-chat-column
  selector: '[data-testid="tao-home-chat-column"]'
  kind: display
- id: tao-home-body
  selector: '[data-testid="tao-home-body"]'
  kind: display
- id: tao-home-memory-export
  selector: '[data-testid="tao-home-memory-export"]'
  kind: interactive
- id: tao-home-memory-entry
  selector: '[data-testid="tao-home-memory-entry"]'
  kind: display
- id: tao-home-memory-content
  selector: '[data-testid="tao-home-memory-content"]'
  kind: interactive
- id: tao-home-memory-save
  selector: '[data-testid="tao-home-memory-save"]'
  kind: interactive
- id: tao-home-memory-cancel
  selector: '[data-testid="tao-home-memory-cancel"]'
  kind: interactive
- id: tao-home-memory-edit
  selector: '[data-testid="tao-home-memory-edit"]'
  kind: interactive
- id: tao-home-memory-delete
  selector: '[data-testid="tao-home-memory-delete"]'
  kind: interactive
- id: tao-home-history-empty
  selector: '.tao-home-history-empty'
  kind: display
- id: tao-home-history-new-chat
  selector: '.tao-home-history-footer button:first-child'
  kind: interactive
- id: tao-home-history-close
  selector: '.tao-home-history-header button'
  kind: interactive
- id: tao-home-search-close
  selector: '.tao-home-search-title button'
  kind: interactive
- id: tao-home-launched-terminal-content
  selector: '.xterm-screen'
  kind: display
- id: tao-home-dock-directory
  selector: '[data-testid="tao-home-dock-directory"]'
  kind: interactive
- id: tao-home-dock-mail
  selector: '[data-testid="tao-home-dock-mail"]'
  kind: interactive
- id: tao-home-dock-session
  selector: '[data-testid="tao-home-dock-session"]'
  kind: interactive
- id: tao-home-dock-settings
  selector: '[data-testid="tao-home-dock-settings"]'
  kind: interactive
- id: tao-home-context-local
  selector: '[data-testid="tao-home-context-local"]'
  kind: interactive
- id: tao-home-search-filter-all
  selector: '[data-testid="tao-home-search-filter-all"]'
  kind: interactive
- id: tao-home-search-filter-session
  selector: '[data-testid="tao-home-search-filter-session"]'
  kind: interactive
- id: tao-home-search-filter-workspace
  selector: '[data-testid="tao-home-search-filter-workspace"]'
  kind: interactive
- id: tao-home-search-filter-thread
  selector: '[data-testid="tao-home-search-filter-thread"]'
  kind: interactive
- id: tao-home-search-filter-command
  selector: '[data-testid="tao-home-search-filter-command"]'
  kind: interactive
- id: tao-home-search-filter-sql
  selector: '[data-testid="tao-home-search-filter-sql"]'
  kind: interactive
- id: tao-home-search-filter-note
  selector: '[data-testid="tao-home-search-filter-note"]'
  kind: interactive
-->

TC-WELCOME-RS-02 和 TC-WELCOME-RS-N-05 验证 Home 顶部的恢复入口、键盘启动、真实 PTY 的重启恢复与重复定位。TC-TAO-HOME-048 验证美元费用阈值和本地检索来源下拉多选。TC-TAO-HOME-049/050 验证自定义 Provider 的模型配置、保存以及三个协议的实际请求。

Tao Home 将问、做、深研三种模式、绑定栏、Composer、消息状态、历史快捷行与本地资料搜索组合为独立宿主；首页入口移除 LAN 聊天，WSL 只在检测到可用发行版时显示。用例 `TC-TAO-HOME-001` 覆盖无 Key 空态、模式切换、历史三页签、搜索快捷键和托管 WebView smoke。

商业 DeepSeek 实测由临时 Key 显式启用：`TC-TAO-HOME-005` 覆盖单轮真实请求，
`TC-TAO-HOME-011` 从原生 UI 覆盖多轮 token 回忆、语言切换保留草稿、重新生成、新建对话与停止。
后者最多四次付费请求；仅明确的 401/403/Key 过期可提前记为凭据检查成功，其他错误不豁免。
`TC-TAO-HOME-013` 最多三次真实请求，验证 Markdown 标题/表格/代码、native 分支上下文、
原会话与分支的历史和草稿隔离；均仅使用本机临时 Key，不发送到 hosted workflow。
`TC-TAO-HOME-014` 通过真实 Windows 文件选择器取消/选择 PNG、JPEG、WebP，验证原生上传进度与图片中未在提示词透露的随机数字/颜色识别；最多三次商业对话请求。
`TC-TAO-HOME-015..023` 补充真实代码校验/复制/Mermaid、Flash/Pro 与三种模式、思考/搜索/读链接、显式本地引用与动作确认/撤销、编辑分支与 Stop/Continue、正常 native 重启、附件复用/删除/失败恢复、代码/PDF 内容识别、Markdown/ZIP 导出导入、辅助面板与多线程后台流。每项执行结果及未覆盖边界以 `native-expansion-2026-11-16.md` 的实际回执为准，登记用例不代表通过。文件选择器同时列出后端支持的 Office、文本和代码扩展名。
侧栏以实际左右布局挤压聊天区，顶部单个图标直接开关并记住上次页签/宽度；
`TC-TAO-HOME-007/012` 覆盖真实拖拽、键盘调整、中英文单行建议与窄窗口布局。

### 1.2 主窗口三栏布局 ✅

<!-- feature
id: F1.2
status: done
area: main
components: [MainLayout, MenuBar, Ribbon, QuickConnect, Sidebar, TabBar, StatusBar]
files:
- src/layouts/MainLayout.tsx
- src/components/terminal/panel/viewportTargetParser.ts
- src/components/terminal/panel/useViewportTargets.ts
- src-tauri/src/filebrowser/terminal_paths.rs
controls:
- id: network-tools
  selector: '[data-testid="sidebar-tool-network-tools"]'
  kind: interactive
  # MainLayout owns layout-level chrome only; menu/ribbon/sidebar/quick-connect testids belong to their own features.
  # Ribbon and QuickConnect are hidden by default and can be enabled from View.
- id: collapsed-sidebar-rail
  selector: '[data-testid="collapsed-sidebar-rail"]'
  kind: interactive
  optional: true         # only when sidebar collapsed
- id: expanded-sidebar-panel
  selector: '[data-testid="expanded-sidebar-panel"]'
  kind: display
  optional: true
- id: sidebar-tool-window-rail        # ED-PARITY-027: the active tab's tool window bar inside the collapsed rail
  selector: '[data-testid="sidebar-tool-window-rail"]'
  kind: display
  optional: true
  aliases:
  - '[data-testid="sidebar-rail"]'
- id: sidebar-resize-handle
  selector: '[data-testid="main-sidebar-resize-handle"]'
  kind: display      # drag handle — meaningless to click; existence is the assertion
- id: sidebar-rail-menu-show-names
  selector: '[data-testid="sidebar-rail-menu-show-names"]'
  kind: interactive
  optional: true
- id: sidebar-rail-resize
  selector: '[data-testid="sidebar-rail-resize"]'
  kind: interactive
  optional: true         # visible while tool window names are shown
-->

- 顶部菜单栏 `MenuBar`（File/Edit/View/Sessions/Tools/Help）
- Ribbon 工具条 `Ribbon`（Session、Servers、Tools、View、Split、MultiExec、Tunneling、Packages、Settings、Help、X server、Exit）
- 地址栏式快速连接 `QuickConnect`
- 左侧可拖拽/可折叠 Sidebar
- 中间 Tab 栏 + 内容区
- 底部状态栏 `StatusBar`（活跃连接数、当前应用主题、状态消息）
- 侧边栏宽度通过 `react-resizable-panels` 持久化
- Sessions/Tools/Settings 常驻图标按钮与 Code Workspace/SFTP 工具窗口共用名称显示设置和按钮样式；左栏空白处、常驻按钮和设置按钮均可右键切换名称，键盘 Enter/Space 可展开或收起。欢迎页、各类标签及侧栏展开/折叠状态下，显示名称时均可从整条左栏的内侧边缘拖动宽度，也可用左右方向键调整；宽度与名称设置共享并持久化。左下角移除独立 Git panel action，避免重复入口。

### 1.3 自定义标题栏与窗口控制 ✅

<!-- feature
id: F1.3
status: done
area: main/window
components: [MainLayoutView, WindowControls, WindowResizeHandles, TitleBarTrayControls]
files:
  - src/layouts/main/MainLayoutView.tsx
  - src/styles/platform.css
  - src/components/tabbar/ControlBar.tsx
  - src/components/window/WindowResizeHandles.tsx
  - src/lib/windowDrag.ts
  - src/components/window/WindowControls.tsx
  - src/components/window/TitleBarTrayControls.tsx
controls:
  - id: native-titlebar
    selector: '.taomni-native-titlebar'
    kind: display    # macOS desktop overlay clearance; TC-MAC-002 reaches this runtime
  - id: titlebar
    selector: '[data-testid="app-titlebar"]'
    kind: display
  - id: tray
    selector: '[data-testid="control-bar"] [data-testid="platform-toolbar-actions"]'
    kind: display
  - id: control-bar
    selector: '[data-testid="control-bar"]'
    kind: display
  - id: tab-action-slot               # active tab's actions (Capture, Detach, …) in the control bar
    selector: '[data-testid="tab-action-slot"]'
    kind: display
    optional: true
  - id: main-window-top-drag-region
    selector: '[data-testid="main-window-top-drag-region"]'
    kind: display    # shared frame move target; native checks actual displacement
  - id: titlebar-actions-more
    selector: '[data-testid="titlebar-actions-more"]'
    kind: interactive
    # TC-100 opens this menu in Sessions.
  - id: theme-cycle
    selector: '[data-testid="theme-cycle"]'
    kind: interactive
  # compact-toggle removed from the product together with compact mode (F1.4).
  - id: split-view             # toggles terminal split view (lives in title bar tray)
    selector: '[data-testid="tab-split-view"]'
    kind: interactive
  - id: multiexec-toggle       # toggles MultiExec (lives in title bar tray)
    selector: '[data-testid="tab-multiexec-toggle"]'
    kind: interactive
  # language-switcher control is owned by F-I18n-1; the tray simply hosts the
  # button. Putting it both places would create a duplicate-selector lint
  # error, so this feature only documents that the title bar is its mount
  # point in prose below.
  - id: window-controls
    selector: '[data-testid="window-controls"]'
    kind: display
  - id: window-min
    selector: '[data-testid="window-min"]'
    kind: display    # clicking would minimize the window — assertion of presence is the right check
  - id: window-max
    selector: '[data-testid="window-max"]'
    kind: display    # clicking would maximize/restore the window
  - id: window-close
    selector: '[data-testid="window-close"]'
    kind: display    # clicking would close the window and abort the test
-->

- Windows/Linux 使用无 decorations 的窗口与前端 `WindowControls`（最小化 / 最大化 / 关闭）；macOS 桌面启用原生 decorations、Overlay 标题栏和三色窗口按钮，隐藏前端窗口按钮与缩放边缘。macOS 浏览器预览同样不显示这些前端窗口按钮。
- macOS 桌面在 workbench 外单独预留 28 CSS px 顶部区域，避免原生按钮与导航条/工具栏重叠；浏览器预览没有该区域。`TC-MAC-002` 验证实际 WKWebView 中的预留、模式/侧栏切换和主题；`TC-WS-083` 保留 Home 卡片/工具栏回归。
- 主窗口最上方保留 4px 拖动区，外侧 2px 保留给窗口缩放，左上角不再显示拖动按钮。
- 标题栏操作区 `PlatformToolbarActions` 按 Home / Sessions / Workspaces / Tools 排列导航、布局、搜索、大预览和更多操作；语音 (PTT) 保留在 `More window actions`，主题与语言入口移至主导航条。
- `WindowResizeHandles` 在 Windows/Linux 无 decorations 模式下提供 8 向窗口缩放（North/South/East/West/四个角）；macOS 通过系统窗口边缘操作。
- 主菜单 / Sessions / View / Tunneling / Settings / Help / Exit 入口接入
- `TC-100` 保留 Windows/Linux 标题栏检查。macOS 的三色按钮、真实拖动、缩放/全屏与显示比例兼容性见 [原生检查步骤](native/runbooks/macos-ui-compatibility.md) 的 MAC-OS-04/05/06；DOM 通过不代表窗口管理器行为已验证。

### 1.4 紧凑 UI 模式（Compact mode）❌ 已移除

<!-- feature
id: F1.4
status: backend-only
area: main/window
components: []
files: []
controls: []
-->

> 2026-08-25（R2 目录对账）：紧凑 UI 模式已从产品移除 —— `CompactTitleBar.tsx`、`compact-titlebar` / `compact-main-menu` / `compact-sidebar-drawer` testid、`taomni.compactMode` 持久化与 Ctrl+Shift+M 均不存在于当前源码。原 F1.4 用例已改写为覆盖存续的标题栏/统一菜单表面（见 TC-101、TC-auto-F1-4）。本条目保留为占位，待产品确认后删除。

### 1.5 标签页系统 ✅

Overview 大预览由各视图共用：`TC-WS-093/094` 覆盖名称/路径/协议/工作区/可见摘要的多词模糊搜索、清空/无结果、跨 scope 和 Enter 导航；运行中 session 解析后的输出实时批量更新，近期新输出显示静态徽标/边框且不自动重排卡片。关闭释放订阅和后备轮询；原文档 dirty、会话 owner 及侧栏偏好由原 TC-WS-018/019/046 保留回归。

<!-- feature
id: F1.5
status: done
area: main/tabs
components: [TabBar, ControlBar, OpenTabsMenu, TabDetailsOverlay, TabOverview, PlatformToolbarActions, TabActionMenuItems, TitleBarTrayControls]
files:
- src/components/tabbar/TabBar.tsx
- src/components/tabbar/ControlBar.tsx
- src/components/tabbar/OpenTabsMenu.tsx
- src/components/tabbar/TabDetailsOverlay.tsx
- src/components/tabbar/TabOverview.tsx
- src/components/tabbar/overview/overviewModel.ts
- src/components/tabbar/overview/OverviewSummary.tsx
- src/components/tabbar/overview/OverviewTitle.tsx
- src/components/tabbar/overview/useTerminalPreviews.ts
- src/lib/fuzzyMatch.ts
- src/lib/terminal/terminalRegistry.ts
- src/components/terminal/panel/useTerminalRegistry.ts
- src/components/tabbar/PlatformToolbarActions.tsx
- src/stores/tabOverviewStore.ts
- src/lib/customDnD.ts
- src/lib/tabDetails.ts
- src/lib/terminalActivity.ts
- src/lib/terminalCwd.ts
- src/stores/appStore.ts
- src/components/tabbar/TabActionMenuItems.tsx
- src/components/tabbar/TabActionSlot.tsx
- src/components/tabbar/useToolbarPopover.ts
- src/components/window/TitleBarTrayControls.tsx
controls:
- id: tab-bar
  selector: '[data-testid="tab-bar"]'
  kind: display
- id: tab-context-close
  selector: '[data-testid="context-menu-item-close"]'
  kind: interactive
  optional: true       # tab context menu Close item
- id: tab-item                 # individual tab; pair with [data-tab-type=...] / [data-tab-title=...] when targeting
  selector: '[data-testid="tab-item"]'
  aliases:
  - '[data-testid="tab-item"][data-tab-type="welcome"]'
  - ':nth-match([data-testid="tab-item"][data-tab-type="file-browser"], 1)'
  - ':nth-match([data-testid="tab-item"][data-tab-type="file-browser"], 2)'
  - ':nth-match([data-testid="tab-item"][data-tab-type="file-browser"], 3)'
  - 'xpath=(//*[@data-testid="tab-item" and @data-tab-type="file-browser"])[2]'
  kind: interactive
- id: tab-title                # the title span inside a tab; double-click to rename
  selector: '[data-testid="tab-title"]'
  kind: interactive
- id: tab-title-input          # inline rename input; only present while editing
  selector: '[data-testid="tab-title-input"]'
  kind: interactive
  optional: true
- id: new-local-terminal       # the "+" plus tab button
  selector: '[data-testid="new-local-terminal"]'
  kind: interactive
- id: new-tab-split            # the "+ ▾" split-button container (Windows Terminal style)
  selector: '[data-testid="new-tab-split"]'
  kind: display
- id: new-tab-launch-menu      # the "▾" chevron that opens the quick-launch context menu
  selector: '[data-testid="new-tab-launch-menu"]'
  kind: interactive
- id: launch-menu-new-session    # "New session…" leaf in the quick-launch menu
  selector: '[data-testid="launch-menu-new-session"]'
  kind: interactive
  optional: true         # only after opening the launch menu
- id: tabs-more
  selector: '[data-testid="tab-more"]'
  kind: interactive
- id: tab-overview-trigger
  selector: '[data-testid="tab-overview-trigger"]'
  kind: interactive
- id: tab-overview
  selector: '[data-testid="tab-overview"]'
  kind: display
- id: tab-overview-card
  selector: '[data-testid="tab-overview-card"]'
  kind: interactive
- id: tab-overview-enlarged
  selector: '[data-testid="tab-overview-enlarged"]'
  kind: display
- id: tab-overview-card-title
  selector: '[data-testid="tab-overview-card-title"]'
  kind: display
- id: tab-overview-summary
  selector: '[data-testid="tab-overview-summary"]'
  kind: display
- id: tab-overview-close
  selector: '[data-testid="tab-overview-close"]'
  kind: interactive
- id: tab-overview-current
  selector: '[data-testid="tab-overview-current"]'
  kind: interactive
- id: tab-overview-all
  selector: '[data-testid="tab-overview-all"]'
  kind: interactive
- id: tab-overview-empty
  selector: '[data-testid="tab-overview-empty"]'
  kind: display
- id: tab-overview-search
  selector: '[data-testid="tab-overview-search"]'
  kind: interactive
- id: tab-overview-search-clear
  selector: '[data-testid="tab-overview-search-clear"]'
  kind: interactive
- id: tab-overview-results
  selector: '[data-testid="tab-overview-results"]'
  kind: display
- id: tab-overview-output-badge
  selector: '[data-testid="tab-overview-output-badge"]'
  kind: display
- id: tab-details-overlay
  selector: '[data-testid="tab-details-overlay"]'
  kind: display
  optional: true
- id: tab-details-card
  selector: '[data-testid^="tab-details-card-"]'
  kind: display
  optional: true
- id: tab-details-program
  selector: '[data-testid^="tab-details-program-"]'
  kind: display
  optional: true
- id: open-tabs-menu
  selector: '[data-testid="open-tabs-menu"]'
  kind: display
  optional: true
- id: tab-menu-move-first
  selector: '[data-testid="context-menu-item-move-to-first"]'
  kind: interactive
  optional: true         # only visible in a tab context menu
- id: tab-menu-move-left
  selector: '[data-testid="context-menu-item-move-left"]'
  kind: interactive
  optional: true
- id: tab-menu-move-right
  selector: '[data-testid="context-menu-item-move-right"]'
  kind: interactive
  optional: true
- id: tab-menu-move-last
  selector: '[data-testid="context-menu-item-move-to-last"]'
  kind: interactive
  optional: true
- id: tab-new-output-dot
  selector: 'span[aria-label="New output"]'
  kind: display
  optional: true
- id: context-menu-item-tools
  selector: '[data-testid="context-menu-item-tools"]'
  kind: interactive
  optional: true
- id: context-menu-item-tunneling
  selector: '[data-testid="context-menu-item-tunneling"]'
  kind: interactive
  optional: true
- id: tab-details-hover
  selector: '[data-testid="tab-details-hover"]'
  kind: display
  optional: true   # removed UI; only negative regression assertions remain
- id: ai-chat-drawer-ribbon
  selector: '[data-testid="ai-chat-drawer-ribbon"]'
  kind: display
  optional: true   # removed UI; only negative regression assertions remain
- id: titlebar-actions-menu
  selector: '[data-testid="titlebar-actions-menu"]'
  kind: display
- id: toolbar-close-all-terminals
  selector: '[data-testid="toolbar-close-all-terminals"]'
  kind: interactive
- id: open-tabs-detach-active
  selector: '[data-testid="open-tabs-detach-active"]'
  kind: interactive
  optional: true
-->

- 多标签：本地终端 / SSH 终端 / SFTP / VNC / 设置 / 隧道管理 / Welcome / 占位标签
- 标签操作：新建、切换、关闭、中键关闭
- **新建标签 split-button**（Windows Terminal 风格 `+ ▾`）：`+`（`new-local-terminal`）直接开默认本地终端；`▾`（`new-tab-launch-menu`）打开快速启动菜单，列出全部本地 shell（含检测到的 WSL 发行版，`launch-menu-shell-<id>`）、最近会话子菜单（`launch-menu-recent-<id>`）、以及 `New session…`（`launch-menu-new-session`）打开会话编辑器
- **拖拽排序**：标签通过 `customDnD` 指针驱动层重新排列，拖拽时显示 drop indicator
- **重命名**：双击标签标题或右键菜单 "Rename" 进入内联编辑，Enter 确认 / Esc 取消 / 失焦自动提交
- **终端目录自动命名**：未手动命名的本地/SSH terminal 标题随 cwd 末级目录持续更新；远程标题始终以 session 名开头；复制 terminal 使用源 cwd 并延续 `-N` 家族编号
- **可见标签详情层**：按 `Ctrl+Shift+H`（macOS 为 `Cmd+Shift+H`）切换所有可见标签详情；hover 单个标签标题只展示该标签，hover/focus 右侧叠放标签信息按钮则展示全部；详情突出 cwd，并用主题 accent 色加重当前运行程序，同时简洁显示本地/远程、session、endpoint 和状态
- **Detach 收纳**：主窗口 terminal/RDP/VNC/DB 的 Detach 从 tab action slot 移入 `⋯` Open Tabs 菜单，原位置由标签详情按钮替代
- 标签右键菜单：关闭、关闭其他、关闭全部、复制标签、新建本地终端、重命名、Move to first/left/right/last
- SSH / SFTP / VNC 标签 **常驻挂载**（切换标签不销毁，传输/输出/连接不中断）
- 关闭应用前若有终端活跃会弹出确认

### 1.6 欢迎页 `WelcomePanel` ✅

<!-- feature
id: F1.6
status: done
area: main/welcome
components: [WelcomePanel]
files:
  - src/components/WelcomePanel.tsx
  - src/components/welcome/LaunchCards.tsx
  - src/components/welcome/BrowseModulesButton.tsx
  - src/components/tao/home/DockRow.tsx
controls:
  - id: panel-root
    selector: '[data-testid="welcome-panel"]'
    kind: display
  - id: browse-modules
    selector: '[data-testid="welcome-browse-modules"]'
    kind: interactive
  - id: open-local-terminal
    selector: '[data-testid="welcome-panel"] [data-testid="tao-home-local-terminal"]'
    kind: interactive
  - id: shell-select
    selector: 'select[aria-label="Terminal shell"]'
    kind: interactive
    optional: true       # only rendered when >1 local shell detected
  - id: open-home-folder
    selector: '[data-testid="tao-home-open-home-folder"]'
    kind: interactive
    optional: true       # only rendered when onOpenLocalPath prop is set
  - id: open-as-administrator
    selector: 'button[aria-label="Open as administrator"]'
    kind: interactive
    optional: true       # only rendered when selected shell canElevate
  - id: new-session-card-testid
    selector: '[data-testid="welcome-panel"] [data-testid="tao-home-new-session"]'
    kind: interactive
  - id: history-tab-sessions
    selector: '[data-testid="welcome-history-tab-sessions"]'
    aliases: ['[data-testid="tao-home-history-popover"] [data-testid="tao-home-history-tab-sessions"]']
    kind: interactive
  - id: history-tab-directories
    selector: '[data-testid="welcome-history-tab-directories"]'
    aliases: ['[data-testid="tao-home-history-popover"] [data-testid="tao-home-history-tab-directories"]']
    kind: interactive
  - id: local-directories
    selector: '[data-testid="welcome-local-directories"]'
    kind: display
  - id: local-directory-filter
    selector: '[data-testid="welcome-local-directory-filter"]'
    kind: interactive
  # Welcome recents ordering + last-run restore (design
  # docs-feature/welcome-recents-session-restore-design.md §4.1/§4.2).
  - id: restore-row
    selector: '[data-testid="welcome-restore-row"]'
    aliases: ['.tao-home-history-footer']
    kind: display
  - id: local-directory-row
    selector: '[data-testid="welcome-local-directory"]'
    kind: interactive
    optional: true       # data-directory-path/-id/-last-used-at-ms attributes
  - id: local-directory-unavailable
    selector: '[data-testid="welcome-local-directory-unavailable"]'
    kind: display
    optional: true       # only when a directory is missing/denied/unavailable
  - id: directory-retry
    selector: '[data-testid="welcome-directory-retry"]'
    kind: interactive
    optional: true       # rendered on load error / failed refresh
  - id: restore-last-session
    selector: '[data-testid="welcome-restore-last-session"]'
    kind: interactive
  - id: restore-status
    selector: '[data-testid="welcome-restore-status"]'
    kind: display
  - id: restore-retry
    selector: '[data-testid="welcome-restore-retry"]'
    kind: interactive
    optional: true       # only when a restore has failed/cancelled entries
  - id: restore-cancel
    selector: '[data-testid="welcome-restore-cancel"]'
    kind: interactive
    optional: true       # only while restoring / awaiting auth
  - id: restore-clear
    selector: '[data-testid="welcome-restore-clear"]'
    kind: interactive
    optional: true       # only when a record is available/finished
-->

- 启动入口：开始本地终端、新建会话、导入 OpenSSH config
- 最近会话历史：显示最近打开过的已保存 session，支持过滤、类型筛选、排序、打开全部/过滤结果/所选/单条、定位到 session 树；行右键菜单与 session 树会话项保持一致（连接、编辑、复制、移动到文件夹、删除），并可跳转设置历史数量（默认 20）

### 1.7 状态栏 ✅

<!-- feature
id: F1.7
status: done
area: main/statusbar
components: [StatusBar]
files:
  - src/components/statusbar/StatusBar.tsx
controls:
  - id: status-bar
    selector: '[data-testid="status-bar"]'
    kind: display
  - id: status-message
    selector: '[data-testid="status-bar-message"]'
    kind: display
    optional: true       # transient status text (operation feedback)
  - id: workspace-encoding
    selector: '[data-testid="status-bar-workspace-encoding"]'
    kind: interactive
    optional: true       # active Code Workspace file only
  - id: workspace-eol
    selector: '[data-testid="status-bar-workspace-eol"]'
    kind: interactive
    optional: true       # active Code Workspace file only
  - id: workspace-cursor
    selector: '[data-testid="status-bar-workspace-cursor"]'
    kind: display
    optional: true       # active Code Workspace file only (debounced caret); IDEA `line:col (N chars)`
  - id: workspace-navbar             # ED-PARITY-010 IDEA navigation bar
    selector: '[data-testid="status-bar-workspace-navbar"]'
    kind: display
    optional: true
    aliases:
      - '[data-testid="status-bar-workspace-navbar-segment"]'
  - id: workspace-navbar-host        # ED-PARITY-011 slot the active editor portals its breadcrumbs into
    selector: '[data-testid="status-bar-workspace-navbar-host"]'
    kind: display
    optional: true
  - id: workspace-readonly
    selector: '[data-testid="status-bar-workspace-readonly"]'
    kind: display
    optional: true
  - id: workspace-status-widgets     # SDK / project-facts widgets portalled by the workspace
    selector: '[data-testid="status-bar-workspace-widgets"]'
    kind: display
    optional: true
  - id: workspace-large-file
    selector: '[data-testid="status-bar-workspace-large-file"]'
    kind: display
    optional: true       # only when the open file exceeds large-file thresholds
-->

- 显示活跃连接数
- 显示当前应用主题（Light / Dark / Follow system）
- 显示瞬时状态消息（操作反馈）

### 1.8 关于对话框 `AboutDialog` ✅
- Help 菜单入口
- 展示应用图标、`Version` 字段（来自 `__APP_VERSION__` 注入的 `package.json` 版本号）
- Esc / 点击遮罩 / Close 按钮均可关闭

### 1.8 应用主菜单（统一菜单）✅

<!-- feature
id: F1.8
status: done
area: main/menubar
components: [ControlBar, ContextMenu, AboutDialog]
files:
  - src/components/tabbar/ControlBar.tsx
  - src/components/ContextMenu.tsx
  - src/components/AboutDialog.tsx
  - src/lib/nativeAppMenu.ts
  - src/lib/nativeAppMenuInstaller.ts
  - src/lib/nativeAppMenuSpec.ts
controls:
  - id: about-check-update
    selector: '[data-testid="about-check-update"]'
    kind: interactive
  - id: about-close
    selector: '[data-testid="about-close"]'
    kind: interactive
  - id: about-version
    selector: '[data-testid="about-version"]'
    kind: interactive
  - id: app-main-menu
    selector: '[data-testid="app-main-menu"]'
    kind: interactive     # opens the unified app menu (ControlBar)
  - id: about-dialog
    selector: '[data-testid="about-dialog"]'
    kind: display
    optional: true        # opens via Help menu or command-help
  - id: context-menu-item-view          # slug-generated from label "View"
    selector: '[data-testid="context-menu-item-view"]'
    kind: interactive
    optional: true        # only after opening the unified app menu
  - id: menu-toggle-ribbon
    selector: '[data-testid="context-menu-item-toggle-ribbon"]'
    kind: interactive
    optional: true       # only after opening the unified app menu → View submenu
  - id: menu-toggle-quick-connect
    selector: '[data-testid="context-menu-item-toggle-quick-connect"]'
    kind: interactive
    optional: true       # only after opening the unified app menu → View submenu
  - id: new-local-terminal-command
    selector: '[data-testid="context-menu-item-new-local-terminal"]'
    kind: interactive
    optional: true       # top-level entry of the unified app menu
  - id: reload-sessions-command
    selector: '[data-testid="context-menu-item-reload-sessions"]'
    kind: interactive
    optional: true       # inside the unified app menu → Sessions submenu
  - id: show-sessions-command
    selector: '[data-testid="context-menu-item-show-sessions"]'
    kind: interactive
    optional: true       # inside the unified app menu → Sessions submenu; idempotent expand
  - id: xserver-command
    selector: '[data-testid="context-menu-item-xserver"]'
    kind: interactive
    optional: true       # top-level toggle in the unified app menu
  - id: context-menu-item-sessions
    selector: '[data-testid="context-menu-item-sessions"]'
    kind: interactive
    optional: true       # inside the unified app menu
  - id: menu-split-terminal
    selector: '[data-testid="context-menu-item-split-terminal"]'
    kind: interactive
    optional: true
  - id: menu-toggle-sidebar
    selector: '[data-testid="context-menu-item-toggle-sidebar"]'
    kind: interactive
    optional: true
-->

- 原 per-menu `MenuBar`（menu-bar/menu-terminal/menu-view…）已从产品移除。Windows/Linux 与浏览器预览通过 `app-main-menu` 按钮和共享 ContextMenu 展开菜单；macOS 桌面隐藏该按钮，使用 AppKit 系统菜单，复用系统 Edit/Services/Hide/Window 能力。
- `TC-MAC-001` 验证真实 AppKit 全局命令、取消/重开、Settings 单标签复用和关闭；`TC-WS-080` 保留 enabled/checked、保存与重载后的回调生命周期。`TC-MAC-003` 验证 Mac 浏览器菜单、Command/Control 区别、输入框所有权及 Cmd+A/Z/Shift+Z。实际系统菜单点击、加速键、剪贴板、IME 和窗口行为按 [macOS 原生检查步骤](native/runbooks/macos-ui-compatibility.md) 单独记录结果。
- 菜单项 testid 两种来源：显式 `testId`（如 context-menu-item-new-local-terminal）或按 label 生成的 slug（`context-menu-item-<slug>`）。用例对无显式 testid 的条目使用 `[data-testid="context-menu"] >> text="…"` 派生选择器。

- 顶级菜单：Terminal / Sessions / View / X server / Tools / Settings / Macros / Help
- 下拉项调用 ribbon 命令或在新标签内打开会话
- 右键菜单兜底已被 ContextMenu 通用化

### 1.9 控制栏核心命令分发 ✅

<!-- feature
id: F1.9
status: done
area: main/commands
components: [ControlBar, Sidebar]
files:
  - src/components/tabbar/ControlBar.tsx
  - src/components/sidebar/Sidebar.tsx
  - src/components/menubar/commands.ts
controls:
  - id: command-session
    selector: '[data-testid="context-menu-item-new-remote-session"]'
    kind: interactive
  - id: command-sftp
    selector: '[data-testid="context-menu-item-new-sftp"]'
    kind: interactive
  - id: ribbon-settings
    selector: '[data-testid="ribbon-settings"]'
    kind: interactive
  - id: command-help
    selector: '[data-testid="context-menu-item-help"]'
    kind: interactive
  - id: command-settings-menu
    selector: '[data-testid="context-menu-item-settings"]'
    kind: interactive
    optional: true
  - id: command-servers
    selector: '[data-testid="context-menu-item-servers"]'
    kind: interactive
    optional: true
  - id: command-exit
    selector: '[data-testid="context-menu-item-exit"]'
    kind: interactive
    optional: true
  - id: command-close-active
    selector: '[data-testid="context-menu-item-close-active-tab"]'
    kind: interactive
    optional: true
  - id: workspace-command-submenu
    selector: '[data-testid="context-menu-workspace-actions"]'
    kind: interactive
    optional: true
  - id: workspace-command-save
    selector: '[data-testid="context-menu-workspace-command-workspace.save"]'
    kind: interactive
    optional: true
-->

- 控制栏统一菜单承接原 Ribbon 大图标核心命令分发：Session / SFTP / Settings / Help / Servers / Exit。
- 每条命令通过显式 `data-testid="context-menu-item-<command>"` 暴露稳定锚点，分发到各功能面板或对话框。

---

## 2. 本地终端（Local Terminal）

### 2.1 PTY 后端 ✅

<!-- feature
id: F2.1
status: done
area: terminal/local
components: [TerminalPanel]
files:
  - src-tauri/src/terminal/
controls: []   # backend-only — PTY runtime has no UI surface; the terminal pane is owned by F2.2
-->

- Rust 端基于 `portable-pty` 创建 PTY（Linux/macOS/Windows）
- 平台默认 shell 自动判定（bash / zsh / powershell）
- 命令：`create_local_terminal` / `write_terminal` / `resize_terminal` / `close_terminal`
- 数据通路：默认通过 `terminal-output-{sid}` event 推送；Tauri 2 IPC channel 改造后改用 `tauri::ipc::Channel<InvokeResponseBody>` 直传二进制，去掉 base64 编解码与字符串拷贝
- 桌面启动器中 `TERM` 缺失的回归已修复（保证 vi、TUI 程序可用）

### 2.2 终端面板 `TerminalPanel` ✅

终端自动全文观察仅在开发服务器/QA构建开启，普通production不维护
`data-terminal-text`；ready、完整scrollback及按需复制/导出/Registry不受影响。
保留行为用例：TC-TERM-TEXT-001至006、TC-005/006/022/119/143/144；
TC-TERM-IME-001 用于在 Linux/X11 使用真实 fcitx5 检查终端提交、取消和关闭后重开。
production原生边界及性能见
`native/runbooks/terminal-buffer-text-performance.md`（开发阶段未执行）。

<!-- feature
id: F2.2
status: done
area: terminal/local
components: [TerminalPanel]
files:
  - src/components/terminal/TerminalPanel.tsx
  - src/components/terminal/panel/qaTerminalRendering.ts
  - src/components/terminal/panel/sessionLifecycle.ts
  - src/components/terminal/SelectionToolbar.tsx
  - src/components/ContextMenu.tsx
  - src/lib/terminalCommand.ts
controls:
  - id: terminal-pane
    selector: '[data-testid="terminal-pane"]'
    kind: interactive
  - id: terminal-keyboard-target
    selector: '[data-testid="terminal-pane"][data-terminal-active="true"] .xterm-helper-textarea'
    kind: interactive       # xterm input target driven through terminal_input
  - id: terminal-selection-copy
    selector: 'button[title="Copy (Ctrl+C)"]'
    kind: interactive
    optional: true          # only while a terminal text selection is active
  - id: attached-sftp-toggle
    selector: '[data-testid="attached-sftp-toggle"]'
    kind: interactive
    optional: true          # only on SSH-backed terminals
  - id: tab-chat-toggle
    selector: '[data-testid="tab-chat-toggle"]'
    kind: interactive
    optional: true          # terminal floating toolbar; hidden in terminal split mode
  # Shared right-click menu surface (rendered by ContextMenu)
  - id: context-menu
    selector: '[data-testid="context-menu"]'
    kind: display
    optional: true          # only after right_click
  - id: xterm-input
    selector: '.xterm-helper-textarea'
    kind: interactive
    optional: true
  - id: terminal-context-links
    selector: '[data-testid="terminal-context-links"]'
    kind: interactive
    optional: true
  - id: terminal-context-reveal-sftp
    selector: '[data-testid="terminal-context-reveal-sftp"]'
    kind: interactive
    optional: true
  - id: terminal-context-open-system
    selector: '[data-testid="terminal-context-open-system"]'
    kind: interactive
    optional: true
  - id: terminal-search-hit-active
    selector: '[data-testid="terminal-search-hit-active"]'
    kind: display
  - id: terminal-links-dialog
    selector: '[data-testid="terminal-links-dialog"]'
    kind: interactive
    optional: true
  - id: terminal-links-search
    selector: '[data-testid="terminal-links-search"]'
    kind: interactive
    optional: true
  - id: terminal-links-filter-all
    selector: '[data-testid="terminal-links-filter-all"]'
    kind: interactive
    optional: true
  - id: terminal-links-filter-file
    selector: '[data-testid="terminal-links-filter-file"]'
    kind: interactive
    optional: true
  - id: terminal-links-filter-directory
    selector: '[data-testid="terminal-links-filter-directory"]'
    kind: interactive
    optional: true
  - id: terminal-links-filter-url
    selector: '[data-testid="terminal-links-filter-url"]'
    kind: interactive
    optional: true
  - id: terminal-links-filter-path
    selector: '[data-testid="terminal-links-filter-path"]'
    kind: interactive
    optional: true
  - id: terminal-links-row
    selector: '[data-testid="terminal-links-row"]'
    kind: interactive
    optional: true
  - id: terminal-links-open
    selector: '[data-testid="terminal-links-open"]'
    kind: interactive
    optional: true
  - id: terminal-links-retry
    selector: '[data-testid="terminal-links-retry"]'
    kind: interactive
    optional: true
  - id: terminal-links-more
    selector: '[data-testid="terminal-links-more"]'
    kind: interactive
    optional: true
  - id: terminal-links-copy
    selector: '[data-testid="terminal-links-copy"]'
    kind: interactive
    optional: true
  - id: terminal-links-copy-all
    selector: '[data-testid="terminal-links-copy-all"]'
    kind: interactive
    optional: true
  - id: terminal-links-no-match
    selector: '[data-testid="terminal-links-no-match"]'
    kind: interactive
    optional: true
  - id: terminal-links-close
    selector: '[data-testid="terminal-links-close"]'
    kind: interactive
    optional: true
  - id: terminal-context-font-select     # inside Appearance custom panel
    selector: '[data-testid="terminal-context-font-select"]'
    kind: interactive
    optional: true
  - id: terminal-context-font-size
    selector: '[data-testid="terminal-context-font-size"]'
    kind: interactive
    optional: true
-->

- xterm.js + FitAddon + WebglAddon（失败回退 xterm 默认 DOM 渲染器）+ SearchAddon + WebLinksAddon
- `TC-TERM-RENDER-001` 用三个真实终端验证共享图集 clear/merge 后静态 ASCII/CJK/框线字形像素、缓冲与会话身份；不把正确的文本镜像误判为正确显示。物理 GPU 长时/锁屏触发仍需独立证据。
- Linux/Windows 均可从当前终端设置、默认外观与会话配置关闭 WebGL；沿既有 addon-only 生命周期切换到稳定 DOM 渲染器，不重连、不 reset/clear。`TC-TERM-RENDER-002` 验证开关往返与真实 SSH shell PID/变量和历史保留。
- ResizeObserver + debounce 自动 fit
- 终端第一列保留 8px 左侧留白；留白位于 xterm 内部，支持从留白处正向/反向拖选与矩形选区，FitAddon 按留白后的宽度计算列数。TC-154（browser）和 TC-155（native）验证首字符、复制内容、搜索/选区高亮及缩放/全屏后的布局，TC-110 覆盖分屏布局。
- 容器卸载时正确 dispose 终端实例与监听器
- Sessions 复用主导航条底部 `rail-chat-button` 与 Ctrl+Shift+L，打开当前 tab 绑定 Chat；标签工具栏和临时终端 rail 不重复显示 Chat。
- 命令历史持久化：每条 host 维度记录到 SQLite (`command_history` 表)，支持 `history_append / history_match_prefix / history_list_recent / history_clear`
- Inline ghost-text 自动补全：基于 host 命令历史的前缀匹配，按右箭头 / End / Tab 接受建议（PowerShell 本地终端关闭以避免与 PSReadLine 冲突）
- Common commands 调色板（`CommonCommandsPalette`）：合并历史 + 用户自定义 + 平台预置命令（Windows / Unix），在本地终端中可调出
- SSH 终端连接进度态 UI（连接中 / 已建立 / 断开）有更连贯的过渡

### 2.3 终端连接状态 ✅
- SSH 终端启动期 UI：占位骨架 + "Connecting…"，连接成功后无缝切换到 xterm 渲染
- 端会话失败时给出错误提示

### 2.4 本地 shell 选择 ✅

<!-- feature
id: F2.4
status: done
area: terminal/local
components: [WelcomePanel]
files: []     # WelcomePanel UI is owned by F1.6; F2.4 is the logical concern (which shells get listed) and has no dedicated source surface
controls: []
-->

- `list_local_shells` 列出系统 shell
- `open_local_shell_as_administrator` 以管理员身份启动（平台支持时）
- 支持选择 shell 启动本地终端

### 2.5 本地真实信号投递 🟡
- 已实现 Unix `SIGINT / SIGTERM / SIGKILL / SIGQUIT / SIGHUP`
- 跨平台对齐尚未完整覆盖

---

## 3. SSH 终端

### 3.1 SSH 后端（russh）✅

<!-- feature
id: F3.1
status: done
area: terminal/ssh
components: [TerminalPanel]
files:
  - src-tauri/src/terminal/
controls: []   # backend-only — russh client + IPC lives in src-tauri; the terminal pane belongs to F2.2
-->

- `create_ssh_terminal` / `test_ssh_connection` / `send_terminal_signal`
- 三种认证：Password、PrivateKey（密钥文件）、Agent
- 请求 PTY channel（term=`xterm-256color`），启动 shell
- SSH channel 与本地 PTY 共用相同的 event 推送通道
- Windows 11 上私钥认证失败的兼容性问题已修复

### 3.2 高级 SSH 能力 ✅

<!-- feature
id: F3.2
status: done
area: terminal/ssh
files:
  - src-tauri/src/terminal/forwards.rs
  - src-tauri/src/terminal/network.rs
controls: []   # backend-only — ProxyJump / agent forwarding / keepalive run in Rust; user-facing toggles live in the SessionEditor (F6.3)
-->

- ProxyJump（跳板机）：`forwards.rs` 实现 direct-tcpip 链路
- Agent 转发
- X11 转发（Linux/macOS/Windows）：`terminal/x11.rs` 解析 `$DISPLAY`/cookie，`terminal/x11_forward.rs` 桥接 SSH x11 通道到本机 X 服务（Xorg/XQuartz/VcXsrv/WSLg），支持信任/非信任 cookie 两种模式；状态栏与 Ribbon 的 X server 指示来自 `detect_x_server` 实时探测
- Keepalive 定时包
- 断线检测 + 状态事件
- 网络代理配置（`network.rs` 入口）

### 3.3 OSC 7 工作目录广播 ✅

<!-- feature
id: F3.3
status: done
area: terminal/ssh
files:
  - src/components/terminal/TerminalPanel.tsx
controls: []   # OSC 7 is an in-pty protocol; the terminal pane surface is owned by F2.2
-->

- 终端解析 `\e]7;file://host/path\e\` 序列
- 通过 `onCwdChange` prop 同步给主布局
- 连接成功后自动注入 `PROMPT_COMMAND` (bash) / `precmd_functions` (zsh) 来周期性发出 OSC 7
- 高级设置中可按会话开关 OSC 7 自动注入

### 3.4 浏览器预览模式下的 SSH 桥接（开发用）✅
- Vite 插件 `sshProxy.ts` + WebSocket `/__taomni/ssh-bridge`
- 浏览器内连接真实 SSH 服务器（仅密码与内联私钥）
- 仅 dev 模式启用，不进入 desktop release 包

---

## 4. 终端右键菜单与操作（MobaXterm 同款）

### 4.1 复制粘贴查找 ✅

<!-- feature
id: F4.1
status: done
area: terminal/right-menu
files:
  - src-tauri/src/lib.rs
  - src/components/terminal/TerminalPanel.tsx
controls:
  # Right-click menu items (text-based — ContextMenu generates testids dynamically by label slug)
  - id: copy
    selector: 'text="Copy"'
    kind: interactive
    optional: true            # only after right_click on terminal
  - id: copy-all
    selector: 'text="Copy All"'
    kind: interactive
    optional: true
  - id: copy-formatted
    selector: 'text="Copy formatted text (HTML/RTF)"'
    kind: interactive
    optional: true
  - id: paste
    selector: 'text="Paste"'
    kind: interactive
    optional: true
  - id: find
    selector: 'text="Find"'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="context-menu-item-find"]'
  # Find dialog spawned by Ctrl+Shift+F or "Find" menu item
  - id: find-input
    selector: 'input[placeholder="Find"]'
    kind: interactive
    optional: true
  - id: find-match-info
    selector: 'span:has-text("Match")'
    kind: display
    optional: true
  - id: find-close
    selector: 'role=button[name="Close"]'
    kind: interactive
    optional: true
    aliases:
      - "xpath=//*[@data-testid='terminal-pane']//button[normalize-space(.)='Close']"
-->

- Copy / Copy All / Paste / Paste with Shift+Insert
- 跨平台复制/粘贴快捷键：macOS `Cmd+C / Cmd+V`，Windows / Linux `Ctrl+Shift+C / Ctrl+Shift+V`
- **CopyOnSelect**：选区释放后自动复制到剪贴板（开关存在 `terminalProfile`，每会话可覆盖）
- **中键粘贴（middle-click paste）**：当前选区优先，无选区则回退剪贴板内容；read-only 模式下被拦截
- **OS 文件拖入终端**：拖到终端面板时按当前 shell 引号风格（unix/powershell/cmd）插入引号路径，多文件以空格分隔，末尾保留一个空格
  - SSH 远程终端：固定 unix 引号（路径仅插入文本，不会触发上传）
  - 本地终端：按解析后的 `localShellId`（powershell / command-prompt / git-bash）选择风格，未知时按主机平台回退
  - 来源：Linux/macOS 走 Tauri `onDragDropEvent` 绝对路径；Windows 走 webview HTML5 `text/uri-list`
  - read-only 模式下被拦截，状态栏给出提示
  - **e2e 测试限制**：与 SFTP 同因——单元测试 `src/lib/osFileDrop.test.ts` + `TerminalPanel.test.tsx` 覆盖引号格式与事件路由，平台行为需手动回归
- Find（Ctrl+Shift+F），结果计数、上下匹配、关闭
- HTML + 纯文本剪贴板写入（`ClipboardItem` 可用时）

### 4.2 字体与显示 ✅

<!-- feature
id: F4.2
status: done
area: terminal/right-menu
files:
  - src/components/terminal/TerminalPanel.tsx
controls:
  - id: zoom-in
    selector: 'text="Zoom in"'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="context-menu-item-zoom-in"]'
  - id: zoom-out
    selector: 'text="Zoom out"'
    kind: interactive
    optional: true
  - id: zoom-reset
    selector: 'text="Reset zoom"'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="context-menu-item-reset-zoom"]'
  - id: appearance
    selector: '[data-testid="context-menu-item-appearance"]'
    kind: interactive
    optional: true
  - id: terminal-display
    selector: 'text="Terminal display"'
    kind: interactive
    optional: true
  - id: terminal-display-menu-item
    selector: '[data-testid="context-menu-item-terminal-display"]'
    kind: interactive
    optional: true
  - id: read-only-toggle
    selector: 'text="Read-only terminal"'
    kind: interactive
    optional: true
  - id: read-only-menu-item
    selector: '[data-testid="context-menu-item-read-only-terminal"]'
    kind: interactive
    optional: true
  - id: read-only-state
    selector: '[data-testid="terminal-read-only"]'
    kind: display
    optional: true
  - id: scrollbar-toggle
    selector: 'text="Toggle terminal scrollbar"'
    kind: interactive
    optional: true
  - id: scrollbar-menu-item
    selector: '[data-testid="context-menu-item-toggle-terminal-scrollbar"]'
    kind: interactive
    optional: true
  - id: fullscreen-toggle
    selector: 'text="Fullscreen terminal"'
    kind: interactive
    optional: true
  - id: fullscreen-menu-item
    selector: '[data-testid="context-menu-item-fullscreen-terminal"]'
    kind: interactive
    optional: true
-->

- 一级菜单：Zoom in / Zoom out / Reset zoom，快捷键保持 Ctrl++ / Ctrl+- / Ctrl+0
- Appearance 子菜单：统一配置主题、字体家族、字号；不再保留重复的 Font size 子菜单
- Ctrl+滚轮调整字号、Ctrl+0 重置
- Terminal display 子菜单：Reset terminal output、Clear scrollback、Set terminal title、Toggle scrollbar、Fullscreen (F11)、Read-only

### 4.3 语法高亮 ✅

<!-- feature
id: F4.3
status: done
area: terminal/right-menu
files:
  - src/components/terminal/TerminalPanel.tsx
controls:
  - id: syntax-highlighting
    selector: 'text="Syntax highlighting"'
    kind: interactive
    optional: true
  - id: syntax-default
    selector: 'text="Default"'
    kind: interactive
    optional: true
  - id: syntax-keywords
    selector: 'text="Error/Warning/Success keywords"'
    kind: interactive
    optional: true
  - id: keyword-error
    selector: '.terminal-keyword-error'
    kind: display
  - id: keyword-warning
    selector: '.terminal-keyword-warning'
    kind: display
  - id: keyword-success
    selector: '.terminal-keyword-success'
    kind: display
  - id: keyword-hit
    selector: '.terminal-keyword-hit'
    kind: display
-->

- Default / Error-Warning-Success keywords / Unix shell / Cisco / Perl / SQL
- Read-only 模式下输入被拦截，输出仍正常渲染

### 4.4 宏录制与回放 ✅

<!-- feature
id: F4.4
status: done
area: terminal/right-menu
files:
  - src/components/terminal/TerminalPanel.tsx
controls:
  - id: record-macro
    selector: 'text="Record new macro"'
    kind: interactive
    optional: true
  - id: stop-macro
    selector: 'text="Stop macro recording"'
    kind: interactive
    optional: true
-->

- 录制新宏、执行宏（Ctrl+Space）

### 4.5 输出导出 ✅

<!-- feature
id: F4.5
status: done
area: terminal/right-menu
files:
  - src/components/terminal/TerminalPanel.tsx
controls:
  - id: save-to-file
    selector: 'text="Save to file"'
    kind: interactive
    optional: true
  - id: start-output-record
    selector: 'text="Record terminal output to file"'
    kind: interactive
    optional: true
  - id: stop-output-record
    selector: 'text="Stop recording terminal output"'
    kind: interactive
    optional: true
-->

- Save to file（Ctrl+Shift+S）：浏览器下载导出当前 buffer
- Record terminal output to file：实时记录会话输出

### 4.6 特殊命令 / 信号 🟡
- 已实现：Local 端真实 Unix 信号、SSH channel 信号 + Ctrl+C 兜底 SIGINT、Break、IGNORE message
- 未实现：SSH break request、跨平台完整信号矩阵

### 4.7 事件日志 🟡

<!-- feature
id: F4.7
status: partial
area: terminal/right-menu
files:
  - src/components/terminal/TerminalPanel.tsx
controls:
  - id: event-log-menu-item
    selector: '[data-testid="context-menu-item-event-log"]'
    kind: interactive
    optional: true
    aliases:
      - 'text="Event Log"'
  - id: event-log-panel
    selector: '[data-testid="terminal-event-log"]'
    kind: display
    optional: true
  - id: event-log-close
    selector: '[data-testid="terminal-event-log-close"]'
    kind: interactive
    optional: true
-->

- 已记录：connect / auth / resize / disconnect / error / 导出 / 日志 / 宏 / 信号
- 未记录：reconnect 事件（重连流程尚未上线）

### 4.8 快捷键 ✅

<!-- feature
id: F4.8
status: done
area: terminal/right-menu
files:
  - src/components/terminal/TerminalPanel.tsx
controls:
  - id: terminal-find-input
    selector: 'input[aria-label="Find"]'
    kind: interactive
  - id: terminal-search-bar
    selector: '[data-testid="terminal-search-bar"]'
    kind: display
  - id: terminal-find-status
    selector: '[data-testid="terminal-find-status"]'
    kind: display
-->

- Shift+Insert 粘贴、Ctrl+Shift+F 查找、F11 全屏、Ctrl+0 重置字号、Ctrl+滚轮缩放字号
- macOS Cmd+C / Cmd+V，Windows / Linux Ctrl+Shift+C / Ctrl+Shift+V

### 4.9 Linux 中文输入兼容 ✅
- WebKitGTK 下 IME composition/preedit guard
- 防止中文重复回显，commit 阶段唯一放行
- `compositionend`/`beforeinput` fallback、组合时间窗内的去重

### 4.10 Z-modem 文件收发（rz / sz）✅

<!-- feature
id: F4.10
status: done
area: terminal/file-transfer
components: [TerminalPanel, ZmodemConflictDialog]
files:
  - src/lib/zmodem.ts
  - src/components/terminal/ZmodemConflictDialog.tsx
controls:
  - id: dialog
    selector: '[data-testid="zmodem-conflict"]'
    kind: display
    optional: true       # only when a name conflict surfaces during rz/sz
  - id: overwrite
    selector: '[data-testid="zmodem-overwrite"]'
    kind: interactive
    optional: true
  - id: rename
    selector: '[data-testid="zmodem-rename"]'
    kind: interactive
    optional: true
  - id: skip
    selector: '[data-testid="zmodem-skip"]'
    kind: interactive
    optional: true
-->

- 基于 `zmodem.js` 的 `Sentry` 实现协议检测，所有终端输出字节流经 `ZmodemSession.consume()` 透明路由
- **接收（sz → 本地）**：检测到远端 `sz` 握手后弹出目录选择对话框，通过 Tauri 文件写流（`onOpenWriteStream / onAppendWriteStream / onCloseWriteStream`）落盘，支持中途 abort
- **发送（rz → 远端）**：
  - 右键菜单 "Send file using Z-modem" 主动触发：弹出文件选择器，选好后自动向终端注入 `rz\r` 并排队发送
  - 远端主动执行 `rz` 时自动弹出文件选择器，通过 Tauri 文件读流（`onOpenReadStream / onReadStream / onCloseReadStream`）分块发送
- 传输进度条：实时显示文件名、已传字节 / 总字节、百分比进度条，覆盖接收与发送两个方向
- 文件冲突对话框 `ZmodemConflictDialog`：目标文件已存在时弹出 Overwrite / Skip / Rename，可勾选 "应用到剩余文件"
- 事件日志：传输完成与错误均写入终端事件日志（`appendEvent("zmodem", ...)`）
- 状态互斥：传输进行中菜单项 disabled，防止并发冲突；传输结束后自动重置为 idle
- 协议容错：`on_retract` / 超时 grace 期（750 ms）自动重置协议状态，异常时重建 Sentry 实例
- 内存占用优化：传输管线按块流式处理，避免整文件常驻内存
- 已修复 password 模式 SSH 终端下 rz/sz 不工作 / 弹出多次文件选择器 / vi 等 TUI 程序回归等问题

### 4.11 MultiExec 多终端广播模式 ✅

<!-- feature
id: F4.11
status: done
area: terminal/multiexec
components: [MultiExecBar]
files:
  - src/components/terminal/MultiExecBar.tsx
controls:
  - id: bar
    selector: '[data-testid="multiexec-bar"]'
    kind: display
    optional: true       # only when MultiExec is active
  - id: input
    selector: '[data-testid="multiexec-input"]'
    kind: interactive
    optional: true
-->

- Ribbon 入口 + 全局 `Ctrl+Alt+M` 切换
- 选中多个标签后，输入广播到所有被选中的终端
- `MultiExecBar`：紧凑发送条 + 可拖拽的展开编辑器（多行文本、最近命令历史、回车 / Ctrl+Enter 发送）
- 选中状态在 TabBar 上有视觉标记（`isMultiExecTarget`）

### 4.12 Common commands 调色板 ✅

<!-- feature
id: F4.12
status: done
area: terminal/palette
components: [CommonCommandsPalette]
files:
  - src/components/terminal/CommonCommandsPalette.tsx
controls:
  - id: palette
    selector: '[data-testid="commands-palette"]'
    kind: display
    optional: true       # only when palette is open
  - id: search
    selector: '[data-testid="commands-search"]'
    kind: interactive
    optional: true
  - id: list
    selector: '[data-testid="commands-list"]'
    kind: display
    optional: true
-->

- 本地终端中通过快捷键调出 `CommonCommandsPalette`
- 候选合并三类来源并去重：命令历史（host 维度）、用户自定义命令、平台预置命令（Windows / Unix 各一套，覆盖 nav / git / network / process / system / files / env）
- 选中后注入到当前终端

### 4.13 会话截图入口已统一到系统截图 ✅

<!-- feature
id: F4.13
status: done
area: screenshot/screen-record
components: [ControlBar, OpenTabsMenu]
files:
  - src/components/tabbar/ControlBar.tsx
  - src/components/tabbar/OpenTabsMenu.tsx
controls: []
-->

- 移除终端、数据库、RDP、VNC 的旧会话截图菜单、录制指示器与源注册。
- 使用标题栏统一的系统截图入口；需要截图 Taomni 内容时选择“截取当前窗口”（F27.1）。
- TC-104 验证终端和 tab 菜单没有旧入口，统一入口可打开并取消返回终端。

---

## 5. 终端外观与配置

### 5.1 OS 字体枚举 ✅

<!-- feature
id: F5.1
status: backend-only
area: terminal/appearance
files:
  - src/lib/systemFonts.ts
  - src-tauri/src/appearance/
controls: []   # font enumeration is consumed by F4.2/F5.2 UI controls
-->

- Tauri 命令 `list_system_fonts`（基于 `font-kit`）
- 前端 IPC 拉取系统字体列表，加载失败时使用安全 fallback
- Source Code Pro 在可用时作为默认字体

### 5.2 终端主题预览下拉（Termius 风格）✅

<!-- feature
id: F5.2
status: done
area: terminal/appearance
components: [TerminalAppearanceSettings]
files:
  - src/components/terminal/TerminalAppearanceSettings.tsx
controls:
  - id: appearance-root
    selector: '[data-testid="terminal-appearance-settings"]'
    kind: display
  - id: theme-select
    selector: '[data-testid="terminal-theme-select"]'
    kind: interactive
  - id: theme-options
    selector: '[data-testid^="terminal-theme-option-"]'
    kind: interactive
    optional: true       # only visible while the preview dropdown is open
    aliases:
      - '[data-testid="terminal-theme-option-kanagawa-wave"]'
      - '[data-testid="terminal-context-theme-option-kanagawa-wave"]'
  - id: theme-select-menu
    selector: '[data-testid="terminal-theme-select-menu"]'
    kind: display
    optional: true       # only visible while the preview dropdown is open
  - id: local-default-theme
    selector: '[data-testid="terminal-context-set-local-default-theme"]'
    kind: interactive
    optional: true       # only visible in the local terminal context menu
  - id: context-theme-options
    selector: '[data-testid^="terminal-context-theme-option-"]'
    kind: interactive
    optional: true
  - id: context-theme-list
    selector: '[data-testid="terminal-context-theme-list"]'
    kind: display
    optional: true
  - id: preview
    selector: '[data-testid="terminal-preview"]'
    kind: display
  - id: preview-cursor
    selector: '[data-testid="terminal-preview-cursor"]'
    kind: display
  # Settings inputs (aria-label fallback — promote to testids when these labels change)
  - id: font-size
    selector: 'input[aria-label="Terminal font size"]'
    kind: interactive
  - id: font-family
    selector: '[role="combobox"][aria-label="Terminal font"]'
    kind: interactive
  - id: font-options
    selector: '[role="listbox"] button[role="option"]'
    kind: interactive
    optional: true       # only while the custom font picker is open
  - id: font-size-decrease
    selector: 'button[aria-label="Decrease text size"]'
    kind: interactive
  - id: font-size-increase
    selector: 'button[aria-label="Increase text size"]'
    kind: interactive
  - id: font-ligatures-toggle
    selector: 'input[aria-label="Enable font ligatures"]'
    kind: interactive
    aliases:
      - 'label:has-text("Enable font ligatures") input[type="checkbox"]'
      - 'label:has-text("Enable font ligatures") input[type="checkbox"]:checked'
  - id: scrollback
    selector: 'input[aria-label="Scrollback lines"]'
    kind: interactive
  - id: inline-suggestions-max
    selector: 'input[aria-label="Maximum command history entries per host"]'
    kind: interactive
  - id: show-scrollbar
    selector: '[data-testid="terminal-show-scrollbar-toggle"] input[type="checkbox"]'
    kind: interactive
  - id: webgl-renderer
    selector: '[data-testid="terminal-webgl-renderer-toggle"] input'
    aliases:
      - '[data-testid="terminal-webgl-renderer-toggle"]'
    kind: interactive
    optional: true       # Linux/Windows; macOS native always uses the stable renderer
  - id: copy-on-select
    selector: '[data-testid="terminal-copy-on-select-toggle"] input[type="checkbox"]'
    kind: interactive
  - id: allow-osc52
    selector: '[data-testid="terminal-osc52-clipboard-toggle"] input[type="checkbox"]'
    kind: interactive
  - id: read-only
    selector: '[data-testid="terminal-read-only-toggle"] input[type="checkbox"]'
    kind: interactive
  - id: bracketed-paste
    selector: '[data-testid="terminal-bracketed-paste-toggle"] input[type="checkbox"]'
    kind: interactive
  - id: multiline-paste-confirm
    selector: '[data-testid="terminal-multiline-paste-confirm-toggle"] input[type="checkbox"]'
    kind: interactive
  - id: keyword-highlighting
    selector: '[data-testid="terminal-keyword-highlighting-toggle"] input[type="checkbox"]'
    kind: interactive
  - id: save-scrollback-on-disconnect
    selector: '[data-testid="terminal-save-scrollback-on-disconnect-toggle"] input[type="checkbox"]'
    kind: interactive
  - id: inline-suggestions-toggle
    selector: '[data-testid="terminal-inline-suggestions-toggle"] input[type="checkbox"]'
    kind: interactive
  - id: clear-all-history
    selector: 'text="Clear all history"'
    kind: interactive
  - id: common-command
    selector: 'input[aria-label="Command 1"]'
    kind: interactive
  - id: common-command-description
    selector: 'input[aria-label="Description 1"]'
    kind: interactive
  - id: common-command-remove
    selector: '[aria-label="Remove command 1"]'
    kind: interactive
  - id: common-command-add
    selector: 'text="Add entry"'
    kind: interactive
  - id: context-set-profile-default
    selector: '[data-testid="terminal-context-set-local-default-profile"]'
    kind: interactive
    optional: true       # only visible in the terminal context menu
  - id: context-change-settings
    selector: '[data-testid="terminal-context-change-settings"]'
    kind: interactive
    optional: true       # only visible in the terminal context menu
  - id: current-settings-dialog
    selector: '[data-testid="terminal-current-settings-dialog"]'
    kind: display
    optional: true       # only visible after choosing Change settings
  - id: current-settings-save-default
    selector: '[data-testid="terminal-current-settings-save-default"]'
    kind: interactive
    optional: true       # only visible while current settings are open
  - id: current-settings-footer-close
    selector: '[data-testid="terminal-current-settings-footer-close"]'
    kind: interactive
    optional: true       # only visible while current settings are open
  - id: cursor-style
    selector: 'select[aria-label="Terminal cursor"]'
    kind: interactive
  - id: right-click-behavior
    selector: 'select[aria-label="Right click behavior"]'
    kind: interactive
  - id: background-hex
    selector: 'input[aria-label="Terminal background hex"]'
    kind: interactive
  - id: foreground-hex
    selector: 'input[aria-label="Terminal foreground hex"]'
    kind: interactive
-->

- 多套预置主题，带可视化预览
- 主题元数据驱动 UI
- 终端右键菜单可快速切换主题（无需重连重挂载）

### 5.3 共享外观控件 `TerminalAppearanceSettings` ✅
- 字体选择器、字号 stepper、主题预览下拉、底部预览
- 光标样式（block / underline / bar）+ 闪烁
- Scrollback 行数、日志、关键字高亮、显示项、剪贴板/粘贴策略
- 同一控件复用于终端类会话编辑器与终端上下文菜单相关设置
- 实时预览反映光标样式与闪烁状态

### 5.4 配置持久化 ✅
- 终端默认配置：`localStorage` 的 `taomni.terminalDefaultProfile.v1`（用于新建 SSH / 本地终端；旧 `taomni.localTerminalProfile.v1` 仅作兼容读取）
- 保存会话 override：`session.options_json.terminalProfile`
- 活跃终端可在不重启的情况下应用主题/字体/字号/连字变化

### 5.5 应用整体主题（Light / Dark / Follow system）✅

<!-- feature
id: F5.5
status: done
area: main/theme
files:
  - src/lib/appTheme.ts
  - src/components/settings/AppThemeSwitcher.tsx
controls:
  # Title-bar quick-cycle theme button is owned by F1.3 (theme-cycle).
  # F5.5 owns the in-Settings preview dropdown + standalone icon button.
  - id: theme-select
    selector: '[data-testid="app-theme-select"]'
    kind: interactive
  - id: theme-options
    selector: '[data-testid^="app-theme-"]'
    kind: interactive
    optional: true       # light/dark/system rows only render while the dropdown is open
    aliases:             # rows render via `testId={`app-theme-${item.mode}`}`; cases use exact ids
      - '[data-testid="app-theme-dark"]'
      - '[data-testid="app-theme-light"]'
      - '[data-testid="app-theme-system"]'
  - id: theme-icon-button
    selector: 'button[aria-label="Cycle application theme"]'
    kind: interactive
    optional: true       # AppThemeIconButton — currently unused outside the title-bar tray
  - id: desktop-control-tooltip
    selector: '[role="tooltip"]'
    kind: display
    optional: true
  - id: root-theme-attr
    selector: 'html'
    kind: display
-->

- `localStorage` key `taomni.appTheme.v1`
- `data-app-theme` 应用到 root document
- Follow system 监听 `prefers-color-scheme` 变化
- 全局 Settings、Welcome、顶部菜单、会话设置标题栏均可快速切换主题
- MenuBar / Ribbon / QuickConnect / Tabs / Sidebar / StatusBar / Cards / Inputs / Buttons / 右键菜单 / 会话设置 / 认证弹窗 全部接入主题变量

---

## 6. 会话管理

### 6.1 SQLite 会话存储 ✅

<!-- feature
id: F6.1
status: done
area: sessions/persistence
files:
  - src-tauri/src/session/
  - src/stubs/tauri-core.ts
controls: []   # backend-only — SQLite persistence + dev-mode IPC stubs; sidebar/editor surfaces belong to F6.2 / F6.3
-->

- 表：`sessions` + `session_groups`
- 命令：`list_sessions / get_session / save_session / delete_session / mark_session_connected / list_session_groups / save_session_group / delete_session_group`
- 应用启动时初始化于 `app_data_dir/taomni.db`
- 浏览器预览模式回退到 `localStorage`（key `taomni.sessions.v1` / `taomni.groups.v1`）

### 6.2 会话树 `SessionTree` ✅

<!-- feature
id: F6.2
status: done
area: sessions
components: [SessionTree, Sidebar]
files:
  - src/components/sidebar/SessionTree.tsx
  - src/components/sidebar/Sidebar.tsx
  - src/components/session/SessionConnectionCommandMenu.tsx
  - src/components/session/SessionConnectMenu.tsx
  - src/lib/customDnD.ts
  - src/lib/sessionConnectionCommand.ts
controls:
  - id: sidebar
    selector: '[data-testid="sidebar"]'
    kind: display
  - id: side-tab-sessions
    selector: '[data-testid="side-tab-sessions"]'
    kind: interactive
  - id: session-tree
    selector: '[data-testid="session-tree"]'
    kind: display
  - id: session-protocol-label
    selector: '[data-testid="session-protocol-label"]'
    kind: display
  - id: session-tree-item       # individual row; pair with [data-session-name=...] / [data-session-type=...]
    selector: '[data-testid="session-tree-item"]'
    kind: interactive
  - id: session-tree-folder
    selector: '[data-testid="session-tree-folder"]'
    kind: interactive
  - id: context-connect
    selector: '[data-testid="context-menu-item-connect"]'
    kind: interactive
  - id: context-connect-detached
    selector: '[data-testid="context-menu-item-connect-detached"]'
    kind: interactive
  - id: context-move-to-folder
    selector: '[data-testid="context-menu-item-move-to-folder"]'
    kind: interactive
    optional: true
  - id: context-move-root
    selector: '[data-testid="context-menu-item-user-sessions"]'
    kind: interactive
    optional: true
  - id: context-move-destination
    selector: '[data-testid^="context-menu-item-user-sessions-"]'
    aliases: ['[data-testid="context-menu-item-user-sessions-qa-selection-target"]']
    kind: interactive
    optional: true
  - id: drag-preview
    selector: '[data-custom-drag-ghost="true"]'
    kind: display
    optional: true
  - id: session-search
    selector: '[data-testid="session-search"]'
    kind: interactive
  - id: session-new
    selector: '[data-testid="session-new"]'
    kind: interactive
  - id: session-edit
    selector: '[data-testid="session-edit"]'
    kind: interactive
  - id: context-edit
    selector: '[data-testid="context-menu-item-edit"]'
    kind: interactive
    optional: true       # visible from a saved session context menu
  - id: session-duplicate
    selector: '[data-testid="session-duplicate"]'
    kind: interactive
  - id: session-delete
    selector: '[data-testid="session-delete"]'
    kind: interactive
  - id: context-set-terminal-theme
    selector: '[data-testid="context-menu-item-set-terminal-theme"]'
    kind: interactive
    optional: true       # visible from a saved session context menu
  - id: context-copy-connection-command
    selector: '[data-testid="context-menu-item-copy-connection-command"]'
    kind: interactive
    optional: true       # visible from a command-capable saved session context menu
  - id: context-copy-command-posix
    selector: '[data-testid="context-menu-item-copy-command-posix"]'
    kind: interactive
    optional: true       # visible from the copy connection command flyout
  - id: context-copy-command-powershell
    selector: '[data-testid="context-menu-item-copy-command-powershell"]'
    kind: interactive
    optional: true       # visible from the copy connection command flyout
  - id: context-copy-command-posix-basic
    selector: '[data-testid="context-menu-item-copy-command-posix-basic"]'
    kind: interactive
    optional: true       # visible for SSH sessions under Linux/macOS
  - id: context-copy-command-posix-jump
    selector: '[data-testid="context-menu-item-copy-command-posix-jump"]'
    kind: interactive
    optional: true       # visible for SSH sessions under Linux/macOS
  - id: context-copy-command-posix-forwards
    selector: '[data-testid="context-menu-item-copy-command-posix-forwards"]'
    kind: interactive
    optional: true       # visible for SSH sessions under Linux/macOS
  - id: context-copy-command-posix-full
    selector: '[data-testid="context-menu-item-copy-command-posix-full"]'
    kind: interactive
    optional: true       # visible for SSH sessions under Linux/macOS
  - id: context-copy-command-powershell-basic
    selector: '[data-testid="context-menu-item-copy-command-powershell-basic"]'
    kind: interactive
    optional: true       # visible for SSH sessions under Windows PowerShell
  - id: context-copy-command-powershell-jump
    selector: '[data-testid="context-menu-item-copy-command-powershell-jump"]'
    kind: interactive
    optional: true       # visible for SSH sessions under Windows PowerShell
  - id: context-copy-command-powershell-forwards
    selector: '[data-testid="context-menu-item-copy-command-powershell-forwards"]'
    kind: interactive
    optional: true       # visible for SSH sessions under Windows PowerShell
  - id: context-copy-command-powershell-full
    selector: '[data-testid="context-menu-item-copy-command-powershell-full"]'
    kind: interactive
    optional: true       # visible for SSH sessions under Windows PowerShell
  - id: context-terminal-theme-options
    selector: '[data-testid^="session-terminal-theme-option-"]'
    kind: interactive
    optional: true       # visible while the terminal theme flyout is open
-->

- 分组树（展开 / 折叠 / 拖拽到分组）
- 搜索框 `session-search`
- 双击 → 触发连接
- 右键菜单：Connect / Copy connection command / Edit / Duplicate / Move to folder / Set terminal theme / Delete
- 「最近连接」区域

### 6.3 会话编辑器 `SessionEditor` ✅

<!-- feature
id: F6.3
status: done
area: sessions
components: [SessionEditor]
files:
  - src/components/session/SessionEditor.tsx
controls:
  - id: key-generator
    selector: '[data-testid="session-key-generator"]'
    kind: display
  - id: key-output-path
    selector: '[data-testid="session-key-output-path"]'
    kind: interactive
  - id: key-passphrase
    selector: '[data-testid="session-key-passphrase"]'
    kind: interactive
  - id: key-comment
    selector: '[data-testid="session-key-comment"]'
    kind: interactive
  - id: key-create
    selector: '[data-testid="session-key-create"]'
    kind: interactive
  - id: key-result
    selector: '[data-testid="session-key-result"]'
    kind: display
  - id: ssh-cipher
    selector: '[data-testid="session-ssh-cipher"]'
    kind: interactive
  - id: ssh-kex
    selector: '[data-testid="session-ssh-kex"]'
    kind: interactive
  - id: ssh-mac
    selector: '[data-testid="session-ssh-mac"]'
    kind: interactive
  - id: custom-icon-value
    selector: 'input[aria-label="Custom session icon"]'
    kind: interactive
  - id: terminal-bookmark-background
    selector: '[data-testid="session-terminal-background"]'
    kind: display
  - id: clickhouse-http-port
    selector: 'input[aria-label="ClickHouse HTTP port"]'
    kind: interactive
  - id: database-test-connection
    selector: '[data-testid="db-test-connection"]'
    kind: interactive
  - id: clickhouse-protocol
    selector: '[data-testid="session-clickhouse-protocol"]'
    kind: interactive
  - id: custom-proxy
    selector: '[data-testid="session-custom-proxy"]'
    kind: display
  # Dialog frame
  - id: editor
    selector: '[data-testid="session-editor"]'
    kind: display
  # Protocol selectors (dynamic: session-proto-${id.toLowerCase()})
  - id: proto-ssh
    selector: '[data-testid="session-proto-ssh"]'
    kind: interactive
  - id: proto-sftp
    selector: '[data-testid="session-proto-sftp"]'
    kind: interactive
  - id: proto-rdp
    selector: '[data-testid="session-proto-rdp"]'
    kind: interactive
  - id: proto-vnc
    selector: '[data-testid="session-proto-vnc"]'
    kind: interactive
  - id: proto-ftp
    selector: '[data-testid="session-proto-ftp"]'
    kind: interactive
  - id: proto-telnet
    selector: '[data-testid="session-proto-telnet"]'
    kind: interactive
  - id: proto-rlogin
    selector: '[data-testid="session-proto-rlogin"]'
    kind: interactive
  - id: proto-mosh
    selector: '[data-testid="session-proto-mosh"]'
    kind: interactive
  - id: proto-serial
    selector: '[data-testid="session-proto-serial"]'
    kind: interactive
  - id: proto-browser
    selector: '[data-testid="session-proto-browser"]'
    kind: interactive
  - id: proto-shell
    selector: '[data-testid="session-proto-shell"]'
    kind: interactive
  - id: proto-proxy
    selector: '[data-testid="session-proto-proxy"]'
    kind: interactive
  - id: proto-file
    selector: '[data-testid="session-proto-file"]'
    kind: interactive
    optional: true
  - id: proto-wsl
    selector: '[data-testid="session-proto-wsl"]'
    kind: interactive
    optional: true        # WSL session type — form body owned by F9.8
  - id: proto-mysql
    selector: '[data-testid="session-proto-mysql"]'
    kind: interactive
    optional: true        # DB session type — form body owned by F-DB-1
  - id: proto-postgresql
    selector: '[data-testid="session-proto-postgresql"]'
    kind: interactive
    optional: true        # DB session type — form body owned by F-DB-1
  - id: proto-panweidb
    selector: '[data-testid="session-proto-panweidb"]'
    kind: interactive
    optional: true        # DB session type — form body owned by F-DB-1
  - id: proto-oracle
    selector: '[data-testid="session-proto-oracle"]'
    kind: interactive
  - id: proto-sqlserver
    selector: '[data-testid="session-proto-sqlserver"]'
    kind: interactive
  - id: proto-starrocks
    selector: '[data-testid="session-proto-starrocks"]'
    kind: interactive
  - id: proto-presto
    selector: '[data-testid="session-proto-presto"]'
    kind: interactive
  - id: proto-s3
    selector: '[data-testid="session-proto-s3"]'
    kind: interactive
  - id: objectstorage-section
    selector: '[data-testid="session-section-objectstorage"]'
    kind: interactive
  - id: storage-provider
    selector: '[data-testid="session-storage-provider"]'
    kind: interactive
  - id: proto-clickhouse
    selector: '[data-testid="session-proto-clickhouse"]'
    kind: interactive
    optional: true        # DB session type — form body owned by F-DB-1
  - id: proto-redis
    selector: '[data-testid="session-proto-redis"]'
    kind: interactive
    optional: true        # Redis session type — form body owned by F-DB-2
  - id: proto-hbaseshell
    selector: '[data-testid="session-proto-hbaseshell"]'
    kind: interactive
    optional: true        # HBase session type — form body owned by F-DB-3
  - id: proto-mail
    selector: '[data-testid="session-proto-mail"]'
    kind: interactive
    optional: true
  - id: session-section-mail
    selector: '[data-testid="session-section-mail"]'
    kind: interactive
    optional: true
  - id: mail-imap-port
    selector: 'input[aria-label="IMAP port"]'
    kind: interactive
    optional: true
  - id: mail-smtp-port
    selector: 'input[aria-label="SMTP port"]'
    kind: interactive
    optional: true
  - id: mail-imap-server
    selector: 'input[aria-label="IMAP server"]'
    kind: interactive
    optional: true
  - id: mail-smtp-server
    selector: 'input[aria-label="SMTP server"]'
    kind: interactive
    optional: true
  - id: mail-email-user
    selector: 'input[aria-label="Mail email or username"]'
    kind: interactive
    optional: true
  - id: mail-password
    selector: 'input[aria-label="Mail password or app password token"]'
    kind: interactive
    optional: true
  # Top-level connection fields (visible when SSH/SFTP/VNC/RDP)
  - id: host
    selector: '[data-testid="session-host"]'
    kind: interactive
  - id: user
    selector: '[data-testid="session-user"]'
    kind: interactive
  - id: specify-username
    selector: '[data-testid="session-specify-username"]'
    kind: interactive
  - id: port
    selector: '[data-testid="session-port"]'
    kind: interactive
  - id: name
    selector: '[data-testid="session-name"]'
    kind: interactive
  - id: file-target
    selector: '[data-testid="session-file-target"]'
    kind: interactive
    optional: true        # only visible for file-browser proto
  - id: planned-client-note
    selector: '[data-testid="session-planned-client-note"]'
    kind: display
    optional: true        # only visible when a future protocol is explicitly marked planned
  - id: serial-section
    selector: '[data-testid="session-serial-section"]'
    kind: display
    optional: true        # only visible for Serial proto
  - id: serial-device
    selector: '[data-testid="session-serial-device"]'
    kind: interactive
    optional: true        # only visible for Serial proto
  - id: serial-baud
    selector: '[data-testid="session-serial-baud"]'
    kind: interactive
    optional: true        # only visible for Serial proto
  - id: local-shell-section
    selector: '[data-testid="session-local-shell-section"]'
    kind: display
    optional: true        # only visible for Shell proto
  - id: local-shell-select
    selector: '[data-testid="local-shell-select"]'
    kind: interactive
    optional: true        # only visible for Shell proto
  - id: local-shell-preview
    selector: '[data-testid="local-shell-preview"]'
    kind: display
    optional: true        # only visible for Shell proto
  # Section tabs (dynamic: session-section-${t.id})
  - id: section-bookmark
    selector: '[data-testid="session-section-bookmark"]'
    kind: interactive
  - id: section-advanced
    selector: '[data-testid="session-section-advanced"]'
    kind: interactive
  - id: section-terminal
    selector: '[data-testid="session-section-terminal"]'
    kind: interactive
    optional: true        # absent for Mail and RDP
  - id: section-mappings
    selector: '[data-testid="session-section-mappings"]'
    kind: interactive
    optional: true        # only present for SFTP sessions
  - id: section-appearance
    selector: '[data-testid="session-section-appearance"]'
    kind: interactive
    optional: true        # Mail uses a mail-specific Appearance tab
  - id: section-network
    selector: '[data-testid="session-section-network"]'
    kind: interactive
  - id: section-database
    selector: '[data-testid="session-section-database"]'
    kind: interactive
    optional: true        # only present for DB protos; body owned by F-DB-1/F-DB-2
  - id: hbase-section
    selector: '[data-testid="session-hbase-section"]'
    kind: display
    optional: true        # only present for HBaseShell; body owned by F-DB-3
  - id: sftp-maximize
    selector: '[data-testid="sftp-maximize"]'
    kind: interactive
    optional: true
  - id: sftp-mappings-body
    selector: '[data-testid="session-sftp-mappings-section"]'
    kind: display
    optional: true        # only present for the SFTP mappings section
  # Section bodies
  - id: advanced-body
    selector: '[data-testid="advanced-ssh-settings"]'
    kind: display
  - id: advanced-x11-forwarding
    selector: '[data-testid="session-x11-forwarding-toggle"]'
    kind: interactive
  - id: advanced-x11-trusted
    selector: '[data-testid="session-x11-trusted-toggle"]'
    kind: interactive
  - id: advanced-compression
    selector: '[data-testid="session-compression-toggle"]'
    kind: interactive
  - id: terminal-body
    selector: '[data-testid="terminal-settings"]'
    kind: display
    optional: true        # not used by Mail Appearance
  - id: network-body
    selector: '[data-testid="network-settings"]'
    kind: display
  - id: bookmark-body
    selector: '[data-testid="bookmark-settings"]'
    kind: display
  # Advanced SSH inputs
  - id: advanced-execute-command
    selector: 'input[aria-label="Execute command"]'
    kind: interactive
  - id: advanced-remote-environment
    selector: '[data-testid="session-remote-environment"]'
    kind: interactive
  - id: advanced-ssh-browser-type
    selector: '[data-testid="session-ssh-browser-type"]'
    kind: display
  - id: advanced-ssh-password
    selector: 'input[aria-label="SSH password"]'
    kind: interactive
    optional: true        # only when authMethod=Password
  - id: save-in-vault
    selector: '[data-testid="session-save-in-vault"]'
    kind: interactive
    optional: true        # only when authMethod=Password and vault is not empty
  - id: advanced-private-key
    selector: 'input[aria-label="Private key path"]'
    kind: interactive
    optional: true        # only when authMethod=PrivateKey
  - id: advanced-do-not-exit
    selector: '[data-testid="session-do-not-exit"]'
    kind: interactive
  - id: advanced-auth-password
    selector: '[data-testid="session-auth-password"]'
    kind: interactive
  - id: advanced-auth-private-key
    selector: '[data-testid="session-auth-privatekey"]'
    kind: interactive
  - id: advanced-auth-agent
    selector: '[data-testid="session-auth-agent"]'
    kind: interactive
  - id: advanced-auth-gssapi
    selector: '[data-testid="session-auth-gssapi"]'
    kind: interactive
  - id: advanced-jump-host
    selector: 'input[aria-label="Jump host"]'
    kind: interactive
    optional: true
  - id: advanced-jump-user
    selector: 'input[aria-label="Jump user"]'
    kind: interactive
    optional: true
  - id: advanced-jump-port
    selector: 'input[aria-label="Jump port"]'
    kind: interactive
    optional: true
  - id: network-jump-password
    selector: '[data-testid="session-jump-password"]'
    kind: interactive
    optional: true
  - id: network-jump-key
    selector: '[data-testid="session-jump-key"]'
    kind: interactive
    optional: true
  - id: network-jump-source
    selector: '[data-testid="session-jump-source"]'
    kind: interactive
    optional: true
  - id: network-jump-auth
    selector: '[data-testid="session-jump-auth"]'
    kind: interactive
    optional: true
  # Network inputs
  - id: network-proxy-kind
    selector: '[data-testid="session-proxy-kind"]'
    kind: interactive
    optional: true
  - id: network-proxy-host
    selector: 'input[aria-label="Proxy host"]'
    kind: interactive
  - id: network-proxy-port
    selector: 'input[aria-label="Proxy port"]'
    kind: interactive
  - id: network-proxy-user
    selector: 'input[aria-label="Proxy username"]'
    kind: interactive
  - id: network-proxy-password
    selector: 'input[aria-label="Proxy password"]'
    kind: interactive
  - id: network-proxy-save-auth
    selector: '[data-testid="session-proxy-save-auth"]'
    kind: interactive
  - id: network-proxy-source
    selector: '[data-testid="session-proxy-source"]'
    kind: interactive
    optional: true        # only when a saved Proxy session is available
  - id: network-keepalive
    selector: 'input[aria-label="Keep-alive interval"]'
    kind: interactive
  - id: network-keepalive-toggle
    selector: '[data-testid="session-keepalive-toggle"]'
    kind: interactive
  - id: network-tcp-nodelay
    selector: '[data-testid="session-tcp-nodelay-toggle"]'
    kind: interactive
  - id: network-ip-version
    selector: '[data-testid="session-ip-version"]'
    kind: interactive
  - id: network-new-forward-local
    selector: 'input[aria-label="New forward local address"]'
    kind: interactive
  - id: network-new-forward-remote
    selector: 'input[aria-label="New forward remote address"]'
    kind: interactive
  - id: network-new-forward-desc
    selector: 'input[aria-label="New forward description"]'
    kind: interactive
  - id: network-add-forward
    selector: '[data-testid="session-forward-add"]'
    kind: interactive
  - id: network-forward-local
    selector: 'input[aria-label="Forward local address"]'
    kind: interactive
    optional: true        # rendered for each saved forwarding row
  - id: network-forward-remote
    selector: 'input[aria-label="Forward remote address"]'
    kind: interactive
    optional: true        # rendered for each saved forwarding row
  - id: network-forward-desc
    selector: 'input[aria-label="Forward description"]'
    kind: interactive
    optional: true        # rendered for each saved forwarding row
  - id: network-remove-forward
    selector: '[data-testid^="session-forward-remove-"]'
    kind: interactive
    optional: true
  # Bookmark inputs
  - id: bookmark-background
    selector: 'input[aria-label="Background image"]'
    kind: interactive
  - id: bookmark-background-browse
    selector: '[data-testid="session-background-browse"]'
    kind: interactive
  - id: bookmark-bg-opacity
    selector: 'input[aria-label="Background opacity"]'
    kind: interactive
  - id: bookmark-description
    selector: 'textarea[aria-label="Description notes"]'
    kind: interactive
  - id: bookmark-tags
    selector: 'input[aria-label="Tags"]'
    kind: interactive
  - id: bookmark-extra-params
    selector: 'input[aria-label="Additional parameters"]'
    kind: interactive
  - id: bookmark-shortcut
    selector: 'input[aria-label="Keyboard shortcut"]'
    kind: interactive
  - id: bookmark-folder
    selector: '[data-testid="session-folder-select"]'
    kind: interactive
  - id: bookmark-custom-icon
    selector: '[data-testid="session-custom-icon"]'
    kind: interactive
  - id: bookmark-disable-ai-write
    selector: '[data-testid="session-disable-ai-write"]'
    kind: interactive
  - id: startup-auto-connect-testid
    selector: '[data-testid="session-auto-connect"]'
    kind: interactive
  - id: startup-open-new-window-testid
    selector: '[data-testid="session-open-new-window"]'
    kind: interactive
  - id: startup-reconnect-testid
    selector: '[data-testid="session-reconnect"]'
    kind: interactive
  # Footer
  - id: test-connection
    selector: '[data-testid="session-test-connection"]'
    kind: interactive
  - id: test-result-summary
    selector: '[data-testid="session-test-result-summary"]'
    kind: display
  - id: session-create-open
    selector: '[data-testid="session-create-open"]'
    kind: interactive
    optional: true
  - id: session-create-detached
    selector: '[data-testid="session-create-detached"]'
    kind: interactive
    optional: true
  - id: save
    selector: '[data-testid="session-save"]'
    kind: interactive
  - id: save-as-proxy-session
    selector: '[data-testid="session-save-as-proxy-session"]'
    kind: interactive
    optional: true
  - id: save-as-template
    selector: '[data-testid="session-save-template"]'
    kind: interactive
  - id: reset
    selector: '[data-testid="session-reset"]'
    kind: interactive
  - id: delete
    selector: '[data-testid="session-delete-editor"]'
    kind: interactive
  - id: cancel
    selector: 'button[aria-label="Cancel"]'
    kind: interactive
  - id: new-folder
    selector: '[data-testid="session-new-folder"]'
    kind: interactive
  - id: context-new-folder
    selector: '[data-testid="context-menu-item-new-folder"]'
    kind: interactive
    optional: true
  - id: cancel-testid
    selector: '[data-testid="session-cancel"]'
    kind: interactive
  - id: editor-help
    selector: '[data-testid="session-help"]'
    kind: interactive
  - id: editor-close
    selector: '[data-testid="session-close"]'
    kind: interactive
  - id: host-lookup
    selector: '[data-testid="session-host-lookup"]'
    kind: interactive
  - id: private-key-toggle
    selector: '[data-testid="session-private-key-toggle"]'
    kind: interactive
  - id: private-key-browse
    selector: '[data-testid="session-private-key-browse"]'
    kind: interactive
  - id: private-key-generate
    selector: '[data-testid="session-private-key-generate"]'
    kind: interactive
  - id: expert-settings
    selector: '[data-testid="session-expert-settings"]'
    kind: interactive
  - id: startup-auto-connect
    selector: 'label:has-text("Auto-connect when Taomni starts") input[type="checkbox"]'
    kind: interactive
  - id: startup-open-new-window
    selector: 'label:has-text("Open in new window") input[type="checkbox"]'
    kind: interactive
  - id: startup-reconnect
    selector: 'label:has-text("Reconnect on disconnection") input[type="checkbox"]'
    kind: interactive
-->

- 协议选择：SSH、SFTP、RDP、VNC、Browser、FTP、Telnet、Rlogin、Mosh、Serial、Shell（SSH/SFTP 原生；VNC/RDP 接入基础 client；Browser 打开系统浏览器；FTP/Telnet/Rlogin/Mosh/Serial 启动本地命令行 client；Shell 启动本地终端）
- 基础设置：host、port、username、auth method；远程主机框可粘贴 `ssh -p 2222 user@host` 这类 OpenSSH 命令并填充会话草稿
- Advanced SSH：SSH-browser type、Auto-inject OSC 7、Execute command、跳板机/代理
- Terminal：复用 `TerminalAppearanceSettings` 全套外观控件；Mail 使用独立的邮件外观控件
- Network：Keep-alive、proxy 配置、隧道转发列表（local/remote/dynamic 添加）
- Bookmark：name、group、tags、描述备注
- 顶部主题快速切换条
- Session 类型 Shell/LocalShell：在编辑器中设置启动参数

### 6.4 快速连接栏 `QuickConnect` ✅

<!-- feature
id: F6.4
status: done
area: sessions
components: [QuickConnect]
files:
  - src/components/quickconnect/QuickConnect.tsx
controls:
  - id: bar-root
    selector: '[data-testid="quick-connect"]'
    kind: display
    optional: true       # hidden by default; enable via View -> Quick connect toolbar
  - id: input
    selector: '[data-testid="qc-input"]'
    kind: interactive
  - id: submit
    selector: '[data-testid="qc-submit"]'
    kind: interactive
  - id: back
    selector: '[data-testid="qc-back"]'
    kind: interactive
  - id: forward
    selector: '[data-testid="qc-forward"]'
    kind: interactive
  - id: home
    selector: '[data-testid="qc-home"]'
    kind: interactive
  - id: recent-button         # one of N rendered for each recent session
    selector: '[data-testid="qc-recent"]'
    kind: interactive
    optional: true            # only when there's at least one recent session
  - id: refresh
    selector: '[data-testid="qc-refresh"]'
    kind: interactive
-->

- 地址栏式输入：`ssh://user@host:port`、`ssh user@host:port`、`browser://host`、`ftp://user@host:port`、`serial /dev/ttyUSB0:115200`
- 自动解析协议/用户/主机/端口，本地 Shell/Browser/FTP/Telnet/Rlogin/Mosh/Serial 分流到对应 client 打开路径
- Enter 提交后弹出认证弹窗（密码场景）

### 6.5 认证弹窗 `AuthPrompt` ✅

<!-- feature
id: F6.5
status: done
area: sessions
components: [AuthPrompt]
files:
  - src/components/session/AuthPrompt.tsx
controls:
  - id: prompt
    selector: '[data-testid="auth-prompt"]'
    kind: display
  - id: password
    selector: '[data-testid="auth-password"]'
    kind: interactive
  - id: submit
    selector: '[data-testid="auth-submit"]'
    kind: interactive
  - id: cancel
    selector: '[data-testid="auth-cancel"]'
    kind: interactive
  - id: close
    selector: '[data-testid="auth-close"]'
    kind: interactive
  - id: save-to-vault
    selector: '[data-testid="auth-save-to-vault"]'
    kind: interactive
    optional: true        # only when the vault is available for the prompt
-->

- 密码输入弹窗
- 空密码不可提交（防 Enter 误触）

### 6.6 OpenSSH 配置导入 ✅

<!-- feature
id: F6.6
status: done
area: sessions/import
files:
  - src/lib/sessionImportExport.ts
controls:
  - id: menu-import-sessions
    selector: '[data-testid="menu-import-sessions"]'
    kind: interactive
    optional: true
-->

- 解析 `~/.ssh/config` 并批量导入会话
- Sessions 菜单提供入口

### 6.7 会话 import/export 工具 ✅
- `src/lib/sessionImportExport.ts` 提供导入导出能力（含单元测试）

---

## 7. SFTP 文件浏览器

### 7.1 SFTP 后端（russh-sftp 2.x）✅

<!-- feature
id: F7.1
status: done
area: sftp
files:
  - src-tauri/src/filebrowser/
controls: []   # backend-only — russh-sftp protocol layer; the dual-pane UI is owned by F7.2
-->

- 命令：
  - 连接：`sftp_attach / sftp_detach`
  - 浏览：`sftp_list_remote / sftp_list_local / sftp_local_home / sftp_local_drives / sftp_realpath / sftp_stat`
  - 增删改：`sftp_mkdir / sftp_remove / sftp_rename / sftp_chmod`
  - 读写：`sftp_read_file_text / sftp_write_file_text`
  - 传输：`sftp_upload / sftp_download / sftp_upload_dir / sftp_download_dir / sftp_upload_bytes / sftp_download_bytes`
  - 控制：`sftp_cancel_transfer / sftp_pause_transfer / sftp_resume_transfer`
  - 系统：`sftp_open_path`（xdg-open / open / start）
  - 跨窗口：`open_sftp_window`
- `ActiveSftp` 内持有 `client::Handle` 保持 SSH 连接存活

### 7.2 双面板浏览器 `FileBrowser` ✅

<!-- feature
id: F7.2
status: done
area: sftp
components: [FileBrowser, FilePanel]
files:
  - src/components/filebrowser/LocalFileBrowserPanel.tsx
  - src/components/filebrowser/FileBrowser.tsx
  - src/components/filebrowser/FilePanel.tsx
  - src/components/filebrowser/PathBreadcrumb.tsx
  - src/components/filebrowser/PathCompletionInput.tsx
  - src/lib/pathCompletion.ts
  - src/lib/sftp.ts
controls:
  - id: panel-root
    selector: '[data-testid="sftp-browser"]'
    kind: display
  - id: local-pane
    selector: '[data-testid="sftp-local-pane"]'
    kind: display
  - id: remote-pane
    selector: '[data-testid="sftp-remote-pane"]'
    kind: display
  - id: local-list
    selector: '[data-testid="sftp-local-list"]'
    kind: display
  - id: remote-list
    selector: '[data-testid="sftp-remote-list"]'
    kind: display
  - id: col-header-name
    selector: '[data-testid="col-header-name"]'
    kind: interactive       # click to sort
    aliases:
      - '[data-testid="sftp-remote-pane"] [data-testid="col-header-name"]'
  - id: col-header-size
    selector: '[data-testid="col-header-size"]'
    kind: interactive
    aliases:
      - '[data-testid="sftp-remote-pane"] [data-testid="col-header-size"]'
  - id: col-header-type
    selector: '[data-testid="col-header-type"]'
    kind: interactive
    aliases:
      - '[data-testid="sftp-remote-pane"] [data-testid="col-header-type"]'
  - id: col-header-modified
    selector: '[data-testid="col-header-modified"]'
    kind: interactive
    aliases:
      - '[data-testid="sftp-remote-pane"] [data-testid="col-header-modified"]'
  - id: col-resize-name
    selector: '[data-testid="col-resize-name"]'
    kind: interactive       # drag handle
    aliases:
      - '[data-testid="sftp-remote-pane"] [data-testid="col-resize-name"]'
  - id: col-resize-size
    selector: '[data-testid="col-resize-size"]'
    kind: interactive
    aliases:
      - '[data-testid="sftp-remote-pane"] [data-testid="col-resize-size"]'
  - id: col-resize-modified
    selector: '[data-testid="col-resize-modified"]'
    kind: interactive
    aliases:
      - '[data-testid="sftp-remote-pane"] [data-testid="col-resize-modified"]'
  - id: breadcrumb-drives-root
    selector: '[data-testid="breadcrumb-drives-root"]'
    kind: interactive
    optional: true          # Windows-only drives breadcrumb
  - id: preview-close
    selector: '[data-testid="sftp-preview-close"]'
    kind: interactive
    optional: true
-->

- 远程面板 + 本地面板（左右或上下，可切换 orientation）
- 列：图标 / 名称 / 大小 / 修改时间 / 类型 / 权限 / 所有者
- 列头点击排序
- 路径面包屑 + 路径输入框（Enter 跳转）
- 工具条：刷新、上一级、Home、新建文件、新建文件夹、上传、下载、预览、删除
- 多选 + 全选
- 本地新建文件、本地删除、本地上传到远程
- 远程预览（`sftp_remote_preview`）

### 7.3 文件传输队列 ✅

<!-- feature
id: F7.3
status: done
area: sftp
files:
  - src/components/filebrowser/FileTransferQueue.tsx
controls:
  - id: queue-root
    selector: '[data-testid="sftp-transfer-queue"]'
    kind: display
  - id: queue-close
    selector: '[data-testid="sftp-transfer-queue-close"]'
    kind: interactive
-->

- 状态：进度条、速度、ETA、状态徽章
- 操作：暂停 / 恢复 / 取消 / 重试
- 暂停事件 `sftp-paused-{id}` 即时反馈
- TC-SFTP-1023 覆盖 SSH 压缩上传、取消后重试及二进制与文本回读校验。手动清理只移除当前队列已完成、已取消和失败的记录。
- 文件夹传输：双向 `sftp_upload_dir` / `sftp_download_dir`（预先 dir_size 计算总量，按文件聚合进度）
- 跨窗口同步：`BroadcastChannel taomni.sftp.sync` 镜像同源窗口的传输队列
- 入队时记录 `kind: file | dir`，重试路由到正确命令
- 批量上传 / 下载吞吐优化：合并复制粘贴和拖拽路径，减少多文件场景下的 IPC 抖动
- 复制粘贴：跨面板复制粘贴文件（参考 OS 行为，配合 `application/x-taomni-files` MIME）

### 7.4 SFTP 入口（三种）✅

<!-- feature
id: F7.4
status: done
area: sftp
files:
  - src/components/filebrowser/FileBrowser.tsx
  - src/components/filebrowser/FileToolbar.tsx
  - src/components/filebrowser/SftpDetachedWindow.tsx
  - src/components/filebrowser/SftpFloatingButton.tsx
  - src/layouts/main/reattachSftp.ts
controls:
  - id: floating-entry
    selector: '[data-testid="sftp-floating-button"]'
    kind: interactive
    optional: true       # SSH attached panel is hidden
  - id: restore-sidebar
    selector: '[data-testid="sftp-reattach"]'
    kind: interactive
    optional: true       # detached SFTP window
  - id: detached-window
    selector: '[data-testid="sftp-detached-window"]'
    kind: display
    optional: true
  - id: detach
    selector: '[data-testid="sftp-detach"]'
    kind: interactive
    optional: true       # only when host wires onDetach
  - id: close
    selector: '[data-testid="sftp-close"]'
    kind: interactive
    optional: true       # only when host wires onClose (attached sidebar)
  - id: orientation-toggle
    selector: '[data-testid="sftp-orientation-toggle"]'
    kind: interactive
  - id: local-detach           # toolbar detach (FileToolbar testId={`sftp-${side}-detach`})
    selector: '[data-testid="sftp-local-detach"]'
    kind: interactive
    optional: true
  - id: remote-detach
    selector: '[data-testid="sftp-remote-detach"]'
    kind: interactive
    optional: true
-->

- **附加侧边栏**：SSH 终端的 `…` 菜单始终保留 `attached-sftp-toggle`，Sessions 树展开或收缩均不迁移到左栏。面板隐藏时显示小型可拖动的 `sftp-floating-button`，打开后悬浮入口消失；面板右上角的隐藏图标恢复悬浮入口及其位置。目录仅由显式导航和 Sync 按钮更新。
- **独立标签页**：从会话编辑器选择 `SessionType::SFTP` → 全标签 `FileBrowser`，未激活时仍挂载以保持传输
- **分离窗口**：附加 / 独立两种均提供 Detach 入口；窗口顶部 `sftp-reattach` 将当前远端、本地目录还原到原侧边面板或原 SFTP 标签，保留 SSH 终端。源标签已关闭时恢复为独立 SFTP 标签。
  - Tauri：通过 `open_sftp_window` 打开真实 OS WebviewWindow
  - 浏览器：`window.open` 兜底
  - 使用独立 sessionId（`__detached`）避免与父窗口共享 SFTP channel
  - 通过 `localStorage` `taomni.sftp.detached.<sid>` 传递凭证
  - 父窗口 OSC 7 cwd 通过 `BroadcastChannel` 同步给分离窗口

### 7.5 面板交互 ✅

<!-- feature
id: F7.5
status: done
area: sftp
files:
  - src-tauri/src/lib.rs
  - src/components/filebrowser/FileToolbar.tsx
  - src/components/filebrowser/FilePanel.tsx
  - src/components/filebrowser/PathBreadcrumb.tsx
  - src/components/filebrowser/ChmodDialog.tsx
  - src/lib/customDnD.ts
controls:
  # path input + breadcrumb (FilePanel renders PathBreadcrumb with testId={`sftp-${side}-path`})
  - id: local-path
    selector: '[data-testid="sftp-local-path"]'
    kind: interactive       # click to edit, Enter to navigate
    aliases:
      - 'input[data-testid="sftp-local-path"]'
  - id: remote-path
    selector: '[data-testid="sftp-remote-path"]'
    kind: interactive
    aliases:
      - 'input[data-testid="sftp-remote-path"]'  # transient edit-mode input
  - id: local-path-edit
    selector: '[data-testid="sftp-local-path-edit"]'
    kind: interactive
  - id: remote-path-edit
    selector: '[data-testid="sftp-remote-path-edit"]'
    kind: interactive
  - id: local-path-segments
    selector: '[data-testid="sftp-local-path-segments"]'
    kind: display
    optional: true       # hidden while editing the address
  - id: remote-path-segments
    selector: '[data-testid="sftp-remote-path-segments"]'
    kind: display
    optional: true       # hidden while editing the address
  - id: local-path-suggestions
    selector: '[data-testid="sftp-local-path-suggestions"]'
    kind: display
    optional: true
  - id: remote-path-suggestions
    selector: '[data-testid="sftp-remote-path-suggestions"]'
    kind: display
    optional: true
  - id: local-path-option
    selector: '[data-testid="sftp-local-path-suggestions"] [role="option"]'
    kind: interactive
    optional: true
  - id: remote-path-option
    selector: '[data-testid="sftp-remote-path-suggestions"] [role="option"]'
    kind: interactive
    optional: true
  # toolbar — local side
  - id: local-back
    selector: '[data-testid="sftp-local-back"]'
    kind: interactive
  - id: local-forward
    selector: '[data-testid="sftp-local-forward"]'
    kind: interactive
  - id: local-up
    selector: '[data-testid="sftp-local-up"]'
    kind: interactive
  - id: local-refresh
    selector: '[data-testid="sftp-local-refresh"]'
    kind: interactive
  - id: local-upload-selected
    selector: '[data-testid="sftp-local-upload-selected"]'
    kind: interactive
    optional: true       # only when host wires onUploadSelected
  - id: local-open-selected
    selector: '[data-testid="sftp-local-open-selected"]'
    kind: interactive
    optional: true
  - id: local-reveal-in-os
    selector: '[data-testid="sftp-local-reveal-in-os"]'
    kind: interactive
    optional: true
  - id: local-new-folder
    selector: '[data-testid="sftp-local-new-folder"]'
    kind: interactive
  - id: local-new-file
    selector: '[data-testid="sftp-local-new-file"]'
    kind: interactive
    optional: true
  - id: local-delete
    selector: '[data-testid="sftp-local-delete"]'
    kind: interactive
    optional: true
  - id: local-chmod
    selector: '[data-testid="sftp-local-chmod"]'
    kind: interactive
    optional: true
  - id: local-preview
    selector: '[data-testid="sftp-local-preview"]'
    kind: interactive
    optional: true
  - id: local-toggle-hidden
    selector: '[data-testid="sftp-local-toggle-hidden"]'
    kind: interactive
  - id: local-filter
    selector: '[data-testid="sftp-local-filter"]'
    kind: interactive
  - id: local-listing-status
    selector: '[data-testid="sftp-local-listing-status"]'
    kind: display
    optional: true       # only while hidden/filter/unreadable diagnostics exist
  - id: local-access-warning
    selector: '[data-testid="sftp-local-access-warning"]'
    kind: display
    optional: true       # native filesystem only, when individual entries cannot be read
  - id: local-clear-filter
    selector: '[data-testid="sftp-local-clear-filter"]'
    kind: interactive
    optional: true       # only while filter text is non-empty
  - id: local-show-hidden-filtered
    selector: '[data-testid="sftp-local-show-hidden-filtered"]'
    kind: interactive
    optional: true       # only while hidden entries are suppressed
  # toolbar — remote side
  - id: remote-back
    selector: '[data-testid="sftp-remote-back"]'
    kind: interactive
  - id: remote-forward
    selector: '[data-testid="sftp-remote-forward"]'
    kind: interactive
  - id: remote-up
    selector: '[data-testid="sftp-remote-up"]'
    kind: interactive
  - id: remote-refresh
    selector: '[data-testid="sftp-remote-refresh"]'
    kind: interactive
  - id: remote-download-selected
    selector: '[data-testid="sftp-remote-download-selected"]'
    kind: interactive
    optional: true
  - id: remote-upload-from-disk
    selector: '[data-testid="sftp-remote-upload-from-disk"]'
    kind: interactive
    optional: true
  - id: remote-new-folder
    selector: '[data-testid="sftp-remote-new-folder"]'
    kind: interactive
  - id: remote-new-file
    selector: '[data-testid="sftp-remote-new-file"]'
    kind: interactive
    optional: true
  - id: remote-delete
    selector: '[data-testid="sftp-remote-delete"]'
    kind: interactive
    optional: true
  - id: remote-chmod
    selector: '[data-testid="sftp-remote-chmod"]'
    kind: interactive
    optional: true
  - id: remote-preview
    selector: '[data-testid="sftp-remote-preview"]'
    kind: interactive
    optional: true
  - id: remote-toggle-hidden
    selector: '[data-testid="sftp-remote-toggle-hidden"]'
    kind: interactive
  - id: remote-filter
    selector: '[data-testid="sftp-remote-filter"]'
    kind: interactive
  - id: remote-listing-status
    selector: '[data-testid="sftp-remote-listing-status"]'
    kind: display
    optional: true       # only while hidden/filter diagnostics exist
  - id: remote-access-warning
    selector: '[data-testid="sftp-remote-access-warning"]'
    kind: display
    optional: true       # reserved for partial remote listings
  - id: remote-clear-filter
    selector: '[data-testid="sftp-remote-clear-filter"]'
    kind: interactive
    optional: true       # only while filter text is non-empty
  - id: remote-show-hidden-filtered
    selector: '[data-testid="sftp-remote-show-hidden-filtered"]'
    kind: interactive
    optional: true       # only while hidden entries are suppressed
  - id: remote-open-terminal-here
    selector: '[data-testid="sftp-remote-open-terminal-here"]'
    kind: interactive
    optional: true
  # Right-click context-menu items (rendered by the shared ContextMenu surface)
  - id: ctx-permissions
    selector: '[data-testid="context-menu-item-permissions"]'
    kind: interactive
    aliases:
      - 'text="Permissions…"'
  - id: ctx-rename
    selector: '[data-testid="context-menu-item-rename"]'
    kind: interactive
    aliases:
      - 'text="Rename"'
  - id: ctx-delete
    selector: '[data-testid="context-menu-item-delete"]'
    kind: interactive
    optional: true       # also reachable via toolbar; menu item only fires when right-click chooses it
  # ChmodDialog (opened by ctx-permissions)
  - id: chmod-dialog
    selector: '[aria-label="Permissions"]'
    kind: display
  - id: chmod-octal
    selector: '#chmod-octal'
    kind: interactive
  - id: chmod-apply
    selector: 'role=button[name="Apply"]'
    kind: interactive
-->

- 右键菜单：
  - 远程：Download to local、Rename、Permissions（chmod）、Delete、New folder、New file
  - 本地：对应操作
- chmod 对话框：Owner / Group / Other 三组权限位 + Apply
- 地址栏：SFTP、本地 File 会话及对象存储的共享地址栏输入时自动下拉目录候选；Tab 补全唯一候选或公共前缀，↑↓ 选择，回车导航，鼠标选择保留输入焦点以继续补全。仅提供目录（含目录符号链接），支持空格、Unicode、相对路径、主目录缩写及本地 Windows 驱动器/UNC 路径；隐藏目录可用 `.` 前缀显式发现。异步查询不修改当前面板或历史，忽略失效请求，查询失败后可继续手动导航。
- 补全覆盖：`TC-PATH-LOCAL-01` 与 `TC-PATH-SFTP-01` 均含 browser/native；原生验证实际本地文件系统与 SSH/SFTP 边界，browser 的本地 VFS 不作为原生证据。对象存储 provider 接线由 `FilePanelPathCompletion.test.tsx` 覆盖，在线对象存储服务未纳入此次托管场景。
- 路径栏布局：仅路径段区域横向滚动，使用 4px 细滚动条；禁止纵向溢出，编辑按钮固定在右侧。`TC-PATH-LOCAL-02` 从 Welcome 打开文件浏览器，`TC-PATH-SFTP-02` 覆盖附加 SFTP 的远程与本地面板，两者均含 browser/native，检查短路径、长路径、编辑/取消、父目录点击和后退；原生截图与几何断言覆盖 Windows WebView2、Linux WebKitGTK、macOS WKWebView。
- Windows OpenSSH：远程地址栏将复制的 `C:/…` 或 `C:\…` 绝对地址转换为服务端 `/C:/…` 命名空间，目录提示与导航均使用同一路径解析；远程地址断言与 shell 初始化分别使用 fixture 的 SFTP 路径与 shell 路径。
- 跨面板拖拽（REMOTE↔LOCAL）：`customDnD` 指针驱动层 + `application/x-taomni-files` MIME，支持多选与文件夹
- OS 文件拖入远程面板 → 直接上传到当前远程目录
  - Linux/macOS：通过 Tauri `onDragDropEvent` 拿到绝对路径，前端 `sftpStat(side="local") → controller.upload`
  - Windows：通过 webview HTML5 `dataTransfer.files`（拿不到绝对路径，按 File blob 上传）
  - 与跨面板拖拽并存：根据 `dataTransfer.types` 区分 OS drop（`Files` / `text/uri-list`）vs 内部 drop（`application/x-taomni-files`）
  - 主窗口 + 分离 SFTP 窗口 `dragDropEnabled=true`，仅 Windows `disable_drag_drop_handler()`
  - **e2e 测试限制**：依赖真实 OS 拖拽产生的 `DataTransfer.types=Files`/`text/uri-list` 或 Tauri `onDragDropEvent`，Playwright `drag_to` 与 `tauri-driver` 都无法合成此 payload；当前 verb-catalog 也禁止 `dispatchEvent`/`new DataTransfer`。覆盖由单元测试 `src/lib/osFileDrop.test.ts` + `FileToolbarWiring.test.tsx` 承担，平台行为（Win/macOS/Linux）需手动回归
- 双击文件：下载后用系统编辑器打开（"先下载"确认）
- Open terminal here：把远程当前路径发到关联终端（`cd 'path'`）

### 7.6 同步与方向控制 ✅
- 终端 cwd → 远程面板：一次性首次同步 + 手动 Sync 按钮（不再连续追踪）
- Pane orientation：横向/纵向布局切换 + per-scope 持久化（`taomni.sftp.orientation.<scope>`）
- 附加侧边栏默认 vertical，全标签/分离窗口默认 horizontal

### 7.7 浏览器预览模式 SFTP 桥接（开发用）✅
- `vite-plugins/sftpProxy.ts` WebSocket 桥
- `src/stubs/sftpClient.ts`、`localVfs.ts`（IndexedDB 模拟本地 FS）
- 仅 dev 模式启用

---

## 8. SSH 隧道（端口转发）

### 8.1 隧道后端 ✅
- 命令：`list_tunnels / upsert_tunnel / delete_tunnel / start_tunnel / stop_tunnel / start_all_tunnels / stop_all_tunnels / reorder_tunnels / test_tunnel / get_tunnel_status / list_tunnel_statuses`
- 类型：Local / Remote / Dynamic (SOCKS5)
- 应用启动时自动启动 `autostart=true` 的隧道
- 状态通过 `tunnel-status-{id}` 事件推送

### 8.2 隧道管理界面 `TunnelManager` ✅

<!-- feature
id: F8.2
status: done
area: tunnel
components: [TunnelManager, TunnelEditor, ToolsPanel]
files:
  - src/components/tunnel/TunnelManager.tsx
  - src/components/tunnel/TunnelEditor.tsx
  - src/components/sidebar/ToolsPanel.tsx
controls:
  - id: sidebar-entry
    selector: '[data-testid="sidebar-tool-tunneling"]'
    kind: interactive
  - id: panel-root
    selector: '[data-testid="tunnel-manager"]'
    kind: display
  - id: tunnel-list-viewport
    selector: .tunnel-list-viewport
    kind: display
  - id: tunnel-list
    selector: '[data-testid="tunnel-list"]'
    kind: display
  # Footer: bulk actions
  - id: new-tunnel
    selector: '[data-testid="tunnel-new"]'
    kind: interactive
    aliases:
      - 'button:has-text("New SSH tunnel")'   # legacy text-based reference in TC-032..057
  - id: start-all
    selector: '[data-testid="tunnel-start-all"]'
    kind: interactive
  - id: stop-all
    selector: '[data-testid="tunnel-stop-all"]'
    kind: interactive
  - id: exit-button
    selector: '[data-testid="tunnel-exit"]'
    kind: interactive
    optional: true       # only rendered when onClose prop is wired
  # Per-row controls (matched by data-tunnel-id when targeting a specific tunnel)
  - id: row
    selector: '[data-testid="tunnel-row"]'
    kind: display
  - id: row-move-up
    selector: '[data-testid="tunnel-row-move-up"]'
    kind: interactive
  - id: row-move-down
    selector: '[data-testid="tunnel-row-move-down"]'
    kind: interactive
  - id: row-toggle           # central status-column start/stop button
    selector: '[data-testid="tunnel-row-toggle"]'
    kind: interactive
  - id: row-toggle-reveal
    selector: '[data-testid="tunnel-row-toggle-reveal"]'
    kind: interactive
  # Settings-column action icons (rendered via IconBtn — extractor missed them)
  - id: row-edit
    selector: '[data-testid="tunnel-row-edit"]'
    kind: interactive
  - id: row-edit-key
    selector: '[data-testid="tunnel-row-edit-key"]'
    kind: interactive
  - id: row-test
    selector: '[data-testid="tunnel-row-test"]'
    kind: interactive
  - id: row-clone
    selector: '[data-testid="tunnel-row-clone"]'
    kind: interactive
  - id: row-autostart
    selector: '[data-testid="tunnel-row-autostart"]'
    kind: interactive
  - id: row-delete
    selector: '[data-testid="tunnel-row-delete"]'
    kind: interactive
  - id: row-power            # right-edge duplicate of row-toggle
    selector: '[data-testid="tunnel-row-power"]'
    kind: interactive
  # TunnelEditor dialog (modal opened by new-tunnel / row-edit)
  - id: editor-root
    selector: '[data-testid="tunnel-editor"]'
    kind: display
  - id: editor-name
    selector: 'input[placeholder="e.g. postgres-replica"]'
    kind: interactive
  - id: editor-host
    selector: 'input[placeholder="ssh.example.com"]'
    kind: interactive
  - id: editor-user
    selector: 'input[placeholder="user"]'
    kind: interactive
  - id: editor-port
    selector: 'input[placeholder="22"]'
    kind: interactive
  - id: editor-local-port
    selector: 'input[placeholder="0"]'
    kind: interactive
  - id: editor-remote-host
    selector: 'input[placeholder="127.0.0.1"]'
    aliases:
      - 'input[placeholder="db.internal"]'
    kind: interactive
    optional: true       # only rendered for remote-forward / dynamic kinds
  - id: editor-remote-port
    selector: 'input[placeholder="5432"]'
    kind: interactive
    optional: true
  - id: editor-kind-remote
    selector: 'label:has-text("Remote port forwarding") input[type="radio"]'
    kind: interactive
  - id: editor-kind-dynamic
    selector: 'label:has-text("Dynamic port forwarding (SOCKS proxy)") input[type="radio"]'
    kind: interactive
  - id: editor-save
    selector: '[data-testid="tunnel-editor-save"]'
    kind: interactive
    aliases:
      - 'button:has-text("Save")'
  - id: editor-cancel
    selector: '[data-testid="tunnel-editor-cancel"]'
    kind: interactive
    optional: true
  # Activity log (footer, below the tunnel list) — records start/stop/error events
  - id: activity-log
    selector: '[data-testid="tunnel-activity-log"]'
    kind: display
  - id: activity-log-toggle
    selector: '[data-testid="tunnel-activity-log-toggle"]'
    kind: interactive
  - id: activity-log-clear
    selector: '[data-testid="tunnel-activity-log-clear"]'
    kind: interactive
    optional: true       # only visible when the log is expanded
-->

- 列表展示：类型、状态徽章（运行/错误/停止）、本地端口 → 远程地址、关联会话、认证图标
- 操作：启动 / 停止 / 启动全部 / 停止全部 / 测试 / 编辑 / 复制 / 删除 / 显示隐藏认证 / 拖拽排序
- 实时状态订阅 `listenTunnelStatus`
- 编辑器 `TunnelEditor`：填写所有字段、验证
- **活动日志**（`tunnel-activity-log`）：底部可折叠面板，记录隧道启动 / 停止 / 错误事件，显示条数与错误计数徽章；`tunnel-activity-log-toggle` 展开/折叠，展开后 `tunnel-activity-log-clear` 清空（无日志时禁用）

---

## 9. VNC 客户端

### 9.1 嵌入式 VNC client（RFB 协议引擎）✅

<!-- feature
id: F9.1
status: done
area: vnc
files:
  - src-tauri/src/vnc/
  - src-tauri/crates/taomni-vnc-api/
  - src-tauri/crates/taomni-vnc-engine/
  - src-tauri/plugins/vnc-client/
controls: []   # backend-only — RFB protocol + WebSocket bridge; the canvas surface is owned by F9.6
-->

- `taomni-vnc-engine` 提供 RFB 握手、协议编解码、画质策略、帧队列、WebSocket relay 和 Windows 系统光标采样。桌面适配层 `src-tauri/src/vnc/` 提供 IPC、会话记录和代理连接。启用已安装的 VNC Client 模块后，宿主负责认证和帧转发。
- `taomni-vnc-api` 提供核心与宿主共用的连接参数、错误和经认证的转发协议。关闭 `legacy-vnc-client` 的核心调用已启用的签名宿主。
- 宿主专项检查转发凭据、连接探测、帧像素、取消和 TCP/WS 释放。TC-MODULES-053 验证签名安装、禁用时关闭连接及重新启用后恢复原标签。TC-156 验证关闭标签时释放原连接，重开后重新认证、绘制和发送输入。TC-151 和原有剪贴板用例继续覆盖认证与会话。
- TC-MODULES-055 从 Windows 模块商店安装签名包，核对聚焦 VNC 画布后辅助进程的实际路径、摘要和父进程。禁用后检查宿主、辅助进程及 RFB 连接都已退出，原核心进程仍存活。
- TC-MODULES-027 从正式 0.5.10 的 profile 核对签名 VNC 模块可读取原会话记录。启用后记录原位保留，journal 指向核心会话数据库。完整旧行和 LanChat 历史文件摘要参与检查。
- Tauri 命令：`vnc_connect / vnc_cancel_connect / vnc_disconnect / vnc_test_connection / vnc_create_detach_claim / vnc_consume_detach_claim / vnc_set_special_key_capture / vnc_special_key_capture_status`
- 本地动态端口 WebSocket relay：VNC server ↔ 前端 Canvas（前端不再直接持有 TCP 套接字）

### 9.2 RFB 握手与认证 ✅
- 安全类型：None（仅显式 `allow-none`）、VNC password、RFB 18 anonymous TLS + 内层安全协商、RealVNC RA2 / RA2ne（128 / 256 位 AES）、Apple Remote Desktop（RFB 30，macOS 屏幕共享：会话填写 macOS 账户名时用 DH + AES-128 发送账户密码；未填用户名时有 VNCAuth 则用 VNCAuth；会话本身不加密，同样先弹未加密警告；TC-152 在 macOS runner 上连真实屏幕共享）
- macOS 屏幕共享宣告 `RFB 003.889` 时原样回显 `RFB 003.889`（保持标准 3.8 认证与帧编码），并启用 Apple 原生 `0x21`/`0x15`/`0x14`/`0x0b`/`0x1f`（`Z_SYNC_FLUSH`）双向剪贴板同步（TC-160 native fixture）
- 凭据按需询问：没有密码时不回应 VNCAuth、RA2/RA2ne、ARD 的挑战，以 `credentials-required`（认证阶段、不重试）结束这次尝试，由会话内认证表单询问；None 不需要任何输入（VNC-AUTH-002，DEC-VNC-21）
- RA2 子模式：USER_PASS、PASS-only；公钥位长度合法性校验（1024–8192 bit）
- TCP 建连使用独立 15 秒 deadline；RFB 安全协商和认证使用 45 秒 timeout，支持服务端认证限速/延迟，并将超时标记为可重试的 authentication/security 阶段错误
- Tokio socket 交给同步 RFB 解码器前恢复 blocking mode，避免 `WouldBlock` 被误报为认证超时
- RFB 18 TLS 使用匿名密码套件，能够加密传输但不验证服务器身份；`RequireEncryption` 继续 fail closed，VeNCrypt/X509 TLS 和证书校验仍未实现

### 9.3 编码与画面 ✅
- 解码器：Raw（0）、CopyRect（1）、Hextile（5）、ZRLE（16，单一持久 zlib 流）；运行期读缓冲，整矩形解码进后端权威帧缓冲，relay 按 damage 合并（≤16 矩形/帧），WebView 绘制完成即发送最新像素，解码完成立即请求下一增量更新（VNC-PERF-001/002）
- 伪编码：DesktopSize（-223）接收；窗口变化仅调整本地 fit，不宣称或发送 SetDesktopSize；丢帧恢复时才请求全量刷新
- ZRLE 单 zlib 状态贯穿整个 session，已修复历史的 "zrle: eof cpixel" 间歇性断连
- 像素格式 `set_pixel_format_rgba()` 协商成 little-endian RGBA，前端按位图直接渲染；服务器静止时不调度绘制（VNC-PERF-003）
- Tight（7，含 JPEG 质量与 zlib 级别伪编码）与画质 Automatic / High / Medium / Low：Medium/Low 优先 Tight + JPEG，服务器不支持 Tight 时改用降色深像素格式；Automatic 按线路速度升降档；切换像素格式前等待在途更新（VNC-PERF-004，TC-153 native 验证 Low 的编码请求与之后的绘制）
- 首选编码自适应：只认客户端第一个编码的服务器（如 VMware 内置 VNC）用 Raw 回应大块更新时，High/Automatic 依次把 Tight（JPEG 质量 9）、Hextile 移到首位，降色深档改用 Hextile；服务器已按首选编码压缩时不再试探（VNC-PERF-006，DEC-VNC-22）

### 9.4 ExtendedClipboard 互通 ✅
- 实现 ExtendedClipboard 伪编码（`0xC0A1E5CE` + 旧 draft 值 `-1063` 双广告兼容）
- 支持 actions：caps / request / peek / notify / provide
- 支持 formats：text (UTF-8)、HTML、RTF（zlib 压缩）
- 老服务器（vino 等）回落 legacy `ServerCutText / ClientCutText` 路径，并已修复中文剪贴板丢失 / Windows 11 端到端粘贴乱码 / 非 ASCII 粘贴丢失等回归
- 前端 ↔ 后端剪贴板桥：`vncStore` 协调，文本/HTML/RTF 选择性传输

### 9.5 输入处理 ✅
- 鼠标：左/中/右键、滚轮、拖拽（pointer capture）；Windows 上画布无按键时 relay 直接采样系统光标位置，绕开 WebView 按刷新对齐的 pointermove（VNC-PERF-005，`TAOMNI_VNC_NATIVE_POINTER=0` 关闭）
- 键盘：菜单键（默认 F8，可改或关闭）打开会话菜单，AltGr 发送 ISO_Level3_Shift。Windows 会话启用特殊键直通且画布获得焦点时，低级键盘钩子把 Win、Alt+Tab、Alt+Esc、Ctrl+Esc 和 PrtScn 转发到远端。启用签名 VNC 模块后，由模块宿主启动同版本目录的辅助程序，随失焦或会话关闭结束。
- 剪贴板：双向同步，自动切换 Extended / Legacy；连接时不推送本地剪贴板，指针进入画布、窗口重新获得焦点或本地复制时发送变化，远端写入本机后不回送（VNC-CLIP-001）

### 9.6 前端 `VncPanel` ✅

<!-- feature
id: F9.6
status: done
area: vnc
components: [VncPanel, FloatingToolbar, CaptureToolbar, SessionEditor]
files:
  - src/components/plugins/VncSessionPane.tsx
  - src/stubs/modulePreview.ts
  - src-tauri/plugins/vnc-client/renderer/
  - src-tauri/plugins/vnc-client/vite.config.ts
  - src/lib/vnc.ts
  - src/lib/vnc/
  - src/lib/vncOptions.ts
  - src/components/session/SessionEditor.tsx
  # Browser-preview VNC bridge and the scriptable RFB fixture behind vnc_required.
  - vite-plugins/vncProxy.ts
  - vite-plugins/vncBridge.ts
  - vite-plugins/vncDes.ts
  - src/stubs/vncClient.ts
  - .agents/skills/vnc-realvnc-task/scripts/vnc_fixture_server.py
controls:
  - id: vnc-fullscreen-toolbar
    selector: '[data-testid="vnc-fullscreen-toolbar"]'
    kind: display
    optional: true
  - id: vnc-fullscreen-hotzone
    selector: '[data-testid="vnc-fullscreen-hotzone"]'
    kind: interactive
    optional: true
  - id: vnc-menu-maximize
    selector: '[data-testid="vnc-menu-maximize"]'
    kind: interactive
    optional: true
  - id: vnc-bar-fullscreen
    selector: '[data-testid="vnc-bar-fullscreen"]'
    kind: interactive
    optional: true
  - id: vnc-bar-maximize
    selector: '[data-testid="vnc-bar-maximize"]'
    kind: interactive
    optional: true
  # Detach/reattach/fullscreen controls rendered by VncPanel are owned by
  # F-Detach-1 to avoid duplicate selector ownership.
  - id: panel-root
    selector: '[data-testid="vnc-panel"]'
    kind: display
    aliases: ['[data-testid="vnc-panel"][data-frontend-source]']
  - id: canvas
    selector: '[data-testid="vnc-canvas"]'
    kind: display       # pointer / wheel / context-menu handlers fire only after a live RFB session;
                        # TC-151 (both modes) and TC-153 (native) drive it against the hosted vnc_required fixture.
  - id: scale-toggle
    selector: '[data-testid="vnc-scale-toggle"]'
    kind: interactive
    optional: true          # inside the floating toolbar; Scale to 100% / Scale Automatically
  - id: send-ctrl-alt-del
    selector: '[data-testid="vnc-send-cad"]'
    kind: interactive
    optional: true          # connected, not view-only (VNC-INPUT-002)
  - id: maximize-in-window
    selector: '[data-testid="vnc-maximize"]'
    kind: interactive
    optional: true          # connected tab sessions (VNC-SESS-001 / DEC-VNC-10)
  - id: session-menu
    selector: '[data-testid="vnc-session-menu"]'
    kind: interactive
    optional: true          # connected; same menu as F8 (VNC-SESS-001)
  - id: vnc-menu-properties
    selector: '[data-testid="vnc-menu-properties"]'
    kind: interactive
  - id: vnc-prop-quality
    selector: '[data-testid="vnc-prop-quality"]'
    kind: interactive
  - id: vnc-prop-cancel
    selector: '[data-testid="vnc-prop-cancel"]'
    kind: interactive
  - id: vnc-session-info-ok
    selector: '[data-testid="vnc-session-info-ok"]'
    kind: interactive
  - id: menu-info
    selector: '[data-testid="vnc-menu-info"]'
    kind: interactive
    optional: true          # session menu → Information; TC-152 reads the negotiated ARD security type
  - id: menu-quality
    selector: '[data-testid="vnc-menu-quality"]'
    kind: interactive
    optional: true          # session menu → Picture quality submenu (VNC-PERF-004)
  - id: quality-low
    selector: '[data-testid="vnc-quality-low"]'
    kind: interactive
    optional: true          # Picture quality → Low; TC-153 checks the Tight/JPEG SetEncodings
  - id: menu-send-f8
    selector: '[data-testid="vnc-menu-send-f8"]'
    kind: interactive
    optional: true          # session menu → Send F8 (VNC-INPUT-002)
  - id: session-info
    selector: '[data-testid="vnc-session-info"]'
    kind: display
    optional: true          # Session Information dialog (VNC-SESS-002)
  - id: reconnect
    selector: '[data-testid="vnc-reconnect"]'
    aliases:
      - '[data-testid="vnc-overlay-disconnected"] [data-testid="vnc-reconnect"]'
    kind: interactive
    optional: true          # manual retry after a disconnect
  - id: connect-stop
    selector: '[data-testid="vnc-connect-stop"]'
    kind: interactive
    optional: true          # can stop the RFB handshake before authentication completes
  - id: reconnect-stop
    selector: '[data-testid="vnc-reconnect-stop"]'
    kind: interactive
    optional: true          # available during the automatic reconnect countdown
  - id: unencrypted-continue
    selector: '[data-testid="vnc-unencrypted-continue"]'
    kind: interactive
    optional: true          # per-attempt unencrypted-connection warning (VNC-SESS-003, DEC-VNC-19)
  - id: vnc-auth-password
    selector: '[data-testid="vnc-auth-password"]'
    kind: interactive
    optional: true          # in-session authentication form, shown only when the server asks for a password (VNC-AUTH-002, DEC-VNC-21)
  - id: vnc-auth-username
    selector: '[data-testid="vnc-auth-username"]'
    kind: interactive
    optional: true          # username/password form; TC-157 checks both themes
  - id: vnc-auth-error
    selector: '[data-testid="vnc-auth-error"]'
    kind: display
    optional: true          # rejected credentials; TC-157 corrects the password
  - id: vnc-auth-ok
    selector: '[data-testid="vnc-auth-ok"]'
    kind: interactive
    optional: true          # submits the in-session form; the retry keeps the confirmed unencrypted warning
  - id: policy-settings
    selector: '[data-testid="session-vnc-policies"]'
    kind: display
    optional: true          # only while editing a VNC session
  - id: security-policy
    selector: '[data-testid="session-vnc-security-policy"]'
    kind: interactive
    optional: true
  - id: clipboard-policy
    selector: '[data-testid="session-vnc-clipboard-policy"]'
    kind: interactive
    optional: true
  - id: view-only
    selector: '[data-testid="session-vnc-view-only"]'
    kind: interactive
    optional: true
-->

- Canvas 画面渲染；RealVNC 对齐缩放：自动（只缩小）/ 适应窗口 / 适应宽度 / 适应高度 / 25–400%，100% 为一个远端像素对应一个设备像素，可保持宽高比（VNC-VIEW-001）
- F8 会话菜单与工具栏菜单按钮：关闭连接、窗口内最大化、独立窗口全屏、发送 F8、发送 Ctrl+Alt+Del、以按键发送剪贴板、Ctrl/Alt 锁定、缩放、画质、刷新屏幕、会话信息、属性（VNC-SESS-001、VNC-INPUT-002、VNC-PERF-004；TC-153 native 用 F8 打开菜单、切到 Low 并发送 F8）
- 主窗口和独立窗口均支持窗口内最大化、还原和顶部悬浮工具栏，仅独立窗口提供系统全屏。Esc 发往远端。
- 连接后持续 500 毫秒没有可见光标图形时显示小定位点，收到有效图形后恢复远端指针。
- 连接生命周期浮层：每次连接前的未加密警告（可选不再提示）、认证表单（只在服务器要求密码时出现，提交后的重连沿用已确认的未加密警告，VNC-AUTH-002）、Stop、断线后自动重连倒计时、KeepAlive 探测（VNC-SESS-003）
- 会话内 Properties：画质、view-only、缩放、菜单键、特殊键直通、剪贴板方向与连接时推送、共享会话、未加密警告、自动重连、响铃，写回会话，需要时提示重连生效（VNC-CONN-001）
- 会话信息：桌面名、尺寸、像素格式、请求/最近编码、线路速度、更新/帧速率、协议、安全、连接类型（VNC-SESS-002）
- 鼠标：右键即时发送；滚轮按刻度累积、Shift+滚轮水平；后退键映射按键 8；失焦不再把远端指针移到 (0,0)（VNC-INPUT-001）
- 浮动 `FloatingToolbar`：可拖拽 / 折叠 / 位置持久化
- 内嵌 `CaptureToolbar`：可见区域 PNG / 全帧 PNG / GIF 录制（与终端共用截图链路）
- 断开提示 + Reconnect、错误分类（区分用户主动断开 / 服务端断开 / 网络异常）
- 保存的 VNC 会话可从会话树双击连接；没保存密码时直接连接，不弹连接前的密码框，服务器要求密码时由会话内认证表单询问，`vnc://` 快速连接相同（VNC-AUTH-002；TC-151/TC-152/TC-153 经会话内表单登录，TC-107 确认不弹连接前密码框）
- 浏览器预览（`pnpm dev`）经 dev server VNC bridge 连接真实 RFB 服务器：None/VNCAuth、Raw、DesktopSize、Bell、legacy 与 ExtendedClipboard；不含原生 relay 的编码、OS 输入和系统剪贴板（TC-151 双模式）
- VNC tab 常驻挂载，切换标签时连接不主动销毁
- VNC 的签名前端随模块包发布。TC-MODULES-053 核对主窗、分离窗和回挂后的实际加载路径与帧像素。TC-MODULES-054 核对浏览器预览的模块入口、启禁和绘制。
- 已修复 VNC 剪贴板与输入延迟、Windows 11 上的 client→server 文本粘贴
- 连续鼠标与键盘输入后，relay 以画布 ACK 作为帧背压、鼠标移动按显示帧合并，仍持续请求并绘制后续 framebuffer 更新。TC-156 在 Browser 和 Native 核对远端缩放完成后，原连接还能传送新的按键。
- 连接警告、用户名/密码表单和认证错误使用浅色/深色主题的实色卡片，保留密码焦点、遮掩与 Enter 提交（TC-157 双模式，截图检查对比度与布局）
- ExtendedClipboard 接收兼容完整 zlib 流与 TigerVNC 的每消息 Z_SYNC_FLUSH 边界，继续限制解压大小并拒绝截断格式数据；连续远端复制后反向复制、输入与绘制保持连接（TC-158 native 系统剪贴板、TC-159 browser bridge）
- Linux WebKitGTK 读取剪贴板为空时，VNC 使用原生读取核对外部 X11 剪贴板，避免反向粘贴丢失新文本（TC-158，系统剪贴板写入后先独立读取核验）
- view-only 与剪贴板方向（disabled / client→server / server→client / bidirectional）由前后端同时执行；None 默认拒绝
- 当前不支持 VeNCrypt/X509 TLS，也不发送 RFB SetDesktopSize；RFB 18 anonymous TLS 已支持，但不提供服务器身份验证；窗口变化只调整本地显示

### 9.7 RDP client（IronRDP 0.17）🟡

<!-- feature
id: F9.7
status: partial
area: rdp
components: [RdpPanel, RdpConnectionBar, RdpOptionsForm]
files:
  - src-tauri/plugins/rdp-client/**
  - src-tauri/crates/taomni-rdp-client-api/**
  - src-tauri/crates/taomni-rdp-client-engine/**
  - src/components/plugins/RdpSessionPane.tsx
  - src-tauri/src/rdp/**
  - src/components/session/forms/RdpOptionsForm.tsx
  - src/lib/rdp.ts
  - src/types/rdp.ts
controls:
  - id: rdp-bar-fullscreen
    selector: '[data-testid="rdp-bar-fullscreen"]'
    kind: interactive
    optional: true
  - id: rdp-bar-scale
    selector: '[data-testid="rdp-bar-scale"]'
    kind: interactive
    optional: true
  - id: panel-root
    selector: '[data-testid="rdp-panel"]'
    kind: display
  - id: status
    selector: '[data-testid="rdp-status"]'
    kind: display
  - id: status-overlay
    selector: '[data-testid="rdp-panel"] .rdp-overlay'
    kind: display
  - id: gateway-enabled
    selector: '[data-testid="rdp-gateway-enabled"]'
    kind: interactive
  - id: gateway-host
    selector: '[data-testid="rdp-gateway-host"]'
    kind: interactive
  - id: gateway-use-session
    selector: '[data-testid="rdp-gateway-use-session"]'
    kind: interactive
  - id: canvas
    selector: '[data-testid="rdp-canvas"]'
    kind: display       # browser-mode smoke verifies mount; live frame paint is covered by Rust live tests
  - id: screen-width
    selector: '.rdp-options-form input[type="number"][min="320"]'
    kind: interactive
    optional: true
  - id: options-section
    selector: '[data-testid="session-section-rdp"]'
    kind: interactive
    optional: true
  - id: screen-height
    selector: '.rdp-options-form input[type="number"][min="200"]'
    kind: interactive
    optional: true
  - id: nla
    selector: '.rdp-options-form fieldset:first-of-type input[type="checkbox"]'
    kind: interactive
    optional: true
  - id: scale-toggle
    selector: '[data-testid="rdp-scale-toggle"]'
    kind: interactive
  - id: reconnect
    selector: '[data-testid="rdp-reconnect"]'
    kind: interactive
  - id: chat-toggle
    selector: '[data-testid="rdp-chat-toggle"]'
    kind: interactive
    optional: true
  - id: detach
    selector: '[data-testid="rdp-detach"]'
    kind: interactive
  - id: view-cycle
    selector: '[data-testid="rdp-view-cycle"]'
    kind: interactive       # maximize or restore within this window
  - id: ctrl-alt-del
    selector: '[data-testid="rdp-ctrl-alt-del"]'
    kind: interactive
  - id: connection-bar
    selector: '[data-testid="rdp-connection-bar"]'
    kind: display
    optional: true       # only in OS full screen while connected
  - id: bar-hotzone
    selector: '[data-testid="rdp-bar-hotzone"]'
    kind: display
    optional: true       # only in OS full screen while connected
  - id: bar-pin
    selector: '[data-testid="rdp-bar-pin"]'
    kind: interactive
    optional: true       # only in OS full screen while connected
  - id: bar-quality
    selector: '[data-testid="rdp-bar-quality"]'
    kind: display
    optional: true       # only in OS full screen while connected
  - id: bar-title
    selector: '[data-testid="rdp-bar-title"]'
    kind: display
    optional: true       # only in OS full screen while connected
  - id: bar-ctrl-alt-del
    selector: '[data-testid="rdp-bar-ctrl-alt-del"]'
    kind: interactive
    optional: true       # only in OS full screen while connected
  - id: bar-minimize
    selector: '[data-testid="rdp-bar-minimize"]'
    kind: interactive
    optional: true       # only in OS full screen while connected
  - id: bar-restore
    selector: '[data-testid="rdp-bar-restore"]'
    kind: interactive
    optional: true       # only in OS full screen while connected
  - id: bar-disconnect
    selector: '[data-testid="rdp-bar-disconnect"]'
    kind: interactive
    optional: true       # only in OS full screen while connected
-->

顶部悬浮连接栏的按钮在本地响应 Tab、Enter 和 Space。画布和 IME 输入继续向远端投递按键。连接状态文字及工具栏跟随当前窗口主题和界面字号。

- Tauri desktop 模式下通过 IronRDP 0.17 驱动真实 RDP 会话：CredSSP/NLA、active-stage 图像解码、键盘/鼠标/滚轮输入、画布绘制
- 传输路径支持 direct TCP、HTTP/SOCKS5 proxy，以及 RD Gateway（MS-TSGU）代码路径；RD Gateway 当前无真实环境，只以 unit test + ignored live smoke 作为验收
- RDP tab 常驻挂载，保存会话和 `rdp://` QuickConnect 均能打开 RDP panel；密码场景复用 `AuthPrompt`
- resize 优先使用 DisplayControl DVC；服务器不开放该通道时保持同一 WS/control session 并按新桌面尺寸重连
- RDP options 表单已持久化 domain、color depth、NLA/performance、clipboard、audio、drive redirection、RD Gateway 配置
- 浏览器预览模式只提供 desktop-only stub；真实协议连接和画面验证必须在 Tauri/native 或 Rust live test 环境下执行
- 窗口内最大化与顶部悬浮连接栏（仅独立窗口支持系统全屏）：固定、连接质量（服务端 Network Characteristics Result 的 RTT/带宽 → 4 格）、主机名、Ctrl+Alt+Del、最小化、还原、断开；未固定时 2.5 s 后收起，顶部 4 px 热区、Tab 聚焦或 Ctrl+Alt+Home 重新显示；窗口模式工具栏也有 Ctrl+Alt+Del。TC-RDPJ-01 用同一 QA 构建的客户端连接自家服务端联合验证
- TC-111 检查 Browser 重连操作后仍保留单个 RDP 画布。原生 TC-RDPJ-01-client-server-loopback 检查断开后的重连使用原证书确认，再次完成 NLA，并把第二次画布点击转给宿主桌面。
- TC-MODULES-056 检查签名 RDP 模块连接、停用后释放、重新启用后沿用证书确认和恢复输入，以及缺少 RD Gateway 用户名的错误。重连后测量 40 次点击到签名查看器收到画面的延迟。TC-MODULES-057 检查网关选项与原标签启停。
- TC-MODULES-058 检查旧版备份中的证书记录经启动还原进入保留的 RDP 数据库，核心会话一并恢复。

### 9.8 WSL 会话类型（WSL session）✅

<!-- feature
id: F9.8
status: done
area: terminal/wsl
components: [WslOptionsForm, SessionEditor, WelcomePanel]
files:
  - src/components/session/forms/WslOptionsForm.tsx
  - src/types/wsl.ts
controls:
  # proto-wsl chip lives in SessionEditor (owned by F6.3). This feature owns
  # the WSL options form body + the Welcome quick-launch card.
  - id: distro-select
    selector: '[data-testid="wsl-distro"]'
    kind: interactive
    optional: true       # only when distro detection succeeds (status=ready, Windows)
  - id: distro-text
    selector: '[data-testid="wsl-distro-text"]'
    kind: interactive
    optional: true       # free-text fallback when detection unavailable (non-Windows / unsupported)
  - id: status-unsupported
    selector: '[data-testid="wsl-status-unsupported"]'
    kind: display
    optional: true       # only on non-Windows / unsupported runners
  - id: user
    selector: '[data-testid="wsl-user"]'
    kind: interactive
  - id: cwd
    selector: '[data-testid="wsl-cwd"]'
    kind: interactive
  - id: initial-cmd
    selector: '[data-testid="wsl-initial-cmd"]'
    kind: interactive
  - id: admin
    selector: '[data-testid="wsl-admin"]'
    kind: interactive
  - id: argv-preview
    selector: '[data-testid="wsl-argv-preview"]'
    kind: display
  # Welcome panel quick-launch card (only on Windows with detected distros)
  - id: welcome-wsl-card
    selector: '[data-testid="welcome-wsl-card"]'
    kind: display
    optional: true       # Windows-only — hidden on non-Windows runners
  - id: welcome-wsl-distro
    selector: '[data-testid="welcome-wsl-distro"]'
    kind: interactive
    optional: true
  - id: welcome-wsl-open
    selector: '[data-testid="welcome-wsl-open"]'
    kind: interactive
    optional: true
-->

- 会话编辑器协议选择新增 `WSL`，选中后挂载 `WslOptionsForm`：发行版（检测成功用下拉，否则自由文本）、登录用户、起始目录（带 Browse）、初始命令、以管理员身份运行
- 实时 `wsl.exe …` argv 预览（`wsl-argv-preview`），随表单字段变化更新
- 发行版探测（`list_wsl_distros`）仅在 Windows 可用；非 Windows / 探测失败回落到自由文本输入并显示 `wsl-status-unsupported` 提示
- `WslOptions` 经 `SessionEditor.buildConfig` 归一化为 `localShellPath=wsl.exe` + `localShellArgs`，复用既有本地终端启动管线；保存的 WSL 会话往返保持 `proto=WSL`（`sessionTypeToProto` 修复）
- Welcome 页在检测到发行版时显示 `welcome-wsl-card` 快速启动入口（选发行版 + 一键打开）
- **e2e 测试限制**：浏览器预览模式无法 spawn `wsl.exe`，且发行版探测受 Windows 门控，TC-112 仅验证表单挂载 / 自由文本回落 / 保存往返，真实启动需 Windows 手动回归

### 9.9 已知限制
- 浏览器预览模式没有 VNC stub（仅 Tauri 桌面下可用）

---

## 10. 截图 / 录屏 / 浮动工具条（共享基础设施）

### 10.1 `FloatingToolbar` ✅
- 任意 tab 内嵌的浮动浮窗：可拖拽、可折叠、最小化为 pill
- 位置 / 折叠状态按 `storageKey` 持久化到 `localStorage`
- 终端、VNC、SFTP 等多个面板共用

### 10.2 系统截图与录屏 ✅
- 统一能力与用例归属 F27.1；旧会话 CaptureToolbar、store 与截图/GIF 引擎已删除。
- 保留明确的结束按钮、进度、计时与预览导出体验；窗口和控制条均在录制像素范围外。

### 10.3 文件 IO 流式 IPC ✅
- Tauri 命令对：`read_stream_open / read_stream_read / read_stream_close` 与 `write_stream_open / write_stream_append / write_stream_close / write_stream_abort`
- 用于 zmodem / 大文件 / GIF 等场景，避免一次性把整个文件塞进单次 IPC body
- `read_file_bytes` 用 `tauri::ipc::Response::new(bytes)` 返回原始二进制，跳过 base64
- 配合 `clipboard_read_text / clipboard_write_text`、`check_file_exists`、`select_save_directory / select_save_file_path / select_upload_file / select_private_key_file` 等原生对话框命令

### 10.4 命令历史持久化 ✅
- SQLite 表 `command_history`（host_key + command 唯一）+ `last_used_at` / `use_count`
- Tauri 命令：`history_append / history_match_prefix / history_list_recent / history_clear`
- 写入按 host 上限自动 LRU 裁剪
- 复用于终端 inline ghost-text 自动补全 + Common commands 调色板

---

## 11. 应用全局设置 `SettingsPanel` ✅

Tao Home 的无 Key 卡、更多菜单和外观入口复用单个设置标签，并定位到真实的 Tao / 应用主题区域。
`TC-TAO-HOME-010` 在 1366×768 和 800×600 检查滚动结束后的标题、搜索栏与视口几何，
覆盖高区块的深链与搜索；`TC-TAO-HOME-003` 保留相同入口的原生 WebView 回归。

<!-- feature
id: F11.1
status: done
area: settings
components: [SettingsPanel, SqlCompletionSettings]
files:
  - src/components/settings/SettingsPanel.tsx
  - src/components/settings/SqlCompletionSettings.tsx
  - src/components/settings/settingsSearch.ts
  - src/lib/sqlCompletionPreferences.ts
controls:
  - id: panel-root
    selector: '[data-testid="settings-panel"]'
    kind: display
  - id: welcome-recent-session-limit
    selector: '[data-testid="settings-welcome-recent-session-limit"]'
    kind: interactive
  - id: settings-merge-tool-window-rail   # ED-PARITY-027 single tool window bar toggle
    selector: '[data-testid="settings-merge-tool-window-rail"]'
    kind: interactive
    optional: true
  - id: search-input
    selector: '[data-testid="settings-search-input"]'
    kind: interactive
  - id: application-theme-heading
    selector: '#settings-theme-heading'
    kind: display
  - id: search-count
    selector: '[data-testid="settings-search-count"]'
    kind: display
  - id: search-empty
    selector: '[data-testid="settings-search-empty"]'
    kind: display
  - id: reset-code-view-profile
    selector: '[data-testid="settings-reset-code-view-profile"]'
    kind: interactive
  - id: reset-terminal-default-profile
    selector: '[data-testid="settings-reset-terminal-default-profile"]'
    kind: interactive
  - id: group-toggle-general
    selector: '[data-testid="settings-group-toggle-general"]'
    kind: interactive
    optional: true       # accordion toggle for general section
  - id: group-toggle-security
    selector: '[data-testid="settings-group-toggle-security"]'
    kind: interactive
    optional: true       # accordion toggle for security & vault section
  - id: group-toggle-code
    selector: '[data-testid="settings-group-toggle-code"]'
    kind: interactive
    optional: true       # accordion toggle for code editor section
  - id: group-toggle-database
    selector: '[data-testid="settings-group-toggle-database"]'
    kind: interactive
    optional: true       # accordion toggle for database section
  - id: group-toggle-terminal
    selector: '[data-testid="settings-group-toggle-terminal"]'
    kind: interactive
    optional: true       # accordion toggle for terminal section
  - id: sql-completion-settings
    selector: '[data-testid="sql-completion-settings"]'
    kind: display
  - id: sql-completion-activate-on-typing
    selector: '[data-testid="sql-completion-activate-on-typing"]'
    kind: interactive
  - id: sql-completion-trigger-shortcut
    selector: '[data-testid="sql-completion-trigger-shortcut"]'
    kind: interactive
  - id: sql-completion-shortcut-error
    selector: '[data-testid="sql-completion-shortcut-error"]'
    kind: display
    optional: true       # only after an invalid or conflicting shortcut is pressed
  - id: sql-completion-accept-tab
    selector: '[data-testid="sql-completion-accept-tab"]'
    kind: interactive
  - id: sql-completion-accept-enter
    selector: '[data-testid="sql-completion-accept-enter"]'
    kind: interactive
  - id: sql-completion-reset
    selector: '[data-testid="sql-completion-reset"]'
    kind: interactive
-->

- Application Theme 切换（Light / Dark / Follow system）
- Welcome 最近会话历史数量设置（默认 20）
- Database / SQL Editor 设置支持输入时补全开关、可录制的触发快捷键、Tab/Enter 接受方式与冲突提示；设置通过 localStorage 在主窗口和分离窗口间同步
- 设置项即时持久化

### 11.2 多版本 SDK 与工作区工具链 ✅

<!-- feature
id: F11.2
status: done
area: settings/code-workspace
components: [SdkSettings, LanguageServersSettings, WorkspaceSdkStatus]
files:
  - src/components/settings/SdkSettings.tsx
  - src/components/settings/LanguageServersSettings.tsx
  - src/components/editor/workspace/WorkspaceSdkStatus.tsx
  - src/lib/editor/sdk.ts
  - src-tauri/src/sdk/
controls:
  # Global SDK manager (always present in Settings -> Code)
  - id: sdk-settings
    selector: '[data-testid="sdk-settings"]'
    kind: display
  - id: sdk-discover
    selector: '[data-testid="sdk-discover"]'
    kind: interactive
  - id: sdk-add
    selector: '[data-testid="sdk-add"]'
    kind: interactive
  - id: sdk-refresh-all
    selector: '[data-testid="sdk-refresh-all"]'
    kind: interactive
  - id: sdk-kind-java
    selector: '[data-testid="sdk-kind-java"]'
    kind: display
  - id: sdk-kind-kotlin
    selector: '[data-testid="sdk-kind-kotlin"]'
    kind: display
  - id: sdk-kind-scala
    selector: '[data-testid="sdk-kind-scala"]'
    kind: display
  - id: sdk-kind-python
    selector: '[data-testid="sdk-kind-python"]'
    kind: display
  - id: sdk-default-java
    selector: '[data-testid="sdk-default-java"]'
    kind: interactive
    optional: true
  - id: sdk-default-kotlin
    selector: '[data-testid="sdk-default-kotlin"]'
    kind: interactive
  - id: sdk-default-scala
    selector: '[data-testid="sdk-default-scala"]'
    kind: interactive
    optional: true
  - id: sdk-default-python
    selector: '[data-testid="sdk-default-python"]'
    kind: interactive
    optional: true
  - id: sdk-add-kind
    selector: '[data-testid^="sdk-add-"]'
    kind: interactive
    optional: true
  - id: sdk-settings-error
    selector: '[data-testid="sdk-settings-error"]'
    kind: display
    optional: true
  # Add/edit and discovery states are conditional.
  - id: sdk-editor
    selector: '[data-testid="sdk-editor"]'
    kind: display
    optional: true
  - id: sdk-editor-kind
    selector: '[data-testid="sdk-editor-kind"]'
    kind: interactive
    optional: true
  - id: sdk-editor-name
    selector: '[data-testid="sdk-editor-name"]'
    kind: interactive
    optional: true
  - id: sdk-editor-location
    selector: '[data-testid="sdk-editor-location"]'
    kind: interactive
    optional: true
  - id: sdk-editor-browse
    selector: '[data-testid="sdk-editor-browse"]'
    kind: interactive
    optional: true
  - id: sdk-editor-probe
    selector: '[data-testid="sdk-editor-probe"]'
    kind: display
    optional: true
  - id: sdk-editor-probe-button
    selector: '[data-testid="sdk-editor-probe-button"]'
    kind: interactive
    optional: true
  - id: sdk-editor-save
    selector: '[data-testid="sdk-editor-save"]'
    kind: interactive
    optional: true
  - id: sdk-discovery-results
    selector: '[data-testid="sdk-discovery-results"]'
    kind: display
    optional: true
  - id: sdk-discovery-add-all
    selector: '[data-testid="sdk-discovery-add-all"]'
    kind: interactive
    optional: true
  - id: sdk-discovery-add
    selector: '[data-testid="sdk-discovery-add"]'
    kind: interactive
    optional: true
  - id: sdk-discovery-close
    selector: '[data-testid="sdk-discovery-close"]'
    kind: interactive
    optional: true
  - id: sdk-installation-row
    selector: '[data-testid^="sdk-row-"]'
    kind: display
    optional: true
  - id: sdk-installation-refresh
    selector: '[data-testid="sdk-installation-refresh"]'
    kind: interactive
    optional: true
  - id: sdk-installation-edit
    selector: '[data-testid="sdk-installation-edit"]'
    kind: interactive
    optional: true
  - id: sdk-installation-remove
    selector: '[data-testid="sdk-installation-remove"]'
    kind: interactive
    optional: true
  # Code Workspace status and per-project bindings are present only in a workspace tab.
  - id: workspace-sdk-status
    selector: '[data-testid="code-workspace-sdk-status"]'
    kind: interactive
    optional: true
  - id: workspace-sdk-dialog
    selector: '[data-testid="workspace-sdk-dialog"]'
    kind: display
    optional: true
  - id: workspace-sdk-refresh
    selector: '[data-testid="workspace-sdk-refresh"]'
    kind: interactive
    optional: true
  - id: workspace-sdk-open-settings
    selector: '[data-testid="workspace-sdk-open-settings"]'
    kind: interactive
    optional: true
  - id: workspace-sdk-close
    selector: '[data-testid="workspace-sdk-close"]'
    kind: interactive
    optional: true
  - id: workspace-sdk-error
    selector: '[data-testid="workspace-sdk-error"]'
    kind: display
    optional: true
  - id: workspace-sdk-root
    selector: '[data-testid^="workspace-sdk-root-"]'
    kind: display
    optional: true
  - id: workspace-kotlin-profile
    selector: '[data-testid^="workspace-kotlin-profile-"]'
    kind: display
    optional: true
  - id: workspace-sdk-binding
    selector: '[data-testid^="workspace-sdk-binding-"]'
    kind: interactive
    optional: true
  # Language server setup is the single settings owner for editor banners.
  - id: language-servers-settings
    selector: '[data-testid="language-servers-settings"]'
    kind: display
    optional: true
  - id: language-server-row
    selector: '[data-testid^="language-server-row-"]'
    kind: display
    optional: true
    aliases:
      - '[data-testid="language-server-row-csharp"]'
-->

- 全局 SDK 管理支持登记、探测、自动发现、刷新和移除多个 Java/JDK、Kotlin、Scala 与 Python 安装，并为每类工具链设置兼容默认项。
- 工作区扫描 Maven、Gradle、sbt、pyproject、版本管理器及独立源码配置，按嵌套项目作用域解析版本要求、配置证据和有效 SDK；用户可在工作区状态面板中覆盖或恢复自动匹配。
- Kotlin 项目配置独立展示平台、构建托管/独立编译器模式、编译器版本、language/apiVersion、JVM target、Java toolchain 与 Gradle launcher JDK；Gradle/Maven 管理的 Kotlin 编译器不会误要求本机 `kotlinc`。
- 项目 JDK、构建 launcher JDK、JDT LS 工具 JDK（JDK 21+）相互独立。解析结果统一注入语言服务器、本地终端与 Run Tasks，SDK 绑定变化会重启已打开的 LSP 会话。

---

## 12. 凭证保险库（Credential Vault）

### 12.1 保险库管理 `VaultSettings` ✅

<!-- feature
id: F12.1
status: done
area: vault
components: [VaultSettings, VaultSetupDialog, VaultUnlockDialog, StartupVaultUnlockGate]
files:
  - src/components/vault/VaultSettings.tsx
  - src/components/vault/VaultSetupDialog.tsx
  - src/components/vault/VaultUnlockDialog.tsx
  - src/components/vault/StartupVaultUnlockGate.tsx
  - src/stores/vaultStore.ts
  - src-tauri/src/vault/
controls:
  - id: settings-root
    selector: '[data-testid="vault-settings"]'
    kind: display
  - id: state-badge
    selector: '[data-testid="vault-state-badge"]'
    kind: display
  - id: unlock-mode-setting
    selector: '[data-testid="vault-unlock-mode-setting"]'
    kind: display
  - id: unlock-mode-startup
    selector: '[data-testid="vault-unlock-mode-startup"]'
    kind: interactive
  - id: unlock-mode-on-demand
    selector: '[data-testid="vault-unlock-mode-on-demand"]'
    kind: interactive
  - id: unlock-mode-hint
    selector: '[data-testid="vault-unlock-mode-hint"]'
    kind: display
  - id: startup-check
    selector: '[data-testid="startup-vault-check"]'
    kind: display
    optional: true       # only while startup status is pending
  - id: init-button
    selector: '[data-testid="vault-init-button"]'
    kind: interactive
    optional: true       # only when state=empty
  - id: unlock-button
    selector: '[data-testid="vault-unlock-button"]'
    kind: interactive
    optional: true       # only when state=locked
  - id: lock-button
    selector: '[data-testid="vault-lock-button"]'
    kind: interactive
    optional: true       # only when state=unlocked
  - id: operation-error
    selector: '[data-testid="vault-operation-error"]'
    kind: display
    optional: true       # only when native lock confirmation failed
  - id: change-master-button
    selector: '[data-testid="vault-change-master-button"]'
    kind: interactive
    optional: true       # only when state=unlocked
  - id: change-master-form
    selector: '[data-testid="vault-change-master-form"]'
    kind: display
    optional: true       # only when change-master action is active
  - id: change-master-old
    selector: '[data-testid="vault-change-master-old"]'
    kind: interactive
    optional: true
  - id: change-master-new1
    selector: '[data-testid="vault-change-master-new1"]'
    kind: interactive
    optional: true
  - id: change-master-new2
    selector: '[data-testid="vault-change-master-new2"]'
    kind: interactive
    optional: true
  - id: change-master-submit
    selector: '[data-testid="vault-change-master-submit"]'
    kind: interactive
    optional: true
  - id: entries-section
    selector: '[data-testid="vault-entries-section"]'
    kind: display
    optional: true       # only when state=unlocked
  # VaultSetupDialog
  - id: setup-dialog
    selector: '[data-testid="vault-setup-dialog"]'
    kind: display
    optional: true       # only when init action is active
  - id: setup-pw1
    selector: '[data-testid="vault-setup-pw1"]'
    kind: interactive
    optional: true
  - id: setup-pw2
    selector: '[data-testid="vault-setup-pw2"]'
    kind: interactive
    optional: true
  - id: setup-cancel
    selector: '[data-testid="vault-setup-cancel"]'
    kind: interactive
    optional: true
  - id: setup-confirm
    selector: '[data-testid="vault-setup-confirm"]'
    kind: interactive
    optional: true
  - id: setup-too-short
    selector: '[data-testid="vault-setup-too-short"]'
    kind: display
    optional: true       # only when pw1 is 1-7 chars
  - id: setup-mismatch
    selector: '[data-testid="vault-setup-mismatch"]'
    kind: display
    optional: true       # only when pw2 differs from pw1
  - id: setup-error
    selector: '[data-testid="vault-setup-error"]'
    kind: display
    optional: true       # only on submit error
  # VaultUnlockDialog
  - id: startup-vault-check-cancel
    selector: '[data-testid="startup-vault-check-cancel"]'
    kind: interactive
    optional: true
  - id: unlock-dialog
    selector: '[data-testid="vault-unlock-dialog"]'
    kind: display
    optional: true       # only when unlock action is active
  - id: unlock-pw
    selector: '[data-testid="vault-unlock-pw"]'
    kind: interactive
    optional: true
  - id: unlock-reason
    selector: '[data-testid="vault-unlock-reason"]'
    kind: display
    optional: true       # only when reason prop is provided
  - id: unlock-cancel
    selector: '[data-testid="vault-unlock-cancel"]'
    kind: interactive
    optional: true
  - id: unlock-confirm
    selector: '[data-testid="vault-unlock-confirm"]'
    kind: interactive
    optional: true
  - id: unlock-error
    selector: '[data-testid="vault-unlock-error"]'
    kind: display
    optional: true       # only on wrong password
-->

- AES-256-GCM 加密存储，密钥由 Argon2id 从主密码派生
- 三态生命周期：empty（未初始化）→ locked（已设置但未解锁）→ unlocked（可读写）
- **初始化**：VaultSetupDialog 设置主密码（≥8 字符，二次确认）
- **解锁**：VaultUnlockDialog 输入主密码解锁，错误密码提示
- **锁定**：一键锁定，从内存中清除密钥
- **修改主密码**：输入旧密码 + 新密码（≥8 字符，二次确认）
- **条目管理**：解锁后展示已保存条目列表，支持删除
- **解锁提示时机**：Settings 中可选择启动时解锁（默认）或按需解锁
- 会话编辑器 / 隧道编辑器中 "Save in vault" 复选框将密码加密存入保险库
- 打开已保存密码的会话时自动触发解锁流程

---

## 13. 自动化测试基线

### 自动更新与发布资产完整性

<!-- feature
id: F-Update-1
status: done
area: application/update
components: [UpdateDialog, AboutDialog]
files:
  - src/components/UpdateDialog.tsx
  - src/lib/updateService.ts
  - src/stores/updateStore.ts
  - src-tauri/src/update.rs
  - src-tauri/src/update/qa.rs
  - scripts/compose-updater-manifest.mjs
  - .github/workflows/release.yml
controls:
  - id: update-dialog
    selector: '[data-testid="update-dialog"]'
    kind: display
  - id: update-arch-arm64
    selector: '[data-testid="update-arch-darwin-aarch64"]'
    kind: interactive
  - id: update-arch-intel
    selector: '[data-testid="update-arch-darwin-x86_64"]'
    kind: interactive
  - id: update-download
    selector: '[data-testid="update-download"]'
    kind: interactive
  - id: update-cancel-download
    selector: '[data-testid="update-cancel-download"]'
    kind: interactive
  - id: update-progress
    selector: '[data-testid="update-progress"]'
    kind: display
  - id: update-error
    selector: '[data-testid="update-error"]'
    kind: display
  - id: update-restart
    selector: '[data-testid="update-restart"]'
    kind: interactive
    optional: true # restarting into production is excluded from isolated updater installation cases
-->

- macOS 两种架构的已签名包按版本/架构独立命名；完整清单最后发布，不能以同名资产覆盖另一个架构。
- About 检查/版本入口、原生架构推荐和选择、真实签名拒绝、隔离安装由 TC-UPDATE-MACOS-001 保护。
- 下载取消后不再安装或回写进度，重新检查/下载使用独立句柄；安装阶段不可取消，由 TC-UPDATE-MACOS-002 与 focused unit tests 保护。
- native 用例使用固定真实签名的 v0.4.29 包和生产公钥，安装目标仅为报告内一次性 app；不证明生产 app 重启、公证或 Rosetta 执行。


### 13.1 单元测试（Vitest）✅
- 测试文件 17 个，覆盖：
  - `ChmodDialog`、`FileToolbarWiring`、`SftpPolish`
  - `SessionEditor`
  - `AppThemeSwitcher`、`SettingsPanel`、`TerminalAppearanceSettings`
  - `MainLayout`
  - `CommonCommandsPalette`、`TerminalPanel`
  - `clipboard`、`zmodem`、`terminalOutputFilter`、`terminalImeGuard`、`sessionImportExport`
  - `VaultSetupDialog`、`VaultUnlockDialog`
  - `appStore`（含 moveTab / updateTabTitle）

### 13.2 Rust 测试 ✅
- `appearance::lists_installed_font_families` 验证 OS 字体枚举
- VNC `encodings` 模块单元测试（Hextile / ZRLE 解码、跨 rectangle 共享 zlib 状态）
- VNC `clipboard` 模块单元测试（Extended caps body 编/解码）
- Vault `crypto` + `db` 模块单元测试（加密/解密、条目 CRUD、主密码变更）
- `cargo check` 通过

### 13.3 端到端测试用例（`qa-ui-auto-tests/cases/*.testcase.yaml`，被 `qa-ui-auto` 消费）✅ 109 条
- 覆盖 TC-001 ～ TC-113 + TC-AI-* + TC-auto-*：主界面、设置、会话编辑器、SSH/SFTP/QuickConnect 全流程、终端右键菜单与快捷键、SFTP 多种交互（chmod / rename / 拖拽 / 多选 / 双击下载 / 列宽 / 创建文件夹）、独立 SFTP 标签、open-terminal-here、会话树搜索 / 复制 / 拖拽、标签栏右键与移动动作、应用主题循环、隧道编辑器与重排 / 活动日志、终端字体连字 / 字体搜索 / 语法高亮、本地管理员启动、tab 中键关闭、tab split-button 快速启动菜单、会话 import/export 多格式、OpenSSH config 导入、Welcome active connections、custom title bar、compact mode、MultiExec、command palette、capture toolbar、zmodem 冲突、VNC scaffold、RDP scaffold、WSL session、标签 detach/reattach、SSH MFA scaffold、Vault、i18n 等
- v0.1.33→v0.1.36 新增/补充：F9.8 WSL 会话表单（TC-112）、F9.7 RDP detach（TC-111）、F-Detach-1 通用标签分离（TC-auto-F-Detach-1）、F-Mfa-1 键盘交互式 MFA（TC-113，scaffolding-only）、F1.5 split-button 快速启动（TC-auto-F1-5-tab-launch-menu）、F8.2 隧道活动日志（TC-auto-F8-2-tunnel-activity-log）

### 13.4 部署 ✅
- Replit 上验证通过：Tauri 桌面构建（`pnpm tauri build --debug --no-bundle`）通过 VNC 查看；Web 模式作为静态站点构建到 `dist/`
- GitHub Actions：`release.yml` 推送 `v<version>` tag 触发跨平台打包

---

## 14. AI 子系统

### 14.1 AI 总开关与隐私 ✅

<!-- feature
id: F-AI-2.1
status: done
area: ai/settings
components: [AiMasterSwitch, PrivacyToggle, SettingsSwitch, SettingsPanel]
files:
  - src/components/settings/AiMasterSwitch.tsx
  - src/components/settings/PrivacyToggle.tsx
  - src/components/ui/SettingsSwitch.tsx
  - src/components/settings/SettingsPanel.tsx
  - src/stores/aiStore.ts
controls:
  - id: settings-group-toggle-ai
    selector: '[data-testid="settings-group-toggle-ai"]'
    kind: interactive
    optional: true
  - id: ai-master-toggle
    selector: '[data-testid="ai-master-switch"]'
    kind: interactive
    aliases:
      - 'text="Disable AI completely"'
  - id: privacy-fully-local
    selector: '[data-testid="ai-full-local-toggle"]'
    aliases: ['text="Full local mode"']
    kind: interactive
    optional: true       # only shown when AI master is enabled
-->

- `AiMasterSwitch`：一键关闭所有 AI 入口（Drawer 按钮、PTT、命令重写等），内存占用与网络调用全部归零
- `PrivacyToggle`：保持 AI 启用，但强制把请求路由到 loopback / 本地 provider
- 两个开关都支持 Tab、Space 和 Enter，保存期间保留焦点，失败后可在原开关重试。
- 状态由 `aiStore.config.fully_disabled` 持久化；勾选后Chat 听写与共享 Chat 入口立即从 DOM 中移除

### 14.2 终端补全与命令重写 ✅

<!-- feature
id: F-AI-2.2
status: done
area: ai/terminal
components: [TerminalAppearanceSettings, AiRewriteOverlay]
files:
  - src/components/terminal/TerminalAppearanceSettings.tsx
  - src/components/terminal/AiRewriteOverlay.tsx
controls:
  - id: inline-suggestions-history
    selector: 'input[name="inlineSuggestionsSource"][value="history"]'
    kind: interactive
  - id: inline-suggestions-history-path
    selector: 'input[name="inlineSuggestionsSource"][value="history+path"]'
    kind: interactive
  - id: inline-suggestions-history-path-ai
    selector: 'input[name="inlineSuggestionsSource"][value="history+path+ai"]'
    kind: interactive
  - id: ai-command-rewrite-toggle
    selector: '[data-testid="ai-command-rewrite-toggle"]'
    kind: interactive
  - id: ai-command-rewrite-shortcut
    selector: 'input[aria-label="AI command rewrite shortcut"]'
    kind: interactive
  - id: ai-inline-question-render
    selector: '[data-testid="terminal-ai-inline-qq-toggle"] input[type="checkbox"]'
    kind: interactive
-->

- 三档 inline 候选源切换（History / +PATH / +PATH+AI）持久化至 `terminalProfile`
- `Enable AI command rewrite (Ctrl+K)` 开关 + 自定义快捷键输入框
- 选择 `+ai` 时按需下载 FIM 模型（约 400 MB）；本地 PowerShell 终端忽略此功能避免与 PSReadLine 冲突

### 14.3 本地与在线语音输入 ✅

<!-- feature
id: F-AI-2.3
status: done
area: ai/voice
components:
- DictationButton
- VoiceSettingsDialog
- AsrPanel
files:
- src/components/voice/
- src/components/settings/AsrPanel.tsx
- src-tauri/src/voice/
- src-tauri/src/asr/
- src-tauri/plugins/ai-voice-local/
- src-tauri/crates/taomni-local-voice-api/
- src-tauri/crates/taomni-asr-models/
controls:
- id: chat-voice-button
  selector: '[data-testid="chat-voice-button"]'
  kind: interactive
- id: chat-voice-cancel
  selector: '[data-testid="chat-voice-button-cancel"]'
  kind: interactive
- id: local-voice-module-store
  selector: '[data-testid="voice-open-module-store"]'
  kind: interactive
- id: voice-dictation-error
  selector: '[data-testid="voice-dictation-error"]'
  kind: display
- id: voice-settings-close
  selector: '[data-testid="voice-settings-close"]'
  kind: interactive
- id: voice-settings-dialog
  selector: '[data-testid="voice-settings-dialog"]'
  kind: display
- id: asr-installation-progress
  selector: '[data-testid="asr-installation-progress"]'
  kind: display
- id: asr-cancel-download
  selector: '[data-testid="asr-cancel-download"]'
  kind: interactive
- id: asr-download-url-base
  selector: '[data-testid="asr-download-url-whisper-base"]'
  kind: interactive
- id: asr-copy-url-base
  selector: '[data-testid="asr-copy-url-whisper-base"]'
  kind: interactive
- id: asr-open-url-base
  selector: '[data-testid="asr-open-url-whisper-base"]'
  kind: interactive
- id: asr-download-proxy-mode
  selector: '[data-testid="asr-download-proxy-mode"]'
  kind: interactive
- id: asr-download-proxy-save
  selector: '[data-testid="asr-download-proxy-save"]'
  kind: interactive
- id: asr-check-models
  selector: '[data-testid="asr-check-models"]'
  kind: interactive
- id: asr-language
  selector: '[data-testid="asr-language"]'
  kind: interactive
- id: asr-realtime-provider
  selector: '[data-testid="asr-realtime-provider"]'
  kind: interactive
- id: asr-sherpa-installation-progress
  selector: '[data-testid="asr-sherpa-installation-progress"]'
  kind: display
- id: asr-cancel-sherpa-download
  selector: '[data-testid="asr-cancel-sherpa-download"]'
  kind: interactive
- id: asr-download-sherpa
  selector: '[data-testid="asr-download-sherpa-zipformer-zh-en"]'
  kind: interactive
- id: asr-select-sherpa
  selector: '[data-testid="asr-select-sherpa-zipformer-zh-en"]'
  kind: interactive
- id: asr-copy-url-sherpa
  selector: '[data-testid="asr-copy-url-sherpa-zipformer-zh-en"]'
  kind: interactive
- id: asr-open-url-sherpa
  selector: '[data-testid="asr-open-url-sherpa-zipformer-zh-en"]'
  kind: interactive
- id: asr-download-url-sherpa
  selector: '[data-testid="asr-download-url-sherpa-zipformer-zh-en"]'
  kind: interactive
- id: asr-download-base
  selector: '[data-testid="asr-download-whisper-base"]'
  kind: interactive
- id: asr-download-small
  selector: '[data-testid="asr-download-whisper-small"]'
  kind: interactive
- id: asr-select-base
  selector: '[data-testid="asr-select-whisper-base"]'
  kind: interactive
- id: asr-select-small
  selector: '[data-testid="asr-select-whisper-small"]'
  kind: interactive
- id: asr-settings
  selector: '[data-testid="asr-settings"]'
  kind: display
- id: asr-download-proxy
  selector: '[data-testid="asr-download-proxy"]'
  kind: display
- id: asr-proxy-port
  selector: '[data-testid="asr-download-proxy"] input[placeholder="Port"]'
  kind: interactive
- id: asr-proxy-host
  selector: '[data-testid="asr-download-proxy"] input[placeholder="Proxy host"]'
  kind: interactive
- id: asr-provider-model
  selector: '[data-testid="asr-realtime-settings"] label:has-text("Model") input'
  kind: interactive
- id: asr-provider-key
  selector: '[data-testid="asr-realtime-settings"] input[type="password"]'
  kind: interactive
- id: asr-provider-proxy
  selector: '[data-testid="asr-realtime-settings"] label:has-text("Proxy") select'
  kind: interactive
- id: asr-provider-proxy-url
  selector: '[data-testid="asr-realtime-settings"] label:has-text("Proxy URL") input'
  kind: interactive
- id: asr-provider-save
  selector: '[data-testid="asr-realtime-settings"] button:has-text("Save provider")'
  kind: interactive
- id: voice-composer-draft
  selector: '[data-testid="chat-composer-textarea"]'
  kind: display
- id: voice-composer-original
  selector: '[data-testid="chat-voice-button-original"]'
  kind: display
- id: voice-composer-original-open
  selector: '[data-testid="chat-voice-button-original"] summary'
  kind: interactive
- id: voice-composer-original-undo
  selector: '[data-testid="chat-voice-button-original"] button'
  kind: interactive
- id: asr-download-recommended
  selector: '[data-testid="asr-download-recommended"]'
  kind: interactive
- id: asr-replace-whisper-small
  selector: '[data-testid="asr-replace-whisper-small"]'
  kind: interactive
- id: asr-hotwords
  selector: '[data-testid="asr-hotwords"]'
  kind: interactive
- id: asr-hotwords-save
  selector: '[data-testid="asr-hotwords-save"]'
  kind: interactive
- id: asr-experimental
  selector: '[data-testid="asr-experimental"]'
  kind: interactive
- id: asr-cleanup
  selector: '[data-testid="asr-cleanup"]'
  kind: interactive
- id: asr-provider-endpoint
  selector: '[data-testid="asr-provider-endpoint"]'
  kind: interactive
- id: asr-model-sensevoice-small
  selector: '[data-testid="asr-model-sensevoice-small"]'
  kind: display
- id: asr-model-sherpa-zipformer-zh-en
  selector: '[data-testid="asr-model-sherpa-zipformer-zh-en"]'
  kind: display
- id: asr-model-whisper-base
  selector: '[data-testid="asr-model-whisper-base"]'
  kind: display
- id: asr-model-whisper-small
  selector: '[data-testid="asr-model-whisper-small"]'
  kind: display
- id: asr-model-whisper-small-q8
  selector: '[data-testid="asr-model-whisper-small-q8"]'
  kind: display
- id: chat-voice-button-interim
  selector: '[data-testid="chat-voice-button-interim"]'
  kind: display
- id: asr-gemini-option
  selector: '[data-testid="asr-realtime-provider"] option[value="gemini"]'
  kind: display
- id: retired-titlebar-voice
  selector: '[data-testid="ptt-button"]'
  kind: display
  optional: true
-->

- 单击开始，再次单击停止识别；Esc、取消、切换上下文或窗口失焦会取消。最长 120 秒。
- 模型设置提供完整下载地址、复制与浏览器打开；后端进度支持关闭重开恢复，取消保留断点，再次下载按 Range 续传。宽窄窗口自适应，Chat 入口卸载不关闭设置；标题栏不再提供语音入口。
- 默认本地 SenseVoice + Small q8 组合，按语种路由；Turbo q5 可选。旧 f16 显式一键替换，校验成功后删除旧权重。模型按需下载或离线导入，版本目录按哈希隔离。
- 在线阿里／火山／Deepgram／Soniox，共享代理和 vault；Gemini 默认隐藏为实验项。清理默认关，可选轻／全并保留原文和撤销。
- 标题栏和 Chat、LAN 聊天、终端 AI 改写说明共用听写组件，只填入可编辑文本，不自动发送或执行。
- AI 全局禁用时隐藏入口。浏览器语音 fixture 仅验证交互；原生采集与跨平台权限需真机检查。`TC-MODULES-110` 覆盖签名 Local Voice 宿主两版本在线更新、禁/启用回滚、握手失败回退与无状态卸载重装后的持续听写。

### 14.4 AI Chat Drawer ✅

<!-- feature
id: F-AI-2.4
status: done
area: ai/chat
components: [ChatDrawer, ChatThreadList, Composer, AttachmentChip, MessageBubble, SearchProgressChip, CodeBlockToolbar, CcAgentBridge]
files:
  - src/components/chat/ChatDrawer.tsx
  - src/components/chat/GoModelPicker.tsx
  - src/components/settings/GoProxyFields.tsx
  - src/components/settings/GoProviderFields.tsx
  - src/components/settings/LlmProvidersPanel.tsx
  - src/stores/opencodeGoStore.ts
  - src/components/agent/bridge/usePendingApprovals.ts
  - src-tauri/src/windowing/pending_approvals.rs
  - src-tauri/src/llm/opencode_go/
  - src/components/chat/ChatThreadList.tsx
  - src/components/chat/Composer.tsx
  - src/components/chat/AttachmentChip.tsx
  - src/components/chat/MessageBubble.tsx
  - src/components/chat/SearchProgressChip.tsx
  - src/components/chat/CodeBlockToolbar.tsx
  - src/components/agent/CcAgentBridge.tsx
  - src/lib/chat/attachments.ts
  - src/lib/chat/composerRefs.ts
  - src/lib/chat/renderFormatted.ts
  - src/stores/chatStore.ts
controls:
  - {id: go-provider-row, selector: '[data-testid="go-provider-row"]', kind: interactive, optional: true}
  - {id: go-proxy-mode, selector: '[data-testid="go-proxy-mode"]', kind: interactive, optional: true}
  - {id: go-custom-proxy, selector: '[data-testid="go-custom-proxy"]', kind: display, optional: true}
  - {id: go-custom-proxy-host, selector: '[data-testid="go-custom-proxy"] input[placeholder="Proxy host"]', kind: interactive, optional: true}
  - {id: go-console, selector: '[data-testid="go-console"]', kind: interactive, optional: true}
  - {id: go-default-model, selector: '[data-testid="go-default-model"]', kind: display, optional: true}
  - {id: go-default-model-search, selector: '[data-testid="go-default-model-search"]', kind: interactive, optional: true}
  - {id: go-default-model-select, selector: '[data-testid="go-default-model-select"]', kind: interactive, optional: true}
  - {id: go-default-model-fallback, selector: '[data-testid="go-default-model-fallback"]', kind: interactive, optional: true}
  - {id: go-catalog-status, selector: '[data-testid="go-catalog-status"]', kind: display, optional: true}
  - {id: go-catalog-refresh, selector: '[data-testid="go-catalog-refresh"]', kind: interactive, optional: true}
  - {id: go-catalog-error, selector: '[data-testid="go-catalog-error"]', kind: display, optional: true}
  - {id: go-catalog-blocked, selector: '[data-testid="go-catalog-blocked"]', kind: display, optional: true}
  - {id: go-protocols, selector: '[data-testid="go-protocols"]', kind: interactive, optional: true}
  - {id: go-protocol-row, selector: '[data-testid="go-protocol-row"]', kind: display, optional: true}
  - {id: go-protocol-select, selector: '[data-testid="go-protocol-select"]', kind: interactive, optional: true}
  - {id: go-protocol-reset, selector: '[data-testid="go-protocol-reset"]', kind: interactive, optional: true}
  - {id: go-thread-picker, selector: '[data-testid="go-thread-picker"]', kind: display, optional: true}
  - {id: go-thread-model, selector: '[data-testid="go-thread-model"]', kind: display, optional: true}
  - {id: go-thread-model-search, selector: '[data-testid="go-thread-model-search"]', kind: interactive, optional: true}
  - {id: go-thread-model-select, selector: '[data-testid="go-thread-model-select"]', kind: interactive, optional: true}
  - {id: go-thread-model-fallback, selector: '[data-testid="go-thread-model-fallback"]', kind: interactive, optional: true}
  - {id: ai-chat-provider-select-testid, selector: '[data-testid="ai-chat-provider-select"]', kind: interactive, optional: true}
  - {id: llm-providers-save, selector: '[data-testid="llm-providers-save"]', kind: interactive, optional: true}
  - id: ai-chat-drawer
    selector: '[data-testid="ai-chat-drawer"]'
    kind: display
    optional: true       # only mounted when drawerOpen
  - id: ai-chat-drawer-textarea
    selector: '[data-testid="ai-chat-drawer"] textarea'
    kind: interactive
    optional: true
  - id: ai-chat-composer
    selector: '[data-testid="ai-chat-composer"]'
    kind: interactive
    optional: true
  - id: ai-chat-attach-button
    selector: '[data-testid="ai-chat-attach-button"]'
    kind: interactive
    optional: true
  - id: ai-chat-composer-resize
    selector: '[data-testid="ai-chat-composer-resize"]'
    kind: interactive
    optional: true
  - id: ai-chat-attachment-error
    selector: '[data-testid="ai-chat-attachment-error"]'
    kind: display
    optional: true
  - id: ai-chat-new
    selector: 'button[title="New chat"]'
    kind: interactive
    optional: true
  - id: ai-chat-history
    selector: 'button[aria-label="History"]'
    kind: interactive
    optional: true
  - id: ai-chat-copy-all
    selector: 'button[aria-label="Copy entire conversation"]'
    kind: interactive
    optional: true
  - id: ai-chat-close
    selector: '[data-testid="ai-chat-drawer-hide"]'
    kind: interactive
    optional: true
  - id: ai-chat-drawer-position
    selector: '[data-testid="ai-chat-drawer-position"]'
    kind: interactive
    optional: true
  - id: ai-chat-drawer-pin
    selector: '[data-testid="ai-chat-drawer-pin"]'
    kind: interactive
    optional: true
  - id: ai-chat-drawer-opacity
    selector: '[data-testid="ai-chat-drawer-opacity"]'
    kind: interactive
    optional: true       # only top/bottom floating drawer
  - id: ai-chat-drawer-opacity-menu
    selector: '[data-testid="ai-chat-drawer-opacity-menu"]'
    kind: display
    optional: true       # only while opacity popover is open
  - id: ai-chat-drawer-opacity-slider
    selector: '[data-testid="ai-chat-drawer-opacity-slider"]'
    kind: interactive
    optional: true       # only while opacity popover is open
  - id: ai-chat-safety-gate
    selector: '[data-testid="ai-chat-safety-gate"]'
    kind: display
    optional: true       # only while a local-agent permission prompt is pending
  - id: ai-chat-cc-permission-allow
    selector: '[data-testid="ai-chat-cc-permission-allow"]'
    kind: interactive
    optional: true       # only while a Claude Code permission prompt is pending
  - id: ai-chat-cc-permission-allow-session
    selector: '[data-testid="ai-chat-cc-permission-allow-session"]'
    kind: interactive
    optional: true       # only while a Claude Code permission prompt is pending
  - id: ai-chat-cc-permission-deny
    selector: '[data-testid="ai-chat-cc-permission-deny"]'
    kind: interactive
    optional: true       # only while a Claude Code permission prompt is pending
  - id: ai-chat-acp-permission-option-allow_once
    selector: '[data-testid="ai-chat-acp-permission-option-allow_once"]'
    kind: interactive
    optional: true       # only while an ACP permission option of that kind is offered
  - id: ai-chat-acp-permission-card
    selector: '[data-testid="ai-chat-acp-permission-card"]'
    kind: display
    optional: true       # only while an ACP agent requests a native-tool permission
  - id: ai-chat-acp-permission-cancel
    selector: '[data-testid="ai-chat-acp-permission-cancel"]'
    kind: interactive
    optional: true       # only while an ACP native-tool permission is pending
  - id: ai-chat-provider-select
    selector: 'select[aria-label="Thread LLM provider"]'
    kind: interactive
    optional: true       # rendered only when an active thread + at least one provider configured
  - id: ai-chat-mode-image
    selector: '[data-testid="chat-mode-image"]'
    kind: interactive
    optional: true       # disabled when no image-capable provider is configured
  - id: ai-chat-mode-video
    selector: '[data-testid="chat-mode-video"]'
    kind: interactive
    optional: true       # disabled when no video-capable provider is configured
  - id: ai-chat-output-format
    selector: 'select[aria-label="Thread output format"]'
    kind: interactive
    optional: true       # locked into a span once the thread has any messages
  - id: ai-chat-format-cycle
    selector: 'button[aria-label="Convert visible transcript to another format"]'
    kind: interactive
    optional: true
  - id: attachment-chip
    selector: '[data-testid="attachment-chip"]'
    kind: display
    optional: true       # only when composer text contains a parseable @ref
-->

- 全局唯一抽屉（每窗口一个），由 `chatStore.drawerOpen` + `drawerScope/tabId` + `drawerPosition` 控制状态机；线程始终绑定到 tab
- **打开方式**：Welcome 的 `Chat Tao` 卡片、当前 tab 的 `tab-chat-toggle` / `Ctrl+Shift+L`、或主导航条 `rail-chat-button` 打开 tab-bound drawer
- **抽屉头部**：位置切换 / 固定切换 / 顶部或底部悬浮透明度 / 复制全部对话 / 新对话 / 历史对话 / 隐藏到 ribbon
- **Thread badge 区**：显示 thread 绑定的 tab (`Link2` 图标 + tab 标题)；Provider 选择器在配置了多 provider 时显示；output format 选择器在 thread 仍空时可改、有消息后锁定
- **Composer**：`Ctrl+Enter` 发送、附件按钮（paperclip）/ 拖拽文件到输入区 / 粘贴剪贴板图片添加本地附件，最多 10 个文件且总计最多 100 MiB；`@terminal:last-N` / `@file:./X` / `@session:Q` 解析为 `attachment-chip`，其中 `@file` 在发送前转为结构化文件附件
- **附件分发**：Claude Code / Codex 分支收到本地文件路径清单并按需读取；普通 LLM 分支不会收到本机路径，文本附件转为内容片段，图片附件转为多模态图片 block，其他二进制仅发送文件名/类型/大小摘要
- **Grok CLI 媒体模式**：启用内置 Grok ACP profile 后，它也会出现在图片和视频模式的 Provider 选择器；参考图片以本机 `file://` ACP `resource_link` 传给 CLI，生成文件会复制进 Taomni 管理的本地媒体目录
- **Composer resize**：输入框高度可通过 `ai-chat-composer-resize` 拖拽调整并持久化
- **Format cycling**：右上角按钮按 `md → html → plain` 循环显示格式
- **AI safety gate**：Claude Code / Codex 权限 prompt 的 `ActionCard` 优先附着到可见 `ai-chat-drawer` 右下角；点击 gate 不会触发悬浮抽屉自动隐藏
- 历史对话面板可删除 thread；删除当前 thread 时自动落到下一个或新建
- 左/右固定时抽屉与原 tab 并列并占用宽度；左/右悬浮以及上/下位置覆盖在 tab 上方；宽度/高度、位置、固定状态，以及顶部/底部悬浮透明度持久化

### 14.5 Web Search Provider 矩阵 ✅

<!-- feature
id: F-AI-2.5
status: done
area: ai/search
components: [WebSearchPanel, SearchProgressChip]
files:
  - src/components/settings/WebSearchPanel.tsx
  - src/components/chat/SearchProgressChip.tsx
controls:
  - id: web-search-enable-toggle
    selector: '[data-testid="ai-websearch-enable-toggle"]'
    kind: interactive
  - id: web-search-section
    selector: 'text="Web Search"'
    kind: display
  - id: web-search-confirm-per-call
    selector: 'text="Confirm every time (default)"'
    kind: display
  - id: web-search-confirm-per-thread
    selector: 'text="Confirm once per thread"'
    kind: display
  - id: web-search-confirm-always
    selector: 'text="Always allow"'
    kind: display
  - id: web-search-confirm-disabled
    selector: 'text="Disabled"'
    kind: display
-->

- 设置面板列出至少 6 个搜索 provider：SearXNG / Tavily / Serper / Brave Search / Exa / Google CSE
- 每次调用前的确认模式四选一：每次确认 / 本 thread 静默 / 总是允许 / 完全禁用
- `SearchProgressChip` 在 Chat 中实时显示搜索进度并可取消

### 14.6 Claude Code & 模型分发设置 ✅

<!-- feature
id: F-AI-2.6
status: done
area: ai/models
components: [ClaudeCodePanel, ModelsAdvancedPanel, ChatHistoryPanel, ChatOutputFormatPanel]
files:
  - src/components/settings/ClaudeCodePanel.tsx
  - src/components/settings/ModelsAdvancedPanel.tsx
  - src/components/settings/ChatHistoryPanel.tsx
  - src/components/settings/ChatOutputFormatPanel.tsx
controls:
  - id: ai-settings-section
    selector: 'text="AI Settings"'
    kind: display
  - id: models-mirror-section
    selector: 'text="Model distribution & GPU acceleration"'
    kind: display
  - id: models-mirror-modelscope
    selector: 'text="ModelScope first"'
    kind: display
  - id: models-mirror-github
    selector: 'text="GitHub direct"'
    kind: display
  - id: models-mirror-ghproxy
    selector: 'text="gh-proxy"'
    kind: display
  - id: models-mirror-custom
    selector: 'text="Custom base URL"'
    kind: display
  - id: chat-history-section
    selector: 'text="Chat history management"'
    kind: display
  - id: chat-history-retention
    selector: 'input[aria-label="Chat history retention days"]'
    kind: interactive
  - id: chat-history-retention-label
    selector: 'text="Retention (days)"'
    kind: display
-->

- 模型分发镜像四选一：ModelScope 优先 / GitHub 直连 / gh-proxy 代理 / 自定义 base URL
- Claude Code 集成面板（账号、CLI 入口、会话引用）
- 对话历史保留天数滑动 + 一键清理（位于 `ChatHistoryPanel`）
- Thread 默认输出格式（`ChatOutputFormatPanel`）

### 14.7 通用 ACP Agent 与 Grok 预设 ✅

<!-- feature
id: F-AI-2.7
status: done
area: ai/agents
components: [AcpAgentsPanel, AcpProxyFields, ChatDrawer]
files:
  - src/components/settings/AcpAgentsPanel.tsx
  - src/components/settings/AcpProxyFields.tsx
  - src/components/chat/ChatDrawer.tsx
  - src/stores/aiStore.ts
  - src/stubs/tauri-core.ts
controls:
  - id: acp-settings
    selector: '[data-testid="acp-settings"]'
    kind: display
  - id: acp-bridge-enabled
    selector: '[data-testid="acp-bridge-enabled"]'
    kind: interactive
  - id: acp-global-proxy-direct
    selector: '[data-testid="acp-global-proxy-direct"]'
    kind: interactive
  - id: acp-global-proxy-app
    selector: '[data-testid="acp-global-proxy-app"]'
    kind: interactive
  - id: acp-request-timeout
    selector: '[data-testid="acp-request-timeout"]'
    kind: interactive
  - id: acp-add-profile
    selector: '[data-testid="acp-add-profile"]'
    kind: interactive
    optional: true
  - id: acp-save
    selector: '[data-testid="acp-save"]'
    kind: interactive
  - id: acp-restore-grok
    selector: '[data-testid="acp-restore-grok"]'
    kind: interactive
    optional: true
  - id: acp-profile-grok
    selector: '[data-testid="acp-profile-grok"]'
    kind: display
  - id: acp-profile-grok-enabled
    selector: '[data-testid="acp-profile-grok-enabled"]'
    kind: interactive
  - id: acp-profile-grok-preferred
    selector: '[data-testid="acp-profile-grok-preferred"]'
    kind: interactive
    optional: true
  - id: acp-profile-grok-command
    selector: '[data-testid="acp-profile-grok-command"]'
    kind: interactive
    optional: true
  - id: acp-profile-grok-args
    selector: '[data-testid="acp-profile-grok-args"]'
    kind: interactive
    optional: true
  - id: acp-profile-grok-probe
    selector: '[data-testid="acp-profile-grok-probe"]'
    kind: interactive
    optional: true
  - id: acp-profile-grok-probe-result
    selector: '[data-testid="acp-profile-grok-probe-result"]'
    kind: display
    optional: true
-->

- 通过通用 ACP v1 stdio profile 接入本机 Agent；Chat Provider ID 使用 `acp:<profile-id>`
- 内置、默认关闭的 Grok profile 使用 `grok agent stdio`，鉴权归本机 CLI 所有，不创建 xAI API Provider
- 内置 Grok profile 声明图片和视频生成能力；聊天可上传本地图片，图片模式调用 Grok 原生 `image_gen` / `image_edit`，视频模式调用 `image_to_video`
- ACP 全局与 profile 级代理支持直连、应用代理、已保存 Proxy 会话和手动 URL；profile 可继承或覆盖全局策略
- 设置页可编辑命令/参数、启停 profile、选择优先 profile，并执行有界的 ACP initialize 握手探测

### 14.8 LLM Provider 列表 ✅

<!-- feature
id: F-AI-11
status: done
area: ai/providers
components: [LlmProvidersPanel]
files:
  - src/components/settings/LlmProvidersPanel.tsx
controls: []   # SettingsPanel-level concern; the provider editor renders inline rows without dedicated testids — covered indirectly via TC-AI-004's "AI 设置" section assertions
-->

- LLM provider 列表（OpenAI / Anthropic / 自定义 base URL 等）
- API key 写入 vault；vault 锁定时整段会话保留但显示锁图标，提示用户先解锁
- 与 `aiStore.providers` 双向同步

---

## 15. 终端分屏

### 15.1 Terminal Split View ✅

<!-- feature
id: F-Split-1
status: done
area: terminal/split
components: [MainLayout, TerminalSplitToolbar]
files:
  - src/layouts/MainLayout.tsx
  - src/stores/appStore.ts
controls:
  - id: split-stage
    selector: '[data-testid="terminal-split-stage"]'
    kind: display
    optional: true       # rendered only when split active
  - id: split-toolbar
    selector: '[data-testid="terminal-split-toolbar"]'
    kind: display
    optional: true
  - id: split-panes
    selector: '[data-testid="terminal-split-panes"]'
    kind: display
    optional: true
  - id: split-pane
    selector: '[data-testid="terminal-split-pane"]'
    kind: display
    optional: true
  - id: split-resize-handle
    selector: '[data-testid="terminal-split-resize-handle"]'
    kind: interactive
    optional: true       # only in horizontal/vertical layouts
  - id: split-grid-column-resize-handle
    selector: '[data-testid="terminal-split-grid-column-resize-handle"]'
    kind: interactive
    optional: true       # only in grid layout
  - id: split-grid-row-resize-handle
    selector: '[data-testid="terminal-split-grid-row-resize-handle"]'
    kind: interactive
    optional: true
  - id: split-layout-horizontal
    selector: '[data-testid="terminal-split-layout-horizontal"]'
    kind: interactive
    optional: true
  - id: split-layout-vertical
    selector: '[data-testid="terminal-split-layout-vertical"]'
    kind: interactive
    optional: true
  - id: split-layout-grid
    selector: '[data-testid="terminal-split-layout-grid"]'
    kind: interactive
    optional: true
  - id: split-input-lock
    selector: '[data-testid^="terminal-split-lock-"]'
    kind: interactive
    optional: true
  - id: terminal-input-locked
    selector: '[data-testid="terminal-input-locked"]'
    kind: display
    optional: true       # rendered when a pane is input-locked
-->

- 标题栏 `tab-split-view` 切换分屏；激活后所有打开的本地/SSH 终端 tab 同时挂载到 `terminal-split-stage`
- 三种布局：horizontal / vertical / grid，分别由 `data-layout` 属性标识
- 拖拽中分割条（`terminal-split-resize-handle` 或 grid 模式下的列/行 handle）调整面板尺寸
- 每个 pane 上的 `terminal-split-lock-<id>` 按钮可单独锁定该 pane 输入
- 与 MultiExec 协同：选 "All" 时计数文案为 `<active>/<total>`

---

## 16. 通用对话框

### 16.1 In-app `ConfirmDialog` ✅

<!-- feature
id: F-Confirm-1
status: done
area: ui/dialog
components: [ConfirmDialog]
files:
  - src/components/sidebar/ConfirmDialog.tsx
controls:
  - id: confirm-dialog
    selector: '[data-testid="confirm-dialog"]'
    kind: display
    optional: true
  - id: text-input-dialog          # same ConfirmDialog component, text-input variant
    selector: '[data-testid="text-input-dialog"]'
    kind: display
    optional: true
  - id: text-input-dialog-input
    selector: '[data-testid="text-input-dialog-input"]'
    kind: interactive
    optional: true
  - id: text-input-dialog-confirm
    selector: '[data-testid="text-input-dialog-confirm"]'
    kind: interactive
  - id: text-input-dialog-cancel
    selector: '[data-testid="text-input-dialog-cancel"]'
    kind: interactive
    optional: true
  - id: confirm-dialog-message
    selector: '[data-testid="confirm-dialog-message"]'
    kind: display
    optional: true
  - id: confirm-dialog-cancel
    selector: '[data-testid="confirm-dialog-cancel"]'
    kind: interactive
    optional: true
  - id: confirm-dialog-confirm
    selector: '[data-testid="confirm-dialog-confirm"]'
    kind: interactive
    optional: true
  - id: choice-dialog              # same ConfirmDialog module, three-way choice variant
    selector: '[data-testid="choice-dialog"]'
    kind: display
    optional: true
  - id: choice-dialog-message
    selector: '[data-testid="choice-dialog-message"]'
    kind: display
    optional: true
  - id: choice-dialog-primary
    selector: '[data-testid="choice-dialog-primary"]'
    kind: interactive
    optional: true
  - id: choice-dialog-secondary
    selector: '[data-testid="choice-dialog-secondary"]'
    kind: interactive
    optional: true
  - id: choice-dialog-cancel
    selector: '[data-testid="choice-dialog-cancel"]'
    kind: interactive
    optional: true
  - id: alert-dialog
    selector: '[data-testid="alert-dialog"]'
    kind: display
    optional: true
  - id: alert-dialog-message
    selector: '[data-testid="alert-dialog-message"]'
    kind: display
    optional: true
  - id: alert-dialog-ok
    selector: '[data-testid="alert-dialog-ok"]'
    kind: interactive
    optional: true
-->

- 取代 `window.confirm` 的跨平台 React 模态（macOS WKWebView 默认禁用 `window.confirm`/`alert`）
- 支持 `danger` 标志、自定义 confirm/cancel 文案、Esc 取消、Enter 确认
- 当前在 SessionTree 删除文件夹流程中替换原生 confirm

### 16.2 Session Import 预览 ✅

<!-- feature
id: F-ImportPreview-1
status: done
area: sessions/import
components: [SessionImportPreview]
files:
  - src/components/session/SessionImportPreview.tsx
  - src/components/sidebar/SessionTree.tsx
  - src/components/menubar/MenuBar.tsx
controls:
  - id: preview-dialog
    selector: '[data-testid="session-import-preview"]'
    kind: display
    optional: true       # only after triggering an import flow
  - id: preview-summary
    selector: '[data-testid="session-import-preview-summary"]'
    kind: display
    optional: true
  - id: preview-warnings
    selector: '[data-testid="session-import-preview-warnings"]'
    kind: display
    optional: true       # only when result.warnings.length > 0
  - id: preview-table
    selector: '[data-testid="session-import-preview-table"]'
    kind: display
    optional: true
  - id: preview-select-all
    selector: '[data-testid="session-import-preview-select-all"]'
    kind: interactive
    optional: true
  - id: preview-cancel
    selector: '[data-testid="session-import-preview-cancel"]'
    kind: interactive
    optional: true
  - id: preview-confirm
    selector: '[data-testid="session-import-preview-confirm"]'
    kind: interactive
    optional: true
  # Menu-bar leaf items that trigger the preview (under Sessions →
  # Import / Export submenus). Each calls openTextFile/openBinaryFile,
  # which means the preview dialog only renders after a real file picker
  # selects a fixture — but the menu route itself is observable.
  - id: import-json
    selector: '[data-testid="import-json"]'
    kind: interactive
    optional: true
  - id: import-mobaxterm
    selector: '[data-testid="import-mobaxterm"]'
    kind: interactive
    optional: true
  - id: import-csv
    selector: '[data-testid="import-csv"]'
    kind: interactive
    optional: true
  - id: download-csv-template
    selector: '[data-testid="download-csv-template"]'
    kind: interactive
    optional: true
  - id: import-openssh
    selector: '[data-testid="import-openssh"]'
    kind: interactive
    optional: true
  - id: export-json
    selector: '[data-testid="export-json"]'
    kind: interactive
    optional: true
  - id: export-mobaxterm
    selector: '[data-testid="export-mobaxterm"]'
    kind: interactive
    optional: true
  - id: export-csv
    selector: '[data-testid="export-csv"]'
    kind: interactive
    optional: true
  - id: export-html
    selector: '[data-testid="export-html"]'
    kind: interactive
    optional: true
-->

- 第三方会话 / Taomni JSON / MobaXterm / CSV / OpenSSH / Tabby / Xshell / WindTerm / iTerm2 / Terminal.app / Termius / PuTTYCM / SuperPuTTY / mRemote / Exceed / SecureCRT / RDM / WSL / PuTTY / External Bash 等导入入口共用的预览对话框
- 支持每行勾选 + 全选 / 反选；前 80 条出现在表格预览中，剩余仍按选择应用
- Cancel 走遮罩点击 / Esc / Cancel 按钮；Confirm 在没有选中行时禁用
- 摘要区列出待写入 vault 的密码数与 standalone secret 数

### 16.3 第三方 Vault 解锁对话框 ✅

<!-- feature
id: F-ExternalVault-1
status: done
area: sessions/import
components: [ExternalVaultUnlockDialog]
files:
  - src/components/session/ExternalVaultUnlockDialog.tsx
  - src/components/sidebar/SessionTree.tsx
controls:
  - id: dialog
    selector: '[data-testid="external-vault-unlock-dialog"]'
    kind: display
    optional: true       # only when importing a tool that has an encrypted vault (e.g. Tabby)
  - id: description
    selector: '[data-testid="external-vault-unlock-description"]'
    kind: display
    optional: true
  - id: pw-input
    selector: '[data-testid="external-vault-unlock-pw"]'
    kind: interactive
    optional: true
  - id: error
    selector: '[data-testid="external-vault-unlock-error"]'
    kind: display
    optional: true       # only after wrong password / decryption error
  - id: skip
    selector: '[data-testid="external-vault-unlock-skip"]'
    kind: interactive
    optional: true
  - id: confirm
    selector: '[data-testid="external-vault-unlock-confirm"]'
    kind: interactive
    optional: true
-->

- 通用 prop 驱动的第三方主密码输入框（与 Taomni 自身的 `VaultUnlockDialog` 区分，避免误导）
- 用于 Tabby vault 解密：错误密码后保留对话框并显示内联错误（`tabby_vault_bad_password` → "Incorrect Tabby master password (attempt N)"）
- 「Skip」按钮跳过 vault 解密但仍继续走 OS keychain 回退

### 16.4 Folder Name 对话框 ✅

<!-- feature
id: F-FolderName-1
status: done
area: sessions/folder
components: [FolderNameDialog, SessionTree]
files:
  - src/components/sidebar/FolderNameDialog.tsx
  - src/components/sidebar/SessionTree.tsx
controls:
  - id: dialog
    selector: '[data-testid="folder-name-dialog"]'
    kind: display
    optional: true
  - id: parent-readout
    selector: '[data-testid="folder-name-dialog-parent"]'
    kind: display
    optional: true
  - id: input
    selector: '[data-testid="folder-name-dialog-input"]'
    kind: interactive
    optional: true
  - id: cancel
    selector: '[data-testid="folder-name-dialog-cancel"]'
    kind: interactive
    optional: true
  - id: confirm
    selector: '[data-testid="folder-name-dialog-confirm"]'
    kind: interactive
    optional: true
-->

- 替代 `window.prompt` 的文件夹命名 React 模态，新建 / 重命名共用
- 父路径只读显示在顶部
- 空名 / 非法字符（"/"、控制字符）禁用 Confirm

---

## 17. 会话侧边栏与多选

### 17.1 多选会话连接 ✅

<!-- feature
id: F-Sidebar-1
status: done
area: sessions/multiselect
components: [SessionTree, Sidebar, MainLayout]
files:
  - src/components/sidebar/SessionTree.tsx
  - src/components/sidebar/Sidebar.tsx
  - src/layouts/MainLayout.tsx
controls:
  # Base SessionTree rows/context actions are owned by F6.2. These selectors
  # describe only the state/action introduced by multi-selection.
  - id: selected-session-row
    selector: '[data-testid="session-tree-item"][data-selected="true"]'
    kind: interactive
    optional: true
  - id: connect-selected-sessions
    selector: '[data-testid^="context-menu-item-connect-selected-sessions-"]'
    kind: interactive
    optional: true
-->

- 在 SessionTree 中按住 Ctrl / Meta 单击会话条目可累加选中
- Shift 单击按可见树顺序选择连续范围；重复 Shift 单击保留起点，Ctrl / Meta + Shift 累加范围
- 拖动已选中条目会批量移动整个选区，浮动提示显示会话数量；Escape 取消，树内拖拽不选择文字
- 多选后右键 Move to folder 仍可批量移动，重新加载后保留全部会话归属
- 选中状态通过 `data-selected` / `aria-selected` 属性暴露
- 右键菜单首项变成 `Connect selected sessions (N)`，一次性把所有选中会话作为新 tab 打开
- 右键菜单提供 `Set terminal theme...` 预览 flyout，可批量写入所选非 Mail 保存会话的 `terminalProfile.theme`
- 普通点击仍然回到单选语义

---

## 18. 上下文菜单容错

### 18.1 子菜单视口翻转 ✅

<!-- feature
id: F-Submenu-1
status: done
area: ui/menu
components: [ContextMenu]
files:
  - src/components/ContextMenu.tsx
controls: []   # no dedicated testid: the submenu container itself uses class-based positioning, not a testid. behavior-only feature kept here to document the fix.
-->

- 二级 / 三级 子菜单出现时，若按默认 `left-full` 渲染会超出视口右边缘，则通过 `getBoundingClientRect` 切换到 `right-full` 向左展开
- macOS WKWebView 上原本被裁掉的子菜单恢复可见
- 没有 testid，行为通过现有右键菜单链路（如会话树 Import / Export 子菜单）覆盖

---

## 19. 双语 UI

### 19.1 语言切换 (i18n) ✅

<!-- feature
id: F-I18n-1
status: done
area: ui/i18n
components: [LanguageSwitcher, LanguageSection, useT, useLocale]
files:
  - src/components/window/LanguageSwitcher.tsx
  - src/components/settings/LanguageSection.tsx
  - src/lib/i18n/index.ts
  - src/lib/i18n/labels.ts
  - src/lib/i18n/locales/en.ts
  - src/lib/i18n/locales/zh-CN.ts
controls:
  - id: tray-switcher
    selector: '[data-testid="language-switcher"]'
    kind: interactive
  - id: language-option-en
    selector: '[data-testid="language-option-en"]'
    kind: interactive
    optional: true       # only after the tray button opens its menu
  - id: language-option-zh
    selector: '[data-testid="language-option-zh-CN"]'
    kind: interactive
    optional: true
  - id: settings-section
    selector: '[data-testid="settings-language-section"]'
    kind: display
  - id: settings-language-en
    selector: '[data-testid="settings-language-en"]'
    kind: interactive
  - id: settings-language-zh
    selector: '[data-testid="settings-language-zh-CN"]'
    kind: interactive
-->

- 标题栏 `LanguageSwitcher`（地球图标 + EN / 中 缩写）打开 locale 选择上下文菜单
- 设置面板 `LanguageSection` 提供同样的切换入口（适合不熟悉托盘的用户）
- locale 持久化到 `localStorage` (`taomni.locale.v1`)；默认 `en`，已保存的偏好最优先
- 切换时 `document.documentElement.lang` 同步更新
- 字典覆盖范围：menu / ribbon / quick connect / session editor / settings / capture / SFTP toolbar / chat drawer / agent / file browser / tunnel manager / vault / about dialog 等所有用户可见入口
- 未翻译键自动回落到英文，缺失键直接显示 key 路径（便于发现缺漏）

---

## 20. 标签分离到独立窗口（Detach / Reattach）

### 20.1 通用标签分离与重挂载 ✅

<!-- feature
id: F-Detach-1
status: done
area: main/detach
components: [DetachedSessionWindow, TerminalPanel, VncPanel, RdpPanel, MainLayout]
files:
  - src/components/detached/DetachedSessionWindow.tsx
  - src/components/plugins/PluginDetachedWindow.tsx
  - src/components/plugins/PluginTabPanels.tsx
  - src/lib/pluginTabWindow.ts
  - src/lib/detachWindowing.ts
  - src/lib/detachedSession.ts
controls:
  # Per-panel "detach to its own window" buttons portaled into TabActionSlot.
  # Each fires window.open (browser) / open_detached_window (Tauri) and drops the
  # source tab — a destructive action, so cases click it LAST (see TC-111).
  - id: terminal-detach
    selector: '[data-testid="terminal-detach"]'
    kind: interactive
  - id: terminal-maximize
    selector: '[data-testid="terminal-maximize"]'
    kind: interactive
    optional: true
  - id: vnc-detach
    selector: '[data-testid="vnc-detach"]'
    kind: interactive
    optional: true       # only after a live VNC session shows the canvas
  # NB: rdp-detach ([data-testid="rdp-detach"]) is owned by F9.7 (RDP panel).
  # Declaring it here too would be a duplicate-selector lint error, so this
  # feature only documents it in prose — TC-111 exercises the click.
  # Detached-window shell + the controls that only exist inside it.
  - id: detached-handoff
    selector: '[data-testid="detached-handoff"]'
    kind: display
    optional: true
  - id: detached-handoff-close
    selector: '[data-testid="detached-handoff-close"]'
    kind: interactive
    optional: true
  - id: detached-window
    selector: '[data-testid="detached-session-window"]'
    kind: display
    optional: true       # only inside an actual detached OS/popup window
  - id: detached-reattach
    selector: '[data-testid="detached-reattach"]'
    kind: interactive
    optional: true       # only inside a detached window — reattaches the session to the main window
  - id: detached-os-fullscreen
    selector: '[data-testid="detached-os-fullscreen"]'
    kind: interactive
    optional: true
  - id: plugin-tab-detach
    selector: '[data-testid="plugin-tab-detach"]'
    kind: interactive
  - id: plugin-detached-window
    selector: '[data-testid="plugin-detached-window"]'
    kind: display
  - id: plugin-tab-reattach
    selector: '[data-testid="plugin-tab-reattach"]'
    kind: interactive
  - id: plugin-tab-returned
    selector: '[data-testid="plugin-tab-returned"]'
    kind: display
    optional: true # only visible if a returned window has not closed yet
-->

- 终端 / VNC / RDP 标签的浮动工具条均提供「分离到独立窗口」按钮（`terminal-detach` / `vnc-detach` / `rdp-detach`）
- 分离流程：先把凭证 / 会话快照写入 `localStorage` handoff，再 `open_detached_window`（Tauri 真实 OS 窗口）或 `window.open`（浏览器兜底），成功后移除源标签
- 终端分离保留后端 PTY/SSH 会话（`preserveSessionOnUnmountRef` + detach-pending 标志跳过 `closeTerminal`），新窗口通过 `consumeDetachedHandoff` adopt 既有连接而非重新拨号
- 分离窗口由 `DetachedSessionWindow` 承载：镜像主窗口主题 / 字体副作用，提供 `detached-reattach`（把会话送回主窗口）与 `detached-os-fullscreen`
- 终端面板另提供 `terminal-maximize`（在非分屏模式下最大化/还原当前终端 pane）
- 关闭独立会话、模块或浏览器窗口时结束其中的标签。只有显式重新附加才将标签送回主窗口。文档沿用未保存确认，浏览器预检超时可重试。
- **e2e 测试限制**：分离会 spawn 新窗口并销毁源标签，属破坏性操作，用例只在最后一步点击（参照 TC-043/TC-111）；reattach / detached-window 内部控件需真实分离窗口或 Tauri 环境，浏览器冒烟无法挂载，留待 native/手动回归

---

## 21. SSH 多因素认证（Keyboard-interactive MFA）

### 21.1 键盘交互式 MFA 弹窗 `MfaPrompt` ✅

<!-- feature
id: F-Mfa-1
status: done
area: terminal/ssh
components: [MfaPrompt, TerminalPanel]
files:
  - src/components/session/MfaPrompt.tsx
controls:
  - id: prompt
    selector: '[data-testid="mfa-prompt"]'
    kind: display
    optional: true       # only after the server issues a keyboard-interactive challenge
  - id: instructions
    selector: '[data-testid="mfa-instructions"]'
    kind: display
    optional: true       # only when the challenge carries an instruction string
  - id: answer
    selector: '[data-testid="mfa-answer-0"]'
    kind: interactive
    optional: true       # one input per prompt; mfa-answer-${idx}
  - id: cancel
    selector: '[data-testid="mfa-cancel"]'
    kind: interactive
    optional: true
  - id: submit
    selector: '[data-testid="mfa-submit"]'
    kind: interactive
    optional: true
  - id: close
    selector: '[data-testid="mfa-close"]'
    kind: interactive
    optional: true
-->

- SSH `keyboard-interactive` 认证时后端发出挑战事件，`TerminalPanel` 挂载 `MfaPrompt` 弹窗收集每个 prompt 的回答（`mfa-answer-${idx}`，密码型 prompt 自动隐藏输入）
- 多 prompt 挑战渲染多个输入框，可选的 `instructions` / `name` 文案显示在顶部
- Submit 回填答案续认证；Cancel / Close 中止认证流程
- **e2e 测试限制**：弹窗只在服务器主动发起 keyboard-interactive 挑战时出现，需要一台配置了 MFA/OTP 的 SSH 服务器作为 fixture；本地 smoke sshd（密码认证）不触发，TC-113 标记 `live-only` + `needs-review`，默认 fixture 下走「无挑战即跳过」的软断言，真实 MFA 行为需配置专用服务器手动回归

---

## 22. 本地服务器管理（Local Servers）

### 22.1 本地服务器管理标签页 `ServersPanel`（单实例） ✅

<!-- feature
id: F-Servers-1
status: done
area: servers
components: [ServersPanel, ServersTabBlockedDialog, ServerList, ServerRow, ServerSettings, ModuleServerSettings, CommonSettings, ServerOutputLog, fields]
files:
  - src/components/servers/ServersPanel.tsx
  - src/components/servers/ServersTabBlockedDialog.tsx
  - src/components/servers/ServerList.tsx
  - src/components/servers/ServerRow.tsx
  - src/components/servers/ServerSettings.tsx
  - src/components/servers/ModuleServerSettings.tsx
  - src/components/servers/CommonSettings.tsx
  - src-tauri/plugins/servers/renderer/
  - src-tauri/plugins/vnc-server/renderer/
  - src/components/servers/ServerOutputLog.tsx
  - src/components/servers/fields.tsx
  - src/lib/servers.ts
  - src/lib/serversTab.ts
  - src/stores/serversStore.ts
  - src/lib/detachedSession.ts
  - src/layouts/main/TabContentRouter.tsx
  - src/components/tabbar/TabBar.tsx
  - src-tauri/src/servers/tab_lock.rs
  - src-tauri/src/servers/vnc.rs
  - src-tauri/src/servers/lifetime.rs
  - src-tauri/crates/taomni-local-servers-engine/src/
  - src-tauri/crates/taomni-pty/src/
  - src-tauri/plugins/servers/module.json
  - src-tauri/plugins/servers/src/
  - src-tauri/plugins/vnc-server/module.json
  - src-tauri/plugins/vnc-server/src/daemon.rs
  - src-tauri/src/servers/mod.rs
  - src-tauri/src/windowing/mod.rs
controls:
  - id: server-field-http-root-dir
    selector: '[data-testid="server-field-http-root-dir"]'
    kind: interactive
    optional: true
  - id: server-field-ssh-password
    selector: '[data-testid="server-field-ssh-password"]'
    kind: interactive
    optional: true
  - id: server-field-ssh-remove-password
    selector: '[data-testid="server-field-ssh-remove-password"]'
    kind: interactive
    optional: true
  - id: server-field-ftp-password
    selector: '[data-testid="server-field-ftp-password"]'
    kind: interactive
    optional: true
  - id: server-field-ftp-remove-password
    selector: '[data-testid="server-field-ftp-remove-password"]'
    kind: interactive
    optional: true
  - id: server-field-ssh-root-dir
    selector: '[data-testid="server-field-ssh-root-dir"]'
    kind: interactive
    optional: true
  # Single-instance tab ("servers") opened by Tools sidebar, Tools menu, Ctrl+Shift+S,
  # or ?servers=main. Protected within a window and across running Taomni instances.
  - id: sidebar-tool-servers
    selector: '[data-testid="sidebar-tool-servers"]'
    kind: interactive
    optional: true       # visible when Tools rail tab is active
  - id: servers-tab-panel
    selector: '[data-testid="servers-tab-panel"]'
    kind: display
    optional: true
  - id: tab-servers
    selector: '[data-testid="tab-item"][data-tab-type="servers"]'
    kind: display
    optional: true
  - id: tab-close-servers
    selector: '[data-testid="tab-item"][data-tab-type="servers"] [data-testid="tab-close"]'
    kind: interactive
    optional: true
  - id: tab-context-duplicate
    selector: '[data-testid="tab-context-duplicate"]'
    kind: display        # disabled menu item asserted on singleton tab context menus
    optional: true
  - id: servers-blocked-dialog
    selector: '[data-testid="servers-blocked-dialog"]'
    kind: display
    optional: true
  - id: servers-blocked-message
    selector: '[data-testid="servers-blocked-message"]'
    kind: display
    optional: true
  - id: servers-blocked-ok
    selector: '[data-testid="servers-blocked-ok"]'
    kind: display        # dismissed inside servers_multi_instance_probe
    optional: true
  - id: dialog
    selector: '[data-testid="servers-dialog"]'
    kind: display
    optional: true       # inside the active servers tab
  - id: dialog-cancel
    selector: '[data-testid="servers-dialog-cancel"]'
    kind: interactive
    optional: true
  - id: dialog-apply
    selector: '[data-testid="servers-dialog-apply"]'
    kind: interactive
    optional: true
  # Left rail — one selectable row per server type (dynamic: server-row-${type}).
  - id: server-list
    selector: '[data-testid="server-list"]'
    kind: display
    optional: true
  - id: server-row-ssh
    selector: '[data-testid="server-row-ssh"]'
    kind: interactive
    optional: true
  - id: server-row-ftp
    selector: '[data-testid="server-row-ftp"]'
    kind: interactive
    optional: true
  - id: server-row-http
    selector: '[data-testid="server-row-http"]'
    kind: interactive
    optional: true
  - id: server-row-rdp
    selector: '[data-testid="server-row-rdp"]'
    kind: interactive
    optional: true
  - id: server-row-vnc
    selector: '[data-testid="server-row-vnc"]'
    kind: interactive
    optional: true
  - id: server-row-vnc-start
    selector: '[data-testid="server-row-vnc-start"]'
    kind: interactive
    optional: true
  - id: server-row-vnc-stop
    selector: '[data-testid="server-row-vnc-stop"]'
    kind: interactive
    optional: true
  - id: server-row-vnc-settings
    selector: '[data-testid="server-row-vnc-settings"]'
    kind: interactive
    optional: true
  - id: server-field-vnc-password
    selector: '[data-testid="server-field-vnc-password"]'
    kind: interactive
    optional: true
  - id: server-field-vnc-remove-password
    selector: '[data-testid="server-field-vnc-remove-password"]'
    kind: interactive
    optional: true
  - id: server-field-vnc-view-only
    selector: '[data-testid="server-field-vnc-view-only"]'
    kind: interactive
    optional: true
  - id: server-field-vnc-shared
    selector: '[data-testid="server-field-vnc-shared"]'
    kind: interactive
    optional: true
  # Per-row Start / Stop / Settings actions (dynamic: server-row-${type}-{start,stop,settings}).
  - id: server-row-ssh-start
    selector: '[data-testid="server-row-ssh-start"]'
    kind: interactive
    optional: true
  - id: server-row-ssh-stop
    selector: '[data-testid="server-row-ssh-stop"]'
    kind: interactive
    optional: true       # disabled until the server is running/starting
  - id: server-row-ssh-settings
    selector: '[data-testid="server-row-ssh-settings"]'
    kind: interactive
    optional: true
  - id: server-row-http-start
    selector: '[data-testid="server-row-http-start"]'
    kind: interactive
    optional: true
  - id: server-row-http-stop
    selector: '[data-testid="server-row-http-stop"]'
    kind: interactive
    optional: true
  # Right pane — settings form + live console for the selected server.
  - id: server-settings
    selector: '[data-testid="server-settings"]'
    kind: display
    optional: true
  - id: server-log
    selector: '[data-testid="server-log"]'
    kind: display
    optional: true
  - id: server-log-autoscroll
    selector: '[data-testid="server-log-autoscroll"]'
    kind: interactive
    optional: true
  - id: server-log-clear
    selector: '[data-testid="server-log-clear"]'
    kind: interactive
    optional: true
-->

- 从 Tools 侧栏按钮（`sidebar-tool-servers`）、主菜单 Tools → Local servers、全局命令面板（`Ctrl/Cmd+K` → `global-search-result[data-result-id="servers"]`）、`Ctrl+Shift+S` 或 `?servers=main` / `#servers=main` 在主工作区标签栏内以**单实例页签**（`tab-item[data-tab-type="servers"]` + `servers-tab-panel`）打开；禁止 Duplicate 或拖出为独立 OS 窗口，同窗口重复触发会激活已有页签；跨浏览器页签通过 `localStorage` 租约、原生多实例通过操作系统 `ModuleLock` 互斥并在竞争实例上弹出 `servers-blocked-dialog` 提示
- 面板内：左侧服务器列表 + 右侧设置面板 + Cancel/Apply 页脚；通过页签栏切换进出或从 `?servers=main` 入口进入均保持单一页面上下文
- 支持 10 类本地服务器（`SERVER_DEFS` 顺序）：ssh/sftp、ftp、tftp、http、telnet、vnc、nfs、cron、iperf、rdp；每行（`server-row-${type}`）显示运行状态点 + Start/Stop/Settings 按钮
- 右栏：`CommonSettings`（监听端口 / 绑定地址 / 自动停止 / 开机自启）+ 每类专属设置表单（`settings/<X>Settings.tsx`，复用 `fields.tsx` 受控原语）+ `ServerOutputLog` 实时输出控制台（自动滚动 `server-log-autoscroll` / 清空 `server-log-clear`）
- 后端 `src-tauri/src/servers/`：`ServerRegistry` 镜像 Tunnel 架构，`tab_lock.rs` 提供 `claim_servers_tab` / `release_servers_tab` 进程级锁管理并在窗口关闭/销毁及导航清理中释放；配置持久化到 SQLite `server_configs` 表并在启动时 `autostart_servers()`；in-process 纯 Rust（ssh/sftp/http/ftp/tftp/telnet/cron）与受监管系统二进制（vnc/nfs/iperf 经 `which` + `spawn_supervised`，缺工具返回明确错误而非假「运行中」）
- 输出/状态分别通过 `server://output/<type>` / `server://status/<type>` 事件流推送；后端 `ServerRegistry` 另按类型保留最近 500 行输出（`list_server_logs`），重新打开页签可恢复日志，清空按钮同时清空后端历史（`clear_server_log`）；Apply 保存所有 dirty 配置，对运行中且端口已改的服务器提示 `Restart server to apply port change`；有未保存修改时 Cancel 会确认丢弃，切换到其他页签再切回会保留未保存草稿
- i18n key 在 `servers.*`（en / zh-CN 双语）；前端 store 为 `serversStore`，IPC + 类型 + `SERVER_DEFS` 在 `src/lib/servers.ts`，单实例页签协调逻辑在 `src/lib/serversTab.ts`
- `TC-SERVERS-001-tab-singleton-browser` 和 `TC-auto-F-Servers-1-servers-dialog` 覆盖浏览器单实例页签及跨上下文互斥，`TC-SERVERS-002-tab-singleton-native` 覆盖原生双进程 `ModuleLock` 与热路由切换。`TC-SERVERS-003-tab-functional-native` 核对 HTTP 文件内容、监听关闭、日志、运行中修改端口提示和配置持久化。应用 HTTP 设置直接保存该服务，其他服务的凭据不参与。
- VNC 由签名 `vnc-server` 宿主启动和监督系统 daemon。Linux X11 的 `TC-MODULES-063` 核对已安装表单文件的 SHA-256，再验证真实回环连接、停止及禁用后的端口与租约释放。`TC-MODULES-064` 在 Browser 从模块入口核对端口、绑定地址、密码及两个选项的保存和恢复。
- TC-SERVERS-004 从 Local servers 启动真实 SSH 监听器。独立客户端验证鉴权、SFTP 文件内容、PTY 命令完成和停止后的端口关闭。
- TC-MODULES-066 核对签名表单的 SHA-256、原 HTTP 和 SSH 设置及原 Vault 口令，停用后同时关闭两个监听。TC-SERVERS-004 及 066 核对 PTY 输出与零和非零退出码。TC-SERVERS-005 验证 Browser 从模块入口保存、重开和明确移除凭据。TC-MODULES-107 覆盖签名 Local servers 宿主两版本更新回滚、握手失败回退与保留配置重装恢复 HTTP 监听。

### 22.2 RDP Server（与 Windows 远程桌面对齐）🚧

<!-- feature
id: F-RdpServer-1
status: in-progress
area: servers/rdp
components: [RdpSettings, CommonSettings, ServerRow, fields, RdpServerApprovalBridge]
files:
  - src-tauri/crates/taomni-capture/src/engine/
  - src-tauri/crates/taomni-capture/src/permissions.rs
  - src-tauri/plugins/rdp-server/renderer/
  - src/components/servers/ModuleServerSettings.tsx
  - src/components/servers/CommonSettings.tsx
  - src/components/servers/ServerRow.tsx
  - src/components/servers/fields.tsx
  - src/components/servers/RdpServerApprovalBridge.tsx
  - src-tauri/src/servers/rdp.rs
  - src-tauri/src/servers/rdp_config.rs
  - src-tauri/src/plugin/migration_rdp_server.rs
  - src-tauri/crates/taomni-rdp-server-engine/src/
  - src-tauri/crates/taomni-server-process/src/system_rdp.rs
  - src-tauri/plugins/rdp-server/module.json
  - src-tauri/plugins/rdp-server/src/
  - src-tauri/src/bin/rdp-probe/
  - src-tauri/vendor/ironrdp-server/
  - src-tauri/vendor/ironrdp-acceptor/
  - src-tauri/vendor/ironrdp-bulk/
controls:
  - id: server-field-port
    selector: '[data-testid="server-field-port"]'
    kind: interactive
    optional: true
  - id: server-field-bind-address
    selector: '[data-testid="server-field-bind-address"]'
    kind: interactive
    optional: true
  - id: server-field-auto-stop
    selector: '[data-testid="server-field-auto-stop"]'
    kind: interactive
    optional: true
  - id: server-field-auto-stop-seconds
    selector: '[data-testid="server-field-auto-stop-seconds"]'
    kind: interactive
    optional: true
  - id: server-field-start-on-launch
    selector: '[data-testid="server-field-start-on-launch"]'
    kind: interactive
    optional: true
  - id: server-row-rdp-start
    selector: '[data-testid="server-row-rdp-start"]'
    kind: interactive
    optional: true
  - id: server-row-rdp-stop
    selector: '[data-testid="server-row-rdp-stop"]'
    kind: interactive
    optional: true
  - id: rdp-field-username
    selector: '[data-testid="rdp-field-username"]'
    kind: interactive
    optional: true
  - id: rdp-field-password
    selector: '[data-testid="rdp-field-password"]'
    kind: interactive
    optional: true
  - id: rdp-field-domain
    selector: '[data-testid="rdp-field-domain"]'
    kind: interactive
    optional: true
  - id: rdp-field-view-only
    selector: '[data-testid="rdp-field-view-only"]'
    kind: interactive
    optional: true
  - id: rdp-field-control-approval
    selector: '[data-testid="rdp-field-control-approval"]'
    kind: interactive
    optional: true
  - id: rdp-field-public-bind
    selector: '[data-testid="rdp-field-public-bind"]'
    kind: interactive
    optional: true
  - id: rdp-field-display
    selector: '[data-testid="rdp-field-display"]'
    kind: interactive
    optional: true
  # Windows built-in Remote Desktop card (design §4.1); absent off Windows.
  - id: rdp-system-card
    selector: '[data-testid="rdp-system-card"]'
    kind: display
    optional: true
  - id: rdp-system-message
    selector: '[data-testid="rdp-system-message"]'
    kind: display
    optional: true
  - id: rdp-system-open-settings
    selector: '[data-testid="rdp-system-open-settings"]'
    kind: interactive
    optional: true
  - id: rdp-system-refresh
    selector: '[data-testid="rdp-system-refresh"]'
    kind: interactive
    optional: true
  - id: rdp-system-choice
    selector: '[data-testid="rdp-system-choice"]'
    kind: display
    optional: true
  - id: rdp-system-choice-reset
    selector: '[data-testid="rdp-system-choice-reset"]'
    kind: interactive
    optional: true
  - id: rdp-field-clipboard-to-client
    selector: '[data-testid="rdp-field-clipboard-to-client"]'
    kind: interactive
    optional: true
  - id: rdp-field-clipboard-to-server
    selector: '[data-testid="rdp-field-clipboard-to-server"]'
    kind: interactive
    optional: true
  - id: rdp-field-clipboard-file-max-mb
    selector: '[data-testid="rdp-field-clipboard-file-max-mb"]'
    kind: interactive
    optional: true
  - id: rdp-field-audio-playback
    selector: '[data-testid="rdp-field-audio-playback"]'
    kind: interactive
    optional: true
  - id: rdp-field-microphone
    selector: '[data-testid="rdp-field-microphone"]'
    kind: interactive
    optional: true
  - id: rdp-field-microphone-device
    selector: '[data-testid="rdp-field-microphone-device"]'
    kind: interactive
    optional: true
-->

- 设计：[`docs-feature/rdp-server-parity-design.md`](../docs-feature/rdp-server-parity-design.md)（AC-01~AC-20、TASK-01~12、V-01~V-21）
- 本地服务器窗口 RDP 行：通用字段（端口/绑定地址/自动停止/随应用启动）+ RDP 字段（用户名/密码（vault）/域/仅查看/本机确认控制/公网绑定/显示器）；行 `data-status` 反映 stopped/starting/running/error
- Native 用例经 `open_route: '?servers=main'` 在主窗口打开同一组件树，通过 `rdp-probe`（QA 专用探针客户端，随 QA 构建产出）做协议级判定与性能测量，`rdp_target.py`（Tk）提供宿主可见目标，`host_clipboard` 用系统工具判定宿主剪贴板
- 剪贴板按方向分级（off/text/rich/all，默认 all）：文本、CF_HTML、CF_DIB/CF_DIBV5 图片、文件（FileGroupDescriptorW + FileContents，暂存目录 + 上限 MB）；两方向都 off 时不提供 CLIPRDR 通道
- `TC-RDPJ-02-joint-clipboard-no-echo` 保留联合客户端/服务端 Unicode 文本与无回环校验；`TC-RDPJ-03-deferred-clipboard-publication` 在 macOS 真实 AppKit 中分离类型声明与数据发布（间隔至少 1.2 秒、同一 changeCount），校验迟到文本不会丢失，公告不超过两次、六秒无回环并正常停止。空快照每秒复核一次；非空稳定快照保持廉价变更标记检查。
- CI：`rdp_server_required` → capability `rdp`；`system_rdp_running`（Windows 系统远程桌面运行中）→ `rdp`；`release_build_required`（性能用例）→ `release`（该条目改用 release QA 构建）；音频/TermService 基线/xrdp 参考服务器分别为 `audio`/`rdp-baseline`/`xrdp`
- Windows：NAT-01/PERF-01 三端运行，Windows 上经 `platform_choice` 在系统远程桌面提示中选 Taomni；系统远程桌面分支由 TC-RDPS-NAT-06 覆盖，TermService 基线由 TC-RDPS-PERF-02 测量
- TC-MODULES-065 核对签名表单的 SHA-256，再验证旧 RDP 设置、Vault 凭据、原生图像、远程输入、设置与 TLS 备份，以及停用后的监听和写租约回收。macOS 保存宿主签名和 Gatekeeper 原始结果。TC-RDPS-UI-03 覆盖 Browser 模块表单中的凭据引用、剪贴板级别与音频设置。
- 声音（RDPSND 播放）：服务器回采本机默认输出（Windows WASAPI loopback、Linux PipeWire sink monitor），按客户端格式重采样为 PCM 下发；macOS 13+ 用 ScreenCaptureKit 系统音频（排除 Taomni 自身声音）；TC-RDPS-NAT-04 在宿主播放单音、由探针经 RDPSND 接收并判定频率。CI `audio`：Linux 为 PipeWire null sink，Windows 为 VB-CABLE，macOS 为 BlackHole 虚拟设备

---

## 23. 数据库客户端 — SQL（MySQL / PostgreSQL / PanWeiDB / Oracle / SQLServer / StarRocks / ClickHouse / Presto）

### 23.1 SQL 客户端 `DbClientTab` ✅

<!-- feature
id: F-DB-1
status: done
area: database/sql
components: [DbClientTab, SchemaTree, SqlEditorPanel, QueryResultGrid, SessionEditor]
files:
  - src/components/database/grid/useGridSearch.ts
  - src/components/database/grid/GridSearchBar.tsx
  - src/components/database/DbClientTab.tsx
  - src/components/database/SchemaTree.tsx
  - src/components/database/SqlEditorPanel.tsx
  - src/components/database/QueryResultGrid.tsx
  - src/components/database/formatSql.ts
  - src/lib/sqlStatements.ts
  - src/lib/queryRegistry.ts
  - src/lib/dbMetadataCache.ts
  - src/lib/sqlEditorDialect.ts
  - src/lib/sqlLocalRelations.ts
  - src/lib/sqlMetadataCompletions.ts
  - src/lib/sqlQueryScope.ts
  - src/lib/databaseTabLimit.ts
  - src/lib/ipc.ts
  - src-tauri/src/database/mod.rs
  - src-tauri/src/database/sql.rs
  - src-tauri/src/database/oracle.rs
  - src-tauri/src/database/panwei.rs
  - src-tauri/src/database/history.rs
  - src/components/session/SessionEditor.tsx
controls:
  - id: query-result-current-match
    selector: '[data-search-current="true"]'
    kind: display
    optional: true
  - id: query-result-grid-scroll
    selector: '[data-testid="query-result-grid-scroll"]'
    kind: interactive
    optional: true
  - id: query-result-search
    selector: '[data-testid="query-result-search"]'
    kind: display
    optional: true
  - id: query-result-search-input
    selector: 'input[aria-label="Search result set"]'
    kind: interactive
    optional: true
  - id: query-result-search-next
    selector: '[data-testid="query-result-search-next"]'
    kind: interactive
    optional: true
  - id: query-result-search-previous
    selector: '[data-testid="query-result-search-previous"]'
    kind: interactive
    optional: true
  - id: query-result-search-count
    selector: '[data-testid="query-result-search-count"]'
    kind: display
    optional: true
  # SQL DB session form body inside SessionEditor (proto + section TAB selectors are
  # owned by F6.3). These mount in browser mode and are the smoke-testable surface;
  # the live tab below only mounts on a successful desktop connection.
  - id: database-section
    selector: '[data-testid="session-database-section"]'
    kind: display
    optional: true       # only when a DB proto is selected
  - id: database-settings
    selector: '[data-testid="database-settings"]'
    kind: display
    optional: true
  - id: db-username
    selector: 'input[aria-label="Database username"]'
    kind: interactive
    optional: true
  - id: db-password
    selector: 'input[aria-label="Database password"]'
    kind: interactive
    optional: true
  - id: db-name
    selector: 'input[aria-label="Database name"]'
    kind: interactive
    optional: true       # hidden for Redis; present for MySQL/PostgreSQL/PanWeiDB/Oracle/SQLServer/StarRocks/ClickHouse/Presto
  - id: db-save-in-vault
    selector: '[data-testid="db-save-in-vault"]'
    kind: interactive
    optional: true       # only when the vault is initialized
  # Opened tab — these only mount inside an open SQL DB tab (live desktop connection).
  - id: schema-tree
    selector: '[data-testid="schema-tree"]'
    kind: display
    optional: true       # only inside an open SQL DB tab
  - id: sql-editor
    selector: '[data-testid="sql-editor"]'
    kind: display
    optional: true
  - id: sql-completion-status
    selector: '[data-testid="sql-completion-status"]'
    kind: display
    optional: true       # transient loading/truncation/error feedback inside a live SQL tab
  - id: query-result-grid
    selector: '[data-testid="query-result-grid"]'
    kind: display
    optional: true
  - id: query-result-row-1
    selector: '[data-testid="query-result-grid"] button[title="Row 1"]'
    kind: interactive
    optional: true       # row-number button selects the first clean row
  - id: query-result-delete-row
    selector: '[data-testid="query-result-grid"] button[aria-label="Delete row"]'
    kind: interactive
    optional: true
  - id: query-result-submit-edits
    selector: '[data-testid="query-result-grid"] button[aria-label="Submit grid edits"]'
    kind: interactive
    optional: true       # DB-EDIT-001: confirmation lists the SQL and a no-primary-key warning
  - id: query-result-row
    selector: '[data-testid="query-result-row"]'
    kind: display
    optional: true       # one per rendered table-view row, in display order
  - id: query-result-sort-header
    selector: '[data-testid="query-result-sort-header"]'
    kind: interactive
    optional: true       # DB-GRID-001: column header sort (asc → desc → none); data-column, data-sort
  - id: query-result-row-count
    selector: '[data-testid="query-result-row-count"]'
    kind: display
    optional: true       # DB-GRID-001: rows/columns, or shown [total]/columns with data-filtered="true"
  - id: query-result-filter-toggle
    selector: '[data-testid="query-result-grid"] button[aria-label="Filter rows"]'
    kind: interactive
    optional: true
  - id: query-result-filter-input
    selector: '[data-testid="query-result-grid"] input[placeholder="Filter rows"]'
    kind: interactive
    optional: true       # client-side cross-column substring filter
  - id: query-result-generated-sql
    selector: '[data-testid="query-result-generated-sql"]'
    kind: display
    optional: true       # only after result-grid filter/sort produces a derived SQL
  - id: query-result-generated-sql-copy
    selector: '[data-testid="query-result-generated-sql-copy"]'
    kind: interactive
    optional: true
  - id: query-result-generated-sql-query
    selector: '[data-testid="query-result-generated-sql-query"]'
    kind: interactive
    optional: true       # applies local result-grid filters/sort to SQL and refreshes the current sheet
  - id: query-result-generated-sql-sync
    selector: '[data-testid="query-result-generated-sql-sync"]'
    kind: interactive
    optional: true       # creates/reuses a Generated SQL query panel as a draft/fallback
  - id: query-history-panel
    selector: '[data-testid="db-query-history-panel"]'
    kind: display
    optional: true       # opened from History toolbar button inside a live SQL tab
  - id: query-history-refresh
    selector: '[data-testid="db-query-history-refresh"]'
    kind: interactive
    optional: true
  - id: query-history-toggle
    selector: '[data-testid="db-query-history-toggle"]'
    kind: interactive
    optional: true       # toolbar History button inside an open SQL DB tab
  - id: query-history-clear
    selector: '[data-testid="db-query-history-clear"]'
    kind: interactive
    optional: true
  - id: query-history-entry
    selector: '[data-testid="db-query-history-entry"]'
    kind: display
    optional: true
  - id: query-history-run
    selector: '[data-testid="db-query-history-run"]'
    kind: interactive
    optional: true
  - id: query-history-select
    selector: '[data-testid="db-query-history-select"]'
    kind: interactive
    optional: true
  - id: query-history-open-tab
    selector: '[data-testid="db-query-history-open-tab"]'
    kind: interactive
    optional: true
  - id: query-history-json
    selector: '[data-testid="db-query-history-json"]'
    kind: interactive
    optional: true
  - id: query-history-ask-ai
    selector: '[data-testid="db-query-history-ask-ai"]'
    kind: interactive
    optional: true
  - id: query-history-delete
    selector: '[data-testid="db-query-history-delete"]'
    kind: interactive
    optional: true
  - id: query-tab
    selector: '[data-testid="db-query-tab"]'
    kind: interactive
    optional: true       # inner query panel tab inside an open SQL DB tab
  - id: query-tab-input
    selector: '[data-testid="db-query-tab-input"]'
    kind: interactive
    optional: true       # inline rename editor opened by double-click or context menu
  - id: query-context-rename
    selector: '[data-testid="db-context-rename-tab"]'
    kind: interactive
    optional: true       # first item of the query tab context menu
  - id: query-history-entry-name
    selector: '[data-testid="db-query-history-entry-name"]'
    kind: display
    optional: true       # only for history entries whose panel has a custom name
  - id: current-statement-panel
    selector: '[data-testid="db-current-statement-panel"]'
    kind: display
    optional: true       # opened from Current statement toolbar button inside a live SQL tab
  - id: current-statement-run
    selector: '[data-testid="db-current-statement-run"]'
    kind: interactive
    optional: true
  - id: current-statement-select
    selector: '[data-testid="db-current-statement-select"]'
    kind: interactive
    optional: true
  - id: current-statement-open-tab
    selector: '[data-testid="db-current-statement-open-tab"]'
    kind: interactive
    optional: true
  - id: current-statement-json
    selector: '[data-testid="db-current-statement-json"]'
    kind: interactive
    optional: true
  - id: current-statement-ask-ai
    selector: '[data-testid="db-current-statement-ask-ai"]'
    kind: interactive
    optional: true
  - id: query-cell-value-dialog
    selector: '[data-testid="query-cell-value-dialog"]'
    kind: display
    optional: true       # opened from a live query result cell via Ctrl+Enter/context menu
  - id: query-cell-value-text
    selector: '[data-testid="query-cell-value-text"]'
    kind: display
    optional: true
  - id: query-cell-value-copy
    selector: '[data-testid="query-cell-value-copy"]'
    kind: interactive
    optional: true
  - id: query-cell-value-wrap
    selector: '[data-testid="query-cell-value-wrap"]'
    kind: interactive
    optional: true
  - id: schema-select
    selector: 'select[aria-label="Schema"]'
    kind: interactive
    optional: true       # only when the connection exposes >0 schemas
  - id: schema-drawer-handle
    selector: '[data-testid="db-schema-drawer-handle"]'
    kind: interactive
    optional: true
  - id: schema-tree-filter
    selector: '[data-testid="schema-tree-filter"]'
    kind: interactive
    optional: true       # object filter input inside an open SQL DB tab
  - id: schema-tree-object
    selector: '[data-testid="schema-tree-object"]'
    kind: interactive
    optional: true       # repeated per object row; derive with data-schema/data-object-name
  - id: db-detail-panel
    selector: '[data-testid="db-table-detail-panel"]'
    kind: display
    optional: true
  - id: db-detail-summary
    selector: '[data-testid="db-detail-summary"]'
    kind: display
    optional: true
  - id: db-detail-ddl
    selector: '[data-testid="db-detail-ddl"]'
    kind: display
    optional: true
  - id: db-detail-tab-data
    selector: '[data-testid="db-detail-tab-data"]'
    kind: interactive
    optional: true
  - id: db-detail-tab-diagram
    selector: '[data-testid="db-detail-tab-diagram"]'
    kind: interactive
    optional: true
  - id: db-detail-data-filter
    selector: '[data-testid="db-detail-data-filter"]'
    kind: interactive
    optional: true
  - id: db-detail-data-grid
    selector: '[data-testid="db-detail-data-grid"]'
    kind: display
    optional: true
  - id: db-detail-diagram
    selector: '[data-testid="db-detail-diagram"]'
    kind: display
    optional: true
  - id: context-menu-open-table-details
    selector: '[data-testid="context-menu-item-open-table-details"]'
    kind: interactive
    optional: true
  - id: query-library-tab
    selector: '[data-testid="db-query-library-tab"]'
    kind: interactive
    optional: true       # opened SQL tab, including connection-error mode
  - id: save-query
    selector: '[data-testid="db-save-query"]'
    kind: interactive
    optional: true
  - id: tab-limit
    selector: '[data-testid="db-tab-limit"]'
    kind: interactive
    optional: true       # only inside an open SQL DB tab
  - id: run-current-statement
    selector: '[data-testid="db-run-current-statement"]'
    kind: interactive
    optional: true       # toolbar Run current statement button inside a live SQL tab
  - id: connection-error-banner
    selector: '[data-testid="db-connection-error-banner"]'
    kind: display
    optional: true       # connection failed; editor and Query Library remain mounted
  # DB parity batch 1 (docs-feature/db-client-parity/batch1-plan.md).
  - id: run-all
    selector: '[data-testid="db-run-all"]'
    kind: interactive
    optional: true       # toolbar Run (all statements / selection) inside a SQL tab
  - id: explain-current
    selector: '[data-testid="db-explain-current"]'
    kind: interactive
    optional: true       # DB-EXEC-004: EXPLAIN the statement at the cursor
  - id: result-log-tab
    selector: '[data-testid="result-log-tab"]'
    kind: interactive
    optional: true       # DB-EXEC-001: appears after the first run in a query panel
  - id: execution-log
    selector: '[data-testid="db-execution-log"]'
    kind: display
    optional: true       # DB-EXEC-001: per-statement status table with run summary
  - id: execution-log-run
    selector: '[data-testid="db-execution-log-run"]'
    kind: display
    optional: true       # one group per Run click, newest first
  - id: execution-log-entry
    selector: '[data-testid="db-execution-log-entry"]'
    kind: display
    optional: true       # one row per statement; data-status = success/failed/cancelled/skipped/not-run
  - id: execution-log-summary
    selector: '[data-testid="db-execution-log-summary"]'
    kind: display
    optional: true
  - id: execution-log-message
    selector: '[data-testid="db-execution-log-message"]'
    kind: display
    optional: true       # server/driver errors and successful statement feedback
  - id: result-sheet-tab
    selector: '[data-testid="result-sheet-tab"]'
    kind: interactive
    optional: true       # one tab per executed statement with a result sheet
  - id: tx-mode
    selector: '[data-testid="db-tx-mode"]'
    kind: interactive
    optional: true       # DB-TX-001: Auto / Manual commit toggle (MySQL / PostgreSQL only); data-mode = auto|manual
  - id: tx-commit
    selector: '[data-testid="db-tx-commit"]'
    kind: interactive
    optional: true       # Manual mode only
  - id: tx-rollback
    selector: '[data-testid="db-tx-rollback"]'
    kind: interactive
    optional: true       # Manual mode only
  - id: tx-pending
    selector: '[data-testid="db-tx-pending"]'
    kind: display
    optional: true       # "Pending: N" statements since the last commit / rollback
  # Shared tab actions — chat / detach.
  - id: chat-toggle
    selector: '[data-testid="db-chat-toggle"]'
    kind: interactive
    optional: true
  - id: detach
    selector: '[data-testid="db-detach"]'
    kind: interactive
    optional: true       # destructive in browser mode — click LAST (see F-Detach-1)
  # NB: detached-reattach / detached-os-fullscreen testids are owned by F-Detach-1;
  # DbClientTab hosts them inside a detached window but does not re-declare them here
  # (duplicate-selector lint). The SQL editor toolbar buttons (Run/Selection/Cancel/
  # Format/History/Save) use title= only — no stable testid yet; promote when covered.
-->

- DB 会话（MySQL/PostgreSQL/PanWeiDB/Oracle/SQLServer/StarRocks/ClickHouse/Presto）经 `SessionEditor` 创建（proto 选择器 + database section 由 F6.3 拥有），打开后 `MainLayout.openDbTab` 挂载 `DbClientTab`（`type:"database"`），与 SFTP/VNC 一样常驻挂载以便查询跨标签存活
- 左侧 `SchemaTree`：懒加载 schema→table→column/index 展开（`db-schema-drawer-handle` 抽屉折叠）；双击对象行向编辑器插入带库/schema 限定的引用（Presto 含 catalog），右键菜单提供限定 SELECT/DML；右侧查询工作区为多 query 面板的 tab 布局，`Tab limit` 同时限制每个 session 的 query tabs 和每个 query 的 result tabs（默认 50）；每个 query 面板支持双击标题或右键菜单首项 `Rename tab` 进入内联重命名（Enter/失焦提交、Esc 取消、空白清除），自定义名随查询工作区持久化到 `sql_query_workspace_tabs.display_name`，显示优先级为自定义名 > `.sql` 文件名 > 已保存查询名 > `Query N`；History 条目展示执行时所属面板的名称（`sql_history.panel_id/tab_name`），重命名后同一面板既有条目回溯更新
- `SqlEditorPanel` 封装 CodeMirror 6：按引擎选 dialect，提供语法上下文感知的本地 CTE/函数补全与有界、可缓存的远端元数据补全，覆盖表/列、读取光标后 `FROM/JOIN` 的 `SELECT` 字段补全、通配符展开、`INSERT` 列和外键优先的 `JOIN ON`；补全触发键、输入自动弹出及 Tab/Enter 接受行为可在全局设置中修改，运行中的主/分离窗口会动态重配 keymap；加载、截断与错误会通过 `sql-completion-status` 反馈
- SQL 历史持久化到 SQLite `sql_history`，按 workspace/session + engine 查询；History 面板支持 Run / Select / +Tab / JSON / Ask AI / Refresh / Clear / Delete；当前 editor 语句面板用 cursor/selection 定位多 SQL 文档中的单条语句，并提供同一套 Run / Select / +Tab / JSON / Ask AI 交互
- `QueryResultGrid` 为手写虚拟化网格（行高 24 + overscan）：NULL 徽标、数值右对齐、排序、CSV/单元格复制、完整值查看（Ctrl+Enter / 右键菜单，保留长文本和换行）、列显隐、聚合统计、行筛选、Table/List/Chart 视图、增删改行 + 提交/撤销；过滤/排序先本地生效，显式 `Query` 后优先把 `WHERE` / `ORDER BY` 原位写回仍匹配的来源语句并刷新当前 result sheet，复杂 SQL fallback 为包裹源 SQL 的 derived SQL，`Sync` 可创建/复用 `Generated SQL` query 面板作为草稿
- 查询工作区跨会话持久化（`queryRegistry` + `ef0b686`），结果可经 Export Grid 对话框导出
- 顶部共享 `TabActions`：Chat 入口 / 分离到独立窗口（`db-detach`，分离/重挂载行为属 F-Detach-1）
- **e2e 测试限制**：实际查询需活的 MySQL/PostgreSQL/PanWeiDB/Oracle/SQLServer/StarRocks/ClickHouse/Presto fixture，浏览器冒烟无法连接；smoke 只覆盖「SessionEditor 选 DB proto → 填 host/port → 保存 → 打开标签 → schema-tree / sql-editor / query-result-grid 挂载」的路由路径（参照 TC-111 RDP scaffold 模式），真实查询/编辑留待配置 DB fixture 的手动/native 回归

---

## 24. 数据库客户端 — Redis

### 24.1 Redis 客户端 `RedisClientTab` ✅

<!-- feature
id: F-DB-2
status: done
area: database/redis
components: [RedisClientTab, RedisKeyBrowser, RedisValuePanel, RedisCli, RedisNewKeyDialog]
files:
  - src/components/database/RedisClientTab.tsx
  - src/components/database/RedisKeyBrowser.tsx
  - src/components/database/RedisValuePanel.tsx
  - src/components/database/RedisCli.tsx
  - src/components/database/RedisNewKeyDialog.tsx
  - src/components/session/SessionEditor.tsx
controls:
  # Redis session form body inside SessionEditor (proto + section TAB owned by F6.3;
  # the shared database-settings / session-database-section containers are declared
  # by F-DB-1). These Redis-specific fields mount in browser mode and are the
  # smoke-testable surface. The form's DB-index INPUT is distinct from the tab's
  # DB-index SELECT below (input[...] vs select[...]), so both can be declared.
  - id: form-db-index
    selector: 'input[aria-label="Redis DB index"]'
    kind: interactive
    optional: true       # only when Redis proto selected in SessionEditor
  - id: form-key-prefix
    selector: 'input[aria-label="Redis key prefix"]'
    kind: interactive
    optional: true
  # Opened tab — only mount inside an open Redis tab (live desktop connection).
  - id: db-index
    selector: 'select[aria-label="Redis DB index"]'
    kind: interactive
    optional: true       # only inside an open Redis tab
  - id: key-browser
    selector: '[data-testid="redis-key-browser"]'
    kind: display
    optional: true
  - id: key-pattern
    selector: 'input[aria-label="Key pattern"]'
    kind: interactive
    optional: true
  - id: cli
    selector: '[data-testid="redis-cli"]'
    kind: display
    optional: true
  - id: cli-command
    selector: 'input[aria-label="Redis command"]'
    kind: interactive
    optional: true
  - id: explain-current
    selector: '[data-testid="redis-explain-current"]'
    kind: interactive
    optional: true
  - id: explain-line
    selector: '[data-testid="redis-explain-line"]'
    kind: interactive
    optional: true
  - id: ai-answer-language-toggle
    selector: '[data-testid="redis-ai-answer-language-toggle"]'
    kind: interactive
    optional: true
  - id: ai-answer-language-option-inherit
    selector: '[data-testid="redis-ai-answer-language-option-inherit"]'
    kind: interactive
    optional: true
  - id: ai-answer-language-option-auto
    selector: '[data-testid="redis-ai-answer-language-option-auto"]'
    kind: interactive
    optional: true
  - id: ai-answer-language-option-zh-cn
    selector: '[data-testid="redis-ai-answer-language-option-zh-CN"]'
    kind: interactive
    optional: true
  - id: ai-answer-language-option-en
    selector: '[data-testid="redis-ai-answer-language-option-en"]'
    kind: interactive
    optional: true
  - id: context-ai-explain-syntax
    selector: '[data-testid="redis-context-ai-explain-syntax"]'
    kind: interactive
    optional: true
  - id: context-ai-answer-language
    selector: '[data-testid="redis-context-ai-answer-language"]'
    kind: interactive
    optional: true
  - id: context-ai-answer-language-inherit
    selector: '[data-testid="redis-context-ai-answer-language-inherit"]'
    kind: interactive
    optional: true
  - id: context-ai-answer-language-auto
    selector: '[data-testid="redis-context-ai-answer-language-auto"]'
    kind: interactive
    optional: true
  - id: context-ai-answer-language-zh-cn
    selector: '[data-testid="redis-context-ai-answer-language-zh-CN"]'
    kind: interactive
    optional: true
  - id: context-ai-answer-language-en
    selector: '[data-testid="redis-context-ai-answer-language-en"]'
    kind: interactive
    optional: true
  - id: query-library-tab
    selector: '[data-testid="redis-query-library-tab"]'
    kind: interactive
    optional: true
  - id: save-query
    selector: '[data-testid="redis-save-query"]'
    kind: interactive
    optional: true
  - id: connection-error-banner
    selector: '[data-testid="redis-connection-error-banner"]'
    kind: display
    optional: true
  # RedisNewKeyDialog fields (aria-label only — modal opened by the key browser "Add" button).
  - id: new-key-name
    selector: 'input[aria-label="Key name"]'
    kind: interactive
    optional: true       # only after Add-key dialog opens
  - id: new-key-type
    selector: 'select[aria-label="Key type"]'
    kind: interactive
    optional: true
  - id: new-key-value
    selector: 'input[aria-label="Initial value"]'
    kind: interactive
    optional: true
-->

- Redis 会话经 `SessionEditor`（`session-proto-redis` 由 F6.3 拥有）创建，打开后挂载 `RedisClientTab`（`type:"redis"`），常驻挂载
- 左侧 `RedisKeyBrowser`：SCAN 游标分页（Load more…）、`:`-前缀文件夹树、类型徽标、TTL pill（每 10s 自动刷新），顶部 `Key pattern` glob 输入 + Scan，下方 Add/Delete/TTL 操作
- 右侧 `RedisValuePanel`：按 key 类型分别渲染 String/Hash/List/Set/ZSet/Stream 编辑器 + 元数据栏
- 底部可折叠 `RedisCli`：命令历史、Tab 补全、Monitor 开关（轮询 `INFO commandstats`）；输入区和历史输出行右键可 Ask AI 解释当前命令及返回值，工具栏/右键菜单可为当前 Redis Tab 独立选择 AI 回答语言；DB-index 切换（`Redis DB index`）发 `SELECT n`
- `RedisNewKeyDialog` 模态：Key name / type / 初始值 / TTL 等字段（均 aria-label）
- **e2e 测试限制**：实际 key 操作需活的 Redis fixture，浏览器冒烟无法连接；smoke 只覆盖「SessionEditor 选 Redis proto → 保存 → 打开标签 → redis-key-browser / redis-cli 挂载」的路由路径，真实 SCAN/读写留待配置 Redis fixture 的手动/native 回归

### 24.2 HBase Shell 客户端 ✅

<!-- feature
id: F-DB-3
status: done
area: database/hbase
components: [HBaseShellTab, HBaseSchemaTree]
files:
  - src/components/database/HBaseShellTab.tsx
  - src/components/database/HBaseSchemaTree.tsx
  - src/lib/hbaseCommands.ts
  - src/lib/hbaseCompletions.ts
  - src/lib/hbaseStatements.ts
  - src/lib/databaseTabLimit.ts
controls:
  - id: connection-mode
    selector: '[data-testid="hbase-connection-mode"]'
    kind: interactive
    optional: true
  - id: site-path
    selector: 'input[aria-label="HBase site config file path"]'
    kind: interactive
    optional: true
  - id: connection-quorum
    selector: 'input[aria-label="HBase ZooKeeper quorum"]'
    kind: interactive
    optional: true
  - id: analyze-site
    selector: '[data-testid="hbase-settings"] button[title="Read hbase-site.xml and populate the connection fields"]'
    kind: interactive
    optional: true
  - id: site-analysis-error
    selector: '[data-testid="hbase-settings"] [role="alert"]'
    kind: display
    optional: true
  - id: remote-host
    selector: 'input[aria-label="Remote host"]'
    kind: interactive
    optional: true
  - id: namespace
    selector: 'input[aria-label="HBase namespace"]'
    kind: interactive
    optional: true
  - id: schema-tree
    selector: '[data-testid="hbase-schema-tree"]'
    kind: display
    optional: true
  - id: schema-filter
    selector: '[data-testid="hbase-schema-tree-filter"]'
    kind: interactive
    optional: true
  - id: query-library-tab
    selector: '[data-testid="hbase-query-library-tab"]'
    kind: interactive
    optional: true
  - id: save-query
    selector: '[data-testid="hbase-save-query"]'
    kind: interactive
    optional: true
  - id: tab-limit
    selector: '[data-testid="hbase-tab-limit"]'
    kind: interactive
    optional: true
  - id: run-current
    selector: '[data-testid="hbase-run-current-statement"]'
    kind: interactive
    optional: true
  - id: help-dialog
    selector: '[data-testid="hbase-help-dialog"]'
    kind: display
    optional: true
  - id: sidebar-drawer
    selector: '[data-testid="hbase-sidebar-drawer-handle"]'
    kind: interactive
    optional: true
  - id: connection-error-banner
    selector: '[data-testid="hbase-connection-error-banner"]'
    kind: display
    optional: true
-->

- HBase REST/native/thrift 会话使用同一多面板 shell 工作区、命令补全、写操作确认与结果表格；`Tab limit` 同时限制每个 session 的 query tabs 和每个 query 的 result tabs（默认 50）；连接失败时工作区和 Query Library 继续可用。
- Query Library 以稳定 HBase session id + namespace 过滤命令，打开后仍通过原 HBase statement runner 执行并参与退出 flush。

### 24.3 数据库 Query Library 与草稿持久化 ✅

<!-- feature
id: F-DB-4
status: done
area: database/queries
components: [QueryLibraryPanel]
files:
  - src/components/database/QueryLibraryPanel.tsx
  - src-tauri/src/database/query_workspace.rs
  - src-tauri/src/database/saved_queries.rs
  - src/lib/ipc.ts
  - src/stubs/tauri-core.ts
controls:
  - id: panel
    selector: '[data-testid="query-library-panel"]'
    kind: display
    optional: true
  - id: search
    selector: '[data-testid="query-library-search"]'
    kind: interactive
    optional: true
  - id: create
    selector: '[data-testid="query-library-create"]'
    kind: interactive
    optional: true
  - id: current-namespace
    selector: '[data-testid="query-library-current-namespace"]'
    kind: interactive
    optional: true
  - id: all-namespaces
    selector: '[data-testid="query-library-all-namespaces"]'
    kind: interactive
    optional: true
  - id: show-archived
    selector: '[data-testid="query-library-show-archived"]'
    kind: interactive
    optional: true
  - id: dialog
    selector: '[data-testid="query-library-dialog"]'
    kind: display
    optional: true
  - id: name
    selector: '[data-testid="query-library-name"]'
    kind: interactive
    optional: true
  - id: scope
    selector: '[data-testid="query-library-scope"]'
    kind: interactive
    optional: true
  - id: content
    selector: '[data-testid="query-library-content"]'
    kind: interactive
    optional: true
  - id: save
    selector: '[data-testid="query-library-save"]'
    kind: interactive
    optional: true
  - id: saved-query
    selector: '[data-testid^="saved-query-"]'
    kind: display
    optional: true
-->

- 匿名 SQL 草稿与 tab 顺序写入 SQLite workspace；已命名 Query 支持 connection/engine scope、catalog/database/schema namespace、搜索/标签、revision 冲突、归档与旧 Bookmark 幂等迁移。
- SQL、Redis 与 HBase 共用 Query Library。已保存 Query 与打开的编辑器保持 `savedQueryId` 链接，变更 debounce 落盘，关闭 tab/退出应用时 flush 最后一版。

## 15. Tao Notes 与 Tao Hub

### 15.1 Tao Notes（便签 / 备忘 / 任务）与统一 Tao Ribbon ✅

`TC-NOTES-008` 除 caret/link 回归外，覆盖 Notes Workspace 在应用亮色/暗色主题下的跨行正反向选区、末行选区矩形与 active-line 遮挡、全选、替换/undo；高亮像素由对应截图人工审阅，不以 CSS 几何断言冒充视觉通过。

<!-- feature
id: F-TAO-1
status: done
area: notes
components: [NotesPanel, NotesList, NoteEditor, NoteFilters, NoteThemeSettings, FloatingNotesPanel, TaoAlertInbox, TaoAlertPoller]
files:
  - src-tauri/src/notes/db.rs
  - src-tauri/src/notes/commands.rs
  - src/lib/notes.ts
  - src/stores/notesStore.ts
  - src/stores/taoHubStore.ts
  - src/stores/taoAlertStore.ts
  - src/lib/tao/ribbonPlacement.ts
  - src/lib/tao/taoAlerts.ts
  - src/lib/notes/notesTheme.ts
  - src/lib/chat/chatDock.ts
  - src/components/notes/NotesPanel.tsx
  - src/components/notes/NotesList.tsx
  - src/components/notes/NoteEditor.tsx
  - src/components/notes/NoteFilters.tsx
  - src/components/notes/NoteThemeSettings.tsx
  - src/components/notes/FloatingNotesPanel.tsx
  - src/components/tao/TaoAlertInbox.tsx
  - src/components/tao/TaoAlertPoller.tsx
  - src/components/notes/NoteTextField.tsx
  - src/components/notes/NoteContentStatus.tsx
  - src/components/notes/NotesWorkspace.tsx
  - src/components/notes/NotesWorkspaceDocument.tsx
  - src/components/notes/NotesWorkspaceSidebar.tsx
  - src/components/notes/useNotesContentSync.ts
  - src/components/notes/useNotesWorkspaceCommands.ts
  - src/lib/notes/notesChanges.ts
  - src/lib/notes/notesWorkspaceNavigation.ts
  - src/stores/notesContentStore.ts
  - src/stores/notesContentRecovery.ts
  - src/stores/workspaceNotes.ts
  - src-tauri/src/notes/db/content.rs
  - src-tauri/src/notes/db/metadata.rs
  - src/lib/notes/noteFilters.ts
  - src/stores/notesTaskStore.ts
  - src/stores/notesWorkspaceViewStore.ts
  - src/components/notes/useNoteTask.ts
  - src/components/notes/NoteTaskActions.tsx
  - src/components/notes/NoteTaskDetails.tsx
  - src/components/notes/NoteTaskSteps.tsx
controls:
  - id: tao-hub-tab-chat
    selector: '[data-testid="tao-hub-tab-chat"]'
    kind: interactive
    optional: true
  - id: tao-hub-tab-notes
    selector: '[data-testid="tao-hub-tab-notes"]'
    kind: interactive
    optional: true
  - id: tao-hub-tab-notifications
    selector: '[data-testid="tao-hub-tab-notifications"]'
    kind: interactive
    optional: true
  - id: tao-alert-inbox
    selector: '[data-testid="tao-alert-inbox"]'
    kind: display
    optional: true
  - id: tao-alert-inbox-item
    selector: '[data-testid="tao-alert-inbox-item"]'
    kind: display
    optional: true
  - id: tao-alert-history-search
    selector: '[data-testid="tao-alert-history-search"]'
    kind: interactive
    optional: true
  - id: tao-alert-history-clear
    selector: '[data-testid="tao-alert-history-clear"]'
    kind: interactive
    optional: true
  - id: tao-alert-history-limit-30
    selector: '[data-testid="tao-alert-history-limit-30"]'
    kind: interactive
    optional: true
  - id: tao-alert-history-limit-300
    selector: '[data-testid="tao-alert-history-limit-300"]'
    kind: interactive
    optional: true
  - id: tao-alert-history-result
    selector: '[data-testid="tao-alert-history-result"]'
    kind: display
    optional: true       # only visible when a history search has matches
  - id: notes-panel
    selector: '[data-testid="notes-panel"]'
    kind: display
    optional: true
  - id: notes-new
    selector: '[data-testid="notes-new"]'
    kind: interactive
    optional: true
  - id: notes-search
    selector: '[data-testid="notes-search"]'
    kind: interactive
    optional: true
  - id: notes-list-item
    selector: '[data-testid="notes-list-item"]'
    kind: interactive
    optional: true
  - id: notes-list
    selector: '[data-testid="notes-list"]'
    kind: display
    optional: true
  - id: notes-toggle-complete
    selector: '[data-testid="notes-toggle-complete"]'
    kind: interactive
    optional: true
  - id: notes-filter-menu
    selector: '[data-testid="notes-filter-menu"]'
    kind: interactive
    optional: true
  - id: notes-filter-recent
    selector: '[data-testid="notes-filter-recent_incomplete"]'
    kind: interactive
    optional: true
  - id: notes-filter-completed
    selector: '[data-testid="notes-filter-completed"]'
    kind: interactive
    optional: true
  - id: note-editor
    selector: '[data-testid="note-editor"]'
    kind: display
    optional: true
  - id: note-editor-title
    selector: '[data-testid="note-editor-title"]'
    kind: interactive
    optional: true
  - id: note-editor-back
    selector: '[data-testid="note-editor-back"]'
    kind: interactive
    optional: true
  - id: notes-settings-toggle
    selector: '[data-testid="notes-settings-toggle"]'
    kind: interactive
    optional: true
  - id: note-theme-settings
    selector: '[data-testid="note-theme-settings"]'
    kind: display
    optional: true
  - id: note-theme-select
    selector: '[data-testid="note-theme-select"]'
    kind: interactive
    optional: true
  - id: note-theme-paper
    selector: '[data-testid="note-theme-paper"]'
    kind: interactive
    optional: true       # only visible while the preview dropdown is open
  - id: notes-floating-toggle
    selector: '[data-testid="notes-floating-toggle"]'
    kind: interactive
    optional: true
  - id: floating-notes-panel
    selector: '[data-testid="floating-notes-panel"]'
    kind: display
    optional: true
  - id: floating-notes-dock
    selector: '[data-testid="floating-notes-dock"]'
    kind: interactive
    optional: true
  - id: note-editor-body
    selector: '[data-testid="note-editor-body"]'
    kind: interactive
  - id: note-editor-pin
    selector: '[data-testid="note-editor-pin"]'
    kind: interactive
  - id: note-editor-preview
    selector: '[data-testid="note-editor-preview"]'
    kind: interactive
  - id: note-editor-title-link-preview
    selector: '[data-testid="note-editor-title-link-preview"]'
    kind: display
  - id: note-editor-body-link-preview
    selector: '[data-testid="note-editor-body-link-preview"]'
    kind: display
  - id: notes-open-workspace
    selector: '[data-testid="notes-open-workspace"]'
    kind: interactive
  - id: notes-workspace
    selector: '[data-testid="notes-workspace"]'
    kind: display
  - id: notes-workspace-sidebar
    selector: '[data-testid="notes-workspace-sidebar"]'
    kind: display
  - id: notes-workspace-document
    selector: '[data-testid="notes-workspace-document"]'
    kind: display
  - id: notes-workspace-new
    selector: '[data-testid="notes-workspace-new"]'
    kind: interactive
  - id: notes-workspace-refresh
    selector: '[data-testid="notes-workspace-refresh"]'
    kind: interactive
  - id: notes-workspace-search
    selector: '[data-testid="notes-workspace-search"]'
    kind: interactive
  - id: notes-workspace-search-clear
    selector: '[data-testid="notes-workspace-search-clear"]'
    kind: interactive
    optional: true
  - id: notes-workspace-note
    selector: '[data-testid="notes-workspace-note"]'
    kind: interactive
  - id: notes-workspace-title
    selector: '[data-testid="notes-workspace-title"]'
    aliases: ['[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-title"]']
    kind: interactive
  - id: notes-workspace-mode-edit
    selector: '[data-testid="notes-workspace-mode-edit"]'
    aliases: ['[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-mode-edit"]']
    kind: interactive
  - id: notes-workspace-mode-split
    selector: '[data-testid="notes-workspace-mode-split"]'
    aliases: ['[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-mode-split"]']
    kind: interactive
  - id: notes-workspace-mode-preview
    selector: '[data-testid="notes-workspace-mode-preview"]'
    aliases: ['[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-mode-preview"]']
    kind: interactive
  - id: notes-workspace-save
    selector: '[data-testid="notes-workspace-save"]'
    aliases: ['[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-save"]']
    kind: interactive
  - id: notes-workspace-tao
    selector: '[data-testid="notes-workspace-tao"]'
    aliases: ['[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-tao"]']
    kind: interactive
  - id: notes-workspace-editor
    selector: '[data-testid="notes-workspace-editor"]'
    aliases: ['[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-editor"]']
    kind: interactive
  - id: notes-workspace-status
    selector: '[data-testid="notes-workspace-status"]'
    kind: display
  - id: notes-detached-window
    selector: '[data-testid="notes-detached-window"]'
    kind: display
  - id: notes-detached-dock
    selector: '[data-testid="notes-detached-dock"]'
    kind: interactive
  - id: note-content-error
    selector: '[data-testid="note-content-error"]'
    kind: display
  - id: note-content-reload
    selector: '[data-testid="note-content-reload"]'
    kind: interactive
  - id: note-content-retry
    selector: '[data-testid="note-content-retry"]'
    kind: interactive
    optional: true  # Storage failures and clipboard recovery have focused unit/native boundary checks.
  - id: note-content-copy
    selector: '[data-testid="note-content-copy"]'
    kind: interactive
    optional: true  # Storage failures and clipboard recovery have focused unit/native boundary checks.
  - id: notes-workspace-results
    selector: '[data-testid="notes-workspace-results"]'
    kind: display
  - id: notes-workspace-tab-close
    selector: '[data-testid="workspace-tab"][data-tab-kind="note"] [data-testid="workspace-tab-close"]'
    kind: interactive
  - id: notes-workspace-plus-new
    selector: '[data-testid="workspace-plus-new-note"]'
    kind: interactive
  - id: note-editor-priority-menu
    selector: '[data-testid="note-editor-priority-menu"] [role="option"]:nth-child(3)'
    kind: interactive
  - id: note-editor-priority
    selector: '[data-testid="note-editor-priority"]'
    kind: interactive
  - id: note-editor-reminder
    selector: '[data-testid="note-editor-reminder"]'
    kind: interactive
  - id: note-editor-step
    selector: '[data-testid="note-editor-step"]'
    kind: display
  - id: note-editor-tag
    selector: '[data-testid="note-editor-tag"]'
    kind: display
  - id: notes-workspace-archive
    selector: '[data-testid="notes-workspace-archive"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-archive"]'
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-archive"][aria-pressed="false"]'
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-archive"][aria-pressed="true"]'
  - id: notes-workspace-color-#10b981
    selector: '[data-testid="notes-workspace-color-#10b981"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-color-#10b981"]'
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-color-#10b981"][aria-pressed="true"]'
  - id: notes-workspace-color-clear
    selector: '[data-testid="notes-workspace-color-clear"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-color-clear"]'
  - id: notes-workspace-complete
    selector: '[data-testid="notes-workspace-complete"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-complete"]'
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-complete"][aria-pressed="false"]'
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-complete"][aria-pressed="true"]'
  - id: notes-workspace-completed-at
    selector: '[data-testid="notes-workspace-completed-at"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-completed-at"]'
  - id: notes-workspace-completed-at-clear
    selector: '[data-testid="notes-workspace-completed-at-clear"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-completed-at-clear"]'
  - id: notes-workspace-delete
    selector: '[data-testid="notes-workspace-delete"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-delete"]'
  - id: notes-workspace-due
    selector: '[data-testid="notes-workspace-due"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-due"]'
  - id: notes-workspace-due-clear
    selector: '[data-testid="notes-workspace-due-clear"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-due-clear"]'
  - id: notes-workspace-filter-all
    selector: '[data-testid="notes-workspace-filter-all"]'
    kind: interactive
  - id: notes-workspace-filter-archived
    selector: '[data-testid="notes-workspace-filter-archived"]'
    kind: interactive
  - id: notes-workspace-filter-completed
    selector: '[data-testid="notes-workspace-filter-completed"]'
    kind: interactive
  - id: notes-workspace-filter-menu
    selector: '[data-testid="notes-workspace-filter-menu"]'
    kind: interactive
  - id: notes-workspace-filter-overdue
    selector: '[data-testid="notes-workspace-filter-overdue"]'
    kind: interactive
  - id: notes-workspace-filter-pinned
    selector: '[data-testid="notes-workspace-filter-pinned"]'
    kind: interactive
  - id: notes-workspace-list
    selector: '[data-testid="notes-workspace-list"]'
    kind: display
  - id: notes-workspace-new-step
    selector: '[data-testid="notes-workspace-new-step"]'
    kind: display
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-new-step"]'
  - id: notes-workspace-new-tag
    selector: '[data-testid="notes-workspace-new-tag"]'
    kind: display
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-new-tag"]'
  - id: notes-workspace-pin
    selector: '[data-testid="notes-workspace-pin"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-pin"]'
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-pin"][aria-pressed="false"]'
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-pin"][aria-pressed="true"]'
  - id: notes-workspace-priority
    selector: '[data-testid="notes-workspace-priority"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-priority"]'
  - id: notes-workspace-priority-menu
    selector: '[data-testid="notes-workspace-priority-menu"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-priority-menu"] [role="option"]:nth-child(4)'
  - id: notes-workspace-properties
    selector: '[data-testid="notes-workspace-properties"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-properties"] > summary'
  - id: notes-workspace-reminder
    selector: '[data-testid="notes-workspace-reminder"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-reminder"]'
  - id: notes-workspace-reminder-clear
    selector: '[data-testid="notes-workspace-reminder-clear"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-reminder-clear"]'
  - id: notes-workspace-step
    selector: '[data-testid="notes-workspace-step"]'
    kind: display
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-step"]'
  - id: notes-workspace-step-complete
    selector: '[data-testid="notes-workspace-step-complete"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-step-complete"]'
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-step-complete"][aria-pressed="true"]'
  - id: notes-workspace-step-delete
    selector: '[data-testid="notes-workspace-step-delete"]'
    kind: interactive
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-step-delete"]'
  - id: notes-workspace-tag
    selector: '[data-testid="notes-workspace-tag"]'
    kind: display
    aliases:
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-tag"]'
    - '[data-testid="notes-workspace-document"][data-active="true"] [data-testid="notes-workspace-tag"] button'
-->

- 主导航条 `rail-chat-button` 统一打开 Tao Hub；按照工作区原型移除贴边悬浮条，Chat / 便签 / 通知与抽屉布局功能保留。
- `Tao Hub`：单一抽屉三个主 tab（`Chat` / `便签` / `通知`），记住上次非通知 tab（`localStorage: taomni.taoHub.lastTab.v1`）
- `便签`：独立 `notes.db` + 统一便签模型（完成 / 置顶 / 归档 / 颜色 / 优先级 / due / reminder / 步骤 / 标签）；默认「最近未完成」视图；搜索、过滤视图；主题 taomni/system/light/dark/paper/compact
- 单例 `FloatingNotesPanel`：hub ↔ floating 模式切换，可拖拽 / 调整大小，Taomni 内部置顶（层级低于 vault / 认证弹窗）
- `TaoAlertInbox` + `TaoAlertPoller`：便签临期(黄)/过期(红) + AI 后台完成(ai_done) + 邮件新消息汇聚，点击跳转目标或打开事件列表；通知历史默认隐藏，可搜索查询，支持 30/300 条保留上限与手工清空（`localStorage: taomni.taoAlerts.history.v1` / `taomni.taoAlerts.historyLimit.v1`）
- Chat 抽屉四边可 pinned：左右为侧栏、上/下为横向条（窄窗自动回退浮动，见 `resolveChatDock`）
- Notes space 与 Tao Notes 共享完成/置顶/归档/优先级/截止/提醒/完成时间/颜色/步骤/标签；侧栏提供独立的状态多选、标签和全文搜索。
- 默认 Notes space 复用 Markdown 编辑/分栏/预览，保留原便签快速编辑；大 Preview / 返回便签按稳定笔记 ID 跳转。标题/正文共用草稿，内容保存不修改任务属性；关闭重开/刷新恢复未保存内容。
- **e2e 测试边界**：Tauri 命令在浏览器模式走 stub（localStorage 模拟 notes.db）；TC-NOTES-008/009 在三端原生 WebView 验证实际保存，TC-NOTES-010 验证独立便签窗口、跨窗口冲突和跳转，TC-NOTES-011 验证 macOS AppKit 保存。物理 Win11 DPI/IME 和 OS 键盘投递另列手工验证。Ribbon 拖动、上/下 pin、告警优先级与跳转的判定逻辑分别由 `ribbonPlacement`/`chatDock`/`taoAlerts` 单测覆盖

---

## 13. Mail 客户端

### 13.1 写邮件联系人自动提示 ✅

<!-- feature
id: F-MAIL-1
status: done
area: mail/compose
components: [MailClientTab, RecipientField]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src-tauri/plugins/mail/renderer/RecipientField.tsx
  - src/lib/mailRecipients.ts
  - src/lib/mail.ts
  - src-tauri/src/mail/mod.rs
controls:
  - id: mail-client-tab
    selector: '[data-testid="mail-client-tab"]'
    aliases:
      - '[data-plugin-slug="mail"] [data-testid="mail-client-tab"]'
      - '[data-plugin-slug="mail"][data-plugin-kind="account"] [data-testid="mail-client-tab"][data-active="true"]'
    kind: display
  - id: compose-open
    selector: '[data-testid="mail-compose-open"]'
    kind: interactive
  - id: compose-dialog
    selector: '[data-testid="mail-compose-dialog"]'
    kind: display
  - id: recipient-to
    selector: '[data-testid="mail-recipient-to"]'
    kind: interactive
  - id: recipient-cc
    selector: '[data-testid="mail-recipient-cc"]'
    kind: interactive
  - id: recipient-bcc
    selector: '[data-testid="mail-recipient-bcc"]'
    kind: interactive
  - id: recipient-chip
    selector: '[data-testid="mail-recipient-chip"]'
    kind: display
  - id: recipient-suggestions
    selector: '[data-testid="mail-recipient-suggestions"]'
    kind: display
  - id: recipient-suggestion
    selector: '[data-testid="mail-recipient-suggestion"]'
    kind: interactive
  - id: compose-send
    selector: '[data-testid="mail-compose-send"]'
    kind: interactive
    optional: true       # send success/failure depends on SMTP config; recipient autocomplete is covered before send
  - id: compose-error-dialog
    selector: '[data-testid="mail-compose-error-dialog"]'
    kind: display
    optional: true       # only shown when a send preflight validation fails
  - id: compose-error-ok
    selector: '[data-testid="mail-compose-error-ok"]'
    kind: interactive
    optional: true       # only shown with the send validation dialog
-->

- `To` / `Cc` / `Bcc` 使用 chip 输入，支持粘贴多联系人、回车/Tab 接受建议、退格删除 chip。
- 联系人建议来自本地邮件缓存联系人索引（`mail_contacts`）和当前已加载邮件头，发送成功后提升 sent 联系人权重。
- 当缓存没有命中且当前输入形如 `si.li@` / `si.li@y` 时，基于当前账号邮箱域名自动提示 `si.li@yourmail.com`，Tab 可完成。
- 前端发送前会拦截空收件人和明显非法邮箱；后端 `lettre` 地址解析继续作为最终校验。

---

### 13.2 富文本写信、附件和本地草稿 ✅

<!-- feature
id: F-MAIL-2
status: done
area: mail/compose
components: [MailClientTab, RichMailEditor, RecipientField]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src-tauri/plugins/mail/renderer/client/MailComposer.tsx
  - src-tauri/plugins/mail/renderer/RichMailEditor.tsx
  - src-tauri/plugins/mail/renderer/RecipientField.tsx
  - src/lib/mailHtml.ts
  - src/lib/mail.ts
  - src/stubs/tauri-core.ts
  - src-tauri/src/mail/mod.rs
  - src-tauri/src/mail/smtp.rs
  - src-tauri/crates/taomni-mail-engine/src/compose.rs
controls:
  - id: drafts-open
    selector: '[data-testid="mail-drafts-open"]'
    kind: interactive
  - id: drafts-dialog
    selector: '[data-testid="mail-drafts-dialog"]'
    kind: display
  - id: draft-row
    selector: '[data-testid="mail-draft-row"]'
    kind: interactive
  - id: compose-menu-bar
    selector: '[data-testid="mail-compose-menu-bar"]'
    kind: display
  - id: compose-subject
    selector: '[data-testid="mail-compose-subject"]'
    kind: interactive
  - id: format-toolbar
    selector: '[data-testid="mail-compose-format-toolbar"]'
    kind: display
  - id: format-block
    selector: '[data-testid="mail-compose-format-block"]'
    kind: interactive
  - id: font-family
    selector: '[data-testid="mail-compose-font-family"]'
    kind: interactive
  - id: font-size
    selector: '[data-testid="mail-compose-font-size"]'
    kind: interactive
  - id: text-color
    selector: '[data-testid="mail-compose-text-color"]'
    kind: interactive
    optional: true       # native color picker behavior is browser/OS dependent; component test covers the callback
  - id: bold
    selector: '[data-testid="mail-compose-bold"]'
    kind: interactive
  - id: italic
    selector: '[data-testid="mail-compose-italic"]'
    kind: interactive
  - id: underline
    selector: '[data-testid="mail-compose-underline"]'
    kind: interactive
  - id: clear-format
    selector: '[data-testid="mail-compose-clear-format"]'
    kind: interactive
  - id: bullet-list
    selector: '[data-testid="mail-compose-bullet-list"]'
    kind: interactive
  - id: number-list
    selector: '[data-testid="mail-compose-number-list"]'
    kind: interactive
  - id: outdent
    selector: '[data-testid="mail-compose-outdent"]'
    kind: interactive
  - id: indent
    selector: '[data-testid="mail-compose-indent"]'
    kind: interactive
  - id: align-left
    selector: '[data-testid="mail-compose-align-left"]'
    kind: interactive
  - id: align-center
    selector: '[data-testid="mail-compose-align-center"]'
    kind: interactive
  - id: align-right
    selector: '[data-testid="mail-compose-align-right"]'
    kind: interactive
  - id: link
    selector: '[data-testid="mail-compose-link"]'
    kind: interactive
    optional: true       # opens the text-input-dialog for the URL; covered by component tests to avoid dialog timing in smoke
  - id: insert-menu
    selector: '[data-testid="mail-compose-insert-menu"]'
    kind: interactive
  - id: insert-image
    selector: '[data-testid="mail-compose-insert-image"]'
    kind: interactive
  - id: insert-hr
    selector: '[data-testid="mail-compose-insert-hr"]'
    kind: interactive
    optional: true
  - id: insert-table
    selector: '[data-testid="mail-compose-insert-table"]'
    kind: interactive
    optional: true       # opens the text-input-dialog for the size; covered by component tests
  - id: emoji
    selector: '[data-testid="mail-compose-emoji"]'
    kind: interactive
  - id: emoji-laugh
    selector: '[data-testid="mail-compose-emoji-laugh"]'
    kind: interactive
  - id: compose-editor
    selector: '[data-testid="mail-compose-editor"]'
    kind: interactive
  - id: compose-attach
    selector: '[data-testid="mail-compose-attach"]'
    kind: interactive
  - id: compose-attachments
    selector: '[data-testid="mail-compose-attachments"]'
    kind: display
  - id: compose-attachment-chip
    selector: '[data-testid="mail-compose-attachment-chip"]'
    kind: display
  - id: compose-save-draft
    selector: '[data-testid="mail-compose-save-draft"]'
    kind: interactive
-->

- 写信窗口改为 HTML + 纯文本 fallback 双轨草稿，默认发送模式为 `auto`：只有使用富文本格式或检测到富文本结构时才发送 HTML body。
- 正文使用 `RichMailEditor` contenteditable 编辑器，提供段落、字体、字号、颜色、加粗/斜体/下划线、清除格式、列表、缩进、对齐、链接、Thunderbird 式表情菜单、插入菜单和附件入口。
- 插入菜单第一期支持本地图片内联 CID：正文写入 `<img src="cid:...">`，附件元数据保存 `inline/contentId`，发送时生成 `multipart/related`；普通附件同时存在时外层使用 `multipart/mixed`。
- 展示和编辑都经过 `mailHtml` 清洗；远程图片默认阻断，用户显式加载后才显示。
- 回复和转发保留原始 HTML 内容，回复按 Thunderbird 风格生成 `blockquote type="cite"` 引用和纯文本引用 fallback。
- 附件元数据随本地草稿保存，发送时后端按普通附件和内联 CID 图片分别生成 MIME。
- 本地草稿存入邮件缓存库（浏览器模式用 localStorage stub），支持手动保存、自动保存、Drafts 列表重开、丢弃和发送后删除。

---

### 13.3 邮箱刷新与正文预热 ✅

<!-- feature
id: F-MAIL-3
status: done
area: mail/sync
components: [MailClientTab]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src/lib/mail.ts
  - src-tauri/src/mail/mod.rs
  - src-tauri/src/mail/message_body.rs
  - src-tauri/src/mail/module_host/cache_query.rs
  - src-tauri/plugins/mail/src/cache_query.rs
  - src-tauri/src/mail/module_host/prefetch.rs
  - src-tauri/plugins/mail/src/prefetch.rs
  - src-tauri/src/mail/imap_transport.rs
  - src-tauri/crates/taomni-mail-engine/src/imap_auth.rs
controls:
  - id: sync-button
    selector: '[data-testid="mail-sync-button"]'
    kind: interactive
  - id: clear-account-cache
    selector: 'button[title="Clear this account cache"]'
    kind: interactive
  - id: test-connection
    selector: '[data-testid="mail-test-connection"]'
    kind: interactive
  - id: body-warming-progress
    selector: '[data-testid="mail-body-warming-progress"]'
    kind: display
    optional: true       # only visible while recent uncached bodies are warming
  - id: mark-folder-read
    selector: '[data-testid="mail-mark-folder-read"]'
    kind: interactive
-->

- 手工刷新、打开自动刷新和定时刷新默认只同步 headers；headers 写入缓存并重新加载列表后界面即可继续操作。
- 签名 Mail 宿主清除当前 IMAP 账户的文件夹与邮件头索引，保留离线原件、归档暂停状态和服务端邮件。清空与当前账户的同步串行执行，作废此前排队的 IDLE 刷新和缓存快照。TC-MAIL-CACHE-01 核对浏览器的本地索引、空列表和刷新重建，TC-MODULES-070 检查签名宿主提交后的实际 SQLite 状态及原件。
- 邮件工具栏的连接测试在已启用的 Mail 宿主中完成 IMAP 或 POP3 登录和 SMTP 认证。TC-MODULES-059 验证签名宿主与真实协议，TC-MAIL-POP3-01 覆盖连接、重复同步、重开和标记本地文件夹为已读。TC-MODULES-076 核对实际邮件正文、已验签宿主持有的 POP3 UIDL 与原件，以及停用后保留的数据。两条 POP3 用例都核对重复同步完成后新增邮件数为零。
- Sessions 与 Workspace 使用同一个 Mail 模块入口。已启用的签名前端提供账户和统一收件箱。TC-MODULES-059 比对实际宿主与前端摘要，TC-MODULES-060 覆盖两个标签的启用和停用。
- 最近正文缓存按 `bodyRecentLimit` 从已缓存的邮件头中选取候选，由 Mail 宿主用独立 IMAP 连接以每文件夹最多四封为一批读取，随后写入原生磁盘缓存。TC-MODULES-068 核对真实 IMAP 连接与缓存读取，TC-MODULES-069 验证独立预取进度和预取期间手动打开邮件。 签名宿主提交前核对当前邮箱代际和已有正文，前台打开的解码结果也由宿主写入缓存。
- 邮件正文按 `folder:uid` 缓存在前端内存中。签名 Mail 宿主从完整归档或 SQLite 读取未命中内存的正文，自动标记已读无需等待正文加载。TC-MODULES-068 核对关闭并重开账户后读到已预热的正文，且没有再次发起 IMAP 正文请求。TC-MAIL-CACHE-02 核对浏览器会话改名和重开账户后的正文。
- 已启用的 Mail 宿主读取并解码用户打开的未缓存正文，保留大邮件分段和额外 EML 副本。TC-MODULES-059/060 检查实际阅读区，Mail 宿主协议用例核对解析后的内容及服务器原始字节。
- 整个 IMAP 文件夹标记已读先查询服务器 UNSEEN，涵盖未下载历史；每批最多 250 个 UID，批间释放账号连接锁，网络断连只重试幂等标记。
- 标记、移动、删除的 SQLite 写入使用后台线程中的批量事务；本地搜索也在后台线程执行。
- 同步缓存与联系人索引的数据库工作在阻塞线程池执行；新增历史邮件增量收集联系人，正文清理仅更新实际有正文的记录。
- SMTP 接受后立即显示发送成功并关闭写信窗口；已发送副本由后台保存，通过 `mail-sent-copy` 事件单独提示保存成功或失败。TC-116 覆盖刷新后的阅读/回复，原生并发边界由 `mail::responsiveness_tests` 与隔离 QA 探针验证。

---

### 13.4 邮件会话外观主题 ✅

<!-- feature
id: F-MAIL-4
status: done
area: mail/settings
components: [SessionEditor, MailAppearanceSettings]
files:
  - src/components/session/SessionEditor.tsx
  - src/components/mail/MailAppearanceSettings.tsx
  - src/components/theme/themePreviews.tsx
controls:
  - id: mail-appearance-settings
    selector: '[data-testid="mail-appearance-settings"]'
    kind: display
  - id: mail-theme-select
    selector: '[data-testid="mail-theme-select"]'
    kind: interactive
  - id: mail-theme-options
    selector: '[data-testid^="mail-theme-option-"]'
    kind: interactive
    optional: true       # only visible while the preview dropdown is open
  - id: mail-appearance-preview
    selector: '[data-testid="mail-appearance-preview"]'
    kind: display
  - id: mail-background
    selector: 'input[aria-label="Mail background hex"]'
    kind: interactive
  - id: mail-foreground
    selector: 'input[aria-label="Mail foreground hex"]'
    kind: interactive
-->

- Mail session 的 Appearance 使用邮件专用主题面板，不再复用 Terminal behavior / cursor / scrollback 控件。
- 主题下拉整合 Match app theme、Code View 色板与 Terminal color themes，但预览统一使用邮件正文语义。
- 底部预览展示邮件列表 + HTML 正文片段。


---

### 13.5 无缺口邮件同步与完整邮件头索引 ✅

<!-- feature
id: F-MAIL-5
status: done
area: mail/sync
components: [MailClientTab]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src/lib/mailSync.ts
  - src/lib/mail.ts
  - src/lib/quickConnect.ts
  - src/stubs/mailServerStub.ts
  - src-tauri/src/mail/sync.rs
  - src-tauri/src/mail/mod.rs
  - src-tauri/crates/taomni-mail-api/src/imap_sync.rs
  - src-tauri/crates/taomni-mail-engine/src/imap_transport.rs
controls:
  - id: message-count
    selector: '[data-testid="mail-message-count"]'
    kind: display
  - id: message-row
    selector: '[data-testid="mail-message-row"]'
    kind: interactive
  - id: folder-row
    selector: '[data-testid="mail-folder-row"]'
    kind: interactive
  - id: sync-progress
    selector: '[data-testid="mail-sync-progress"]'
    kind: display
    optional: true       # only visible while a multi-step catch-up is running
  - id: backfill-progress
    selector: '[data-testid="mail-backfill-progress"]'
    kind: display
    optional: true       # only visible while older history is being backfilled
  - id: folder-sync-error
    selector: '[data-testid="mail-folder-sync-error"]'
    kind: display
    optional: true       # only rendered for folders whose last sync failed
  - id: load-more
    selector: '[data-testid="mail-load-more"]'
    kind: interactive
    optional: true       # only rendered while more cached rows or older history remain
-->

- 同步按持久化的连续 UID 区间 `[sync_low_uid, sync_high_uid]` 进行：打开/重开、定时刷新与手工刷新都按“服务器 UID − 缓存 UID”集合差分批补齐，直到后端 `more=false`，关闭任意时长后重开不再漏收（设计 `docs-feature/mail-thunderbird-parity-design.md` AC-01～AC-12）。
- TC-MODULES-059 从签名前端测试选中文件夹补齐、全账户手工刷新和重新启用后接收停用期间收到的邮件。 已验签宿主在同一账户事务中保存同步结果、UID 水位、标记变化和部分失败记录。TC-MODULES-060 检查浏览器保留的账户标签重新同步和打开归档。Mail 宿主负责邮件头同步，核心过渡仓储提交 UID 水位。
- 定时刷新在 catch-up 之后对最新窗口对账，手工刷新对全区间对账：服务器端删除/移动的邮件从缓存移除，已读/未读/星标以 FETCH FLAGS 为准（CONDSTORE 可用时用 `CHANGEDSINCE`）。
- 列表只读本地缓存；缓存到底后“加载更早邮件”向服务器回补历史，选中文件夹在后台回补并显示进度。默认保留全部邮件头（0 = 不限制），按天保留时使用服务器到达时间。签名 Mail 宿主提供 IMAP 缓存文件夹和邮件分页。TC-MODULES-098 通过常规 Mail 标签核对文件夹树、首屏和下一页，保留签名包及宿主身份。
- 同一 Quick Connect 邮件地址复用同一会话缓存；`mail://user:pass@host:port?security=none&smtp=host:port` 支持口令、明文/STARTTLS 与 SMTP 端点。

---

### 13.6 服务器草稿、已发送副本与会话线程 ✅

<!-- feature
id: F-MAIL-6
status: done
area: mail/compose
components: [MailClientTab, SessionEditor]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src/lib/mailThreads.ts
  - src/lib/mail.ts
  - src/components/session/SessionEditor.tsx
  - src/stubs/tauri-core.ts
  - src-tauri/src/mail/outgoing.rs
  - src-tauri/src/mail/mod.rs
  - src-tauri/crates/taomni-mail-engine/src/compose.rs
controls:
  - id: thread-view-toggle
    selector: '[data-testid="mail-thread-view-toggle"]'
    kind: interactive
  - id: thread-expand
    selector: '[data-testid="mail-thread-expand"]'
    kind: interactive
    optional: true       # only rendered for conversations with more than one message
  - id: save-sent-copy
    selector: '[data-testid="mail-save-sent-copy"]'
    kind: interactive
    optional: true       # session editor mail settings; default automatic by provider
  - id: sent-copy-status
    selector: '[data-testid="mail-sent-copy-status"]'
    kind: display
-->

- 回复/全部回复发送 `In-Reply-To` 与 `References`（转发开启新会话），Thunderbird/Gmail 可将回复归入原会话；同步时缓存每封邮件的 `In-Reply-To`/`References`（schema v3）。
- 列表“Threads”切换按邮件头严格线程化（不按主题猜测），会话折叠为最新一封并显示数量与未读数，展开后按回复层级缩进；开关按查看者保存在 localStorage。
- SMTP 接受后立即反馈，Sent 副本结果通过独立提示显示；事件先于发送响应到达、或随后刷新邮箱，都不会覆盖副本结果。
- 启用的 Mail 宿主负责组装 MIME、SMTP 连通性检查和发送，并在接受后把 IMAP 副本写入 Sent、清理服务器草稿。TC-MODULES-059 比对实际 SMTP 投递和 IMAP Sent 的正文与 Message-ID，并检查 POP3 本地 Sent 和停用后的入口。TC-MODULES-078 检查停用后隐藏写信入口及重新启用后发件箱继续发送。TC-MAIL-SEND-01 在 Browser 和 Native 打开 Sent 副本核对正文。
- 已验签宿主在 SMTP 确认后记录 To、Cc 和 Bcc，查询同账户的联系人，并在重建邮箱索引时保留已发送联系人。TC-MODULES-059 核对模块命令和 SQLite 计数，并在重新启用后从收件箱查回已发送联系人。TC-MAIL-SEND-01 在 Browser 和 Native 从收件箱重开写信窗口，按部分地址查到原收件人。
- 发信成功后按账户设置把带 Bcc 的副本 APPEND 到 Sent（SPECIAL-USE 优先，找不到时按名称，缺失时创建）；Gmail/Outlook 默认不重复保存。副本失败不影响“已发送”，状态栏提示原因。
- 手工保存草稿时，Mail 签名宿主把草稿 APPEND 到服务器 Drafts，并按 Message-ID 找回 UID 后替换旧副本。编辑和自动保存保留上一份服务器草稿的位置。TC-MAIL-SEND-01 与 TC-MODULES-059 检查替换、发送和显式删除后的服务器状态。

---

### 13.7 邮件搜索与快捷过滤 ✅

<!-- feature
id: F-MAIL-7
status: done
area: mail/search
components: [MailClientTab]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src/lib/mail.ts
  - src/stubs/mailServerStub.ts
  - src-tauri/src/mail/search.rs
  - src-tauri/crates/taomni-mail-api/src/search.rs
  - src-tauri/crates/taomni-mail-engine/src/search.rs
  - src-tauri/crates/taomni-mail-api/src/cache_query.rs
  - src-tauri/plugins/mail/src/cache_query.rs
  - src-tauri/src/mail/module_host/cache_query.rs
  - src-tauri/plugins/mail/src/imap_exchange.rs
controls:
  - id: search-input
    selector: '[data-testid="mail-search-input"]'
    kind: interactive
  - id: search-scope
    selector: '[data-testid="mail-search-scope"]'
    kind: interactive
  - id: search-field
    selector: '[data-testid="mail-search-field"]'
    kind: interactive
    optional: true       # default "All text" is exercised by the search case
  - id: search-server
    selector: '[data-testid="mail-search-server"]'
    kind: interactive
    optional: true       # only rendered while a query is entered
  - id: quick-filter-unread
    selector: '[data-testid="mail-quick-filter-unread"]'
    kind: interactive
  - id: quick-filter-flagged
    selector: '[data-testid="mail-quick-filter-flagged"]'
    kind: interactive
    optional: true
  - id: quick-filter-attachments
    selector: '[data-testid="mail-quick-filter-attachments"]'
    kind: interactive
    optional: true
  - id: message-folder
    selector: '[data-testid="mail-message-folder"]'
    kind: display
    optional: true       # only for results from another folder
-->

- 搜索框查询本地 SQLite FTS5（trigram 分词，支持中文子串；少于 3 字的词回退 LIKE）覆盖整个缓存的邮件头与已缓存正文，可选“本文件夹/所有文件夹”和字段（全部/主题/发件人/收件人/正文）；用户输入按字面短语处理，不解释 FTS 语法。
- “Server”（或 Shift+Enter）对当前文件夹执行 IMAP `UID SEARCH`（非 ASCII 用 `CHARSET UTF-8`），结果与本地结果合并，不写入缓存。
- 启用的签名 Mail 宿主执行本地索引查询和 IMAP 搜索，核心核对服务器结果的账户和文件夹。TC-MODULES-059 核对真实服务器返回的主题。TC-MODULES-098 对照 SQLite 中仍可搜索的归档记录和服务器已删除的记录。TC-MAIL-SEARCH-01 检查所有文件夹、当前文件夹、服务器搜索及删除后的状态。
- 快捷过滤（未读/星标/附件）同时作用于普通列表与搜索结果；跨文件夹结果显示所在文件夹。
- TC-MODULES-059 在已启用的签名 Mail 宿主中给选中邮件加星并取消星标。TC-MAIL-KEYS-01 同时检查列表焦点快捷键。两个用例都将可见星标邮件的 UID 与服务器状态对照。
- Mail 签名宿主执行按文件夹查询未读 UID 和批量标记已读。 服务端确认后由宿主更新账户索引的旗标和未读数。TC-MODULES-059 核对服务器剩余未读和列表状态。TC-MAIL-BULK-01 覆盖批量操作和完成后按钮状态。

---

### 13.8 标签与垃圾邮件关键字 ✅

<!-- feature
id: F-MAIL-8
status: done
area: mail/organize
components: [MailClientTab]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src/lib/mailTags.ts
  - src/stubs/tauri-core.ts
controls:
  - id: menu-tag
    selector: '[data-testid="mail-menu-tag"]'
    kind: interactive
  - id: menu-tag-label1
    selector: '[data-testid="mail-menu-tag-label1"]'
    kind: interactive
  - id: message-tag
    selector: '[data-testid="mail-message-tag"]'
    kind: display
  - id: quick-filter-tag
    selector: '[data-testid="mail-quick-filter-tag"]'
    kind: interactive
  - id: message-junk
    selector: '[data-testid="mail-message-junk"]'
    kind: display
    optional: true       # only for messages carrying $Junk without $NotJunk
-->

- 右键菜单“Tag”提供 Thunderbird 默认标签（Important/Work/Personal/To Do/Later = `$label1`～`$label5`），写入服务器 IMAP 关键字，列表行显示色点，快捷过滤与本地搜索可按标签筛选；标志对账会同步其他客户端改动的关键字。
- “Mark as junk / Not junk”在移动之前设置 `$Junk`/`$NotJunk`（服务器不支持关键字时忽略），列表对 `$Junk` 邮件显示标记。

---

### 13.9 发件身份与模板 ✅

<!-- feature
id: F-MAIL-9
status: done
area: mail/compose
components: [MailClientTab, SessionEditor, MailIdentitiesEditor]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src/lib/mailIdentities.ts
  - src/components/session/MailIdentitiesEditor.tsx
  - src/components/session/SessionEditor.tsx
  - src-tauri/src/mail/mod.rs
controls:
  - id: compose-from
    selector: '[data-testid="mail-compose-from"]'
    kind: interactive
    optional: true       # disabled until a session defines identities (quick connect has none)
  - id: compose-save-template
    selector: '[data-testid="mail-compose-save-template"]'
    kind: interactive
  - id: compose-discard
    selector: '[data-testid="mail-compose-discard"]'
    kind: interactive
  - id: drafts-tab-templates
    selector: '[data-testid="mail-drafts-tab-templates"]'
    kind: interactive
  - id: drafts-tab-drafts
    selector: '[data-testid="mail-drafts-tab-drafts"]'
    kind: interactive
    optional: true
  - id: template-row
    selector: '[data-testid="mail-template-row"]'
    kind: interactive
  - id: identities-editor
    selector: '[data-testid="mail-identities-editor"]'
    kind: display
    optional: true       # session editor; identities need a saved session
  - id: identity-add
    selector: '[data-testid="mail-identity-add"]'
    kind: interactive
    optional: true
-->

- 会话编辑器“Identities”可添加别名身份（显示名、地址、Reply-To、签名）；写信窗口“From”选择身份，发送时使用该身份的 From/Reply-To 与信封发件人；切换身份时替换未改动的签名块。
- 回复/全部回复/转发自动选择原邮件 To/Cc 中匹配的身份（与 Thunderbird 一致），全部回复排除所有自有地址。
- “Save as template”把当前内容另存为模板（本地草稿库，kind=template）；Drafts 对话框的 Templates 页签列出模板，点击以副本新建邮件，不修改模板本身。

---

### 13.10 IMAP IDLE 即时收信与系统通知 ✅

<!-- feature
id: F-MAIL-10
status: done
area: mail/sync
components: [MailClientTab, SessionEditor]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src/components/session/SessionEditor.tsx
  - src/lib/mail.ts
  - src/lib/lanNotify.ts
  - src-tauri/src/mail/idle.rs
  - src-tauri/src/mail/imap_transport.rs
controls:
  - id: idle-status
    selector: '[data-testid="mail-idle-status"]'
    kind: display
  - id: idle-push-setting
    selector: '[data-testid="mail-idle-push"]'
    kind: interactive
    optional: true       # session editor; quick connect uses the default (on)
  - id: desktop-notify-setting
    selector: '[data-testid="mail-desktop-notify"]'
    kind: interactive
    optional: true
-->

- 邮件标签打开期间，为 INBOX 建立独立的 IMAP IDLE 连接（每 25 分钟重发），收到 EXISTS/EXPUNGE/FETCH 后执行一次无缺口的静默补齐；服务器不支持 IDLE 或断线时按退避重连，期间仍按间隔轮询，不漏邮件。
- 工具栏在 Sync 旁显示 “Push/Poll” 状态；关闭标签立即断开 IDLE 连接（DEC-01：不做后台收信）。
- 会话编辑器 “New mail” 可关闭即时推送，或开启新邮件系统通知（仅在标签打开期间发送）。

---

### 13.11 文件夹订阅、特殊文件夹与 STATUS 快速扫描 ✅

<!-- feature
id: F-MAIL-11
status: done
area: mail/folders
components: [MailClientTab, SessionEditor]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src-tauri/plugins/mail/renderer/client/subscriptionSnapshots.ts
  - src-tauri/plugins/mail/renderer/client/useMailSubscriptions.ts
  - src-tauri/plugins/mail/renderer/client/useMailCacheState.ts
  - src/lib/mailFolders.ts
  - src/components/session/SessionEditor.tsx
  - src-tauri/src/mail/folders.rs
  - src-tauri/src/mail/folder_commands.rs
controls:
  - id: mail-new-subfolder
    selector: '[data-testid="context-menu-item-new-subfolder"]'
    kind: interactive
  - id: mail-rename-folder
    selector: '[data-testid="context-menu-item-rename-folder"]'
    kind: interactive
  - id: mail-delete-folder
    selector: '[data-testid="context-menu-item-delete-folder"]'
    kind: interactive
  - id: subscriptions-open
    selector: '[data-testid="mail-subscriptions-open"]'
    kind: interactive
  - id: subscriptions-dialog
    selector: '[data-testid="mail-subscriptions-dialog"]'
    kind: display
  - id: subscriptions-close
    selector: '[role="dialog"][aria-label="Folder subscriptions"] [aria-label="Close dialog"]'
    kind: interactive
  - id: subscription-row
    selector: '[data-testid="mail-subscription-row"]'
    kind: display
  - id: subscription-toggle
    selector: '[data-testid="mail-subscription-toggle"]'
    kind: interactive
  - id: subscribed-only
    selector: '[data-testid="mail-subscribed-only"]'
    kind: interactive
  - id: subscribed-only-setting
    selector: '[data-testid="mail-subscribed-only-setting"]'
    kind: interactive
    optional: true       # session editor; quick connect uses the dialog toggle
  - id: special-folders
    selector: '[data-testid="mail-special-folders"]'
    kind: display
    optional: true       # session editor
-->

- 文件夹属性按 RFC 形式保存（`\Noselect`、`\Sent`），LSUB 报告的文件夹带 `\Subscribed`（RFC 5258）；服务器没有订阅数据时视为全部已订阅。
- 文件夹栏 “Manage folder subscriptions” 对话框调用 SUBSCRIBE/UNSUBSCRIBE；“Show only subscribed folders”（按账户保存）开启后未订阅文件夹不在树中显示，也不参与全文件夹同步（INBOX 始终保留）。
- TC-MODULES-059 从常规 Mail 标签加载 IMAP 文件夹，检查签名宿主的写租约，并通过订阅对话框在真实 IMAP 服务器上取消订阅。
- 签名 Mail 宿主负责创建、重命名和删除 IMAP 文件夹，并在账户缓存事务中保存目录与订阅状态。TC-MODULES-059/060 覆盖目录操作和删除取消，Native 核对服务器与缓存的实际状态。
- TC-MAIL-FOLDER-01 检查选中文件夹抓取后仍保留 LIST/LSUB 返回的订阅属性。同步只更新邮件计数和 UID 状态。
- 会话编辑器 “Special folders” 可手动指定 Sent/Drafts/Trash/Junk/Archive，优先于 SPECIAL-USE 属性与名称匹配（中文或自定义命名）。
- 定时的全文件夹扫描在服务器支持 CONDSTORE 时先发 `STATUS (MESSAGES UNSEEN UIDNEXT UIDVALIDITY HIGHESTMODSEQ)`，未变化的文件夹只更新计数、跳过 EXAMINE/SEARCH；手动同步始终完整对账。

---

### 13.12 列表快捷键、拖拽到文件夹与长列表渲染 ✅

<!-- feature
id: F-MAIL-12
status: done
area: mail/list
components: [MailClientTab]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src/lib/mailShortcuts.ts
  - src/lib/mailMutations.ts
  - src-tauri/src/mail/mutations.rs
  - src-tauri/src/mail/module_host/mutations.rs
  - src-tauri/crates/taomni-mail-engine/src/mutation_transport.rs
controls:
  - id: message-row-shortcuts
    selector: '[data-testid="mail-message-row"][aria-pressed="true"]'
    kind: interactive
  - id: folder-drop-target
    selector: '[data-testid="mail-folder-row"][data-folder-name="Archive"]'
    kind: interactive
  - id: delete-selected
    selector: '[data-testid="mail-delete-selected"]'
    kind: interactive
  - id: selection-count
    selector: '[data-testid="mail-selection-count"]'
    kind: display
  - id: select-all-visible
    selector: '[aria-label="Select all visible messages"]'
    kind: interactive
  - id: mutation-progress
    selector: '[data-testid="mail-mutation-progress"]'
    kind: display
  - id: mutation-retry
    selector: '[data-testid="mail-mutation-retry"]'
    kind: interactive
  - id: mutation-details
    selector: '[data-testid="mail-mutation-details"]'
    kind: interactive
-->

- Thunderbird 风格快捷键（列表焦点下，输入框/编辑器内不生效）：F/B 下一封/上一封，N 下一封未读，R 回复，Shift+R 或 Ctrl/Cmd+Shift+R 全部回复，Ctrl/Cmd+L 转发，M 切换已读，S 星标，A 归档，J/Shift+J 垃圾/非垃圾，Del 删除，Ctrl/Cmd+Shift+K 聚焦搜索。Ctrl+Shift+L（聊天）与 Ctrl+Shift+S（服务器）保持全局含义。
- 列表支持复选框、Ctrl/Cmd 点击、Shift 范围选择；普通点击或键盘导航选择单封，可继续追加选择。列表内 Ctrl/Cmd+A 选择已显示的行，Escape 清空选择。独立工具条显示选中数量和 Delete selected，普通删除移入 Trash，永久删除须确认。标记整文件夹已读进行中仍可删除新选择，已读完成保留当前选择。移动、复制及删除按 50 封更新进度，后端按服务器数量限制自动缩小批次；成功部分立即更新界面，失败保留未完成选择并可续做。持久化 COPY 阶段和请求 ID 防止重试重复复制；响应不明时停止自动重发；不使用全文件夹 EXPUNGE。标记操作仍按 250 封分批；跨文件夹或未加载页面的搜索结果同样参与批量操作。
- 邮件行可拖到文件夹树：默认移动，按住 Ctrl（macOS 为 Option）复制；勾选多封时拖动全部勾选项。
- 已启用的 Mail 签名宿主执行批量移动、复制和删除的 IMAP 命令，并在账户写前日志中保留每项操作的确认或不确定状态。TC-MAIL-BULK-02 核对部分成功后的选择与续做，TC-MAIL-BULK-03 核对签名安装、COPY 回执丢失、STORE 重试与 UIDPLUS 恢复。
- 长列表的行使用 `content-visibility: auto`，屏幕外的行跳过布局和绘制，同时保留在 DOM 中（查找、无障碍与选择不受影响）；未引入虚拟列表依赖。

---

### 13.13 发件箱、稍后发送、撤销发送与已读回执 ✅

<!-- feature
id: F-MAIL-13
status: done
area: mail/compose
components: [MailClientTab, SessionEditor]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src/lib/mailOutbox.ts
  - src/components/session/SessionEditor.tsx
  - src-tauri/src/mail/mod.rs
  - src-tauri/crates/taomni-mail-engine/src/compose.rs
  - src-tauri/crates/taomni-mail-engine/src/drafts.rs
controls:
  - id: compose-send-later
    selector: '[data-testid="mail-compose-send-later"]'
    kind: interactive
  - id: send-later-panel
    selector: '[data-testid="mail-send-later-panel"]'
    kind: display
    optional: true
  - id: send-later-at
    selector: '[data-testid="mail-send-later-at"]'
    kind: interactive
    optional: true
  - id: send-later-confirm
    selector: '[data-testid="mail-send-later-confirm"]'
    kind: interactive
  - id: compose-read-receipt
    selector: '[data-testid="mail-compose-read-receipt"]'
    kind: interactive
    optional: true       # request flag only; covered by Vitest + Rust header test
  - id: receipt-banner
    selector: '[data-testid="mail-receipt-banner"]'
    kind: display
  - id: receipt-send
    selector: '[data-testid="mail-receipt-send"]'
    kind: interactive
  - id: receipt-ignore
    selector: '[data-testid="mail-receipt-ignore"]'
    kind: interactive
    optional: true
  - id: receipt-policy
    selector: '[data-testid="mail-receipt-policy"]'
    kind: interactive
    optional: true       # session editor
  - id: outbox-count
    selector: '[data-testid="mail-outbox-count"]'
    kind: display
  - id: drafts-tab-outbox
    selector: '[data-testid="mail-drafts-tab-outbox"]'
    kind: interactive
  - id: outbox-row
    selector: '[data-testid="mail-outbox-row"]'
    kind: display
  - id: outbox-state
    selector: '[data-testid="mail-outbox-state"]'
    kind: display
    optional: true
  - id: outbox-send-all
    selector: '[data-testid="mail-outbox-send-all"]'
    kind: interactive
  - id: outbox-send
    selector: '[data-testid="mail-outbox-send"]'
    kind: interactive
    optional: true
  - id: undo-send
    selector: '[data-testid="mail-undo-send"]'
    kind: display
    optional: true       # needs an undo window > 0 (session setting)
  - id: undo-send-button
    selector: '[data-testid="mail-undo-send-button"]'
    kind: interactive
    optional: true
  - id: undo-send-seconds
    selector: '[data-testid="mail-undo-send-seconds"]'
    kind: interactive
    optional: true
-->

- 写信窗口 “Send later” 把邮件放入本地 Outbox，可指定发送时间（留空则等待手动发送）；Drafts 对话框新增 Outbox 页签，逐封 “Send now” 或 “Send all”，工具栏 Drafts 按钮显示 Outbox 数量。
- 发送时服务器不可达（连接失败、DNS、超时、421/45x）会自动进入 Outbox，并按 1/2/5/10/30 分钟退避重试；认证失败或地址错误仍留在写信窗口提示。
- 会话设置 “Undo send”（秒，默认 0）开启后，点 Send 先进入 Outbox 并显示倒计时与 Undo，撤销后回到编辑状态。
- 限制（DEC-01）：Outbox、稍后发送与重试只在该账户标签打开期间执行，UI 中有说明。
- “Receipt” 勾选后请求已读回执（`Disposition-Notification-To`，RFC 8098）。
- 收到回执请求时按账户设置 “Read receipts” 处理：询问（默认，阅读区提示 Send receipt / Ignore）、总是发送或从不发送。回执为 RFC 8098 `multipart/report; report-type=disposition-notification`；发送或忽略后给邮件打上 `$MDNSent`（RFC 3503），其他客户端也不再询问。自己发出的邮件和已发送文件夹中的邮件不提示。

---

### 13.14 mbox 导入导出、mailto 与邮件列表退订 🟡

<!-- feature
id: F-MAIL-14
status: partial
area: mail/lists
components: [MailClientTab, MailMessageBodyView, MailHtmlReader]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src-tauri/plugins/mail/renderer/MailHtmlReader.tsx
  - src/lib/mailto.ts
  - src-tauri/src/mail/lists.rs
  - src-tauri/src/mail/mbox.rs
  - src-tauri/crates/taomni-mail-engine/src/mbox.rs
  - src-tauri/plugins/mail/src/archive.rs
  - src-tauri/plugins/mail/src/mbox_export.rs
controls:
  - id: unsubscribe
    selector: '[data-testid="mail-unsubscribe"]'
    kind: interactive
  - id: import-messages
    selector: '[data-testid="context-menu-item-import-messages-mbox-eml"]'
    kind: interactive
  - id: export-mbox
    selector: '[data-testid="context-menu-item-export-as-mbox"]'
    kind: interactive
-->

- 文件夹右键 “Export as mbox…” 由签名宿主每批读取 50 封，生成带 `From - ` 分隔和 `>From ` 转义的 mboxrd。基座收到完成回执后发布用户选定的文件。“Import messages (mbox/.eml)…” 由签名宿主执行 IMAP APPEND 并同步到列表。TC-MAIL-IMPORT-01 核对取消，TC-MODULES-095 经系统对话框核对导入内容、已读标记和导出的 mbox 文件。
- 带 `List-Unsubscribe` 的邮件在阅读区显示 “Unsubscribe”：支持 RFC 8058 一键退订时先确认再 POST；否则优先 mailto（打开写信窗口），再退回浏览器打开 https 链接。表头在拉取时解析并缓存。
- 阅读区（HTML 与纯文本）中的 `mailto:` 链接在应用内打开写信窗口并填好收件人、抄送、主题与正文。
- 未完成：注册为系统 `mailto:` 默认处理程序需要引入 Tauri deep-link 插件并修改三端安装注册，尚未实施。

---

### 13.15 附件与大邮件 ✅

<!-- feature
id: F-MAIL-15
status: done
area: mail/attachments
components: [MailClientTab]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src/lib/mailAttachReminder.ts
  - src-tauri/src/mail/message_attachment.rs
  - src-tauri/src/mail/parts.rs
  - src-tauri/src/mail/mod.rs
controls:
  - id: attach-reminder
    selector: '[data-testid="mail-attach-reminder"]'
    kind: display
  - id: attach-reminder-send
    selector: '[data-testid="mail-attach-reminder-send"]'
    kind: interactive
  - id: attach-reminder-attach
    selector: '[data-testid="mail-attach-reminder-attach"]'
    kind: interactive
  - id: attach-reminder-cancel
    selector: '[data-testid="mail-attach-reminder-cancel"]'
    kind: interactive
-->

- 超过正文部分拉取上限的邮件，打开时先取 `BODYSTRUCTURE`，只拉 text/plain 与 text/html 分段（完整、不截断），并列出全部附件及其 IMAP 分段号；下载时只取该分段（`BODY.PEEK[<section>]`），不再拉整封邮件。
- 签名 Mail 宿主读取未归档、未缓存的 IMAP 附件，核心验证字节数后写入目标。TC-MODULES-059/060 核对只读预览的文件字节与关闭后的清理，宿主协议用例检查整封邮件提取和 IMAP 分段下载。
- 会话设置 “Attachment cache” 开启后，下载过的附件写入 `<app_data>/mail-cache/attachments/`，再次打开直接使用本地副本。
- 发送被服务器以大小拒绝（552 / SIZE）时给出明确提示。
- 附件提醒：正文（不含引用部分）或主题提到 “attached/附件” 而没有附件时，发送前提醒。默认聚焦取消，Tab 在三个操作间循环。Esc 保留草稿并恢复焦点；可显式添加附件或继续发送。

---

### 13.16 账户自动配置与证书例外 🟡

<!-- feature
id: F-MAIL-16
status: partial
area: mail/account
components: [SessionEditor, MailClientTab]
files:
  - src/components/session/SessionEditor.tsx
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src-tauri/src/mail/autoconfig.rs
  - src-tauri/src/mail/certs.rs
  - src-tauri/crates/taomni-mail-engine/src/imap_auth.rs
controls:
  - id: autoconfig
    selector: '[data-testid="mail-autoconfig"]'
    kind: interactive
  - id: autoconfig-online
    selector: '[data-testid="mail-autoconfig-online"]'
    kind: interactive
  - id: autoconfig-result
    selector: '[data-testid="mail-autoconfig-result"]'
    kind: display
  - id: cert-review
    selector: '[data-testid="mail-cert-review"]'
    kind: interactive
    optional: true       # only after an untrusted-certificate handshake error
  - id: cert-dialog
    selector: '[data-testid="mail-cert-dialog"]'
    kind: display
    optional: true
  - id: cert-fingerprint
    selector: '[data-testid="mail-cert-fingerprint"]'
    kind: display
    optional: true
  - id: cert-trust
    selector: '[data-testid="mail-cert-trust"]'
    kind: interactive
    optional: true
-->

- 会话编辑器 “Detect settings”：先查内置表（Gmail、Outlook、QQ、163、126、iCloud、Yahoo、Fastmail 等，离线），勾选 “Online lookup” 时再依次查询 ISPDB、`autoconfig.<domain>`、`/.well-known/autoconfig`，最后猜测 `imap./smtp.<domain>` 并探测端口；在线查询会把域名发给第三方，提示中有说明，可关闭。
- 证书例外：握手因证书不受信任失败时，状态栏出现 “Review certificate”，对话框显示主题、签发者、有效期与 SHA-256 指纹；“Trust for this account” 把该证书设为此服务器唯一的信任锚（禁用系统根证书，放宽主机名校验），证书变化时握手失败并再次提示。保存的会话写入会话选项，Quick Connect 标签只在内存中生效。
- 未完成：Yahoo/AOL/Fastmail 等 OAuth 需要在各厂商注册客户端 ID，尚未接入；RFC 6186 SRV 未实现（未引入 DNS 解析依赖）；Exchange Autodiscover（POX）已接入，在 Thunderbird 式查找之后尝试。证书固定的 TLS 行为已在 Windows 上用本地 TLS 服务器验证，macOS/Linux 待原生验证。

---

### 13.17 POP3 账户与本地文件夹 ✅

<!-- feature
id: F-MAIL-17
status: done
area: mail/pop3
components: [SessionEditor, MailClientTab]
files:
  - src/components/session/SessionEditor.tsx
  - src/lib/quickConnect.ts
  - src-tauri/src/mail/pop3.rs
  - src-tauri/src/mail/pop3/connection.rs
  - src-tauri/src/mail/imap_transport.rs
  - src-tauri/src/mail/local_cmds.rs
  - src-tauri/crates/taomni-mail-engine/src/pop3.rs
  - src-tauri/src/mail/module_host/pop3_attachment.rs
  - src-tauri/plugins/mail/src/pop3_attachment.rs
controls:
  - id: incoming-protocol
    selector: '[data-testid="mail-incoming-protocol"]'
    kind: interactive
    optional: true       # session editor; quick connect uses pop3://
  - id: pop3-leave-days
    selector: '[data-testid="mail-pop3-leave-days"]'
    kind: interactive
    optional: true
  - id: received-text
    selector: '[data-testid="mail-reader-text"]'
    kind: display
-->

- 会话编辑器 “Incoming” 可选 POP3（本地文件夹），Quick Connect 支持 `pop3://` / `pop3s://`（默认端口 995/110）。支持 TLS、STLS 与明文；明文且服务器提供时间戳时使用 APOP，OAuth 使用 XOAUTH2。
- 以 `UIDL` 去重下载到本地 INBOX（每批 50 封，重复同步不产生重复邮件）；“Delete from server after N days”（空 = 保留，0 = 下载后立即删除）按下载时间在服务器执行 `DELE`。
- 本地文件夹（INBOX/Sent/Drafts/Trash/Junk 与自建文件夹）支持移动、复制、删除、标记、搜索、重命名与 mbox 导入导出；发出的邮件副本存入本地 Sent。本地邮件不受邮件头保留策略裁剪，清空缓存会被拒绝（邮件只有本地一份）。
- 签名 Mail 宿主从 POP3 的本地原件解码附件，基座在收齐字节后保存文件。TC-MODULES-076 删除服务器副本后，用原生保存对话框校验取消、重试和文件摘要。TC-MAIL-POP3-01 校验只读预览的内容和关闭后的文件清理。

---

### 13.18 日历邀请（iTIP/iMIP） 🟡

<!-- feature
id: F-MAIL-18
status: partial
area: mail/calendar
components: [MailClientTab]
files:
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src/lib/mailInvite.ts
  - src-tauri/src/mail/calendar.rs
controls:
  - id: invite-card
    selector: '[data-testid="mail-invite-card"]'
    kind: display
  - id: invite-summary
    selector: '[data-testid="mail-invite-summary"]'
    kind: display
  - id: invite-accept
    selector: '[data-testid="mail-invite-accept"]'
    kind: interactive
  - id: invite-responded
    selector: '[data-testid="mail-invite-responded"]'
    kind: display
  - id: invite-tentative
    selector: '[data-testid="mail-invite-tentative"]'
    kind: interactive
    optional: true
  - id: invite-decline
    selector: '[data-testid="mail-invite-decline"]'
    kind: interactive
    optional: true
  - id: invite-export
    selector: '[data-testid="mail-invite-export"]'
    kind: interactive
    optional: true       # save dialog cannot be driven by WebDriver
  - id: invite-open
    selector: '[data-testid="mail-invite-open"]'
    kind: interactive
    optional: true       # opens the OS calendar app
-->

- 含 `text/calendar`（或 .ics）部分的邮件在阅读区显示邀请卡片：标题、时间、地点、组织者与参与者状态；支持 METHOD REQUEST / CANCEL / REPLY（取消的邀请显示 “Cancelled”，不提供回复）。
- “Accept / Tentative / Decline” 向组织者发送 RFC 5546/6047 iTIP `METHOD:REPLY`（`text/calendar; method=REPLY`，保留 UID 与 SEQUENCE），卡片标记当前回复状态。
- “Export .ics” 保存日历部分；“Open in calendar” 用系统日历应用打开。
- 时间：UTC 与全天事件按本地时区显示；带 TZID 的时间按发件人时区的时刻加时区名显示（未内置时区数据库）。
- 配置了 CalDAV 的账户接受/暂定时同时把事件写入日历，也可手动 “Add to calendar”（见 F-MAIL-22）。
- 未完成：回复不写入已发送文件夹。

---

### 13.19 消息过滤器 ✅

<!-- feature
id: F-MAIL-19
status: done
area: mail/filters
components: [MailFiltersPanel, MailClientTab]
files:
  - src-tauri/plugins/mail/renderer/MailFiltersPanel.tsx
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src/lib/mailFilters.ts
  - src-tauri/src/mail/filters.rs
  - src-tauri/src/mail/filters/execution.rs
  - src-tauri/src/mail/filters/store.rs
  - src-tauri/src/mail/filters/actions.rs
  - src-tauri/crates/taomni-mail-engine/src/filters/imap.rs
  - src-tauri/plugins/mail/src/imap_exchange.rs
controls:
  - id: filters-open
    selector: '[data-testid="mail-filters-open"]'
    kind: interactive
  - id: filters-close
    selector: '[data-testid="mail-filters-close"]'
    kind: interactive
  - id: filters-panel
    selector: '[data-testid="mail-filters-panel"]'
    kind: display
    optional: true
  - id: filter-new
    selector: '[data-testid="mail-filter-new"]'
    kind: interactive
  - id: filter-row
    selector: '[data-testid="mail-filter-row"]'
    kind: display
  - id: filter-name
    selector: '[data-testid="mail-filter-name"]'
    kind: interactive
  - id: filter-condition-field
    selector: '[data-testid="mail-filter-condition-field"]'
    kind: interactive
  - id: filter-condition-op
    selector: '[data-testid="mail-filter-condition-op"]'
    kind: interactive
    optional: true
  - id: filter-condition-value
    selector: '[data-testid="mail-filter-condition-value"]'
    kind: interactive
  - id: filter-action-folder
    selector: '[data-testid="mail-filter-action-folder"]'
    kind: interactive
  - id: filter-save
    selector: '[data-testid="mail-filter-save"]'
    kind: interactive
  - id: filter-match
    selector: '[data-testid="mail-filter-match"]'
    kind: interactive
    optional: true
  - id: filter-on-incoming
    selector: '[data-testid="mail-filter-on-incoming"]'
    kind: interactive
    optional: true
  - id: filter-add-condition
    selector: '[data-testid="mail-filter-add-condition"]'
    kind: interactive
    optional: true
  - id: filter-add-action
    selector: '[data-testid="mail-filter-add-action"]'
    kind: interactive
    optional: true
  - id: filter-action-kind
    selector: '[data-testid="mail-filter-action-kind"]'
    kind: interactive
    optional: true
  - id: filter-action-tag
    selector: '[data-testid="mail-filter-action-tag"]'
    kind: interactive
    optional: true
  - id: filter-action-address
    selector: '[data-testid="mail-filter-action-address"]'
    kind: interactive
    optional: true
  - id: filter-run-all
    selector: '[data-testid="mail-filter-run-all"]'
    kind: interactive
    optional: true
  - id: filter-run
    selector: '[data-testid="mail-filter-run"]'
    kind: interactive
    optional: true
  - id: filter-edit
    selector: '[data-testid="mail-filter-edit"]'
    kind: interactive
    optional: true
  - id: filter-delete
    selector: '[data-testid="mail-filter-delete"]'
    kind: interactive
    optional: true
  - id: filter-enabled
    selector: '[data-testid="mail-filter-enabled"]'
    kind: interactive
    optional: true
  - id: menu-create-filter
    selector: '[data-testid="mail-menu-create-filter"]'
    kind: interactive
    optional: true       # message context menu
  - id: filters-recent-errors
    selector: '[data-testid="mail-filters-recent-errors"]'
    kind: display
    optional: true
-->

- 邮箱栏的漏斗按钮打开 “Message filters” 对话框（DEC-11，Thunderbird 式）：规则列表可启用/停用、上移下移（即执行顺序）、编辑、删除、对当前文件夹单独运行或全部运行，并可导出/导入 JSON。
- 编辑器支持多条件（From/To/Cc/To 或 Cc/主题/正文/大小 KB/天数/标签/有附件；包含、不包含、是、不是、开头、结尾、正则、大于、小于；全部或任一匹配）与多动作（移动、复制、标记已读/未读、加星、加标签、删除到废纸篓、转发、停止执行后续过滤器）。邮件右键 “Create filter from message…” 预填发件人。
- 收信过滤：标签打开期间，INBOX 同步取到新邮件后执行（DEC-01，不在后台运行）；每个文件夹记录已过滤的最高 UID，只处理之后到达的邮件，保存规则时不回溯旧邮件；UIDVALIDITY 变化后重新建立基线。POP3 账户同样适用。
- Mail 0.1.32 由签名宿主查询未缓存的 IMAP 正文。TC-MAIL-FILTER-01 覆盖主题和正文的过滤区别，TC-MODULES-092 核对启用签名包后服务器的实际邮件位置。
- Mail 0.1.33 将规则定义保存在模块邮箱。TC-MODULES-092 同时验证模块库写入和停用后的保留。签名宿主从当前邮箱代际选择候选，完成后只推进同一 UIDVALIDITY 的过滤水位。
- 正文条件：正文已缓存时本地匹配，未缓存时用服务器 `UID SEARCH BODY` 判断（因此正文只支持包含/不包含）。
- 动作失败（例如目标文件夹不存在）时邮件留在原处，错误显示在状态栏，漏斗按钮出现警示，打开对话框可看到失败明细（AC-42）。

---

### 13.20 统一邮件（多账户） ✅

<!-- feature
id: F-MAIL-20
status: done
area: mail/unified
components: [MailUnifiedTab, Sidebar, ControlBar]
files:
  - src-tauri/plugins/mail/renderer/MailUnifiedTab.tsx
  - src/lib/mailUnified.ts
  - src/layouts/MainLayout.tsx
controls:
  - id: mail-workspace
    selector: '[data-testid="taoffice-workspace-mail"]'
    kind: interactive
  - id: mail-accounts
    selector: '[data-testid="taoffice-mail-accounts"]'
    kind: display
  - id: mail-add
    selector: '[data-testid="taoffice-mail-add"]'
    kind: interactive
  - id: open-unified
    selector: '[data-testid="taoffice-mail-unified"]'
    kind: interactive
  - id: open-unified-menu
    selector: '[data-testid="context-menu-item-mail-unified"]'
    kind: interactive
    optional: true       # app menu (Tools); macOS uses the native menu
  - id: unified-tab
    selector: '[data-testid="mail-unified-tab"]'
    aliases:
      - '[data-plugin-slug="mail"][data-plugin-kind="unified"] [data-testid="mail-unified-tab"]'
    kind: display
  - id: unified-refresh
    selector: '[data-testid="mail-unified-refresh"]'
    kind: interactive
  - id: unified-status
    selector: '[data-testid="mail-unified-status"]'
    kind: display
  - id: unified-row
    selector: '[data-testid="mail-unified-row"]'
    kind: interactive
  - id: unified-reader
    selector: '[data-testid="mail-unified-reader"]'
    kind: display
  - id: unified-delete
    selector: '[data-testid="mail-unified-delete"]'
    kind: interactive
  - id: unified-move
    selector: '[data-testid="mail-unified-move"]'
    kind: interactive
    optional: true
  - id: unified-toggle-read
    selector: '[data-testid="mail-unified-toggle-read"]'
    kind: interactive
    optional: true
  - id: unified-toggle-star
    selector: '[data-testid="mail-unified-toggle-star"]'
    kind: interactive
    optional: true
  - id: unified-open-account
    selector: '[data-testid="mail-unified-open-account"]'
    kind: interactive
    optional: true
  - id: unified-view-inbox
    selector: '[data-testid="mail-unified-view-inbox"]'
    kind: interactive
    optional: true
  - id: unified-view-sent
    selector: '[data-testid="mail-unified-view-sent"]'
    kind: interactive
    optional: true
  - id: unified-view-drafts
    selector: '[data-testid="mail-unified-view-drafts"]'
    kind: interactive
    optional: true
  - id: unified-view-starred
    selector: '[data-testid="mail-unified-view-starred"]'
    kind: interactive
    optional: true
  - id: unified-count
    selector: '[data-testid="mail-unified-count"]'
    kind: display
    optional: true
  - id: unified-account-badge
    selector: '[data-testid="mail-unified-account"]'
    kind: display
    optional: true
  - id: unified-account-error
    selector: '[data-testid="mail-unified-account-error"]'
    kind: display
    optional: true
  - id: unified-empty
    selector: '[data-testid="mail-unified-empty"]'
    kind: display
    optional: true
-->

- 独立的 “Unified Mail” 标签（DEC-12），从侧边栏 “工具”、应用菜单 Tools 或 macOS 原生菜单打开。账户来源为所有已保存的邮件会话，加上当前打开的邮件标签（Quick Connect 账户不保存会话）。
- 视图：Inbox / Sent / Drafts / Starred。前三者按各账户的特殊文件夹（手动指定 > SPECIAL-USE > 名称）读取本地缓存，Starred 在每个账户的全部缓存文件夹中查找星标邮件；按时间合并（每账户最多 200 封），每行显示账户徽标。
- “Get mail” 对每个账户同步该视图的文件夹，失败的账户单独列出，不影响其他账户。
- 阅读、标记已读/未读、加星、移动（该账户的文件夹）与删除（该账户的废纸篓，没有废纸篓时永久删除）都经所属账户执行（AC-48）；回复、转发等通过 “Open account” 在账户自己的标签中进行。
- 不在后台运行：只在标签可见时读取缓存（DEC-01）。

---

### 13.21 地址簿与 CardDAV 🟡

<!-- feature
id: F-MAIL-21
status: partial
area: mail/contacts
components: [MailAddressBookPanel, MailClientTab, SessionEditor]
files:
  - src-tauri/plugins/mail/renderer/MailAddressBookPanel.tsx
  - src/lib/mailContacts.ts
  - src-tauri/src/mail/contacts.rs
  - src-tauri/crates/taomni-mail-engine/src/contacts.rs
  - src-tauri/crates/taomni-mail-engine/src/vcard.rs
  - src-tauri/plugins/mail/src/commands.rs
  - src-tauri/src/mail/contacts/book_store.rs
  - src-tauri/plugins/mail/src/address_book.rs
  - src-tauri/crates/taomni-mail-engine/src/contacts/handoff.rs
controls:
  - id: address-book-open
    selector: '[data-testid="mail-address-book-open"]'
    kind: interactive
  - id: address-book-close
    selector: '[data-testid="mail-address-book-close"]'
    kind: interactive
  - id: address-book
    selector: '[data-testid="mail-address-book"]'
    kind: display
    optional: true
  - id: contact-new
    selector: '[data-testid="mail-contact-new"]'
    kind: interactive
  - id: contact-name
    selector: '[data-testid="mail-contact-name"]'
    kind: interactive
  - id: contact-email
    selector: '[data-testid="mail-contact-email"]'
    kind: interactive
  - id: contact-save
    selector: '[data-testid="mail-contact-save"]'
    kind: interactive
  - id: contact-row
    selector: '[data-testid="mail-contact-row"]'
    kind: display
  - id: contact-search
    selector: '[data-testid="mail-contact-search"]'
    kind: interactive
    optional: true
  - id: contact-phone
    selector: '[data-testid="mail-contact-phone"]'
    kind: interactive
    optional: true
  - id: contact-org
    selector: '[data-testid="mail-contact-org"]'
    kind: interactive
    optional: true
  - id: contact-edit
    selector: '[data-testid="mail-contact-edit"]'
    kind: interactive
    optional: true
  - id: contact-delete
    selector: '[data-testid="mail-contact-delete"]'
    kind: interactive
    optional: true
  - id: contact-compose
    selector: '[data-testid="mail-contact-compose"]'
    kind: interactive
    optional: true
  - id: carddav-sync
    selector: '[data-testid="mail-carddav-sync"]'
    kind: interactive
    optional: true       # only with a CardDAV URL in the session
  - id: carddav-errors
    selector: '[data-testid="mail-carddav-errors"]'
    kind: display
    optional: true
  - id: menu-add-contact
    selector: '[data-testid="mail-menu-add-contact"]'
    kind: interactive
    optional: true       # message context menu
  - id: carddav-url
    selector: '[data-testid="mail-carddav-url"]'
    kind: interactive
    optional: true       # session editor
  - id: carddav-username
    selector: '[data-testid="mail-carddav-username"]'
    kind: interactive
    optional: true
-->

- 邮箱栏 “Address book” 按钮打开地址簿：联系人（姓名、多个邮箱与电话、单位、备注）增删改与搜索；邮件右键 “Add sender to address book…” 预填发件人；联系人行可直接写信。
- vCard 2.1/3.0/4.0 导入（一个 .vcf 可含多张卡片，支持 quoted-printable 与 Apple 分组属性）与导出（vCard 3.0）；照片、地址等未建模的属性原样保留，往返不丢数据（DEC-13：自行实现，不新增依赖）。
- 写信自动补全先列出地址簿联系人（带姓名），再列出收发历史中收集的联系人，按邮箱去重（AC-61）。
- TC-MAIL-CONTACTS-01 在 Browser 和 Native 检查写信建议以及重开地址簿后的联系人地址。签名 Mail 升级检查默认和自定义旧缓存中的地址簿查询。
- CardDAV：会话设置填写 CardDAV URL（服务器、principal 或地址簿地址均可，按 `/.well-known/carddav`、`current-user-principal`、`addressbook-home-set` 发现），用户名默认与 IMAP 相同，密码使用邮件密码（OAuth 账户发送 Bearer 令牌）。“Sync” 先上传本地修改（`If-Match`/`If-None-Match`，冲突时以服务器为准），再按 ETag 拉取变化（`addressbook-multiget`，不支持时逐个 GET），服务器删除的卡片同步删除（AC-60）。
- 未完成：CardDAV 不走会话代理/跳板机；Google 通讯录需要额外 OAuth scope，未接入；CardDAV 只同步发现到的第一个地址簿；不定时自动同步（手动 Sync）。托管 UI 用例不连 CardDAV 服务器，CardDAV 流程由 Rust 进程内服务器测试覆盖，仅在 Windows 本机执行过。

---

### 13.22 CalDAV 议程与提醒 🟡

<!-- feature
id: F-MAIL-22
status: partial
area: mail/calendar
components: [MailAgendaPanel, MailClientTab, SessionEditor]
files:
  - src-tauri/plugins/mail/renderer/MailAgendaPanel.tsx
  - src/lib/mailCalendar.ts
  - src-tauri/src/mail/caldav.rs
  - src-tauri/src/mail/webdav.rs
controls:
  - id: agenda-open
    selector: '[data-testid="mail-agenda-open"]'
    kind: interactive
  - id: agenda-close
    selector: '[data-testid="mail-agenda-close"]'
    kind: interactive
    optional: true
  - id: agenda
    selector: '[data-testid="mail-agenda"]'
    kind: display
    optional: true
  - id: agenda-event
    selector: '[data-testid="mail-agenda-event"]'
    kind: display
  - id: agenda-sync
    selector: '[data-testid="mail-agenda-sync"]'
    kind: interactive
    optional: true
  - id: agenda-error
    selector: '[data-testid="mail-agenda-error"]'
    kind: display
    optional: true
  - id: agenda-empty
    selector: '[data-testid="mail-agenda-empty"]'
    kind: display
    optional: true
  - id: invite-in-calendar
    selector: '[data-testid="mail-invite-in-calendar"]'
    kind: display
  - id: invite-add-calendar
    selector: '[data-testid="mail-invite-add-calendar"]'
    kind: interactive
    optional: true
  - id: invite-calendar-error
    selector: '[data-testid="mail-invite-calendar-error"]'
    kind: display
    optional: true
  - id: caldav-url
    selector: '[data-testid="mail-caldav-url"]'
    kind: interactive
    optional: true       # session editor; quick connect uses ?caldav=
  - id: caldav-username
    selector: '[data-testid="mail-caldav-username"]'
    kind: interactive
    optional: true
-->

- DEC-14 最小方案：会话设置（或 Quick Connect 的 `?caldav=`）填写 CalDAV URL 后，邮箱栏出现 “Agenda” 按钮，按日期分组列出未来 14 天的事件（时间、地点、提醒）；不提供日/周/月网格。
- 发现：`/.well-known/caldav` → `current-user-principal` → `calendar-home-set` → 第一个日历（与 CardDAV 共用 `webdav.rs`）。拉取用 `calendar-query` 时间窗（前 1 天至后 60 天）并请求服务器 `expand`，重复事件由服务器展开为 UTC 实例。
- 接受/暂定邀请时把事件写入日历：去掉 `METHOD`，把我的 ATTENDEE 改为对应 PARTSTAT，`If-None-Match: *` 新建，已存在时 `If-Match: *` 更新（AC-64）。
- 提醒：标签打开期间每 15 分钟同步一次，按事件 VALARM（缺省 15 分钟）在开始前弹出桌面通知并在状态栏提示（DEC-01：标签关闭后不提醒）。
- 未完成：只读取第一个日历；不在应用内新建/编辑事件；不走会话代理；服务器不支持 `expand` 时，带 TZID 的时间按发件人时区的时刻显示（无时区库），重复事件只显示首个实例。

---

### 13.23 完整邮件存储、本地归档与目录迁移

Mail 宿主从旧库的归档记录返回保存时间。只有 POP3 原件时，读取正文不生成缓存时间。归档和本地原件的内容、时间字段及重开后的结果由 `profile_host` 跨进程用例核对，Browser 和 Native 归档操作由 `TC-MAIL-STORAGE-01/02` 覆盖。TC-MODULES-070 检查普通账户阅读器从自定义归档加载正文和附件名，核对 IMAP 正文请求数。

查看原文和保存 EML 优先读取已归档的原件。启用的签名 Mail 宿主从 IMAP 读取未归档的 MIME 原件，由核心保存到用户选定的位置。TC-MODULES-059 检查真实 IMAP 原文与本机保存的 EML 文件，TC-MODULES-060 检查 Browser 的原文对话框和导出内容。`TC-MODULES-111` 覆盖签名 Mail 宿主两版本在线更新、禁/启用回滚、握手失败恢复、卸载保留 SQLite 邮箱库/归档定位记录，以及重装后无重启恢复真实 IMAP 同步与邮件阅读。

Mail 宿主使用独立协议引擎。基座通过共享存储库迁移和还原旧 SQLite 邮箱及归档对象。`TC-MODULES-049/101` 分别核对旧账号迁移和新 IMAP 账号的数据库归属。四目标 G9 清单检查默认基座的 Cargo 依赖。

<!-- feature
id: F-MAIL-23
status: partial
area: mail/storage
components: [MailStorageSettings, MailArchivePanel, MailArchiveDialog, SessionEditor, MailClientTab]
files:
  - src/components/mail/MailStorageSettings.tsx
  - src-tauri/plugins/mail/renderer/MailArchivePanel.tsx
  - src-tauri/plugins/mail/renderer/MailArchiveDialog.tsx
  - src/components/session/SessionEditor.tsx
  - src-tauri/plugins/mail/renderer/MailClientTab.tsx
  - src/lib/mail.ts
  - src/lib/mailFolders.ts
  - src/stubs/mailArchiveStub.ts
  - src-tauri/src/mail/storage.rs
  - src-tauri/src/mail/archive.rs
  - src-tauri/src/mail/archive_query.rs
  - src-tauri/src/mail/archive/local_commands.rs
  - src-tauri/src/mail/module_host/archive_original.rs
  - src-tauri/plugins/mail/src/archive_original.rs
  - src-tauri/plugins/mail/src/archive_cleanup.rs
  - src-tauri/plugins/mail/src/archive_scan.rs
  - src-tauri/src/mail/storage/fresh_imap.rs
  - src-tauri/plugins/mail/src/imap_initialization.rs
  - src-tauri/src/mail/archive_metadata.rs
  - src-tauri/src/mail/message_source.rs
  - src-tauri/plugins/mail/renderer/client/MailSourceDialog.tsx
  - src-tauri/src/mail/coordination.rs
  - src-tauri/src/state.rs
  - src-tauri/src/session/mod.rs
controls:
  - id: mail-view-source
    selector: '[data-testid="context-menu-item-view-source"]'
    kind: interactive
  - id: mail-save-eml
    selector: '[data-testid="context-menu-item-save-as-eml"]'
    kind: interactive
  - id: mail-save-attachment-as
    selector: '[data-testid="context-menu-item-save-attachment-as"]'
    kind: interactive
  - id: mail-source-dialog
    selector: '[role="dialog"][aria-label="Message source"]'
    kind: display
  - id: mail-storage-settings
    selector: '[data-testid="mail-storage-settings"]'
    kind: display
  - id: mail-storage-directory
    selector: '[data-testid="mail-storage-directory"]'
    kind: interactive
  - id: mail-storage-browse
    selector: '[data-testid="mail-storage-browse"]'
    kind: interactive
  - id: mail-storage-mode
    selector: '[data-testid="mail-storage-mode"]'
    kind: interactive
  - id: mail-cache-attachments
    selector: '[data-testid="mail-cache-attachments"]'
    kind: interactive
  - id: mail-cache-enabled
    selector: '[data-testid="mail-cache-enabled"]'
    kind: interactive
  - id: mail-recent-body-limit
    selector: 'input[aria-label="Mail recent body limit"]'
    kind: interactive
  - id: mail-sync-interval
    selector: 'input[aria-label="Mail sync interval minutes"]'
    kind: interactive
  - id: mail-sync-fetch-limit
    selector: 'input[aria-label="Mail max fetch per sync"]'
    kind: interactive
  - id: mail-storage-folders
    selector: '[data-testid="mail-storage-folders"]'
    kind: interactive
  - id: mail-storage-folder-names
    selector: '[data-testid="mail-storage-folder-names"]'
    kind: interactive
  - id: mail-storage-edit-folders
    selector: '[data-testid="mail-storage-edit-folders"]'
    kind: interactive
  - id: mail-storage-selected-folders
    selector: '[data-testid="mail-storage-selected-folders"]'
    kind: display
  - id: mail-message-list
    selector: '[data-testid="mail-message-list"]'
    kind: display
  - id: mail-imap-security
    selector: '[data-testid="mail-imap-security"]'
    kind: interactive
  - id: mail-smtp-security
    selector: '[data-testid="mail-smtp-security"]'
    kind: interactive
  - id: mail-storage-progress
    selector: '[data-testid="mail-storage-progress"]'
    kind: display
  - id: mail-storage-header-progress
    selector: '[data-testid="mail-storage-header-progress"]'
    kind: display
  - id: mail-storage-original-progress
    selector: '[data-testid="mail-storage-original-progress"]'
    kind: display
  - id: mail-storage-pause
    selector: '[data-testid="mail-storage-pause"]'
    kind: interactive
  - id: mail-storage-resume
    selector: '[data-testid="mail-storage-resume"]'
    kind: interactive
  - id: mail-archive-open
    selector: '[data-testid="mail-archive-open"]'
    kind: interactive
  - id: mail-archive-dialog
    selector: '[data-testid="mail-archive-dialog"]'
    kind: display
  - id: mail-archive-close
    selector: '[data-testid="mail-archive-close"]'
    kind: interactive
  - id: mail-archive-refresh
    selector: '[data-testid="mail-archive-refresh"]'
    kind: interactive
  - id: mail-archive-cleanup
    selector: '[data-testid="mail-archive-cleanup"]'
    kind: interactive
  - id: mail-archive-prev
    selector: '[data-testid="mail-archive-prev"]'
    kind: interactive
  - id: mail-archive-next
    selector: '[data-testid="mail-archive-next"]'
    kind: interactive
  - id: mail-archive-confirm
    selector: '[data-testid="mail-archive-confirm"]'
    kind: display
  - id: mail-archive-confirm-remove
    selector: '[data-testid="mail-archive-confirm-remove"]'
    kind: interactive
  - id: mail-archive-confirm-cancel
    selector: '[data-testid="mail-archive-confirm-cancel"]'
    kind: interactive
  - id: mail-archive-notice
    selector: '[data-testid="mail-archive-notice"]'
    kind: display
  - id: mail-archive-entries
    selector: '[data-testid="mail-archive-entries"]'
    kind: display
  - id: mail-archive-row
    selector: '[data-testid="mail-archive-row"]'
    kind: interactive
  - id: mail-archive-read
    selector: '[data-testid="mail-archive-read"]'
    aliases:
      - '[data-testid="mail-archive-row"]:first-child [data-testid="mail-archive-read"]'
    kind: interactive
  - id: mail-archive-preview
    selector: '[data-testid="mail-archive-preview"]'
    kind: display
  - id: mail-archive-export
    selector: '[data-testid="mail-archive-export"]'
    kind: interactive
  - id: mail-archive-attachment
    selector: '[data-testid="mail-archive-attachment"]'
    kind: interactive
  - id: mail-archive-search
    selector: '[data-testid="mail-archive-search"]'
    kind: interactive
  - id: mail-archive-search-field
    selector: '[data-testid="mail-archive-search-field"]'
    kind: interactive
  - id: mail-archive-folder
    selector: '[data-testid="mail-archive-folder"]'
    kind: interactive
  - id: mail-archive-attachments
    selector: '[data-testid="mail-archive-attachments"]'
    kind: interactive
  - id: mail-archive-reset
    selector: '[data-testid="mail-archive-reset"]'
    kind: interactive
  - id: mail-archive-advanced
    selector: '[data-testid="mail-archive-advanced"]'
    kind: interactive
  - id: mail-archive-date-from
    selector: '[data-testid="mail-archive-date-from"]'
    kind: interactive
  - id: mail-archive-date-to
    selector: '[data-testid="mail-archive-date-to"]'
    kind: interactive
  - id: mail-archive-stored-from
    selector: '[data-testid="mail-archive-stored-from"]'
    kind: interactive
  - id: mail-archive-stored-to
    selector: '[data-testid="mail-archive-stored-to"]'
    kind: interactive
  - id: mail-archive-min-size
    selector: '[data-testid="mail-archive-min-size"]'
    kind: interactive
  - id: mail-archive-max-size
    selector: '[data-testid="mail-archive-max-size"]'
    kind: interactive
  - id: mail-archive-select-page
    selector: '[data-testid="mail-archive-select-page"]'
    kind: interactive
  - id: mail-archive-select-all
    selector: '[data-testid="mail-archive-select-all"]'
    kind: interactive
  - id: mail-archive-clear-selection
    selector: '[data-testid="mail-archive-clear-selection"]'
    kind: interactive
  - id: mail-archive-selection-count
    selector: '[data-testid="mail-archive-selection-count"]'
    kind: display
  - id: mail-archive-sort
    selector: '[data-testid="mail-archive-sort"]'
    kind: interactive
  - id: mail-archive-cleanup-estimate
    selector: '[data-testid="mail-archive-cleanup-estimate"]'
    kind: display
  - id: mail-archive-results
    selector: '[data-testid="mail-archive-results"]'
    kind: display
-->

- 每会话可设置目录；默认仍为应用 mail-cache。完整原件按封 gzip 压缩，包含 MIME 正文、内联资源及附件，SHA-256 校验和去重。
- Mail 签名宿主用独立 IMAP 连接读取归档邮件头和分段原件。TC-MODULES-070 验证停用时归档任务释放本机文件锁、重新启用后恢复扫描、暂停续传，以及服务端删除后的本地正文和附件摘要。TC-MODULES-060 检查停用后隐藏归档入口，重新启用后在原标签中打开。TC-MAIL-STORAGE-01 核对导出后仍可再次保存同一附件。TC-MAIL-STORAGE-06 验证清理后保持暂停，恢复后打开保留的原件并检查 EML 导出入口。
- 签名 Mail 宿主通过只读 SQLite 查询当前账户的归档索引。TC-MODULES-070 核对服务器删除邮件后自选目录的搜索结果。TC-MAIL-STORAGE-08 核对重开归档后的邮件数量。
- Mail 签名宿主发布已校验的 IMAP 完整原件并提交归档索引。TC-MODULES-070 核对签名命令、暂停续传和磁盘摘要。TC-MAIL-STORAGE-01 覆盖重开归档后查找已保存的邮件。
- 签名 Mail 宿主读取归档原件，并流式返回 EML 和附件。TC-MODULES-070 核对清空实时缓存后仍能打开并导出保留原件，保存的 EML 和附件与原始摘要一致。TC-MAIL-STORAGE-01 检查取消 EML 导出后可从同一个预览重试。
- Mail 签名宿主管理本地归档的清理预览和确认。TC-MODULES-070 核对取消后保留两封、确认后仅移除所选原件，以及磁盘上的剩余原件和暂停状态。TC-MAIL-STORAGE-01 核对取消和重新确认的选择状态。
- IMAP 原件以实际字节范围与 EOF 确认完整性，兼容不准确的 RFC822.SIZE；空正文或错误范围保留明确的文件夹/UID 错误，不阻塞其它可读取邮件，也不把失败项永久跳过。`TC-MAIL-STORAGE-03` 通过真实 Retry 和独立 MIME/附件校验覆盖恢复流程。
- IMAP 全部/仅选中/排除文件夹均保留其它文件夹的摘要。后台暂停保留可续传片段，普通删除/远端消失保留归档，主动清理才物理删除最后引用。
- 本地归档独立于实时邮件列表，可以读取/导出服务器已消失的邮件。POP3 原始本地库保持兼容并保留压缩归档。
- 文件夹候选只来自当前账号的本地同步缓存，离线仍可用；首次连接前为空并显示提示。复选框显示解码名称，保存完整的服务器原始键；切换账号丢弃旧候选和迟到回复。
- `TC-MAIL-STORAGE-01` 为 browser；`TC-MAIL-STORAGE-02` 为 Linux/Windows/macOS native，分别验证 UI 和独立磁盘/备份字节。`TC-MAIL-PERF-01/02` 覆盖大量邮件、多个会话和终端并发；`TC-MAIL-PERF-03` 用两个真实 QA 进程共享邮箱目录，检查下载互斥、暂停、迁移和清理。 Pause/Resume 在轮询切换时使用独立控件身份，避免按下与释放之间改变动作；对应组件回归检查与原生下载场景共同保护。用户已授权 Linux 本机执行，Windows/macOS 本轮只编写；具体运行证据及未验证边界见 `docs-feature/mail-complete-storage-design.md`。


## 14. SocksCap 网络流量路由

### 14.1 SocksCap 控制面板 🟡

<!-- feature
id: F-Sockscap-1
status: partial
area: network/sockscap
components: [SocksCapPanel]
files:
  - src/components/plugins/SocksCapSessionPane.tsx
  - src/components/ElevationPasswordPrompt.tsx
  - src/lib/sockscap/
  - src-tauri/crates/taomni-sockscap-api/
  - src-tauri/crates/taomni-module-settings/
  - src-tauri/plugins/sockscap/
  - src-tauri/src/sockscap/
  # The signed module's capture journal is observed by TC-MODULES-080 and TC-MODULES-085.
  - src/lib/sockscap.ts
  - src/stubs/tauri-core.ts
controls:
  - id: tools-side-tab
    selector: '[data-testid="side-tab-tools"]'
    kind: interactive
  - id: tools-panel
    selector: '[data-testid="sidebar-tools-panel"]'
    kind: display
  - id: sidebar-entry
    selector: '[data-testid="sidebar-tool-sockscap"]'
    kind: interactive
  - id: module-panel
    selector: '[data-testid="plugin-tab-panel"][data-plugin-slug="sockscap"]'
    kind: display
    optional: true
  - id: panel
    selector: '[data-testid="sockscap-panel"]'
    aliases:
      - '[data-plugin-slug="sockscap"] [data-testid="sockscap-panel"]'
      - '[data-testid="plugin-tab-panel"][data-plugin-slug="sockscap"] [data-testid="sockscap-panel"]'
      - '[data-testid="sockscap-panel"][aria-busy="false"]'
    kind: display
  - id: locked-banner
    selector: '[data-testid="sockscap-locked-banner"]'
    kind: display
    optional: true       # shown only while capture is preparing/running/stopping
  - id: macos-setup-help
    selector: '[data-testid="sockscap-macos-setup-help"]'
    kind: interactive
    optional: true
  - id: macos-setup-status
    selector: '[data-testid="sockscap-macos-setup-status"]'
    aliases:
      - '[data-testid="sockscap-macos-setup-status"][data-installer-source="module"]'
    kind: display
    optional: true
  - id: macos-setup-close
    selector: '[data-testid="sockscap-macos-setup-close"]'
    kind: interactive
    optional: true
  - id: macos-setup-install
    selector: '[data-testid="sockscap-macos-setup-install"]'
    kind: interactive
    optional: true
  - id: macos-setup-error
    selector: '[data-testid="sockscap-macos-setup-error"]'
    kind: display
    optional: true
  - id: add-profile
    selector: '[data-testid="sockscap-add-profile"]'
    kind: interactive
  - id: start
    selector: '[data-testid="sockscap-start"]'
    kind: interactive
  - id: stop
    selector: '[data-testid="sockscap-stop"]'
    kind: interactive
    optional: true       # shown after a running/degraded start result
  - id: refresh-status
    selector: '[data-testid="sockscap-refresh-status"]'
    kind: interactive
  - id: recover
    selector: '[data-testid="sockscap-recover"]'
    kind: interactive
  - id: profile-section-toggle
    selector: '[data-testid="sockscap-section-profile-toggle"]'
    kind: interactive
  - id: scope-section-toggle
    selector: '[data-testid="sockscap-section-scope-toggle"]'
    kind: interactive
  - id: upstream-section-toggle
    selector: '[data-testid="sockscap-section-upstream-toggle"]'
    kind: interactive
  - id: upstream-kind
    selector: '[data-testid="sockscap-upstream-kind"]'
    kind: interactive
  - id: upstream-uuid
    selector: '[data-testid="sockscap-upstream-uuid"]'
    kind: interactive
  - id: upstream-uuid-store
    selector: '[data-testid="sockscap-upstream-uuid-store"]'
    kind: interactive
  - id: upstream-host
    selector: '[data-testid="sockscap-upstream-host"]'
    kind: interactive
  - id: upstream-port
    selector: '[data-testid="sockscap-upstream-port"]'
    kind: interactive
  - id: test-upstream
    selector: '[data-testid="sockscap-test-upstream"]'
    kind: interactive
  - id: share-link
    selector: '[data-testid="sockscap-sharelink-input"]'
    kind: interactive
    optional: true
  - id: import-share-link
    selector: '[data-testid="sockscap-sharelink-import"]'
    kind: interactive
    optional: true
  - id: rules-section-toggle
    selector: '[data-testid="sockscap-section-rules-toggle"]'
    kind: interactive
  - id: test-section-toggle
    selector: '[data-testid="sockscap-section-test-toggle"]'
    kind: interactive
  - id: gfwlist-section-toggle
    selector: '[data-testid="sockscap-section-gfwlist-toggle"]'
    kind: interactive
  - id: domains-toggle
    selector: '[data-testid="sockscap-domains-toggle"]'
    kind: interactive
  - id: tun-warning
    selector: '[data-testid="sockscap-tun-warning"]'
    kind: interactive
    optional: true       # only when a local TUN client is detected
  - id: tun-warning-dialog
    selector: '[data-testid="sockscap-tun-warning-dialog"]'
    kind: display
    optional: true       # opened from the conditional TUN warning icon
  - id: tun-warning-close
    selector: '[data-testid="sockscap-tun-warning-close"]'
    kind: interactive
    optional: true       # shown inside the conditional TUN warning dialog
  - id: launch-only-banner
    selector: '[data-testid="sockscap-launch-only-banner"]'
    kind: display
    optional: true       # Linux only when transparent capture is unavailable
  - id: rootless-mode
    selector: '[data-testid="sockscap-rootless-mode"]'
    kind: display
    optional: true       # Linux launch-only configuration summary
  - id: rootless-app-editor
    selector: '[data-testid="sockscap-rootless-app-editor"]'
    kind: display
    optional: true       # Linux launch-only command editor
  - id: rootless-command
    selector: '[data-testid="sockscap-rootless-command"]'
    kind: interactive
    optional: true       # accepts an executable path or a command resolved through PATH
  - id: rootless-arguments
    selector: '[data-testid="sockscap-rootless-arguments"]'
    kind: interactive
    optional: true       # shell-style argument input for the launch command
  - id: rootless-launch-mode
    selector: '[data-testid="sockscap-rootless-launch-mode"]'
    kind: interactive
    optional: true       # desktop application or integrated-terminal TUI launch
  - id: add-rootless-application
    selector: '[data-testid="sockscap-add-rootless-application"]'
    kind: interactive
    optional: true       # saves the command without starting capture
  - id: pick-linux-application
    selector: '[data-testid="sockscap-pick-linux-application"]'
    kind: interactive
    optional: true       # Linux desktop browse action; launch-only mode only fills the command
  - id: launch-application
    selector: '[data-testid^="sockscap-launch-app-"]'
    kind: interactive
    optional: true       # one control per configured app in Linux launch-only mode
  - id: stop-launched-application
    selector: '[data-testid^="sockscap-stop-launched-app-"]'
    kind: interactive
    optional: true       # replaces Launch while that app is running
  - id: linux-capture-state
    selector: '[data-testid="sockscap-linux-capture-state"]'
    kind: display
    optional: true       # only when the desktop backend reports Linux
  - id: root-prompt-dialog
    selector: '[data-testid="sockscap-root-prompt-dialog"]'
    kind: display
    optional: true       # only after Linux capture requests authorization
  - id: root-password-input
    selector: '[data-testid="sockscap-root-password-input"]'
    kind: interactive
    optional: true       # only after Linux capture requests authorization
  - id: root-prompt-submit
    selector: '[data-testid="sockscap-root-prompt-submit"]'
    kind: interactive
    optional: true       # only after Linux capture requests authorization
  - id: root-prompt-cancel
    selector: '[data-testid="sockscap-root-prompt-cancel"]'
    kind: interactive
    optional: true       # only after Linux capture requests authorization
  - id: root-prompt-close
    selector: '[data-testid="sockscap-root-prompt-close"]'
    kind: interactive
    optional: true       # only after Linux capture requests authorization
  - id: refresh-gfw
    selector: '[data-testid="sockscap-refresh-gfw"]'
    kind: interactive
    optional: true       # shown only while the GFWList rule mode is selected
  - id: import-gfw
    selector: '[data-testid="sockscap-import-gfw"]'
    kind: interactive
    optional: true       # shown inside the collapsible GFWList section
  - id: rules-editor
    selector: '[data-testid="sockscap-rules-editor"]'
    kind: display
    optional: true       # shown inside the collapsible rules section
  - id: block-quic
    selector: '[data-testid="sockscap-block-quic"]'
    kind: interactive
    optional: true       # shown inside the collapsible GFWList section
  - id: test-host
    selector: '[data-testid="sockscap-test-host"]'
    kind: interactive
  - id: test-target
    selector: '[data-testid="sockscap-test-target"]'
    kind: interactive
  - id: test-detail
    selector: '[data-testid="sockscap-test-detail"]'
    kind: display
    optional: true
  - id: test-detail-close
    selector: '[data-testid="sockscap-test-detail-close"]'
    kind: interactive
    optional: true
  - id: probe-fail-dialog
    selector: '[data-testid="sockscap-probe-fail-dialog"]'
    kind: display
    optional: true
  - id: probe-fail-force
    selector: '[data-testid="sockscap-probe-fail-force"]'
    kind: interactive
    optional: true
  - id: probe-fail-cancel
    selector: '[data-testid="sockscap-probe-fail-cancel"]'
    kind: interactive
    optional: true
  - id: helper-start
    selector: '[data-testid="sockscap-helper-start"]'
    kind: interactive
    optional: true       # privileged desktop helper; unavailable in browser preview
  - id: windivert-probe
    selector: '[data-testid="sockscap-windivert-probe"]'
    kind: interactive
    optional: true       # Windows-only helper diagnostic
-->

- 提供全局/按应用 TCP 路由、上游代理、GFWList、规则 dry-run、状态与流量统计的控制面板。
- 启用 SocksCap 后，Tools 标签加载模块前端和样式，测试目标在独立宿主计算实际决策并显示命中的规则。TC-MODULES-073 核对旧配置与规则进入签名宿主，停用再启用后继续命中同一规则。TC-MODULES-074 在 Browser 从停用占位进入商店，在同一标签验证启用、试算、再次停用及恢复试算。TC-MODULES-108 覆盖签名 SocksCap 宿主两版本在线更新、握手失败回退、版本/runtime 清理与保留 Vault 上游重装。
- TC-MODULES-080 从 macOS 原生面板启动针对单个程序的捕获，在等待系统批准时从商店停用。核对签名宿主、桥接进程、上游启动器、私有套接字、写锁和恢复记录。
- TC-MODULES-085 从 Windows 原生面板启动捕获，核对 WinDivert 损坏拒绝和提权辅助进程的宿主归属。停用后验证宿主退出、转发监听端口关闭和恢复日志清理，卸载后核对保留配置与版本目录。TC-MODULES-074 和 TC-MODULES-085 验证卸载后重新打开工具时显示安装入口，捕获启动按钮已移除。
- TC-MODULES-081 从邮件地址簿新增联系人并停用模块，逐阶段核对签名宿主、模块邮箱库中的联系人和旧缓存。重新启用后从写信界面选择联系人，再从地址簿删除同一条记录。
- TC-MODULES-083 从保存的账户打开附件，复核签名 Mail 模块写入的实际文件、关闭后删除的查看器副本及再次打开时的服务器请求数。TC-MAIL-STORAGE-01 核对该账户的附件缓存开关保存后恢复。
- TC-MODULES-075 验证上游 UUID 保存时的 Vault 设置、取消和续办。TC-MODULES-072 验证签名代理链接导入在完成首次 Vault 设置后继续保存端点。
- Linux 有权限时继续通过 nftables + cgroup v2 做透明 TCP 重定向；无 sudo、受限桌面容器等环境自动切换为“从 SocksCap 启动应用”的 loopback 捕获，不注入 HTTP_PROXY/ALL_PROXY 等代理变量（0.1.13 起由签名 SocksCap Linux 包携带并通过 `runtime/linux-capture` 校验暂存 `taomni-sockscap-trace-launcher`）。该模式只覆盖由面板启动的动态链接应用及其继承进程。
- 浏览器预览覆盖控制面板状态流转；内核捕获和原始目标恢复由 Rust 单元/集成验证覆盖。

---

## 25. Code Workspace 多语言 Build / Run / Debug

### 25.1 结构化执行目标与工具配置 🟡

<!-- feature
id: F25.1
status: partial
area: code-workspace/execution
components: [CodeWorkspaceTab, RunPanel, BuildPanel, TestsPanel, DebugPanel, BottomDock, WorkspaceBuildRunToolsDialog]
files:
  - src/components/sidebar/Sidebar.tsx
  - src/components/editor/CodeWorkspaceTab.tsx
  - src/components/editor/workspace/executionPlan.ts
  - src/components/editor/workspace/runConfigurationPersistence.ts
  - src/components/editor/workspace/panels/RunPanel.tsx
  - src/components/editor/workspace/panels/BuildPanel.tsx
  - src/components/editor/workspace/panels/TestsPanel.tsx
  - src/components/editor/workspace/panels/testResultTree.ts
  - src/components/editor/workspace/panels/BottomDock.tsx
  - src/components/editor/workspace/WorkspaceBuildRunToolsDialog.tsx
  - src/components/editor/workspace/dapDebugModel.ts
  - src/components/editor/workspace/dataBreakpointTarget.ts
  - src/components/editor/workspace/editorContextMenu.ts
  - src/components/editor/workspace/panels/DebugPanel.tsx
  - src/components/editor/workspace/useCodeDebugSession.ts
  - src/lib/editor/workspace.ts
  - src/lib/clipboard.ts
  - src/components/editor/workspace/useWorkspaceTreeClipboard.ts
  - src/components/editor/workspace/commands/treeClipboard.ts
  - src/components/editor/workspace/hooks/useTreeClipboardEvents.ts
  - src-tauri/src/config/platform/file_clipboard.rs
  - src-tauri/src/config/platform/unix_file_clipboard.rs
  - src-tauri/src/config/platform/windows_file_clipboard.rs
  - src-tauri/src/config/platform/macos_file_clipboard.rs
  - src/lib/terminal/commandInput.ts
  - src-tauri/src/lsp.rs
  - src-tauri/src/workspace_execution.rs
  - src-tauri/src/workspace/file_commands.rs
  - src-tauri/src/commands/workspace_writes.rs
  - src-tauri/src/test_results.rs
  - src-tauri/src/dap.rs
controls:
  - id: file-error
    selector: '[data-testid="code-workspace-file-error"]'
    kind: display
  - id: markdown-preview-surface
    selector: '[data-testid="code-workspace-markdown-preview"]'
    kind: interactive
  - id: markdown-preview-mode-edit
    selector: 'button[title="Edit"]'
    kind: interactive
  - id: markdown-preview-mode-preview
    selector: 'button[title="Preview"]'
    kind: interactive
  - id: markdown-preview-mode-split
    selector: 'button[title="Split"]'
    kind: interactive
  - id: markdown-preview-search
    selector: '[data-testid="markdown-preview-search"]'
    kind: display
  - id: markdown-preview-search-match
    selector: '[data-testid="markdown-search-match"]'
    kind: display
  - id: go-to-file-query
    selector: '[aria-label="Go to file"]'
    kind: interactive
  - id: markdown-preview-find-input
    selector: '[aria-label="Find in preview"]'
    kind: interactive
  - id: markdown-preview-find-next
    selector: '[aria-label="Next match"]'
    kind: interactive
  - id: markdown-preview-find-previous
    selector: '[aria-label="Previous match"]'
    kind: interactive
  - id: markdown-preview-find-close
    selector: '[aria-label="Close preview search"]'
    kind: interactive
  - id: markdown-preview-find-count
    selector: '[data-testid="markdown-search-count"]'
    kind: display
  - id: workspace
    selector: '[data-testid="code-workspace-tab"]'
    kind: display
  - id: git-panel-toggle
    selector: '[data-testid="code-workspace-git-panel-toggle"]'
    kind: interactive
    optional: true
    aliases: ['[data-testid="code-workspace-tool-rail-git"]']       # only enabled for a workspace with a detected Git root
  - id: tree-container
    selector: '[data-testid="code-workspace-tree"]'
    kind: display
    optional: true       # mounted with the workspace tree pane
  - id: debug-subtab-breakpoints
    selector: '[data-testid="debug-subtab-breakpoints"]'
    kind: interactive
    optional: true       # breakpoints sub-tab in the debug panel header
  - id: split-equalize
    selector: '[data-testid="code-workspace-split-equalize"]'
    kind: interactive
    optional: true       # header group renders once a split orientation exists
  - id: split-unsplit-all
    selector: '[data-testid="code-workspace-split-unsplit-all"]'
    kind: interactive
    optional: true
  - id: build-current-project
    selector: '[data-testid="code-workspace-build-project"]'
    kind: interactive
    optional: true       # enabled only when the workspace has a project root
  - id: run-current-target
    selector: '[data-testid="code-workspace-run-target"]'
    kind: interactive
    optional: true       # enabled only when the active file maps to a run configuration
  - id: active-run-configuration
    selector: '[data-testid="code-workspace-active-run-configuration"]'
    kind: interactive
    optional: true       # rendered when the active source file has multiple configurations
  - id: debug-current-target
    selector: '[data-testid="code-workspace-debug-target"]'
    kind: interactive
    optional: true       # desktop-only and requires an available adapter
  - id: bottom-dock
    selector: '[data-testid="code-workspace-bottom-dock"]'
    kind: display
    optional: true
  - id: bottom-dock-body
    selector: '[data-testid="code-workspace-bottom-dock-body"]'
    kind: display
    optional: true
  - id: bottom-dock-resize
    selector: '[data-testid="code-workspace-bottom-dock-resize"]'
    kind: interactive
    optional: true
  - id: project-resize-handle
    selector: '[data-testid="code-workspace-project-resize-handle"]'
    kind: interactive
    optional: true       # mounted while the project tree pane is open
  - id: run-tab
    selector: '[data-testid="code-workspace-bottom-tab-run"]'
    kind: interactive
  - id: build-tab
    selector: '[data-testid="code-workspace-bottom-tab-build"]'
    kind: interactive
  - id: tests-tab
    selector: '[data-testid="code-workspace-bottom-tab-tests"]'
    kind: interactive
  - id: debug-tab
    selector: '[data-testid="code-workspace-bottom-tab-debug"]'
    kind: interactive
  - id: bottom-tab-git               # ED-PARITY-018 Git tool window tab
    selector: '[data-testid="code-workspace-bottom-tab-git"]'
    aliases: ['[data-testid="code-workspace-bottom-tab-overflow-git"]']
    kind: interactive
    optional: true
  - id: bottom-tab-overflow
    selector: '[data-testid="code-workspace-bottom-tab-overflow"]'
    kind: interactive
    optional: true       # rendered only when dock tabs exceed the header width
  - id: bottom-tab-overflow-menu
    selector: '[data-testid="code-workspace-bottom-tab-overflow-menu"]'
    kind: display
    optional: true       # mounted while the overflow dropdown is open
  - id: bottom-tab-overflow-build
    selector: '[data-testid="code-workspace-bottom-tab-overflow-build"]'
    kind: interactive
    optional: true       # Build entry inside the overflow dropdown
  - id: bottom-tab-overflow-tests
    selector: '[data-testid="code-workspace-bottom-tab-overflow-tests"]'
    kind: interactive
    optional: true       # Tests entry inside the overflow dropdown
  - id: bottom-tab-overflow-debug
    selector: '[data-testid="code-workspace-bottom-tab-overflow-debug"]'
    kind: interactive
    optional: true       # Debug entry inside the overflow dropdown
  - id: run-panel
    selector: '[data-testid="code-workspace-run-panel"]'
    kind: display
  - id: custom-command
    selector: '[data-testid="run-panel-custom-command"]'
    kind: interactive
  - id: add-custom-task
    selector: '[data-testid="run-panel-add-custom-task"]'
    kind: interactive
  - id: custom-root
    selector: '[data-testid="run-panel-custom-root"]'
    kind: interactive
    optional: true       # rendered only for a multi-root workspace
  - id: configure-tools
    selector: '[data-testid="run-panel-configure-tools"]'
    kind: interactive
  - id: refresh-run-targets
    selector: '[data-testid="run-panel-refresh"]'
    kind: interactive
  - id: run-configuration
    selector: '[data-testid^="run-panel-configuration-run:"]'
    kind: interactive
    optional: true       # requires a language fixture with a detected run target
  - id: run-configuration-java-main
    selector: '[data-testid^="run-panel-configuration-java-main:"]'
    kind: interactive
    optional: true       # requires a Java source file with a discovered main class
  - id: run-configurations-root
    selector: '[data-testid^="run-panel-configurations-"]'
    kind: display
    optional: true       # rendered for each workspace root with execution targets
  - id: run-configuration-edit
    selector: '[data-testid^="run-panel-configuration-edit-run:"]'
    aliases:
      - '[data-testid^="run-panel-configuration-edit-java-main:"]'
    kind: interactive
    optional: true       # requires a language fixture with a detected run target
  - id: run-configuration-copy
    selector: '[data-testid^="run-panel-configuration-copy-run:"]'
    aliases:
      - '[data-testid^="run-panel-configuration-copy-java-main:"]'
    kind: interactive
    optional: true       # requires a language fixture with a detected run target
  - id: run-configuration-source
    selector: '[data-testid^="run-panel-configuration-source-"]'
    kind: display
    optional: true       # rendered for detected Run/Debug configurations
  - id: execution-diagnostics
    selector: '[data-testid="run-panel-execution-diagnostics"]'
    kind: display
    optional: true       # rendered when provider/shared configuration validation reports errors
  - id: run-configuration-editor
    selector: '[data-testid="run-configuration-editor"]'
    kind: display
    optional: true
  - id: run-configuration-name
    selector: '[data-testid="run-configuration-name"]'
    kind: interactive
    optional: true
  - id: run-configuration-cwd
    selector: '[data-testid="run-configuration-cwd"]'
    kind: interactive
    optional: true
  - id: run-configuration-args
    selector: '[data-testid="run-configuration-args"]'
    kind: interactive
    optional: true
  - id: run-configuration-vm-options
    selector: '[data-testid="run-configuration-vm-options"]'
    kind: interactive
    optional: true
  - id: run-configuration-env-file
    selector: '[data-testid="run-configuration-env-file"]'
    kind: interactive
    optional: true
  - id: run-configuration-before-launch
    selector: '[data-testid="run-configuration-before-launch"]'
    kind: display
    optional: true
  - id: run-configuration-env
    selector: '[data-testid="run-configuration-env"]'
    kind: interactive
    optional: true
  - id: run-configuration-save
    selector: '[data-testid="run-configuration-save"]'
    kind: interactive
    optional: true
  - id: run-configuration-reset
    selector: '[data-testid="run-configuration-reset"]'
    kind: interactive
    optional: true
  - id: run-configuration-delete
    selector: '[data-testid="run-configuration-delete"]'
    kind: interactive
    optional: true       # rendered only while editing a named copy
  - id: build-panel
    selector: '[data-testid="code-workspace-build-panel"]'
    kind: display
  - id: build-error
    selector: '[data-testid="build-panel-error"]'
    kind: display
    optional: true       # rendered only when target discovery fails
  - id: build-execution-error
    selector: '[data-testid="build-panel-execution-error"]'
    kind: display
    optional: true       # rendered only when a target exits unsuccessfully
  - id: build-project
    selector: '[data-testid="build-panel-build-project"]'
    kind: interactive
    optional: true       # enabled only after a build target is detected
  - id: rebuild-project
    selector: '[data-testid="build-panel-rebuild-project"]'
    kind: interactive
    optional: true       # currently available only for compatible Java tasks
  - id: refresh-build-targets
    selector: '[data-testid="build-panel-refresh"]'
    kind: interactive
  - id: build-target
    selector: '[data-testid^="build-panel-target-build:"]'
    kind: interactive
    optional: true       # requires a language fixture with a detected build target
  - id: tests-panel
    selector: '[data-testid="code-workspace-tests-panel"]'
    kind: display
  - id: tests-refresh
    selector: '[data-testid="tests-refresh"]'
    kind: interactive
    optional: true       # enabled only for an active Java source file
  - id: tests-load-results
    selector: '[data-testid="tests-load-results"]'
    kind: interactive
    optional: true       # enabled only for an active Java workspace root
  - id: tests-result-summary
    selector: '[data-testid="tests-result-summary"]'
    kind: display
    optional: true       # rendered after a report is loaded or ingestion fails
  - id: tests-result
    selector: '[data-testid^="tests-result-"]'
    kind: display
    optional: true       # requires a Surefire/Failsafe/Gradle JUnit report
  - id: tests-item
    selector: '[data-testid^="tests-item-"]'
    kind: display
    optional: true       # rendered after provider-backed Java test discovery
  - id: tests-run
    selector: '[data-testid^="tests-run-"]'
    kind: interactive
    optional: true       # rendered for each discovered test target
  - id: tests-rerun
    selector: '[data-testid^="tests-rerun-"]'
    kind: interactive
    optional: true       # requires a structured result and Maven/Gradle runner
  - id: tests-failure-details
    selector: '[data-testid^="tests-failure-details-"]'
    kind: interactive
    optional: true       # requires a failed result with provider details
  - id: debug-panel
    selector: '[data-testid="debug-panel"]'
    kind: display
  - id: debug-toolbar-resume          # ED-PARITY-025 IDEA TopToolbar3 (Rerun…Mute, More)
    selector: '[data-testid="debug-continue"]'
    kind: interactive
    optional: true       # enabled while a debug session is suspended
  - id: debug-subtab-console
    selector: '[data-testid="debug-subtab-console"]'
    kind: interactive
    optional: true
  - id: debug-console-output
    selector: '[data-testid="debug-console-output"]'
    kind: display
    optional: true
  - id: debug-frames-list              # ED-PARITY-025 IDEA Frames view (method:line, Class (package))
    selector: '[data-testid="debug-frames-list"]'
    kind: display
    optional: true       # frames exist only while suspended
  - id: debug-thread-select            # ED-PARITY-025 IDEA thread combo
    selector: '[data-testid="debug-thread-select"]'
    kind: display
    optional: true
  - id: debug-variables-tree           # ED-PARITY-025 merged watches + variables tree
    selector: '[data-testid="debug-variables-tree"]'
    kind: display
    optional: true
  - id: debug-watch-input              # Evaluate expression (Enter) or add a watch (Ctrl+Shift+Enter)
    selector: '[data-testid="debug-watch-input"]'
    kind: interactive
    optional: true
  - id: debug-evaluate-inline-result
    selector: '[data-testid="debug-evaluate-inline-result"]'
    kind: display
    optional: true       # rendered after an Enter evaluation while suspended
  - id: debug-breakpoint-popup         # ED-PARITY-025 IDEA breakpoint balloon
    selector: '[data-testid="debug-breakpoint-popup"]'
    kind: display
    optional: true
    aliases:
      - '[data-testid="debug-breakpoint-popup-title"]'
      - '[data-testid="debug-breakpoint-popup-log-stack"]'
      - '[data-testid="debug-breakpoint-popup-log-message"]:checked'
  - id: debug-breakpoint-popup-condition
    selector: '[data-testid="debug-breakpoint-popup-condition"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="debug-breakpoint-popup-condition"]:focus'
  - id: debug-breakpoint-popup-actions
    selector: '[data-testid="debug-breakpoint-popup-done"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="debug-breakpoint-popup-more"]'
  - id: debug-gutter-menu              # IDEA Add Breakpoint / Conditional / Logging menu
    selector: '[data-testid="debug-gutter-menu-add-conditional"]'
    kind: interactive
    optional: true
  - id: debug-breakpoints-dialog       # ED-PARITY-025 IDEA View Breakpoints dialog
    selector: '[data-testid="debug-breakpoints-dialog"]'
    kind: display
    optional: true
    aliases:
      - '[data-testid="debug-breakpoints-dialog-condition"]'
      - '[data-testid="debug-breakpoints-dialog-enabled-2"]:checked'
      - '[data-testid="debug-breakpoints-dialog-remove-once-hit"]:checked'
  - id: debug-breakpoints-dialog-tree
    selector: '[data-testid="debug-breakpoints-dialog-tree"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="debug-breakpoints-dialog-line"]'
      - '[data-testid="debug-breakpoints-dialog-line"][data-breakpoint-line="7"]'
  - id: debug-breakpoints-dialog-properties
    selector: '[data-testid="debug-breakpoints-dialog-suspend"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="debug-breakpoints-dialog-log-stack"]'
      - '[data-testid="debug-breakpoints-dialog-remove-once-hit"]'
  - id: debug-breakpoints-dialog-done
    selector: '[data-testid="debug-breakpoints-dialog-done"]'
    kind: interactive
    optional: true
  - id: debug-stop
    selector: '[data-testid="debug-stop"]'
    kind: interactive
    optional: true       # enabled while a debug adapter session is active
  - id: debug-current-line
    selector: '.taomni-debug-current-line'
    kind: display
    optional: true       # CodeMirror decoration for the stopped stack frame
  - id: debug-active-configuration
    selector: '[data-testid="debug-active-configuration"]'
    kind: interactive
    optional: true       # rendered when the active source has a Run/Debug configuration
  - id: debug-configuration-diagnostic
    selector: '[data-testid="debug-configuration-diagnostic"]'
    kind: display
    optional: true       # rendered when the selected configuration cannot be debugged
  - id: debug-active-session
    selector: '[data-testid="debug-active-session"]'
    kind: interactive
    optional: true       # rendered while a compound Debug launch has multiple child sessions
  - id: debug-breakpoint-mode
    selector: '[data-testid^="debug-breakpoint-mode-"]'
    kind: interactive
    optional: true       # rendered while editing a source breakpoint and the adapter advertises source modes
  - id: debug-function-breakpoints
    selector: '[data-testid="debug-function-breakpoints"]'
    kind: display
  - id: debug-function-breakpoint-input
    selector: '[data-testid="debug-function-breakpoint-input"]'
    kind: interactive
  - id: debug-function-breakpoint-add
    selector: '[data-testid="debug-function-breakpoint-add"]'
    kind: interactive
  - id: debug-function-breakpoint-row
    selector: '[data-testid="debug-function-breakpoint-row"]'
    kind: display
    optional: true       # rendered after a function/method breakpoint is saved
  - id: debug-function-breakpoint-enabled
    selector: '[data-testid^="debug-function-breakpoint-enabled-"]'
    kind: interactive
    optional: true       # rendered for each saved function/method breakpoint
  - id: debug-function-breakpoint-edit
    selector: '[data-testid^="debug-function-breakpoint-edit-"]'
    kind: interactive
    optional: true       # rendered for each saved function/method breakpoint
  - id: debug-function-breakpoint-condition
    selector: '[data-testid^="debug-function-breakpoint-condition-"]'
    kind: interactive
    optional: true       # rendered while editing a function/method breakpoint
  - id: debug-function-breakpoint-hit
    selector: '[data-testid^="debug-function-breakpoint-hit-"]'
    kind: interactive
    optional: true       # rendered while editing a function/method breakpoint
  - id: debug-function-breakpoint-remove
    selector: '[data-testid^="debug-function-breakpoint-remove-"]'
    kind: interactive
    optional: true       # rendered for each saved function/method breakpoint
  - id: debug-function-breakpoint-binding
    selector: '[data-testid^="debug-function-breakpoint-binding-"]'
    kind: display
    optional: true       # requires a live adapter with a pending or failed binding
  - id: debug-function-breakpoint-unsupported
    selector: '[data-testid="debug-function-breakpoint-unsupported"]'
    kind: display
    optional: true       # requires a live adapter without function-breakpoint support
  - id: debug-instruction-breakpoints
    selector: '[data-testid="debug-instruction-breakpoints"]'
    kind: display
    optional: true       # rendered in the native adapter breakpoint surface
  - id: debug-instruction-breakpoint-reference
    selector: '[data-testid="debug-instruction-breakpoint-reference"]'
    kind: interactive
    optional: true       # enabled only with supportsInstructionBreakpoints
  - id: debug-instruction-breakpoint-offset
    selector: '[data-testid="debug-instruction-breakpoint-offset"]'
    kind: interactive
    optional: true       # enabled only with supportsInstructionBreakpoints
  - id: debug-instruction-breakpoint-mode
    selector: '[data-testid="debug-instruction-breakpoint-mode"]'
    kind: interactive
    optional: true       # requires an adapter-advertised instruction mode
  - id: debug-instruction-breakpoint-add
    selector: '[data-testid="debug-instruction-breakpoint-add"]'
    kind: interactive
    optional: true       # enabled only with supportsInstructionBreakpoints
  - id: debug-instruction-breakpoint-notice
    selector: '[data-testid="debug-instruction-breakpoint-notice"]'
    kind: display
    optional: true       # rendered after invalid or duplicate input
  - id: debug-instruction-breakpoint-unsupported
    selector: '[data-testid="debug-instruction-breakpoint-unsupported"]'
    kind: display
    optional: true       # requires a live adapter without instruction support
  - id: debug-instruction-breakpoint-row
    selector: '[data-testid="debug-instruction-breakpoint-row"]'
    kind: display
    optional: true       # rendered after an instruction breakpoint is saved
  - id: debug-instruction-breakpoint-enabled
    selector: '[data-testid^="debug-instruction-breakpoint-enabled-"]'
    kind: interactive
    optional: true       # rendered for each saved instruction breakpoint
  - id: debug-instruction-breakpoint-edit
    selector: '[data-testid^="debug-instruction-breakpoint-edit-"]'
    kind: interactive
    optional: true       # rendered for each saved instruction breakpoint
  - id: debug-instruction-breakpoint-condition
    selector: '[data-testid^="debug-instruction-breakpoint-condition-"]'
    kind: interactive
    optional: true       # rendered while editing an instruction breakpoint
  - id: debug-instruction-breakpoint-hit
    selector: '[data-testid^="debug-instruction-breakpoint-hit-"]'
    kind: interactive
    optional: true       # rendered while editing an instruction breakpoint
  - id: debug-instruction-breakpoint-row-mode
    selector: '[data-testid^="debug-instruction-breakpoint-row-mode-"]'
    kind: interactive
    optional: true       # requires an adapter-advertised instruction mode
  - id: debug-instruction-breakpoint-remove
    selector: '[data-testid^="debug-instruction-breakpoint-remove-"]'
    kind: interactive
    optional: true       # rendered for each saved instruction breakpoint
  - id: debug-instruction-breakpoint-binding
    selector: '[data-testid^="debug-instruction-breakpoint-binding-"]'
    kind: display
    optional: true       # requires a live pending or failed adapter binding
  - id: debug-memory-disassembly
    selector: '[data-testid="debug-memory-disassembly"]'
    kind: display
    optional: true       # rendered in the native debug memory surface
  - id: debug-memory-unsupported
    selector: '[data-testid="debug-memory-unsupported"]'
    kind: display
    optional: true       # requires a live adapter without memory/disassembly support
  - id: debug-memory-reference
    selector: '[data-testid="debug-memory-reference"]'
    kind: interactive
    optional: true       # requires a live adapter advertising a memory/disassembly request
  - id: debug-memory-offset
    selector: '[data-testid="debug-memory-offset"]'
    kind: interactive
    optional: true       # memory reads/writes support signed offsets
  - id: debug-memory-count
    selector: '[data-testid="debug-memory-count"]'
    kind: interactive
    optional: true       # requires supportsReadMemoryRequest
  - id: debug-memory-read
    selector: '[data-testid="debug-memory-read"]'
    kind: interactive
    optional: true       # requires supportsReadMemoryRequest
  - id: debug-memory-result
    selector: '[data-testid="debug-memory-result"]'
    kind: display
    optional: true       # rendered after a successful readMemory response
  - id: debug-memory-write-data
    selector: '[data-testid="debug-memory-write-data"]'
    kind: interactive
    optional: true       # requires supportsWriteMemoryRequest
  - id: debug-memory-write
    selector: '[data-testid="debug-memory-write"]'
    kind: interactive
    optional: true       # requires supportsWriteMemoryRequest
  - id: debug-memory-write-status
    selector: '[data-testid="debug-memory-write-status"]'
    kind: display
    optional: true       # rendered after a writeMemory response
  - id: debug-disassemble-offset
    selector: '[data-testid="debug-disassemble-offset"]'
    kind: interactive
    optional: true       # requires supportsDisassembleRequest
  - id: debug-disassemble-instruction-offset
    selector: '[data-testid="debug-disassemble-instruction-offset"]'
    kind: interactive
    optional: true       # supports adapter-defined instruction offsets
  - id: debug-disassemble-count
    selector: '[data-testid="debug-disassemble-count"]'
    kind: interactive
    optional: true       # requires supportsDisassembleRequest
  - id: debug-disassemble-resolve-symbols
    selector: '[data-testid="debug-disassemble-resolve-symbols"]'
    kind: interactive
    optional: true       # requires supportsDisassembleRequest
  - id: debug-disassemble
    selector: '[data-testid="debug-disassemble"]'
    kind: interactive
    optional: true       # requires supportsDisassembleRequest
  - id: debug-disassembly-output
    selector: '[data-testid="debug-disassembly-output"]'
    kind: display
    optional: true       # rendered after a successful disassemble response
  - id: debug-disassembly-row
    selector: '[data-testid="debug-disassembly-row"]'
    kind: display
    optional: true       # rendered for each returned instruction
  - id: debug-memory-notice
    selector: '[data-testid="debug-memory-notice"]'
    kind: display
    optional: true       # rendered after validation or adapter errors
  - id: debug-data-breakpoints
    selector: '[data-testid="debug-data-breakpoints"]'
    kind: display
  - id: debug-data-breakpoint-mode
    selector: '[data-testid="debug-data-breakpoint-mode"]'
    kind: interactive
    optional: true       # rendered when the active adapter advertises data breakpoint modes
  - id: debug-data-breakpoint-create
    selector: '[data-testid="debug-data-breakpoint-create"]'
    kind: display
    optional: true       # rendered while stopped with supportsDataBreakpoints
  - id: debug-data-breakpoint-target
    selector: '[data-testid="debug-data-breakpoint-target"]'
    kind: interactive
    optional: true       # rendered for manual expression/address discovery
  - id: debug-data-breakpoint-bytes
    selector: '[data-testid="debug-data-breakpoint-bytes"]'
    kind: interactive
    optional: true       # requires supportsDataBreakpointBytes
  - id: debug-data-breakpoint-as-address
    selector: '[data-testid="debug-data-breakpoint-as-address"]'
    kind: interactive
    optional: true       # requires supportsDataBreakpointBytes
  - id: debug-data-breakpoint-add
    selector: '[data-testid="debug-data-breakpoint-add"]'
    kind: interactive
    optional: true       # rendered for manual expression/address discovery
  - id: debug-data-breakpoint-create-notice
    selector: '[data-testid="debug-data-breakpoint-create-notice"]'
    kind: display
    optional: true       # rendered after manual discovery succeeds or fails
  - id: debug-data-breakpoint-row
    selector: '[data-testid="debug-data-breakpoint-row"]'
    kind: display
    optional: true       # rendered after an adapter has resolved a data breakpoint
  - id: debug-data-breakpoint-enabled
    selector: '[data-testid^="debug-data-breakpoint-enabled-"]'
    kind: interactive
    optional: true       # rendered for each resolved data breakpoint
  - id: debug-data-breakpoint-access
    selector: '[data-testid^="debug-data-breakpoint-access-"]'
    kind: interactive
    optional: true       # requires adapter-advertised access modes
  - id: debug-data-breakpoint-edit
    selector: '[data-testid^="debug-data-breakpoint-edit-"]'
    kind: interactive
    optional: true       # rendered for each resolved data breakpoint
  - id: debug-data-breakpoint-condition
    selector: '[data-testid^="debug-data-breakpoint-condition-"]'
    kind: interactive
    optional: true       # rendered while editing a resolved data breakpoint
  - id: debug-data-breakpoint-hit
    selector: '[data-testid^="debug-data-breakpoint-hit-"]'
    kind: interactive
    optional: true       # rendered while editing a resolved data breakpoint
  - id: debug-data-breakpoint-remove
    selector: '[data-testid^="debug-data-breakpoint-remove-"]'
    kind: interactive
    optional: true       # rendered for each resolved data breakpoint
  - id: debug-data-breakpoint-binding
    selector: '[data-testid^="debug-data-breakpoint-binding-"]'
    kind: display
    optional: true       # requires a live adapter with a pending or failed binding
  - id: debug-data-breakpoint-scope
    selector: '[data-testid^="debug-data-breakpoint-scope-"]'
    kind: display
    optional: true       # rendered for each adapter- or session-scoped data id
  - id: debug-data-breakpoint-unsupported
    selector: '[data-testid="debug-data-breakpoint-unsupported"]'
    kind: display
    optional: true       # requires saved data ids and an unsupported live adapter
  - id: debug-variable-data-breakpoint
    selector: '[data-testid="debug-variable-data-breakpoint"]'
    kind: interactive
    optional: true       # requires a supported adapter stopped on a variable or watch expression
  - id: editor-context-add-data-breakpoint
    selector: '[data-testid="editor-context-add-data-breakpoint"]'
    kind: interactive
    optional: true       # rendered on a recognized field declaration during a stopped supported session
  - id: debug-data-breakpoint-notice
    selector: '[data-testid="debug-data-breakpoint-notice"]'
    kind: display
    optional: true       # rendered after live adapter discovery succeeds or fails
  - id: debug-exception-breakpoints
    selector: '[data-testid="debug-exception-breakpoints"]'
    kind: display
    optional: true       # requires a live adapter advertising exception filters
  - id: debug-exception-breakpoint-row
    selector: '[data-testid="debug-exception-breakpoint-row"]'
    kind: display
    optional: true       # rendered for each adapter-advertised exception filter
  - id: debug-exception-breakpoint-enabled
    selector: '[data-testid^="debug-exception-breakpoint-enabled-"]'
    kind: interactive
    optional: true       # rendered for each adapter-advertised exception filter
  - id: debug-exception-breakpoint-condition
    selector: '[data-testid^="debug-exception-breakpoint-condition-"]'
    kind: interactive
    optional: true       # requires supportsExceptionFilterOptions and a conditional filter
  - id: debug-exception-breakpoint-mode
    selector: '[data-testid^="debug-exception-breakpoint-mode-"]'
    kind: interactive
    optional: true       # requires supportsExceptionFilterOptions and an exception breakpoint mode
  - id: debug-exception-breakpoint-binding
    selector: '[data-testid^="debug-exception-breakpoint-binding-"]'
    kind: display
    optional: true       # requires a live adapter with a pending or failed binding
  - id: debug-exception-rules
    selector: '[data-testid="debug-exception-rules"]'
    kind: display
    optional: true       # requires a live adapter advertising exception filters
  - id: debug-exception-rule-input
    selector: '[data-testid="debug-exception-rule-input"]'
    kind: interactive
    optional: true       # requires supportsExceptionOptions
  - id: debug-exception-rule-add
    selector: '[data-testid="debug-exception-rule-add"]'
    kind: interactive
    optional: true       # requires supportsExceptionOptions and a non-empty pattern
  - id: debug-exception-rule-unsupported
    selector: '[data-testid="debug-exception-rule-unsupported"]'
    kind: display
    optional: true       # requires exception filters without supportsExceptionOptions
  - id: debug-exception-rule-row
    selector: '[data-testid="debug-exception-rule-row"]'
    kind: display
    optional: true       # rendered for each saved adapter-scoped exception path rule
  - id: debug-exception-rule-enabled
    selector: '[data-testid^="debug-exception-rule-enabled-"]'
    kind: interactive
    optional: true       # rendered for each saved exception path rule
  - id: debug-exception-rule-mode
    selector: '[data-testid^="debug-exception-rule-mode-"]'
    kind: interactive
    optional: true       # rendered for each saved exception path rule
  - id: debug-exception-rule-edit
    selector: '[data-testid^="debug-exception-rule-edit-"]'
    kind: interactive
    optional: true       # rendered for each saved exception path rule
  - id: debug-exception-rule-remove
    selector: '[data-testid^="debug-exception-rule-remove-"]'
    kind: interactive
    optional: true       # rendered for each saved exception path rule
  - id: debug-exception-rule-binding
    selector: '[data-testid^="debug-exception-rule-binding-"]'
    kind: display
    optional: true       # requires a pending, failed, or unsupported live binding
  - id: debug-exception-rule-path-names
    selector: '[data-testid^="debug-exception-rule-path-names-"]'
    kind: interactive
    optional: true       # rendered while editing an exception path rule
  - id: debug-exception-rule-path-exclude
    selector: '[data-testid^="debug-exception-rule-path-exclude-"]'
    kind: interactive
    optional: true       # rendered while editing an exception path rule
  - id: debug-exception-rule-path-remove
    selector: '[data-testid^="debug-exception-rule-path-remove-"]'
    kind: interactive
    optional: true       # rendered while editing an exception path rule
  - id: debug-exception-rule-path-input
    selector: '[data-testid^="debug-exception-rule-path-input-"]'
    kind: interactive
    optional: true       # rendered while editing an exception path rule
  - id: debug-exception-rule-path-add
    selector: '[data-testid^="debug-exception-rule-path-add-"]'
    kind: interactive
    optional: true       # rendered while editing an exception path rule
  - id: tools-dialog
    selector: '[data-testid="workspace-build-run-tools-dialog"]'
    kind: display
  - id: tools-close
    selector: '[data-testid="workspace-build-run-tools-close"]'
    kind: interactive
  - id: tools-cancel
    selector: '[data-testid="workspace-build-run-tools-cancel"]'
    kind: interactive
  - id: tools-save
    selector: '[data-testid="workspace-build-run-tools-save"]'
    kind: interactive
  - id: tool-cargo
    selector: '[data-testid="workspace-tool-cargo"]'
    kind: interactive
  - id: tool-go
    selector: '[data-testid="workspace-tool-go"]'
    kind: interactive
  - id: tool-node
    selector: '[data-testid="workspace-tool-node"]'
    kind: interactive
  - id: tool-npm
    selector: '[data-testid="workspace-tool-npm"]'
    kind: interactive
  - id: tool-pnpm
    selector: '[data-testid="workspace-tool-pnpm"]'
    kind: interactive
  - id: tool-yarn
    selector: '[data-testid="workspace-tool-yarn"]'
    kind: interactive
  - id: tool-python
    selector: '[data-testid="workspace-tool-python"]'
    kind: interactive
  - id: tool-cmake
    selector: '[data-testid="workspace-tool-cmake"]'
    kind: interactive
  - id: tool-dotnet
    selector: '[data-testid="workspace-tool-dotnet"]'
    kind: interactive
  - id: tool-maven
    selector: '[data-testid="workspace-tool-maven"]'
    kind: interactive
  - id: tool-gradle
    selector: '[data-testid="workspace-tool-gradle"]'
    kind: interactive
  - id: tool-sbt
    selector: '[data-testid="workspace-tool-sbt"]'
    kind: interactive
  - id: tool-swift
    selector: '[data-testid="workspace-tool-swift"]'
    kind: interactive
  - id: tool-lldb-dap
    selector: '[data-testid="workspace-tool-lldbDap"]'
    kind: interactive
  - id: tool-delve
    selector: '[data-testid="workspace-tool-delve"]'
    kind: interactive
  - id: tool-debugpy
    selector: '[data-testid="workspace-tool-debugpy"]'
    kind: interactive
  - id: tool-js-debug
    selector: '[data-testid="workspace-tool-jsDebug"]'
    kind: interactive
  - id: tool-netcoredbg
    selector: '[data-testid="workspace-tool-netcoredbg"]'
    kind: interactive
  - id: maven-jvm-args
    selector: '[data-testid="workspace-maven-run-jvm-args"]'
    kind: interactive
  - id: inherit-maven-argline
    selector: '[data-testid="workspace-maven-inherit-argline"]'
    kind: interactive
  - id: step-filters-enabled
    selector: '[data-testid="workspace-debug-step-filters-enabled"]'
    kind: interactive
  - id: step-filter-patterns
    selector: '[data-testid="workspace-debug-step-filter-patterns"]'
    kind: interactive
    optional: true
  - id: skip-synthetics
    selector: '[data-testid="workspace-debug-skip-synthetics"]'
    kind: interactive
    optional: true
  - id: skip-static-init
    selector: '[data-testid="workspace-debug-skip-static-init"]'
    kind: interactive
    optional: true
  - id: skip-constructors
    selector: '[data-testid="workspace-debug-skip-constructors"]'
    kind: interactive
    optional: true
  - id: split-sync-scroll
    selector: '[data-testid="code-workspace-split-sync-scroll"]'
    kind: interactive
    optional: true
  - id: split-right
    selector: '[data-testid="code-workspace-split-right"]'
    kind: interactive
    optional: true       # rendered on the editor toolbar; enabled with an open buffer
  - id: quick-doc-resize-handle
    selector: '[data-testid="code-workspace-quick-doc-resize-handle"]'
    kind: interactive
    optional: true       # mounted only while Quick Documentation is open
  - id: debug-split-resize-handle
    selector: '[data-testid="debug-split-resize-handle"]'
    kind: interactive
    optional: true       # mounted only while a live debugger session has a dual-column view
  - id: keymap-settings-dialog
    selector: '[data-testid="workspace-keymap-settings-dialog"]'
    kind: display
    optional: true       # §8.18.2 Keymap settings surface
  - id: references-panel-show-more
    selector: '[data-testid="references-show-more"]'
    kind: interactive
    optional: true       # §8.18.7 batched usages continuation
  - id: references-pin-toggle
    selector: '[data-testid="references-pin-toggle"]'
    kind: interactive
    optional: true
  - id: references-rerun
    selector: '[data-testid="references-rerun"]'
    kind: interactive
    optional: true
-->

- 后端统一发现项目、结构化 Build/Run/Debug 目标和工具可用性；项目 wrapper 优先于 workspace override 和 PATH，缺失工具提供明确安装提示。
- Run/Build 面板区分一等运行配置/构建目标与兼容任务；Build 按依赖拓扑串行执行并失败即停；命名 Run/Debug 配置的 program/VM args、env、dotenv、cwd、Before launch 与活动选择按 workspace 和源文件本地保存。
- 顶部 Run/Debug 随当前文件能力启用，内置 argv 按实际终端 shell 安全渲染；DAP 支持 stdio 与托管 TCP adapter 生命周期。
- 当前为部分完成：Rust/Go/Python/Node/Swift 已接入首批 Run/Debug，CMake/.NET/JVM provider 仍有 artifact、BSP/DAP 和跨平台 native smoke 待补；仓库 shared configuration、嵌套 compound Run/Debug、多 DAP 子会话选择、组级 Stop/Restart 与 `parallel`/`stopOnFailure` 已形成代码闭环。标准 source/function/data/exception breakpoints 已覆盖 adapter scope、条件、Mute/Remove All、configurationDone 前同步和绑定状态；exception filters 同时兼容 `filters` 与 capability-gated `filterOptions`，支持 `exceptionOptions` 的 adapter 还可管理持久化异常树路径、排除段及 caught/uncaught break mode。Maven Surefire/Failsafe 与 Gradle JUnit XML 已形成结构化结果、失败详情/定位/重跑闭环；IDEA 专有断点属性、coverage 和完整 adapter 矩阵仍未完成。

### 25.5 编辑器工作台壳层（tree / split / switcher / keymap surface）🟡

Compact 目录只预加载可见行，并限制刷新期间的原生并发；`TC-WS-057` 保护 Home 形状目录中的压缩路径浏览、展开恢复与视图切换。

`TC-IDE-C8-08-code-style-dialog-lifecycle-browser` 保护 Code Style 从关闭状态打开、修改方案后重开及继续编辑同一个 dirty buffer 的生命周期。

`TC-IDE-PARITY-024-04-terminal-readline-margin-native` 在 Linux 真实 Bash PTY 中保护一行及两行右边界提示符的就绪、未提交输入非就绪和工具窗移动后的独立输出；024-03 继续覆盖三平台移动。

<!-- feature
id: F25.5
status: partial
area: code-workspace/editor-shell
components: [CodeWorkspaceTab, UndoWorkspaceEditConfirmDialog, WorkspaceTabPolicySettingsDialog, EditorGroup, HighlightingWidget, FileTreePane, TabSwitcher, Breadcrumbs, KeymapSettingsDialog, ClipboardHistoryPopup, ProjectFactsStatusBadge, TodosBookmarksPanel, EditorCompareDialog, LocalHistoryDialog, FileEncodingDialog, AutoImportSettingsDialog, AutoImportCandidateDialog, FileTemplateSettingsDialog, NewJavaClassDialog, RefactorRecoveryReviewDialog]
files:
  - src/components/editor/workspace/CodeMirrorHost.tsx
  - src/components/editor/workspace/host/appearance.ts
  - src/components/editor/workspace/views/WorkspaceShellView.tsx
  - src/components/editor/workspace/liveTemplates.ts
  - src/components/editor/workspace/editorSearchPanel.ts
  - src/components/editor/workspace/lspHyperlink.ts
  - src/components/editor/workspace/hooks/useWorkspaceHostFiles.ts
  - src/components/workspace/useWorkspaceCodeHost.ts
  - src/lib/workspaceFileTarget.ts
  - src/components/editor/CodeWorkspaceTab.tsx
  - src/components/editor/workspace/UndoWorkspaceEditConfirmDialog.tsx
  - src/components/editor/workspace/RefactorRecoveryReviewDialog.tsx
  - src/components/editor/workspace/refactorPlan.ts
  - src/components/editor/workspace/refactorRecoveryController.ts
  - src/components/editor/workspace/FileEncodingDialog.tsx
  - src/components/editor/workspace/WorkspaceTabPolicySettingsDialog.tsx
  - src/components/editor/workspace/Breadcrumbs.tsx
  - src/components/editor/workspace/ProjectFactsStatusBadge.tsx
  - src/hooks/useProjectDescriptorDiscovery.ts
  - src/lib/editor/workspace/changes.ts
  - src/components/editor/workspace/hooks/useWorkspaceGitDecorations.ts
  - src/components/editor/workspace/EditorGroup.tsx
  - src/components/editor/workspace/HighlightingWidget.tsx
  - src/components/editor/workspace/FileTreePane.tsx
  - src/components/editor/workspace/ProjectTree.tsx
  - src/components/editor/workspace/ProjectTree.css
  - src/components/editor/workspace/projectTreeNavigation.ts
  - src/components/editor/workspace/useWorkspaceFileActions.ts
  - src/components/editor/workspace/useWorkspaceTreeData.ts
  - src/components/editor/workspace/TabSwitcher.tsx
  - src/components/editor/workspace/KeymapSettingsDialog.tsx
  - src/components/editor/workspace/ShortcutKeyCaps.tsx
  - src/components/editor/workspace/panels/ToolWindowRail.tsx
  - src/components/editor/workspace/panels/WorkspaceTerminalTool.tsx
  - src/components/editor/workspace/views/toolWindowChrome.tsx
  - src/components/editor/workspace/workspaceHostIntegration.tsx
  - src/components/editor/workspace/workspaceNavigationBar.ts
  - src/components/editor/workspace/fileTypeIcon.tsx
  - src/components/editor/workspace/importFold.ts
  - src/components/editor/workspace/GoToLineDialog.tsx
  - src/components/editor/workspace/languageServiceReadiness.ts
  - src/components/editor/workspace/CodeInsightNotice.tsx
  - src/components/editor/workspace/javaSyntaxOutline.ts
  - src/components/editor/workspace/structuralSearchTemplates.ts
  - src/components/editor/workspace/KeymapMigrationNotice.tsx
  - src/components/editor/workspace/useFocusReturn.ts
  - src/components/editor/workspace/workspaceKeymapPlatform.ts
  - src/components/editor/workspace/ClipboardHistoryPopup.tsx
  - src/components/editor/workspace/panels/TodosBookmarksPanel.tsx
  - src/components/editor/workspace/todoBookmarks.ts
  - src/components/editor/workspace/EditorCompareDialog.tsx
  - src/components/editor/workspace/LocalHistoryDialog.tsx
  - src/components/editor/workspace/editorCompareModel.ts
  - src/components/editor/workspace/AutoImportSettingsDialog.tsx
  - src/components/editor/workspace/CodeStyleSettingsDialog.tsx
  - src/components/editor/workspace/AutoImportCandidateDialog.tsx
  - src/components/editor/workspace/FileTemplateSettingsDialog.tsx
  - src/components/editor/workspace/NewJavaClassDialog.tsx
controls:
  - id: code-style-dialog
    selector: '[data-testid="workspace-code-style-dialog"]'
    kind: display
  - id: code-style-default-scheme
    selector: '[data-testid="code-style-scheme-row-default"]'
    kind: display
  - id: code-style-copy
    selector: '[data-testid="code-style-copy"]'
    kind: interactive
  - id: code-style-tab-size
    selector: '[data-testid="code-style-field-tabSize"]'
    kind: interactive
  - id: code-style-close
    selector: '[data-testid="code-style-close"]'
    kind: interactive
  - id: editor-find-panel
    selector: '[data-testid="code-workspace-editor-search"]'
    kind: display
  - id: editor-find-input
    selector: '[data-testid="code-workspace-editor-search"] input[name="search"]'
    kind: interactive
  - id: editor-replace-input
    selector: '[data-testid="code-workspace-editor-search"] input[name="replace"]'
    kind: interactive
  - id: editor-find-expand
    selector: '[data-testid="code-workspace-editor-search"] button[aria-label="Show replace"]'
    kind: interactive
  - id: editor-find-more
    selector: '[data-testid="code-workspace-editor-search"] button[aria-label="More search options"]'
    kind: interactive
  - id: editor-find-count
    selector: '[data-testid="code-workspace-editor-search"] .cm-workspace-search-status'
    kind: display
  - id: editor-find-close
    selector: '[data-testid="code-workspace-editor-search"] button[aria-label="Close find and replace"]'
    kind: interactive
  - id: tree-add-folder
    selector: '[data-testid="code-workspace-tree-add-folder"]'
    kind: interactive
    optional: true       # opens the folder prompt (browser VFS / native dialog)
  - id: tree-pane
    selector: '[data-testid="code-workspace-tree-pane"]'
    kind: display
    optional: true       # focusable project tree container
  - id: tree-root-row                 # expands a workspace root before listing children
    selector: '[data-testid="code-workspace-tree-root"]'
    kind: interactive
    optional: true
    note: 'Issue 792 copy-drop root target: data-root-id + data-root-path + data-tree-kind=root; hover is data-drop-target=true. TC-WS-087/088 use synthetic HTML5/Tauri entries, not physical OS gestures.'
  - id: tree-file-row                  # rows render via a shared component; exact id varies per file
    selector: '[data-testid="code-workspace-tree-file"]'
    kind: interactive
    optional: true
  - id: tree-dir-row
    selector: '[data-testid="code-workspace-tree-dir"]'
    kind: interactive
    optional: true       # directory rows; cases refine with [data-path="..."] (C8-07)
    note: 'Issue 792 directory target: data-root-id + data-path + data-tree-kind=dir determine destination independently of selection; data-drop-target=true is cleared on leave/drop.'
  - id: tree-view                     # IDEA "Project ▾" view selector (Project / Project Files)
    selector: '[data-testid="code-workspace-tree-view-selector"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="code-workspace-tree-view-project"]'
      - '[data-testid="code-workspace-tree-view-project-files"]'
  - id: tree-new-menu                 # IDEA title action New (+): File, Directory, Open File…, Add Folder…
    selector: '[data-testid="code-workspace-tree-new"]'
    kind: interactive
    optional: true
  - id: tree-open-file
    selector: '[data-testid="code-workspace-tree-open-file"]'
    kind: interactive
    optional: true       # New (+) menu item and empty-workspace entry point
  - id: tree-options-appearance       # ⋮ Options › Appearance: Details, Compact Directories, zoom
    selector: '[data-testid="code-workspace-tree-menu-appearance"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="code-workspace-tree-menu-details"]'
      - '[data-testid="code-workspace-tree-menu-compact"]'
      - '[data-testid="code-workspace-tree-zoom-in"]'
      - '[data-testid="code-workspace-tree-zoom-out"]'
      - '[data-testid="code-workspace-tree-zoom-reset"]'
  - id: tree-options                  # IDEA ⋮ Options and − Hide title actions
    selector: '[data-testid="code-workspace-tree-toolbar-more"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="code-workspace-tree-collapse"]'
      - '[data-testid="code-workspace-tree-menu-expand-all"]'
  - id: tree-speed-search             # IDEA speed search: typing in the tree opens it
    selector: '[data-testid="code-workspace-tree-speed-search"]'
    kind: display
    optional: true
  - id: tree-speed-search-close
    selector: '[data-testid="code-workspace-tree-speed-search-close"]'
    kind: interactive
    optional: true
  - id: tree-row-details              # root location and Appearance › Details (time, size)
    selector: '[data-testid="code-workspace-tree-root-path"]'
    kind: display
    optional: true
    aliases:
      - '[data-testid="code-workspace-tree-file-details"]'
      - '[data-testid="code-workspace-tree-empty"]'
  - id: new-java-class-package
    selector: '[data-testid="new-java-class-package"]'
    kind: display
    optional: true       # derived package summary inside the New Java Class dialog
  - id: new-java-class-submit
    selector: '[data-testid="new-java-class-submit"]'
    kind: interactive
    optional: true       # submit button inside the New Java Class dialog
  - id: external-file-conflict-dialog
    selector: '[data-testid="external-file-conflict-dialog"]'
    kind: display
    optional: true       # save-conflict dialog surfaced in the workspace shell (C0-01)
  - id: external-file-conflict-dismiss
    selector: '[data-testid="external-file-conflict-dialog"] button[aria-label="Dismiss external file conflict"]'
    kind: interactive
    optional: true       # dismiss leaves buffer and disk untouched (C0-01)
  - id: refactoring-preview-dialog
    selector: '[data-testid="refactoring-preview-dialog"]'
    kind: display
    optional: true       # rename refactoring preview modal (C6-04)
  - id: refactoring-preview-apply
    selector: '[data-testid="refactoring-preview-apply"]'
    kind: interactive
    optional: true       # applies the previewed refactoring (C6-04)
  - id: refactoring-preview-select-none
    selector: '[data-testid="refactoring-preview-select-none"]'
    kind: interactive
    optional: true       # required extraction edits cannot be dropped (ED-PARITY-007-05)
  - id: refactoring-preview-cancel
    selector: '[data-testid="refactoring-preview-cancel"]'
    kind: interactive
    optional: true       # cancel leaves every affected file unchanged (ED-PARITY-007-05)
  - id: refactoring-preview-row
    selector: '[data-testid="refactoring-preview-row"]'
    kind: display
    optional: true       # one usage row with its path (ED-PARITY-017-01/03)
  - id: refactoring-preview-before
    selector: '[data-testid="refactoring-preview-before"]'
    kind: display
    optional: true       # real preimage line(s) of a usage (ED-PARITY-017 DEC-017-05)
  - id: refactoring-preview-after
    selector: '[data-testid="refactoring-preview-after"]'
    kind: display
    optional: true       # real postimage line(s) of a usage (ED-PARITY-017 DEC-017-05)
  - id: refactoring-preview-source-unavailable
    selector: '[data-testid="refactoring-preview-source-unavailable"]'
    kind: display
    optional: true       # typed notice when a usage's source text cannot be read
  - id: error-stripe
    selector: '[data-testid="code-workspace-error-stripe"]'
    kind: display
    optional: true       # ED-PARITY-022 right-edge error stripe
  - id: error-stripe-mark
    selector: '[data-testid="code-workspace-error-stripe-mark"]'
    kind: interactive
    optional: true       # stripe mark (data-kind/data-line); click moves the caret
  - id: run-gutter
    selector: '[data-testid="code-workspace-run-gutter"]'
    kind: interactive
    optional: true       # run ▶ backed by real run facts (data-line)
  - id: run-gutter-run
    selector: '[data-testid="code-workspace-run-gutter-run"]'
    kind: display
    optional: true       # Run item of the run gutter menu
  - id: run-gutter-debug
    selector: '[data-testid="code-workspace-run-gutter-debug"]'
    kind: display
    optional: true       # Debug item of the run gutter menu
  - id: git-change-marker-modified
    selector: '.cm-git-change-marker.cm-git-change-modified'
    kind: interactive
    optional: true       # VCS gutter modified bar; click opens the change popup
  - id: lsp-usage-mark
    selector: '.cm-lsp-usage'
    kind: display
    optional: true       # provider caret usage highlight
  - id: git-diff-peek
    selector: '[data-testid="code-workspace-git-diff-peek"]'
    kind: display
    optional: true       # VCS change popup (data-change-kind/data-change-index)
  - id: git-diff-peek-previous
    selector: '[data-testid="git-diff-peek-previous"]'
    kind: interactive
    optional: true       # previous change
  - id: git-diff-peek-next
    selector: '[data-testid="git-diff-peek-next"]'
    kind: interactive
    optional: true       # next change
  - id: git-diff-peek-rollback
    selector: '[data-testid="git-diff-peek-rollback-btn"]'
    kind: interactive
    optional: true       # Rollback lines as one undoable edit
  - id: git-diff-peek-show-diff
    selector: '[data-testid="git-diff-peek-show-diff"]'
    kind: interactive
    optional: true       # HEAD ↔ buffer compare
  - id: git-diff-peek-copy
    selector: '[data-testid="git-diff-peek-copy"]'
    kind: display
    optional: true       # copy HEAD lines
  - id: git-diff-peek-position
    selector: '[data-testid="git-diff-peek-position"]'
    kind: display
    optional: true       # N of M changes
  - id: git-diff-peek-old-line
    selector: '[data-testid="git-diff-peek-old-line"]'
    kind: display
    optional: true       # HEAD line
  - id: git-diff-peek-new-line
    selector: '[data-testid="git-diff-peek-new-line"]'
    kind: display
    optional: true       # buffer line
  - id: inline-rename-session
    selector: '[data-testid="code-workspace-inline-rename"]'
    kind: display
    optional: true       # ED-PARITY-017 in-place naming session (data-kind, data-list-open)
  - id: inline-rename-target-mark
    selector: '.cm-inline-rename-target'
    kind: display
    optional: true       # CodeMirror box around the symbol being named
  - id: inline-rename-input
    selector: '[data-testid="code-workspace-inline-rename-input"]'
    kind: interactive
    optional: true       # name input over the boxed symbol; Enter/Esc/Shift+F6/Alt+Shift+O
  - id: inline-rename-suggestions
    selector: '[data-testid="code-workspace-inline-rename-suggestions"]'
    kind: display
    optional: true       # name suggestion listbox
  - id: inline-rename-suggestion
    selector: '[data-testid="code-workspace-inline-rename-suggestion"]'
    kind: display
    optional: true       # one suggestion (arrow keys pick it into the input)
  - id: inline-rename-hint
    selector: '[data-testid="code-workspace-inline-rename-hint"]'
    kind: display
    optional: true       # IDEA hint line (Shift+F6 dialog / Alt+Shift+O options)
  - id: inline-rename-error
    selector: '[data-testid="code-workspace-inline-rename-error"]'
    kind: display
    optional: true       # provider or local name error; the session stays open
  - id: inline-rename-options
    selector: '[data-testid="code-workspace-inline-rename-options"]'
    kind: display
    optional: true       # Alt+Shift+O options popup
  - id: inline-rename-option-comments
    selector: '[data-testid="code-workspace-inline-rename-option-comments"]'
    kind: display
    optional: true       # disabled: LSP rename has no comments/strings option
  - id: inline-rename-option-comments-reason
    selector: '[data-testid="code-workspace-inline-rename-option-comments-reason"]'
    kind: display
    optional: true       # typed unavailable reason
  - id: inline-rename-option-modal
    selector: '[data-testid="code-workspace-inline-rename-option-modal"]'
    kind: interactive
    optional: true       # "Specify refactoring options in modal dialogs" preference (data-checked)
  - id: inline-rename-open-dialog
    selector: '[data-testid="code-workspace-inline-rename-open-dialog"]'
    kind: interactive
    optional: true       # hands the typed name to the Rename / Extract Method dialog
  - id: intention-candidate-item        # frozen provider candidate rows
    selector: '[data-testid^="code-workspace-intention-"]'
    kind: interactive
    optional: true
  - id: extract-method-name-prompt      # ED-PARITY-007 owner-scoped naming wrapper
    selector: '[data-testid="extract-method-name-prompt"]'
    kind: display
    optional: true       # mounted only while an Extract Method transaction owns the naming step
  - id: refactor-recovery-review
    selector: '[data-testid="refactor-recovery-review"]'
    kind: display
    optional: true       # per-entry recovery review dialog (figure A)
  - id: refactor-recovery-resource
    selector: '[data-testid="refactor-recovery-resource"]'
    kind: display
    optional: true       # one row per affected file/move with its live state
  - id: refactor-recovery-keep
    selector: '[data-testid="refactor-recovery-keep"]'
    kind: interactive
    optional: true       # closes the review, entry stays pending
  - id: refactor-recovery-dismiss
    selector: '[data-testid="refactor-recovery-dismiss"]'
    kind: interactive
    optional: true       # opens the inline abandon confirm (figure B)
  - id: refactor-recovery-dismiss-confirm
    selector: '[data-testid="refactor-recovery-dismiss-confirm"]'
    kind: display
    optional: true       # inline abandon confirm panel, cancel-focused
  - id: refactor-recovery-dismiss-cancel
    selector: '[data-testid="refactor-recovery-dismiss-cancel"]'
    kind: interactive
    optional: true       # cancels the abandon, entry stays pending
  - id: refactor-recovery-dismiss-confirm-button
    selector: '[data-testid="refactor-recovery-dismiss-confirm-button"]'
    kind: interactive
    optional: true       # persists user-dismissed, files untouched
  - id: refactor-recovery-restore
    selector: '[data-testid="refactor-recovery-restore"]'
    kind: interactive
    optional: true       # verified restore, enabled only when restorable
  - id: tree-filter
    selector: '[data-testid="code-workspace-tree-filter"]'
    kind: interactive
    optional: true
  - id: tree-flat-file-row
    selector: '[data-testid="code-workspace-flat-file"]'
    kind: interactive
    optional: true
  - id: editor-pane
    selector: '[data-testid="code-workspace-editor-pane"]'
    kind: display
  - id: editor-host
    selector: '[data-testid="code-workspace-editor"]'
    kind: display
    optional: true       # CodeMirror host container inside pane
  - id: mixed-document-tab
    selector: '[data-editor-tab-key][data-editor-kind]'
    aliases: ['[data-editor-tab-key$=":quarterly.xlsx"]', '[data-editor-tab-key$=":quarterly.xlsx"][data-active="true"]', '[data-editor-tab-key$=":live.md"][data-active="true"]', '[data-editor-tab-key$=":package.json"]', '[data-editor-tab-key$=":notes.txt"]', '[data-editor-tab-key$=":guide.mdown"]', '[data-editor-tab-key$="repo-b/same.txt"]', '[data-editor-tab-key$="repo-b/same.txt"][data-active="true"]']
    kind: interactive
    optional: true
  - id: workspace-editor-view
    selector: '[data-testid="workspace-editor-view"]'
    kind: display
    optional: true
  - id: workspace-pdf-group-surface
    selector: '[data-testid="workspace-pdf-group-surface"]'
    kind: display
    optional: true
  - id: workspace-open-code
    selector: '[data-testid="notepad-open-code-editor"]'
    kind: interactive
    optional: true
  - id: workspace-json-format
    selector: '[data-testid="notepad-json-format"]'
    kind: interactive
    optional: true
  - id: editor-tab-strip
    selector: '[data-testid="code-workspace-editor-tab-strip"]'
    kind: display
    optional: true       # only with an open buffer
  - id: editor-tab-dirty
    selector: '[data-editor-tab-key][data-dirty="true"]'
    kind: display
    optional: true       # unsaved buffer marker (ED-PARITY-008/009 retained-state checks)
    aliases: ['[data-editor-tab-key$=":quarterly.xlsx"][data-dirty="true"]', '[data-editor-tab-key][data-active="true"][data-dirty="true"]', '[data-editor-tab-key$=":package.json"][data-dirty="true"]']
  - id: editor-split-layout
    selector: '[data-testid="code-workspace-editor-split"]'
    kind: display
    optional: true       # appears after a real split action
  # ED-IMPROVE-007: per-leaf identity selectors used by the view-state restore
  # case; the pane attribute is set by EditorGroup and the tab strip activates
  # a leaf without moving its caret.
  - id: editor-leaf-primary-tab-strip
    selector: '[data-editor-group-id="primary"] [data-testid="code-workspace-editor-tab-strip"]'
    kind: interactive
    optional: true
  - id: editor-leaf-secondary-pane
    selector: '[data-editor-group-id="secondary"]'
    kind: display
    optional: true
  - id: editor-leaf-secondary-content
    selector: '[data-editor-group-id="secondary"] .cm-content'
    kind: interactive
    optional: true
  - id: editor-leaf-secondary-tab-strip
    selector: '[data-editor-group-id="secondary"] [data-testid="code-workspace-editor-tab-strip"]'
    kind: interactive
    optional: true
  - id: editor-content                 # CodeMirror contenteditable inside the editor surface
    selector: '[data-testid="code-workspace-editor"] .cm-content'
    kind: interactive
    optional: true
  - id: editor-completion-popup
    selector: '.cm-tooltip-autocomplete'
    kind: display
    optional: true       # CodeMirror-owned completion list while suggestions are active
  - id: editor-completion-string-candidate
    selector: "xpath=//div[contains(@class,'cm-tooltip-autocomplete')]//li[.//span[contains(@class,'cm-completionLabel') and normalize-space(.)='String'] and .//span[contains(@class,'cm-completionDetail') and normalize-space(.)='java.lang']]"
    kind: interactive
    optional: true       # Java provider candidate row (simple-name label + qualified-type detail after the ED-PARITY-005 label dedupe); position varies with provider ranking
  - id: editor-lightbulb               # gutter quick-fix button for the diagnostic line
    selector: '[data-testid="code-workspace-lightbulb"]'
    kind: interactive
    optional: true       # only while the active line carries a provider diagnostic
  - id: file-status
    selector: '[data-testid="code-workspace-file-status"]'
    kind: display
    optional: true       # dirty/saved indicator on the active tab strip
  - id: save-observation
    selector: '[data-testid="code-workspace-save-observation"]'
    kind: display
    optional: true       # metadata-only live region for the active file
  - id: clipboard-observation
    selector: '[data-testid="code-workspace-clipboard-observation"]'
    kind: display
    optional: true       # ED-CLIP-004 metadata-only clipboard outcome/effect seam
  - id: file-encoding-dialog
    selector: '[data-testid="file-encoding-dialog"]'
    kind: display
    optional: true       # opened from the status-bar encoding action
  - id: file-encoding-select
    selector: '[data-testid="file-encoding-select"]'
    kind: interactive
    optional: true
  - id: file-encoding-bom
    selector: '[data-testid="file-encoding-bom"]'
    kind: interactive
    optional: true
  - id: file-encoding-reload
    selector: '[data-testid="file-encoding-reload"]'
    kind: interactive
    optional: true
  - id: file-encoding-convert
    selector: '[data-testid="file-encoding-convert"]'
    kind: interactive
    optional: true
  # Per-file IDEA-style diagnostics chrome. Provider-backed counts are covered
  # by unit/native/provider evidence; browser covers the typed no-provider UI.
  - id: highlighting-widget
    selector: '[data-testid="code-workspace-highlighting-widget"]'
    kind: display
  - id: highlighting-widget-prev-error
    selector: '[data-testid="highlighting-widget-prev-error"]'
    kind: interactive
    optional: true       # disabled when the browser preview has no diagnostics
  - id: highlighting-widget-next-error
    selector: '[data-testid="highlighting-widget-next-error"]'
    kind: interactive
    optional: true       # disabled when the browser preview has no diagnostics
  - id: highlighting-widget-level-button
    selector: '[data-testid="highlighting-widget-level-button"]'
    kind: interactive
  - id: highlighting-widget-menu
    selector: '[data-testid="highlighting-widget-menu"]'
    kind: display
    optional: true       # mounted while the level menu is open
  - id: highlighting-level-option-none
    selector: '[data-testid="highlighting-level-option-none"]'
    kind: interactive
    optional: true       # mounted while the level menu is open
  - id: highlighting-level-option-syntax
    selector: '[data-testid="highlighting-level-option-syntax"]'
    kind: interactive
    optional: true       # mounted while the level menu is open
  - id: highlighting-level-option-all
    selector: '[data-testid="highlighting-level-option-all"]'
    kind: interactive
    optional: true       # mounted while the level menu is open
  - id: highlighting-widget-provider
    selector: '[data-testid="highlighting-widget-provider"]'
    kind: display
    optional: true       # mounted while the level menu is open
  - id: highlighting-widget-diagnostic-status
    selector: '[data-testid="highlighting-widget-diagnostic-status"]'
    kind: display
    optional: true       # mounted while the level menu is open
  - id: highlighting-widget-open-settings
    selector: '[data-testid="highlighting-widget-open-settings"]'
    kind: interactive
    optional: true       # settings action is available only in the menu
  - id: project-facts-status-badge
    selector: '[data-testid="project-facts-status-badge"]'
    kind: display
    optional: true       # mounted when a workspace root has facts or descriptor state
  - id: project-facts-discovery-status
    selector: '[data-testid="project-facts-discovery-status"]'
    kind: display
    optional: true       # Maven/Gradle discovery state inside the facts badge
  - id: project-facts-refresh
    selector: '[data-testid="project-facts-refresh-btn"]'
    kind: interactive
    optional: true       # mounted after facts or descriptor discovery starts
  - id: project-facts-loading-icon
    selector: '[data-testid="project-facts-loading-icon"]'
    kind: display
    optional: true
  - id: project-facts-ready-icon
    selector: '[data-testid="project-facts-ready-icon"]'
    kind: display
    optional: true
  - id: lsp-status-pill
    selector: '[data-testid="code-workspace-lsp-status-pill"]'
    kind: display
    optional: true       # per-file language-server state (LSP idle / Java / starting); ED-QUERY-004 native readiness signal
  - id: completion-provider-option
    selector: '.cm-lsp-provider-option'
    kind: interactive
    optional: true       # provider-backed completion row; class is scoped to the mounted autocomplete list
  - id: completion-resolve-gate
    selector: '[data-testid="completion-resolve-gate"]'
    kind: display
    optional: true
  - id: completion-resolve-gate-retry
    selector: '[data-testid="completion-resolve-gate-retry"]'
    kind: interactive
    optional: true
  - id: completion-resolve-gate-insert-without-import
    selector: '[data-testid="completion-resolve-gate-insert-without-import"]'
    kind: interactive
    optional: true
  - id: completion-resolve-gate-dismiss
    selector: '[data-testid="completion-resolve-gate-dismiss"]'
    kind: interactive
    optional: true
  - id: completion-resolve-gate-failed-note
    selector: '[data-testid="completion-resolve-gate-failed-note"]'
    kind: display
    optional: true
  - id: keymap-basic-completion-item
    selector: '[data-testid="keymap-item-editor.basicCompletion"]'
    kind: display
    optional: true
  - id: keymap-basic-completion-run
    selector: '[data-testid="keymap-run-editor.basicCompletion"]'
    kind: interactive
    optional: true
  - id: keymap-extract-method-item
    selector: '[data-testid="keymap-item-workspace.extractMethod"]'
    kind: display
    optional: true
  - id: keymap-extract-method-run
    selector: '[data-testid="keymap-run-workspace.extractMethod"]'
    kind: interactive
    optional: true
  - id: completion-provider-type-option
    selector: 'xpath=//div[contains(@class,"cm-tooltip-autocomplete")]//li[contains(.,"StringUtils") and contains(.,"org.apache.commons.lang3")]'
    kind: interactive
    optional: true
  - id: completion-provider-method-option
    selector: 'xpath=//div[contains(@class,"cm-tooltip-autocomplete")]//li[contains(.,"append(String str)")]'
    kind: interactive
    optional: true
  - id: project-facts-untrusted-icon
    selector: '[data-testid="project-facts-untrusted-icon"]'
    kind: display
    optional: true
  - id: project-facts-stale-icon
    selector: '[data-testid="project-facts-stale-icon"]'
    kind: display
    optional: true
  - id: project-facts-failed-icon
    selector: '[data-testid="project-facts-failed-icon"]'
    kind: display
    optional: true
  - id: tree-new-file
    selector: '[data-testid="code-workspace-tree-new-file"]'
    kind: interactive
    optional: true       # enabled when a workspace root is available
  - id: tree-new-directory
    selector: '[data-testid="code-workspace-tree-new-directory"]'
    kind: interactive
    optional: true       # enabled when a workspace root/directory is selected
  - id: tree-remove-root
    selector: '[data-testid="code-workspace-tree-remove-root"]'
    kind: interactive
    optional: true       # root context menu
  - id: search-everywhere
    selector: '[data-testid="code-workspace-search-everywhere"]'
    aliases:
      - 'xpath=//*[@data-testid="code-workspace-search-everywhere"]//button[@data-selected="true" and .//span[normalize-space(.)="Search Structurally…"]]'
    kind: display
    optional: true       # Ctrl+Shift+N palette popup
  - id: find-panel
    selector: '[data-testid="code-workspace-find-in-files-panel"]'
    kind: display
    optional: true       # bottom-dock Search tab content (ED-FIND-003)
  - id: find-query-input
    selector: '[aria-label="Search query"]'
    kind: interactive
    optional: true       # ED-FIND-003 query field
  - id: find-include-globs
    selector: '[aria-label="Include globs"]'
    kind: interactive
    optional: true       # ED-FIND-003 include mask field
  - id: find-replace-input
    selector: '[aria-label="Replace text"]'
    kind: interactive
    optional: true       # ED-FIND-004 replacement field
  - id: find-replace-all
    selector: '[data-testid="code-workspace-find-replace-all"]'
    kind: interactive
    optional: true       # opens the replace preview; ED-FIND-004
  - id: find-run-search
    selector: '[data-testid="code-workspace-find-run-search"]'
    kind: interactive
    optional: true       # ED-FIND-003 run button
  - id: find-scope-select
    selector: '[data-testid="code-workspace-find-scope-select"]'
    kind: interactive
    optional: true       # Project / Module / Directory scope (ED-FIND-003)
  - id: find-module-select
    selector: '[data-testid="code-workspace-find-module-select"]'
    kind: interactive
    optional: true       # module picker from ready facts; ED-FIND-003
  - id: find-directory-input
    selector: '[data-testid="code-workspace-find-directory-input"]'
    kind: interactive
    optional: true       # ED-FIND-003 directory scope target
  - id: find-scope-notice
    selector: '[data-testid="code-workspace-find-scope-notice"]'
    kind: display
    optional: true       # unresolved scope reason; ED-FIND-003 fail-closed
  - id: find-error
    selector: '[data-testid="code-workspace-find-error"]'
    kind: display
    optional: true       # backend/stale search errors; ED-FIND-003
  - id: find-file-group
    selector: '[data-testid="code-workspace-find-file-group"]'
    kind: display
    optional: true       # one section per matched file
  - id: find-match-hit
    selector: '[data-testid="code-workspace-find-match-hit"]'
    kind: display
    optional: true       # highlighted hit inside a match row
  - id: find-match-row
    selector: '[data-testid="code-workspace-find-match-row"]'
    kind: interactive
    optional: false      # required result workflow; Delete/Arrow/Enter and context menu
  - id: find-row-exclude
    selector: '[data-testid="code-workspace-find-row-exclude"]'
    kind: interactive
    optional: false      # required exclusion workflow
  - id: find-row-restore
    selector: '[data-testid="code-workspace-find-row-restore"]'
    kind: interactive
    optional: false      # required restore workflow
  - id: replace-preview
    selector: '[data-testid="code-workspace-replace-preview"]'
    kind: display
    optional: true       # structured replace preview dialog; ED-FIND-004
  - id: replace-summary
    selector: '[data-testid="code-workspace-replace-summary"]'
    kind: display
    optional: false      # required included occurrence/file summary; ED-PARITY-006
  - id: replace-counts
    selector: '[data-testid="code-workspace-replace-counts"]'
    kind: display
    optional: true       # included/total occurrences; ED-FIND-004
  - id: replace-usage
    selector: '[data-testid="code-workspace-replace-usage"]'
    kind: interactive
    optional: true       # per-occurrence exclusion checkbox; ED-FIND-004
  - id: replace-file-toggle
    selector: '[data-testid="code-workspace-replace-file-toggle"]'
    kind: interactive
    optional: true       # per-file exclusion checkbox; ED-FIND-004
  - id: replace-commit
    selector: '[data-testid="code-workspace-replace-commit"]'
    kind: interactive
    optional: true       # ED-FIND-004 commit
  - id: replace-cancel
    selector: '[data-testid="code-workspace-replace-cancel"]'
    kind: interactive
    optional: true       # ED-FIND-004 cancel (zero commit)
  - id: replace-commit-error
    selector: '[data-testid="code-workspace-replace-commit-error"]'
    kind: display
    optional: true       # precondition conflicts; ED-FIND-004 fail-closed
  - id: find-replaced-notice
    selector: '[data-testid="code-workspace-find-replaced-notice"]'
    kind: display
    optional: false      # required successful commit pruning notice; ED-PARITY-006
  - id: workspace-undo-confirm
    selector: '[data-testid="code-workspace-undo-confirm"]'
    kind: display
    optional: false      # required non-editor workspace edit undo confirmation
  - id: workspace-undo-confirm-cancel
    selector: '[data-testid="code-workspace-undo-confirm-cancel"]'
    kind: interactive
    optional: false
  - id: workspace-undo-confirm-ok
    selector: '[data-testid="code-workspace-undo-confirm-ok"]'
    kind: interactive
    optional: false
  - id: bottom-dock-terminal-tab       # dock tab ids are shared with F25.1/F25.2 panels; this owns the terminal tab id
    selector: '[data-testid="code-workspace-bottom-tab-terminal"]'
    kind: interactive
    optional: true
  - id: bottom-dock-overflow-terminal-tab
    selector: '[data-testid="code-workspace-bottom-tab-overflow-terminal"]'
    kind: interactive
    optional: true
  - id: bottom-dock-search-tab
    selector: '[data-testid="code-workspace-bottom-tab-search"]'
    kind: interactive
    optional: true       # opens the Find in Files panel; ED-FIND-003/004
  - id: tab-policy-settings
    selector: '[data-testid="code-workspace-tab-policy-settings"]'
    kind: interactive
    optional: true
  - id: tab-policy-dialog
    selector: '[data-testid="workspace-tab-policy-settings-dialog"]'
    kind: display
    optional: true
  - id: tab-policy-limit
    selector: '[data-testid="workspace-tab-policy-limit"]'
    kind: interactive
    optional: true
  - id: tab-policy-eviction-preview
    selector: '[data-testid="workspace-tab-policy-eviction-preview"]'
    kind: display
    optional: true
  - id: tab-policy-apply
    selector: '[data-testid="workspace-tab-policy-apply"]'
    kind: interactive
    optional: true
  - id: tab-policy-close
    selector: '[data-testid="workspace-tab-policy-close"]'
    kind: interactive
    optional: true
  - id: resource-cleanup-recovery
    selector: '[data-testid="workspace-resource-cleanup-recovery"]'
    kind: display
    optional: true
  - id: resource-cleanup-recovery-item
    selector: '[data-testid="workspace-resource-cleanup-recovery-item"]'
    kind: display
    optional: true       # one row per pending recovery; absent after a clean cleanup
  - id: resource-cleanup-retry
    selector: '[data-testid="workspace-resource-cleanup-retry"]'
    kind: interactive
    optional: true
  - id: workspace-recovery-dialog
    selector: '[data-testid="workspace-recovery-dialog"]'
    kind: display
    optional: true       # opens on workspace mount when unsaved buffers or disk results exist
  - id: workspace-recovery-recover-selected
    selector: '[data-testid="workspace-recovery-recover-selected"]'
    kind: interactive
    optional: true       # enabled while a buffer row is selected
  - id: workspace-recovery-recover-all
    selector: '[data-testid="workspace-recovery-recover-all"]'
    kind: interactive
    optional: true       # buffers tab only; disabled with no entries
  - id: workspace-recovery-discard-all
    selector: '[data-testid="workspace-recovery-discard-all"]'
    kind: interactive
    optional: true       # buffers tab only; disabled with no entries
  - id: workspace-recovery-disk-results-tab
    selector: '[data-testid="workspace-recovery-disk-results-tab"]'
    kind: interactive
    optional: true       # enabled while unresolved disk-effect rows exist
  - id: workspace-recovery-disk-results
    selector: '[data-testid="workspace-recovery-disk-results"]'
    kind: display
    optional: true       # disk tab body; rows grouped by path
  - id: workspace-recovery-disk-result-row
    selector: '[data-testid="workspace-recovery-disk-result-row"]'
    kind: display
    optional: true       # one row per ledger entry (before/intended/observed + Reopen/Acknowledge)
  - id: split-down
    selector: '[data-testid="code-workspace-split-down"]'
    kind: interactive
    optional: true       # enabled with an open buffer
  - id: split-close
    selector: '[data-testid="code-workspace-split-close"]'
    kind: interactive
    optional: true
  # tab-switcher popup container is owned by F25.3 (tab-switcher).
  - id: keymap-scheme-select
    selector: '[data-testid="keymap-scheme-select"]'
    kind: interactive
    optional: true       # inside the keymap settings dialog
  - id: keymap-action-filter
    selector: '[data-testid="keymap-action-filter"]'
    kind: interactive
    optional: true
  - id: keymap-row-editor-replace      # row testids are `keymap-row-<action-id>`
    selector: '[data-testid="keymap-row-editor.replace"]'
    kind: display
    optional: true       # visible after filtering to the action
  - id: keymap-row-editor-find         # the base holder in the ED-PARITY-004 reassignment sequence
    selector: '[data-testid="keymap-row-editor.find"]'
    kind: display
    optional: true
  - id: keymap-row-enable-toggle       # per-action enable/disable checkbox inside a row
    selector: '[data-testid="keymap-row-editor.find"] input[type="checkbox"]'
    kind: interactive
    optional: true       # user-disabled actions stay visible with their label (A3.4)
  - id: keymap-add-editor-replace
    selector: '[data-testid="keymap-add-editor.replace"]'
    kind: interactive
    optional: true
  - id: keymap-replace-slot            # recorded chord slot `keymap-replace-<action-id>-<index>`
    selector: '[data-testid="keymap-replace-editor.replace-0"]'
    kind: display
    optional: true       # only after recording a chord
  # ED-PARITY-004 draft/Apply surface: scheme management, the inline recorder
  # conflict warning and the OK/Cancel/Apply commit boundary.
  - id: keymap-scheme-copy
    selector: '[data-testid="keymap-scheme-copy"]'
    kind: interactive
    optional: true       # creates a user scheme so the rows become editable
  - id: keymap-scheme-rename
    selector: '[data-testid="keymap-scheme-rename"]'
    kind: interactive
    optional: true       # window.prompt; only for a user scheme
  - id: keymap-scheme-reset
    selector: '[data-testid="keymap-scheme-reset"]'
    kind: interactive
    optional: true       # draft-only: restores base inheritance on Apply
  - id: keymap-scheme-delete
    selector: '[data-testid="keymap-scheme-delete"]'
    kind: interactive
    optional: true       # draft-only: removes the user scheme on Apply
  - id: keymap-remove-binding         # swatch remove, `keymap-remove-<action-id>-<index>`
    selector: '[data-testid="keymap-remove-editor.replace-0"]'
    kind: interactive
    optional: true
  - id: keymap-no-shortcut           # row shows no bindings after a reassignment
    selector: '[data-testid="keymap-no-shortcut-editor.find"]'
    kind: display
    optional: true
  - id: keymap-recorder               # keyboard recorder in the Keymap dialog's top layer
    selector: '[data-testid="keymap-recorder"]'
    kind: display
    optional: true       # only while recording
  - id: keymap-recorder-strokes
    selector: '[data-testid="keymap-recorder-strokes"]'
    kind: display
    optional: true       # captured stroke chips / "press keys…" placeholder
  - id: keymap-recorder-ok            # advisory: stays enabled during a conflict
    selector: '[data-testid="keymap-recorder-ok"]'
    kind: interactive
    optional: true
  - id: keymap-recorder-cancel
    selector: '[data-testid="keymap-recorder-cancel"]'
    kind: interactive
    optional: true       # discards the capture without touching the draft
  - id: keymap-capture-conflicts      # DEC-02 inline "Already assigned to:" warning
    selector: '[data-testid="keymap-capture-conflicts"]'
    kind: display
    optional: true       # scrollable list of every holder of the recorded stroke
  - id: keymap-capture-conflict-entry # one holder row, `keymap-capture-conflict-<action-id>`
    selector: '[data-testid="keymap-capture-conflict-editor.find"]'
    kind: display
    optional: true
  - id: keymap-settings-ok            # commit + close
    selector: '[data-testid="keymap-settings-ok"]'
    kind: interactive
    optional: true
  - id: keymap-settings-cancel        # zero-write discard of the whole draft
    selector: '[data-testid="keymap-settings-cancel"]'
    kind: interactive
    optional: true
  - id: keymap-settings-apply         # the only commit edge; disabled when clean
    selector: '[data-testid="keymap-settings-apply"]'
    kind: interactive
    optional: true
  # ED-PARITY-010 IDEA shell: tool window rails, tool window header, toolbar ⋮, empty editor.
  - id: toolbar-more                  # ⋮ More actions (zoom/wrap/split/back/forward/…)
    selector: '[data-testid="code-workspace-toolbar-more"]'
    kind: interactive
  - id: toolbar-more-menu
    selector: '[data-testid="code-workspace-toolbar-more-menu"]'
    kind: display
    optional: true
  - id: toolbar-search
    selector: '[data-testid="code-workspace-toolbar-search"]'
    kind: interactive
    optional: true
  - id: toolbar-settings
    selector: '[data-testid="code-workspace-toolbar-settings"]'
    kind: interactive
    optional: true
  - id: tool-rail-left
    selector: '[data-testid="code-workspace-tool-rail-left"]'
    kind: display
    optional: true
  - id: tool-rail-right
    selector: '[data-testid="code-workspace-tool-rail-right"]'
    kind: display
    optional: true
  - id: tool-rail-button              # `code-workspace-tool-rail-<id>` stripe buttons
    selector: '[data-testid="code-workspace-tool-rail-project"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="code-workspace-tool-rail-structure"]'
      - '[data-testid="code-workspace-tool-rail-commit"]'
      - '[data-testid="code-workspace-tool-rail-documentation"]'
      - '[data-testid="code-workspace-tool-rail-sessions"]'
  - id: tool-rail-resize              # ED-PARITY-024 stripe width handle (names shown)
    selector: '[data-testid="code-workspace-tool-rail-left-resize"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="code-workspace-tool-rail-right-resize"]'
  - id: tool-rail-menu                # ED-PARITY-024 stripe button context menu
    selector: '[data-testid="code-workspace-tool-rail-menu-move"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="code-workspace-tool-rail-menu-move-right-top"]'
      - '[data-testid="code-workspace-tool-rail-menu-remove"]'
      - '[data-testid="code-workspace-tool-rail-menu-show-names"]'
      - '[data-testid="code-workspace-tool-rail-menu-toggle"]'
  - id: tool-window-pane              # ED-PARITY-024 re-parentable tool window decorator
    selector: '[data-testid="code-workspace-tool-window-problems"]'
    kind: display
    optional: true
    aliases:
      - '[data-testid="code-workspace-tool-window-structure"]'
      - '[data-testid="code-workspace-left-tool-area"] [data-testid="code-workspace-tool-window-structure"]'
      - '[data-testid="code-workspace-tool-window-terminal"]'
      - '[data-testid="code-workspace-tool-window-search"]'
      - '[data-testid="code-workspace-tool-window-todos"]'
      - '[data-testid="code-workspace-tool-window-coverage"]'
  - id: tool-window-options-menu      # ED-PARITY-024 ⋮ Options: View Mode / Move to / Resize / Remove
    selector: '[data-testid="code-workspace-tool-window-options-problems"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="code-workspace-tool-window-options-terminal"]'
      - '[data-testid="code-workspace-tool-window-move"]'
      - '[data-testid="code-workspace-tool-window-move-bottom-left"]'
  - id: tool-window-more-item         # More tool windows entries
    selector: '[data-testid="code-workspace-bottom-tab-overflow-run"]'
    kind: interactive
    optional: true
  - id: project-header-actions        # ED-PARITY-024 IDEA Project header: Expand All / Collapse All / Select Opened File
    selector: '[data-testid="code-workspace-tree-expand-all"]'
    kind: interactive
    optional: true       # Expand All folds into ⋯ at narrow widths
    aliases:
      - '[data-testid="code-workspace-tree-collapse-all"]'
      - '[data-testid="code-workspace-tree-select-opened"]'
  - id: search-everywhere-tab         # ED-PARITY-024 category tabs (Tab / Shift+Tab)
    selector: '[data-testid="search-everywhere-tab-files"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="search-everywhere-tab-classes"]'
      - '[data-testid="search-everywhere-tab-symbols"]'
      - '[data-testid="search-everywhere-tab-actions"]'
  - id: tool-window-header
    selector: '[data-testid="code-workspace-tool-window-header"]'
    kind: display
    optional: true
  - id: tool-window-title
    selector: '[data-testid="code-workspace-tool-window-title"]'
    kind: display
    optional: true
  - id: tool-window-hide
    selector: '[data-testid="code-workspace-tool-window-hide"]'
    kind: interactive
    optional: true
  - id: tool-window-options
    selector: '[data-testid="code-workspace-tool-window-options"]'
    kind: interactive
    optional: true
  - id: bottom-tool-overflow-item     # "More tool windows" entry, `…-overflow-<id>`
    selector: '[data-testid="code-workspace-bottom-tab-overflow-problems"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="code-workspace-bottom-tab-overflow-search"]'
      - '[data-testid="code-workspace-bottom-tab-overflow-todos"]'
      - '[data-testid="code-workspace-bottom-tab-overflow-coverage"]'
      - '[data-testid="code-workspace-bottom-tab-overflow-structure"]'
  - id: terminal-dock-panel
    selector: '[data-testid="code-workspace-terminal-dock"]'
    kind: display
    optional: true
    aliases:
      - '[data-testid="code-workspace-terminal-dock"] [data-terminal-ready="true"]'
      - '[data-testid="code-workspace-terminal-dock"] [data-testid="terminal-pane"]'
  - id: toolbar-split-right-in-header # negative probe: split is not a main-toolbar button
    selector: 'header [data-testid="code-workspace-split-right"]'
    kind: display
    optional: true
  - id: ai-selection-toolbar         # ED-PARITY-011 DEC-011-07 user-selection-only AI toolbar
    selector: '[data-testid="code-workspace-ai-selection-toolbar"]'
    kind: display
    optional: true
  - id: goto-line-dialog             # ED-PARITY-012 DEC-012-06 Go to Line:Column dialog
    selector: '[data-testid="code-workspace-goto-line-dialog"]'
    kind: display
    optional: true
  - id: goto-line-input
    selector: '[data-testid="code-workspace-goto-line-input"]'
    kind: interactive
    optional: true
  - id: goto-line-ok
    selector: '[data-testid="code-workspace-goto-line-ok"]'
    kind: interactive
    optional: true
  - id: goto-line-cancel
    selector: '[data-testid="code-workspace-goto-line-cancel"]'
    kind: interactive
    optional: true
  - id: goto-line-error
    selector: '[data-testid="code-workspace-goto-line-error"]'
    kind: display
    optional: true
  - id: structure-popup              # File Structure (Ctrl+F12) quick-pick popup
    selector: '[data-testid="code-workspace-structure-popup"]'
    kind: display
    optional: true
  - id: recent-locations-dialog      # Recent Locations (Ctrl+Shift+E)
    selector: '[data-testid="recent-locations-dialog"]'
    kind: display
    optional: true
  - id: problems-provider-state      # ED-PARITY-015 typed language-service state in Problems
    selector: '[data-testid="code-workspace-problems-provider-state"]'
    kind: display
    optional: true
  - id: problems-stale
    selector: '[data-testid="code-workspace-problems-stale"]'
    kind: display
    optional: true
  - id: problems-configure
    selector: '[data-testid="code-workspace-problems-configure"]'
    kind: interactive
    optional: true
  - id: problems-retry
    selector: '[data-testid="code-workspace-problems-retry"]'
    kind: interactive
    optional: true
  - id: problems-diagnostic-line
    selector: '[data-testid="problems-diagnostic-line"]'
    kind: display
    optional: true
  - id: structure-title              # ED-PARITY-014 File Structure titled with the file name
    selector: '[data-testid="code-workspace-structure-title"]'
    kind: display
    optional: true
  - id: structure-syntax-only
    selector: '[data-testid="code-workspace-structure-syntax-only"]'
    kind: display
    optional: true
  - id: search-everywhere-selected-path
    selector: '[data-testid="search-everywhere-selected-path"]'
    kind: display
    optional: true
  - id: recent-files-tool-window
    selector: '[data-testid="code-workspace-recent-files-tool-window-problems"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="code-workspace-recent-files-tool-window-project"]'
  - id: recent-files-tool-windows
    selector: '[data-testid="code-workspace-recent-files-tool-windows"]'
    kind: display
    optional: true
  - id: recent-files-recent-locations
    selector: '[data-testid="code-workspace-recent-files-recent-locations"]'
    kind: interactive
    optional: true
  - id: recent-files-edited-only
    selector: '[data-testid="code-workspace-recent-files-edited-only"]'
    kind: interactive
    optional: true
  - id: recent-files-path
    selector: '[data-testid="code-workspace-recent-files-path"]'
    kind: display
    optional: true
  - id: git-tool-window              # ED-PARITY-018 workspace Git tool window (Alt+9 / Commit rail)
    selector: '[data-testid="code-workspace-git-tool-window"]'
    kind: display
    optional: true
  - id: git-tool-window-empty
    selector: '[data-testid="code-workspace-git-tool-window-empty"]'
    kind: display
    optional: true
  - id: code-insight-notice          # ED-PARITY-020 caret popup for empty/unavailable code insight
    selector: '[data-testid="code-workspace-code-insight-notice"]'
    kind: display
    optional: true
  - id: code-insight-configure
    selector: '[data-testid="code-workspace-code-insight-configure"]'
    kind: interactive
    optional: true
  - id: problems-severity-filter
    selector: '[data-testid="problems-severity-error"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="problems-severity-warning"]'
      - '[data-testid="problems-severity-info"]'
  - id: empty-editor-hints
    selector: '[data-testid="code-workspace-empty-editor"]'
    kind: display
    optional: true
    aliases:
      - '[data-testid="code-workspace-empty-editor-hint"]'
  # ED-PARITY-013 Keymap tree, find-by-shortcut, row menu and recorders.
  - id: keymap-group                  # collapsible category node, `keymap-group-<category>`
    selector: '[data-testid="keymap-group-Navigation"]'
    kind: interactive
    optional: true
  - id: keymap-find-by-shortcut
    selector: '[data-testid="keymap-find-by-shortcut"]'
    kind: interactive
    optional: true
  - id: keymap-shortcut-filter        # records the chord to filter by
    selector: '[data-testid="keymap-shortcut-filter"]'
    kind: interactive
    optional: true
  - id: keymap-row-menu               # row context menu (Add Keyboard/Mouse, Remove, Reset)
    selector: '[data-testid="keymap-row-menu"]'
    kind: display
    optional: true
  - id: keymap-row-menu-add-keyboard
    selector: '[data-testid="keymap-row-menu-add-keyboard"]'
    kind: interactive
    optional: true
  - id: keymap-row-menu-add-mouse
    selector: '[data-testid="keymap-row-menu-add-mouse"]'
    kind: interactive
    optional: true
  - id: keymap-recorder-second-stroke
    selector: '[data-testid="keymap-recorder-second-stroke"]'
    kind: interactive
    optional: true
  - id: keymap-mouse-recorder-pad     # left click with a modifier records a mouse shortcut
    selector: '[data-testid="keymap-mouse-recorder-pad"]'
    kind: interactive
    optional: true
  - id: keymap-mouse-recorder-hint
    selector: '[data-testid="keymap-mouse-recorder-hint"]'
    kind: display
    optional: true
  - id: keymap-mouse-recorder-value
    selector: '[data-testid="keymap-mouse-recorder-value"]'
    kind: display
    optional: true
  - id: keymap-mouse-recorder-ok
    selector: '[data-testid="keymap-mouse-recorder-ok"]'
    kind: interactive
    optional: true
  - id: keymap-row-action             # further `keymap-row-<action-id>` rows used by ED-PARITY-013
    selector: '[data-testid="keymap-row-workspace.recentFiles"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="keymap-row-workspace.goToFile"]'
      - '[data-testid="keymap-row-workspace.gotoDefinition"]'
  - id: keymap-add-action
    selector: '[data-testid="keymap-add-workspace.recentFiles"]'
    kind: interactive
    optional: true
  - id: keymap-replace-appended-slot  # an appended chord after the inherited default (DEC-013-12)
    selector: '[data-testid="keymap-replace-editor.replace-1"]'
    kind: display
    optional: true
    aliases:
      - '[data-testid="keymap-replace-workspace.recentFiles-1"]'
  - id: keymap-no-shortcut-action
    selector: '[data-testid="keymap-no-shortcut-workspace.jumpToLastToolWindow"]'
    kind: display
    optional: true
  - id: recent-files-popup
    selector: '[data-testid="code-workspace-recent-files"]'
    kind: display
    optional: true
  - id: workspace-right-pane          # Structure/Outline tool window (Alt+7)
    selector: '[data-testid="code-workspace-right-pane"]'
    kind: display
    optional: true
  - id: workspace-terminal-dock       # terminal surface that owns its keys
    selector: '[data-workspace-focus="terminal"]'
    kind: interactive
    optional: true
  - id: keymap-migration-notice       # one-time IDEA default-binding balloon
    selector: '[data-testid="keymap-migration-notice"]'
    kind: display
    optional: true
  - id: search-everywhere-action-shortcut
    selector: '[data-testid="search-everywhere-shortcut-workspace.format"]'
    kind: display
    optional: true
  - id: search-everywhere-page-down-shortcut
    selector: '[data-testid="search-everywhere-shortcut-editor.pageDown"]'
    kind: display
    optional: true
  - id: search-everywhere-assign-shortcut-hint
    selector: '[data-testid="search-everywhere-assign-shortcut-hint"]'
    kind: display
    optional: true
  # §8.20.2 W1 reference-information surfaces rendered by the workspace.
  - id: parameter-info-tooltip
    selector: '[data-testid="code-workspace-parameter-info"]'
    kind: display
    optional: true       # Parameter Info tooltip; session-published only
  - id: quick-doc-popup
    selector: '[data-testid="code-workspace-quick-doc"]'
    kind: display
    optional: true       # explicit Quick Documentation popup
  - id: hover-doc-popup
    selector: '[data-testid="code-workspace-hover-doc"]'
    kind: display
    optional: true       # IDEA hover documentation; stays while the pointer heads into it
  - id: hover-doc-pin
    selector: '[data-testid="code-workspace-hover-doc-pin"]'
    kind: interactive
    optional: true       # pins the hover documentation to the Documentation tool window
  - id: documentation-pane
    selector: '[data-testid="code-workspace-documentation-pane"]'
    kind: display
    optional: true       # Documentation tool window (pinned quick documentation)
  # §8.20.2 W1 actionable editor conditions and retryable actions.
  - id: editor-banners
    selector: '[data-testid="code-workspace-editor-banners"]'
    kind: display
    optional: true       # rendered only when a file/workspace condition is active
    aliases: ['[data-testid^="code-workspace-banner-lsp-error:"]']
  - id: editor-banner-open-settings
    selector: '[data-testid="banner-action-open-settings"]'
    kind: interactive
    optional: true       # rendered for provider/setup conditions
  - id: editor-banner-action-error
    selector: '[data-testid="banner-action-error-open-settings"]'
    kind: display
    optional: true       # rendered after a banner action fails
  - id: editor-banner-dismiss
    selector: '[data-testid^="banner-dismiss-"]'
    kind: interactive
    optional: true       # dismissible conditions only
  # §8.20.4 W3 Problems-surface controls (diagnostics presentation owner).
  - id: problems-dock-tab
    selector: '[data-testid="code-workspace-bottom-tab-problems"]'
    kind: interactive
    optional: true       # bottom dock tab switching to Problems
  - id: problems-panel
    selector: '[data-testid="code-workspace-problems-panel"]'
    kind: display
    optional: true
  - id: problems-scope-project
    selector: '[data-testid="problems-scope-project"]'
    kind: interactive
    optional: true       # whole-project diagnostics toggle
  - id: problems-full-project-note
    selector: '[data-testid="problems-full-project-note"]'
    kind: display
    optional: true       # "On-the-fly diagnostics only" honest gate note
  - id: problems-diagnostic-row
    selector: '[data-testid="problems-diagnostic-row"]'
    kind: interactive
    optional: true       # rendered when a provider diagnostic is available
  - id: keymap-settings-close
    selector: '[data-testid="keymap-settings-close"]'
    kind: interactive
    optional: true       # inside the keymap settings dialog
  - id: clipboard-history-popup
    selector: '[data-testid="clipboard-history-popup"]'
    kind: display
    optional: true       # §8.19.5 Clipboard history ring popup
  - id: clipboard-history-empty
    selector: '[data-testid="clipboard-history-empty"]'
    kind: display
    optional: true       # filtered or cleared history state
  - id: clipboard-history-search
    selector: '[data-testid="clipboard-history-search"]'
    kind: interactive
    optional: true
  - id: clipboard-history-entry-0
    selector: '[data-testid="clipboard-history-entry-0"]'
    kind: interactive
    optional: true
  - id: clipboard-history-close
    selector: '[data-testid="clipboard-history-close"]'
    kind: interactive
    optional: true
  # §8.19.8 IDEA-style navigation bar keyboard traversal and popup state.
  - id: navigation-bar
    selector: '[data-testid="code-workspace-breadcrumbs"]'
    kind: interactive
    optional: true
  - id: navigation-back
    selector: '[data-testid="code-workspace-nav-back"]'
    kind: interactive
    optional: true
  - id: navigation-bar-popup
    selector: '[data-testid="code-workspace-breadcrumb-popup"]'
    kind: display
    optional: true
  - id: navigation-bar-popup-filter
    selector: '[data-testid="code-workspace-breadcrumb-popup-filter"]'
    kind: interactive
    optional: true
  - id: navigation-bar-popup-directory-entry
    selector: '[data-testid="code-workspace-breadcrumb-entry-directory"]'
    kind: interactive
    optional: true
  - id: navigation-bar-popup-file-entry
    selector: '[data-testid="code-workspace-breadcrumb-entry-file"]'
    kind: interactive
    optional: true
  # §ED-BOOKMARK-001: mounted TODO/bookmark owner and group lifecycle controls.
  - id: todos-bookmarks-panel
    selector: '[data-testid="code-workspace-todos-panel"]'
    kind: display
    optional: true       # mounted after Toggle Bookmark / Show Bookmarks
  - id: bookmark-group
    selector: '[data-testid="code-workspace-bookmark-group"]'
    kind: display
    optional: true
  - id: bookmark-group-rename
    selector: '[data-testid="code-workspace-bookmark-group-rename"]'
    kind: interactive
    optional: true
  - id: bookmark-group-input
    selector: '[data-testid="code-workspace-bookmark-group-input"]'
    kind: interactive
    optional: true
  - id: bookmark-group-save
    selector: '[data-testid="code-workspace-bookmark-group-save"]'
    kind: interactive
    optional: true
  - id: bookmark-group-cancel
    selector: '[data-testid="code-workspace-bookmark-group-cancel"]'
    kind: interactive
    optional: true
  - id: bookmark-item
    selector: '[data-testid="code-workspace-bookmark-item"]'
    kind: display
    optional: true
  - id: bookmark-open
    selector: '[data-testid="code-workspace-bookmark-open"]'
    kind: interactive
    optional: true
  - id: bookmark-mnemonic
    selector: '[data-testid="code-workspace-bookmark-mnemonic"]'
    kind: display
    optional: true
  - id: bookmark-remove
    selector: '[data-testid="code-workspace-bookmark-remove"]'
    kind: interactive
    optional: true
  - id: bookmark-missing
    selector: '[data-testid="code-workspace-bookmark-missing"]'
    kind: display
    optional: true
  # §ED-COMPARE-001: shared compare surface and local-history entry point.
  - id: compare-dialog
    selector: '[data-testid="code-workspace-compare-dialog"]'
    kind: display
    optional: true
  - id: compare-session-metadata
    selector: '[data-testid="compare-session-metadata"]'
    kind: display
    optional: true
  - id: compare-left-line
    selector: '[data-testid^="compare-left-line-"]'
    kind: display
    optional: true
  - id: compare-right-line
    selector: '[data-testid^="compare-right-line-"]'
    kind: display
    optional: true
  - id: compare-copy-left
    selector: '[data-testid="compare-copy-left"]'
    kind: interactive
    optional: true
  - id: compare-copy-right
    selector: '[data-testid="compare-copy-right"]'
    kind: interactive
    optional: true
  - id: compare-apply
    selector: '[data-testid="compare-apply-left-to-right"]'
    kind: interactive
    optional: true
  - id: compare-dialog-close
    selector: '[data-testid="compare-dialog-close"]'
    kind: interactive
    optional: true
  - id: compare-apply-error
    selector: '[data-testid="compare-apply-error"]'
    kind: display
    optional: true
  - id: compare-left-unavailable
    selector: '[data-testid="compare-left-unavailable"]'
    kind: display
    optional: true
  - id: compare-right-unavailable
    selector: '[data-testid="compare-right-unavailable"]'
    kind: display
    optional: true
  - id: local-history-dialog
    selector: '[data-testid="code-workspace-local-history-dialog"]'
    kind: display
    optional: true
  - id: local-history-compare
    selector: '[data-testid="code-workspace-local-history-compare"]'
    kind: interactive
    optional: true
  - id: local-history-restore
    selector: '[data-testid="code-workspace-local-history-restore"]'
    kind: interactive
    optional: true
  - id: auto-import-settings-dialog
    selector: '[data-testid="auto-import-settings-dialog"]'
    kind: display
    optional: true
  - id: auto-import-close-button
    selector: '[data-testid="auto-import-close-button"]'
    kind: interactive
    optional: true
  - id: auto-import-on-the-fly-checkbox
    selector: '[data-testid="auto-import-on-the-fly-checkbox"]'
    kind: interactive
    optional: true
  - id: auto-import-optimize-on-the-fly-checkbox
    selector: '[data-testid="auto-import-optimize-on-the-fly-checkbox"]'
    kind: interactive
    optional: true
  - id: auto-import-paste-mode-select
    selector: '[data-testid="auto-import-paste-mode-select"]'
    kind: interactive
    optional: true
  - id: auto-import-save-button
    selector: '[data-testid="auto-import-save-button"]'
    kind: interactive
    optional: true
  - id: auto-import-reset-button
    selector: '[data-testid="auto-import-reset-button"]'
    kind: interactive
    optional: true
  - id: auto-import-candidate-dialog
    selector: '[data-testid="auto-import-candidate-dialog"]'
    kind: display
    optional: true
  - id: file-template-settings-dialog
    selector: '[data-testid="file-template-settings-dialog"]'
    kind: display
    optional: true
  - id: file-template-tab
    selector: '[data-testid^="file-template-tab-"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="file-template-tab-interface"]'
  - id: file-template-close-button
    selector: '[data-testid="file-template-close-button"]'
    kind: interactive
    optional: true
  - id: file-template-editor-textarea
    selector: '[data-testid="file-template-editor-textarea"]'
    kind: interactive
    optional: true
  - id: file-template-save-button
    selector: '[data-testid="file-template-save-button"]'
    kind: interactive
    optional: true
  - id: file-template-reset-button
    selector: '[data-testid="file-template-reset-button"]'
    kind: interactive
    optional: true
  - id: new-java-class-dialog
    selector: '[data-testid="new-java-class-dialog"]'
    kind: display
    optional: true
  - id: new-java-class-name-input
    selector: '[data-testid="new-java-class-name-input"]'
    kind: interactive
    optional: true
  - id: new-java-class-kind-select
    selector: '[data-testid="new-java-class-kind-select"]'
    kind: interactive
    optional: true
  - id: new-java-class-cancel
    selector: '[data-testid="new-java-class-cancel"]'
    kind: interactive
    optional: true
-->

- 编辑器工作台的壳层控件：文件树（add-folder/open-file 行）、编辑器 pane/tab-strip/.cm-content、底部 dock 的 terminal tab、split down/close、Ctrl+Tab Switcher 弹层与 Keymap 设置面。
- §8.19.10 C0–C7 gate 用例（TC-IDE-C*）以本 feature 为 covers owner；provider/native 部分的最高 claim 见各 case description。
- 双向系统文件剪贴板由 F25.1/F-WS-2 共同归属：TC-WS-089 browser 内存列表/VFS；TC-WS-090 三端 native 真格式独立读取、真实文件管理器 Paste 与目标 SHA256/空目录。既有菜单 Copy/Paste/Cut，树焦点 Win/Linux Ctrl+C/V、macOS Cmd+C/V；显式目标优先、最新系统 B 覆盖旧 A、空列表不重放、冲突与恢复、同根 Cut 保留。文件管理器动作权限/依赖缺失是失败，Wayland真实Paste仍是手工gap；不将browser或产品写→产品读当原生证据。本地不运行UI/剪贴板，用例待托管执行。
- Issue #792 外部文件/递归目录复制导入由 F25.1 与 F-WS-2 共同归属：TC-WS-087（browser HTML5 合成入口/VFS）、TC-WS-088（native Tauri 合成入口/真实磁盘 SHA256），覆盖根/目录悬停与 leave、rootId 多根路由、中文/空格/二进制/空目录、冲突不覆盖与失败后新文件重试、文件/空白不导入。`status-bar-message` 验证完成/冲突提示，瞬时 Importing 文案只保留观察不设虚假时序断言。用例与工具单测/静态检查不代表真实 OS 手势或 UI 已执行；browser/native 与完整 crash-regression 通过 GitHub `qa-ui-auto-platforms`、匹配源码的 QA release 二进制统一运行，本地不启动 UI 测试。

### 25.2 Provider 语义快照与重构一致性 🟡

<!-- feature
id: F25.2
status: partial
area: code-workspace/semantic-analysis
components: [CodeWorkspaceTab, SearchEverywhere, ReferencesPanel, ProblemsPanel, AnalysisPanel]
files:
  - src/components/editor/CodeWorkspaceTab.tsx
  - src/components/editor/workspace/SearchEverywhere.tsx
  - src/components/editor/workspace/WorkspacePopupsHost.tsx
  - src/components/editor/workspace/codeWorkspaceModel.ts
  - src/components/editor/workspace/inspectionProfile.ts
  - src/components/editor/workspace/inspectionEvidence.ts
  - src/components/editor/workspace/safeDelete.ts
  - src/components/editor/workspace/semanticWorkspaceEdit.ts
  - src/components/editor/workspace/workspaceSemanticIndex.ts
  - src/components/editor/workspace/useWorkspaceSemanticIndex.ts
  - src/components/editor/workspace/workspaceEditApply.ts
  - src/components/editor/workspace/useWorkspaceLspSession.ts
  - src/components/editor/workspace/panels/ProblemsPanel.tsx
  - src/components/editor/workspace/panels/AnalysisPanel.tsx
  - src/components/editor/workspace/panels/ReferencesPanel.tsx
  - src/lib/editor/lsp.ts
controls:
  - id: analysis-tab
    selector: '[data-testid="code-workspace-bottom-tab-analysis"]'
    kind: interactive
  - id: analysis-panel
    selector: '[data-testid="code-workspace-analysis-panel"]'
    kind: display
  - id: analysis-semantic-index
    selector: '[data-testid="analysis-semantic-index"]'
    kind: display
  - id: analysis-lsp-status
    selector: '[data-testid="analysis-lsp-status"]'
    kind: display
  - id: analysis-inspection-profile
    selector: '[data-testid="analysis-inspection-profile"]'
    kind: display
  - id: analysis-inspection-baseline
    selector: '[data-testid="analysis-inspection-baseline"]'
    kind: display
  - id: analysis-baseline-create
    selector: '[data-testid="analysis-baseline-create"]'
    kind: interactive
  - id: analysis-baseline-import
    selector: '[data-testid="analysis-baseline-import"]'
    kind: interactive
  - id: analysis-baseline-export
    selector: '[data-testid="analysis-baseline-export"]'
    kind: interactive
    optional: true
  - id: analysis-baseline-clear
    selector: '[data-testid="analysis-baseline-clear"]'
    kind: interactive
    optional: true
  - id: analysis-inspection-suppressions
    selector: '[data-testid="analysis-inspection-suppressions"]'
    kind: display
  - id: problems-suppress-line
    selector: '[data-testid="context-menu-item-hide-this-diagnostic-locally-line"]'
    kind: interactive
    optional: true       # requires a provider diagnostic in Problems
  - id: problems-suppress-file
    selector: '[data-testid="context-menu-item-hide-this-diagnostic-locally-whole-file"]'
    kind: interactive
    optional: true       # requires a provider diagnostic in Problems
  - id: problems-add-baseline
    selector: '[data-testid="context-menu-item-add-to-inspection-baseline"]'
    kind: interactive
    optional: true       # requires a provider diagnostic in Problems
  - id: analysis-data-flow
    selector: '[data-testid="analysis-data-flow"]'
    kind: display
  - id: references-semantic-index
    selector: '[data-testid="references-semantic-index"]'
    kind: display
    optional: true       # requires a provider-backed Find Usages request
  - id: search-semantic-index
    selector: '[data-testid="search-everywhere-semantic-index"]'
    kind: display
    optional: true       # requires workspace-symbol capability and a symbol query
  - id: search-symbol-provider-status
    selector: '[data-testid="search-everywhere-symbol-provider-status"]'
    kind: display
    optional: true       # requires a workspace-symbol query response
  - id: analysis-evidence-proof-level
    selector: '[data-testid="analysis-evidence-proof-level"]'
    kind: display
    optional: true       # requires a provider diagnostic with analysis evidence
  - id: analysis-evidence-flow-steps
    selector: '[data-testid="analysis-evidence-flow-steps"]'
    kind: display
    optional: true       # requires structured provider flow metadata
-->

- Analysis/Problems 面板呈现 provider capability、CodeActionKind、semantic token、诊断元数据、related locations 与可持久化 inspection 展示规则；支持文件/行 suppression、稳定 provider-message baseline 的创建/导入/导出/移除。
- Provider semantic snapshot 以 workspace revision 判定结果新鲜度，generation 仅仲裁异步查询发布顺序；保存、编辑、watcher、资源操作、WorkspaceEdit、工程根变化、LSP/SDK 重启及 provider progress 会统一失效或阻断快照。
- Rename、Safe Delete、Code Action/Refactor 在查询前等待活跃 editor buffer 的 LSP 同步，并在 resolve、菜单执行、确认对话框结束、WorkspaceEdit 最终 mutation 与 server-initiated `workspace/applyEdit` 前重复校验 revision。
- References 与 Search Everywhere 绑定各自结果来源，后续无关查询不会把旧列表错误标成 ready；workspace symbol 显示 ready session/provider 覆盖、失败/跳过计数和有界状态；Rename/Refactor/Safe Delete 的 semantic WorkspaceEdit 拒绝 workspace 外路径，Safe Delete 对 unresolved reference 硬阻断。Analysis 仅分类和展示 provider 已返回的 nullability/taint/data-flow/related-location evidence，并区分 structured/text-inferred/related-location proof level 与有界 flow steps，不执行客户端推断。当前仍不等同于 IntelliJ PSI/stub index；自有索引、原生 inspection、跨过程 data-flow/nullability/taint 引擎仍未完成。

### 25.3 编辑器外观、智能提示配置与上下文动作 ✅

<!-- feature
id: F25.3
status: done
area: code-workspace/appearance-and-actions
components: [CodeWorkspaceTab, WorkspaceEditorAppearanceSettingsDialog, WorkspaceIntelligenceSettingsDialog, TabSwitcher, KeymapCheatSheetDialog, QuickDocPopup, DocumentationPane]
files:
  - src/components/editor/CodeWorkspaceTab.tsx
  - src/components/editor/workspace/WorkspaceEditorAppearanceSettingsDialog.tsx
  - src/components/editor/workspace/WorkspaceIntelligenceSettingsDialog.tsx
  - src/components/editor/workspace/TabSwitcher.tsx
  - src/components/editor/workspace/editorAppearanceProfile.ts
  - src/components/editor/workspace/editorAppearanceExtension.ts
  - src/components/editor/workspace/intelligencePreferences.ts
  - src/components/editor/workspace/editorContextMenu.ts
  - src/components/editor/workspace/workspaceActionHost.ts
controls:
  - id: appearance-dialog
    selector: '[data-testid="workspace-editor-appearance-settings-dialog"]'
    kind: display
    optional: true
  - id: appearance-close
    selector: '[data-testid="workspace-editor-appearance-close"]'
    kind: interactive
    optional: true
  - id: appearance-font-family
    selector: '[data-testid="workspace-editor-appearance-font-family"]'
    kind: interactive
    optional: true
  - id: appearance-font-size-px
    selector: '[data-testid="workspace-editor-appearance-font-size-px"]'
    kind: interactive
    optional: true
  - id: appearance-line-height
    selector: '[data-testid="workspace-editor-appearance-line-height"]'
    kind: interactive
    optional: true
  - id: appearance-ligatures
    selector: '[data-testid="workspace-editor-appearance-ligatures"]'
    kind: interactive
    optional: true
  - id: appearance-color-scheme-id
    selector: '[data-testid="workspace-editor-appearance-color-scheme-id"]'
    kind: interactive
    optional: true
  - id: appearance-high-contrast
    selector: '[data-testid="workspace-editor-appearance-high-contrast"]'
    kind: interactive
    optional: true
  - id: appearance-zoom-scope
    selector: '[data-testid="workspace-editor-appearance-zoom-scope"]'
    kind: interactive
    optional: true
  - id: editor-zoom-reset
    selector: '[data-testid="code-workspace-zoom-reset"]'
    kind: interactive
    optional: true
  - id: appearance-soft-wrap-patterns
    selector: '[data-testid="workspace-editor-appearance-soft-wrap-patterns"]'
    kind: interactive
    optional: true
  - id: appearance-soft-wrap-use-original-indent
    selector: '[data-testid="workspace-editor-appearance-soft-wrap-use-original-indent"]'
    kind: interactive
    optional: true
  - id: appearance-soft-wrap-additional-indent
    selector: '[data-testid="workspace-editor-appearance-soft-wrap-additional-indent"]'
    kind: interactive
    optional: true
  - id: appearance-soft-wrap-show-markers
    selector: '[data-testid="workspace-editor-appearance-soft-wrap-show-markers"]'
    kind: interactive
    optional: true
  - id: appearance-virtual-space-after-line-end
    selector: '[data-testid="workspace-editor-appearance-virtual-space-after-line-end"]'
    kind: interactive
    optional: true
  - id: appearance-virtual-space-at-file-bottom
    selector: '[data-testid="workspace-editor-appearance-virtual-space-at-file-bottom"]'
    kind: interactive
    optional: true
  - id: appearance-breadcrumbs-visible
    selector: '[data-testid="workspace-editor-appearance-breadcrumbs-visible"]'
    kind: interactive
    optional: true
  - id: appearance-breadcrumbs-placement
    selector: '[data-testid="workspace-editor-appearance-breadcrumbs-placement"]'
    kind: interactive
    optional: true
  - id: appearance-breadcrumbs-languages
    selector: '[data-testid="workspace-editor-appearance-breadcrumbs-languages"]'
    kind: interactive
    optional: true
  - id: appearance-reset
    selector: '[data-testid="workspace-editor-appearance-reset"]'
    kind: interactive
    optional: true
  - id: appearance-cancel
    selector: '[data-testid="workspace-editor-appearance-cancel"]'
    kind: interactive
    optional: true
  - id: appearance-apply
    selector: '[data-testid="workspace-editor-appearance-apply"]'
    kind: interactive
    optional: true
  - id: appearance-clipboard-history-enabled
    selector: '[data-testid="workspace-editor-appearance-clipboard-history-enabled"]'
    kind: interactive
    optional: true
  - id: appearance-clipboard-max-items
    selector: '[data-testid="workspace-editor-appearance-clipboard-max-items"]'
    kind: interactive
    optional: true
  - id: appearance-clipboard-max-bytes
    selector: '[data-testid="workspace-editor-appearance-clipboard-max-bytes"]'
    kind: interactive
    optional: true
  - id: appearance-clipboard-clear
    selector: '[data-testid="workspace-editor-appearance-clipboard-clear"]'
    kind: interactive
    optional: true
  - id: intelligence-dialog
    selector: '[data-testid="workspace-intelligence-settings-dialog"]'
    kind: display
    optional: true
  - id: intelligence-quick-doc-hover-enabled
    selector: '[data-testid="workspace-quick-doc-hover-enabled"]'
    kind: interactive
    optional: true
  - id: intelligence-quick-doc-hover-delay
    selector: '[data-testid="workspace-quick-doc-hover-delay"]'
    kind: interactive
    optional: true
  - id: intelligence-quick-doc-default-target
    selector: '[data-testid="workspace-quick-doc-default-target"]'
    kind: interactive
    optional: true
  - id: intelligence-parameter-info-auto-popup
    selector: '[data-testid="workspace-parameter-info-auto-popup"]'
    kind: interactive
    optional: true
  - id: intelligence-parameter-info-delay
    selector: '[data-testid="workspace-parameter-info-delay"]'
    kind: interactive
    optional: true
  - id: intelligence-parameter-info-full-signatures
    selector: '[data-testid="workspace-parameter-info-full-signatures"]'
    kind: interactive
    optional: true
  - id: intelligence-reset
    selector: '[data-testid="workspace-intelligence-settings-reset"]'
    kind: interactive
    optional: true
  - id: intelligence-cancel
    selector: '[data-testid="workspace-intelligence-settings-cancel"]'
    kind: interactive
    optional: true
  - id: intelligence-apply
    selector: '[data-testid="workspace-intelligence-settings-apply"]'
    kind: interactive
    optional: true
  - id: tab-switcher
    selector: '[data-testid="workspace-tab-switcher"]'
    kind: display
    optional: true
  - id: keymap-cheatsheet
    selector: '[data-testid="keymap-cheatsheet-dialog"]'
    kind: display
    optional: true
  - id: keymap-search-input
    selector: '[data-testid="keymap-search-input"]'
    kind: interactive
    optional: true
  - id: keymap-category
    selector: '[data-testid^="keymap-category-"]'
    kind: interactive
    optional: true
  - id: keymap-item
    selector: '[data-testid^="keymap-item-"]'
    kind: display
    optional: true
    aliases:
      - '[data-testid="keymap-item-workspace.renameSymbol"]'
      - '[data-testid="keymap-item-workspace.extractMethod"]'
  - id: keymap-cheatsheet-footer-close
    selector: '[data-testid="keymap-cheatsheet-footer-close"]'
    kind: interactive
  - id: keymap-cheatsheet-close         # header X; ED-PARITY-004 S7 asserts its search box owns the keyboard
    selector: '[data-testid="keymap-cheatsheet-close"]'
    kind: interactive
    optional: true
  - id: context-cut
    selector: '[data-testid="editor-context-cut"]'
    kind: interactive
    optional: true
  - id: context-copy
    selector: '[data-testid="editor-context-copy"]'
    kind: interactive
    optional: true
  - id: context-paste
    selector: '[data-testid="editor-context-paste"]'
    kind: interactive
    optional: true
  - id: context-goto-definition
    selector: '[data-testid="editor-context-goto-definition"]'
    kind: interactive
    optional: true
  - id: context-goto-declaration
    selector: '[data-testid="editor-context-goto-declaration"]'
    kind: interactive
    optional: true
  - id: context-format
    selector: '[data-testid="editor-context-format"]'
    kind: interactive
    optional: true
  - id: editor-context-goto          # ED-PARITY-021 Go To › submenu parent
    selector: '[data-testid="editor-context-goto"]'
    kind: interactive
    optional: true
  - id: tab-menu-close-other-tabs    # ED-PARITY-021 tab menu availability
    selector: '[data-testid="context-menu-item-close-other-tabs"]'
    kind: interactive
    optional: true
  - id: tab-menu-close-tabs-right
    selector: '[data-testid="context-menu-item-close-tabs-to-the-right"]'
    kind: interactive
    optional: true
-->

- 编辑器外观配置支持字体族、字号、行高、连字、高对比度主题、活动/全部编辑器缩放范围、软换行路径 glob、虚拟光标空间与面包屑多语言过滤。
- 智能提示设置支持 Quick Documentation 悬停延迟与默认窗格/弹出框目标、Parameter Info 自动触发与完整重载签名开关。
- 支持 IDEA 风格 Ctrl+Tab 标签切换器（MRU 顺序、鼠标悬停预览、释放即切换）与统一动作快照投影的快捷键速查表及右键上下文菜单。

### 25.6 Java Structural Search（ED-PARITY-009）🟡

<!-- feature
id: F25.6
status: partial
area: editor/structural-search
components: [StructuralSearchDialog, StructuralSearchPanel, useStructuralSearchSession, CodeWorkspaceTab]
files:
  - src/components/editor/workspace/StructuralSearchDialog.tsx
  - src/components/editor/workspace/panels/StructuralSearchPanel.tsx
  - src/components/editor/workspace/useStructuralSearchSession.ts
  - src/components/editor/workspace/companionCapabilities.ts
  - src/lib/editor/structuralSearch.ts
  - src/stubs/parity009StructuralSearch.ts
  - src-tauri/src/structural_search.rs
controls:
  - id: structural-search-templates   # ED-PARITY-016 Recent / Existing Templates pane
    selector: '[data-testid="structural-search-templates"]'
    kind: display
    optional: true
  - id: structural-search-template-item
    selector: '[data-testid="structural-search-template-item"]'
    kind: interactive
    optional: true
  - id: structural-search-add-filter
    selector: '[data-testid="structural-search-add-filter"]'
    kind: interactive
    optional: true
  - id: structural-search-filter-menu
    selector: '[data-testid="structural-search-filter-menu"]'
    kind: display
    optional: true
  - id: structural-search-filter-option
    selector: '[data-testid="structural-search-filter-option-text"]'
    kind: interactive
    optional: true
    aliases:
      - '[data-testid="structural-search-filter-option-count"]'
      - '[data-testid="structural-search-filter-option-type"]'
      - '[data-testid="structural-search-filter-option-reference"]'
      - '[data-testid="structural-search-filter-option-script"]'
  - id: structural-search-filter-reason
    selector: '[data-testid="structural-search-filter-reason"]'
    kind: display
    optional: true
  - id: structural-search-dialog
    selector: '[data-testid="structural-search-dialog"]'
    kind: display
  - id: structural-search-template
    selector: '[data-testid="structural-search-template"]'
    kind: interactive
  - id: structural-search-language
    selector: '[data-testid="structural-search-language"]'
    kind: display
  - id: structural-search-variable-row
    selector: '[data-testid="structural-search-variable-row"]'
    kind: interactive
    optional: true
  - id: structural-search-variable-text
    selector: '[data-testid="structural-search-variable-text"]'
    kind: interactive
  - id: structural-search-variable-invert
    selector: '[data-testid="structural-search-variable-invert"]'
    kind: interactive
  - id: structural-search-match-case
    selector: '[data-testid="structural-search-match-case"]'
    kind: interactive
    optional: true
  - id: structural-search-scope-workspace
    selector: '[data-testid="structural-search-scope-workspace"]'
    kind: interactive
  - id: structural-search-scope-module
    selector: '[data-testid="structural-search-scope-module"]'
    kind: interactive
  - id: structural-search-scope-file
    selector: '[data-testid="structural-search-scope-file"]'
    kind: interactive
    optional: true
  - id: structural-search-find
    selector: '[data-testid="structural-search-find"]'
    kind: interactive
  - id: structural-search-cancel
    selector: '[data-testid="structural-search-cancel"]'
    kind: interactive
  - id: structural-search-running
    selector: '[data-testid="structural-search-running"]'
    kind: display
  - id: structural-search-error
    selector: '[data-testid="structural-search-error"]'
    kind: display
  - id: structural-search-unavailable
    selector: '[data-testid="structural-search-unavailable"]'
    kind: display
  - id: structural-search-panel
    selector: '[data-testid="structural-search-panel"]'
    kind: display
  - id: structural-search-summary
    selector: '[data-testid="structural-search-summary"]'
    kind: display
  - id: structural-search-results
    selector: '[data-testid="structural-search-results"]'
    kind: interactive
  - id: structural-search-node
    selector: '[data-testid="structural-search-node"]'
    kind: interactive
  - id: structural-search-match
    selector: '[data-testid="structural-search-match"]'
    kind: interactive
  - id: structural-search-empty
    selector: '[data-testid="structural-search-empty"]'
    kind: display
  - id: structural-search-cancelled
    selector: '[data-testid="structural-search-cancelled"]'
    kind: display
  - id: structural-search-edit-query
    selector: '[data-testid="structural-search-edit-query"]'
    kind: interactive
  - id: structural-search-backend
    selector: '[data-testid="structural-search-backend"]'
    kind: display
  - id: bottom-tab-structural
    selector: '[data-testid="code-workspace-bottom-tab-structural"]'
    kind: interactive
-->

- `Search Structurally…`（Actions 入口，无默认快捷键）打开 Java 模板对话框：`$var$` 变量、Count [1,1]、Text（正则）/Invert 修饰符、Match case、In Project/Module/Current File 范围。
- 搜索优先使用所有已加载 Java 编辑器的快照，包含非活动 dirty 缓冲，按所选范围过滤且不保存磁盘。无法读取、非 UTF-8、超过 2 MiB 或 parser 未完成时显示带路径的类型化错误，不能当作空结果；TC-IDE-PARITY-009-05/06 覆盖缓冲/范围/错误恢复与 native 零写入。
- 原生后端为 tree-sitter-java AST 匹配（节点类型 + 叶子 token），排除注释、字符串与相似调用；无 regex 回退，不可用/无效模板/不支持的修饰符均为类型化状态。结果进入底部 “Structural Search” 工具窗：文件 → 类 → 方法 → 位置树，预览/打开并选中匹配范围；Esc/Cancel 取消并释放请求。Replace、Type/Reference/Script 修饰符与其他语言尚未实现。

## 26. Git file actions and Diff Viewport

<!-- feature
id: F26.1
status: done
area: git/diff
components: [GitPanel, GitSidebar, WorktreesView, WorktreeForm, CommitLog, WorkspaceCommitLog, CompareView, DiffPane, DiffViewer]
files:
  - src/components/git/GitSidebar.tsx
  - src/components/git/panel/GitPanelView.tsx
  - src/components/git/panel/WorktreesView.tsx
  - src/components/git/panel/WorktreeForm.tsx
  - src/lib/gitWorktrees.ts
  - src-tauri/src/git/linked_worktrees.rs
  - src/components/git/GitPanel.tsx
  - src/components/git/CommitLog.tsx
  - src/components/git/WorkspaceCommitLog.tsx
  - src/components/git/CompareView.tsx
  - src/components/git/shared/DiffPane.tsx
  - src/components/git/shared/fileActions.ts
  - src/components/git/shared/changeStatus.ts
  - src/components/git/shared/ChangesListToolbar.tsx
  - src/components/git/ChangesTree.tsx
  - src/components/git/changes/presentation.ts
  - src/components/git/changes/flat.tsx
  - src/components/git/panel/ChangesView.tsx
  - src/components/git/shared/useGitFileContextMenu.tsx
  - src/components/git/panel/menus.tsx
  - src/components/git/workspace/changeMenu.ts
  - src/components/git/DiffViewer.tsx
controls:
  - id: git-branch-row
    selector: '[data-testid="git-branch-row"]'
    kind: interactive
  - id: workspace-repo-selector-menu
    selector: '[data-testid="workspace-repo-selector-menu"]'
    kind: interactive
  - id: git-worktrees-tab
    selector: '[data-testid="git-worktrees-tab"]'
    kind: interactive
  - id: git-worktrees-view
    selector: '[data-testid="git-worktrees-view"]'
    kind: display
  - id: git-worktree-row
    selector: '[data-testid="git-worktree-row"]'
    kind: interactive
  - id: git-worktree-form
    selector: '[data-testid="git-worktree-form"]'
    kind: display
  - id: git-worktree-add
    selector: '[data-testid="git-worktree-add"]'
    kind: interactive
  - id: git-worktree-directory
    selector: '[data-testid="git-worktree-directory"]'
    kind: interactive
  - id: git-worktree-branch
    selector: '[data-testid="git-worktree-branch"]'
    kind: interactive
  - id: git-worktree-revision
    selector: '[data-testid="git-worktree-revision"]'
    kind: interactive
  - id: git-worktree-submit
    selector: '[data-testid="git-worktree-submit"]'
    kind: interactive
  - id: git-worktree-repository
    selector: '[data-testid="git-worktree-repository"]'
    kind: interactive
  - id: git-worktree-search
    selector: '[data-testid="git-worktree-search"]'
    kind: interactive
  - id: git-worktree-refresh
    selector: '[data-testid="git-worktree-refresh"]'
    kind: interactive
  - id: context-menu-item-lock
    selector: '[data-testid="context-menu-item-lock"]'
    kind: interactive
  - id: git-worktree-lock
    selector: '[data-testid="git-worktree-lock"]'
    kind: interactive
  - id: git-worktree-unlock
    selector: '[data-testid="git-worktree-unlock"]'
    kind: interactive
  - id: git-worktree-open
    selector: '[data-testid="git-worktree-open"]'
    kind: interactive
  - id: git-worktree-copy
    selector: '[data-testid="git-worktree-copy"]'
    kind: interactive
  - id: git-worktree-move
    selector: '[data-testid="git-worktree-move"]'
    kind: interactive
  - id: git-worktree-remove
    selector: '[data-testid="git-worktree-remove"]'
    kind: interactive
  - id: git-change-row
    selector: '[data-testid="git-change-row"]'
    kind: interactive
  - id: git-change-status
    selector: '[data-testid="git-change-status"]'
    kind: display
  - id: git-log-file-status
    selector: '[data-testid="git-log-file-status"]'
    kind: display
  - id: git-changes-list-resize-handle
    selector: '[data-testid="git-changes-list-resize-handle"]'
    kind: interactive
  - id: git-changes-more-actions
    selector: 'button[aria-label="More change actions"]'
    kind: interactive
  - id: git-file-copy-path
    selector: '[data-testid="git-file-copy-path"]'
    kind: interactive
  - id: git-file-copy-relative-path
    selector: '[data-testid="git-file-copy-relative-path"]'
    kind: interactive
  - id: git-log-diff-maximize
    selector: '.git-log-view [data-testid="git-diff-maximize"]'
    kind: interactive
    optional: true
  - id: git-file-reveal-tao
    selector: '[data-testid="git-file-reveal-tao"]'
    kind: interactive
    optional: true
  - id: git-diff-maximize
    selector: '[data-testid="git-diff-maximize"]'
    kind: interactive
    optional: true
  - id: git-sidebar-maximize
    selector: '[data-testid="git-sidebar-maximize"]'
    kind: interactive
    optional: true
  - id: git-file-reveal
    selector: '[data-testid="git-file-reveal"]'
    kind: interactive
  - id: git-file-open-terminal
    selector: '[data-testid="git-file-open-terminal"]'
    kind: interactive
  - id: git-panel
    selector: '[data-testid="git-panel"]'
    kind: display
  - id: git-log-tab
    selector: '[data-testid="git-log-tab"]'
    kind: interactive
  - id: git-log-commit
    selector: '[data-testid="git-log-commit"]'
    kind: interactive
  - id: git-log-message-filter
    selector: 'input[aria-label="Filter messages"]'
    kind: interactive
  - id: git-log-file
    selector: '[data-testid="git-log-file"]'
    kind: interactive
  - id: diff-viewer
    selector: '[data-testid="git-diff-viewer"]'
    kind: display
    aliases: ['.git-log-view [data-testid="git-diff-viewer"]']
  - id: diff-render-anyway
    selector: '[data-testid="git-diff-render-anyway"]'
    kind: interactive
    optional: true
    aliases: ['.git-log-view [data-testid="git-diff-render-anyway"]']
  - id: diff-mode-split
    selector: '[data-testid="git-diff-mode-split"]'
    kind: interactive
    aliases: ['.git-log-view [data-testid="git-diff-mode-split"]']
  - id: diff-mode-unified
    selector: '[data-testid="git-diff-mode-unified"]'
    kind: interactive
    aliases: ['.git-log-view [data-testid="git-diff-mode-unified"]']
  - id: diff-sync-scroll
    selector: '[data-testid="git-diff-sync-scroll"]'
    kind: interactive
    aliases: ['.git-log-view [data-testid="git-diff-sync-scroll"]']
  - id: diff-splitter
    selector: '[data-testid="git-diff-splitter"]'
    kind: interactive
    aliases: ['.git-log-view [data-testid="git-diff-splitter"]']
  - id: diff-left-scroll
    selector: '[data-testid="git-diff-left-scroll"]'
    kind: display
    aliases: ['.git-log-view [data-testid="git-diff-left-scroll"]']
  - id: diff-right-scroll
    selector: '[data-testid="git-diff-right-scroll"]'
    kind: display
    aliases: ['.git-log-view [data-testid="git-diff-right-scroll"]']
  - id: diff-previous
    selector: '[data-testid="git-diff-prev"]'
    kind: interactive
    aliases: ['.git-log-view [data-testid="git-diff-prev"]']
  - id: diff-next
    selector: '[data-testid="git-diff-next"]'
    kind: interactive
    aliases: ['.git-log-view [data-testid="git-diff-next"]']
  - id: git-log-list-resize-handle
    selector: '[data-testid="git-log-list-resize-handle"]'
    kind: interactive
    optional: true
    aliases: ['.git-log-view [data-testid="git-log-list-resize-handle"]']
  - id: git-log-files-resize-handle
    selector: '[data-testid="git-log-files-resize-handle"]'
    kind: interactive
    optional: true
    aliases: ['.git-log-view [data-testid="git-log-files-resize-handle"]']
-->

- Changes 工具栏在宽窄布局均只保留一个 Tree/Flat 切换入口。Changes 树形/平铺列表与 Log 共用按变更类型配色：Modified 蓝色、Added 绿色、Deleted/冲突红色、Renamed/Copied 紫色、Untracked 琥珀色；暂存状态不改变类型颜色。
- Git Log、聚合 Workspace Git Log 和 Compare 复用 `DiffViewer` 展示文本差异；Split 模式支持拖动/键盘调整左右正文宽度，并在新视图与差异导航时从行首开始显示。
- 横向滚动由两侧 CodeMirror 编辑器独立保留，纵向同步继续按已有开关工作；非文本和大文件保护分支不创建可操作分割控件。

### 26.2 多仓库 Changes 与 diff 上下文（ED-PARITY-008）🟡

<!-- feature
id: F26.2
status: partial
area: git/workspace-changes
components: [WorkspaceGitManager, WorkspaceChangesView, DiffPane, DiffViewer, GitPanel]
files:
  - src/components/git/WorkspaceGitManager.tsx
  - src/components/git/WorkspaceChangesView.tsx
  - src/components/git/shared/DiffPane.tsx
  - src/components/git/DiffViewer.tsx
  - src/components/git/GitPanel.tsx
  - src/stubs/parity008Git.ts
  - src-tauri/src/git.rs
controls:
  - id: workspace-git-manager
    selector: '[data-testid="workspace-git-manager"]'
    kind: display
  - id: workspace-change-row
    selector: '[data-testid="workspace-change-row"]'
    kind: interactive
  - id: workspace-flat-repo-header
    selector: '[data-testid="workspace-flat-repo-header"]'
    kind: display
  - id: workspace-diff-title
    selector: '[data-testid="workspace-diff-title"]'
    kind: display
  - id: workspace-diff-file-position
    selector: '[data-testid="workspace-diff-file-position"]'
    kind: display
  - id: workspace-diff-prev-file
    selector: '[data-testid="workspace-diff-prev-file"]'
    kind: interactive
  - id: workspace-diff-next-file
    selector: '[data-testid="workspace-diff-next-file"]'
    kind: interactive
  - id: workspace-diff-old-label
    selector: '[data-testid="workspace-diff-old-label"]'
    kind: display
  - id: workspace-diff-new-label
    selector: '[data-testid="workspace-diff-new-label"]'
    kind: display
  - id: git-diff-discard
    selector: '[data-testid="git-diff-discard"]'
    kind: interactive
  - id: git-diff-stage
    selector: '[data-testid="git-diff-stage"]'
    kind: interactive
    optional: true
  - id: git-diff-unstage
    selector: '[data-testid="git-diff-unstage"]'
    kind: interactive
    optional: true
-->

- Workspace Git 的 Changes 按仓库分组；diff 面板显示 `HEAD <oid>` / `Working tree` 两侧标签与 `n/N files` 上一个/下一个文件导航，顺序与平铺列表一致（未跟踪文件内联计入，IDEA 另置 Unversioned 节点）。
- 快照请求按 repoRoot 分代，diff pair 按 repoRoot+path+状态+快照版本键控：迟到响应不污染新仓库；只读快照使用 `git --no-optional-locks status`，不回写 `.git/index`。

## 27. MFA 验证器（TOTP / HOTP）

### 27.1 MFA 标签、列表组织、编辑与二维码导出 ✅

<!-- feature
id: F-MFA-1
status: done
area: tools/mfa
components: [MfaTab, MfaPanel, MfaAccountRow, MfaCountdown, MfaEditDialog, MfaQrDialog, VaultGate]
files:
  - src-tauri/src/mfa/mod.rs
  - src-tauri/src/mfa/crypto.rs
  - src-tauri/src/mfa/store.rs
  - src-tauri/src/mfa/commands.rs
  - src-tauri/src/mfa/backend.rs
  - src-tauri/crates/taomni-mfa-api/src/
  - src-tauri/crates/taomni-mfa-engine/src/
  - src/lib/mfa/types.ts
  - src/lib/mfa/ipc.ts
  - src/lib/mfa/sort.ts
  - src/lib/mfa/format.ts
  - src/lib/mfa/qrSvg.ts
  - src/stores/mfaStore.ts
  - src/stubs/mfaStub.ts
  - src-tauri/plugins/mfa/renderer/MfaTab.tsx
  - src-tauri/plugins/mfa/renderer/MfaPanel.tsx
  - src-tauri/plugins/mfa/renderer/MfaAccountRow.tsx
  - src-tauri/plugins/mfa/renderer/MfaCountdown.tsx
  - src-tauri/plugins/mfa/renderer/MfaEditDialog.tsx
  - src-tauri/plugins/mfa/renderer/MfaQrDialog.tsx
  - src/components/vault/VaultGate.tsx
controls:
  - id: open-sidebar
    selector: '[data-testid="sidebar-tool-mfa"]'
    kind: interactive
  - id: open-menu
    selector: '[data-testid="context-menu-item-mfa"]'
    kind: interactive
    optional: true       # app menu (Tools); the macOS desktop app uses the native menu
  - id: tab
    selector: '[data-testid="mfa-tab"]'
    kind: display
  - id: gate-placeholder
    selector: '[data-testid="vault-gate-placeholder"]'
    kind: display
  - id: gate-action
    selector: '[data-testid="vault-gate-action"]'
    kind: interactive
  - id: panel
    selector: '[data-testid="mfa-panel"]'
    kind: display
  - id: search
    selector: '[data-testid="mfa-search"]'
    kind: interactive
  - id: group-filter
    selector: '[data-testid="mfa-group-filter"]'
    kind: interactive
  - id: sort-mode
    selector: '[data-testid="mfa-sort-mode"]'
    kind: interactive
  - id: add
    selector: '[data-testid="mfa-add"]'
    kind: interactive
  - id: empty
    selector: '[data-testid="mfa-empty"]'
    kind: display
  - id: empty-add-secret
    selector: '[data-testid="mfa-empty-add-secret"]'
    kind: interactive
  - id: empty-add-image
    selector: '[data-testid="mfa-empty-add-image"]'
    kind: interactive
  - id: empty-add-screen
    selector: '[data-testid="mfa-empty-add-screen"]'
    kind: interactive
  - id: empty-add-camera
    selector: '[data-testid="mfa-empty-add-camera"]'
    kind: interactive
  - id: no-results
    selector: '[data-testid="mfa-no-results"]'
    kind: display
  - id: list
    selector: '[data-testid="mfa-list"]'
    kind: display
    optional: true       # container; rows carry the assertions
  - id: status
    selector: '[data-testid="mfa-status"]'
    kind: display
  - id: row
    selector: '[data-testid="mfa-account-row"]'
    kind: interactive    # right-click opens the account menu
  - id: code
    selector: '[data-testid="mfa-account-code"]'
    kind: interactive
  - id: next-code
    selector: '[data-testid="mfa-account-next-code"]'
    kind: interactive
    optional: true       # only in the last 10 s of a TOTP window
  - id: countdown
    selector: '[data-testid="mfa-account-countdown"]'
    kind: display
  - id: group-pill
    selector: '[data-testid="mfa-account-group"]'
    kind: display
  - id: issuer-label
    selector: '[data-testid="mfa-account-issuer"]'
    kind: display
    optional: true       # rows are asserted through data-issuer
  - id: account-label
    selector: '[data-testid="mfa-account-name"]'
    kind: display
    optional: true       # rows are asserted through data-account
  - id: avatar
    selector: '[data-testid="mfa-account-avatar"]'
    kind: display
    optional: true
  - id: hotp-next
    selector: '[data-testid="mfa-account-hotp-next"]'
    kind: interactive
  - id: copy
    selector: '[data-testid="mfa-account-copy"]'
    kind: interactive
  - id: pin
    selector: '[data-testid="mfa-account-pin"]'
    kind: interactive
  - id: menu
    selector: '[data-testid="mfa-account-menu"]'
    kind: interactive
  - id: drag
    selector: '[data-testid="mfa-account-drag"]'
    kind: interactive
  - id: menu-edit
    selector: '[data-testid="mfa-menu-edit"]'
    kind: interactive
  - id: menu-qr
    selector: '[data-testid="mfa-menu-qr"]'
    kind: interactive
  - id: menu-copy-secret
    selector: '[data-testid="mfa-menu-copy-secret"]'
    kind: interactive
  - id: menu-pin
    selector: '[data-testid="mfa-menu-pin"]'
    kind: interactive
  - id: menu-move-up
    selector: '[data-testid="mfa-menu-move-up"]'
    kind: interactive
  - id: menu-move-down
    selector: '[data-testid="mfa-menu-move-down"]'
    kind: interactive
  - id: menu-delete
    selector: '[data-testid="mfa-menu-delete"]'
    kind: interactive
  - id: edit-dialog
    selector: '[data-testid="mfa-edit-dialog"]'
    kind: display
  - id: edit-issuer
    selector: '[data-testid="mfa-edit-issuer"]'
    kind: interactive
  - id: edit-account
    selector: '[data-testid="mfa-edit-account"]'
    kind: interactive
  - id: edit-group
    selector: '[data-testid="mfa-edit-group"]'
    kind: interactive
  - id: edit-note
    selector: '[data-testid="mfa-edit-note"]'
    kind: interactive
  - id: edit-error
    selector: '[data-testid="mfa-edit-error"]'
    kind: display
  - id: edit-save
    selector: '[data-testid="mfa-edit-save"]'
    kind: interactive
  - id: edit-cancel
    selector: '[data-testid="mfa-edit-cancel"]'
    kind: interactive
  - id: qr-dialog
    selector: '[data-testid="mfa-qr-dialog"]'
    kind: display
  - id: qr-password
    selector: '[data-testid="mfa-qr-password"]'
    kind: interactive
  - id: qr-reveal
    selector: '[data-testid="mfa-qr-reveal"]'
    kind: interactive
  - id: qr-image
    selector: '[data-testid="mfa-qr-image"]'
    kind: display
  - id: qr-secret
    selector: '[data-testid="mfa-qr-secret"]'
    kind: display
    optional: true
  - id: qr-toggle-secret
    selector: '[data-testid="mfa-qr-toggle-secret"]'
    kind: interactive
    optional: true
  - id: qr-copy-secret
    selector: '[data-testid="mfa-qr-copy-secret"]'
    kind: interactive
    optional: true
  - id: qr-copy-uri
    selector: '[data-testid="mfa-qr-copy-uri"]'
    kind: interactive
    optional: true
  - id: qr-error
    selector: '[data-testid="mfa-qr-error"]'
    kind: display
  - id: qr-close
    selector: '[data-testid="mfa-qr-close"]'
    kind: interactive
  - id: error-banner
    selector: '[data-testid="mfa-error"]'
    kind: display
    optional: true       # transient backend error while the list is shown
  - id: loading
    selector: '[data-testid="mfa-loading"]'
    kind: display
    optional: true       # first load only
  - id: load-error
    selector: '[data-testid="mfa-load-error"]'
    # MFA_LEGACY_MIGRATION_REQUIRED directs the signed view to the module store.
    kind: display
    optional: true       # unreadable mfa.db
  - id: retry
    selector: '[data-testid="mfa-retry"]'
    kind: interactive
    optional: true       # unreadable mfa.db
  - id: key-error
    selector: '[data-testid="mfa-key-error"]'
    kind: display
    optional: true       # vault no longer holds the key of mfa.db (restore mismatch)
  - id: reset-store
    selector: '[data-testid="mfa-reset-store"]'
    kind: interactive
    optional: true       # destructive recovery from key-error; Rust unit tests cover it
-->

- Tools 菜单与侧栏 Tools 面板打开唯一的 MFA 标签；保险库未设置/已锁定时由 `VaultGate` 先要求设置或解锁主密码，取消后保留可重试的占位。
- 账户密钥用保险库中的数据密钥（`mfa.data-key-v1`）以 AES-256-GCM 加密存入独立的 `mfa.db`；验证码在 Rust 后端生成，渲染层不接收已存密钥。
- 列表显示发行方、账户、分组、验证码（3+3 分组显示，复制为纯数字）、TOTP 倒计时与最后 10 秒的下一个码、HOTP「下一个」；点击验证码或复制按钮写入剪贴板并在状态栏播报。
- 搜索（发行方/账户/分组/备注，Enter 复制首个结果，方向键在验证码间移动）、分组筛选（含无分组）、6 种排序（自定义/发行方/账户/最近使用/最常用/最近添加）、置顶、菜单上移/下移与拖拽调整自定义顺序；排序与筛选偏好持久化。
- 右键或 ⋯ 菜单：编辑（发行方、账户、分组、备注）、显示二维码、置顶、上移/下移、删除（确认后执行）。
- 显示二维码：重新输入主密码后由后端 `mfa_export_uri` 生成 `otpauth://` 链接并在本地渲染为二维码，供其他验证器扫码迁移；关闭即清除，再次打开需重新验证。
- 锁定请求立即清除标签页、悬浮窗的验证码和导出弹窗；旧异步结果不能恢复已隐藏内容，解锁后重新读取账户与 HOTP 计数。`TC-MFA-013` 在 browser/native 验证悬浮窗与标签页同步门禁、错误口令拒绝及正确口令后的计数连续性。
- `TC-MFA-014` 在 browser/native 验证设置页修改主密码后保留同一账户、HOTP 计数与原密钥；旧密码不能解锁或导出，新密码恢复原验证码与 secret。浏览器只证明门禁，实际密钥重包由 native 验证。
- `TC-MFA-016` 在 browser/native 验证单次导出仅授权当前账户、错误密码没有可见的 QR 或密钥、取消后重开会清除密码和错误，并验证两个账户各自的密钥和保留状态。
- 账户校验、OTP、AES-GCM、key-check、事务导入和偏好存储由不依赖 Tauri/Vault 的 `taomni-mfa-engine` 提供；当前核心适配层仍持有连接和准入，独立 MFA 宿主尚未交付。`TC-MFA-015` 在 browser/native 验证重复拒绝、编辑/置顶、偏好重载、HOTP 连续性和取消/确认删除；native 使用真实 Vault 与 `mfa.db`，不把 browser stub 或 WebView reload 记作独立宿主或正常进程重启证据。
- R38 desktop HOTP：`taomni-mfa-engine` 在真实 SQLite 事务内原子推进并读取同一计数，失败验证/解密/commit 不释放结果，拒绝溢出与无效持久值；保留既有授权 UI/wire 路径及 TC-MFA-101 native 断言。独立 Engine 并发、失败与持久化单元通过不等同签名宿主或 Agent 认证 broker 验收。

### 27.2 添加账户：密钥、截图、屏幕扫描与摄像头 ✅

<!-- feature
id: F-MFA-2
status: done
area: tools/mfa
components: [MfaAddDialog, MfaSecretForm, MfaImagePane, MfaScreenPane, MfaCameraPane, MfaImportPreview]
files:
  - src-tauri/src/capture/service.rs
  - src-tauri/crates/taomni-capture/src/still/
  - src-tauri/crates/taomni-capture/src/pixels.rs
  - src-tauri/src/capture/plugin_service.rs
  - src-tauri/src/mfa/capture.rs
  - src-tauri/src/mfa/backend.rs
  - src-tauri/plugins/mfa/src/screen_scan.rs
  - src/lib/mfa/base32.ts
  - src/lib/mfa/otpauth.ts
  - src/lib/mfa/migration.ts
  - src/lib/mfa/qrImage.ts
  - src/lib/mfa/frames.ts
  - src/lib/mfa/sources.ts
  - src-tauri/plugins/mfa/renderer/MfaAddDialog.tsx
  - src-tauri/plugins/mfa/renderer/MfaSecretForm.tsx
  - src-tauri/plugins/mfa/renderer/MfaImagePane.tsx
  - src-tauri/plugins/mfa/renderer/MfaScreenPane.tsx
  - src-tauri/plugins/mfa/renderer/MfaCameraPane.tsx
  - src-tauri/plugins/mfa/renderer/MfaImportPreview.tsx
controls:
  - id: dialog
    selector: '[data-testid="mfa-add-dialog"]'
    kind: display
    note: Screen import preview exposes the decoder owner in data-screen-decoder.
  - id: close
    selector: '[data-testid="mfa-add-close"]'
    kind: interactive
  - id: mode-secret
    selector: '[data-testid="mfa-add-mode-secret"]'
    kind: interactive
  - id: mode-image
    selector: '[data-testid="mfa-add-mode-image"]'
    kind: interactive
  - id: mode-screen
    selector: '[data-testid="mfa-add-mode-screen"]'
    kind: interactive
  - id: mode-camera
    selector: '[data-testid="mfa-add-mode-camera"]'
    kind: interactive
  - id: secret-form
    selector: '[data-testid="mfa-secret-form"]'
    kind: display
    optional: true       # fields carry the assertions
  - id: uri
    selector: '[data-testid="mfa-add-uri"]'
    kind: interactive
  - id: issuer
    selector: '[data-testid="mfa-add-issuer"]'
    kind: interactive
  - id: account
    selector: '[data-testid="mfa-add-account"]'
    kind: interactive
  - id: secret
    selector: '[data-testid="mfa-add-secret"]'
    kind: interactive
  - id: group
    selector: '[data-testid="mfa-add-group"]'
    kind: interactive
  - id: advanced
    selector: '[data-testid="mfa-add-advanced"]'
    kind: interactive
  - id: advanced-panel
    selector: '[data-testid="mfa-add-advanced-panel"]'
    kind: display
  - id: kind
    selector: '[data-testid="mfa-add-kind"]'
    kind: interactive
  - id: counter
    selector: '[data-testid="mfa-add-counter"]'
    kind: interactive
  - id: algorithm
    selector: '[data-testid="mfa-add-algorithm"]'
    kind: interactive
    optional: true       # set through otpauth links in the cases
  - id: digits
    selector: '[data-testid="mfa-add-digits"]'
    kind: interactive
    optional: true       # set through otpauth links in the cases
  - id: period
    selector: '[data-testid="mfa-add-period"]'
    kind: interactive
    optional: true       # set through otpauth links in the cases
  - id: notice
    selector: '[data-testid="mfa-add-notice"]'
    kind: display
  - id: error
    selector: '[data-testid="mfa-add-error"]'
    kind: display
  - id: cancel
    selector: '[data-testid="mfa-add-cancel"]'
    kind: interactive
  - id: submit
    selector: '[data-testid="mfa-add-submit"]'
    kind: interactive
  - id: image-dropzone
    selector: '[data-testid="mfa-image-dropzone"]'
    kind: interactive    # paste/drop target
  - id: image-paste
    selector: '[data-testid="mfa-image-paste"]'
    kind: interactive
  - id: image-choose
    selector: '[data-testid="mfa-image-choose"]'
    kind: interactive
    optional: true       # opens the OS file chooser; cases drive the hidden input
  - id: image-file
    selector: '[data-testid="mfa-image-file"]'
    kind: interactive
  - id: image-status
    selector: '[data-testid="mfa-image-status"]'
    kind: display
  - id: screen-scan
    selector: '[data-testid="mfa-screen-scan"]'
    kind: interactive
  - id: screen-status
    selector: '[data-testid="mfa-screen-status"]'
    kind: display
  - id: camera-state
    selector: '[data-testid="mfa-camera-state"]'
    kind: display
  - id: camera-video
    selector: '[data-testid="mfa-camera-video"]'
    kind: display
  - id: camera-retry
    selector: '[data-testid="mfa-camera-retry"]'
    kind: interactive
  - id: camera-device
    selector: '[data-testid="mfa-camera-device"]'
    kind: interactive
    optional: true       # only with more than one camera
  - id: import-preview
    selector: '[data-testid="mfa-import-preview"]'
    kind: display
  - id: import-item
    selector: '[data-testid="mfa-import-item"]'
    kind: display
  - id: import-item-check
    selector: '[data-testid="mfa-import-item-check"]'
    kind: interactive
  - id: import-item-label
    selector: '[data-testid="mfa-import-item-label"]'
    kind: display
  - id: import-issuer
    selector: '[data-testid="mfa-import-issuer"]'
    kind: interactive
  - id: import-account
    selector: '[data-testid="mfa-import-account"]'
    kind: interactive
  - id: import-group
    selector: '[data-testid="mfa-import-group"]'
    kind: interactive
  - id: import-duplicate
    selector: '[data-testid="mfa-import-duplicate"]'
    kind: display
  - id: import-all-duplicates
    selector: '[data-testid="mfa-import-all-duplicates"]'
    kind: display
  - id: import-invalid
    selector: '[data-testid="mfa-import-invalid"]'
    kind: display
    optional: true       # migration entry with an unsupported algorithm/type (Vitest)
  - id: import-error
    selector: '[data-testid="mfa-import-error"]'
    kind: display
    optional: true       # backend refusal while importing
  - id: import-back
    selector: '[data-testid="mfa-import-back"]'
    kind: interactive
  - id: import-confirm
    selector: '[data-testid="mfa-import-confirm"]'
    kind: interactive
-->

- 密钥模式：发行方/账户/Base32 密钥（允许小写、空格分组）/分组，高级项可选 TOTP/HOTP、SHA1/256/512、6～8 位、周期或初始计数；粘贴 `otpauth://` 链接自动填表；逐项校验并拒绝重复密钥。
- 截图模式：粘贴截图（按钮或 Ctrl/⌘+V，桌面版经 Rust arboard 读取系统剪贴板图片）、拖入或选择图片文件；在 MFA 标签上直接粘贴截图会跳到导入预览。
- 屏幕扫描（桌面版）：临时隐藏 Taomni，截取所有显示器后恢复窗口；macOS 需屏幕录制权限。摄像头：设备选择、无设备/拒绝授权状态与重试，识别后立即停止视频流。
- 支持扫码的签名 MFA 宿主经核心授权读取屏幕帧并解码，旧版和不含该能力的宿主沿用渲染层解码。TC-MODULES-039 在 Linux 实际迁移后验证已安装宿主的识别与空结果。TC-MODULES-038 在 macOS 升级重启后扫描外部 AppKit 窗口显示的二维码。TC-MFA-007 验证浏览器显示桌面限定提示。
- 支持 Google Authenticator `otpauth-migration` 批量导出码。导入前预览每个账户（可取消勾选、改名、统一分组），已存在的账户标记为“已添加”。

### 27.3 备份与恢复中的 MFA 数据 ✅

<!-- feature
id: F-MFA-3
status: done
area: settings/backup
components: [BackupSettingsPanel]
files:
  - src-tauri/src/backup/engine.rs
  - src-tauri/src/backup/restore.rs
  - src/components/settings/BackupSettingsPanel.tsx
  - src/lib/backup.ts
controls:
  - id: group-toggle-backup
    selector: '[data-testid="settings-group-toggle-backup"]'
    kind: interactive
  - id: create-now
    selector: '[data-testid="backup-selected-start"]'
    kind: interactive
  - id: manual-result
    selector: '[data-testid="backup-manual-result"]'
    kind: display
  - id: action-success
    selector: '[data-testid="backup-action-success"]'
    kind: display
  - id: history-row
    selector: '[data-testid="backup-history-row"]'
    kind: display
  - id: history-restore
    selector: '[data-testid="backup-history-restore"]'
    kind: interactive
  - id: restore-files
    selector: '[data-testid="backup-restore-files"]'
    kind: display
  - id: restore-cancel
    selector: '[data-testid="backup-restore-cancel"]'
    kind: interactive
-->

- 轻量核心与完整备份都包含 `databases/mfa.db`；自定义范围勾选 MFA 时强制同时包含 `vault.db`（数据密钥在保险库中）。从未使用 MFA 的配置不生成 `mfa.db`。
- 当前核心中的 Vault/MFA 快照在同一独占 lease 下完成，后台快照只暂缓新请求，不改变 Vault 锁定状态或安全 epoch；未打开的 MFA 库只读快照，不因备份初始化 schema。`TC-MFA-103` 在 native 验证锁定后备份、归档同时含两库，以及显式解锁后的原账户恢复；单元验证重包后的 key、key_check 和 RFC HOTP 连续性。
- `TC-MODULES-013/014/015` 补 hello 运行、禁用、卸载保留数据三态的真实 stage/正常冷启动 apply、原代码状态、新 generation、原 Vault 密码及 RFC HOTP 恢复；尚待 runner 执行，不代替独立 MFA 插件的验收。`TC-BACKUP-RESTORE-001` 只验证 browser 确认界面的空/错密码、成功暂存及禁止重复确认；native 确认后自动 relaunch 的接管仍未验证。
- 恢复时替换 `mfa.db` 并为原文件保留安全副本；恢复后若保险库与 `mfa.db` 不匹配，MFA 标签提示并提供清空重建入口。

### 27.4a 云端备份连接（开发中）

<!-- feature
id: F-BACKUP-2
status: partial
area: settings/backup
components:
- RemoteBackupPanel
files:
- src/components/settings/RemoteBackupPanel.tsx
- src/lib/remoteBackup.ts
- src-tauri/src/backup/commands.rs
- src-tauri/src/backup/control.rs
- src-tauri/src/backup/credentials.rs
- src-tauri/src/backup/feishu/auth.rs
- src/components/settings/backup/BackupDestination.tsx
- src/components/settings/backup/BackupAuthorizationBanner.tsx
- src/components/settings/backup/BackupCloudActivity.tsx
- src/stores/backupControlStore.ts
- src-tauri/src/backup/feishu/auth_session.rs
- src-tauri/src/backup/feishu/auth_service.rs
- src-tauri/src/backup/feishu/auth_connect.rs
- src-tauri/src/backup/jobs.rs
- src-tauri/src/backup/job_lifecycle.rs
- src-tauri/src/backup/model.rs
- src-tauri/src/backup/source.rs
controls:
- id: backup-cloud-include-mail
  selector: '[data-testid="backup-cloud-include-mail"]'
  kind: interactive
  aliases:
  - '[data-testid="backup-cloud-destination"]:nth-of-type(1) [data-testid="backup-cloud-include-mail"]'
  - '[data-testid="backup-cloud-destination"]:nth-of-type(2) [data-testid="backup-cloud-include-mail"]'
- id: cloud-panel
  selector: '[data-testid="backup-cloud-panel"]'
  kind: display
- id: feishu-add
  selector: '[data-testid="backup-feishu-add"]'
  kind: interactive
- id: cloud-target
  selector: '[data-testid="backup-cloud-target"]'
  kind: interactive
- id: cloud-name
  selector: '[data-testid="backup-cloud-name"]'
  kind: interactive
  aliases:
  - '[data-testid="backup-cloud-destination"]:nth-of-type(1) [data-testid="backup-cloud-name"]'
  - '[data-testid="backup-cloud-destination"]:nth-of-type(2) [data-testid="backup-cloud-name"]'
- id: cloud-proxy
  selector: '[data-testid="backup-cloud-proxy"]'
  kind: interactive
  aliases:
  - '[data-testid="backup-cloud-destination"]:nth-of-type(1) [data-testid="backup-cloud-proxy"]'
  - '[data-testid="backup-cloud-destination"]:nth-of-type(2) [data-testid="backup-cloud-proxy"]'
- id: cloud-save
  selector: '[data-testid="backup-cloud-save"]'
  kind: interactive
  aliases:
  - '[data-testid="backup-cloud-destination"]:nth-of-type(1) [data-testid="backup-cloud-save"]'
  - '[data-testid="backup-cloud-destination"]:nth-of-type(2) [data-testid="backup-cloud-save"]'
- id: feishu-folder
  selector: '[data-testid="backup-feishu-folder"]'
  kind: interactive
  aliases:
  - '[data-testid="backup-cloud-destination"]:nth-of-type(1) [data-testid="backup-feishu-folder"]'
  - '[data-testid="backup-cloud-destination"]:nth-of-type(2) [data-testid="backup-feishu-folder"]'
- id: device-name
  selector: '[data-testid="backup-device-name"]'
  kind: interactive
- id: source-device
  selector: '[data-testid="backup-source-device"]'
  kind: interactive
- id: cloud-row
  selector: '[data-testid="backup-cloud-row"]'
  kind: display
- id: feishu-app-id-legacy
  selector: '[data-testid="backup-feishu-app-id"]'
  kind: display
- id: feishu-authorize
  selector: '[data-testid="backup-feishu-authorize"]'
  kind: interactive
  aliases:
  - '[data-testid="backup-cloud-destination"]:nth-of-type(1) [data-testid="backup-feishu-authorize"]'
  - '[data-testid="backup-cloud-destination"]:nth-of-type(2) [data-testid="backup-feishu-authorize"]'
- id: recovery
  selector: '[data-testid="backup-connection-recovery"]'
  kind: display
- id: restart-confirm
  selector: '[data-testid="backup-restart-confirm"]'
  kind: interactive
- id: restart-application
  selector: '[data-testid="backup-restart-application"]'
  kind: interactive
- id: cache
  selector: '[data-testid="backup-cache"]'
  kind: display
- id: cache-clean
  selector: '[data-testid="backup-cache-clean"]'
  kind: interactive
- id: job-cancel
  selector: '[data-testid="backup-job-cancel"]'
  kind: interactive
- id: job-retry
  selector: '[data-testid="backup-job-retry"]'
  kind: interactive
- id: job-discard
  selector: '[data-testid="backup-job-discard"]'
  kind: interactive
- id: discard-confirm
  selector: '[data-testid="backup-discard-confirm"]'
  kind: interactive
- id: retry-notice
  selector: '[data-testid="backup-retry-notice"]'
  kind: display
- id: job
  selector: '[data-testid="backup-cloud-job"]'
  kind: display
- id: cloud-refresh
  selector: '[data-testid="backup-cloud-refresh"]'
  kind: interactive
- id: destination-expand
  selector: '[data-testid="backup-cloud-destination"] > summary'
  kind: interactive
  aliases:
  - '[data-testid="backup-cloud-destination"]:nth-of-type(1) > summary'
  - '[data-testid="backup-cloud-destination"]:nth-of-type(2) > summary'
- id: cloud-range-mode
  selector: '[data-testid="backup-cloud-range-mode"]'
  kind: interactive
  aliases:
  - '[data-testid="backup-cloud-destination"]:nth-of-type(1) [data-testid="backup-cloud-range-mode"]'
  - '[data-testid="backup-cloud-destination"]:nth-of-type(2) [data-testid="backup-cloud-range-mode"]'
- id: cloud-password
  selector: '[data-testid="backup-cloud-password"]'
  kind: interactive
  aliases:
  - '[data-testid="backup-cloud-destination"]:nth-of-type(1) [data-testid="backup-cloud-password"]'
  - '[data-testid="backup-cloud-destination"]:nth-of-type(2) [data-testid="backup-cloud-password"]'
- id: cloud-enabled
  selector: '[data-testid="backup-cloud-enabled"]'
  kind: interactive
  aliases:
  - '[data-testid="backup-cloud-destination"]:nth-of-type(1) [data-testid="backup-cloud-enabled"]'
  - '[data-testid="backup-cloud-destination"]:nth-of-type(2) [data-testid="backup-cloud-enabled"]'
- id: authorization-banner
  selector: '[data-testid="backup-authorization-banner"]'
  kind: display
- id: authorization-session
  selector: '[data-testid="backup-feishu-session"]'
  kind: display
- id: authorization-cancel
  selector: '[data-testid="backup-authorization-cancel"]'
  kind: interactive
- id: authorization-forget
  selector: '[data-testid="backup-authorization-forget"]'
  kind: interactive
- id: device-settings
  selector: '[data-testid="backup-device-settings"] > summary'
  kind: interactive
- id: destination
  selector: '[data-testid="backup-cloud-destination"]'
  kind: display
- id: backup-cloud-categories
  selector: '[data-testid="backup-cloud-categories"]'
  kind: display
- id: backup-cloud-includeSessions
  selector: '[data-testid="backup-cloud-includeSessions"]'
  kind: interactive
- id: backup-cloud-includeNotes
  selector: '[data-testid="backup-cloud-includeNotes"]'
  kind: interactive
- id: backup-cloud-includeVault
  selector: '[data-testid="backup-cloud-includeVault"]'
  kind: interactive
- id: backup-cloud-includeMfa
  selector: '[data-testid="backup-cloud-includeMfa"]'
  kind: interactive
- id: backup-cloud-includePlugins
  selector: '[data-testid="backup-cloud-includePlugins"]'
  kind: interactive
- id: backup-cloud-includeConfigs
  selector: '[data-testid="backup-cloud-includeConfigs"]'
  kind: interactive
- id: backup-cloud-includeServerCertificates
  selector: '[data-testid="backup-cloud-includeServerCertificates"]'
  kind: interactive
- id: backup-cloud-includeLocalHistory
  selector: '[data-testid="backup-cloud-includeLocalHistory"]'
  kind: interactive
- id: backup-cloud-includeMail
  selector: '[data-testid="backup-cloud-includeMail"]'
  kind: interactive
- id: backup-cloud-includeMailOriginals
  selector: '[data-testid="backup-cloud-includeMailOriginals"]'
  kind: interactive
- id: backup-cloud-includeMailAttachments
  selector: '[data-testid="backup-cloud-includeMailAttachments"]'
  kind: interactive
-->

- 飞书使用原生应用复用/浏览器注册和设备授权，目标可保存独立代理；不需要手工应用密钥或回调设置。
- `TC-BACKUP-CLOUD-001` 验证原生目标配置保存/重开与中英文切换；个人真实授权、上传、历史回退及重启恢复已有专门实测，具体范围与未完成项见 `docs-feature/unified-backup/implementation-status.md`，该 UI case 不代替云端链路验收。
- `TC-BACKUP-SETTINGS-004` 验证 600/950 像素宽度的全局/渠道/手工区域、中英文与深浅主题，保存可供检查的区域截图；不代替原生落盘或真实飞书服务验证。

### 27.4 后台自动备份 ✅

<!-- feature
id: F-BACKUP-1
status: done
area: settings/backup
components:
- BackupSettingsPanel
files:
- src-tauri/src/backup/scheduler.rs
- src-tauri/src/backup/coordination.rs
- src-tauri/src/backup/mod.rs
- src-tauri/src/backup/policy.rs
- src-tauri/src/backup/engine.rs
- src/stores/backupStore.ts
- src/components/settings/BackupSettingsPanel.tsx
- src/components/settings/backup/BackupSettingsView.tsx
- src/components/settings/backup/BackupSections.tsx
- src/components/settings/backup/BackupRangeEditor.tsx
- src/components/settings/backup/BackupLocalHistory.tsx
- src/components/settings/backup/BackupRestoreDialog.tsx
- src/components/settings/backup/BackupError.tsx
- src/components/settings/backup/BackupSettingsTypes.ts
- src/stores/backupSettingsStore.ts
- src/lib/backupSettings.ts
- src/stubs/remoteBackupStub.ts
- src/stubs/backupRestoreStub.ts
- src-tauri/src/backup/settings.rs
- src-tauri/src/backup/settings_model.rs
- src-tauri/src/backup/range.rs
- src-tauri/src/backup/archive_writer.rs
- src-tauri/src/backup/mail_snapshot.rs
- src-tauri/src/backup/snapshot_context.rs
- src-tauri/src/backup/local_jobs.rs
- src/lib/backup.ts
controls:
- id: backup-global-include-mail
  selector: '[data-testid="backup-global-include-mail"]'
  kind: interactive
- id: auto-toggle
  selector: '[data-testid="backup-auto-enabled"]'
  kind: interactive
- id: frequency
  selector: '[data-testid="backup-auto-frequency"]'
  kind: interactive
- id: retained-copies
  selector: '[data-testid="backup-auto-retention"]'
  kind: interactive
- id: last-success
  selector: '[data-testid="backup-last-success"]'
  kind: display
- id: history-refresh
  selector: '[data-testid="backup-history-refresh"]'
  kind: interactive
- id: global-defaults
  selector: '[data-testid="backup-global-defaults"]'
  kind: display
- id: save-status
  selector: '[data-testid="backup-settings-save-status"]'
  kind: display
- id: local-expand
  selector: '[data-testid="backup-local-destination"] > summary'
  kind: interactive
- id: local-range
  selector: '[data-testid="backup-local-range-mode"]'
  kind: interactive
- id: local-select
  selector: '[data-testid="backup-local-select"]'
  kind: interactive
- id: global-history
  selector: '[data-testid="backup-global-includeLocalHistory"]'
  kind: interactive
- id: global-vault
  selector: '[data-testid="backup-global-includeVault"]'
  kind: interactive
- id: manual
  selector: '[data-testid="backup-manual"]'
  kind: display
- id: restore-password
  selector: '[data-testid="backup-restore-password"]'
  kind: interactive
- id: restore-unlock
  selector: '[data-testid="backup-restore-unlock"]'
  kind: interactive
- id: restore-dialog
  selector: '[data-testid="backup-restore-dialog"]'
  kind: display
- id: restore-name
  selector: '[data-testid="backup-restore-name"]'
  kind: interactive
- id: restore-vault-password
  selector: '[data-testid="backup-restore-vault-password"]'
  kind: interactive
- id: restore-confirm
  selector: '[data-testid="backup-restore-confirm"]'
  kind: interactive
- id: backup-previous-detail
  selector: '[data-testid="backup-previous-detail"]'
  kind: display
  optional: true
- id: backup-previous-outer
  selector: '[data-testid="backup-previous-outer"]'
  kind: display
  optional: true
- id: backup-previous-guide
  selector: '[data-testid="backup-previous-guide"]'
  kind: display
  optional: true
- id: backup-previous-command
  selector: '[data-testid="backup-previous-command"]'
  kind: display
  optional: true
- id: backup-previous-summary
  selector: '[data-testid="backup-previous-summary"]'
  kind: display
  optional: true
- id: backup-previous-choice
  selector: '[data-testid="backup-previous-choice"]'
  kind: interactive
  optional: true
- id: backup-previous-back
  selector: '[data-testid="backup-previous-back"]'
  kind: interactive
  optional: true
- id: backup-previous-page
  selector: '[data-testid="backup-previous-page"]'
  kind: display
  optional: true
- id: backup-previous-next
  selector: '[data-testid="backup-previous-next"]'
  kind: interactive
  optional: true
- id: backup-previous-panel
  selector: '[data-testid="backup-previous-panel"]'
  kind: display
  optional: true
- id: backup-previous-clear
  selector: '[data-testid="backup-previous-clear"]'
  kind: interactive
  optional: true
- id: backup-previous-inspect
  selector: '[data-testid="backup-previous-inspect"]'
  kind: interactive
  optional: true
- id: backup-previous-failed
  selector: '[data-testid="backup-previous-failed"]'
  kind: display
  optional: true
- id: backup-agent-staging-help
  selector: '[data-testid="backup-agent-staging-help"]'
  kind: display
  optional: true
- id: backup-agent-safety-help
  selector: '[data-testid="backup-agent-safety-help"]'
  kind: display
  optional: true
- id: backup-agent-review-scope
  selector: '[data-testid="backup-agent-review-scope"]'
  kind: display
  optional: true
- id: backup-agent-resume
  selector: '[data-testid="backup-agent-resume"]'
  kind: display
  optional: true
- id: backup-agent-resume-consent
  selector: '[data-testid="backup-agent-resume-consent"]'
  kind: interactive
  optional: true
- id: restore-error
  selector: '[data-testid="backup-restore-error"]'
  kind: display
- id: restore-staged
  selector: '[data-testid="backup-restore-staged"]'
  kind: display
- id: range-summary
  selector: '[data-testid="backup-range-summary"]'
  kind: display
  aliases:
  - '[data-testid="backup-cloud-destination"]:nth-of-type(1) [data-testid="backup-range-summary"]'
  - '[data-testid="backup-manual"] [data-testid="backup-range-summary"]'
- id: save-retry
  selector: '[data-testid="backup-settings-retry"]'
  kind: interactive
- id: backup-global-categories
  selector: '[data-testid="backup-global-categories"]'
  kind: display
- id: backup-global-includeSessions
  selector: '[data-testid="backup-global-includeSessions"]'
  kind: interactive
- id: backup-global-includeNotes
  selector: '[data-testid="backup-global-includeNotes"]'
  kind: interactive
- id: backup-global-includeMfa
  selector: '[data-testid="backup-global-includeMfa"]'
  kind: interactive
- id: backup-global-includePlugins
  selector: '[data-testid="backup-global-includePlugins"]'
  kind: interactive
- id: backup-global-includeConfigs
  selector: '[data-testid="backup-global-includeConfigs"]'
  kind: interactive
- id: backup-global-includeServerCertificates
  selector: '[data-testid="backup-global-includeServerCertificates"]'
  kind: interactive
- id: backup-global-includeMail
  selector: '[data-testid="backup-global-includeMail"]'
  kind: interactive
- id: backup-global-includeMailOriginals
  selector: '[data-testid="backup-global-includeMailOriginals"]'
  kind: interactive
- id: backup-global-includeMailAttachments
  selector: '[data-testid="backup-global-includeMailAttachments"]'
  kind: interactive
- id: backup-local-categories
  selector: '[data-testid="backup-local-categories"]'
  kind: display
- id: backup-local-include-mail
  selector: '[data-testid="backup-local-include-mail"]'
  kind: interactive
- id: backup-local-includeSessions
  selector: '[data-testid="backup-local-includeSessions"]'
  kind: interactive
- id: backup-local-includeNotes
  selector: '[data-testid="backup-local-includeNotes"]'
  kind: interactive
- id: backup-local-includeVault
  selector: '[data-testid="backup-local-includeVault"]'
  kind: interactive
- id: backup-local-includeMfa
  selector: '[data-testid="backup-local-includeMfa"]'
  kind: interactive
- id: backup-local-includePlugins
  selector: '[data-testid="backup-local-includePlugins"]'
  kind: interactive
- id: backup-local-includeConfigs
  selector: '[data-testid="backup-local-includeConfigs"]'
  kind: interactive
- id: backup-local-includeServerCertificates
  selector: '[data-testid="backup-local-includeServerCertificates"]'
  kind: interactive
- id: backup-local-includeLocalHistory
  selector: '[data-testid="backup-local-includeLocalHistory"]'
  kind: interactive
- id: backup-local-includeMail
  selector: '[data-testid="backup-local-includeMail"]'
  kind: interactive
- id: backup-local-includeMailOriginals
  selector: '[data-testid="backup-local-includeMailOriginals"]'
  kind: interactive
- id: backup-local-includeMailAttachments
  selector: '[data-testid="backup-local-includeMailAttachments"]'
  kind: interactive
- id: local-completed-restore
  selector: '[data-testid="backup-local-restore"]'
  kind: interactive
- id: first-completed-local-restore
  selector: ':nth-child(1 of [data-testid="backup-cloud-job"][data-operation="local"][data-phase="completed"]) [data-testid="backup-local-restore"]'
  kind: interactive
- id: destination-select
  selector: '[data-testid="backup-destination-select"]'
  kind: interactive
-->

- 原生后台在启动时及运行中每分钟检查到期备份；daily/weekly 距上次成功备份满 24 小时/7 天触发，休眠恢复后补做一次当前快照，失败后下次检查重试。`on_exit` 在正常退出前完成备份。
- 备份设置立即显示最新编辑，连续修改按顺序保存；旧策略回读及历史刷新不能覆盖新选择，失败保留草稿、阻止执行并允许重试。
- 手动与自动备份串行执行，自动备份使用配置范围、目录和保留数量；完成后设置页自动刷新历史和上次成功时间。策略更新保留后台最新时间戳。
- 共用同一数据目录的实例以系统文件锁协调备份、策略更新、轮转、删除和恢复读取；获得锁后重读策略，daily/weekly 每个到期周期只生成一次。锁在进程退出或崩溃后自动释放。设置页打开期间每 15 秒读取共享历史和策略，显示其他实例的结果。

---

## 27. 系统截图与录屏

### 27.1 截图、标注与录屏工作流

Windows 滚动截图回归用例 `TC-SHOT-N22` 覆盖当前窗口完整选区、全屏且启动快捷键禁用、自动/手动原画比对、鼠标移出暂停，以及原生 Esc/右键完成并保留预览。大选区不再为控制窗裁掉底部；启动截图快捷键不再兼作滚动停止键。截图会话使用跨进程锁避免多开实例重复启动；会话结束或进程退出后释放。

保留当前窗口截图可通过下拉菜单或应用内 `Alt+A` 触发（包括弹窗输入框聚焦时）。两种入口均先进入无选区状态，由用户手动拖拽框选；原有系统截图快捷键仍隐藏应用窗口。`TC-SHOT-026` 验证 browser 入口、按键和选区，`TC-SHOT-N26` 在 Windows 验证真实 Alt+A、窗口可见性和弹窗捕获像素。

<!-- feature
id: F27.1
status: done
area: screenshot/screen-record
components: [ScreenshotOverlay, AnnotationCanvas, PinnedImage, PinToolsWindow, RecorderBar, ScrollCaptureBar, ScreenshotMenuButton, ControlBar, screenshot.ts, screenshot (tauri)]
files:
  - src-tauri/src/capture/
  - src-tauri/crates/taomni-capture/src/engine/
  - src-tauri/crates/taomni-capture/src/still/mac_snapshot.rs
  - src-tauri/crates/taomni-capture/src/permissions.rs
  - src/components/screenshot/ScreenshotOverlay.tsx
  - src/components/screenshot/AnnotationCanvas.tsx
  - src/components/screenshot/ScreenshotFavorites.tsx
  - src/components/screenshot/PinnedImage.tsx
  - src/components/screenshot/PinToolsWindow.tsx
  - src/components/screenshot/RecorderBar.tsx
  - src-tauri/plugins/screenshot/renderer/RecorderBar.tsx
  - src/lib/screenshotRenderer.ts
  - src/components/screenshot/ScrollCaptureBar.tsx
  - src/components/screenshot/ScrollCaptureResult.tsx
  - src/components/screenshot/ScreenshotMenuButton.tsx
  - src-tauri/src/screenshot/surfaces.rs
  - src-tauri/src/screenshot/surface_backend.rs
  - src/lib/screenshotShortcut.ts
  - src/App.tsx
  - src/lib/screenshot.ts
  - src/lib/screenshotSelection.ts
  - src/components/tabbar/ControlBar.tsx
  - src-tauri/src/screenshot/favorites.rs
  - src-tauri/src/screenshot/qa/pin_tools.rs
  - src-tauri/src/screenshot/qa/scroll_manual.rs
  - src-tauri/src/screenshot/qa/colors.rs
  - src-tauri/src/screenshot/mod.rs
  - src-tauri/src/screenshot/capture.rs
  - src-tauri/src/screenshot/scroll.rs
  - src-tauri/src/screenshot/record.rs
  - src-tauri/src/screenshot/ocr.rs
  - src-tauri/src/screenshot/ocr_commands.rs
  - src-tauri/crates/taomni-screenshot-api/src/lib.rs
  - src-tauri/crates/taomni-screenshot-ocr/src/lib.rs
  - src-tauri/crates/taomni-screenshot-recording/src/lib.rs
  - src-tauri/plugins/screenshot/module.json
  - src-tauri/plugins/screenshot/src/lib.rs
  - src-tauri/plugins/screenshot/src/recording.rs
  - src-tauri/plugins/screenshot/renderer/index.ts
  - src-tauri/src/screenshot/qa.rs
  - src-tauri/src/screenshot/qa/pin_arrangement.rs
  - src-tauri/src/screenshot/qa_oracle.rs
  - src/components/screenshot/ScreenshotQaFixture.tsx
controls:
  - id: screenshot-text-style
    selector: '[data-testid="screenshot-text-style"]'
    kind: display
  - id: screenshot-font-family
    selector: '[data-testid="screenshot-font-family"]'
    kind: interactive
  - id: screenshot-font-size
    selector: '[data-testid="screenshot-font-size"]'
    kind: interactive
  - id: screenshot-text-hint
    selector: '[data-testid="screenshot-text-hint"]'
    kind: display
  - id: screenshot-scroll-result
    selector: '[data-testid="screenshot-scroll-result"]'
    kind: display
  - id: screenshot-scroll-result-meta
    selector: '[data-testid="screenshot-scroll-result-meta"]'
    kind: display
  - id: screenshot-scroll-result-viewport
    selector: '[data-testid="screenshot-scroll-result-viewport"]'
    kind: display
  - id: screenshot-scroll-result-image
    selector: '[data-testid="screenshot-scroll-result-image"]'
    kind: display
  - id: screenshot-scroll-fit
    selector: '[data-testid="screenshot-scroll-fit"]'
    kind: interactive
  - id: screenshot-scroll-actual
    selector: '[data-testid="screenshot-scroll-actual"]'
    kind: interactive
  - id: screenshot-scroll-result-close
    selector: '[data-testid="screenshot-scroll-result-close"]'
    kind: interactive
  - id: screenshot-scroll-result-pin
    selector: '[data-testid="screenshot-scroll-result-pin"]'
    kind: interactive
  - id: screenshot-scroll-result-save
    selector: '[data-testid="screenshot-scroll-result-save"]'
    kind: interactive
  - id: screenshot-scroll-result-copy
    selector: '[data-testid="screenshot-scroll-result-copy"]'
    kind: interactive
  - id: system-screenshot
    selector: '[data-testid="system-screenshot"]'
    kind: interactive
  - id: system-screenshot-delay-toggle
    selector: '[data-testid="system-screenshot-delay-toggle"]'
    kind: interactive
  - id: system-screenshot-delay-menu
    selector: '[data-testid="system-screenshot-delay-menu"]'
    kind: display
  - id: system-screenshot-delay-3
    selector: '[data-testid="system-screenshot-delay-3"]'
    kind: interactive
  - id: system-screenshot-delay-5
    selector: '[data-testid="system-screenshot-delay-5"]'
    kind: interactive
  - id: system-screenshot-delay-10
    selector: '[data-testid="system-screenshot-delay-10"]'
    kind: interactive
  - id: system-screenshot-countdown
    selector: '[data-testid="system-screenshot-countdown"]'
    kind: display
  - id: screenshot-overlay
    selector: '[data-testid="screenshot-overlay"]'
    kind: display
  - id: screenshot-overlay-error
    selector: '[data-testid="screenshot-overlay-error"]'
    kind: display
  - id: screenshot-base-image
    selector: '[data-testid="screenshot-base-image"]'
    kind: display
  - id: screenshot-selection
    selector: '[data-testid="screenshot-selection"]'
    kind: display
  - id: screenshot-selection-rectangle
    selector: '[data-testid="screenshot-selection-rectangle"]'
    kind: interactive
  - id: screenshot-selection-freehand
    selector: '[data-testid="screenshot-selection-freehand"]'
    kind: interactive
  - id: screenshot-freehand-contour
    selector: '[data-testid="screenshot-freehand-contour"]'
    kind: display
  - id: screenshot-select-layer
    selector: '[data-testid="screenshot-select-layer"]'
    kind: interactive
  - id: screenshot-selection-move
    selector: '[data-testid="screenshot-selection-move"]'
    kind: interactive
  - id: screenshot-handle-nw
    selector: '[data-testid="screenshot-handle-nw"]'
    kind: interactive
  - id: screenshot-handle-n
    selector: '[data-testid="screenshot-handle-n"]'
    kind: interactive
  - id: screenshot-handle-ne
    selector: '[data-testid="screenshot-handle-ne"]'
    kind: interactive
  - id: screenshot-handle-e
    selector: '[data-testid="screenshot-handle-e"]'
    kind: interactive
  - id: screenshot-handle-se
    selector: '[data-testid="screenshot-handle-se"]'
    kind: interactive
  - id: screenshot-handle-s
    selector: '[data-testid="screenshot-handle-s"]'
    kind: interactive
  - id: screenshot-handle-sw
    selector: '[data-testid="screenshot-handle-sw"]'
    kind: interactive
  - id: screenshot-handle-w
    selector: '[data-testid="screenshot-handle-w"]'
    kind: interactive
  - id: screenshot-size-hint
    selector: '[data-testid="screenshot-size-hint"]'
    kind: display
  - id: screenshot-toolbar
    selector: '[data-testid="screenshot-toolbar"]'
    kind: display
  - id: screenshot-tool-rect
    selector: '[data-testid="screenshot-tool-rect"]'
    kind: interactive
  - id: screenshot-tool-ellipse
    selector: '[data-testid="screenshot-tool-ellipse"]'
    kind: interactive
  - id: screenshot-tool-arrow
    selector: '[data-testid="screenshot-tool-arrow"]'
    kind: interactive
  - id: screenshot-tool-line
    selector: '[data-testid="screenshot-tool-line"]'
    kind: interactive
  - id: screenshot-tool-pen
    selector: '[data-testid="screenshot-tool-pen"]'
    kind: interactive
  - id: screenshot-tool-text
    selector: '[data-testid="screenshot-tool-text"]'
    kind: interactive
  - id: screenshot-tool-mosaic
    selector: '[data-testid="screenshot-tool-mosaic"]'
    kind: interactive
  - id: screenshot-tool-highlighter
    selector: '[data-testid="screenshot-tool-highlighter"]'
    kind: interactive
  - id: screenshot-tool-blur
    selector: '[data-testid="screenshot-tool-blur"]'
    kind: interactive
  - id: screenshot-tool-balloon
    selector: '[data-testid="screenshot-tool-balloon"]'
    kind: interactive
  - id: screenshot-tool-eraser
    selector: '[data-testid="screenshot-tool-eraser"]'
    kind: interactive
  - id: screenshot-tool-number
    selector: '[data-testid="screenshot-tool-number"]'
    kind: interactive
  - id: screenshot-color-picker
    selector: '[data-testid="screenshot-color-picker"]'
    kind: interactive
  - id: screenshot-picker-layer
    selector: '[data-testid="screenshot-picker-layer"]'
    kind: interactive
  - id: screenshot-picker-hex
    selector: '[data-testid="screenshot-picker-hex"]'
    kind: display
  - id: screenshot-picker-popup
    selector: '[data-testid="screenshot-picker-popup"]'
    kind: display
  - id: screenshot-recrop
    selector: '[data-testid="screenshot-recrop"]'
    kind: interactive
  - id: screenshot-watermark
    selector: '[data-testid="screenshot-watermark"]'
    kind: interactive
  - id: screenshot-watermark-panel
    selector: '[data-testid="screenshot-watermark-panel"]'
    kind: display
  - id: screenshot-watermark-text
    selector: '[data-testid="screenshot-watermark-text"]'
    kind: interactive
  - id: screenshot-watermark-opacity
    selector: '[data-testid="screenshot-watermark-opacity"]'
    kind: interactive
  - id: screenshot-watermark-color
    selector: '[data-testid^="screenshot-watermark-color-"]'
    kind: interactive
    aliases:
      - '[data-testid="screenshot-watermark-color-ffffff"]'
      - '[data-testid="screenshot-watermark-color-000000"]'
      - '[data-testid="screenshot-watermark-color-ff4444"]'
      - '[data-testid="screenshot-watermark-color-ffcc00"]'
      - '[data-testid="screenshot-watermark-color-00aaff"]'
  - id: screenshot-watermark-clear
    selector: '[data-testid="screenshot-watermark-clear"]'
    kind: interactive
  - id: screenshot-watermark-apply
    selector: '[data-testid="screenshot-watermark-apply"]'
    kind: interactive
  - id: screenshot-pin
    selector: '[data-testid="screenshot-pin"]'
    kind: interactive
  - id: screenshot-pin-window
    selector: '[data-testid="screenshot-pin-window"]'
    kind: interactive
  - id: screenshot-pin-image
    selector: '[data-testid="screenshot-pin-image"]'
    kind: display
  - id: screenshot-ocr
    selector: '[data-testid="screenshot-ocr"]'
    kind: interactive
  - id: screenshot-ocr-panel
    selector: '[data-testid="screenshot-ocr-panel"]'
    kind: display
  - id: screenshot-ocr-text
    selector: '[data-testid="screenshot-ocr-text"]'
    kind: display
  - id: screenshot-ocr-close
    selector: '[data-testid="screenshot-ocr-close"]'
    kind: interactive
  - id: screenshot-ocr-copy
    selector: '[data-testid="screenshot-ocr-copy"]'
    kind: interactive
  - id: screenshot-auto-redact
    selector: '[data-testid="screenshot-auto-redact"]'
    kind: interactive
  - id: screenshot-undo
    selector: '[data-testid="screenshot-undo"]'
    kind: interactive
  - id: screenshot-redo
    selector: '[data-testid="screenshot-redo"]'
    kind: interactive
  - id: screenshot-scroll-capture
    selector: '[data-testid="screenshot-scroll-capture"]'
    kind: interactive
  - id: screenshot-record
    selector: '[data-testid="screenshot-record"]'
    kind: interactive
  - id: screenshot-copy
    selector: '[data-testid="screenshot-copy"]'
    kind: interactive
  - id: screenshot-save
    selector: '[data-testid="screenshot-save"]'
    kind: interactive
  - id: screenshot-cancel
    selector: '[data-testid="screenshot-cancel"]'
    kind: interactive
  - id: screenshot-fullscreen
    selector: '[data-testid="screenshot-fullscreen"]'
    kind: interactive
  - id: screenshot-annotation-canvas
    selector: '[data-testid="screenshot-annotation-canvas"]'
    kind: display
  - id: screenshot-annotation-layer
    selector: '[data-testid="screenshot-annotation-layer"]'
    kind: interactive
  - id: screenshot-hint
    selector: '[data-testid="screenshot-hint"]'
    kind: display
  - id: screenshot-scroll-busy
    selector: '[data-testid="screenshot-scroll-busy"]'
    kind: display
  - id: screenshot-color-red
    selector: '[data-testid="screenshot-color-red"]'
    kind: interactive
  - id: screenshot-color-yellow
    selector: '[data-testid="screenshot-color-yellow"]'
    kind: interactive
  - id: screenshot-color-green
    selector: '[data-testid="screenshot-color-green"]'
    kind: interactive
  - id: screenshot-color-blue
    selector: '[data-testid="screenshot-color-blue"]'
    kind: interactive
  - id: screenshot-color-white
    selector: '[data-testid="screenshot-color-white"]'
    kind: interactive
  - id: screenshot-line-width-2
    selector: '[data-testid="screenshot-line-width-2"]'
    kind: interactive
  - id: screenshot-line-width-4
    selector: '[data-testid="screenshot-line-width-4"]'
    kind: interactive
  - id: screenshot-line-width-8
    selector: '[data-testid="screenshot-line-width-8"]'
    kind: interactive
  - id: screenshot-recorder
    selector: '[data-testid="screenshot-recorder"]'
    kind: display
  - id: screenshot-recorder-timer
    selector: '[data-testid="screenshot-recorder-timer"]'
    kind: display
  - id: screenshot-recorder-stop
    selector: '[data-testid="screenshot-recorder-stop"]'
    kind: interactive
  - id: screenshot-recorder-preview
    selector: '[data-testid="screenshot-recorder-preview"]'
    kind: display
  - id: screenshot-recorder-meta
    selector: '[data-testid="screenshot-recorder-meta"]'
    kind: display
  - id: screenshot-recorder-error
    selector: '[data-testid="screenshot-recorder-error"]'
    kind: display
  - id: screenshot-recorder-copy
    selector: '[data-testid="screenshot-recorder-copy"]'
    kind: interactive
  - id: screenshot-recorder-done
    selector: '[data-testid="screenshot-recorder-done"]'
    kind: interactive
  - id: screenshot-recorder-save
    selector: '[data-testid="screenshot-recorder-save"]'
    kind: interactive
  - id: screenshot-recorder-cancel
    selector: '[data-testid="screenshot-recorder-cancel"]'
    kind: interactive
  - id: screenshot-record-menu
    selector: '[data-testid="screenshot-record-menu"]'
    kind: display
  - id: screenshot-record-gif
    selector: '[data-testid="screenshot-record-gif"]'
    kind: interactive
  - id: screenshot-record-mp4
    selector: '[data-testid="screenshot-record-mp4"]'
    kind: interactive
  - id: screenshot-text-input
    selector: '[data-testid="screenshot-text-input"]'
    kind: interactive
  - id: screenshot-toast
    selector: '[data-testid="screenshot-toast"]'
    kind: display
  - id: system-screenshot-current-window
    selector: '[data-testid="system-screenshot-current-window"]'
    kind: interactive
  - id: system-screenshot-default-hint
    selector: '[data-testid="system-screenshot-default-hint"]'
    kind: display
  - id: screenshot-tool-move
    selector: '[data-testid="screenshot-tool-move"]'
    kind: interactive
  - id: screenshot-annotation-selection
    selector: '[data-testid="screenshot-annotation-selection"]'
    kind: display
  - id: screenshot-annotation-delete
    selector: '[data-testid="screenshot-annotation-delete"]'
    kind: interactive
  - id: screenshot-scroll-confirm
    selector: '[data-testid="screenshot-scroll-confirm"]'
    kind: display
  - id: screenshot-scroll-instructions
    selector: '[data-testid="screenshot-scroll-instructions"]'
    kind: display
  - id: screenshot-scroll-start
    selector: '[data-testid="screenshot-scroll-start"]'
    kind: interactive
  - id: screenshot-scroll-confirm-cancel
    selector: '[data-testid="screenshot-scroll-confirm-cancel"]'
    kind: interactive
  - id: screenshot-scroll-controller
    selector: '[data-testid="screenshot-scroll-controller"]'
    kind: display
  - id: screenshot-scroll-progress
    selector: '[data-testid="screenshot-scroll-progress"]'
    kind: display
  - id: screenshot-scroll-stop
    selector: '[data-testid="screenshot-scroll-stop"]'
    kind: interactive
  - id: screenshot-scroll-cancel
    selector: '[data-testid="screenshot-scroll-cancel"]'
    kind: interactive
  - id: screenshot-scroll-error
    selector: '[data-testid="screenshot-scroll-error"]'
    kind: display
    optional: true
  - id: screenshot-scroll-error-close
    selector: '[data-testid="screenshot-scroll-error-close"]'
    kind: interactive
  - id: screenshot-record-hint
    selector: '[data-testid="screenshot-record-hint"]'
    kind: display
  - id: screenshot-recorder-range-hint
    selector: '[data-testid="screenshot-recorder-range-hint"]'
    kind: display
  - id: screenshot-recording-boundary
    selector: '[data-testid="screenshot-recording-boundary"]'
    kind: display
    optional: true
  - id: screenshot-annotation-resize-nw
    selector: '[data-testid="screenshot-annotation-resize-nw"]'
    kind: interactive
  - id: screenshot-annotation-resize-ne
    selector: '[data-testid="screenshot-annotation-resize-ne"]'
    kind: interactive
  - id: screenshot-annotation-resize-sw
    selector: '[data-testid="screenshot-annotation-resize-sw"]'
    kind: interactive
  - id: screenshot-annotation-resize-se
    selector: '[data-testid="screenshot-annotation-resize-se"]'
    kind: interactive
  - id: screenshot-scroll-axis-vertical
    selector: '[data-testid="screenshot-scroll-axis-vertical"]'
    kind: interactive
  - id: screenshot-scroll-axis-horizontal
    selector: '[data-testid="screenshot-scroll-axis-horizontal"]'
    kind: interactive
  - id: screenshot-scroll-mode-auto
    selector: '[data-testid="screenshot-scroll-mode-auto"]'
    kind: interactive
  - id: screenshot-scroll-mode-manual
    selector: '[data-testid="screenshot-scroll-mode-manual"]'
    kind: interactive
  - id: screenshot-scroll-switch-mode
    selector: '[data-testid="screenshot-scroll-switch-mode"]'
    kind: interactive
  - id: screenshot-color-orange
    selector: '[data-testid="screenshot-color-orange"]'
    kind: interactive
  - id: screenshot-color-cyan
    selector: '[data-testid="screenshot-color-cyan"]'
    kind: interactive
  - id: screenshot-color-purple
    selector: '[data-testid="screenshot-color-purple"]'
    kind: interactive
  - id: screenshot-color-pink
    selector: '[data-testid="screenshot-color-pink"]'
    kind: interactive
  - id: screenshot-color-gray
    selector: '[data-testid="screenshot-color-gray"]'
    kind: interactive
  - id: screenshot-color-black
    selector: '[data-testid="screenshot-color-black"]'
    kind: interactive
  - id: screenshot-color-custom
    selector: '[data-testid="screenshot-color-custom"]'
    kind: interactive
  - id: screenshot-color-hex
    selector: '[data-testid="screenshot-color-hex"]'
    kind: interactive
  - id: screenshot-pin-copy
    selector: '[data-testid="screenshot-pin-copy"]'
    kind: interactive
  - id: screenshot-pin-save
    selector: '[data-testid="screenshot-pin-save"]'
    kind: interactive
  - id: screenshot-pin-favorite
    selector: '[data-testid="screenshot-pin-favorite"]'
    kind: interactive
  - id: screenshot-pin-collapse
    selector: '[data-testid="screenshot-pin-collapse"]'
    kind: interactive
  - id: screenshot-pin-expand
    selector: '[data-testid="screenshot-pin-expand"]'
    kind: interactive
  - id: screenshot-pin-menu-toggle
    selector: '[data-testid="screenshot-pin-menu-toggle"]'
    kind: interactive
  - id: screenshot-pin-tab-pin
    selector: '[data-testid="screenshot-pin-tab-pin"]'
    kind: interactive
  - id: screenshot-pin-tab-all
    selector: '[data-testid="screenshot-pin-tab-all"]'
    kind: interactive
  - id: screenshot-pin-list
    selector: '[data-testid="screenshot-pin-list"]'
    kind: display
  - id: screenshot-pin-close
    selector: '[data-testid="screenshot-pin-close"]'
    kind: interactive
  - id: screenshot-pin-zoom-out
    selector: '[data-testid="screenshot-pin-zoom-out"]'
    kind: interactive
  - id: screenshot-pin-zoom-in
    selector: '[data-testid="screenshot-pin-zoom-in"]'
    kind: interactive
  - id: screenshot-pin-reset
    selector: '[data-testid="screenshot-pin-reset"]'
    kind: interactive
  - id: screenshot-pin-opacity
    selector: '[data-testid="screenshot-pin-opacity"]'
    kind: interactive
  - id: system-screenshot-favorites
    selector: '[data-testid="system-screenshot-favorites"]'
    kind: interactive
  - id: screenshot-favorites-refresh
    selector: '[data-testid="screenshot-favorites-refresh"]'
    kind: interactive
  - id: screenshot-favorites-close
    selector: '[data-testid="screenshot-favorites-close"]'
    kind: interactive
  - id: screenshot-favorite-open
    selector: '[data-testid="screenshot-favorite-open"]'
    kind: interactive
  - id: screenshot-favorite-remove
    selector: '[data-testid="screenshot-favorite-remove"]'
    kind: interactive
  - id: screenshot-scroll-mode-description
    selector: '[data-testid="screenshot-scroll-mode-description"]'
    kind: display
  - id: screenshot-scroll-mode-hint
    selector: '[data-testid="screenshot-scroll-mode-hint"]'
    kind: display
  - id: screenshot-pin-surface
    selector: '[data-testid="screenshot-pin-surface"]'
    kind: display
  - id: screenshot-pin-toolbar
    selector: '[data-testid="screenshot-pin-toolbar"]'
    kind: display
  - id: screenshot-pin-tools-window
    selector: '[data-testid="screenshot-pin-tools-window"]'
    kind: display
  - id: screenshot-pin-tools-close
    selector: '[data-testid="screenshot-pin-tools-close"]'
    kind: interactive
  - id: screenshot-pin-done-dialog
    selector: '[data-testid="screenshot-pin-done-dialog"]'
    kind: display
  - id: screenshot-pin-done-replace
    selector: '[data-testid="screenshot-pin-done-replace"]'
    kind: interactive
  - id: screenshot-pin-done-new
    selector: '[data-testid="screenshot-pin-done-new"]'
    kind: interactive
  - id: screenshot-pin-done-copy
    selector: '[data-testid="screenshot-pin-done-copy"]'
    kind: interactive
  - id: screenshot-pin-done-cancel
    selector: '[data-testid="screenshot-pin-done-cancel"]'
    kind: interactive
  - id: screenshot-pin-edit
    selector: '[data-testid="screenshot-pin-edit"]'
    kind: interactive
  - id: screenshot-display-picker
    selector: '[data-testid="screenshot-display-picker"]'
    kind: display
  - id: screenshot-display-select
    selector: '[data-testid="screenshot-display-select"]'
    kind: interactive
  - id: screenshot-pin-menu
    selector: '[data-testid="screenshot-pin-menu"]'
    kind: display
  - id: screenshot-pin-zoom
    selector: '[data-testid="screenshot-pin-zoom"]'
    kind: display
  - id: screenshot-pin-help
    selector: '[data-testid="screenshot-pin-help"]'
    kind: display
  - id: screenshot-pin-notice
    selector: '[data-testid="screenshot-pin-notice"]'
    kind: display
  - id: screenshot-favorites
    selector: '[data-testid="screenshot-favorites"]'
    kind: display
  - id: screenshot-favorites-empty
    selector: '[data-testid="screenshot-favorites-empty"]'
    kind: display
  - id: screenshot-favorite-item
    selector: '[data-testid="screenshot-favorite-item"]'
    kind: display
  - id: screenshot-favorite-thumbnail
    selector: '[data-testid="screenshot-favorite-thumbnail"]'
    kind: display
  - id: screenshot-favorite-note
    selector: '[data-testid="screenshot-favorite-note"]'
    kind: display
  - id: screenshot-favorites-error
    selector: '[data-testid="screenshot-favorites-error"]'
    kind: display
  - id: capture-menu
    selector: '[data-testid="capture-menu"]'
    kind: display
    optional: true
  - id: capture-toolbar
    selector: '[data-testid="capture-toolbar"]'
    kind: display
    optional: true
  - id: open-tabs-screenshot
    selector: '[data-testid="open-tabs-screenshot"]'
    kind: interactive
    optional: true
  - id: screenshot-edit
    selector: '[data-testid="screenshot-edit"]'
    kind: interactive
    optional: true
  - id: screenshot-edit-external
    selector: '[data-testid="screenshot-edit-external"]'
    kind: interactive
    optional: true
  - id: screenshot-edit-panel
    selector: '[data-testid="screenshot-edit-panel"]'
    kind: display
    optional: true
  - id: screenshot-edit-close
    selector: '[data-testid="screenshot-edit-close"]'
    kind: interactive
    optional: true
  - id: screenshot-edit-width
    selector: '[data-testid="screenshot-edit-width"]'
    kind: interactive
    optional: true
  - id: screenshot-edit-redo
    selector: '[data-testid="screenshot-edit-redo"]'
    kind: interactive
    optional: true
  - id: screenshot-edit-rotate
    selector: '[data-testid="screenshot-edit-rotate"]'
    kind: interactive
    optional: true
  - id: screenshot-edit-undo
    selector: '[data-testid="screenshot-edit-undo"]'
    kind: interactive
    optional: true
  - id: screenshot-eraser-mode
    selector: '[data-testid="screenshot-eraser-mode"]'
    kind: interactive
    optional: true
  - id: screenshot-fill
    selector: '[data-testid="screenshot-fill"]'
    kind: interactive
    optional: true
  - id: screenshot-more
    selector: '[data-testid="screenshot-more"]'
    kind: interactive
    optional: true
  - id: screenshot-pin-note
    selector: '[data-testid="screenshot-pin-note"]'
    kind: display
    optional: true
  - id: screenshot-pin-thumb-note
    selector: '[data-testid="screenshot-pin-thumb-note"]'
    kind: display
    optional: true
  - id: screenshot-pin-note-input
    selector: '[data-testid="screenshot-pin-note-input"]'
    kind: interactive
    optional: true
  - id: screenshot-pin-note-save
    selector: '[data-testid="screenshot-pin-note-save"]'
    kind: interactive
    optional: true
  - id: screenshot-pins-collapse
    selector: '[data-testid="screenshot-pins-collapse"]'
    kind: interactive
    optional: true
  - id: screenshot-pins-expand
    selector: '[data-testid="screenshot-pins-expand"]'
    kind: interactive
    optional: true
  - id: screenshot-pins-tile
    selector: '[data-testid="screenshot-pins-tile"]'
    kind: interactive
    optional: true
-->

- 系统截图工具：主窗口及独立终端/数据库/RDP/VNC 窗口共用相机入口，默认隐藏应用窗口；菜单“截取当前窗口”或应用内 Alt+A 保留调用窗口，进入无预选区域的手动框选状态（含弹窗）。当前配置快捷键打开截图 overlay；默认 Windows/Linux `Ctrl+Alt+A`，macOS `Ctrl+Super+A`（Control+Command+A）。菜单支持 3/5/10 秒延迟，倒计时中点击相机取消。原有 session 图像截图/录制入口及实现已移除，终端文本日志录制继续保留。
- 区域选择与全屏选择默认处于 select 模式，显式点击矩形等工具后才开始绘制；选区可通过八方向 handles 与 move 区域调整，recrop 保留标注，选区外重新选择和滚动截图完成则清空旧标注。12 个工具包含矩形、椭圆、箭头、直线、画笔、荧光笔、文字、气泡、马赛克、模糊、编号和橡皮；实际拖拽创建形状，文字可选择默认/衬线/等宽或系统字体与 8–144px 字号，Enter 换行、点击外部/失焦或 Ctrl/Cmd+Enter 提交、Escape 取消，擦除是可撤销的变更，redo 仅在 undo 后可用。
- “选择/移动标注”按最上层命中选择已有形状，支持拖动、四角缩放、颜色/线宽修改、Delete/Backspace 或按钮删除，以及双击修改文字；操作参与撤销/重做。标注选中边框仅显示在编辑器中，不进入导出画面。
- 自由手绘选区：hint/toolbar 可在矩形与自由选区间切换，松手自动闭合，凹形/交叉轮廓按 even-odd 规则命中和导出；退化直线/微小轮廓不进入标注。八方向 handles 与 move 按包围盒变换轮廓并保留标注历史；轮廓外（包括包围盒内空白）按下重新选择。切回矩形保留包围盒/标注，重新进入自由选区清空旧形状。画笔仍是独立标注工具。
- 输出支持复制、PNG 保存（取消保留选区）、贴图；自由选区在自然尺寸 PNG 中保留内部原画/标注并将外部变为透明，最终遮罩在水印之后应用。Pin 保留原有无边框/置顶/原生拖动和三种关闭入口，以棋盘背景显示透明 PNG，不扩展为跨重启图库。设置菜单分"本贴图"与"全部贴图"两个页签：前者为缩放、透明度、说明与编辑/帮助，后者为排列、批量操作与定位列表，右键始终落在"本贴图"。贴图说明在说明条与收起缩略图上截断显示、悬停 tooltip 展示全文；保存说明会同步到已关联的本机收藏，收藏列表以两行截断展示并悬停显示全文，重开收藏恢复原说明。OCR 显示/复制识别结果，auto-redact 将返回框作为一次可撤销标注，水印支持文字/透明度/颜色的 apply/clear。滚动截图完成直接进入等比结果预览，支持适应窗口（不放大）、100% 原图滚动查看、复制/保存/贴图与直接标记，无需再次选区或切换编辑页；GIF/MP4 录制入口配独立状态条、停止预览、保存/完成和 GIF 首帧复制（剪贴板不承载动画）；自由选区禁用滚动/录制并提示切换矩形。
- 滚动截图开始前说明自动滚动与结束方式，进行中显示帧数、“完成”和“取消”；完成保留已捕获长图，取消保留原始选区和标注。滚动及录制期间使用选区外的原生红色边框和控制窗口，避免依赖平台的内容保护来排除控制画面；全屏等没有安全控制位置时隐藏控制窗口，截图快捷键结束采集后再显示预览。没有安全位置且快捷键未注册时拒绝启动并提示调整范围或启用快捷键。
- Browser `TC-SHOT-001`–`021` 检查真实 renderer 输入、选区几何、`data-shapes` 历史、已绘制 canvas 颜色/线宽、PNG 解码尺寸、dialog 取消/确认、贴图 route 和快捷键/倒计时；浏览器 OCR 返回 `Taomni stub OCR\nuser@example.com`，滚动 stub 返回 400×1800 的可读长图，录制 stop 返回 PNG preview。请求/route/形状数断言不等于真实采集、拼接、GIF/MP4 编码或敏感像素遮盖证据；水印 apply/clear 状态不宣称水印输出像素通过。
- Native `SHOT-N*` 用例负责真实屏幕、滚动注入/拼接、OS 剪贴板、媒体解码和窗口/全局热键边界。N2/N9 捕获完整长页并将产物逐像素/24×24 区块与真实 renderer canvas 保留的原画比对，覆盖文字、图案、分隔线及缺失/重复/错位/拉伸，不只检查高度或单列颜色。N5–N8 对 GIF/MP4 每一解码帧核对原画 frame id、每轮随机 nonce、区域像素及有序时间线，黑帧/错区域/静态或无关多帧均不得通过；保存原始 PNG、产物、逐帧指标/时间线和原图/实际/差异接触图。
- `TC-MODULES-061` 安装并启用签名 Screenshot OCR 包，核对宿主与离线 WASM 的实际识别文字、撤销/重做、剪贴板像素和写租约，停用后再次执行原生截图，并用竞争采集租约确认录制先提示启用模块。Browser `TC-SHOT-021` 核对自动遮挡使用裁剪后的图片，并覆盖选区、历史和复制结果。`TC-MODULES-109` 覆盖签名 Screenshot 两版本在线更新、禁/启用回滚、握手失败恢复、无状态卸载清理与重装恢复原生 OCR/自动遮挡。
- `TC-MODULES-062` 从同一签名宿主完成 GIF 和 MP4 录制，验证签名包内的录制界面、实际像素及时间戳、预览清理、取消时的临时文件与采集租约，以及停用后的写租约。Browser `TC-SHOT-006` 检查停止、预览和首帧复制。`TC-SHOT-020` 检查保存和取消录制后再次打开普通截图。
- 默认基座对未安装或停用 Screenshot 模块的 OCR 和录制请求给出模块商店提示。生产 Cargo 树与前端产物清单覆盖引擎和语言资源的裁剪。隔离 QA 构建保留旧实现，用于回归旧配置与签名模块的切换。
- 新增 Browser `TC-SHOT-022` 验证自由轮廓/退化拒绝/移动缩放/历史/切换/轮廓外命中，`TC-SHOT-023` 将两种轮廓 Pin 的实际 PNG 与导出前保留原图做独立 RGB/alpha 比对。Native `TC-SHOT-N11` 使用真实 OS 鼠标绘制凹形选区，分别核对 Pin 文件与 OS 剪贴板 RGBA；实际拖动 Pin 后读取窗口位置差/置顶状态，并检查独立副本存活/销毁。run36991920385（SHA63c275da）三端新增与保留流程已通过：各 browser23/23、native11/11，零失败零跳过；三端 Pin 实际位移均80×64，原画 RGB 完全一致且非边缘 alpha 无差异。Linux 置顶读取真实 X11 ABOVE atom，保留 GTK/Tao 缓存 false 作为诊断，不用缓存或 builder 声明代替实际 WM 状态。
- `TC-SHOT-028` 覆盖多行输入、字体/字号、文字样式撤销/重做与窄窗口录制菜单；`TC-SHOT-003` 覆盖长图预览比例、100% 尺寸与完整输出。N3 同时检查原生菜单布局与剪贴板两行文字像素，N12 检查原生结果预览及继续标记比例。 验证 run37113915949（产品提交 `1b99b6a8`）：Linux/Windows/macOS browser 各 6/6、native 各 2/2，零失败零跳过；三端真实长图像素误差为 0，两行文字分别通过剪贴板像素检查。六组回执附件哈希、QA 构建源码身份及 15 个原生产物哈希已核验，报告保留于 `qa-ui-auto-report/hosted-37113915949/`。本地仅运行单测（截图相关 93 项、QA scenario 5 项）与目录静态校验；未在本地构建或运行 browser/native。
- 合并后 `f60ba959` 的 macOS 兼容回归在 run37120338264（测试提交 `fac59f2b`）通过：Linux/Windows/macOS browser 各 6/6，native 分别 5/5、5/5、7/7，零失败零跳过。N14 的 GIF/MP4 分别记录 13/14 次 CoreGraphics 单帧读取、零持久流构造；全部帧匹配原画。N15 在 3.5 秒后仍显示权限说明、保留选区几何和标记，按钮及 Escape 退出均通过，未创建滚动控制窗口。六组源码/用例/构建身份、回执及附件哈希，另 931 个原生产物哈希已核对；证据位于 `qa-ui-auto-report/hosted-37120338264/`。本地仅运行单测（前端 77、Rust 截图 52、QA runner 6）及静态校验。Hosted macOS 为 15 ARM64；本结果不等于用户 macOS 14 Intel/VMware 的 WindowServer 长时稳定性实测。
- 本轮回归用例 `TC-SHOT-024`–`030` 覆盖标注编辑、当前窗口选项、滚动控制和权限错误可退出；`TC-104` 检查旧 session 图像入口移除；`TC-SHOT-N12` 核对真实窗口可见性、初始无选区、滚动完成/取消和原生边框位置，`TC-SHOT-N13` 核对全屏录制停止与控制排除，macOS 专用 `TC-SHOT-N14` 核对 GIF/MP4 CoreGraphics 单帧源，`TC-SHOT-N15` 核对 Accessibility 失败提示持续可见并可退出。N2/N9 的真实像素场景使用 CSS 隐藏鼠标指针，使桌面画面与保留的 canvas 原画一致；仍使用真实 OS 滚轮，逐像素阈值与比较区域不变。三平台执行证据以对应提交的 CI 产物为准。
- `TC-SHOT-N3` 在同一原生进程中连续执行两次截图、标注和剪贴板像素校验，保护关闭后重开；Linux 截图、录制及贴图的显示器信息读取在 GTK 主线程完成，再将物理坐标快照交给工作线程，避免 Ubuntu 22.04/VNC 下并发 GDK/Xlib 调用破坏回复队列并触发进程断言。
- `TC-SHOT-017` 检查水印弹层及透明度滑条在工具栏换行、窗口缩到 520×420 和恢复后仍位于视口内；`TC-SHOT-N3` 同时核验原生 WebView 的水印弹层/滑条边界及 Escape 关闭。弹层按视口夹紧定位，滑条允许收缩，避免颜色和操作按钮越出屏幕。
- `TC-SHOT-N19` 验证 macOS 屏幕录制权限未生效时，整屏/区域 IPC 拒绝采集，按钮、当前窗口选项和生产全局快捷键处理器显示可关闭的授权指引；实际应用窗口隐藏调用为零，主窗口保持可见，不生成截图覆盖层或新图片。复用 `alert-dialog-message` / `alert-dialog-ok`；仅在隔离 QA 中注入拒绝，不修改系统 TCC。系统快捷键物理输入和 Apple 授权弹窗不由该用例证明。
- `status: done` 表示功能代码已实装。完整原画内容比对标准下，run36973502375（SHA fb0f02c5）三端 native 各10/10、零失败零跳过；回执、构建身份、用例摘要与产物哈希均已核验，Pillow/PyAV 独立解码确认每一 GIF/MP4 帧匹配本轮原画且长图逐像素一致。该历史结果不证明新增自由选区或物理 Pin 拖动。最终扩展 run36991920385 已另行验证全部六组回执/源码/构建/配置/用例身份和产物哈希，独立解码12个 GIF/MP4 的283帧全部匹配原画/nonce/时间线，完整长图逐像素一致；27个便捷产物保留在 `qa-ui-auto-report/hosted-36991920385/outputs/{linux,windows,macos}/`，完整证据与两个独立校验 JSON 同根。旧标准 run36956493957 结果不作为该证据。混合 DPI/多显示器与 Wayland 仍未验证。

### 27.2 截图快捷键设置与能力状态

<!-- feature
id: F27.2
status: done
area: screenshot/settings
components: [ScreenshotSettings, SettingsPanel, screenshotShortcut, ControlBar]
files:
  - src/components/settings/ScreenshotSettings.tsx
  - src/components/settings/SettingsPanel.tsx
  - src/components/settings/settingsSearch.ts
  - src/lib/screenshotShortcut.ts
  - src-tauri/src/screenshot/shortcut.rs
controls:
  - id: settings-screenshot-shortcut
    selector: '[data-testid="settings-screenshot-shortcut"]'
    kind: interactive
  - id: settings-screenshot-shortcut-reset
    selector: '[data-testid="settings-screenshot-shortcut-reset"]'
    kind: interactive
  - id: settings-screenshot-shortcut-disable
    selector: '[data-testid="settings-screenshot-shortcut-disable"]'
    kind: interactive
  - id: settings-screenshot-shortcut-status
    selector: '[data-testid="settings-screenshot-shortcut-status"]'
    kind: display
  - id: settings-screenshot-shortcut-error
    selector: '[data-testid="settings-screenshot-shortcut-error"]'
    kind: display
  - id: settings-screenshot-probe
    selector: '[data-testid="settings-screenshot-probe"]'
    kind: display
-->

- Settings 可搜索截图设置，录制带修饰键或函数键的 chord，裸字母显示校验错误，Escape 放弃；支持 disable/reset，配置同步到相机 tooltip 与 app-local routing。快捷键在 input/textarea/select/contentEditable、CodeMirror 和 xterm 焦点下不抢输入。
- Browser `TC-SHOT-018` 验证重绑、禁用、相机保留入口与恢复默认，明确只验证内存中的 app-local 配置，状态为 `Works while this window is focused.`，不显示 native probe。Native 才负责持久化、系统注册/冲突反馈和采集/OCR/MP4 权限能力，缺少注册不伪装成全局成功。

---

### 全 Provider 模型检查

<!-- feature
id: F-AI-2.8
status: done
area: ai/settings
components: [LlmProvidersPanel, ModelInspectorPanel]
files:
  - src/components/settings/LlmProvidersPanel.tsx
  - src/components/settings/ModelInspectorPanel.tsx
  - src/stores/modelInspectorStore.ts
  - src/stubs/modelInspectorStub.ts
  - src-tauri/src/ai/model_inspector.rs
  - src-tauri/src/ai/commands.rs
  - src-tauri/src/llm/model_catalog.rs
controls:
  - {id: llm-proxy-mode, selector: '[data-testid="llm-proxy-mode"]', kind: interactive}
  - {id: llm-custom-proxy, selector: '[data-testid="llm-custom-proxy"]', kind: display, optional: true}
  - {id: llm-provider-base-url, selector: '[data-testid="llm-provider-base-url"]', kind: interactive}
  - {id: model-inspector-open, selector: '[data-testid="model-inspector-open"]', kind: interactive}
  - {id: model-inspector-panel, selector: '[data-testid="model-inspector-panel"]', kind: display}
  - {id: model-inspector-summary, selector: '[data-testid="model-inspector-summary"]', kind: display}
  - {id: model-inspector-row, selector: '[data-testid="model-inspector-row"]', kind: display}
  - {id: model-inspector-result, selector: '[data-testid="model-inspector-result"]', kind: display}
  - {id: model-inspector-refresh, selector: '[data-testid="model-inspector-refresh"]', kind: interactive}
  - {id: model-inspector-check-current, selector: '[data-testid="model-inspector-check-current"]', kind: interactive}
  - {id: model-inspector-check-all, selector: '[data-testid="model-inspector-check-all"]', kind: interactive}
  - id: model-inspector-check
    selector: '[data-testid="model-inspector-check"]'
    kind: interactive
    aliases:
      - '[data-testid="model-inspector-row"][data-model="unlisted-model"] [data-testid="model-inspector-check"]'
      - '[data-testid="model-inspector-row"][data-model="loaded-model"] [data-testid="model-inspector-check"]'
      - '[data-testid="model-inspector-row"]:first-child [data-testid="model-inspector-check"]'
  - id: model-inspector-select
    selector: '[data-testid="model-inspector-select"]'
    kind: interactive
    aliases:
      - '[data-testid="model-inspector-row"][data-model="catalog-model"] [data-testid="model-inspector-select"]'
      - '[data-testid="model-inspector-row"][data-model="catalog-model-59"] [data-testid="model-inspector-select"]'
  - {id: model-inspector-close, selector: '[data-testid="model-inspector-close"]', kind: interactive}
  - {id: model-inspector-confirm, selector: '[data-testid="model-inspector-confirm"]', kind: display}
  - {id: model-inspector-confirm-all, selector: '[data-testid="model-inspector-confirm-all"]', kind: interactive}
  - {id: model-inspector-cancel-all, selector: '[data-testid="model-inspector-cancel-all"]', kind: interactive}
  - {id: model-inspector-disabled, selector: '[data-testid="model-inspector-disabled"]', kind: display}
  - {id: model-inspector-error, selector: '[data-testid="model-inspector-error"]', kind: display}
  - {id: model-inspector-empty, selector: '[data-testid="model-inspector-empty"]', kind: display}
  - {id: model-inspector-unavailable, selector: '[data-testid="model-inspector-unavailable"]', kind: display}
  - {id: llm-provider-row, selector: '[data-testid="llm-provider-row"]', kind: interactive}
  - id: llm-provider-model
    selector: '[data-testid="llm-provider-model"]'
    kind: interactive
    aliases: ['[data-testid="llm-provider-row"][data-provider="deepseek"] [data-testid="llm-provider-model"]']
  - id: llm-provider-key
    selector: '[data-testid="llm-provider-key"]'
    kind: interactive
    aliases: ['[data-testid="llm-provider-row"][data-provider="deepseek"] [data-testid="llm-provider-key"]']
  - id: llm-provider-test
    selector: '[data-testid="llm-provider-test"]'
    kind: interactive
    aliases: ['[data-testid="llm-provider-row"][data-provider="deepseek"] [data-testid="llm-provider-test"]']
-->

- 所有配置中的 LLM provider 行（含未来新增 provider）均有模型检查入口。
  目录精确命中、登记别名、local 实时清单和未收录分开标注；未知值不猜测。
- 显式逐行检测、逐个批量检测（需确认额度提示）、独立结果文件持久化、
  现有 vault/配置保存链设为当前模型；AI 网络策略限制 cloud、local 两种边界。
- 与 Go 共用 models.dev 目录底座，Go 的模型行集和协议覆盖规则不另建副本。
  TC-AI-012～020 与 `native/model-inspector.md` **已编写但未运行**；
  全平台 WebView、真实凭据/IPC/网络和冷启动持久化没有通过证据。

> 下述入口已经在 UI 中可见但点击会显示 "not active in this phase" 占位面板，对应能力**尚未实装**，本清单不视为完成项，仅在此说明以解释 UI 为何存在：
>
> - Ribbon `Tools`（除 Tunneling 之外的网络工具）
> - Ribbon `Packages`、`Macros`
> - SFTP 底部的 "Cross-host transfer (remote ↔ remote)" 按钮（disabled 占位）

- TC-MAIL-SYNC-01 verifies that all 450 messages delivered while the tab was closed appear after reopening and that the newest body opens in browser and native mode (F-MAIL-5).
- TC-MAIL-SYNC-02 verifies that remote deletions and read flags still match the reopened mailbox in browser and native mode (F-MAIL-5/F-MAIL-3).
- TC-MAIL-SYNC-03 covers native sparse UID command limits, FETCH reconnect, gap-free catch-up, remote deletion and flag reconciliation, and runtime error checks (F-MAIL-5/F-MAIL-3).
- TC-MAIL-IDLE-01 and TC-MAIL-POP3-01 check renderer and native connection behavior, including IDLE release after closing the tab, POP3 sync without duplicates and reading the newly downloaded message (F-MAIL-10/F-MAIL-17).
- TC-MODULES-088 verifies IDLE delivery, close and reopen, and connection release after disabling the signed Mail module (F-MAIL-10).

---

TC-WS-059/060 cover ordinary-document discovery suppression and every explicit folder reveal; TC-WS-061/062 retain real held-SDK success/error, live native responsiveness, late LSP buffer delivery and byte-exact disk save. TC-WS-063 applies the same pending-process and retained-content contract to a Java source. TC-WS-064 measures exact 704-line JSON publication, syntax highlighting and every frame gap on cold open, tab return and Home restoration in browser/native. TC-WS-065 adds real native keyboard latency and byte-exact save/reopen. These follow-up cases remain unverified until their hosted runs are reviewed.

TC-WS-066/067 retain the same opening, frame, native input and byte-exact save/reopen contracts with public synthetic 693-line / 193KiB JSON and 5KiB strings. This supplements the smaller 19KiB JSON; it never copies or uploads user documents. Hosted evidence is required before claiming the reported long-line freeze is fixed.

TC-WS-068 measures cold tree activation of txt/log/csv and an unclassified text extension with exact canonical contents and all-frame responsiveness. TC-WS-069 measures the initial return to notes.txt plus ten activations across five mixed file tabs, retains a dirty draft, saves and reopens it. Clipped tabs are first revealed through real scroll arrows without changing the active document. Plain-text cases explicitly omit syntax-token assertions; JSON retains its existing highlighting requirement. All activations preserve 1500ms content and 150ms frame budgets in browser/native; hosted execution remains pending.

TC-WS-070 reproduces the all-types report with a five-line HTML file, 704-line text and tiny text: three cold tree opens followed by six tab activations. Exact canonical contents, HTML syntax highlighting, all frame samples and zero automatic SDK/LSP commands remain required in browser/native. The native run reads real files in the matching QA release. Current-source hosted evidence remains pending.

TC-WS-072 covers the coalesced workspace metadata writer through immediate browser/native window reload. Two file tabs and a terminal are opened, one file is closed, and the surviving file is activated immediately before reload. The folder, mixed tabs, selected file and final dirty text must restore, while the closed file stays closed. No persistence wait or direct store/storage injection is used.

TC-WS-073 adds browser/native cold-open and repeated-tab measurements in an ordinary directory with 300 public documents and 100 subfolders. TC-WS-074 mounts the actual native home as the only workspace root and opens public HTML/text/JSON in a disposable QA-owned child. Both retain the 150ms frame and 1500ms content budgets, editor identity, exact contents, dirty draft and zero automatic recursive/SDK/LSP discovery assertions. The Home fixture never reads personal document contents or changes existing home files; cleanup removes only its explicitly created directory.

TC-WS-075 keeps the real native execution scan under the same Home responsiveness budgets. TC-WS-076 opens plain notes in a recognized Node project, requires actual automatic execution-model completion and a runnable toolbar target, executes its dependency-free package script, and verifies independent terminal output plus unchanged document contents.

## 12. Workspace-First 平台重构（v6.1）

> 单行共享主工具栏、左侧主导航条多模式、Workspaces 工作区、左下角 MFA 悬浮窗、Agents / Crew 开发中入口与 Ctrl+K 命令面板。测试用例：`TC-WS-001` ~ `TC-WS-049`。`TC-WS-049` 覆盖 Home、Tools、Sessions、空/多标签 Workspaces 的共享标题栏拖动事件、窄窗口真实命中、双击最大化，以及按钮、标签、弹出输入框和右键的排除；`TC-MAIN-RAIL-03` 验证同一顶部边框及 Home/Tools 标题的真实系统位移。`TC-WS-029/030` 还覆盖工作区标签过多时的左右滚动控制，以及顶部空白区保留原生窗口拖动目标。`TC-WS-044` 在 browser/native 中覆盖从 Home 选择已保存工作区后，树形/详细列表的已展开子目录自动重新加载，保留文档与目录展开状态。`TC-WS-045` 覆盖 Tools / Home 显式进入空编辑器时展示文件区，以及收缩、Project 和 Sessions 工具切换后的恢复。`TC-WS-047` 覆盖普通层级文件树显示依赖/构建目录，避免将父目录误判为 Empty。`TC-WS-018/019` 保留连续快捷键开关回归，`TC-WS-046` 追加 Linux 原生 GTK/fcitx 真实输入及大预览重复打开边界。

### 12.1 Workspace-first 主壳层：单行工具栏、主导航条 5 大模式与左栏收纳

> 2026-11-22：右侧上下文面板（Structure/Tao 助手）及其右上角收缩按钮已从全部主视图移除；Home 视图按钮不变，`TC-WS-099` 验证五视图右上角仅保留模式操作、全局搜索与大预览，`TC-WS-100`（browser）验证 0.5-1s 悬停放大边界（不立即放大、离开清除、重新计时），原 `TC-WS-001/020/050` 同步收缩断言。

Issue #797：`TC-WS-091/092` 保护左栏 Terminal 在数据库/shell 画布上只切换 workspace 底部工具窗，不改变当前标签或重建 Code Workspace。底部复用编辑器同一个终端 owner，隐藏/重开及跨模式恢复保留输出；native 额外验证上下 PTY 独立执行及工作区隔离。`TC-IDE-PARITY-010-01/04` 和 `024-03` 保护编辑器工具窗与移动行为。

`TC-WS-058` 在 browser/native 中保留宽导航栏下 viewport 对话框超出画布仍可操作的行为：读取真实命中、设置字体、跨 Home 返回、重复打开并 Escape 关闭，最后验证原有 SSH 终端输出。圆角装饰不能通过整层裁剪破坏此边界；正式性能对照另验证 24 PTY、文件树和编辑器的原始延迟与资源预算。

<!-- feature
id: F-WS-1
status: done
area: main/workspace-platform
components:
- ControlBar
- Sidebar
- PrimaryNavigationRail
- WorkspaceSidebar
- WorkspaceMainPanel
- MfaFloatingWindow
- AgentsPlatformView
- GlobalCommandModal
files:
- src/components/tabbar/ControlBar.tsx
- src/components/sidebar/PrimaryNavigationRail.tsx
- src/components/sidebar/Sidebar.tsx
- src/components/workspace/WorkspaceSidebar.tsx
- src/components/workspace/WorkspaceMainPanel.tsx
- src/components/workspace/WorkspaceBottomDock.tsx
- src/components/workspace/useWorkspaceCodeHost.ts
- src/components/workspace/useWorkspaceCanvasTabs.ts
- src/components/workspace/WorkspaceGitPanel.tsx
- src/components/workspace/WorkspaceSessionPickerModal.tsx
- src/components/workspace/WorkspaceSessionPane.tsx
- src-tauri/plugins/mfa/renderer/MfaFloatingWindow.tsx
- src/components/agents/AgentsPlatformView.tsx
- src/components/search/GlobalCommandModal.tsx
- src/stores/workspacePlatformStore.ts
- src/stores/workspaceEditorHostStore.ts
- src/stores/agentsStore.ts
- src/stores/workspaceEditorStore.ts
- src/stores/workspaceUiStore.ts
- src/layouts/main/MainLayoutView.tsx
- src/styles/platform.css
- src/styles/platform-home.css
- src/components/welcome/PlatformLaunchCards.tsx
controls:
- id: global-search-trigger
  selector: '[data-testid="global-search-trigger"]'
  kind: interactive
- id: home-sidebar-panel
  selector: '[data-testid="home-sidebar-panel"]'
  kind: display
- id: home-nav-agents
  selector: '[data-testid="home-nav-agents"]'
  kind: interactive
- id: nav-mode-home
  selector: '[data-testid="nav-mode-home"]'
  kind: interactive
- id: nav-mode-workspaces
  selector: '[data-testid="nav-mode-workspaces"]'
  kind: interactive
- id: sidebar-rail
  selector: '[data-testid="sidebar-rail"]'
  kind: interactive
- id: toggle-left-sidebar
  selector: '[data-testid="toggle-left-sidebar"]'
  kind: interactive
- id: main-canvas-frame
  selector: '[data-testid="main-canvas-frame"]'
  kind: display
- id: platform-mode-title
  selector: '[data-testid="platform-mode-title"]'
  kind: display
- id: global-session-surface
  selector: '[data-testid="global-session-surface"]'
  kind: display
- id: rail-app-menu-host
  selector: '[data-testid="rail-app-menu-host"]'
  kind: display
- id: home-import-sessions
  selector: '[data-testid="home-import-sessions"]'
  kind: interactive
- id: home-import-json
  selector: '[data-testid="home-import-json"]'
  kind: interactive
- id: home-import-mobaxterm
  selector: '[data-testid="home-import-mobaxterm"]'
  kind: interactive
- id: home-import-csv
  selector: '[data-testid="home-import-csv"]'
  kind: interactive
- id: home-import-openssh
  selector: '[data-testid="home-import-openssh"]'
  kind: interactive
- id: home-download-csv-template
  selector: '[data-testid="home-download-csv-template"]'
  kind: interactive
- id: home-open-workspace
  selector: '[data-testid="home-open-workspace"]'
  kind: interactive
- id: home-open-git
  selector: '[data-testid="home-open-git"]'
  kind: interactive
- id: home-open-agents
  selector: '[data-testid="home-open-agents"]'
  kind: interactive
- id: home-open-mail
  selector: '[data-testid="home-open-mail"]'
  kind: interactive
- id: home-open-network-tools
  selector: '[data-testid="home-open-network-tools"]'
  kind: interactive
- id: home-open-mfa
  selector: '[data-testid="home-open-mfa"]'
  kind: interactive
- id: platform-toolbar-actions
  selector: '[data-testid="platform-toolbar-actions"]'
  kind: display
- id: home-toolbar-workspaces
  selector: '[data-testid="home-toolbar-workspaces"]'
  kind: interactive
- id: home-toolbar-sessions
  selector: '[data-testid="home-toolbar-sessions"]'
  kind: interactive
- id: tools-toolbar-workspaces
  selector: '[data-testid="tools-toolbar-workspaces"]'
  kind: interactive
- id: platform-layout-single
  selector: '[data-testid="platform-layout-single"]'
  kind: interactive
- id: platform-layout-grid
  selector: '[data-testid="platform-layout-grid"]'
  kind: interactive
- id: sessions-empty-state
  selector: '[data-testid="sessions-empty-state"]'
  kind: display
- id: sessions-empty-new-session
  selector: '[data-testid="sessions-empty-new-session"]'
  kind: interactive
- id: tools-empty-state
  selector: '[data-testid="tools-empty-state"]'
  kind: display

# The removed upper Agents button is retained only as a negative regression selector.
- id: removed-nav-mode-agents
  selector: '[data-testid="nav-mode-agents"]'
  kind: display
  optional: true
- id: tab-filter-chip
  selector: '[data-testid="tab-filter-chip"]'
  kind: interactive
  optional: true
- id: tab-filter-empty
  selector: '[data-testid="tab-filter-empty"]'
  kind: display
  optional: true
- id: tab-scroll-left
  selector: '[data-testid="tab-scroll-left"]'
  kind: interactive
  optional: true
- id: tab-scroll-right
  selector: '[data-testid="tab-scroll-right"]'
  kind: interactive
  optional: true
- id: workspace-code-tab
  selector: '[data-testid="workspace-code-tab"]'
  kind: display
  optional: true
- id: workspace-create-button
  selector: '[data-testid="workspace-create-button"]'
  kind: interactive
  optional: true
- id: open-tabs-search-result
  selector: '[data-testid^="open-tabs-tab-"]:not([data-testid^="open-tabs-tab-checkbox-"])'
  kind: interactive
  optional: true
- id: workspace-custom-switcher-option
  selector: '[data-testid^="workspace-switcher-option-"]:not([data-testid="workspace-switcher-option-default-workspace"])'
  aliases:
  - 'xpath=//*[@data-testid="workspace-switcher-menu"]//*[text()="Sample project"]'
  kind: interactive
  optional: true
- id: side-tab-browser
  selector: '[data-testid="side-tab-browser"]'
  kind: interactive
- id: sidebar-tool-browser
  selector: '[data-testid="sidebar-tool-browser"]'
  kind: interactive
- id: context-menu-item-browser
  selector: '[data-testid="context-menu-item-browser"]'
  kind: interactive
-->

主窗口只有单行 33px 共享 ControlBar；左侧主导航条提供 Home / Workspaces / Sessions / Agents / Tools 五大一级模式，支持左右侧栏收缩与 Ctrl/Cmd+K 全局搜索。

### 12.2 Workspaces 工作区左栏：切换器、多根文件树、标签条与新建入口

<!-- feature
id: F-WS-2
status: done
area: main/workspace-platform
components:
- ControlBar
- Sidebar
- PrimaryNavigationRail
- WorkspaceSidebar
- WorkspaceMainPanel
- MfaFloatingWindow
- AgentsPlatformView
- GlobalCommandModal
- WorkspaceTabsFilter
files:
- src/components/tabbar/ControlBar.tsx
- src/components/sidebar/PrimaryNavigationRail.tsx
- src/components/sidebar/Sidebar.tsx
- src/components/workspace/WorkspaceSidebar.tsx
- src/components/workspace/WorkspaceMainPanel.tsx
- src/components/workspace/WorkspaceBottomDock.tsx
- src/components/workspace/useWorkspaceCodeHost.ts
- src/components/workspace/WorkspaceGitPanel.tsx
- src/components/workspace/WorkspaceSessionPickerModal.tsx
- src/components/workspace/WorkspaceSessionPane.tsx
- src-tauri/plugins/mfa/renderer/MfaFloatingWindow.tsx
- src/components/agents/AgentsPlatformView.tsx
- src/components/search/GlobalCommandModal.tsx
- src/stores/workspacePlatformStore.ts
- src/stores/workspaceEditorHostStore.ts
- src/stores/agentsStore.ts
- src/stores/workspaceEditorStore.ts
- src/stores/workspaceUiStore.ts
- src/stores/gitCloneStore.ts
- src/lib/gitClone.ts
- src/components/workspace/WorkspaceGitCloneModal.tsx
- src/components/workspace/gitClone/gitCloneForm.ts
- src/components/workspace/gitClone/GitCloneFields.tsx
- src/components/workspace/gitClone/GitCloneProgressView.tsx
- src-tauri/src/git/clone.rs
- src-tauri/src/git/clone/runner.rs
- src-tauri/src/git/clone/settings.rs
- src/components/editor/workspace/explorerPreferences.ts
- src/components/editor/workspace/ExplorerSortControls.tsx
- src/components/editor/workspace/ProjectTreeFlat.tsx
- src/components/editor/workspace/ProjectTreeEntryDetails.tsx
- src/components/editor/workspace/ProjectTree.tsx
- src/components/editor/workspace/projectTreeRendering.tsx
- src/components/editor/workspace/ProjectTreeEntryRows.tsx
- src/components/editor/workspace/ProjectTreeViewport.tsx
- src/components/editor/workspace/projectTreeRows.ts
- src/components/editor/workspace/projectTreeNavigationModel.ts
- src/components/editor/workspace/FileTreePane.tsx
- src/components/editor/workspace/hooks/useWorkspaceHostFiles.ts
- src/components/editor/workspace/hooks/useWorkspaceHostCanvas.ts
- src/components/workspace/useWorkspaceCodeDefinition.ts
- src/stores/workspacePlatformCodeActions.ts
- src/lib/ipc/files.ts
- src/components/workspace/WorkspaceTabsFilter.tsx
- src/lib/workspaceTabFilter.ts
controls:
- id: mixed-document-close
  selector: '[data-editor-tab-key] [aria-label^="Close "]'
  aliases: ['[data-editor-tab-key$="repo-b/same.txt"] [aria-label="Close same.txt"]']
  kind: interactive
- id: workspace-switcher-menu-delete
  selector: '[data-testid="workspace-switcher-menu-delete"]'
  kind: interactive
  optional: true
- id: workspace-root-current
  selector: '[data-testid="workspace-root-current"]'
  kind: interactive
  optional: true
- id: workspace-root-new
  selector: '[data-testid="workspace-root-new"]'
  kind: interactive
  optional: true
- id: workspace-root-name
  selector: '[data-testid="workspace-root-name"]'
  kind: interactive
  optional: true
- id: workspace-switcher-menu-rename
  selector: '[data-testid="workspace-switcher-menu-rename"]'
  kind: interactive
  optional: true
- id: code-workspace-tree-viewport
  selector: '[data-testid="code-workspace-tree-viewport"]'
  kind: display
  optional: true
- id: code-workspace-tree-view-all-files
  selector: '[data-testid="code-workspace-tree-view-all-files"]'
  kind: interactive
- id: code-workspace-tree-search
  selector: '[data-testid="code-workspace-tree-search"]'
  kind: interactive
- id: code-workspace-tree-open-default
  selector: '[data-testid="code-workspace-tree-open-default"]'
  kind: interactive
- id: code-workspace-tree-copy
  selector: '[data-testid="code-workspace-tree-copy"]'
  kind: interactive
  note: 'TC-WS-089 memory/VFS and TC-WS-090 native file-list + actual system file-manager Paste; publishing a file reference must not silently fall back to text.'
- id: code-workspace-tree-paste
  selector: '[data-testid="code-workspace-tree-paste"]'
  kind: interactive
  note: 'TC-WS-089/090: explicit menu target or selected root/dir; read the latest system file list, no stale internal Copy fallback.'
- id: code-workspace-tree-cut
  selector: '[data-testid="code-workspace-tree-cut"]'
  kind: interactive
  note: 'Internal same-root move only; leaving the app cancels Cut. TC-WS-089/090 retain byte-exact move behavior.'
- id: workspace-plus-add-folder
  selector: '[data-testid="workspace-plus-add-folder"]'
  kind: interactive
- id: ui-font-family-select
  selector: '[data-testid="ui-font-family-select"]'
  kind: interactive
- id: ui-font-size-slider
  selector: '#ui-font-size-slider'
  kind: interactive
- id: code-theme-select
  selector: '[data-testid="code-theme-select"]'
  kind: interactive
- id: code-theme-kanagawa-lotus
  selector: '[data-testid="code-theme-option-terminal-kanagawa-lotus"]'
  kind: interactive
- id: global-code-font
  selector: button[aria-label="Code font"]
  kind: interactive
- id: global-code-font-size
  selector: input[aria-label="Code font size"]
  kind: interactive
- id: font-picker-search
  selector: input[aria-label="Search fonts..."]
  kind: interactive
- id: font-picker-outfit
  selector: '[role="option"]:has-text("Outfit")'
  kind: interactive
- id: font-picker-consolas
  selector: '[role="option"] >> text="Consolas"'
  kind: interactive
- id: workspace-add-folder
  selector: '[data-testid="workspace-add-folder"]'
  kind: interactive
- id: workspace-default-badge
  selector: '[data-testid="workspace-default-badge"]'
  kind: display
- id: workspace-file-editor
  selector: '[data-testid="workspace-file-editor"]'
  kind: display
- id: workspace-file-tree
  selector: '[data-testid="workspace-file-tree"]'
  kind: display
- id: workspace-fs-modal
  selector: '[data-testid="workspace-fs-modal"]'
  kind: display
- id: workspace-fs-modal-confirm
  selector: '[data-testid="workspace-fs-modal-confirm"]'
  kind: interactive
- id: workspace-tab-context-menu
  selector: '[data-testid="workspace-tab-context-menu"]'
  kind: display
  optional: true
- id: workspace-tab-context-close
  selector: '[data-testid="workspace-tab-context-close"]'
  kind: interactive
  optional: true
- id: workspace-tab-context-close-others
  selector: '[data-testid="workspace-tab-context-close-others"]'
  kind: interactive
  optional: true
- id: workspace-tab-context-close-all
  selector: '[data-testid="workspace-tab-context-close-all"]'
  kind: interactive
  optional: true
- id: workspace-tab-context-rename
  selector: '[data-testid="workspace-tab-context-rename"]'
  kind: interactive
  optional: true
- id: workspace-tab-context-duplicate
  selector: '[data-testid="workspace-tab-context-duplicate"]'
  kind: interactive
  optional: true
- id: workspace-tab-context-copy-info
  selector: '[data-testid="workspace-tab-context-copy-info"]'
  kind: interactive
  optional: true
- id: workspace-tab-context-move-first
  selector: '[data-testid="workspace-tab-context-move-first"]'
  kind: interactive
  optional: true
- id: workspace-tab-context-move-left
  selector: '[data-testid="workspace-tab-context-move-left"]'
  kind: interactive
  optional: true
- id: workspace-tab-context-move-right
  selector: '[data-testid="workspace-tab-context-move-right"]'
  kind: interactive
  optional: true
- id: workspace-tab-context-move-last
  selector: '[data-testid="workspace-tab-context-move-last"]'
  kind: interactive
  optional: true
- id: workspace-session-unavailable
  selector: '[data-testid="workspace-session-unavailable"]'
  kind: display
  optional: true
- id: workspace-session-retry
  selector: '[data-testid="workspace-session-retry"]'
  kind: interactive
  optional: true
- id: workspace-session-access
  selector: '[data-testid="workspace-session-access"]'
  kind: display
  optional: true
- id: workspace-session-connect
  selector: '[data-testid="workspace-session-connect"]'
  kind: interactive
  optional: true
- id: workspace-editor-recovery-error
  selector: '[data-testid="workspace-editor-recovery-error"]'
  kind: display
  optional: true
- id: workspace-open-browser
  selector: '[data-testid="workspace-open-browser"]'
  kind: interactive
  optional: true
- id: tab-multiexec-checkbox
  selector: '[data-testid="tab-multiexec-checkbox"]'
  kind: interactive
  optional: true
- id: multiexec-targets
  selector: '[data-testid="multiexec-targets"]'
  kind: interactive
  optional: true
- id: multiexec-target-menu
  selector: '[data-testid="multiexec-target-menu"]'
  kind: display
  optional: true
- id: multiexec-target-search
  selector: '[data-testid="multiexec-target-search"]'
  kind: interactive
  optional: true
- id: multiexec-target-checkbox
  selector: '[data-testid="multiexec-target-checkbox"]'
  kind: interactive
  optional: true
- id: multiexec-target-empty
  selector: '[data-testid="multiexec-target-empty"]'
  kind: display
  optional: true
- id: session-tab-categories
  selector: '[data-testid="session-tab-categories"]'
  kind: display
  optional: true
- id: session-tab-filter-all
  selector: '[data-testid="session-tab-filter-all"]'
  kind: interactive
  optional: true
- id: session-tab-filter-ssh
  selector: '[data-testid="session-tab-filter-ssh"]'
  kind: interactive
  optional: true
- id: session-tab-filter-database
  selector: '[data-testid="session-tab-filter-database"]'
  kind: interactive
  optional: true
- id: session-tab-filter-sftp
  selector: '[data-testid="session-tab-filter-sftp"]'
  kind: interactive
  optional: true
- id: session-tab-filter-remote
  selector: '[data-testid="session-tab-filter-remote"]'
  kind: interactive
  optional: true
- id: session-tab-filter-local
  selector: '[data-testid="session-tab-filter-local"]'
  kind: interactive
  optional: true
- id: session-tab-filter-other
  selector: '[data-testid="session-tab-filter-other"]'
  kind: interactive
  optional: true
- id: open-tabs-empty
  selector: '[data-testid="open-tabs-empty"]'
  kind: display
  optional: true
- id: workspace-dock-tab-terminal
  selector: '[data-testid="workspace-dock-tab-terminal"]'
  kind: interactive
  optional: true
- id: workspace-dock-tab-problems
  selector: '[data-testid="workspace-dock-tab-problems"]'
  kind: interactive
  optional: true
- id: workspace-dock-tab-run
  selector: '[data-testid="workspace-dock-tab-run"]'
  kind: interactive
  optional: true
- id: workspace-dock-tab-find
  selector: '[data-testid="workspace-dock-tab-find"]'
  kind: interactive
  optional: true
- id: workspace-dock-tab-bookmarks
  selector: '[data-testid="workspace-dock-tab-bookmarks"]'
  kind: interactive
  optional: true
- id: workspace-dock-tab-todo
  selector: '[data-testid="workspace-dock-tab-todo"]'
  kind: interactive
  optional: true
- id: workspace-dock-tab-services
  selector: '[data-testid="workspace-dock-tab-services"]'
  kind: interactive
  optional: true
- id: workspace-dock-tab-database
  selector: '[data-testid="workspace-dock-tab-database"]'
  kind: interactive
  optional: true
- id: workspace-fs-modal-browse
  selector: '[data-testid="workspace-fs-modal-browse"]'
  kind: interactive
- id: workspace-fs-modal-cancel
  selector: '[data-testid="workspace-fs-modal-cancel"]'
  kind: interactive
- id: workspace-fs-modal-error
  selector: '[data-testid="workspace-fs-modal-error"]'
  kind: display
  optional: true
- id: workspace-fs-modal-input
  selector: '[data-testid="workspace-fs-modal-input"]'
  kind: display
- id: workspace-git-panel
  selector: '[data-testid="workspace-git-panel"]'
  kind: display
- id: workspace-main-panel
  selector: '[data-testid="workspace-main-panel"]'
  kind: display
- id: workspace-open-session-menu
  selector: '[data-testid="workspace-open-session-menu"]'
  kind: display
- id: workspace-open-session-plus
  selector: '[data-testid="workspace-open-session-plus"]'
  kind: interactive
- id: workspace-plus-local-terminal
  selector: '[data-testid="workspace-plus-local-terminal"]'
  kind: interactive
- id: workspace-plus-open-session
  selector: '[data-testid="workspace-plus-open-session"]'
  kind: interactive
- id: workspace-repo-selector
  selector: '[data-testid="workspace-repo-selector"]'
  kind: interactive
- id: workspace-session-pane
  selector: '[data-testid="workspace-session-pane"]'
  kind: display
- id: workspace-session-picker-filter-db
  selector: '[data-testid="workspace-session-picker-filter-db"]'
  kind: interactive
- id: workspace-session-picker-filter-desktop
  selector: '[data-testid="workspace-session-picker-filter-desktop"]'
  kind: interactive
- id: workspace-session-picker-filter-sftp
  selector: '[data-testid="workspace-session-picker-filter-sftp"]'
  kind: interactive
- id: workspace-session-picker-filter-ssh
  selector: '[data-testid="workspace-session-picker-filter-ssh"]'
  kind: interactive
- id: workspace-session-picker-modal
  selector: '[data-testid="workspace-session-picker-modal"]'
  kind: display
- id: workspace-session-picker-pin
  selector: '[data-testid="workspace-session-picker-pin"]'
  kind: interactive
- id: workspace-session-picker-row
  selector: '[data-testid="workspace-session-picker-row"]'
  kind: display
- id: workspace-session-picker-search
  selector: '[data-testid="workspace-session-picker-search"]'
  kind: interactive
- id: workspace-sidebar-git-bar
  selector: '[data-testid="workspace-sidebar-git-bar"]'
  kind: display
- id: workspace-sidebar-panel
  selector: '[data-testid="workspace-sidebar-panel"]'
  kind: display
- id: workspace-switcher
  selector: '[data-testid="workspace-switcher"]'
  kind: display
- id: workspace-switcher-button
  selector: '[data-testid="workspace-switcher-button"]'
  kind: interactive
- id: workspace-switcher-menu
  selector: '[data-testid="workspace-switcher-menu"]'
  kind: display
- id: workspace-switcher-add-folder
  selector: '[data-testid="workspace-switcher-add-folder"]'
  kind: interactive
- id: workspace-switcher-removed-duplicate-add-folder
  selector: '[data-testid="workspace-switcher-menu-add-folder"]'
  kind: display
  optional: true  # negative regression probe: no duplicate folder menu
- id: workspace-sessions-panel
  selector: '[data-testid="workspace-sessions-panel"]'
  kind: display
  optional: true
- id: workspace-tab
  selector: '[data-testid="workspace-tab"]'
  kind: interactive
- id: workspace-plus-new-file
  selector: '[data-testid="workspace-plus-new-file"]'
  kind: interactive
- id: workspace-tab-strip
  selector: '[data-testid="workspace-tab-strip"]'
  kind: display
- id: workspace-tab-scroll-left
  selector: '[data-testid="workspace-tab-scroll-left"]'
  kind: interactive
  optional: true
- id: workspace-tab-scroll-right
  selector: '[data-testid="workspace-tab-scroll-right"]'
  kind: interactive
  optional: true
- id: workspace-tab-scroll-area
  selector: '[data-testid="workspace-tab-scroll-area"]'
  kind: display
- id: workspace-tab-drag-region
  selector: '[data-testid="workspace-tab-drag-region"]'
  kind: display
  optional: true
- id: workspace-tree-add-root
  selector: '[data-testid="workspace-tree-add-root"]'
  kind: interactive
- id: workspace-tree-copy-path
  selector: '[data-testid="workspace-tree-copy-path"]'
  kind: interactive
- id: workspace-tree-delete
  selector: '[data-testid="workspace-tree-delete"]'
  kind: interactive
- id: workspace-tree-file
  selector: '[data-testid="workspace-tree-file"]'
  kind: interactive
- id: workspace-tree-folder
  selector: '[data-testid="workspace-tree-folder"]'
  kind: interactive
- id: workspace-tree-new-file
  selector: '[data-testid="workspace-tree-new-file"]'
  kind: interactive
- id: workspace-tree-new-folder
  selector: '[data-testid="workspace-tree-new-folder"]'
  kind: interactive
- id: workspace-tree-remove-root
  selector: '[data-testid="workspace-tree-remove-root"]'
  kind: interactive
- id: workspace-tree-rename
  selector: '[data-testid="workspace-tree-rename"]'
  kind: interactive
- id: workspace-tree-root
  selector: '[data-testid="workspace-tree-root"]'
  kind: display
- id: workspace-session-picker-filter-all
  selector: '[data-testid="workspace-session-picker-filter-all"]'
  kind: interactive
- id: workspace-file-filter
  selector: '[data-testid="workspace-file-filter"]'
  kind: interactive
- id: workspace-linked-sessions
  selector: '[data-testid="workspace-linked-sessions"]'
  kind: display
- id: workspace-linked-sessions-toggle
  selector: '[data-testid="workspace-linked-sessions-toggle"]'
  kind: interactive
- id: workspace-link-session
  selector: '[data-testid="workspace-link-session"]'
  kind: interactive
- id: workspace-linked-session
  selector: '[data-testid="workspace-linked-session"]'
  kind: interactive
- id: workspace-editor-save
  selector: '[data-testid="workspace-editor-save"]'
  kind: interactive
- id: workspace-switcher-option-default-workspace
  selector: '[data-testid="workspace-switcher-option-default-workspace"]'
  kind: interactive
- id: workspace-switcher-option-second-workspace
  selector: '[data-testid="workspace-switcher-option-second-workspace"]'
  kind: interactive
- id: workspace-switcher-option-named
  selector: '[data-testid^="workspace-switcher-option-"]:has-text("QA other")'
  aliases:
  - '[data-testid^="workspace-switcher-option-"]:not([data-testid="workspace-switcher-option-default-workspace"])'
  kind: interactive
  optional: true       # custom workspace created by the case under test
- id: workspace-layout-split
  selector: '[data-testid="workspace-layout-split"]'
  kind: interactive
- id: workspace-toolbar-bottom-dock
  selector: '[data-testid="workspace-toolbar-bottom-dock"]'
  kind: interactive
- id: workspace-canvas-panes
  selector: '[data-testid="workspace-canvas-panes"]'
  kind: display
- id: workspace-canvas-pane
  selector: '[data-testid="workspace-canvas-pane"]'
  kind: display
- id: workspace-bottom-dock
  selector: '[data-testid="workspace-bottom-dock"]'
  kind: display
- id: workspace-dock-close
  selector: '[data-testid="workspace-dock-close"]'
  kind: interactive

- id: code-workspace-tree-view-list
  selector: '[data-testid="code-workspace-tree-view-list"]'
  kind: interactive
- id: code-workspace-tree-view-packages
  selector: '[data-testid="code-workspace-tree-view-packages"]'
  kind: interactive
- id: code-workspace-tree-menu-flatten-packages
  selector: '[data-testid="code-workspace-tree-menu-flatten-packages"]'
  kind: interactive
- id: code-workspace-list-columns
  selector: '[data-testid="code-workspace-list-columns"]'
  kind: display
- id: code-workspace-list-name
  selector: '[data-testid="code-workspace-list-name"]'
  kind: display
- id: code-workspace-file-list-order
  selector: '[data-tree-kind][data-path]'
  kind: display
  optional: true  # visible row sequence shared by tree and detailed list
- id: code-workspace-list-metadata
  selector: '[data-testid="code-workspace-list-metadata"]'
  kind: display
- id: code-workspace-list-size
  selector: '[data-testid="code-workspace-list-size"]'
  kind: display
- id: code-workspace-list-type
  selector: '[data-testid="code-workspace-list-type"]'
  kind: display
- id: code-workspace-list-modified
  selector: '[data-testid="code-workspace-list-modified"]'
  kind: display
- id: code-workspace-package-group
  selector: '[data-testid="code-workspace-package-group"]'
  kind: display
- id: code-workspace-tree-sort
  selector: '[data-testid="code-workspace-tree-sort"]'
  kind: interactive
- id: code-workspace-list-sort-name
  selector: '[data-testid="code-workspace-list-sort-name"]'
  kind: interactive
- id: code-workspace-list-sort-size
  selector: '[data-testid="code-workspace-list-sort-size"]'
  kind: interactive
- id: code-workspace-list-sort-type
  selector: '[data-testid="code-workspace-list-sort-type"]'
  kind: interactive
- id: code-workspace-list-sort-modified
  selector: '[data-testid="code-workspace-list-sort-modified"]'
  kind: interactive
- id: code-workspace-tree-sort-name
  selector: '[data-testid="code-workspace-tree-sort-name"]'
  kind: interactive
- id: code-workspace-tree-sort-size
  selector: '[data-testid="code-workspace-tree-sort-size"]'
  kind: interactive
- id: code-workspace-tree-sort-type
  selector: '[data-testid="code-workspace-tree-sort-type"]'
  kind: interactive
- id: code-workspace-tree-sort-modified
  selector: '[data-testid="code-workspace-tree-sort-modified"]'
  kind: interactive
- id: code-workspace-tree-sort-ascending
  selector: '[data-testid="code-workspace-tree-sort-ascending"]'
  kind: interactive
- id: code-workspace-tree-sort-descending
  selector: '[data-testid="code-workspace-tree-sort-descending"]'
  kind: interactive
- id: code-workspace-tree-sort-folders-first
  selector: '[data-testid="code-workspace-tree-sort-folders-first"]'
  kind: interactive
- id: workspace-tabs-filter-trigger
  selector: '[data-testid="workspace-tabs-filter-trigger"]'
  kind: interactive
- id: workspace-tabs-filter-menu
  selector: '[data-testid="workspace-tabs-filter-menu"]'
  kind: display
- id: workspace-tabs-filter-search
  selector: '[data-testid="workspace-tabs-filter-search"]'
  kind: interactive
- id: workspace-tabs-filter-clear
  selector: '[data-testid="workspace-tabs-filter-clear"]'
  kind: interactive
- id: workspace-tabs-filter-row
  selector: '[data-testid="workspace-tabs-filter-row"]'
  aliases:
  - 'xpath=//button[@data-testid="workspace-tabs-filter-row"][contains(.,"qa-restore-mail")]'
  kind: interactive
- id: workspace-tabs-filter-empty
  selector: '[data-testid="workspace-tabs-filter-empty"]'
  kind: display
- id: workspace-tab-filter-chip
  selector: '[data-testid="workspace-tab-filter-chip"]'
  kind: interactive
- id: workspace-tab-filter-all
  selector: '[data-testid="workspace-tab-filter-all"]'
  kind: interactive
- id: workspace-tab-filter-files
  selector: '[data-testid="workspace-tab-filter-files"]'
  kind: interactive
- id: workspace-tab-filter-ssh
  selector: '[data-testid="workspace-tab-filter-ssh"]'
  kind: interactive
- id: workspace-tab-filter-database
  selector: '[data-testid="workspace-tab-filter-database"]'
  kind: interactive
- id: workspace-tab-filter-sftp
  selector: '[data-testid="workspace-tab-filter-sftp"]'
  kind: interactive
- id: workspace-tab-filter-remote
  selector: '[data-testid="workspace-tab-filter-remote"]'
  kind: interactive
- id: workspace-tab-filter-local
  selector: '[data-testid="workspace-tab-filter-local"]'
  kind: interactive
- id: workspace-tab-filter-other
  selector: '[data-testid="workspace-tab-filter-other"]'
  kind: interactive
- id: workspace-tab-categories
  selector: '[data-testid="workspace-tab-categories"]'
  kind: display
- id: workspace-git-clone-modal
  selector: '[data-testid="workspace-git-clone-modal"]'
  kind: display
- id: workspace-plus-clone-git
  selector: '[data-testid="workspace-plus-clone-git"]'
  kind: interactive
- id: workspace-switcher-clone-git
  selector: '[data-testid="workspace-switcher-clone-git"]'
  kind: interactive
  optional: true
- id: workspace-git-clone-url
  selector: '[data-testid="workspace-git-clone-url"]'
  kind: interactive
- id: workspace-git-clone-name
  selector: '[data-testid="workspace-git-clone-name"]'
  kind: interactive
- id: workspace-git-clone-location
  selector: '[data-testid="workspace-git-clone-location"]'
  kind: interactive
- id: workspace-git-clone-branch
  selector: '[data-testid="workspace-git-clone-branch"]'
  kind: interactive
- id: workspace-git-clone-branch-detect
  selector: '[data-testid="workspace-git-clone-branch-detect"]'
  kind: interactive
- id: workspace-git-clone-user-name
  selector: '[data-testid="workspace-git-clone-user-name"]'
  kind: interactive
- id: workspace-git-clone-user-email
  selector: '[data-testid="workspace-git-clone-user-email"]'
  kind: interactive
- id: workspace-git-clone-proxy-app
  selector: '[data-testid="workspace-git-clone-proxy-app"]'
  kind: interactive
- id: workspace-git-clone-proxy-custom
  selector: '[data-testid="workspace-git-clone-proxy-custom"]'
  kind: interactive
- id: workspace-git-clone-proxy-none
  selector: '[data-testid="workspace-git-clone-proxy-none"]'
  kind: interactive
- id: workspace-git-clone-http-proxy
  selector: '[data-testid="workspace-git-clone-http-proxy"]'
  kind: interactive
- id: workspace-git-clone-https-proxy
  selector: '[data-testid="workspace-git-clone-https-proxy"]'
  kind: interactive
- id: workspace-git-clone-destination
  selector: '[data-testid="workspace-git-clone-destination"]'
  kind: display
- id: workspace-git-clone-start
  selector: '[data-testid="workspace-git-clone-start"]'
  kind: interactive
- id: workspace-git-clone-close
  selector: '[data-testid="workspace-git-clone-close"]'
  kind: interactive
- id: workspace-git-clone-cancel
  selector: '[data-testid="workspace-git-clone-cancel"]'
  kind: interactive
- id: workspace-git-clone-retry
  selector: '[data-testid="workspace-git-clone-retry"]'
  kind: interactive
- id: workspace-git-clone-progress
  selector: '[data-testid="workspace-git-clone-progress"]'
  kind: display
- id: workspace-git-clone-phase
  selector: '[data-testid="workspace-git-clone-phase"]'
  kind: display
- id: workspace-git-clone-percent
  selector: '[data-testid="workspace-git-clone-percent"]'
  kind: display
- id: workspace-git-clone-success
  selector: '[data-testid="workspace-git-clone-success"]'
  kind: display
- id: workspace-git-clone-cancelled
  selector: '[data-testid="workspace-git-clone-cancelled"]'
  kind: display
-->

Workspaces 模式左栏提供工作区切换器（默认工作区不可删除）、多根文件树（新建文件/目录、添加/移除根目录）、工作区标签条与打开任意会话入口；画布内含编辑器、Git 面板与隔离会话。

工作区工具栏的左右分屏按标签顺序并排显示，网格从左到右逐行排列。点击已显示的文档只切换焦点。TC-WS-052 检查窗格坐标、焦点和草稿，TC-WS-053 检查关闭文件与编辑器独立分屏，TC-WS-054 检查重启后的顺序和保存结果（#991、#992）。

Issue #792 的生产 Project 树沿用 F25.1 的根/目录/文件行控件（不新增 QA hook/testid）：根由 `data-root-id`/`data-root-path`/`data-tree-kind=root` 标识，目录由 `data-root-id`/`data-path`/`data-tree-kind=dir` 标识，统一悬停 `data-drop-target=true`。TC-WS-087/088 同时 covers F25.1/F-WS-2，拒绝文件行与实际空白命中，并通过隔离 source/root1/root2 全量哈希与目录集断言证明不污染。两个用例都是合成事件入口；native 额外证明真实导入 IPC/磁盘的边界，不能宣称真实文件管理器/OS 拖拽手势已验证。

工作区 Git 克隆入口位于标签条 `+` 菜单、工作区切换器菜单和 Home 的 Clone 卡片；对话框支持仓库地址、工作区名、可编辑上层目录（默认 `~/taomni-workspaces`）、分支检测、user.name/user.email、http/https 代理三模式与 token/vault 提示。TC-WS-GIT-CLONE-01/02 覆盖 browser 默认值、进度、后台关闭、取消和重试；TC-WS-GIT-CLONE-03 在 native 验证真实 Git、分支、仓库本地配置与磁盘字节。

### 12.3 左侧主导航条底部工具与左下角 MFA 悬浮窗

<!-- feature
id: F-WS-3
status: done
area: main/workspace-platform
components: [ControlBar, Sidebar, PrimaryNavigationRail, WorkspaceSidebar, WorkspaceMainPanel, MfaFloatingWindow, AgentsPlatformView, GlobalCommandModal]
files:
  - src/components/tabbar/ControlBar.tsx
  - src/components/sidebar/PrimaryNavigationRail.tsx
  - src/components/sidebar/Sidebar.tsx
  - src/components/workspace/WorkspaceSidebar.tsx
  - src/components/workspace/WorkspaceMainPanel.tsx
  - src/components/workspace/WorkspaceGitPanel.tsx
  - src/components/workspace/WorkspaceSessionPickerModal.tsx
  - src/components/workspace/WorkspaceSessionPane.tsx
  - src/components/plugins/MfaSessionPane.tsx
  - src-tauri/plugins/mfa/renderer/MfaFloatingWindow.tsx
  - src/components/agents/AgentsPlatformView.tsx
  - src/components/search/GlobalCommandModal.tsx
  - src/stores/workspacePlatformStore.ts
  - src/stores/agentsStore.ts
  - src/stores/workspaceEditorStore.ts
  - src/stores/workspaceUiStore.ts
controls:
  - id: mfa-floating-account
    selector: '[data-testid="mfa-floating-account"]'
    kind: interactive
  - id: mfa-floating-close
    selector: '[data-testid="mfa-floating-close"]'
    kind: interactive
  - id: mfa-floating-drag-handle
    selector: '[data-testid="mfa-floating-drag-handle"]'
    kind: interactive
  - id: mfa-floating-entry
    selector: '[data-testid="mfa-floating-entry"]'
    kind: display
  - id: mfa-floating-expand-tab
    selector: '[data-testid="mfa-floating-expand-tab"]'
    kind: interactive
  - id: mfa-floating-locked
    selector: '[data-testid="mfa-floating-locked"]'
    kind: display
  - id: mfa-floating-pin
    selector: '[data-testid="mfa-floating-pin"]'
    kind: interactive
  - id: mfa-floating-code
    selector: '[data-testid="mfa-floating-code"]'
    kind: display
  - id: mfa-floating-search
    selector: '[data-testid="mfa-floating-search"]'
    kind: interactive
  - id: mfa-floating-window
    selector: '[data-testid="mfa-floating-window"]'
    kind: display
  - id: rail-bottom-tools
    selector: '[data-testid="rail-bottom-tools"]'
    kind: display
  - id: rail-chat-button
    selector: '[data-testid="rail-chat-button"]'
    kind: interactive
  - id: rail-mfa-button
    selector: '[data-testid="rail-mfa-button"]'
    kind: interactive
-->

左侧主导航条底部依次为 MFA → 截图 → 聊天 → 主题 → 语言 → 设置；点击 MFA 在左下角弹出可拖拽悬浮验证器，支持搜索、复制、置顶、Esc 关闭与展开全屏 MFA 页。

### 12.4 工作区内置 Git 面板与四路跳转

<!-- feature
id: F-WS-4
status: done
area: main/workspace-platform
components: [ControlBar, Sidebar, PrimaryNavigationRail, WorkspaceSidebar, WorkspaceMainPanel, MfaFloatingWindow, AgentsPlatformView, GlobalCommandModal]
files:
  - src/components/tabbar/ControlBar.tsx
  - src/components/sidebar/PrimaryNavigationRail.tsx
  - src/components/sidebar/Sidebar.tsx
  - src/components/workspace/WorkspaceSidebar.tsx
  - src/components/workspace/WorkspaceMainPanel.tsx
  - src/components/workspace/WorkspaceGitPanel.tsx
  - src/components/workspace/WorkspaceSessionPickerModal.tsx
  - src/components/workspace/WorkspaceSessionPane.tsx
  - src-tauri/plugins/mfa/renderer/MfaFloatingWindow.tsx
  - src/components/agents/AgentsPlatformView.tsx
  - src/components/search/GlobalCommandModal.tsx
  - src/stores/workspacePlatformStore.ts
  - src/stores/agentsStore.ts
  - src/stores/workspaceEditorStore.ts
  - src/stores/workspaceUiStore.ts
controls:
  - id: editor-open-git-diff
    selector: '[data-testid="editor-open-git-diff"]'
    kind: interactive
  - id: git-branches-tab
    selector: '[data-testid="git-branches-tab"]'
    kind: interactive
  - id: git-changes-tab
    selector: '[data-testid="git-changes-tab"]'
    aliases:
    - '[data-testid="terminal"] [data-testid="git-sidebar"] [data-testid="git-changes-tab"]'
    kind: interactive
  - id: git-changes-tree-toggle
    selector: '[data-testid="git-changes-tree-toggle"]'
    kind: interactive
    aliases: ['button[aria-label="Switch to flat list"]', 'button[aria-label="Switch to directory tree"]']
  - id: git-commit-amend
    selector: '[data-testid="git-commit-amend"]'
    kind: interactive
  - id: git-commit-and-push
    selector: '[data-testid="git-commit-and-push"]'
    kind: interactive
  - id: git-commit-button
    selector: '[data-testid="git-commit-button"]'
    kind: interactive
  - id: git-commit-message
    selector: '[data-testid="git-commit-message"]'
    kind: interactive
  - id: git-settings-tab
    selector: '[data-testid="git-settings-tab"]'
    kind: interactive
  - id: git-stash-tab
    selector: '[data-testid="git-stash-tab"]'
    kind: interactive
  - id: git-tags-tab
    selector: '[data-testid="git-tags-tab"]'
    kind: interactive
  - id: git-branches-view
    selector: '[data-testid="git-branches-view"]'
    kind: display
  - id: git-tags-view
    selector: '[data-testid="git-tags-view"]'
    kind: display
-->

工作区内置专用 Git 面板可通过主左栏 Git 按钮、左栏 Git 状态条、编辑器“在 Git 面板对比”与工作区 GIT 标签进入，保留 main 的 6 大子面板、Tree/Flat、Amend 与并排/统一 Diff。

工作区左侧工具条只保留主 Git 入口，移除编辑器提供的下方重复 Git 按钮及其 overflow 项。Changes 文件列表与 Log 的提交变更文件列表均支持 Copy Path、Copy Relative Path、Reveal in Explorer 和 Open in Terminal；路径按文件所属仓库计算，终端在文件所在目录启动并保留 Git 标签。浏览器对打开系统文件管理器显示明确限制；原生模式调用现有系统打开接口。

### 12.5 工作区打开全局任意会话与会话选择器

<!-- feature
id: F-WS-5
status: done
area: main/workspace-platform
components: [ControlBar, Sidebar, PrimaryNavigationRail, WorkspaceSidebar, WorkspaceMainPanel, MfaFloatingWindow, AgentsPlatformView, GlobalCommandModal]
files:
  - src/components/tabbar/ControlBar.tsx
  - src/components/sidebar/PrimaryNavigationRail.tsx
  - src/components/sidebar/Sidebar.tsx
  - src/components/workspace/WorkspaceSidebar.tsx
  - src/components/workspace/WorkspaceMainPanel.tsx
  - src/components/workspace/WorkspaceGitPanel.tsx
  - src/components/workspace/WorkspaceSessionPickerModal.tsx
  - src/components/workspace/WorkspaceSessionPane.tsx
  - src-tauri/plugins/mfa/renderer/MfaFloatingWindow.tsx
  - src/components/agents/AgentsPlatformView.tsx
  - src/components/search/GlobalCommandModal.tsx
  - src/stores/workspacePlatformStore.ts
  - src/stores/agentsStore.ts
  - src/stores/workspaceEditorStore.ts
  - src/stores/workspaceUiStore.ts
controls:
  - id: session-favorite
    selector: '[data-testid="session-favorite"]'
    kind: interactive
  - id: session-refresh
    selector: '[data-testid="session-refresh"]'
    kind: interactive
  - id: sessions-sidebar-panel
    selector: '[data-testid="sessions-sidebar-panel"]'
    kind: display
-->

工作区可通过 + 菜单、Ctrl/Cmd+Alt+O 选择器与左栏 Sessions 工具窗口打开任意全局会话，运行实例与 Sessions 模式完全隔离。

### 12.6 Agents Fleet Feed 编排工作台与全局 Ctrl+K 命令面板

<!-- feature
id: F-WS-6
status: done
area: main/workspace-platform
components:
- ControlBar
- Sidebar
- PrimaryNavigationRail
- WorkspaceSidebar
- WorkspaceMainPanel
- MfaFloatingWindow
- AgentsPlatformView
- GlobalCommandModal
files:
- src/components/tabbar/ControlBar.tsx
- src/components/sidebar/PrimaryNavigationRail.tsx
- src/components/sidebar/Sidebar.tsx
- src/components/workspace/WorkspaceSidebar.tsx
- src/components/workspace/WorkspaceMainPanel.tsx
- src/components/workspace/WorkspaceBottomDock.tsx
- src/components/workspace/useWorkspaceCodeHost.ts
- src/components/workspace/WorkspaceGitPanel.tsx
- src/components/workspace/WorkspaceSessionPickerModal.tsx
- src/components/workspace/WorkspaceSessionPane.tsx
- src-tauri/plugins/mfa/renderer/MfaFloatingWindow.tsx
- src/components/agents/AgentsPlatformView.tsx
- src/components/search/GlobalCommandModal.tsx
- src/stores/workspacePlatformStore.ts
- src/stores/workspaceEditorHostStore.ts
- src/stores/agentsStore.ts
- src/stores/workspaceEditorStore.ts
- src/stores/workspaceUiStore.ts
- src/components/agents/comingSoon.ts
- src/components/agents/FleetFeedList.tsx
- src/components/agents/FleetTaskDetail.tsx
- src/components/agents/FleetApproval.tsx
- src/components/agents/FleetDiffReview.tsx
- src/components/agents/FleetUsageView.tsx
- src/components/agents/FleetNewRunModal.tsx
- src/components/agents/FleetSettingsModal.tsx
- src/stores/orchestrationStore.ts
- src/stores/orchestrationPricing.test.ts
- src/lib/orchestration/ipc.ts
- src/components/sidebar/AgentsSidebar.tsx
- src/stubs/commands/orchestration.ts
- src/lib/i18n/locales/orchestration.ts
- src/lib/i18n/locales/orchestrationAutomation.ts
- src-tauri/src/commands/orchestration.rs
- src-tauri/src/orchestration/service.rs
- src-tauri/src/orchestration/service_execute.rs
- src-tauri/src/orchestration/command_authority.rs
- src-tauri/src/orchestration/r40_authorization_tests.rs
- src-tauri/src/orchestration/lifecycle_tests.rs
- src-tauri/src/orchestration/approval.rs
- src-tauri/src/orchestration/dispatch.rs
- src-tauri/src/orchestration/dispatch_recovery.rs
- src-tauri/src/orchestration/adapters.rs
- src-tauri/src/orchestration/fleet_search.rs
- src-tauri/src/orchestration/grant_lineage.rs
- src-tauri/src/orchestration/domain_replay.rs
- src-tauri/src/orchestration/store/mod.rs
- src/components/agents/FleetRunContext.tsx
- src/components/agents/FleetRunTools.tsx
- src/components/agents/FleetAutomationModal.tsx
- src/components/agents/FleetDocxRead.tsx
- src/components/agents/FleetTransfers.tsx
- src-tauri/src/orchestration/provider_guard.rs
- src-tauri/src/orchestration/supervisor_launch.rs
- src-tauri/src/orchestration/supervisor_exit.rs
- src-tauri/src/orchestration/supervisor_resident.rs
- src-tauri/src/orchestration/supervisor_actors.rs
- src-tauri/src/orchestration/provider_home.rs
- src-tauri/src/orchestration/provider_private.rs
- src-tauri/src/orchestration/actor_process.rs
- src-tauri/src/orchestration/linux_sandbox.rs
- src-tauri/src/orchestration/actor_event_cursor.rs
- src-tauri/src/orchestration/acp_permission_options.rs
- src-tauri/src/orchestration/usage_scan_io.rs
- src-tauri/src/orchestration/usage_scan_jobs.rs
- src-tauri/src/orchestration/usage_scanner.rs
- src-tauri/src/orchestration/usage_reconcile.rs
- src-tauri/src/orchestration/usage_ledger.rs
- src-tauri/src/orchestration/pricing_table.rs
- src-tauri/src/orchestration/usage_pricing_cmd.rs
- src-tauri/src/orchestration/usage_pricing_cmd_tests.rs
- src-tauri/src/proxy/route_revision.rs
- src-tauri/src/orchestration/usage_pricing_tests.rs
- src-tauri/src/orchestration/supervisor_events.rs
- src-tauri/src/orchestration/session_grants.rs
- src-tauri/src/orchestration/budget_scope.rs
- src-tauri/src/orchestration/budget_store.rs
- src-tauri/src/orchestration/budget_reconcile.rs
- src-tauri/src/orchestration/budget_cycles.rs
- src-tauri/src/orchestration/budget_actor_recovery.rs
- src-tauri/src/orchestration/diff_review.rs
- src-tauri/src/orchestration/revision_budget.rs
- src-tauri/src/orchestration/delegate_mcp.rs
- src-tauri/src/orchestration/automation_loop.rs
- src-tauri/src/orchestration/automation_rt.rs
- src-tauri/src/orchestration/automation_budget.rs
- src-tauri/src/orchestration/automation_management.rs
- src-tauri/src/orchestration/webhook_delivery.rs
- src-tauri/src/orchestration/run_budget.rs
- src-tauri/src/orchestration/pr_delivery.rs
- src-tauri/src/orchestration/pr_remote.rs
- src-tauri/src/orchestration/pr_revision.rs
- src-tauri/src/orchestration/mobile_handover.rs
- src/components/agents/FleetAgentCapabilities.tsx
- src-tauri/src/orchestration/live_reads.rs
- src-tauri/src/orchestration/pr_poll.rs
- src-tauri/src/orchestration/preview_server.rs
- src-tauri/src/orchestration/dispatch_ext.rs
- src-tauri/src/orchestration/dispatch_cmd.rs
- src-tauri/src/orchestration/domain_dispatch.rs
- src-tauri/src/orchestration/git_branch_read.rs
- src-tauri/src/orchestration/file_stat.rs
- src-tauri/src/orchestration/file_stat_tests.rs
- src/components/agents/FleetFileStat.tsx
- src/components/agents/__tests__/FleetFileStat.test.tsx
- src-tauri/src/orchestration/sqlite_readonly.rs
- src-tauri/src/orchestration/sqlite_object_projection.rs
- src-tauri/src/orchestration/sqlite_object_service.rs
- src-tauri/src/orchestration/db_qualification_probes.rs
- src-tauri/src/orchestration/domain_dispatch_p2.rs
- src-tauri/src/orchestration/domain_p2.rs
- src-tauri/src/orchestration/domain_auth.rs
- src-tauri/src/orchestration/backup_domain.rs
- src-tauri/src/orchestration/store/backup.rs
- src-tauri/src/orchestration/local_document.rs
- src-tauri/src/orchestration/docx_projection.rs
- src-tauri/src/orchestration/docx_read.rs
- src-tauri/src/viewer/paths.rs
- src-tauri/src/orchestration/local_archive.rs
- src-tauri/src/orchestration/domain_download.rs
- src-tauri/src/orchestration/plugin_bridge.rs
- src-tauri/src/orchestration/store/upgrade.rs
- src/components/tao/home/DockRow.tsx
- src-tauri/src/orchestration/local.rs
- src-tauri/src/orchestration/plans.rs
- src-tauri/src/orchestration/admission.rs
- src-tauri/src/orchestration/listener.rs
- src-tauri/src/orchestration/listener_win.rs
- src-tauri/src/orchestration/writer_lease.rs
- src-tauri/crates/taomni-cli/src/transport_identity.rs
- src-tauri/crates/taomni-cli/src/main.rs
- src-tauri/crates/taomni-cli/Cargo.toml
- src-tauri/crates/taomni-profile-locks/src/windows_identity.rs
- src-tauri/crates/taomni-profile-locks/src/windows_private_files.rs
- src-tauri/crates/taomni-profile-locks/src/windows_private_files_tests.rs
- src-tauri/crates/taomni-profile-locks/src/lib.rs
- src/layouts/main/MainLayoutView.tsx
- src-tauri/src/orchestration/gates.rs
- src-tauri/src/orchestration/mailbox.rs
- src-tauri/src/orchestration/effects.rs
- src-tauri/src/orchestration/store/schema.rs
- src-tauri/src/orchestration/usage.rs
- src/components/agents/usageTokens.ts
- src/components/agents/FleetP3ControlsSection.tsx
- src/components/agents/FleetP3SshPanel.tsx
- src/components/agents/FleetP3ImPanel.tsx
- src/components/agents/FleetP3McpPanel.tsx
- src/stubs/commands/orchestrationP3.ts
- src-tauri/src/orchestration/authority.rs
- src-tauri/src/orchestration/supervisor_context.rs
- src-tauri/src/orchestration/p3_ssh_env.rs
- src-tauri/src/orchestration/p3_ssh_transport.rs
- src-tauri/src/orchestration/p3_im_bridge.rs
- src-tauri/src/orchestration/p3_external_mcp.rs
- src-tauri/src/orchestration/p3_external_mcp_rpc.rs
controls:
- id: global-search-input
  selector: '[data-testid="global-search-input"]'
  kind: interactive
- id: global-search-modal
  selector: '[data-testid="global-search-modal"]'
  kind: display
- id: global-search-result
  selector: '[data-testid="global-search-result"]'
  kind: display
- id: menu-export-sessions
  selector: '[data-testid="menu-export-sessions"]'
  kind: display
- id: open-tabs-filter
  selector: '[data-testid="open-tabs-filter"]'
  kind: interactive
- id: agents-platform-view
  selector: '[data-testid="agents-platform-view"]'
  kind: display
- id: agents-dispatch-open
  selector: '[data-testid="agents-dispatch-open"]'
  kind: interactive
- id: fleet-automation-open
  selector: '[data-testid="fleet-automation-open"]'
  kind: interactive
- id: fleet-automation-modal
  selector: '[data-testid="fleet-automation-modal"]'
  kind: display
- id: fleet-automation-select
  selector: '[data-testid="fleet-automation-select"]'
  kind: interactive
- id: fleet-automation-toggle
  selector: '[data-testid="fleet-automation-toggle"]'
  kind: interactive
- id: fleet-automation-confirm-no-credential
  selector: '[data-testid="fleet-automation-confirm-no-credential"]'
  kind: interactive
- id: fleet-automation-budget
  selector: '[data-testid="fleet-automation-budget"]'
  kind: display
- id: fleet-automation-budget-read
  selector: '[data-testid="fleet-automation-budget-read"]'
  kind: interactive
- id: fleet-automation-reset-date
  selector: '[data-testid="fleet-automation-reset-date"]'
  kind: interactive
  optional: true
- id: fleet-automation-limit
  selector: '[data-testid="fleet-automation-limit"]'
  kind: interactive
- id: fleet-automation-budget-save
  selector: '[data-testid="fleet-automation-budget-save"]'
  kind: interactive
- id: fleet-automation-close
  selector: '[data-testid="fleet-automation-close"]'
  kind: interactive
- id: fleet-catalog-check
  selector: '[data-testid="fleet-catalog-check"]'
  kind: interactive
- id: fleet-catalog
  selector: '[data-testid="fleet-catalog"]'
  kind: display
- id: fleet-container-check
  selector: '[data-testid="fleet-container-check"]'
  kind: display
- id: fleet-new-run-scope
  selector: '[data-testid="fleet-new-run-scope"]'
  kind: interactive
- id: fleet-request-redis-version
  selector: '[data-testid="fleet-request-redis-version"]'
  kind: interactive
- id: fleet-approve-redis-version
  selector: '[data-testid="fleet-approve-redis-version"]'
  kind: interactive
- id: fleet-request-sqlite-description
  selector: '[data-testid="fleet-request-sqlite-description"]'
  kind: interactive
- id: fleet-approve-sqlite-description
  selector: '[data-testid="fleet-approve-sqlite-description"]'
  kind: interactive
- id: fleet-plan-grant
  selector: '[data-testid="fleet-plan-grant"]'
  kind: interactive
- id: fleet-run-tools
  selector: '[data-testid="fleet-run-tools"]'
  kind: interactive
- id: fleet-branches
  selector: '[data-testid="fleet-branches"]'
  kind: display
  optional: true
- id: fleet-branches-read
  selector: '[data-testid="fleet-branches-read"]'
  kind: interactive
  optional: true
- id: fleet-branches-next
  selector: '[data-testid="fleet-branches-next"]'
  kind: interactive
  optional: true
- id: fleet-branches-clear
  selector: '[data-testid="fleet-branches-clear"]'
  kind: interactive
  optional: true
- id: fleet-branches-count
  selector: '[data-testid="fleet-branches-count"]'
  kind: display
  optional: true
- id: fleet-branches-error
  selector: '[data-testid="fleet-branches-error"]'
  kind: display
  optional: true
- id: fleet-branches-list
  selector: '[data-testid="fleet-branches-list"]'
  kind: display
  optional: true
- id: fleet-branch-read
  selector: '[data-testid="fleet-branch-read"]'
  kind: interactive
- id: fleet-request-docx-read
  selector: '[data-testid="fleet-request-docx-read"]'
  kind: interactive
- id: fleet-approve-docx-read
  selector: '[data-testid="fleet-approve-docx-read"]'
  kind: interactive
- id: fleet-docx-path
  selector: '[data-testid="fleet-docx-path"]'
  kind: interactive
- id: fleet-docx-read
  selector: '[data-testid="fleet-docx-read"]'
  kind: interactive
- id: fleet-docx-error
  selector: '[data-testid="fleet-docx-error"]'
  kind: display
- id: fleet-docx-result
  selector: '[data-testid="fleet-docx-result"]'
  kind: display
- id: fleet-request-branches
  selector: '[data-testid="fleet-request-branches"]'
  kind: interactive
  optional: true
- id: fleet-request-directory
  selector: '[data-testid="fleet-request-directory"]'
  kind: interactive
  optional: true
- id: fleet-request-file-stat
  selector: '[data-testid="fleet-request-file-stat"]'
  kind: interactive
- id: fleet-approve-branches
  selector: '[data-testid="fleet-approve-branches"]'
  kind: interactive
  optional: true
- id: fleet-approve-directory
  selector: '[data-testid="fleet-approve-directory"]'
  kind: interactive
  optional: true
- id: fleet-approve-file-stat
  selector: '[data-testid="fleet-approve-file-stat"]'
  kind: interactive
- id: fleet-directory-path
  selector: '[data-testid="fleet-directory-path"]'
  kind: interactive
  optional: true
- id: fleet-directory-read
  selector: '[data-testid="fleet-directory-read"]'
  kind: interactive
  optional: true
- id: fleet-directory-clear
  selector: '[data-testid="fleet-directory-clear"]'
  kind: interactive
  optional: true
- id: fleet-directory-previous
  selector: '[data-testid="fleet-directory-previous"]'
  kind: interactive
  optional: true
- id: fleet-directory-next
  selector: '[data-testid="fleet-directory-next"]'
  kind: interactive
  optional: true
- id: fleet-directory-rows
  selector: '[data-testid="fleet-directory-rows"]'
  kind: display
  optional: true
- id: fleet-directory-summary
  selector: '[data-testid="fleet-directory-summary"]'
  kind: display
  optional: true
- id: fleet-directory-error
  selector: '[data-testid="fleet-directory-error"]'
  kind: display
  optional: true
- id: fleet-file-stat-path
  selector: '[data-testid="fleet-file-stat-path"]'
  kind: interactive
- id: fleet-file-stat-read
  selector: '[data-testid="fleet-file-stat-read"]'
  kind: interactive
- id: fleet-file-stat-error
  selector: '[data-testid="fleet-file-stat-error"]'
  kind: display
- id: fleet-file-stat-result
  selector: '[data-testid="fleet-file-stat-result"]'
  kind: display
- id: fleet-tools-modal
  selector: '[data-testid="fleet-tools-modal"]'
  kind: display
- id: fleet-transfer
  selector: '[data-testid="fleet-transfer"]'
  kind: display
- id: fleet-transfer-accept
  selector: '[data-testid="fleet-transfer-accept"]'
  kind: interactive
- id: fleet-transfer-reject
  selector: '[data-testid="fleet-transfer-reject"]'
  kind: interactive
- id: fleet-transfer-device
  selector: '[data-testid="fleet-transfer-device"]'
  kind: interactive
- id: fleet-transfer-offer
  selector: '[data-testid="fleet-transfer-offer"]'
  kind: interactive
- id: fleet-turn-limit
  selector: '[data-testid="fleet-turn-limit"]'
  kind: interactive
- id: fleet-turn-mode
  selector: '[data-testid="fleet-turn-mode"]'
  kind: interactive
- id: fleet-grant-version
  selector: '[data-testid="fleet-grant-version"]'
  kind: interactive
- id: fleet-grant-session
  selector: '[data-testid="fleet-grant-session"]'
  kind: interactive
- id: fleet-grant-status
  selector: '[data-testid="fleet-grant-status"]'
  kind: display
- id: fleet-delivery
  selector: '[data-testid="fleet-delivery"]'
  kind: interactive
- id: fleet-delivery-title
  selector: '[data-testid="fleet-delivery-title"]'
  kind: interactive
- id: fleet-review-commit
  selector: '[data-testid="fleet-review-commit"]'
  kind: interactive
- id: fleet-review-push
  selector: '[data-testid="fleet-review-push"]'
  kind: interactive
- id: fleet-review-pr
  selector: '[data-testid="fleet-review-pr"]'
  kind: interactive
- id: fleet-delivery-preview
  selector: '[data-testid="fleet-delivery-preview"]'
  kind: display
- id: fleet-delivery-approve
  selector: '[data-testid="fleet-delivery-approve"]'
  kind: interactive
- id: fleet-delivery-discard
  selector: '[data-testid="fleet-delivery-discard"]'
  kind: interactive
- id: fleet-limit
  selector: '[data-testid="fleet-limit"]'
  kind: interactive
- id: fleet-budget-target
  selector: '[data-testid="fleet-budget-target"]'
  kind: interactive
  optional: true
- id: fleet-composite-policy
  selector: '[data-testid="fleet-composite-policy"]'
  kind: interactive
  optional: true
- id: fleet-composite-prev
  selector: '[data-testid="fleet-composite-prev"]'
  kind: interactive
  optional: true
- id: fleet-composite-next
  selector: '[data-testid="fleet-composite-next"]'
  kind: interactive
  optional: true
- id: fleet-composite-retry
  selector: '[data-testid="fleet-composite-retry"]'
  kind: interactive
  optional: true
- id: fleet-composite-selected
  selector: '[data-testid="fleet-composite-selected"]'
  kind: display
  optional: true
- id: fleet-budget-set
  selector: '[data-testid="fleet-budget-set"]'
  kind: interactive
- id: fleet-budget-read
  selector: '[data-testid="fleet-budget-read"]'
  kind: interactive
- id: fleet-period-turns
  selector: '[data-testid="fleet-period-turns"]'
  kind: display
  optional: true
- id: fleet-automation-renew-confirm
  selector: '[data-testid="fleet-automation-renew-confirm"]'
  kind: interactive
  optional: true
- id: fleet-automation-renew
  selector: '[data-testid="fleet-automation-renew"]'
  kind: interactive
  optional: true
- id: fleet-windows-read
  selector: '[data-testid="fleet-windows-read"]'
  kind: interactive
  optional: true
- id: fleet-windows-dismiss
  selector: '[data-testid="fleet-windows-dismiss"]'
  kind: interactive
  optional: true
- id: fleet-windows-start
  selector: '[data-testid="fleet-windows-start"]'
  kind: interactive
  optional: true
- id: fleet-windows-progress
  selector: '[data-testid="fleet-windows-progress"]'
  kind: display
  optional: true
- id: fleet-windows-stopped
  selector: '[data-testid="fleet-windows-stopped"]'
  kind: display
  optional: true
- id: fleet-windows-error
  selector: '[data-testid="fleet-windows-error"]'
  kind: display
  optional: true
- id: fleet-windows-absent
  selector: '[data-testid="fleet-windows-absent"]'
  kind: display
  optional: true
- id: fleet-windows-limit
  selector: '[data-testid="fleet-windows-limit"]'
  kind: display
  optional: true
- id: fleet-windows-result
  selector: '[data-testid="fleet-windows-result"]'
  kind: display
  optional: true
- id: fleet-account-runs-scope
  selector: '[data-testid="fleet-account-runs-scope"]'
  kind: display
  optional: true
- id: fleet-account-runs
  selector: '[data-testid="fleet-account-runs"]'
  kind: display
  optional: true
- id: fleet-account-runs-consent
  selector: '[data-testid="fleet-account-runs-consent"]'
  kind: interactive
  optional: true
- id: fleet-account-run-1
  selector: '[data-testid="fleet-account-run-1"]'
  kind: interactive
  optional: true
- id: fleet-account-run-2
  selector: '[data-testid="fleet-account-run-2"]'
  kind: interactive
  optional: true
- id: fleet-account-run-3
  selector: '[data-testid="fleet-account-run-3"]'
  kind: interactive
  optional: true
- id: fleet-account-run-4
  selector: '[data-testid="fleet-account-run-4"]'
  kind: interactive
  optional: true
- id: fleet-account-run-5
  selector: '[data-testid="fleet-account-run-5"]'
  kind: interactive
  optional: true
- id: fleet-account-run-6
  selector: '[data-testid="fleet-account-run-6"]'
  kind: interactive
  optional: true
- id: fleet-account-run-7
  selector: '[data-testid="fleet-account-run-7"]'
  kind: interactive
  optional: true
- id: fleet-account-run-8
  selector: '[data-testid="fleet-account-run-8"]'
  kind: interactive
  optional: true
- id: fleet-account-run-9
  selector: '[data-testid="fleet-account-run-9"]'
  kind: interactive
  optional: true
- id: fleet-account-run-10
  selector: '[data-testid="fleet-account-run-10"]'
  kind: interactive
  optional: true
- id: fleet-account-run-11
  selector: '[data-testid="fleet-account-run-11"]'
  kind: interactive
  optional: true
- id: fleet-account-run-12
  selector: '[data-testid="fleet-account-run-12"]'
  kind: interactive
  optional: true
- id: fleet-account-run-13
  selector: '[data-testid="fleet-account-run-13"]'
  kind: interactive
  optional: true
- id: fleet-account-run-14
  selector: '[data-testid="fleet-account-run-14"]'
  kind: interactive
  optional: true
- id: fleet-account-run-15
  selector: '[data-testid="fleet-account-run-15"]'
  kind: interactive
  optional: true
- id: fleet-account-run-16
  selector: '[data-testid="fleet-account-run-16"]'
  kind: interactive
  optional: true
- id: fleet-account-period-scope
  selector: '[data-testid="fleet-account-period-scope"]'
  kind: display
  optional: true
- id: fleet-local-period-check
  selector: '[data-testid="fleet-local-period-check"]'
  kind: interactive
  optional: true
- id: fleet-local-period-dismiss
  selector: '[data-testid="fleet-local-period-dismiss"]'
  kind: interactive
  optional: true
- id: fleet-local-period-continue
  selector: '[data-testid="fleet-local-period-continue"]'
  kind: interactive
  optional: true
- id: fleet-local-period-account
  selector: '[data-testid^="fleet-local-period-account-"]'
  kind: interactive
  optional: true
  aliases:
  - '[data-testid="fleet-local-period-account-1"]'
  - '[data-testid="fleet-local-period-account-2"]'
- id: fleet-local-period-carry
  selector: '[data-testid="fleet-local-period-carry"]'
  kind: interactive
  optional: true
- id: fleet-local-period-offer
  selector: '[data-testid="fleet-local-period-offer"]'
  kind: display
  optional: true
- id: fleet-local-period-stale
  selector: '[data-testid="fleet-local-period-stale"]'
  kind: display
  optional: true
- id: fleet-local-period-error
  selector: '[data-testid="fleet-local-period-error"]'
  kind: display
  optional: true
- id: fleet-local-period-progress
  selector: '[data-testid="fleet-local-period-progress"]'
  kind: display
  optional: true
- id: fleet-period-lookup
  selector: '[data-testid="fleet-period-lookup"]'
  kind: interactive
  optional: true
- id: fleet-period-accounts
  selector: '[data-testid="fleet-period-accounts"]'
  kind: display
  optional: true
- id: fleet-period-trigger
  selector: '[data-testid="fleet-period-trigger"]'
  kind: display
  optional: true
- id: fleet-period-continue
  selector: '[data-testid="fleet-period-continue"]'
  kind: interactive
  optional: true
- id: fleet-period-limit
  selector: '[data-testid="fleet-period-limit"]'
  kind: display
  optional: true
- id: fleet-period-progress
  selector: '[data-testid="fleet-period-progress"]'
  kind: display
  optional: true
- id: fleet-period-stop
  selector: '[data-testid="fleet-period-stop"]'
  kind: interactive
  optional: true
- id: fleet-period-stopped
  selector: '[data-testid="fleet-period-stopped"]'
  kind: display
  optional: true
- id: fleet-period-source-lookup
  selector: '[data-testid="fleet-period-source-lookup"]'
  kind: interactive
  optional: true
- id: fleet-period-sources
  selector: '[data-testid="fleet-period-sources"]'
  kind: display
  optional: true
- id: fleet-period-source-row
  selector: '[data-testid^="fleet-period-source-row-"]'
  kind: interactive
  optional: true
  aliases:
  - '[data-testid="fleet-period-source-row-1"]'
  - '[data-testid="fleet-period-source-row-2"]'
- id: fleet-period-source-count
  selector: '[data-testid="fleet-period-source-count"]'
  kind: display
  optional: true
- id: fleet-period-source-dismiss
  selector: '[data-testid="fleet-period-source-dismiss"]'
  kind: interactive
  optional: true
- id: fleet-period-offer
  selector: '[data-testid="fleet-period-offer"]'
  kind: display
  optional: true
- id: fleet-period-none
  selector: '[data-testid="fleet-period-none"]'
  kind: display
  optional: true
- id: fleet-period-error
  selector: '[data-testid="fleet-period-error"]'
  kind: display
  optional: true
- id: fleet-period-select
  selector: '[data-testid="fleet-period-select"]'
  kind: interactive
  optional: true
- id: fleet-budget-reset-date
  selector: '[data-testid="fleet-budget-reset-date"]'
  kind: interactive
  optional: true # main desktop Run Tools for an active Run
- id: fleet-budget-hold-review
  selector: '[data-testid="fleet-budget-hold-review"]'
  kind: display
  optional: true
- id: fleet-budget-renew-confirm
  selector: '[data-testid="fleet-budget-renew-confirm"]'
  kind: interactive
  optional: true # exact expired period; mounted FleetBudgetCycles verifies consent
- id: fleet-budget-renew
  selector: '[data-testid="fleet-budget-renew"]'
  kind: interactive
  optional: true # exact expired period; positive renewal requires a Core receipt
- id: fleet-budget-renew-status
  selector: '[data-testid="fleet-budget-renew-status"]'
  kind: display
  optional: true # expired period blocked/ready reason
- id: fleet-budget-live-warning
  selector: '[data-testid="fleet-budget-live-warning"]'
  kind: display
  optional: true # current-generation Core event in the main window
- id: fleet-budget-warning
  selector: '[data-testid="fleet-budget-warning"]'
  kind: display
  optional: true # current period reached 80 percent
- id: fleet-budget-history-remainder
  selector: '[data-testid="fleet-budget-history-remainder"]'
  kind: display
  optional: true
- id: fleet-budget-history-older
  selector: '[data-testid="fleet-budget-history-older"]'
  kind: interactive
  optional: true
- id: fleet-budget-history-latest
  selector: '[data-testid="fleet-budget-history-latest"]'
  kind: interactive
  optional: true
- id: fleet-index-open
  selector: '[data-testid="fleet-index-open"]'
  kind: interactive
  optional: true
- id: fleet-index-source
  selector: '[data-testid="fleet-index-source"]'
  kind: interactive
  optional: true
- id: fleet-index-build
  selector: '[data-testid="fleet-index-build"]'
  kind: interactive
  optional: true
- id: fleet-index-resume
  selector: '[data-testid="fleet-index-resume"]'
  kind: interactive
  optional: true
- id: fleet-index-pause
  selector: '[data-testid="fleet-index-pause"]'
  kind: interactive
  optional: true
- id: fleet-index-forget
  selector: '[data-testid="fleet-index-forget"]'
  kind: interactive
  optional: true
- id: fleet-index-select-objective
  selector: '[data-testid="fleet-index-select-objective"]'
  kind: interactive
  optional: true
- id: fleet-index-select-tasks
  selector: '[data-testid="fleet-index-select-tasks"]'
  kind: interactive
  optional: true
- id: fleet-index-select-events
  selector: '[data-testid="fleet-index-select-events"]'
  kind: interactive
  optional: true
- id: fleet-index-select-sessions
  selector: '[data-testid="fleet-index-select-sessions"]'
  kind: interactive
  optional: true
- id: fleet-index-query
  selector: '[data-testid="fleet-index-query"]'
  kind: interactive
  optional: true
- id: fleet-index-submit
  selector: '[data-testid="fleet-index-submit"]'
  kind: interactive
  optional: true
- id: fleet-index-status
  selector: '[data-testid="fleet-index-status"]'
  kind: display
  optional: true
- id: fleet-index-results
  selector: '[data-testid="fleet-index-results"]'
  kind: display
  optional: true
- id: fleet-index-error
  selector: '[data-testid="fleet-index-error"]'
  kind: display
  optional: true
- id: fleet-budget-closed-toggle
  selector: '[data-testid="fleet-budget-closed-toggle"]'
  kind: interactive
  optional: true # available only after reading a verified closed period
- id: fleet-budget-closed
  selector: '[data-testid="fleet-budget-closed"]'
  kind: display
  optional: true # historical amounts at the time of closing
- id: fleet-budget-history
  selector: '[data-testid="fleet-budget-history"]'
  kind: display
  optional: true # complete authoritative period status
- id: fleet-budget-late-carry
  selector: '[data-testid="fleet-budget-late-carry"]'
  kind: display
  optional: true # complete authoritative period status
- id: fleet-cron-schedule
  selector: '[data-testid="fleet-cron-schedule"]'
  kind: interactive
  optional: true
- id: fleet-cron-start
  selector: '[data-testid="fleet-cron-start"]'
  kind: interactive
  optional: true
- id: fleet-tools-result
  selector: '[data-testid="fleet-tools-result"]'
  kind: display
- id: fleet-tools-error
  selector: '[data-testid="fleet-tools-error"]'
  kind: display
  optional: true # only on refused or malformed Run Tools responses
- id: fleet-tools-close
  selector: '[data-testid="fleet-tools-close"]'
  kind: interactive
- id: fleet-checkpoint-dismiss
  selector: '[data-testid="fleet-checkpoint-dismiss"]'
  kind: interactive
  optional: true
- id: fleet-checkpoint-replace
  selector: '[data-testid="fleet-checkpoint-replace"]'
  kind: interactive
  optional: true
- id: fleet-checkpoint-consent
  selector: '[data-testid="fleet-checkpoint-consent"]'
  kind: interactive
  optional: true
- id: fleet-checkpoint-quota
  selector: '[data-testid="fleet-checkpoint-quota"]'
  kind: display
  optional: true
- id: fleet-capture
  selector: '[data-testid="fleet-capture"]'
  kind: interactive
- id: fleet-restore
  selector: '[data-testid="fleet-restore"]'
  kind: interactive
- id: fleet-pr-repository
  selector: '[data-testid="fleet-pr-repository"]'
  kind: interactive
  optional: true
- id: fleet-pr-number
  selector: '[data-testid="fleet-pr-number"]'
  kind: interactive
  optional: true
- id: fleet-pr-read
  selector: '[data-testid="fleet-pr-read"]'
  kind: interactive
  optional: true
- id: fleet-pr-next
  selector: '[data-testid="fleet-pr-next"]'
  kind: interactive
  optional: true
- id: fleet-pr-clear
  selector: '[data-testid="fleet-pr-clear"]'
  kind: interactive
  optional: true
- id: fleet-pr-feedback-review
  selector: '[data-testid="fleet-pr-feedback-review"]'
  kind: interactive
  optional: true
- id: fleet-pr-reviews-open
  selector: '[data-testid="fleet-pr-reviews-open"]'
  kind: interactive
  optional: true
- id: fleet-pr-discussion-open
  selector: '[data-testid="fleet-pr-discussion-open"]'
  kind: interactive
  optional: true
- id: fleet-pr-inline-open
  selector: '[data-testid="fleet-pr-inline-open"]'
  kind: interactive
  optional: true
- id: fleet-pr-feedback-next
  selector: '[data-testid="fleet-pr-feedback-next"]'
  kind: interactive
  optional: true
- id: fleet-pr-feedback
  selector: '[data-testid="fleet-pr-feedback"]'
  kind: display
  optional: true
- id: fleet-pr-feedback-consent
  selector: '[data-testid="fleet-pr-feedback-consent"]'
  kind: display
  optional: true
- id: fleet-pr-feedback-range
  selector: '[data-testid="fleet-pr-feedback-range"]'
  kind: display
  optional: true
- id: fleet-pr-feedback-list
  selector: '[data-testid="fleet-pr-feedback-list"]'
  kind: display
  optional: true
- id: fleet-job-log
  selector: '[data-testid="fleet-job-log"]'
  kind: display
  optional: true
- id: fleet-job-log-select
  selector: '[data-testid="fleet-job-log-select"]'
  kind: interactive
  optional: true
- id: fleet-job-log-review
  selector: '[data-testid="fleet-job-log-review"]'
  kind: interactive
  optional: true
- id: fleet-job-log-clear
  selector: '[data-testid="fleet-job-log-clear"]'
  kind: interactive
  optional: true
- id: fleet-job-log-result
  selector: '[data-testid="fleet-job-log-result"]'
  kind: display
  optional: true
- id: fleet-job-log-lines
  selector: '[data-testid="fleet-job-log-lines"]'
  kind: display
  optional: true
- id: fleet-job-log-dismissed
  selector: '[data-testid="fleet-job-log-dismissed"]'
  kind: display
  optional: true
- id: fleet-job-log-progress
  selector: '[data-testid="fleet-job-log-progress"]'
  kind: display
  optional: true
- id: fleet-pr-manual-review
  selector: '[data-testid="fleet-pr-manual-review"]'
  kind: interactive
  optional: true
- id: fleet-pr-manual-fetch
  selector: '[data-testid="fleet-pr-manual-fetch"]'
  kind: interactive
  optional: true
- id: fleet-pr-manual-stop
  selector: '[data-testid="fleet-pr-manual-stop"]'
  kind: interactive
  optional: true
- id: fleet-pr-route-app
  selector: '[data-testid="fleet-pr-route-app"]'
  kind: interactive
  optional: true
- id: fleet-pr-route-direct
  selector: '[data-testid="fleet-pr-route-direct"]'
  kind: interactive
  optional: true
- id: fleet-pr-route-manual
  selector: '[data-testid="fleet-pr-route-manual"]'
  kind: interactive
  optional: true
- id: fleet-pr-route-manual-url
  selector: '[data-testid="fleet-pr-route-manual-url"]'
  kind: interactive
  optional: true
- id: fleet-pr-manual
  selector: '[data-testid="fleet-pr-manual"]'
  kind: display
  optional: true
- id: fleet-pr-manual-target
  selector: '[data-testid="fleet-pr-manual-target"]'
  kind: display
  optional: true
- id: fleet-pr-manual-notice
  selector: '[data-testid="fleet-pr-manual-notice"]'
  kind: display
  optional: true
- id: fleet-pr-manual-progress
  selector: '[data-testid="fleet-pr-manual-progress"]'
  kind: display
  optional: true
- id: fleet-pr-route-error
  selector: '[data-testid="fleet-pr-route-error"]'
  kind: display
  optional: true
- id: fleet-pr-checks
  selector: '[data-testid="fleet-pr-checks"]'
  kind: display
  optional: true
- id: fleet-pr-status
  selector: '[data-testid="fleet-pr-status"]'
  kind: display
  optional: true
- id: fleet-pr-head
  selector: '[data-testid="fleet-pr-head"]'
  kind: display
  optional: true
- id: fleet-pr-range
  selector: '[data-testid="fleet-pr-range"]'
  kind: display
  optional: true
- id: fleet-pr-report
  selector: '[data-testid="fleet-pr-report"]'
  kind: display
  optional: true
- id: fleet-pr-reviews
  selector: '[data-testid="fleet-pr-reviews"]'
  kind: display
  optional: true
- id: fleet-pr-totals
  selector: '[data-testid="fleet-pr-totals"]'
  kind: display
  optional: true
- id: fleet-pr-list
  selector: '[data-testid="fleet-pr-list"]'
  kind: display
  optional: true
- id: fleet-pr-error
  selector: '[data-testid="fleet-pr-error"]'
  kind: display
  optional: true
- id: fleet-pr-repository-error
  selector: '[data-testid="fleet-pr-repository-error"]'
  kind: display
  optional: true
- id: fleet-pr-number-error
  selector: '[data-testid="fleet-pr-number-error"]'
  kind: display
  optional: true
- id: fleet-pr-preview
  selector: '[data-testid="fleet-pr-preview"]'
  kind: interactive
- id: fleet-race-models
  selector: '[data-testid="fleet-race-models"]'
  kind: interactive
- id: fleet-race-create
  selector: '[data-testid="fleet-race-create"]'
  kind: interactive
- id: fleet-runtime-health
  selector: '[data-testid="fleet-runtime-health"]'
  kind: display
- id: fleet-tab-feed
  selector: '[data-testid="fleet-tab-feed"]'
  kind: interactive
- id: fleet-tab-usage
  selector: '[data-testid="fleet-tab-usage"]'
  kind: interactive
- id: fleet-feed-list
  selector: '[data-testid="fleet-feed-list"]'
  kind: display
- id: fleet-task-detail
  selector: '[data-testid="fleet-task-detail"]'
  kind: display
- id: fleet-usage-view
  selector: '[data-testid="fleet-usage-view"]'
  kind: display
- id: usage-total-usd
  selector: '[data-testid="usage-total-usd"]'
  kind: display
- id: fleet-new-run-modal
  selector: '[data-testid="fleet-new-run-modal"]'
  kind: display
- id: fleet-new-run-objective
  selector: '[data-testid="fleet-new-run-objective"]'
  kind: interactive
- id: fleet-new-run-submit
  selector: '[data-testid="fleet-new-run-submit"]'
  kind: interactive
- id: fleet-settings-btn
  selector: '[data-testid="fleet-settings-btn"]'
  kind: interactive
- id: fleet-settings-modal
  selector: '[data-testid="fleet-settings-modal"]'
  kind: display
- id: fleet-settings-slots-input
  selector: '[data-testid="fleet-settings-slots-input"]'
  kind: interactive
- id: fleet-settings-save
  selector: '[data-testid="fleet-settings-save"]'
  kind: interactive
- id: fleet-diff-review
  selector: '[data-testid="fleet-diff-review"]'
  kind: display
- id: fleet-diff-line-2
  selector: '[data-testid="fleet-diff-line-2"]'
  kind: interactive
- id: fleet-diff-line-3
  selector: '[data-testid="fleet-diff-line-3"]'
  kind: interactive
- id: fleet-diff-note-input
  selector: '[data-testid="fleet-diff-note-input"]'
  kind: interactive
- id: fleet-diff-add-note
  selector: '[data-testid="fleet-diff-add-note"]'
  kind: interactive
- id: fleet-diff-send-batch
  selector: '[data-testid="fleet-diff-send-batch"]'
  kind: interactive
- id: fleet-diff-resolve-note
  selector: '[data-testid="fleet-diff-resolve-note"]'
  kind: interactive
- id: fleet-diff-annotation-draft
  selector: '[data-testid="fleet-diff-annotation-draft"]'
  kind: display
- id: fleet-diff-annotation-sent
  selector: '[data-testid="fleet-diff-annotation-sent"]'
  kind: display
- id: fleet-diff-annotation-resolved
  selector: '[data-testid="fleet-diff-annotation-resolved"]'
  kind: display
- id: agents-sidebar
  selector: '[data-testid="agents-sidebar"]'
  kind: display
- id: agents-sidebar-new-run
  selector: '[data-testid="agents-sidebar-new-run"]'
  kind: interactive
- id: fleet-approval-allow
  selector: '[data-testid="fleet-approval-allow"]'
  kind: interactive
- id: fleet-approval-card
  selector: '[data-testid="fleet-approval-card"]'
  kind: display
- id: fleet-approval-deny
  selector: '[data-testid="fleet-approval-deny"]'
  kind: interactive
- id: fleet-approval-status
  selector: '[data-testid="fleet-approval-status"]'
  kind: display
- id: fleet-feed-empty
  selector: '[data-testid="fleet-feed-empty"]'
  kind: display
- id: fleet-feed-search
  selector: '[data-testid="fleet-feed-search"]'
  kind: interactive
- id: fleet-filter-action
  selector: '[data-testid="fleet-filter-action"]'
  kind: interactive
- id: fleet-filter-all
  selector: '[data-testid="fleet-filter-all"]'
  kind: interactive
- id: fleet-filter-done
  selector: '[data-testid="fleet-filter-done"]'
  kind: interactive
- id: fleet-filter-running
  selector: '[data-testid="fleet-filter-running"]'
  kind: interactive
- id: fleet-handoff-approve
  selector: '[data-testid="fleet-handoff-approve"]'
  kind: interactive
- id: fleet-handoff-card
  selector: '[data-testid="fleet-handoff-card"]'
  kind: display
- id: fleet-handoff-confirmed
  selector: '[data-testid="fleet-handoff-confirmed"]'
  kind: display
- id: fleet-new-run-agent
  selector: '[data-testid="fleet-new-run-agent"]'
  kind: interactive
- id: fleet-new-run-base
  selector: '[data-testid="fleet-new-run-base"]'
  kind: interactive
- id: fleet-new-run-project
  selector: '[data-testid="fleet-new-run-project"]'
  kind: interactive
- id: fleet-question-answered
  selector: '[data-testid="fleet-question-answered"]'
  kind: display
- id: fleet-question-card
  selector: '[data-testid="fleet-question-card"]'
  kind: display
- id: fleet-question-input
  selector: '[data-testid="fleet-question-input"]'
  kind: interactive
- id: fleet-question-submit
  selector: '[data-testid="fleet-question-submit"]'
  kind: interactive
- id: fleet-model-review
  selector: '[data-testid="fleet-model-review"]'
  kind: display
  optional: true
- id: fleet-model-body
  selector: '[data-testid="fleet-model-body"]'
  kind: display
  optional: true
- id: fleet-model-target
  selector: '[data-testid="fleet-model-target"]'
  kind: display
  optional: true
- id: fleet-model-status
  selector: '[data-testid="fleet-model-status"]'
  kind: display
  optional: true
- id: fleet-model-availability
  selector: '[data-testid="fleet-model-availability"]'
  kind: display
  optional: true
- id: fleet-model-progress
  selector: '[data-testid="fleet-model-progress"]'
  kind: display
  optional: true
- id: fleet-model-stale
  selector: '[data-testid="fleet-model-stale"]'
  kind: display
  optional: true
- id: fleet-model-read
  selector: '[data-testid="fleet-model-read"]'
  kind: interactive
  optional: true
- id: fleet-model-key
  selector: '[data-testid="fleet-model-key"]'
  kind: interactive
  optional: true
- id: fleet-model-allow
  selector: '[data-testid="fleet-model-allow"]'
  kind: interactive
  optional: true
- id: fleet-model-cancel
  selector: '[data-testid="fleet-model-cancel"]'
  kind: interactive
  optional: true
- id: fleet-model-route-app
  selector: '[data-testid="fleet-model-route-app"]'
  kind: interactive
  optional: true
- id: fleet-model-route-direct
  selector: '[data-testid="fleet-model-route-direct"]'
  kind: interactive
  optional: true
- id: fleet-model-route-manual
  selector: '[data-testid="fleet-model-route-manual"]'
  kind: interactive
  optional: true
- id: fleet-model-route-manual-url
  selector: '[data-testid="fleet-model-route-manual-url"]'
  kind: interactive
  optional: true
- id: fleet-request-model
  selector: '[data-testid="fleet-request-model"]'
  kind: interactive
  optional: true
- id: fleet-approve-model
  selector: '[data-testid="fleet-approve-model"]'
  kind: interactive
  optional: true
- id: fleet-login
  selector: '[data-testid="fleet-login"]'
  kind: display
  optional: true
- id: fleet-limit-arm
  selector: '[data-testid="fleet-limit-arm"]'
  kind: interactive
  optional: true
- id: fleet-limit-withdraw
  selector: '[data-testid="fleet-limit-withdraw"]'
  kind: interactive
  optional: true
- id: fleet-limit-current
  selector: '[data-testid="fleet-limit-current"]'
  kind: display
  optional: true
- id: fleet-limit-choice
  selector: '[data-testid="fleet-limit-choice"]'
  kind: display
  optional: true
- id: fleet-login-read
  selector: '[data-testid="fleet-login-read"]'
  kind: interactive
  optional: true
- id: fleet-login-provider
  selector: '[data-testid="fleet-login-provider"]'
  kind: interactive
  optional: true
- id: fleet-login-choice
  selector: '[data-testid="fleet-login-choice"]'
  kind: interactive
  optional: true
- id: fleet-login-select
  selector: '[data-testid="fleet-login-select"]'
  kind: interactive
  optional: true
- id: fleet-login-meter-note
  selector: '[data-testid="fleet-login-meter-note"]'
  kind: display
  optional: true
- id: fleet-login-evidence
  selector: '[data-testid="fleet-login-evidence"]'
  kind: display
  optional: true
- id: fleet-login-evidence-active
  selector: '[data-testid="fleet-login-evidence-active"]'
  kind: interactive
  optional: true
- id: fleet-login-evidence-target
  selector: '[data-testid="fleet-login-evidence-target"]'
  kind: interactive
  optional: true
- id: fleet-login-evidence-account
  selector: '[data-testid="fleet-login-evidence-account"]'
  kind: display
  optional: true
- id: fleet-login-evidence-count
  selector: '[data-testid="fleet-login-evidence-count"]'
  kind: display
  optional: true
- id: fleet-login-evidence-list
  selector: '[data-testid="fleet-login-evidence-list"]'
  kind: display
  optional: true
- id: fleet-login-evidence-next
  selector: '[data-testid="fleet-login-evidence-next"]'
  kind: interactive
  optional: true
- id: fleet-login-evidence-error
  selector: '[data-testid="fleet-login-evidence-error"]'
  kind: display
  optional: true
- id: fleet-login-evidence-close
  selector: '[data-testid="fleet-login-evidence-close"]'
  kind: interactive
  optional: true
- id: fleet-login-active
  selector: '[data-testid="fleet-login-active"]'
  kind: display
  optional: true
- id: fleet-login-schedule
  selector: '[data-testid="fleet-login-schedule"]'
  kind: interactive
  optional: true
- id: fleet-login-unschedule
  selector: '[data-testid="fleet-login-unschedule"]'
  kind: interactive
  optional: true
- id: fleet-login-rotation
  selector: '[data-testid="fleet-login-rotation"]'
  kind: display
  optional: true
- id: fleet-login-result
  selector: '[data-testid="fleet-login-result"]'
  kind: display
  optional: true
- id: fleet-error-banner
  selector: '[data-testid="fleet-error-banner"]'
  kind: display
  optional: true
- id: fleet-profile-help
  selector: '[data-testid="fleet-profile-help"]'
  kind: display
  optional: true
- id: fleet-reconnect
  selector: '[data-testid="fleet-reconnect"]'
  kind: interactive
  optional: true
- id: fleet-refresh-btn
  selector: '[data-testid="fleet-refresh-btn"]'
  kind: interactive
- id: fleet-continue-frozen
  selector: '[data-testid="fleet-continue-frozen"]'
  kind: interactive
  optional: true
- id: fleet-continuation-note
  selector: '[data-testid="fleet-continuation-note"]'
  kind: display
  optional: true
- id: fleet-cli-receipt-id
  selector: '[data-testid="fleet-cli-receipt-id"]'
  kind: interactive
  optional: true
- id: fleet-cli-receipt-check
  selector: '[data-testid="fleet-cli-receipt-check"]'
  kind: interactive
  optional: true
- id: fleet-cli-receipt-status
  selector: '[data-testid="fleet-cli-receipt-status"]'
  kind: display
  optional: true
- id: fleet-request-document-edit
  selector: '[data-testid="fleet-request-document-edit"]'
  kind: interactive
  optional: true
- id: fleet-document-outcome
  selector: '[data-testid="fleet-document-outcome"]'
  kind: display
  optional: true
- id: fleet-undo-cancel-stage
  selector: '[data-testid="fleet-undo-cancel-stage"]'
  kind: interactive
  optional: true
- id: fleet-undo-record
  selector: '[data-testid="fleet-undo-record"]'
  kind: interactive
  optional: true
- id: fleet-document-history
  selector: '[data-testid="fleet-document-history"]'
  kind: interactive
  optional: true
- id: fleet-document-report
  selector: '[data-testid="fleet-document-report"]'
  kind: display
  optional: true
- id: fleet-approve-document-edit
  selector: '[data-testid="fleet-approve-document-edit"]'
  kind: interactive
  optional: true
- id: fleet-approval-prev
  selector: '[data-testid="fleet-approval-prev"]'
  kind: interactive
  optional: true
- id: fleet-approval-next
  selector: '[data-testid="fleet-approval-next"]'
  kind: interactive
  optional: true
- id: fleet-approval-position
  selector: '[data-testid="fleet-approval-position"]'
  kind: display
  optional: true
- id: fleet-cli-inspect
  selector: '[data-testid="fleet-cli-inspect"]'
  kind: interactive
  optional: true
- id: fleet-cli-path
  selector: '[data-testid="fleet-cli-path"]'
  kind: display
  optional: true
- id: fleet-cli-copy
  selector: '[data-testid="fleet-cli-copy"]'
  kind: interactive
  optional: true
- id: fleet-cli-state
  selector: '[data-testid="fleet-cli-state"]'
  kind: display
  optional: true
- id: fleet-cli-shim
  selector: '[data-testid="fleet-cli-shim"]'
  kind: display
  optional: true
- id: fleet-cli-consent
  selector: '[data-testid="fleet-cli-consent"]'
  kind: interactive
  optional: true
- id: fleet-cli-change
  selector: '[data-testid="fleet-cli-change"]'
  kind: interactive
  optional: true
- id: fleet-cli-note
  selector: '[data-testid="fleet-cli-note"]'
  kind: display
  optional: true
- id: fleet-registration-open
  selector: '[data-testid="fleet-registration-open"]'
  kind: interactive
  optional: true
- id: fleet-registration-error
  selector: '[data-testid="fleet-registration-error"]'
  kind: display
  optional: true
- id: fleet-registration-receipt
  selector: '[data-testid="fleet-registration-receipt"]'
  kind: display
  optional: true
- id: fleet-registration-modal
  selector: '[data-testid="fleet-registration-modal"]'
  kind: display
  optional: true
- id: fleet-registration-cancel
  selector: '[data-testid="fleet-registration-cancel"]'
  kind: interactive
  optional: true
- id: fleet-registration-back
  selector: '[data-testid="fleet-registration-back"]'
  kind: interactive
  optional: true
- id: fleet-registration-record
  selector: '[data-testid="fleet-registration-record"]'
  kind: interactive
  optional: true
- id: fleet-registration-verify
  selector: '[data-testid="fleet-registration-verify"]'
  kind: interactive
  optional: true
- id: fleet-registration-next
  selector: '[data-testid="fleet-registration-next"]'
  kind: interactive
  optional: true
- id: fleet-registration-inspect
  selector: '[data-testid="fleet-registration-inspect"]'
  kind: interactive
  optional: true
- id: fleet-registration-choice
  selector: '[data-testid="fleet-registration-choice"]'
  kind: interactive
  optional: true
- id: fleet-registration-block
  selector: '[data-testid="fleet-registration-block"]'
  kind: display
  optional: true
- id: fleet-registration-evidence
  selector: '[data-testid="fleet-registration-evidence"]'
  kind: display
  optional: true
- id: fleet-registration-outcome
  selector: '[data-testid="fleet-registration-outcome"]'
  kind: display
  optional: true
- id: fleet-registration-expired
  selector: '[data-testid="fleet-registration-expired"]'
  kind: display
  optional: true
- id: fleet-registration-confirm
  selector: '[data-testid="fleet-registration-confirm"]'
  kind: interactive
  optional: true
- id: fleet-retained-open
  selector: '[data-testid="fleet-retained-open"]'
  kind: interactive
  optional: true
- id: fleet-retained-error
  selector: '[data-testid="fleet-retained-error"]'
  kind: display
  optional: true
- id: fleet-retained-receipt
  selector: '[data-testid="fleet-retained-receipt"]'
  kind: display
  optional: true
- id: fleet-retained-modal
  selector: '[data-testid="fleet-retained-modal"]'
  kind: display
  optional: true
- id: fleet-retained-cancel
  selector: '[data-testid="fleet-retained-cancel"]'
  kind: interactive
  optional: true
- id: fleet-retained-back
  selector: '[data-testid="fleet-retained-back"]'
  kind: interactive
  optional: true
- id: fleet-retained-keep
  selector: '[data-testid="fleet-retained-keep"]'
  kind: interactive
  optional: true
- id: fleet-retained-compare
  selector: '[data-testid="fleet-retained-compare"]'
  kind: interactive
  optional: true
- id: fleet-retained-next
  selector: '[data-testid="fleet-retained-next"]'
  kind: interactive
  optional: true
- id: fleet-retained-inspect
  selector: '[data-testid="fleet-retained-inspect"]'
  kind: interactive
  optional: true
- id: fleet-retained-choice
  selector: '[data-testid="fleet-retained-choice"]'
  kind: interactive
  optional: true
- id: fleet-retained-block
  selector: '[data-testid="fleet-retained-block"]'
  kind: display
  optional: true
- id: fleet-retained-evidence
  selector: '[data-testid="fleet-retained-evidence"]'
  kind: display
  optional: true
- id: fleet-retained-outcome
  selector: '[data-testid="fleet-retained-outcome"]'
  kind: display
  optional: true
- id: fleet-retained-expired
  selector: '[data-testid="fleet-retained-expired"]'
  kind: display
  optional: true
- id: fleet-retained-confirm
  selector: '[data-testid="fleet-retained-confirm"]'
  kind: interactive
  optional: true
- id: fleet-checkout-open
  selector: '[data-testid="fleet-checkout-open"]'
  kind: interactive
  optional: true
- id: fleet-checkout-choice
  selector: '[data-testid="fleet-checkout-choice"]'
  kind: interactive
  optional: true
- id: fleet-checkout-inspect
  selector: '[data-testid="fleet-checkout-inspect"]'
  kind: interactive
  optional: true
- id: fleet-checkout-next
  selector: '[data-testid="fleet-checkout-next"]'
  kind: interactive
  optional: true
- id: fleet-checkout-cancel
  selector: '[data-testid="fleet-checkout-cancel"]'
  kind: interactive
  optional: true
- id: fleet-checkout-back
  selector: '[data-testid="fleet-checkout-back"]'
  kind: interactive
  optional: true
- id: fleet-checkout-confirm
  selector: '[data-testid="fleet-checkout-confirm"]'
  kind: interactive
  optional: true
- id: fleet-checkout-apply
  selector: '[data-testid="fleet-checkout-apply"]'
  kind: interactive
  optional: true
- id: fleet-checkout-modal
  selector: '[data-testid="fleet-checkout-modal"]'
  kind: display
  optional: true
- id: fleet-checkout-evidence
  selector: '[data-testid="fleet-checkout-evidence"]'
  kind: display
  optional: true
- id: fleet-checkout-hold
  selector: '[data-testid="fleet-checkout-hold"]'
  kind: display
  optional: true
- id: fleet-checkout-quarantine
  selector: '[data-testid="fleet-checkout-quarantine"]'
  kind: display
  optional: true
- id: fleet-checkout-notice
  selector: '[data-testid="fleet-checkout-notice"]'
  kind: display
  optional: true
- id: fleet-artifact-open
  selector: '[data-testid="fleet-artifact-open"]'
  kind: interactive
  optional: true
- id: fleet-artifact-modal
  selector: '[data-testid="fleet-artifact-modal"]'
  kind: display
  optional: true
- id: fleet-artifact-cancel
  selector: '[data-testid="fleet-artifact-cancel"]'
  kind: interactive
  optional: true
- id: fleet-artifact-choice
  selector: '[data-testid="fleet-artifact-choice"]'
  kind: interactive
  optional: true
- id: fleet-artifact-selection
  selector: '[data-testid="fleet-artifact-selection"]'
  kind: display
  optional: true
- id: fleet-artifact-check
  selector: '[data-testid="fleet-artifact-check"]'
  kind: interactive
  optional: true
- id: fleet-artifact-target
  selector: '[data-testid="fleet-artifact-target"]'
  kind: display
  optional: true
- id: fleet-artifact-apply
  selector: '[data-testid="fleet-artifact-apply"]'
  kind: interactive
  optional: true
- id: fleet-artifact-confirm
  selector: '[data-testid="fleet-artifact-confirm"]'
  kind: interactive
  optional: true
- id: fleet-artifact-back
  selector: '[data-testid="fleet-artifact-back"]'
  kind: interactive
  optional: true
- id: fleet-artifact-protected
  selector: '[data-testid="fleet-artifact-protected"]'
  kind: display
  optional: true
- id: fleet-artifact-next
  selector: '[data-testid="fleet-artifact-next"]'
  kind: interactive
  optional: true
- id: fleet-artifact-notice
  selector: '[data-testid="fleet-artifact-notice"]'
  kind: display
  optional: true
- id: fleet-undo-expiry
  selector: '[data-testid="fleet-undo-expiry"]'
  kind: interactive
  optional: true
- id: fleet-copy-cancel
  selector: '[data-testid="fleet-copy-cancel"]'
  kind: interactive
  optional: true
- id: fleet-copy-apply
  selector: '[data-testid="fleet-copy-apply"]'
  kind: interactive
  optional: true
- id: fleet-copy-confirm
  selector: '[data-testid="fleet-copy-confirm"]'
  kind: interactive
  optional: true
- id: fleet-copy-choice
  selector: '[data-testid="fleet-copy-choice"]'
  kind: interactive
  optional: true
- id: fleet-copy-next
  selector: '[data-testid="fleet-copy-next"]'
  kind: interactive
  optional: true
- id: fleet-copy-entries
  selector: '[data-testid="fleet-copy-entries"]'
  kind: display
  optional: true
- id: fleet-copy-modal
  selector: '[data-testid="fleet-copy-modal"]'
  kind: display
  optional: true
- id: fleet-copy-notice
  selector: '[data-testid="fleet-copy-notice"]'
  kind: display
  optional: true
- id: fleet-copy-selection
  selector: '[data-testid="fleet-copy-selection"]'
  kind: display
  optional: true
- id: fleet-retention-preview
  selector: '[data-testid="fleet-retention-preview"]'
  kind: interactive
  optional: true
- id: fleet-retention-impact
  selector: '[data-testid="fleet-retention-impact"]'
  kind: display
  optional: true
- id: fleet-retention-mode
  selector: '[data-testid="fleet-retention-mode"]'
  kind: interactive
  optional: true
- id: fleet-retention-cancel
  selector: '[data-testid="fleet-retention-cancel"]'
  kind: interactive
  optional: true
- id: fleet-retention-confirm
  selector: '[data-testid="fleet-retention-confirm"]'
  kind: interactive
  optional: true
- id: fleet-retention-apply
  selector: '[data-testid="fleet-retention-apply"]'
  kind: interactive
  optional: true
- id: fleet-retention-status
  selector: '[data-testid="fleet-retention-status"]'
  kind: display
  optional: true
- id: fleet-retention-modal
  selector: '[data-testid="fleet-retention-modal"]'
  kind: display
  optional: true
- id: fleet-task-retry
  selector: '[data-testid="fleet-task-retry"]'
  kind: interactive
- id: fleet-acp-file-choose
  selector: '[data-testid="fleet-acp-file-choose"]'
  kind: interactive
  optional: true
- id: fleet-acp-file-remove
  selector: '[data-testid="fleet-acp-file-remove"]'
  kind: interactive
  optional: true
- id: fleet-acp-file-error
  selector: '[data-testid="fleet-acp-file-error"]'
  kind: display
  optional: true
- id: fleet-acp-file-summary
  selector: '[data-testid="fleet-acp-file-summary"]'
  kind: display
  optional: true
- id: fleet-acp-file-preview
  selector: '[data-testid="fleet-acp-file-preview"]'
  kind: display
  optional: true
- id: fleet-acp-workspace
  selector: '[data-testid="fleet-acp-workspace"]'
  kind: display
  optional: true
- id: fleet-acp-workspace-count
  selector: '[data-testid="fleet-acp-workspace-count"]'
  kind: display
  optional: true
- id: fleet-acp-workspace-row
  selector: '[data-testid^="fleet-acp-workspace-row-"]'
  kind: interactive
  optional: true
  aliases:
  - '[data-testid="fleet-acp-workspace-row-1"]'
  - '[data-testid="fleet-acp-workspace-row-2"]'
- id: fleet-acp-workspace-memory
  selector: '[data-testid="fleet-acp-workspace-memory"]'
  kind: display
  optional: true
- id: fleet-acp-workspace-confirm
  selector: '[data-testid="fleet-acp-workspace-confirm"]'
  kind: interactive
  optional: true
- id: fleet-acp-file-confirm
  selector: '[data-testid="fleet-acp-file-confirm"]'
  kind: interactive
  optional: true
- id: fleet-acp-text-approval
  selector: '[data-testid="fleet-acp-text-approval"]'
  kind: display
  optional: true
- id: fleet-acp-peer
  selector: '[data-testid="fleet-acp-peer"]'
  kind: display
  optional: true
- id: fleet-pty-review
  selector: '[data-testid="fleet-pty-review"]'
  kind: display
  optional: true
- id: fleet-pty-count
  selector: '[data-testid="fleet-pty-count"]'
  kind: display
  optional: true
- id: fleet-pty-follow
  selector: '[data-testid="fleet-pty-follow"]'
  kind: interactive
  optional: true
- id: fleet-pty-preview
  selector: '[data-testid="fleet-pty-preview"]'
  kind: interactive
  optional: true
- id: fleet-pty-read
  selector: '[data-testid="fleet-pty-read"]'
  kind: interactive
  optional: true
- id: fleet-pty-history
  selector: '[data-testid="fleet-pty-history"]'
  kind: interactive
  optional: true
- id: fleet-pty-screen
  selector: '[data-testid="fleet-pty-screen"]'
  kind: display
  optional: true
- id: fleet-pty-position
  selector: '[data-testid="fleet-pty-position"]'
  kind: display
  optional: true
- id: fleet-ocr-scope
  selector: '[data-testid="fleet-ocr-scope"]'
  kind: display
  optional: true
- id: fleet-ocr-choose
  selector: '[data-testid="fleet-ocr-choose"]'
  kind: interactive
  optional: true
- id: fleet-ocr-stop
  selector: '[data-testid="fleet-ocr-stop"]'
  kind: interactive
  optional: true
- id: fleet-ocr-clear
  selector: '[data-testid="fleet-ocr-clear"]'
  kind: interactive
  optional: true
- id: fleet-ocr-result
  selector: '[data-testid="fleet-ocr-result"]'
  kind: display
  optional: true
- id: fleet-ocr-notice
  selector: '[data-testid="fleet-ocr-notice"]'
  kind: display
  optional: true
- id: fleet-ocr-text
  selector: '[data-testid="fleet-ocr-text"]'
  kind: display
  optional: true
- id: fleet-wsl-scope
  selector: '[data-testid="fleet-wsl-scope"]'
  kind: display
  optional: true
- id: fleet-files-view
  selector: '[data-testid="fleet-files-view"]'
  kind: interactive
  optional: true
- id: fleet-files-choice
  selector: '[data-testid="fleet-files-choice"]'
  kind: interactive
  optional: true
- id: fleet-files-route-app
  selector: '[data-testid="fleet-files-route-app"]'
  kind: interactive
  optional: true
- id: fleet-files-route-direct
  selector: '[data-testid="fleet-files-route-direct"]'
  kind: interactive
  optional: true
- id: fleet-files-route-manual
  selector: '[data-testid="fleet-files-route-manual"]'
  kind: interactive
  optional: true
- id: fleet-files-route-manual-url
  selector: '[data-testid="fleet-files-route-manual-url"]'
  kind: interactive
  optional: true
- id: fleet-files-refresh
  selector: '[data-testid="fleet-files-refresh"]'
  kind: interactive
  optional: true
- id: fleet-files-start
  selector: '[data-testid="fleet-files-start"]'
  kind: interactive
  optional: true
- id: fleet-files-verify
  selector: '[data-testid="fleet-files-verify"]'
  kind: interactive
  optional: true
- id: fleet-files-remove
  selector: '[data-testid="fleet-files-remove"]'
  kind: interactive
  optional: true
- id: fleet-files-stop
  selector: '[data-testid="fleet-files-stop"]'
  kind: interactive
  optional: true
- id: fleet-files-activity
  selector: '[data-testid="fleet-files-activity"]'
  kind: display
  optional: true
- id: fleet-files-panel
  selector: '[data-testid="fleet-files-panel"]'
  kind: display
  optional: true
- id: fleet-files-pin
  selector: '[data-testid="fleet-files-pin"]'
  kind: display
  optional: true
- id: fleet-files-phase
  selector: '[data-testid="fleet-files-phase"]'
  kind: display
  optional: true
- id: fleet-files-bytes
  selector: '[data-testid="fleet-files-bytes"]'
  kind: display
  optional: true
- id: fleet-files-problem
  selector: '[data-testid="fleet-files-problem"]'
  kind: display
  optional: true
- id: fleet-files-progress
  selector: '[data-testid="fleet-files-progress"]'
  kind: display
  optional: true
- id: fleet-files-notice
  selector: '[data-testid="fleet-files-notice"]'
  kind: display
  optional: true
- id: fleet-files-restart
  selector: '[data-testid="fleet-files-restart"]'
  kind: display
  optional: true
- id: fleet-files-error
  selector: '[data-testid="fleet-files-error"]'
  kind: display
  optional: true
- id: fleet-wsl-review
  selector: '[data-testid="fleet-wsl-review"]'
  kind: interactive
  optional: true
- id: fleet-wsl-cancel
  selector: '[data-testid="fleet-wsl-cancel"]'
  kind: interactive
  optional: true
- id: fleet-wsl-clear
  selector: '[data-testid="fleet-wsl-clear"]'
  kind: interactive
  optional: true
- id: fleet-wsl-status
  selector: '[data-testid="fleet-wsl-status"]'
  kind: display
  optional: true
- id: fleet-wsl-names
  selector: '[data-testid="fleet-wsl-names"]'
  kind: display
  optional: true
- id: fleet-personal-draft
  selector: '[data-testid="fleet-personal-draft"]'
  kind: interactive
  optional: true
- id: fleet-draft-modal
  selector: '[data-testid="fleet-draft-modal"]'
  kind: display
  optional: true
- id: fleet-draft-close
  selector: '[data-testid="fleet-draft-close"]'
  kind: interactive
  optional: true
- id: fleet-draft-again
  selector: '[data-testid="fleet-draft-again"]'
  kind: interactive
  optional: true
- id: fleet-draft-review
  selector: '[data-testid="fleet-draft-review"]'
  kind: interactive
  optional: true
- id: fleet-draft-scope
  selector: '[data-testid="fleet-draft-scope"]'
  kind: display
  optional: true
- id: fleet-draft-invalid
  selector: '[data-testid="fleet-draft-invalid"]'
  kind: display
  optional: true
- id: fleet-draft-recipient
  selector: '[data-testid="fleet-draft-recipient"]'
  kind: interactive
  optional: true
- id: fleet-draft-subject
  selector: '[data-testid="fleet-draft-subject"]'
  kind: interactive
  optional: true
- id: fleet-draft-text
  selector: '[data-testid="fleet-draft-text"]'
  kind: interactive
  optional: true
- id: fleet-draft-declined
  selector: '[data-testid="fleet-draft-declined"]'
  kind: display
  optional: true
- id: fleet-draft-result
  selector: '[data-testid="fleet-draft-result"]'
  kind: display
  optional: true
- id: fleet-personal-open
  selector: '[data-testid="fleet-personal-open"]'
  kind: interactive
  optional: true
- id: fleet-personal-modal
  selector: '[data-testid="fleet-personal-modal"]'
  kind: display
  optional: true
- id: fleet-personal-scope
  selector: '[data-testid="fleet-personal-scope"]'
  kind: display
  optional: true
- id: fleet-personal-account
  selector: '[data-testid="fleet-personal-account"]'
  kind: interactive
  optional: true
- id: fleet-personal-action
  selector: '[data-testid="fleet-personal-action"]'
  kind: interactive
  optional: true
- id: fleet-personal-folder
  selector: '[data-testid="fleet-personal-folder"]'
  kind: interactive
  optional: true
- id: fleet-personal-query
  selector: '[data-testid="fleet-personal-query"]'
  kind: interactive
  optional: true
- id: fleet-personal-confirm
  selector: '[data-testid="fleet-personal-confirm"]'
  kind: interactive
  optional: true
- id: fleet-personal-notice
  selector: '[data-testid="fleet-personal-notice"]'
  kind: display
  optional: true
- id: fleet-personal-prepare
  selector: '[data-testid="fleet-personal-prepare"]'
  kind: interactive
  optional: true
- id: fleet-personal-message
  selector: '[data-testid="fleet-personal-message"]'
  kind: interactive
  optional: true
- id: fleet-personal-read
  selector: '[data-testid="fleet-personal-read"]'
  kind: interactive
  optional: true
- id: fleet-personal-body
  selector: '[data-testid="fleet-personal-body"]'
  kind: display
  optional: true
- id: fleet-personal-range
  selector: '[data-testid="fleet-personal-range"]'
  kind: interactive
  optional: true
- id: fleet-personal-agenda
  selector: '[data-testid="fleet-personal-agenda"]'
  kind: display
  optional: true
- id: fleet-personal-results
  selector: '[data-testid="fleet-personal-results"]'
  kind: display
  optional: true
- id: fleet-personal-again
  selector: '[data-testid="fleet-personal-again"]'
  kind: interactive
  optional: true
- id: fleet-personal-close
  selector: '[data-testid="fleet-personal-close"]'
  kind: interactive
  optional: true
- id: fleet-pty-tail
  selector: '[data-testid="fleet-pty-tail"]'
  kind: display
  optional: true
- id: fleet-pty-prompt
  selector: '[data-testid="fleet-pty-prompt"]'
  kind: display
  optional: true
- id: fleet-pty-size
  selector: '[data-testid="fleet-pty-size"]'
  kind: display
  optional: true
- id: fleet-pty-status
  selector: '[data-testid="fleet-pty-status"]'
  kind: display
  optional: true
- id: fleet-pty-send
  selector: '[data-testid="fleet-pty-send"]'
  kind: interactive
  optional: true
- id: fleet-pty-accept
  selector: '[data-testid="fleet-pty-accept"]'
  kind: interactive
  optional: true
- id: fleet-pty-fail
  selector: '[data-testid="fleet-pty-fail"]'
  kind: interactive
  optional: true
- id: fleet-acp-inspect
  selector: '[data-testid="fleet-acp-inspect"]'
  kind: interactive
  optional: true
- id: fleet-acp-choice
  selector: '[data-testid="fleet-acp-choice"]'
  kind: interactive
  optional: true
- id: fleet-acp-cancel
  selector: '[data-testid="fleet-acp-cancel"]'
  kind: interactive
  optional: true
- id: fleet-request-ssh-revision
  selector: '[data-testid="fleet-request-ssh-revision"]'
  kind: interactive
  optional: true
- id: fleet-approve-ssh-revision
  selector: '[data-testid="fleet-approve-ssh-revision"]'
  kind: interactive
  optional: true
- id: fleet-remote-pin
  selector: '[data-testid="fleet-remote-pin"]'
  kind: display
  optional: true
- id: fleet-request-sftp-verify
  selector: '[data-testid="fleet-request-sftp-verify"]'
  kind: interactive
  optional: true
- id: fleet-approve-sftp-verify
  selector: '[data-testid="fleet-approve-sftp-verify"]'
  kind: interactive
  optional: true
- id: fleet-request-object-size
  selector: '[data-testid="fleet-request-object-size"]'
  kind: interactive
  optional: true
- id: fleet-approve-object-size
  selector: '[data-testid="fleet-approve-object-size"]'
  kind: interactive
  optional: true
- id: fleet-storage-object
  selector: '[data-testid="fleet-storage-object"]'
  kind: display
  optional: true
- id: fleet-request-object-verify
  selector: '[data-testid="fleet-request-object-verify"]'
  kind: interactive
  optional: true
- id: fleet-approve-object-verify
  selector: '[data-testid="fleet-approve-object-verify"]'
  kind: interactive
  optional: true
- id: fleet-request-object-list
  selector: '[data-testid="fleet-request-object-list"]'
  kind: interactive
  optional: true
- id: fleet-approve-object-list
  selector: '[data-testid="fleet-approve-object-list"]'
  kind: interactive
  optional: true
- id: fleet-storage-list-limits
  selector: '[data-testid="fleet-storage-list-limits"]'
  kind: display
  optional: true
- id: fleet-db-session
  selector: '[data-testid="fleet-db-session"]'
  kind: display
  optional: true
- id: fleet-db-refresh
  selector: '[data-testid="fleet-db-refresh"]'
  kind: interactive
  optional: true
- id: fleet-db-cancel
  selector: '[data-testid="fleet-db-cancel"]'
  kind: interactive
  optional: true
- id: fleet-db-history
  selector: '[data-testid="fleet-db-history"]'
  kind: display
  optional: true
- id: fleet-db-notice
  selector: '[data-testid="fleet-db-notice"]'
  kind: display
  optional: true
- id: fleet-db-list
  selector: '[data-testid="fleet-db-list"]'
  kind: interactive
  optional: true
- id: fleet-db-target
  selector: '[data-testid="fleet-db-target"]'
  kind: interactive
  optional: true
- id: fleet-db-indexes
  selector: '[data-testid="fleet-db-indexes"]'
  kind: display
  optional: true
- id: fleet-db-selection
  selector: '[data-testid="fleet-db-selection"]'
  kind: display
  optional: true
- id: fleet-db-route-app
  selector: '[data-testid="fleet-db-route-app"]'
  kind: interactive
  optional: true
- id: fleet-db-route-manual
  selector: '[data-testid="fleet-db-route-manual"]'
  kind: interactive
  optional: true
- id: fleet-db-route-manual-url
  selector: '[data-testid="fleet-db-route-manual-url"]'
  kind: interactive
  optional: true
- id: fleet-db-route-direct
  selector: '[data-testid="fleet-db-route-direct"]'
  kind: interactive
  optional: true
- id: fleet-db-review
  selector: '[data-testid="fleet-db-review"]'
  kind: interactive
  optional: true
- id: fleet-request-redis-keys
  selector: '[data-testid="fleet-request-redis-keys"]'
  kind: interactive
  optional: true
- id: fleet-request-redis-counters
  selector: '[data-testid="fleet-request-redis-counters"]'
  kind: interactive
  optional: true
- id: fleet-request-redis-flag
  selector: '[data-testid="fleet-request-redis-flag"]'
  kind: interactive
  optional: true
- id: fleet-approve-redis-keys
  selector: '[data-testid="fleet-approve-redis-keys"]'
  kind: interactive
  optional: true
- id: fleet-approve-redis-counters
  selector: '[data-testid="fleet-approve-redis-counters"]'
  kind: interactive
  optional: true
- id: fleet-approve-redis-flag
  selector: '[data-testid="fleet-approve-redis-flag"]'
  kind: interactive
  optional: true
- id: fleet-notes
  selector: '[data-testid="fleet-notes"]'
  kind: display
  optional: true
- id: fleet-notes-content
  selector: '[data-testid="fleet-notes-content"]'
  kind: display
  optional: true
- id: fleet-notes-history
  selector: '[data-testid="fleet-notes-history"]'
  kind: display
  optional: true
- id: fleet-notes-notice
  selector: '[data-testid="fleet-notes-notice"]'
  kind: display
  optional: true
- id: fleet-notes-refresh
  selector: '[data-testid="fleet-notes-refresh"]'
  kind: interactive
  optional: true
- id: fleet-notes-revoke
  selector: '[data-testid="fleet-notes-revoke"]'
  kind: interactive
  optional: true
- id: fleet-notes-query
  selector: '[data-testid="fleet-notes-query"]'
  kind: interactive
  optional: true
- id: fleet-notes-preview
  selector: '[data-testid="fleet-notes-preview"]'
  kind: interactive
  optional: true
- id: fleet-notes-public
  selector: '[data-testid="fleet-notes-public"]'
  kind: interactive
  optional: true
- id: fleet-notes-dismiss
  selector: '[data-testid="fleet-notes-dismiss"]'
  kind: interactive
  optional: true
- id: fleet-notes-share
  selector: '[data-testid="fleet-notes-share"]'
  kind: interactive
  optional: true
- id: fleet-chat-refresh
  selector: '[data-testid="fleet-chat-refresh"]'
  kind: interactive
  optional: true
- id: fleet-chat-model
  selector: '[data-testid="fleet-chat-model"]'
  kind: interactive
  optional: true
- id: fleet-chat-text
  selector: '[data-testid="fleet-chat-text"]'
  kind: interactive
  optional: true
- id: fleet-chat-review
  selector: '[data-testid="fleet-chat-review"]'
  kind: interactive
  optional: true
- id: fleet-chat-consent
  selector: '[data-testid="fleet-chat-consent"]'
  kind: interactive
  optional: true
- id: fleet-chat-confirm
  selector: '[data-testid="fleet-chat-confirm"]'
  kind: interactive
  optional: true
- id: fleet-chat-discard
  selector: '[data-testid="fleet-chat-discard"]'
  kind: interactive
  optional: true
- id: fleet-chat-stop
  selector: '[data-testid="fleet-chat-stop"]'
  kind: interactive
  optional: true
- id: fleet-chat-panel
  selector: '[data-testid="fleet-chat-panel"]'
  kind: display
  optional: true
- id: fleet-chat-binding
  selector: '[data-testid="fleet-chat-binding"]'
  kind: display
  optional: true
- id: fleet-chat-notice
  selector: '[data-testid="fleet-chat-notice"]'
  kind: display
  optional: true
- id: fleet-chat-empty
  selector: '[data-testid="fleet-chat-empty"]'
  kind: display
  optional: true
- id: fleet-chat-history
  selector: '[data-testid="fleet-chat-history"]'
  kind: display
  optional: true
- id: fleet-chat-limit
  selector: '[data-testid="fleet-chat-limit"]'
  kind: display
  optional: true
- id: fleet-web-refresh
  selector: '[data-testid="fleet-web-refresh"]'
  kind: interactive
  optional: true
- id: fleet-web-page
  selector: '[data-testid="fleet-web-page"]'
  kind: interactive
  optional: true
- id: fleet-web-review
  selector: '[data-testid="fleet-web-review"]'
  kind: interactive
  optional: true
- id: fleet-web-consent
  selector: '[data-testid="fleet-web-consent"]'
  kind: interactive
  optional: true
- id: fleet-web-confirm
  selector: '[data-testid="fleet-web-confirm"]'
  kind: interactive
  optional: true
- id: fleet-web-discard
  selector: '[data-testid="fleet-web-discard"]'
  kind: interactive
  optional: true
- id: fleet-web-stop
  selector: '[data-testid="fleet-web-stop"]'
  kind: interactive
  optional: true
- id: fleet-web-route-app
  selector: '[data-testid="fleet-web-route-app"]'
  kind: interactive
  optional: true
- id: fleet-web-route-direct
  selector: '[data-testid="fleet-web-route-direct"]'
  kind: interactive
  optional: true
- id: fleet-web-route-manual
  selector: '[data-testid="fleet-web-route-manual"]'
  kind: interactive
  optional: true
- id: fleet-web-route-manual-url
  selector: '[data-testid="fleet-web-route-manual-url"]'
  kind: interactive
  optional: true
- id: fleet-web-panel
  selector: '[data-testid="fleet-web-panel"]'
  kind: display
  optional: true
- id: fleet-web-binding
  selector: '[data-testid="fleet-web-binding"]'
  kind: display
  optional: true
- id: fleet-web-notice
  selector: '[data-testid="fleet-web-notice"]'
  kind: display
  optional: true
- id: fleet-web-history
  selector: '[data-testid="fleet-web-history"]'
  kind: display
  optional: true
- id: fleet-web-url
  selector: '[data-testid="fleet-web-url"]'
  kind: display
  optional: true
- id: fleet-link-source
  selector: '[data-testid="fleet-link-source"]'
  kind: interactive
  optional: true
- id: fleet-link-help
  selector: '[data-testid="fleet-link-help"]'
  kind: display
  optional: true
- id: fleet-link-url
  selector: '[data-testid="fleet-link-url"]'
  kind: display
  optional: true
- id: fleet-link-pair
  selector: '[data-testid="fleet-link-pair"]'
  kind: display
  optional: true
- id: fleet-request-job
  selector: '[data-testid="fleet-request-job"]'
  kind: interactive
  optional: true
- id: fleet-approve-job
  selector: '[data-testid="fleet-approve-job"]'
  kind: interactive
  optional: true
- id: fleet-job-tools
  selector: '[data-testid="fleet-job-tools"]'
  kind: interactive
  optional: true
- id: fleet-job-refresh
  selector: '[data-testid="fleet-job-refresh"]'
  kind: interactive
  optional: true
- id: fleet-job-stop
  selector: '[data-testid="fleet-job-stop"]'
  kind: interactive
  optional: true
- id: fleet-job-recipe
  selector: '[data-testid="fleet-job-recipe"]'
  kind: interactive
  optional: true
- id: fleet-language-line
  selector: '[data-testid="fleet-language-line"]'
  kind: interactive
  optional: true
- id: fleet-language-column
  selector: '[data-testid="fleet-language-column"]'
  kind: interactive
  optional: true
- id: fleet-language-identifier
  selector: '[data-testid="fleet-language-identifier"]'
  kind: interactive
  optional: true
- id: fleet-language-replacement
  selector: '[data-testid="fleet-language-replacement"]'
  kind: interactive
  optional: true
- id: fleet-language-hint
  selector: '[data-testid="fleet-language-hint"]'
  kind: display
  optional: true
- id: fleet-project-members
  selector: '[data-testid="fleet-project-members"]'
  kind: interactive
  optional: true
- id: fleet-project-help
  selector: '[data-testid="fleet-project-help"]'
  kind: display
  optional: true
- id: fleet-project-invalid
  selector: '[data-testid="fleet-project-invalid"]'
  kind: display
  optional: true
- id: fleet-job-path
  selector: '[data-testid="fleet-job-path"]'
  kind: interactive
  optional: true
- id: fleet-job-review
  selector: '[data-testid="fleet-job-review"]'
  kind: interactive
  optional: true
- id: fleet-job
  selector: '[data-testid="fleet-job"]'
  kind: display
  optional: true
- id: fleet-job-history
  selector: '[data-testid="fleet-job-history"]'
  kind: display
  optional: true
- id: fleet-job-command
  selector: '[data-testid="fleet-job-command"]'
  kind: display
  optional: true
- id: fleet-job-path-error
  selector: '[data-testid="fleet-job-path-error"]'
  kind: display
  optional: true
- id: fleet-job-notice
  selector: '[data-testid="fleet-job-notice"]'
  kind: display
  optional: true
- id: fleet-request-mysql-indexes
  selector: '[data-testid="fleet-request-mysql-indexes"]'
  kind: interactive
  optional: true
- id: fleet-request-mysql
  selector: '[data-testid="fleet-request-mysql"]'
  kind: interactive
  optional: true
- id: fleet-approve-mysql-indexes
  selector: '[data-testid="fleet-approve-mysql-indexes"]'
  kind: interactive
  optional: true
- id: fleet-approve-mysql
  selector: '[data-testid="fleet-approve-mysql"]'
  kind: interactive
  optional: true
- id: fleet-request-postgres-indexes
  selector: '[data-testid="fleet-request-postgres-indexes"]'
  kind: interactive
  optional: true
- id: fleet-request-postgres
  selector: '[data-testid="fleet-request-postgres"]'
  kind: interactive
  optional: true
- id: fleet-approve-postgres-indexes
  selector: '[data-testid="fleet-approve-postgres-indexes"]'
  kind: interactive
  optional: true
- id: fleet-approve-postgres
  selector: '[data-testid="fleet-approve-postgres"]'
  kind: interactive
  optional: true
- id: fleet-request-delegate
  selector: '[data-testid="fleet-request-delegate"]'
  kind: interactive
  optional: true
- id: fleet-delegate-limit
  selector: '[data-testid="fleet-delegate-limit"]'
  kind: interactive
  optional: true
- id: fleet-delegate-turn
  selector: '[data-testid="fleet-delegate-turn"]'
  kind: interactive
  optional: true
- id: fleet-delegate-invalid
  selector: '[data-testid="fleet-delegate-invalid"]'
  kind: display
  optional: true
- id: fleet-delegate-summary
  selector: '[data-testid="fleet-delegate-summary"]'
  kind: display
  optional: true
- id: fleet-approve-delegate
  selector: '[data-testid="fleet-approve-delegate"]'
  kind: interactive
  optional: true
- id: fleet-acp-notice
  selector: '[data-testid="fleet-acp-notice"]'
  kind: display
  optional: true
- id: fleet-pty-plan
  selector: '[data-testid="fleet-pty-plan"]'
  kind: display
  optional: true
- id: fleet-approve-pty
  selector: '[data-testid="fleet-approve-pty"]'
  kind: interactive
  optional: true
- id: fleet-acp-resident
  selector: '[data-testid="fleet-acp-resident"]'
  kind: display
  optional: true
- id: fleet-acp-resident-recovered
  selector: '[data-testid="fleet-acp-resident-recovered"]'
  kind: display
  optional: true
- id: fleet-acp-resident-unknown
  selector: '[data-testid="fleet-acp-resident-unknown"]'
  kind: display
  optional: true
- id: fleet-acp-resident-blocked
  selector: '[data-testid="fleet-acp-resident-blocked"]'
  kind: display
  optional: true
- id: fleet-acp-recovery
  selector: '[data-testid="fleet-acp-recovery"]'
  kind: display
  optional: true
- id: fleet-acp-foreground
  selector: '[data-testid="fleet-acp-foreground"]'
  kind: display
  optional: true
- id: fleet-acp-interrupt
  selector: '[data-testid="fleet-acp-interrupt"]'
  kind: interactive
  optional: true
- id: fleet-acp-interrupt-notice
  selector: '[data-testid="fleet-acp-interrupt-notice"]'
  kind: display
  optional: true
- id: fleet-acp-background-history
  selector: '[data-testid="fleet-acp-background-history"]'
  kind: display
  optional: true
- id: fleet-acp-tree-history
  selector: '[data-testid="fleet-acp-tree-history"]'
  kind: display
  optional: true
- id: fleet-acp-tree-excluded
  selector: '[data-testid="fleet-acp-tree-excluded"]'
  kind: display
  optional: true
- id: fleet-acp-background-tree
  selector: '[data-testid="fleet-acp-background-tree"]'
  kind: display
  optional: true
- id: fleet-acp-tree-review
  selector: '[data-testid="fleet-acp-tree-review"]'
  kind: display
  optional: true
- id: fleet-acp-background-recovered
  selector: '[data-testid="fleet-acp-background-recovered"]'
  kind: display
  optional: true
- id: fleet-acp-background
  selector: '[data-testid="fleet-acp-background"]'
  kind: display
  optional: true
- id: fleet-task-stop
  selector: '[data-testid="fleet-task-stop"]'
  kind: interactive
- id: fleet-unknown-card
  selector: '[data-testid="fleet-unknown-card"]'
  kind: display
- id: fleet-unknown-confirm
  selector: '[data-testid="fleet-unknown-confirm"]'
  kind: interactive
- id: fleet-unknown-fail
  selector: '[data-testid="fleet-unknown-fail"]'
  kind: interactive
- id: fleet-unknown-resolved
  selector: '[data-testid="fleet-unknown-resolved"]'
  kind: display
- id: usage-cache-write
  selector: '[data-testid="usage-cache-write"]'
  kind: display
- id: usage-cached-tokens
  selector: '[data-testid="usage-cached-tokens"]'
  kind: display
- id: usage-calendar-retry
  selector: '[data-testid="usage-calendar-retry"]'
  kind: interactive
  optional: true
- id: usage-calendar-window
  selector: '[data-testid="usage-calendar-window"]'
  kind: display
  optional: true
- id: usage-calendar-error
  selector: '[data-testid="usage-calendar-error"]'
  kind: display
  optional: true
- id: usage-dispatch-attribution
  selector: '[data-testid="usage-dispatch-attribution"]'
  kind: display
  optional: true
- id: usage-dispatch-warning
  selector: '[data-testid="usage-dispatch-warning"]'
  kind: display
  optional: true
- id: usage-meter-evidence
  selector: '[data-testid="usage-meter-evidence"]'
  kind: display
  optional: true
- id: usage-week
  selector: '[data-testid="usage-week"]'
  kind: display
- id: usage-input-tokens
  selector: '[data-testid="usage-input-tokens"]'
  kind: display
- id: usage-output-tokens
  selector: '[data-testid="usage-output-tokens"]'
  kind: display
- id: usage-range-7d
  selector: '[data-testid="usage-range-7d"]'
  kind: interactive
  optional: true
- id: usage-range-92d
  selector: '[data-testid="usage-range-92d"]'
  kind: interactive
  optional: true
- id: usage-range-all
  selector: '[data-testid="usage-range-all"]'
  kind: interactive
  optional: true
- id: usage-range-30d
  selector: '[data-testid="usage-range-30d"]'
  kind: interactive
- id: usage-source-filter
  selector: '[data-testid="usage-source-filter"]'
  kind: interactive
- id: usage-inbox-open
  selector: '[data-testid="usage-inbox-open"]'
  kind: interactive
  optional: true
- id: usage-inbox-close
  selector: '[data-testid="usage-inbox-close"]'
  kind: interactive
  optional: true
- id: usage-inbox-source
  selector: '[data-testid="usage-inbox-source"]'
  kind: interactive
  optional: true
- id: usage-inbox-delivery
  selector: '[data-testid="usage-inbox-delivery"]'
  kind: interactive
  optional: true
- id: usage-delivery
  selector: '[data-testid="usage-delivery"]'
  kind: display
  optional: true
- id: usage-delivery-account
  selector: '[data-testid="usage-delivery-account"]'
  kind: display
  optional: true
- id: usage-delivery-auto
  selector: '[data-testid="usage-delivery-auto"]'
  kind: interactive
  optional: true
- id: usage-delivery-pickup
  selector: '[data-testid="usage-delivery-pickup"]'
  kind: display
  optional: true
- id: usage-delivery-digest
  selector: '[data-testid="usage-delivery-digest"]'
  kind: display
  optional: true
- id: usage-delivery-enable
  selector: '[data-testid="usage-delivery-enable"]'
  kind: interactive
  optional: true
- id: usage-delivery-status
  selector: '[data-testid="usage-delivery-status"]'
  kind: display
  optional: true
- id: usage-delivery-challenge
  selector: '[data-testid="usage-delivery-challenge"]'
  kind: display
  optional: true
- id: usage-delivery-head
  selector: '[data-testid="usage-delivery-head"]'
  kind: display
  optional: true
- id: usage-delivery-consent
  selector: '[data-testid="usage-delivery-consent"]'
  kind: interactive
  optional: true
- id: usage-delivery-stop
  selector: '[data-testid="usage-delivery-stop"]'
  kind: interactive
  optional: true
- id: usage-delivery-start
  selector: '[data-testid="usage-delivery-start"]'
  kind: interactive
  optional: true
- id: usage-delivery-check
  selector: '[data-testid="usage-delivery-check"]'
  kind: interactive
  optional: true
- id: usage-delivery-review
  selector: '[data-testid="usage-delivery-review"]'
  kind: interactive
  optional: true
- id: usage-delivery-apply
  selector: '[data-testid="usage-delivery-apply"]'
  kind: interactive
  optional: true
- id: usage-inbox-review
  selector: '[data-testid="usage-inbox-review"]'
  kind: interactive
  optional: true
- id: usage-inbox-apply
  selector: '[data-testid="usage-inbox-apply"]'
  kind: interactive
  optional: true
- id: usage-inbox-discard
  selector: '[data-testid="usage-inbox-discard"]'
  kind: interactive
  optional: true
- id: usage-inbox-refresh
  selector: '[data-testid="usage-inbox-refresh"]'
  kind: interactive
  optional: true
- id: usage-inbox-consent
  selector: '[data-testid="usage-inbox-consent"]'
  kind: interactive
  optional: true
- id: usage-inbox
  selector: '[data-testid="usage-inbox"]'
  kind: display
  optional: true
- id: usage-inbox-head
  selector: '[data-testid="usage-inbox-head"]'
  kind: display
  optional: true
- id: usage-inbox-notice
  selector: '[data-testid="usage-inbox-notice"]'
  kind: display
  optional: true
- id: usage-inbox-page
  selector: '[data-testid="usage-inbox-page"]'
  kind: display
  optional: true
- id: usage-inbox-saved
  selector: '[data-testid="usage-inbox-saved"]'
  kind: display
  optional: true
- id: usage-batch-open
  selector: '[data-testid="usage-batch-open"]'
  kind: interactive
  optional: true
- id: usage-batch-input
  selector: '[data-testid="usage-batch-input"]'
  kind: interactive
  optional: true
- id: usage-batch-review
  selector: '[data-testid="usage-batch-review"]'
  kind: interactive
  optional: true
- id: usage-batch-consent
  selector: '[data-testid="usage-batch-consent"]'
  kind: interactive
  optional: true
- id: usage-batch-cancel
  selector: '[data-testid="usage-batch-cancel"]'
  kind: interactive
  optional: true
- id: usage-batch-apply
  selector: '[data-testid="usage-batch-apply"]'
  kind: interactive
  optional: true
- id: usage-batch-close
  selector: '[data-testid="usage-batch-close"]'
  kind: interactive
  optional: true
- id: usage-batch-summary
  selector: '[data-testid="usage-batch-summary"]'
  kind: display
  optional: true
- id: usage-batch-status
  selector: '[data-testid="usage-batch-status"]'
  kind: display
  optional: true
- id: usage-batch-hint
  selector: '[data-testid="usage-batch-hint"]'
  kind: display
  optional: true
- id: usage-balance-open
  selector: '[data-testid="usage-balance-open"]'
  kind: interactive
  optional: true
- id: usage-balance-inbox
  selector: '[data-testid="usage-balance-inbox"]'
  kind: interactive
  optional: true
- id: usage-report-apply
  selector: '[data-testid="usage-report-apply"]'
  kind: interactive
  optional: true
- id: usage-report-close
  selector: '[data-testid="usage-report-close"]'
  kind: interactive
  optional: true
- id: usage-report-confirm
  selector: '[data-testid="usage-report-confirm"]'
  kind: interactive
  optional: true
- id: usage-report-dismiss
  selector: '[data-testid="usage-report-dismiss"]'
  kind: interactive
  optional: true
- id: usage-report-file
  selector: '[data-testid="usage-report-file"]'
  kind: display
  optional: true
- id: usage-report-inbox
  selector: '[data-testid="usage-report-inbox"]'
  kind: display
  optional: true
- id: usage-report-refresh
  selector: '[data-testid="usage-report-refresh"]'
  kind: interactive
  optional: true
- id: usage-report-review
  selector: '[data-testid="usage-report-review"]'
  kind: interactive
  optional: true
- id: usage-report-source
  selector: '[data-testid="usage-report-source"]'
  kind: interactive
  optional: true
- id: usage-report-status
  selector: '[data-testid="usage-report-status"]'
  kind: display
  optional: true
- id: usage-balance-refresh
  selector: '[data-testid="usage-balance-refresh"]'
  kind: interactive
  optional: true
- id: usage-balance-next
  selector: '[data-testid="usage-balance-next"]'
  kind: interactive
  optional: true
- id: usage-balance-history
  selector: '[data-testid="usage-balance-history"]'
  kind: display
  optional: true
- id: usage-balance-period
  selector: '[data-testid="usage-balance-period"]'
  kind: interactive
  optional: true
- id: usage-balance-compare
  selector: '[data-testid="usage-balance-compare"]'
  kind: interactive
  optional: true
- id: usage-comparison-continue
  selector: '[data-testid="usage-comparison-continue"]'
  kind: interactive
  optional: true
- id: usage-comparison-error
  selector: '[data-testid="usage-comparison-error"]'
  kind: display
  optional: true
- id: usage-comparison-limit
  selector: '[data-testid="usage-comparison-limit"]'
  kind: display
  optional: true
- id: usage-comparison-progress
  selector: '[data-testid="usage-comparison-progress"]'
  kind: display
  optional: true
- id: usage-comparison-stop
  selector: '[data-testid="usage-comparison-stop"]'
  kind: interactive
  optional: true
- id: usage-comparison-stopped
  selector: '[data-testid="usage-comparison-stopped"]'
  kind: display
  optional: true
- id: usage-balance-comparison
  selector: '[data-testid="usage-balance-comparison"]'
  kind: display
  optional: true
- id: usage-balance-input
  selector: '[data-testid="usage-balance-input"]'
  kind: interactive
  optional: true
- id: usage-balance-review
  selector: '[data-testid="usage-balance-review"]'
  kind: interactive
  optional: true
- id: usage-balance-status
  selector: '[data-testid="usage-balance-status"]'
  kind: display
  optional: true
- id: usage-balance-summary
  selector: '[data-testid="usage-balance-summary"]'
  kind: display
  optional: true
- id: usage-balance-confirm
  selector: '[data-testid="usage-balance-confirm"]'
  kind: interactive
  optional: true
- id: usage-balance-dismiss
  selector: '[data-testid="usage-balance-dismiss"]'
  kind: interactive
  optional: true
- id: usage-balance-apply
  selector: '[data-testid="usage-balance-apply"]'
  kind: interactive
  optional: true
- id: usage-cost-open
  selector: '[data-testid="usage-cost-open"]'
  kind: interactive
  optional: true
- id: usage-cost-refresh
  selector: '[data-testid="usage-cost-refresh"]'
  kind: interactive
  optional: true
- id: usage-cost-provider
  selector: '[data-testid="usage-cost-provider"]'
  kind: interactive
  optional: true
- id: usage-cost-project
  selector: '[data-testid="usage-cost-project"]'
  kind: interactive
  optional: true
- id: usage-cost-from
  selector: '[data-testid="usage-cost-from"]'
  kind: interactive
  optional: true
- id: usage-cost-until
  selector: '[data-testid="usage-cost-until"]'
  kind: interactive
  optional: true
- id: usage-cost-route-direct
  selector: '[data-testid="usage-cost-route-direct"]'
  kind: interactive
  optional: true
- id: usage-cost-route-app
  selector: '[data-testid="usage-cost-route-app"]'
  kind: interactive
  optional: true
- id: usage-cost-route-manual
  selector: '[data-testid="usage-cost-route-manual"]'
  kind: interactive
  optional: true
- id: usage-cost-route-manual-url
  selector: '[data-testid="usage-cost-route-manual-url"]'
  kind: interactive
  optional: true
- id: usage-cost-review
  selector: '[data-testid="usage-cost-review"]'
  kind: interactive
  optional: true
- id: usage-cost-send
  selector: '[data-testid="usage-cost-send"]'
  kind: interactive
  optional: true
- id: usage-cost-cancel
  selector: '[data-testid="usage-cost-cancel"]'
  kind: interactive
  optional: true
- id: usage-cost-clear
  selector: '[data-testid="usage-cost-clear"]'
  kind: interactive
  optional: true
- id: usage-cost-hint
  selector: '[data-testid="usage-cost-hint"]'
  kind: display
  optional: true
- id: usage-cost-target
  selector: '[data-testid="usage-cost-target"]'
  kind: display
  optional: true
- id: usage-cost-status
  selector: '[data-testid="usage-cost-status"]'
  kind: display
  optional: true
- id: usage-cost-progress
  selector: '[data-testid="usage-cost-progress"]'
  kind: display
  optional: true
- id: usage-cost-results
  selector: '[data-testid="usage-cost-results"]'
  kind: display
  optional: true
- id: usage-cost-exercise
  selector: '[data-testid="usage-cost-exercise"]'
  kind: display
  optional: true
- id: usage-cost-error
  selector: '[data-testid="usage-cost-error"]'
  kind: display
  optional: true
- id: usage-cost-key
  selector: '[data-testid="usage-cost-key"]'
  kind: interactive
  optional: true
- id: usage-billing-history
  selector: '[data-testid="usage-billing-history"]'
  kind: interactive
  optional: true
- id: usage-billing-history-status
  selector: '[data-testid="usage-billing-history-status"]'
  kind: display
  optional: true
- id: usage-billing-conversion
  selector: '[data-testid="usage-billing-conversion"]'
  kind: display
  optional: true
- id: usage-billing-page
  selector: '[data-testid="usage-billing-page"]'
  kind: display
  optional: true
- id: usage-billing-next
  selector: '[data-testid="usage-billing-next"]'
  kind: interactive
  optional: true
- id: usage-billing-hide
  selector: '[data-testid="usage-billing-hide"]'
  kind: interactive
  optional: true
- id: usage-billing-statement
  selector: '[data-testid="usage-billing-statement"]'
  kind: interactive
  optional: true
- id: usage-billing-import
  selector: '[data-testid="usage-billing-import"]'
  kind: interactive
  optional: true
- id: usage-billing-status
  selector: '[data-testid="usage-billing-status"]'
  kind: display
  optional: true
- id: usage-pricing-refresh
  selector: '[data-testid="usage-pricing-refresh"]'
  kind: interactive
- id: usage-pricing-stale-banner
  selector: '[data-testid="usage-pricing-stale-banner"]'
  kind: display
  optional: true # only for stale or unverified price tables
- id: usage-pricing-retry
  selector: '[data-testid="usage-pricing-retry"]'
  kind: interactive
  optional: true # only when the pricing warning is displayed
- id: fleet-diff-viewed-toggle
  selector: '[data-testid="fleet-diff-viewed-toggle"]'
  kind: interactive
- id: fleet-approval-transfer
  selector: '[data-testid="fleet-approval-transfer"]'
  kind: interactive
- id: fleet-settings-scan-dir
  selector: '[data-testid="fleet-settings-scan-dir"]'
  kind: interactive
- id: fleet-settings-scan-refresh
  selector: '[data-testid="fleet-settings-scan-refresh"]'
  kind: interactive
  optional: true
- id: fleet-settings-scan-resume
  selector: '[data-testid="fleet-settings-scan-resume"]'
  kind: interactive
  optional: true
- id: fleet-settings-scan-browse
  selector: '[data-testid="fleet-settings-scan-browse"]'
  kind: interactive
  optional: true
- id: fleet-settings-scan-unverified
  selector: '[data-testid="fleet-settings-scan-unverified"]'
  kind: display
  optional: true
- id: fleet-settings-scan-progress
  selector: '[data-testid="fleet-settings-scan-progress"]'
  kind: display
  optional: true
- id: fleet-settings-scan-directory-state
  selector: '[data-testid="fleet-settings-scan-directory-state"]'
  kind: display
  optional: true
- id: fleet-settings-scan-run
  selector: '[data-testid="fleet-settings-scan-run"]'
  kind: interactive
- id: fleet-settings-scan-cancel
  selector: '[data-testid="fleet-settings-scan-cancel"]'
  kind: interactive
  optional: true # only while the real import is running; deferred IPC mount test covers it
- id: fleet-settings-scan-status
  selector: '[data-testid="fleet-settings-scan-status"]'
  kind: display
- id: fleet-settings-pricing-route
  selector: '[data-testid="fleet-settings-pricing-route"]'
  kind: interactive
- id: fleet-settings-pricing-proxy-url
  selector: '[data-testid="fleet-settings-pricing-proxy-url"]'
  kind: interactive
- id: fleet-settings-pricing-endpoint
  selector: '[data-testid="fleet-settings-pricing-endpoint"]'
  kind: interactive
  optional: true
- id: fleet-settings-pricing-refresh
  selector: '[data-testid="fleet-settings-pricing-refresh"]'
  kind: interactive
- id: fleet-plan-approval-card
  selector: '[data-testid="fleet-plan-approval-card"]'
  kind: display
- id: fleet-plan-approve
  selector: '[data-testid="fleet-plan-approve"]'
  kind: interactive
- id: fleet-plan-cancel
  selector: '[data-testid="fleet-plan-cancel"]'
  kind: interactive
- id: fleet-handoff-injected
  selector: '[data-testid="fleet-handoff-injected"]'
  kind: display
- id: fleet-p3-controls
  selector: '[data-testid="fleet-p3-controls"]'
  kind: display
- id: fleet-p3-ssh-switch
  selector: '[data-testid="fleet-p3-ssh-switch"]'
  kind: interactive
- id: fleet-p3-im-switch
  selector: '[data-testid="fleet-p3-im-switch"]'
  kind: interactive
- id: fleet-p3-mcp-switch
  selector: '[data-testid="fleet-p3-mcp-switch"]'
  kind: interactive
- id: fleet-p3-ssh-panel
  selector: '[data-testid="fleet-p3-ssh-panel"]'
  kind: display
- id: fleet-p3-ssh-env-id
  selector: '[data-testid="fleet-p3-ssh-env-id"]'
  kind: interactive
- id: fleet-p3-ssh-host
  selector: '[data-testid="fleet-p3-ssh-host"]'
  kind: interactive
- id: fleet-p3-ssh-port
  selector: '[data-testid="fleet-p3-ssh-port"]'
  kind: interactive
  optional: true
- id: fleet-p3-ssh-account
  selector: '[data-testid="fleet-p3-ssh-account"]'
  kind: interactive
- id: fleet-p3-ssh-fingerprint
  selector: '[data-testid="fleet-p3-ssh-fingerprint"]'
  kind: interactive
- id: fleet-p3-ssh-root
  selector: '[data-testid="fleet-p3-ssh-root"]'
  kind: interactive
- id: fleet-p3-ssh-vault-ref
  selector: '[data-testid="fleet-p3-ssh-vault-ref"]'
  kind: interactive
- id: fleet-p3-ssh-executor-path
  selector: '[data-testid="fleet-p3-ssh-executor-path"]'
  kind: interactive
- id: fleet-p3-ssh-refresh
  selector: '[data-testid="fleet-p3-ssh-refresh"]'
  kind: interactive
- id: fleet-p3-ssh-register
  selector: '[data-testid="fleet-p3-ssh-register"]'
  kind: interactive
- id: fleet-p3-ssh-list
  selector: '[data-testid="fleet-p3-ssh-list"]'
  kind: display
  optional: true
- id: fleet-p3-ssh-item
  selector: '[data-testid^="fleet-p3-ssh-item-"]'
  kind: display
  aliases:
  - '[data-testid="fleet-p3-ssh-item-env-qa-1"]'
- id: fleet-p3-im-panel
  selector: '[data-testid="fleet-p3-im-panel"]'
  kind: display
- id: fleet-p3-im-policy-id
  selector: '[data-testid="fleet-p3-im-policy-id"]'
  kind: interactive
- id: fleet-p3-im-platform
  selector: '[data-testid="fleet-p3-im-platform"]'
  kind: interactive
  optional: true
- id: fleet-p3-im-channels
  selector: '[data-testid="fleet-p3-im-channels"]'
  kind: interactive
- id: fleet-p3-im-senders
  selector: '[data-testid="fleet-p3-im-senders"]'
  kind: interactive
- id: fleet-p3-im-approvers
  selector: '[data-testid="fleet-p3-im-approvers"]'
  kind: interactive
- id: fleet-p3-im-templates
  selector: '[data-testid="fleet-p3-im-templates"]'
  kind: interactive
- id: fleet-p3-im-template-repos
  selector: '[data-testid="fleet-p3-im-template-repos"]'
  kind: interactive
- id: fleet-p3-im-refresh
  selector: '[data-testid="fleet-p3-im-refresh"]'
  kind: interactive
- id: fleet-p3-im-save
  selector: '[data-testid="fleet-p3-im-save"]'
  kind: interactive
- id: fleet-p3-im-list
  selector: '[data-testid="fleet-p3-im-list"]'
  kind: display
  optional: true
- id: fleet-p3-im-item
  selector: '[data-testid^="fleet-p3-im-item-"]'
  kind: display
  aliases:
  - '[data-testid="fleet-p3-im-item-pol-qa-1"]'
- id: fleet-p3-mcp-panel
  selector: '[data-testid="fleet-p3-mcp-panel"]'
  kind: display
- id: fleet-p3-mcp-status
  selector: '[data-testid="fleet-p3-mcp-status"]'
  kind: display
- id: fleet-p3-mcp-token-once
  selector: '[data-testid="fleet-p3-mcp-token-once"]'
  kind: display
- id: fleet-p3-mcp-token-dismiss
  selector: '[data-testid="fleet-p3-mcp-token-dismiss"]'
  kind: interactive
- id: fleet-p3-mcp-subject
  selector: '[data-testid="fleet-p3-mcp-subject"]'
  kind: interactive
- id: fleet-p3-mcp-mode
  selector: '[data-testid="fleet-p3-mcp-mode"]'
  kind: interactive
  optional: true
- id: fleet-p3-mcp-run-ids
  selector: '[data-testid="fleet-p3-mcp-run-ids"]'
  kind: interactive
- id: fleet-p3-mcp-project-roots
  selector: '[data-testid="fleet-p3-mcp-project-roots"]'
  kind: interactive
- id: fleet-p3-mcp-ttl-hours
  selector: '[data-testid="fleet-p3-mcp-ttl-hours"]'
  kind: interactive
  optional: true
- id: fleet-p3-mcp-refresh
  selector: '[data-testid="fleet-p3-mcp-refresh"]'
  kind: interactive
- id: fleet-p3-mcp-issue
  selector: '[data-testid="fleet-p3-mcp-issue"]'
  kind: interactive
- id: fleet-p3-mcp-list
  selector: '[data-testid="fleet-p3-mcp-list"]'
  kind: display
  optional: true
- id: fleet-p3-mcp-item
  selector: '[data-testid^="fleet-p3-mcp-item-"]'
  kind: display
- id: fleet-p3-mcp-revoke
  selector: '[data-testid^="fleet-p3-mcp-revoke-"]'
  kind: interactive
- id: fleet-mobile-devices
  selector: '[data-testid="fleet-mobile-devices"]'
  kind: display
- id: fleet-mobile-empty
  selector: '[data-testid="fleet-mobile-empty"]'
  kind: display
  optional: true
- id: fleet-task-item
  selector: '[data-testid^="fleet-task-item-"]'
  kind: interactive
  aliases:
  - '[data-testid="fleet-task-item-T-141"]'
  - '[data-testid="fleet-task-item-T-142"]'
  - '[data-testid="fleet-task-item-T-143"]'
  - '[data-testid="fleet-task-item-T-145"]'
  - '[data-testid="fleet-task-item-T-146"]'
- id: fleet-diff-line
  selector: '[data-testid^="fleet-diff-line-"]'
  kind: interactive
  aliases:
  - '[data-testid="fleet-diff-line-41"]'
  - '[data-testid="fleet-diff-line-43"]'
  - '[data-testid="fleet-diff-line-44"]'
  - '[data-testid="fleet-diff-line-45"]'
- id: agents-sidebar-run
  selector: '[data-testid="agents-sidebar"] > div:last-child > button:nth-of-type(2)'
  kind: interactive
- id: fleet-clear-search
  selector: '[data-testid="fleet-feed-list"] button[aria-label="Clear search"]'
  kind: interactive
- id: fleet-local-inspect
  selector: '[data-testid="fleet-local-inspect"]'
  kind: interactive
- id: fleet-run-context
  selector: '[data-testid="fleet-run-context"]'
  kind: display
- id: fleet-run-details
  selector: '[data-testid="fleet-run-details"]'
  kind: interactive
- id: fleet-run-modal
  selector: '[data-testid="fleet-run-modal"]'
  kind: display
- id: fleet-run-close
  selector: '[data-testid="fleet-run-close"]'
  kind: interactive
- id: fleet-back-to-list
  selector: '[data-testid="fleet-back-to-list"]'
  kind: interactive
- id: fleet-group
  selector: '[data-testid="fleet-group"]'
  kind: display
- id: fleet-filter-blocked
  selector: '[data-testid="fleet-filter-blocked"]'
  kind: interactive
- id: fleet-plan-scope
  selector: '[data-testid="fleet-plan-scope"]'
  kind: display
- id: fleet-approval-impact
  selector: '[data-testid="fleet-approval-impact"]'
  kind: display
- id: fleet-changes
  selector: '[data-testid="fleet-changes"]'
  kind: interactive
- id: fleet-thread
  selector: '[data-testid="fleet-thread"]'
  kind: interactive
- id: fleet-diff-discard
  selector: '[data-testid="fleet-diff-discard"]'
  kind: interactive
- id: fleet-context-task-T-142
  selector: '[data-testid="fleet-context-task-T-142"]'
  kind: interactive
- id: fleet-context-usage
  selector: '[data-testid="fleet-context-usage"]'
  kind: interactive
- id: fleet-pinned-commit
  selector: '[data-testid="fleet-pinned-commit"]'
  kind: display
- id: fleet-dependencies
  selector: '[data-testid="fleet-dependencies"]'
  kind: display
-->

Agents / Crew 各入口（Home、Agents 侧栏与 Ctrl/Cmd+K 命令面板）打开 Fleet Feed 编排工作台，支持新建运行、审批与问答、Diff 评审标注、运行时并发槽位设置与用量费用面板；全局 Ctrl/Cmd+K 命令面板仍可检索工作区、会话与工具动作并执行跳转。

`TC-AGENT-030` 保留用量范围、来源、代理与扫描流程，并通过独立 `fleetFixture=usage-pricing` 验证价表来源未验证的提示、未知总额/模型价格、独立 provider reported cost 及重试和清空价格 endpoint 后恢复刷新。价表来源未验证或过期的提示复用原 pricing banner；Core 独立回归验证响应上限/版本/币种/溢出与未知预算保留、provider reported cost 迟到结转、无参数重试与显式清空路由的差异；浏览器估算展示不证明真实外部价格或账单身份。现有 policy/dependencies 中的精确 ID 保持不变。

R40：`TC-AGENT-015` R4 验证取消计划历史明确说明不具备继续执行授权，不出现 Retry 或旧批准入口；Core 同时核对旧取消数据、过期 PR 修订计划、已批准执行失败后的新 attempt 与窄化 scope 保留，以及 Vault/epoch/冻结在 writer 等待中的变化。

R43：`TC-AGENT-030` R5 增加清空 endpoint 后返回原筛选的可见结果，定向 store 回归检查交错响应不覆盖新状态；Core 复核持久化刷新路由版本、请求代次、实时 Vault 与不可变历史有效窗口。

R47：`TC-AGENT-030` 原有浏览器流程与精确控件保持不变；新增 native external 核对项，真实 Core 回环 HTTP 回归覆盖独立 Settings 保存/禁用/切换及 A→B→A 代次、旧响应与新响应乱序、显式自定义代理的合法请求。真实 Settings 控件与并发 Fleet 刷新的托管验收仍单独保留。


R78 由 `TC-AGENT-005` R3 核对同一派发的多张审批单、边界按钮和只拒绝当前目标。

R145–R146 由 `TC-AGENT-039` 核对 Windows 批量迁移提示，`TC-AGENT-013` 要求完整目录、旧确认、分批保护和实际 CLI 的原生回执。

R217–R220 `TC-AGENT-013`、`TC-AGENT-036` 分别登记私有快照替换、中断回滚、原 WAL 保留和冻结历史。完整归档、三端重启与 Windows 句柄需要相同版本的原生回执。

R190–R193 `TC-AGENT-013` 关联实际驻留续租和更换登录的配套 CLI 用例。`TC-AGENT-050`、`TC-AGENT-051`、`TC-AGENT-061` 分别要求独立核对双受众、原审批期限和终端撤权。

R531–R535 的 TC-AGENT-137 覆盖普通签发方、签发方主动领号、领号后撤销、本人确认、原始页摘要及回执核对。原生三端 CLI、独立密钥、原登录与真实受权通道另验。

R526–R530 的 TC-AGENT-136 覆盖归档任务中仅剩 Git 登记的工作树、受限缺失、分步许可、保全撤回、冲突及再次比对。Git、Vault、存储卷、进程退出、权限和备份还原需另取托管证据。

R521–R525 的 TC-AGENT-135 逐项核对限时单页接收、本人复核、撤销、正常入账与回执不确定时的进度重读。浏览器仅提供签发方到达示例。真实签发、私有传输、跨进程、系统身份及账本另验。

R516–R520 的 TC-AGENT-134 核对历史 previous-agent 目录的当前权限、明确单份预览、清除、切页与失败保护。真实历史来源、Windows SID/LUID、主窗口锁定、离线 ACL 收紧、同源 CLI 与三次轮换仍需另取证据。

R511–R515 的 TC-AGENT-133 针对原账号所有匹配本机运行的精确策略，逐项批准同一项目的 2–16 个出资运行、账号、共享限额与在途冻结。真实派发与结算另取证。

R506–R510 的 TC-AGENT-132 单独批准和逐项核对最多 16 个 Redis 整数计数器。未知取消不重发。实际 TLS、服务端角色、七组完整性场景和独立领取需托管实测。

R501–R505 的 TC-AGENT-131 区分 ACP v1 原驻留进程待批、决定已保存、已写入、监督补写、未确认和受阻，在切换任务后核对原计数及不重发提示。真实进程、原生管道、Vault、租约和撤回须另取托管及获准提供商证据。

R496–R500 的 TC-AGENT-130 核对原币、原始汇率生效时间、签名毛额、净额与两次独立取整。伪造换算拒绝整页，更正、Vault 重锁、重启与真实签发另取证。

R491–R495 的 TC-AGENT-129 覆盖设置内 Windows 暂存权限诊断、独立预览指引、重新复核、拒绝陈旧同意与撤回。原生登录、离线三项权限、既有指令、CLI、真实主窗口和重启仍需托管取证。

R486–R490 的 TC-AGENT-128 仅核对同一 Run 精确复合策略的账户和原始签名发票。通配计划保持旧入口。覆盖逐页核验、同意撤回、金额变更和冻结审批。实际签发、原派发、重启与结算另取证。

R481–R485 的 TC-AGENT-127 覆盖原归档目标、保留现场分类、读取与保全两次确认、撤回、差异、回执和再次核验。Unix 实际 Git、Vault、备份、重启、进程终态和操作系统权限须另取托管证据。

R476–R480 的 TC-AGENT-126 覆盖独立 MySQL 普通索引、键列数和主键名称的单独计划和授权。范围不全、代理和取消证据分开显示。受限角色、真实 TLS 实例及一次性交付需托管核验。

R471–R475 的 TC-AGENT-125 覆盖独立授权的多级混合历史、结束项及原层数与当前控制分列、旧决定清除、实时候选终态计数错配拒绝和未确认结果。真实进程回收、逐层终态与屏障、原生权限、正确所属会话取消及最终资源回收需托管和获准真实来源取证。

R466–R470 的 TC-AGENT-124 将 PostgreSQL 指定普通索引和列元数据的计划、目标核对及取消分开。完整键列、授权、取消、重连与交付需要托管的独立 TLS 会话和配对 CLI 取证。

R461–R465 的 TC-AGENT-123 覆盖逐户异步账期连续性、本机手填上限和日期、逐户授权、保留冻结、重新核验、分段取消与预算真实回执约束。浏览器使用隔离样例，实际签发方、进程、授权撤销及持久化待原生取证。

R456–R460 的 TC-AGENT-122 验证失败 GitHub Actions 任务日志的单次审批、区间长度、过滤结果、超额拒绝及撤回。访问和范围响应仍需获准测试仓库及原生托管证据。

R451–R455 的 TC-AGENT-121 覆盖 ACP v2 多级子会话独立批准、重连汇总与活动根计数、完整所属路径、等待下级的非操作会话、错误父级拒绝和深层取消确认。真实命名空间、逐会话回放、旧进程退出、正确子会话路由及最终清理仍待托管与获准真实程序证据。

R446–R450 的 TC-AGENT-120 核对 PR 反馈的独立授权、短文本过滤、三类分页、变更和撤回。真实凭据、原生主窗口、GitHub 及大规模分页另验。

R441–R445 的 TC-AGENT-119 覆盖 ACP v2 混合后台重连的独立授权、已结束数与活动数分列、重新选择取消目标、Esc 撤回及未确认结果。托管与获准真实程序仍须证明旧进程退出、完整历史终态、逐项身份和新取消权。

R436–R440 的 TC-AGENT-118 覆盖已关注 PR 的独立手动读取、专用代理、目标和到期复核、取消、状态变化及旧页拒绝。实际只读授权、网络、限流、Vault 和旧计划撤销另需同源验收。

R431–R435 的 TC-AGENT-117 覆盖 macOS WASI 多选公开文本的逐项同意、内存副本提示、取消、撤回和错摘要拒绝。匹配源码的双架构真实签名辅助程序、系统选择器、隔离边界、Vault 撤销与正式离线程序均待托管验收。

R426–R430 的 TC-AGENT-116 覆盖原任务中关注的 PR 检查分页、当前提交与其他评审分列、错误和旧页撤回。真实 IPC、轮询回执、Vault 及 GitHub 接口行为需独立取证。

R421–R425 的 TC-AGENT-115 覆盖 Windows LPAC 受审临时副本的可选主窗口多选、逐项同意、撤销、错摘要和最终批准。真实文件选择、受保护 DACL、LPAC 逐项读取、Vault 锁定终止与 Job 清理待同提交托管证据。

R416–R420 的 TC-AGENT-114 检查多文件离线构建或测试的独立计划、附加文件限制、顺序与摘要、拒绝和重新核对。原 TC-AGENT-054 仍只允许单个文件。真实命令、隔离与退出回执另需 Linux 托管取证。

R411–R415 的 TC-AGENT-113 覆盖同一本机预算下不同签发方、账户和 UTC 账期的原币核对，区分观察后收费、抵扣差额和在途未决。保留日期审批，核对大批量定时账期取消、错配重试、缺失和超限。真实授权、签名原件、原生撤权及持续交付仍待取证。

R406–R410 的 TC-AGENT-112 覆盖模型响应计量、原登录用量、本机日志与账单分列，缺失、错配、翻页、切换提供商及取消。真实 Claude 和 Codex 计量与已签账单仍需授权验证。

R401–R405 的 TC-AGENT-111 覆盖 ACP v2 后台重连策略、断线后保留执行槽、重查取消目标和首轮与后续回合的只读计划撤销。真实旧进程树退出、顺序重放、同计数换身份拒绝、目标取消与逐项结束仍需托管及获准真实提供商取证。

R396–R400 的 TC-AGENT-110 核对上次中断的完整还原暂存、文件数和字节、原归档与再次明确同意、取消与重新打开、密码校验及文件被替换后的保护。实际文件、进程重启和权限另需托管取证。

R391–R395 的 TC-AGENT-109 覆盖设置中 Agent 安全副本权限提示、仅本人主窗口归档复核、取消返回原归档、Vault 主密码与过期选择撤回。Windows ACL、登录身份、断点恢复、真实 CLI 和重启仍需托管取证。

R386–R390 的 TC-AGENT-108 覆盖公开章节相邻链接、起点改选、方向与双网址确认、单次交付、撤回及替换拒绝。实际文本浏览器进程、网络和工作者领取仍需托管取证。

R381–R385 的 TC-AGENT-107 覆盖主窗口按期间和来源核对已关联、未关联、关联冲突，拒绝错一 token 的回执、重读、空态和键盘切换。登录归属、扫描回滚、撤销恢复与原生锁定仍需托管取证。

R376–R380 的 TC-AGENT-106 覆盖独立的公开网页提纲、固定章节、单次复核、代理、撤回和页面替换拒绝。托管 Linux 隔离、受控网络和真实领取另行取证。

R371–R375 的 TC-AGENT-105 覆盖 Unix 独立的本地分支只读计划、主窗口单独确认、分页、撤回、替换拒绝与恢复。正式 Git 目录布局、实际授权链和原生输入仍待托管取证。

R366–R370 的 TC-AGENT-104 复核独立只读计划、固定模型选择、公开问题、交付确认、撤回及摘要错配。真实 CPU 推理、模型文件、隔离与单次 CLI 领取仍需托管实证。

R361–R365 的 TC-AGENT-103 覆盖 Linux 签名账户原始派发、跨预算回合去重、无用量、原币账单与美元结算、换代、限流账户核对和过期游标恢复。真实登录、撤权、持久化和原生输入仍待托管取证。

R356–R360 的 TC-AGENT-102 核对本机模型文件下载、固定摘要、单独代理、取消续传、重启提示、离线校验、文件移除和错误恢复。托管网络、真实模型文件和三端原生权限待取证。

R351–R355 的 TC-AGENT-101 覆盖独立跨来源日期核对、逐户同意与撤回、原币展示、同源旧入口拒绝混用、分段触发器核验和不一致时的手动回退。正式签名、逐笔凭证、Vault 撤销和持久化仍待托管取证。

R346–R350 的 TC-AGENT-100 核对本人归档清理清单、隔离保留、撤回、登记缺失及补记正向回执。托管 Git 用例另验 SQL 失败重开、替换保护与其他离线工作树。

R341–R345 的 TC-AGENT-099 核对 257 笔原币抵扣、主动停止、账单变化恢复及超限处理。受信报告、实际签名账单、撤销与迟到结算需托管取证。

R336–R340 的 TC-AGENT-098 核对单张导入、未确认回执原文保留、未知币种整页拒绝和刷新恢复。真实签发、原请求关联与结算仍需托管证据。

R331–R335 的 TC-AGENT-097 覆盖大账期总数、停止、重新核验、按账户复核、独立触发器和超出上限后的手动路径。真实账单、并发写入及 Vault 期间响应需托管取证。

R326–R330 的 TC-AGENT-096 复核主窗口单张 PNG、撤回、停止、文字过滤和清除。TC-MODULES-061 要求当前签名截图模块的离线识别、真实 IPC、重复领取与过早显示拒绝。原生选择器、锁定与停用仍须取证。

R321–R325 的 TC-AGENT-095 覆盖私有订阅报告的账户选择、等待、复核、撤回、确认、重复拒绝及历史回读。实际签发、目录和文件权限、同内容替换与重启须托管取证。

R316–R320 的 TC-AGENT-094 覆盖指定 ACP v2 程序的后续答复重连策略、切换执行者和撤回计划。实际回放顺序、执行槽、唤醒及账单须托管取证。

R311–R315 的 TC-AGENT-093 核对原运行已归档的独立定时预算、暂停中的 Webhook、多账户发生记录及独立批准。真实触发、派发凭证、账单与 Vault 撤权仍须托管取证。

R306–R310 的 TC-AGENT-092 核对单账户本地纯文本草稿、撤销编辑、失去回执后的独立核对与新建。真实签名宿主、无远端副本、无定时投递和锁定中断另取托管证据。

R301–R305 的 TC-AGENT-091 覆盖多账户签名账期复核、取消、重新选择、独立美元限额及 Run 和定时预算分开结转。逐笔签名账单、唯一终账回执与 Vault 重验需托管取证。

R296–R300 的 TC-AGENT-090 覆盖 WSL 注册名称的单次确认、取消重试、清理和焦点返回。真实注册信息、未启动发行版、Vault 撤权和 IPC 需在隔离的 Windows 账户取证。

R291–R295 的 TC-AGENT-089 覆盖限定时间的本地日历查询、拒绝、同步时间提示与清理。已归属的签名 Mail 缓存、撤销和禁止迁入数据需托管验证。

R286–R290 的 TC-AGENT-088 覆盖可选的邮件标识核对和单封正文的独立本人批准。真实 UIDVALIDITY 校验、收件箱变更与停用撤销需同 SHA 的签名模块和主窗口证据。

R280–R285 的 TC-AGENT-087 覆盖主窗口本地邮件标题、联系人、独立授权与清除。签名 Mail 宿主、账户身份、Vault 撤权和真实主窗口 IPC 分别取证。

R274–R279 的 TC-AGENT-086 覆盖 C++ 单文件定义、引用和重命名预览，检查位置、候选名称和取消。实际语言服务器、隔离、退出与配对 CLI 需托管原生证据。

R269–R273 的 TC-AGENT-085 覆盖独立列目录计划、收窄授权、翻页、切换路径、空结果与重试。Unix 工作树句柄与 CLI 撤权另取原生证据。

R264–R268 的 TC-AGENT-084 区分运行中终端主屏或备用屏快照与覆盖前的输出，检查撤回、切换任务和重新查看。真实 PTY 及 37 个程序版本需分别取证。

R259–R263 的 TC-AGENT-083 区分核对中、已重连和无法核实，检查重连选项与只读计划。真实进程、CLI 及原签名提供商仍需分别取证。

R254–R258 由 TC-AGENT-082 核对公开标题搜索、单条正文独立授权、撤回、过期、切换任务及计划取消。真实笔记、独立 CLI 和原生授权另行取证。

R250–R253 由 `TC-AGENT-081` 核对运行与独立定时预算的账单归属、日期选择隔离、在途确认以及定时任务状态不变。实际账单、原生派发和签发记录仍待取证。

R245–R249 由 `TC-AGENT-080` 核对签名账单本机收件箱、连续页序、账目试算、逐次授权、缺页与重开进度。实际签发人与三端文件身份另验。

R240–R244 由 `TC-AGENT-079` 核对 ACP v2 前台回合中断、Esc 返回、未确认回执及已登记状态。后台单项取消保留 `TC-AGENT-049`。逐次审批撤销、会话关闭、进程退出和执行槽另取托管证据。

R235–R239 由 `TC-AGENT-078` 核对只列举指定前缀的计划、页数与条目上限、本人授权、取消和回执失败。真实 MinIO、AWS S3、Azure Blob 权限和分页分别取证。

R231–R234 `TC-AGENT-077` 复核相邻签名账期、手动限额与在途确认，保留冻结和预警。账期签发及 SQLite 实际重启需独立原生证据。

R226–R230 `TC-AGENT-076` 要求原生主窗口验证空账本、无效输入、刷新重开与键盘焦点，不使用真实签名或凭据。

R226–R230 `TC-AGENT-075` 使用浏览器样例检查订阅权益的时点、抵扣差异、历史翻页与撤回复核。

R221–R225 `TC-AGENT-074` 检查离线 ACP 公开文本的复核、无效回执、独立确认和移除。TC-AGENT-065、066 保留默认纯任务模式。Windows 与 macOS 系统选择器、权限及程序实收文字另需托管证据。

R212–R216 `TC-AGENT-073` 原生 QA 主窗口用无效占位符检查复核、密钥字段、重开和取消，不提交读取请求。

R212–R216 `TC-AGENT-072` 用浏览器样例核对服务商范围、代理、取消、重开、UTC 日缺失、金额与失败。实际报表和网络需独立取证。

R207–R211 `TC-AGENT-071` 覆盖批量签名账单的来源及逐行校验、双向更正、取消、错序回执拒绝与重新确认。仅托管原生场景可核对到账、Vault 权限与写事务。

R202–R206 `TC-AGENT-070` 通过运行工具逐来源确认建立、暂停、续建、按选择检索、处理失效与删除。磁盘升级、备份清理、权限与原生输入需单独取证。

R198–R201 由 `TC-AGENT-069` 核对Azure Blob 的指定大小、摘要、本人授权与失败恢复。真实 TLS、内容和取消另验。

R198–R201 由 `TC-AGENT-068` 核对S3 单对象大小、预期桶所有者、前缀和撤销。实际服务授权及路由另取原生证据。

R194–R197 `TC-AGENT-067` 在运行工具中逐页核对旧账、分别检查追加与下调、翻页取消同意和续订回执。自动化、旧库迁移和真实签名修订需独立原生核验。

R186–R189 macOS 离线文字会话由 `TC-AGENT-066` 检查受限 WebAssembly 程序身份与两次审核。实际签名、进程组及拒绝证据需另取两种架构的原生回执。

R182–R185 Windows ACP v2 离线文字计划由 `TC-AGENT-065` 检查写权限清除、隔离声明、工具隐藏及审批前状态。真实 LPAC、管道、撤权与退出须另取 Windows 原生证据。

R178–R181 由 `TC-AGENT-064` 核对SFTP 文件大小、预期摘要、只读授权和失败恢复。真实远端权限、链接及撤销另验。

R178–R181 由 `TC-AGENT-063` 核对SSH 指纹变化、独立版本比对授权与撤回。真实主机和 SSH 退出另验。

R174–R177 由 `TC-AGENT-062` 核对归档 Git 引用的实际目标、归属登记、已有引用保护、缺失登记和无回执时的恢复。条件删除、原生磁盘和真实 Git 事务另验。

R170–R173 由 `TC-AGENT-061` 核对 PTY 追加行上限、逐行预览、取消及不明回执。隔离、真实输入、额度和退出需单独原生取证。

R166–R169 由 `TC-AGENT-060` 核对暂定响应进度、过期回执和取消失败。两种真实供应商、配对 CLI、流式工具和权限撤销须取得独立原生证据。

R162–R165 由 `TC-AGENT-059` 核对供应商账户限流、单次核验许可与独立请求审批。真实 429、额度、凭据换代和实际调用须用专属测试条件取证。

R158–R161 由 `TC-AGENT-058` 核对本地自然日、来源筛选、费用未知与真实零、键盘选择及拒绝旧结果。跨时区、账本真值和系统键盘另取原生证据。

R154–R157 由 `TC-AGENT-057` 核对用量导入中断、目录选择、重新校验和拒绝后恢复。真实目录读写、跨窗口、取消、Vault 锁定和提交中断须取得托管证据。

R150–R153 由 `TC-AGENT-056` 核对检查点配额、旧引用和新树、撤销及替换失败。真实 Git 引用事务、临时索引和恢复必须取得托管证据。

R147–R149 由 `TC-AGENT-055` 核对私有撤销副本的保留期、单项删除和缺失登记。中断重开、写入者、备份排除、Vault 与真实文件结果须取得独立原生证据。

R141–R144 由 `TC-AGENT-054` 核对工作树单文件构建、测试、审批、撤销和未确认状态。Linux 真实进程、网络隔离、停止与退出码领取需独立托管证据。

R136–R138 由 `TC-AGENT-053` 核对 Redis 键清单及布尔开关两种申请，要求独立授权、目标与领取。真实 TLS、受限账号、服务器授权与撤销仍需托管证据。

R133–R135 由 `TC-AGENT-052` 覆盖 MySQL 独立列权限与主机、版本、服务器身份和证书确认。原生实例权限、取消回应和再次连接另行取证。

R129–R132 由 `TC-AGENT-051` 核对独立 PostgreSQL 列元数据的任务权限、会话、代理和逐次审批。私有 TLS 会话、取消确认、一次领取和 Vault 锁定需独立托管验收。

R125–R128 由 `TC-AGENT-050` 核对只读协调计划、两笔预留、审批回执、刷新与取消。内部 MCP 专用租约、换代和真实受管 Agent 需独立取证。

R122–R124 由 `TC-AGENT-049` 核对 ACP v2 单项取消、子会话前台范围、放弃决定、未知回执、切换与槽位保留。托管单独核对实时能力、权限撤回、分层回放和终止证明。

R119–R121 由 `TC-AGENT-048` 核对独立只读 PTY 计划、人工确认和取消、输出提示与真退出分离、错误回执及切换后清理。另需 Linux 各版本实机与工具隔离证据。

R117–R118 由 `TC-AGENT-047` 核对宿主预置的 ACP v2 名称、版本、切换和待审批计划。程序摘要、握手与跨代复用需原生签收。

R115–R116 由 `TC-AGENT-046` 核对 ACP v2 后台分类数量、缺失清单、切换任务及停止范围。实际同步、关闭与进程树退出另需原生取证。

R113–R114 由 `TC-AGENT-045` 核对本人预约指定签名凭据、撤销、失败重读和当前账户保留。到期切换、撤权与历史归属需独立原生取证。

R110–R112 由 `TC-AGENT-044` 复核 Codex Responses 的目标、禁用存储与工具、只读计划及切换 Agent 时清空审批。另需独立托管登录、跨进程拒绝、真实模型两轮与账单上界证据。

R98–R100 由 `TC-AGENT-041` 和 `TC-AGENT-042` 核对只读分析、外发正文、浏览器禁用密钥输入、取消和失败恢复。签名账户、隔离网络、代理、一次性审批和撤权另需真实 Linux 原生证据。

R96–R97 由 `TC-AGENT-040` 核对受管账户选择、取消、未确认结果和服务商切换。实际提供方凭据、按派发和定时任务的归属须托管核对。

R94–R95 由 `TC-AGENT-039` 核对权限提示与写入占用的区分，`TC-AGENT-013` 登记真实 Windows 目录迁移、不同意时保持原状和重启后的 WAL 私有继承。

R92–R93 由 `TC-AGENT-038` 核对原预留和未决费用、再次同意、结转预警与关账历史。真实退出和对账前禁止派发与恢复，另须匹配原生回执。

R82 由 `TC-AGENT-035` R18 验证迟到更正后拒绝原确认、重读并重新确认。`TC-AGENT-033` 另需真实写事务与单次归档证据。

R81 由 `TC-AGENT-035` R17 验证关闭周期的限额、已结算与迟到金额，历史预警与本期状态分开呈现。

R80 由 `TC-AGENT-013` 登记离线 CLI 证明预览及清理，需独立运行时目录、旧布局和当前私有分桶、链接保全、重复执行与权限回执。

R79 由 `TC-AGENT-035` R16 验证本期曾达 80% 的提示和新周期清除提示。真实结算、更正、重启与实时通知需同版本托管验证。

R74–R77 由 `TC-AGENT-030` 核对凭据实例换代，`TC-AGENT-035` R15 验证提案权限的申请、明确同意与收窄，`TC-AGENT-033` 和 `TC-MOBILE-003` 核对主窗口逐次审批、文件身份与非主窗口隔离。

R69–R73 由 `TC-AGENT-030` 核对发布配置摘要与签发方，`TC-AGENT-013` 复核过期请求证明与重启查阅，`TC-AGENT-008` R4 检查请求号校验、键盘提交与三类回执，`TC-AGENT-015` 核对单工作树清理和离线工作树保留，`TC-AGENT-033` 核对文档撤销中断后的只读状态。

R52–R68 接续覆盖由 `TC-AGENT-013` 核对 Windows 私有数据库与重开、CLI 版本及契约配对、结算后只查最小回执与恢复时重核已执行的清理，`TC-AGENT-008` 核对快捷命令的路径展示、独立确认和移除，`TC-AGENT-033` 的原生外部核对项记录同一文件的单次批准撤销，`TC-AGENT-015` 核对归档清理预览、受管会话及扫描游标单列、无法核实项单独计数、取消与停止，`TC-AGENT-030` 核对签名价表与发票，`TC-AGENT-035` 核对复合预算和定时执行，`TC-AGENT-036` 核对从冻结历史另建待批计划。`TC-AGENT-033` 的原生命令和权限上限保留。独立的 `qa-orchestration.yml` 必须提供同源 CLI 委派、ACP v2 协议、真实私有凭据约束和 1/3/5 Worker 取消及回收的日志。浏览器模拟、单元测试或静态审计均不能代替这些证据。

`TC-AGENT-035` R12 使用同一隔离内存 fixture 验证原 Run 已归档的独立触发器仍可从全局定时任务管理器选择、暂停/恢复、读取和更改自身聚合预算。真实已归档触发器的持久化、owner 隔离、周期续订及无人值守凭据准入由 Core 回归及托管证据独立验证。

`TC-AGENT-035` R9 校验 Run Tools 预算日期、无权读取真实状态时不出现续订/同意/历史费用/迟到费用或伪造回执；R10 使用完全隔离的 `fleetFixture=budget-renewal` 内存合成账本，通过真实控件读取已结束周期、填写日期、明确确认、修改使旧同意失效、续订并重开核对保留的历史费用与迟到结转。挂载测试 `FleetBudgetCycles` 另校验精确 scope/周期、未决费用阻断、重读/修改后同意失效、迟到响应和匹配归档回执。R11 另对独立 `trigger:cron-<run>` 预算与原 Run 预算分别读取、续订及回查，切换身份必须重新读取状态。真实归档与预算结转由 Core 及托管证据独立验证。

工作区普通目录复用完整编辑器、LSP 与全局外观设置：`TC-WS-034`（browser），`TC-WS-035`（native、真实 Java LSP 与磁盘）。

普通文件 workspace 浏览与编辑：`TC-WS-036`（browser），`TC-WS-037`（native 复制与磁盘保存）；保留递归搜索、源码视图和完整编辑器，顶部仅保留当前文件 Git 差异入口。

隐藏编辑器布局恢复：`TC-WS-038`（browser/native），通过用户入口隐藏 Project、切换到终端、从 Home 重载并恢复，保留草稿、活动标签及工具窗口；覆盖零尺寸面板注册顺序导致的崩溃。

共享面板组件升级回归 `TC-WS-039` 在 Browser 和 Native 核对嵌套分栏、Documentation、侧栏拖动、终端隐藏、大预览、重载和隧道管理器标签切换。断言草稿及编辑器所有权，并检查未捕获异常、未处理的 Promise、React 根错误及崩溃页。安装 MFA 的场景由 `TC-MODULES-102` 核对相同的标签激活和关闭操作。

TC-WS-075 adds native Home source-to-document activation coverage for the real `workspace_execution_model` command. It retains the 150ms frame and 1500ms content/highlight budgets, exact public contents and editor reuse; TC-WS-073/074 also reject automatic execution-model scans for ordinary folders.

TC-WS-077 protects virtual explorer rows in browser/native: bounded DOM rows, Home/End and offscreen ArrowUp selection without activation, actual file opening, search/reset, list view and reverse name sorting. Cold/warm frame budgets remain unchanged in TC-WS-073/074.

TC-WS-078 protects application menu ownership after ordinary-file activation: Close availability before/after the first and last file, a contributed Save with saved-content reopen, and release of the closed editor menu. Browser covers the renderer entry; native menu state and store-subscription cleanup have mounted contracts, with current-source hosted activation performance still gated by TC-WS-064/073.

## 移动端远程控制面

### P0 独立 Mobile Web 与实例移动服务 🟡

<!-- feature
id: F-MOBILE-1
status: partial
area: mobile/control-plane
components: [MobileServiceSettings, MobileHostSettings, MobileWeb, MobileRuntime]
files:
  - src-tauri/src/mobile/desktop/capture.rs
  - src-tauri/src/capture/
  - src-tauri/crates/taomni-capture/src/permissions.rs
  - src/components/settings/MobileServiceSettings.tsx
  - src/components/settings/MobileHostSettings.tsx
  - src/lib/mobileListener.ts
  - src-tauri/src/mobile/listener_policy.rs
  - src-tauri/src/mobile/mod.rs
  - src-tauri/src/mobile/server.rs
  - src-tauri/src/mobile/streams.rs
  - src-tauri/src/mobile/pty_broker.rs
  - src-tauri/src/mobile/agent_view.rs
  - src-tauri/src/mobile/file_view.rs
  - src-tauri/src/mobile/session_open.rs
  - src/layouts/main/useMobileBridge.ts
  - mobile-web/src/App.tsx
  - mobile-web/src/TerminalView.tsx
  - mobile-web/src/TaskView.tsx
  - mobile-web/src/PairForm.tsx
  - mobile-web/src/InstanceView.tsx
  - mobile-web/src/OrchestrationPanel.tsx
  - mobile-web/src/WorkspaceActions.tsx
  - mobile-web/src/orchDrafts.ts
  - src-tauri/src/mobile/orchestration_routes.rs
  - src-tauri/src/mobile/orchestration_git.rs
  - src-tauri/src/mobile/orchestration_workspace.rs
  - src-tauri/src/mobile/orchestration_commit.rs
  - src-tauri/src/mobile/orchestration_clone.rs
  - src-tauri/src/mobile/orchestration_clone_command.rs
  - src-tauri/src/mobile/auth.rs
  - src-tauri/src/mobile/settings.rs
  - mobile-web/src/SavedSessionsPanel.tsx
  - mobile-web/src/SessionResults.tsx
  - mobile-web/src/TerminalComposer.tsx
  - mobile-web/src/TerminalKeybar.tsx
  - mobile-web/src/terminalKeys.ts
  - src-tauri/src/mobile/connection_auth.rs
  - src/layouts/main/mobileConnectionAuth.ts
  - mobile-web/src/CompactKeyboard.tsx
  - mobile-web/src/TerminalControls.tsx
  - mobile-web/src/TerminalNotice.tsx
  - mobile-web/src/TerminalCopy.tsx
  - src/lib/terminal/terminalInputSource.ts
  - src-tauri/src/terminal/io_commands.rs
  - mobile-web/src/ConnectionAuthForm.tsx
  - mobile-web/src/live.ts
  - mobile-web/src/api.ts
  - mobile-web/src/apiContracts.ts
  - mobile-web/src/useSnapshot.ts
  - src/lib/i18n/locales/mobileSettings.ts
controls:
  - id: mobile-open-orchestration
    selector: '[data-testid="mobile-open-orchestration"]'
    kind: interactive
  - id: mobile-orchestration-panel
    selector: '[data-testid="mobile-orchestration-panel"]'
    kind: display
  - id: mobile-orch-refresh
    selector: '[data-testid="mobile-orch-refresh"]'
    kind: interactive
  - id: mobile-orch-local-drafts
    selector: '[data-testid="mobile-orch-local-drafts"]'
    kind: display
    optional: true
  - id: mobile-orch-local-draft-item
    selector: '[data-testid^="mobile-orch-local-draft-"]'
    kind: interactive
    optional: true
  - id: mobile-orch-local-discard-item
    selector: '[data-testid^="mobile-orch-local-discard-"]'
    kind: interactive
    optional: true
  - id: mobile-orch-workspace-select
    selector: '[data-testid="mobile-orch-workspace-select"]'
    kind: interactive
  - id: mobile-orch-handover-status
    selector: '[data-testid="mobile-orch-handover-status"]'
    kind: display
  - id: mobile-orch-handover-accept
    selector: '[data-testid="mobile-orch-handover-accept"]'
    kind: interactive
  - id: mobile-orch-handover-reject
    selector: '[data-testid="mobile-orch-handover-reject"]'
    kind: interactive
  - id: mobile-orch-folder
    selector: '[data-testid="mobile-orch-folder"]'
    kind: interactive
  - id: mobile-orch-workspace-actions
    selector: '[data-testid="mobile-orch-workspace-actions"]'
    kind: interactive
  - id: mobile-orch-create
    selector: '[data-testid="mobile-orch-create"]'
    kind: interactive
  - id: mobile-orch-clone
    selector: '[data-testid="mobile-orch-clone"]'
    kind: interactive
  - id: mobile-orch-inspect
    selector: '[data-testid="mobile-orch-inspect"]'
    kind: interactive
  - id: mobile-orch-commit
    selector: '[data-testid="mobile-orch-commit"]'
    kind: interactive
  - id: mobile-orch-commit-status
    selector: '[data-testid="mobile-orch-commit-status"]'
    kind: interactive
    optional: true  # mobile paired-device workflow; dedicated mobile renderer/HTTP regressions
  - id: mobile-orch-commit-cancel
    selector: '[data-testid="mobile-orch-commit-cancel"]'
    kind: interactive
    optional: true  # only during a live host commit, dedicated mobile renderer/HTTP regressions
  - id: mobile-orch-commit-reconcile
    selector: '[data-testid="mobile-orch-commit-reconcile"]'
    kind: interactive
    optional: true  # TC-MOBILE-022 requires an interrupted publication with a candidate
  - id: mobile-offline-note
    selector: '[data-testid="mobile-offline-note"]'
    kind: display
  - id: mobile-instance-availability
    selector: '[data-testid="mobile-instance-availability"]'
    kind: display
  - id: mobile-control-warning
    selector: '[data-testid="mobile-control-warning"]'
    kind: display
  - id: mobile-terminal-hint
    selector: '[data-testid="mobile-terminal-hint"]'
    kind: interactive
  - id: mobile-terminal-toast
    selector: '[data-testid="mobile-terminal-toast"]'
    kind: display
  - id: mobile-terminal-notice-close
    selector: '[data-testid="mobile-terminal-notice-close"]'
    kind: interactive
  - id: mobile-terminal-guidance
    selector: '[data-testid="mobile-terminal-guidance"]'
    kind: display
  - id: mobile-terminal-copy
    selector: '[data-testid="mobile-terminal-copy"]'
    kind: interactive
  - id: mobile-terminal-copy-dialog
    selector: '[data-testid="mobile-terminal-copy-dialog"]'
    kind: display
  - id: mobile-terminal-copy-text
    selector: '[data-testid="mobile-terminal-copy-text"]'
    kind: interactive
  - id: mobile-terminal-copy-confirm
    selector: '[data-testid="mobile-terminal-copy-confirm"]'
    kind: interactive
  - id: mobile-terminal-copy-close
    selector: '[data-testid="mobile-terminal-copy-close"]'
    kind: interactive
  - id: mobile-terminal-copy-error
    selector: '[data-testid="mobile-terminal-copy-error"]'
    kind: display
  - id: mobile-events-retry
    selector: '[data-testid="mobile-events-retry"]'
    kind: interactive
  - id: mobile-terminal-retry
    selector: '[data-testid="mobile-terminal-retry"]'
    kind: interactive
  - id: mobile-sessions-updated
    selector: '[data-testid="mobile-sessions-updated"]'
    kind: display
  - id: mobile-task-updated
    selector: '[data-testid="mobile-task-updated"]'
    kind: display
  - id: mobile-task-retry
    selector: '[data-testid="mobile-task-retry"]'
    kind: interactive
  - id: mobile-changes-updated
    selector: '[data-testid="mobile-changes-updated"]'
    kind: display
  - id: mobile-file-updated
    selector: '[data-testid="mobile-file-updated"]'
    kind: display
  - id: mobile-file-error
    selector: '[data-testid="mobile-file-error"]'
    kind: display
  - id: mobile-changes-refresh
    selector: '[data-testid="mobile-changes-refresh"]'
    kind: interactive
  - id: mobile-file-refresh
    selector: '[data-testid="mobile-file-refresh"]'
    kind: interactive
  - id: mobile-add-instance
    selector: '[data-testid="mobile-add-instance"]'
    kind: interactive
  - id: mobile-empty-instances
    selector: '[data-testid="mobile-empty-instances"]'
    kind: display
  - id: mobile-endpoint
    selector: '[data-testid="mobile-endpoint"]'
    kind: interactive
  - id: mobile-label
    selector: '[data-testid="mobile-label"]'
    kind: interactive
  - id: mobile-pair-code
    selector: '[data-testid="mobile-pair-code"]'
    kind: interactive
  - id: mobile-pair-submit
    selector: '[data-testid="mobile-pair-submit"]'
    kind: interactive
  - id: mobile-sessions
    selector: '[data-testid="mobile-sessions"]'
    kind: display
  - id: mobile-session
    selector: '[data-testid="mobile-session"]'
    kind: interactive
  - id: mobile-saved-session
    selector: '[data-testid="mobile-saved-session"]'
    kind: display
  - id: mobile-sessions-search
    selector: '[data-testid="mobile-sessions-search"]'
    kind: interactive
  - id: mobile-sessions-search-clear
    selector: '[data-testid="mobile-sessions-search-clear"]'
    kind: interactive
  - id: mobile-sessions-empty-search
    selector: '[data-testid="mobile-sessions-empty-search"]'
    kind: display
  - id: mobile-sessions-result-count
    selector: '[data-testid="mobile-sessions-result-count"]'
    kind: display
  - id: mobile-sessions-more
    selector: '[data-testid="mobile-sessions-more"]'
    kind: interactive
  - id: mobile-saved-search
    selector: '[data-testid="mobile-saved-search"]'
    kind: interactive
  - id: mobile-saved-search-clear
    selector: '[data-testid="mobile-saved-search-clear"]'
    kind: interactive
  - id: mobile-saved-empty-search
    selector: '[data-testid="mobile-saved-empty-search"]'
    kind: display
  - id: mobile-saved-result-count
    selector: '[data-testid="mobile-saved-result-count"]'
    kind: display
  - id: mobile-saved-more
    selector: '[data-testid="mobile-saved-more"]'
    kind: interactive
  - id: mobile-terminal-status
    selector: '[data-testid="mobile-terminal-status"]'
    kind: display
  - id: mobile-take-control
    selector: '[data-testid="mobile-take-control"]'
    kind: interactive
  - id: mobile-resize
    selector: '[data-testid="mobile-resize"]'
    kind: interactive
  - id: mobile-paste
    selector: '[data-testid="mobile-paste"]'
    kind: interactive
  - id: mobile-terminal-input
    selector: '[data-testid="mobile-terminal-input"]'
    kind: interactive
  - id: mobile-terminal-send
    selector: '[data-testid="mobile-terminal-send"]'
    kind: interactive
  - id: mobile-sessions-back
    selector: '[data-testid="mobile-sessions-back"]'
    kind: interactive
  - id: mobile-agent-input
    selector: '[data-testid="mobile-agent-input"]'
    kind: interactive
  - id: mobile-agent-send
    selector: '[data-testid="mobile-agent-send"]'
    kind: interactive
  - id: mobile-task-status
    selector: '[data-testid="mobile-task-status"]'
    kind: display
  - id: mobile-task-stop
    selector: '[data-testid="mobile-task-stop"]'
    kind: interactive
  - id: mobile-file-open
    selector: '[data-testid="mobile-file-open"]'
    kind: interactive
  - id: mobile-diff-open
    selector: '[data-testid="mobile-diff-open"]'
    kind: interactive
  - id: mobile-file-content
    selector: '[data-testid="mobile-file-content"]'
    kind: display
  - id: mobile-file-view
    selector: '[data-testid="mobile-file-view"]'
    kind: display
  - id: mobile-instances-back
    selector: '[data-testid="mobile-instances-back"]'
    kind: interactive
  - id: mobile-cloud-open
    selector: 'article:has(h3:text-is("Cloud")) [data-testid="mobile-instance-open"]'
    kind: interactive
  - id: mobile-cloud-remove
    selector: 'article:has(h3:text-is("Cloud")) [data-testid="mobile-instance-remove"]'
    kind: interactive
  - id: mobile-instance-open
    selector: '[data-testid="mobile-instance-open"]'
    kind: interactive
  - id: mobile-instance-remove
    selector: '[data-testid="mobile-instance-remove"]'
    kind: interactive
  - id: mobile-settings
    selector: '[data-testid="mobile-settings"]'
    kind: display
  - id: mobile-settings-hosts
    selector: '[data-testid="mobile-settings-hosts"]'
    kind: display
  - id: mobile-settings-hosts-loading
    selector: '[data-testid="mobile-settings-hosts-loading"]'
    kind: display
  - id: mobile-settings-allowed-hosts
    selector: '[data-testid="mobile-settings-allowed-hosts"]'
    kind: interactive
  - id: mobile-settings-allow-all-hosts
    selector: '[data-testid="mobile-settings-allow-all-hosts"]'
    kind: interactive
  - id: mobile-settings-save-hosts
    selector: '[data-testid="mobile-settings-save-hosts"]'
    kind: interactive
  - id: mobile-settings-hosts-warning
    selector: '[data-testid="mobile-settings-hosts-warning"]'
    kind: display
  - id: mobile-settings-hosts-saved
    selector: '[data-testid="mobile-settings-hosts-saved"]'
    kind: display
  - id: mobile-settings-status
    selector: '[data-testid="mobile-settings-status"]'
    kind: display
  - id: mobile-settings-port
    selector: '[data-testid="mobile-settings-port"]'
    kind: interactive
  - id: mobile-settings-toggle
    selector: '[data-testid="mobile-settings-toggle"]'
    kind: interactive
  - id: mobile-settings-open-sessions
    selector: '[data-testid="mobile-settings-open-sessions"]'
    kind: interactive
  - id: mobile-settings-pair
    selector: '[data-testid="mobile-settings-pair"]'
    kind: interactive
  - id: mobile-settings-code
    selector: '[data-testid="mobile-settings-code"]'
    kind: display
  - id: mobile-settings-endpoint
    selector: '[data-testid="mobile-settings-endpoint"]'
    kind: interactive
  - id: mobile-settings-qr
    selector: '[data-testid="mobile-settings-qr"]'
    kind: display
  - id: mobile-settings-refresh
    selector: '[data-testid="mobile-settings-refresh"]'
    kind: interactive
  - id: mobile-settings-revoke
    selector: '[data-testid="mobile-settings-revoke"]'
    kind: interactive
  - id: mobile-app
    selector: '[data-testid="mobile-app"]'
    kind: display
  - id: mobile-insecure-note
    selector: '[data-testid="mobile-insecure-note"]'
    kind: display
  - id: mobile-link-pending
    selector: '[data-testid="mobile-link-pending"]'
    kind: display
  - id: mobile-instance-missing
    selector: '[data-testid="mobile-instance-missing"]'
    kind: display
  - id: mobile-first-instance
    selector: '[data-testid="mobile-first-instance"]'
    kind: interactive
  - id: mobile-connection
    selector: '[data-testid="mobile-connection"]'
    kind: display
  - id: mobile-instance-error
    selector: '[data-testid="mobile-instance-error"]'
    kind: display
  - id: mobile-retry
    selector: '[data-testid="mobile-retry"]'
    kind: interactive
  - id: mobile-open-status
    selector: '[data-testid="mobile-open-status"]'
    kind: display
  - id: mobile-open-local
    selector: '[data-testid="mobile-open-local"]'
    kind: interactive
  - id: mobile-refresh
    selector: '[data-testid="mobile-refresh"]'
    kind: interactive
  - id: mobile-empty-sessions
    selector: '[data-testid="mobile-empty-sessions"]'
    kind: display
  - id: mobile-saved-open
    selector: '[data-testid="mobile-saved-open"]'
    kind: interactive
  - id: mobile-pair-form
    selector: '[data-testid="mobile-pair-form"]'
    kind: display
  - id: mobile-pair-error
    selector: '[data-testid="mobile-pair-error"]'
    kind: display
  - id: mobile-task
    selector: '[data-testid="mobile-task"]'
    kind: display
  - id: mobile-agent-continue
    selector: '[data-testid="mobile-agent-continue"]'
    kind: interactive
  - id: mobile-task-error
    selector: '[data-testid="mobile-task-error"]'
    kind: display
  - id: mobile-changes-error
    selector: '[data-testid="mobile-changes-error"]'
    kind: display
  - id: mobile-terminal-command
    selector: '[data-testid="mobile-terminal-command"]'
    kind: interactive
  - id: mobile-terminal-command-send
    selector: '[data-testid="mobile-terminal-command-send"]'
    kind: interactive
  - id: mobile-terminal-send-enter
    selector: '[data-testid="mobile-terminal-send-enter"]'
    kind: interactive
  - id: mobile-terminal-history
    selector: '[data-testid="mobile-terminal-history"]'
    kind: interactive
  - id: mobile-keybar
    selector: '[data-testid="mobile-keybar"]'
    kind: display
  - id: mobile-keystrip
    selector: '[data-testid="mobile-keystrip"]'
    kind: display
  - id: mobile-terminal
    selector: '[data-testid="mobile-terminal"]'
    kind: display
  - id: mobile-terminal-back
    selector: '[data-testid="mobile-terminal-back"]'
    kind: interactive
  - id: mobile-terminal-font-down
    selector: '[data-testid="mobile-terminal-font-down"]'
    kind: interactive
  - id: mobile-terminal-font-up
    selector: '[data-testid="mobile-terminal-font-up"]'
    kind: interactive
  - id: mobile-terminal-keys
    selector: '[data-testid="mobile-terminal-keys"]'
    kind: interactive
  - id: mobile-terminal-fullscreen
    selector: '[data-testid="mobile-terminal-fullscreen"]'
    kind: interactive
  - id: mobile-terminal-screen
    selector: '[data-testid="mobile-terminal-screen"]'
    kind: display
  - id: mobile-terminal-latest
    selector: '[data-testid="mobile-terminal-latest"]'
    kind: interactive
  - id: mobile-terminal-notice
    selector: '[data-testid="mobile-terminal-notice"]'
    kind: display
  - id: mobile-terminal-keyboard
    selector: '[data-testid="mobile-terminal-keyboard"]'
    kind: interactive
  - id: mobile-key-esc
    selector: '[data-testid="mobile-key-esc"]'
    kind: interactive
  - id: mobile-key-ctrl-c
    selector: '[data-testid="mobile-key-ctrl-c"]'
    kind: interactive
  - id: mobile-key-ctrl-l
    selector: '[data-testid="mobile-key-ctrl-l"]'
    kind: interactive
  - id: mobile-key-tab
    selector: '[data-testid="mobile-key-tab"]'
    kind: interactive
  - id: mobile-key-home
    selector: '[data-testid="mobile-key-home"]'
    kind: interactive
  - id: mobile-key-up
    selector: '[data-testid="mobile-key-up"]'
    kind: interactive
  - id: mobile-key-end
    selector: '[data-testid="mobile-key-end"]'
    kind: interactive
  - id: mobile-key-pgup
    selector: '[data-testid="mobile-key-pgup"]'
    kind: interactive
  - id: mobile-key-ctrl
    selector: '[data-testid="mobile-key-ctrl"]'
    kind: interactive
  - id: mobile-key-alt
    selector: '[data-testid="mobile-key-alt"]'
    kind: interactive
  - id: mobile-key-shift-tab
    selector: '[data-testid="mobile-key-shift-tab"]'
    kind: interactive
  - id: mobile-key-pipe
    selector: '[data-testid="mobile-key-pipe"]'
    kind: interactive
  - id: mobile-key-left
    selector: '[data-testid="mobile-key-left"]'
    kind: interactive
  - id: mobile-key-down
    selector: '[data-testid="mobile-key-down"]'
    kind: interactive
  - id: mobile-key-right
    selector: '[data-testid="mobile-key-right"]'
    kind: interactive
  - id: mobile-key-pgdn
    selector: '[data-testid="mobile-key-pgdn"]'
    kind: interactive
  - id: mobile-key-backspace
    selector: '[data-testid="mobile-key-backspace"]'
    kind: interactive
  - id: mobile-key-ctrl-r
    selector: '[data-testid="mobile-key-ctrl-r"]'
    kind: interactive
  - id: mobile-key-ctrl-a
    selector: '[data-testid="mobile-key-ctrl-a"]'
    kind: interactive
  - id: mobile-key-ctrl-e
    selector: '[data-testid="mobile-key-ctrl-e"]'
    kind: interactive
  - id: mobile-key-ctrl-w
    selector: '[data-testid="mobile-key-ctrl-w"]'
    kind: interactive
  - id: mobile-key-ctrl-u
    selector: '[data-testid="mobile-key-ctrl-u"]'
    kind: interactive
  - id: mobile-key-ctrl-k
    selector: '[data-testid="mobile-key-ctrl-k"]'
    kind: interactive
  - id: mobile-key-ctrl-z
    selector: '[data-testid="mobile-key-ctrl-z"]'
    kind: interactive
  - id: mobile-key-ctrl-d
    selector: '[data-testid="mobile-key-ctrl-d"]'
    kind: interactive
  - id: mobile-key-tilde
    selector: '[data-testid="mobile-key-tilde"]'
    kind: interactive
  - id: mobile-key-dash
    selector: '[data-testid="mobile-key-dash"]'
    kind: interactive
  - id: mobile-key-slash
    selector: '[data-testid="mobile-key-slash"]'
    kind: interactive
  - id: mobile-key-star
    selector: '[data-testid="mobile-key-star"]'
    kind: interactive
  - id: mobile-key-gt
    selector: '[data-testid="mobile-key-gt"]'
    kind: interactive
  - id: mobile-key-amp
    selector: '[data-testid="mobile-key-amp"]'
    kind: interactive
  - id: mobile-key-dollar
    selector: '[data-testid="mobile-key-dollar"]'
    kind: interactive
  - id: mobile-key-backslash
    selector: '[data-testid="mobile-key-backslash"]'
    kind: interactive
  - id: mobile-key-backtick
    selector: '[data-testid="mobile-key-backtick"]'
    kind: interactive
  - id: mobile-key-dquote
    selector: '[data-testid="mobile-key-dquote"]'
    kind: interactive
  - id: mobile-key-squote
    selector: '[data-testid="mobile-key-squote"]'
    kind: interactive
  - id: mobile-terminal-more
    selector: '[data-testid="mobile-terminal-more"]'
    kind: interactive
  - id: mobile-terminal-menu
    selector: '[data-testid="mobile-terminal-menu"]'
    kind: display
  - id: mobile-compact-keyboard
    selector: '[data-testid="mobile-compact-keyboard"]'
    kind: display
  - id: mobile-input-modes
    selector: '[data-testid="mobile-input-modes"]'
    kind: display
  - id: mobile-input-compact
    selector: '[data-testid="mobile-input-compact"]'
    kind: interactive
  - id: mobile-input-direct
    selector: '[data-testid="mobile-input-direct"]'
    kind: interactive
  - id: mobile-terminal-direct-input
    selector: '[data-testid="mobile-terminal-screen"] .xterm-helper-textarea'
    kind: interactive
  - id: mobile-input-hide
    selector: '[data-testid="mobile-input-hide"]'
    kind: interactive
  - id: mobile-connection-auth
    selector: '[data-testid="mobile-connection-auth"]'
    kind: display
  - id: mobile-auth-submit
    selector: '[data-testid="mobile-auth-submit"]'
    kind: interactive
  - id: mobile-auth-cancel
    selector: '[data-testid="mobile-auth-cancel"]'
    kind: interactive
  - id: mobile-auth-answer-0
    selector: '[data-testid="mobile-auth-answer-0"]'
    kind: interactive
  - id: mobile-auth-answer-1
    selector: '[data-testid="mobile-auth-answer-1"]'
    kind: interactive
  - id: mobile-type-q
    selector: '[data-testid="mobile-type-q"]'
    kind: interactive
  - id: mobile-type-c
    selector: '[data-testid="mobile-type-c"]'
    kind: interactive
  - id: mobile-type-enter
    selector: '[data-testid="mobile-type-enter"]'
    kind: interactive
  - id: mobile-type-shift
    selector: '.compact-keyboard button[aria-label="Shift"]'
    kind: interactive
  - id: mobile-type-symbols
    selector: '.compact-keyboard button[aria-label="切换数字符号"]'
    kind: interactive
  - id: mobile-type-uppercase
    selector: '[data-testid="mobile-type-A"]'
    kind: interactive
  - id: mobile-type-number
    selector: '[data-testid="mobile-type-1"]'
    kind: interactive
  - id: mobile-type-punctuation
    selector: '[data-testid="mobile-type-!"]'
    kind: interactive
  - id: mobile-type-space
    selector: '[data-testid="mobile-type-space"]'
    kind: interactive
  - id: mobile-type-backspace
    selector: '[data-testid="mobile-type-backspace"]'
    kind: interactive
  - id: mobile-settings-screen-capture
    selector: '[data-testid="mobile-settings-screen-capture"]'
    kind: interactive
  - id: mobile-open-desktop
    selector: '[data-testid="mobile-open-desktop"]'
    kind: interactive
  - id: mobile-desktop-view
    selector: '[data-testid="mobile-desktop-view"]'
    kind: display
  - id: mobile-desktop-display
    selector: '[data-testid="mobile-desktop-display"]'
    kind: interactive
  - id: mobile-desktop-auto-refresh
    selector: '[data-testid="mobile-desktop-auto-refresh"]'
    kind: interactive
  - id: mobile-desktop-refresh
    selector: '[data-testid="mobile-desktop-refresh"]'
    kind: interactive
  - id: mobile-screen-disabled
    selector: '[data-testid="mobile-screen-disabled"]'
    kind: display
  - id: mobile-screen-image
    selector: '[data-testid="mobile-screen-image"]'
    kind: display
  - id: mobile-screen-meta
    selector: '[data-testid="mobile-screen-meta"]'
    kind: display
  - id: mobile-browser-url
    selector: '[data-testid="mobile-browser-url"]'
    kind: interactive
  - id: mobile-browser-open
    selector: '[data-testid="mobile-browser-open"]'
    kind: interactive
  - id: mobile-browser-status
    selector: '[data-testid="mobile-browser-status"]'
    kind: display
  - id: mobile-windows-refresh
    selector: '[data-testid="mobile-windows-refresh"]'
    kind: interactive
  - id: mobile-window-select
    selector: '[data-testid="mobile-window-select"]'
    kind: interactive
  - id: mobile-window-item
    selector: '[data-testid="mobile-window-item"]'
    kind: interactive
  - id: mobile-window-input
    selector: '[data-testid="mobile-window-input"]'
    kind: interactive
  - id: mobile-window-submit
    selector: '[data-testid="mobile-window-submit"]'
    kind: interactive
  - id: mobile-window-send
    selector: '[data-testid="mobile-window-send"]'
    kind: interactive
  - id: mobile-window-key-f5
    selector: '[data-testid="mobile-window-key-f5"]'
    kind: interactive
  - id: mobile-window-result
    selector: '[data-testid="mobile-window-result"]'
    kind: display
-->

- 默认不监听；全局设置开启回环/局域网移动服务，生成一次性码、查看与吊销设备。
- 独立 PWA 支持多个 endpoint、终端共享与单写权、Agent 后续指令及只读文件/diff。实例列表暂不列出 Agent，通知深链仍可进入任务。
默认显示 8 条，点击“显示更多”每次增加 8 条；运行中的终端和已保存会话均支持搜索、无结果提示、结果计数和清空搜索。
- Linux headless 不创建 Tauri/GTK 窗口；桌面工具运行时不可用的路径显式报错。
- 桌面设置显式允许后，已配对手机可请求新建本地终端或打开已保存会话；TC-MOBILE-005 定义真实 HTTP/WS → 桌面 tab → PTY → 独立磁盘 marker 的 Linux 验证，并保护默认拒绝、跨设备请求隔离和可读标题（运行结果以报告为准）。
- 当前执行证据与限制见 `docs-feature/mobile-remote-p0-implementation.md`，未验证的平台与真手机能力不作完成声明。
- TC-MOBILE-010 覆盖 Network 中移动服务／飞书设置中英文即时切换、翻译标题搜索、配对与草稿保持；TC-MOBILE-011 覆盖有限重连、手动按序列续接与任务／改动／文件独立过期标记。TC-MOBILE-003 另验证实际 native 缓存外壳离线提示与网络恢复。
- Agent R26 mobile: orchestration mutations require the live generation and approval target, and revoked sessions clear their in-memory view. The real-route test in qa-orchestration verifies generation, target and one-use proof. TC-MOBILE-003 retains its independent observe-only native probe.
- Agent R31 mobile: the existing clone control starts/cancels a host-managed job, the inspect control reconciles pending clone status; no new selectors. The hosted `mobile_clone_managed_process_cancel_revoke_and_reconcile` regression in qa-orchestration requires real Git, successful publication, durable lost-receipt recovery without replay, proxy socket closure, confirmed tree exit and staging cleanup. TC-MOBILE-003 independently preserves the observe-only boundary.
- Agent R35 mobile: TC-MOBILE-022 exercises the production PWA with actual browser encryption, IndexedDB and service-worker offline reload, a deterministic orchestration peer, version-bound manual rebind/send, and confirmed reply/pairing revocation. It establishes browser behavior, not native listener or device/OS acceptance. TC-MOBILE-003 remains the separate real native offline shell and observe-only scenario.
- R35 capability updates: device-specific persistent revision and reply epoch; the actual Core event socket carries the initial values in hello and later private unsequenced change notifications. TC-MOBILE-003 retains its existing steps; the hosted real-socket `devices_changed_notifies_only_the_own_device_without_advancing_event_cursor` checks own-device delivery and retained shared cursor, with mounted tests guarding the stale panel and local encrypted draft.
- R35 follow-up: TC-MOBILE-022 / TC-MOBILE-003 retain their real browser/native requirements; local mounted and encrypted-draft regressions additionally check immutable per-reply-epoch markers, stale callback/HTTP fencing, bounded cleanup and fail-closed quota failure. No new testid or external prerequisite.
- R41：TC-MOBILE-022 确认实际答复 POST 携带 replyAuthorityEpoch，与快照授权一致；撤权清空草稿。移动 clone 历史代次仅核对既有回执，不重放未知操作；工作区创建/提交/克隆使用实时 Vault 及设备授权门禁。
- TC-MOBILE-012（browser）与 TC-MOBILE-013（native）保护 SLB/Cookie 网关下的配对与白屏回归：同源 HttpOnly Cookie、独立 Bearer 权限、跨源不带 Cookie、HTML／不完整 JSON 的可恢复错误，以及网关登录过期后保留配对并恢复。两者均列入 crash-regression；native 使用 QA 内嵌生产手机 bundle、真实监听服务和 PTY 写入独立 marker，并断言桌面终端 pane/tab 与关闭服务后的存活状态，不以 browser peer 代替真实 native 副作用。运行结果以对应原始 receipt 和 runner 报告为准。

### P1 飞书 Agent 适配器 🟡

<!-- feature
id: F-MOBILE-2
status: partial
area: mobile/feishu
components: [FeishuAdapterSettings, FeishuSetupGuide, FeishuAdapterRuntime]
files:
  - src/components/settings/FeishuAdapterSettings.tsx
  - src/components/settings/FeishuSetupGuide.tsx
  - src/lib/i18n/locales/feishuSetupGuide.ts
  - src-tauri/src/mobile/im_adapter/mod.rs
  - src-tauri/src/mobile/im_adapter/actions.rs
  - src-tauri/src/mobile/im_adapter/config.rs
  - src-tauri/src/mobile/im_adapter/network.rs
  - src-tauri/src/mobile/im_adapter/protocol.rs
  - src-tauri/src/mobile/im_adapter/settings.rs
  - src-tauri/src/mobile/im_adapter/worker.rs
controls:
  - id: feishu-settings
    selector: '[data-testid="feishu-settings"]'
    kind: display
  - id: feishu-loading
    selector: '[data-testid="feishu-loading"]'
    kind: display
  - id: feishu-guide-toggle
    selector: '[data-testid="feishu-guide-toggle"]'
    kind: interactive
  - id: feishu-guide
    selector: '[data-testid="feishu-guide"]'
    kind: display
  - id: feishu-guide-step-create
    selector: '[data-testid="feishu-guide-step-create"]'
    kind: display
  - id: feishu-guide-step-permissions
    selector: '[data-testid="feishu-guide-step-permissions"]'
    kind: display
  - id: feishu-guide-step-publish
    selector: '[data-testid="feishu-guide-step-publish"]'
    kind: display
  - id: feishu-guide-step-user
    selector: '[data-testid="feishu-guide-step-user"]'
    kind: display
  - id: feishu-guide-step-chat
    selector: '[data-testid="feishu-guide-step-chat"]'
    kind: display
  - id: feishu-guide-step-connect
    selector: '[data-testid="feishu-guide-step-connect"]'
    kind: display
  - id: feishu-guide-step-events
    selector: '[data-testid="feishu-guide-step-events"]'
    kind: display
  - id: feishu-guide-step-verify
    selector: '[data-testid="feishu-guide-step-verify"]'
    kind: display
  - id: feishu-guide-message-example
    selector: '[data-testid="feishu-guide-message-example"]'
    kind: display
  - id: feishu-guide-binding-example
    selector: '[data-testid="feishu-guide-binding-example"]'
    kind: display
  - id: feishu-guide-console
    selector: '[data-testid="feishu-guide-console"]'
    kind: interactive
  - id: feishu-guide-explorer
    selector: '[data-testid="feishu-guide-explorer"]'
    kind: interactive
  - id: feishu-guide-message-docs
    selector: '[data-testid="feishu-guide-message-docs"]'
    kind: interactive
  - id: feishu-guide-connection-docs
    selector: '[data-testid="feishu-guide-connection-docs"]'
    kind: interactive
  - id: feishu-app-id
    selector: '[data-testid="feishu-app-id"]'
    kind: interactive
  - id: feishu-app-secret
    selector: '[data-testid="feishu-app-secret"]'
    kind: interactive
  - id: feishu-mobile-endpoint
    selector: '[data-testid="feishu-mobile-endpoint"]'
    kind: interactive
  - id: feishu-bindings
    selector: '[data-testid="feishu-bindings"]'
    kind: interactive
  - id: feishu-allow-files
    selector: '[data-testid="feishu-allow-files"]'
    kind: interactive
  - id: feishu-proxy-mode
    selector: '[data-testid="feishu-proxy-mode"]'
    kind: interactive
  - id: feishu-custom-proxy
    selector: '[data-testid="feishu-custom-proxy"]'
    kind: display
  - id: feishu-save
    selector: '[data-testid="feishu-save"]'
    kind: interactive
  - id: feishu-toggle
    selector: '[data-testid="feishu-toggle"]'
    kind: interactive
  - id: feishu-saved
    selector: '[data-testid="feishu-saved"]'
    kind: display
  - id: feishu-status
    selector: '[data-testid="feishu-status"]'
    kind: display
  - id: feishu-error
    selector: '[data-testid="feishu-error"]'
    kind: display
-->

企业自建应用出站长连接、白名单、通知、确认卡片与 Agent 指令/文件快照。
TC-MOBILE-004 覆盖设置与真实 native 配置 IPC；Rust loopback fixture 覆盖 HTTP/WS 与 Agent 副作用。
TC-MOBILE-016 覆盖中英文分步配置指南、鼠标/键盘展开收起与配置草稿保留；外部浏览器启动和真实飞书租户配置不由此用例验证。
真实飞书应用端到端仍待配置后验证，详见 `docs-feature/mobile-feishu-p1-implementation.md`。

## 本地文件资源管理器（原型 v1）

<!-- feature
id: F-EXPLORER-1
title: Local File Explorer
status: implemented
area: files/explorer
components: [ExplorerPlatformView, ExplorerTabStrip, ExplorerTabIcon, ExplorerFileIcon, ExplorerShell, ExplorerNavTree, ExplorerFileList, ExplorerPreviewPane]
files:
  - src/components/search/FileSearchDialog.tsx
  - src/components/search/useGlobalFileSearch.ts
  - src/lib/explorer/globalFileSearch.ts
  - src/stubs/globalFileSearch.ts
  - src-tauri/crates/taomni-file-search/src/lib.rs
  - src/components/explorer/ExplorerPlatformView.tsx
  - src/components/explorer/ExplorerTabStrip.tsx
  - src/components/explorer/ExplorerTabIcon.tsx
  - src/components/explorer/ExplorerFileIcon.tsx
  - src/components/explorer/explorerTabIcon.css
  - src/components/tabbar/tabs/tabContextMenu.ts
  - src/components/explorer/ExplorerTabsFilter.tsx
  - src/components/explorer/ExplorerSftpDialog.tsx
  - src/components/explorer/explorerSftp.ts
  - src/components/explorer/explorerSftpMenu.ts
  - src/components/filebrowser/browser/ExplorerUploadPanel.tsx
  - src/lib/sftpUploadHandoff.ts
  - src/components/explorer/ExplorerShell.tsx
  - src/components/explorer/ExplorerNewFileDialog.tsx
  - src/components/explorer/useExplorerOperations.ts
  - src/components/explorer/explorerContextMenus.tsx
  - src/components/explorer/ExplorerAddressBar.tsx
  - src/components/explorer/ExplorerCommandBar.tsx
  - src/components/explorer/ExplorerNavTree.tsx
  - src/components/explorer/ExplorerFileList.tsx
  - src/components/explorer/explorerFileTypes.ts
  - src/components/explorer/useExplorerSearch.ts
  - src/components/explorer/preview/ExplorerPreviewPane.tsx
  - src/components/filebrowser/FilePanel.tsx
  - src/components/filebrowser/LocalFileBrowserPanel.tsx
  - src/lib/explorer.ts
  - src/lib/explorer/openExplorer.ts
  - src/lib/explorer/tabRecovery.ts
  - src/lib/explorerTabFilter.ts
  - src/components/tabbar/tabs/useTabStripScroll.ts
  - src/stores/explorerStore.ts
  - src/stores/explorerUiStore.ts
  - src/stores/sftp/navigation.ts
  - src/stores/workspaceExplorerActions.ts
  - src/stubs/explorerSearch.ts
  - src-tauri/src/filebrowser/local_ops/mod.rs
  - src-tauri/src/filebrowser/local_ops/search.rs
controls:
  - id: explorer-sftp-session
    selector: '[data-testid="explorer-sftp-session"]'
    kind: interactive
  - id: explorer-sftp-home
    selector: '[data-testid="explorer-sftp-home"]'
    kind: interactive
  - id: explorer-sftp-terminal
    selector: '[data-testid="explorer-sftp-terminal"]'
    kind: interactive
  - id: explorer-sftp-tmp
    selector: '[data-testid="explorer-sftp-tmp"]'
    kind: interactive
  - id: explorer-sftp-other
    selector: '[data-testid="explorer-sftp-other"]'
    kind: interactive
  - id: explorer-sftp-selection
    selector: '[data-testid="explorer-sftp-selection"]'
    kind: display
  - id: explorer-sftp-paths
    selector: '[data-testid="explorer-sftp-paths"]'
    kind: display
  - id: sftp-explorer-item
    selector: '[data-testid="sftp-explorer-item"]'
    kind: interactive
  - id: sftp-explorer-prompt
    selector: '[data-testid="sftp-explorer-prompt"]'
    kind: display
  - id: sftp-explorer-destination
    selector: '[data-testid="sftp-explorer-destination"]'
    kind: display
  - id: sftp-explorer-upload
    selector: '[data-testid="sftp-explorer-upload"]'
    kind: interactive
  - id: sftp-explorer-cancel
    selector: '[data-testid="sftp-explorer-cancel"]'
    kind: interactive
  - id: explorer-sftp-cancel
    selector: '[data-testid="explorer-sftp-cancel"]'
    kind: interactive
  - id: explorer-sftp-open
    selector: '[data-testid="explorer-sftp-open"]'
    kind: interactive
  - id: explorer-sftp-saved
    selector: '[data-testid="explorer-sftp-saved"]'
    kind: interactive
  - id: explorer-sftp-search
    selector: '[data-testid="explorer-sftp-search"]'
    kind: interactive
  - id: explorer-sftp-dialog
    selector: '[data-testid="explorer-sftp-dialog"]'
    kind: display
  - id: explorer-context-send-sftp
    selector: '[data-testid="explorer-context-send-sftp"]'
    kind: interactive
  - id: explorer-global-file-search
    selector: '[data-testid="explorer-global-file-search"]'
    kind: interactive
  - id: global-search-files
    selector: '[data-testid="global-search-files"]'
    kind: interactive
  - id: file-search-dialog
    selector: '[data-testid="file-search-dialog"]'
    kind: display
  - id: file-search-input
    selector: '[data-testid="file-search-input"]'
    kind: interactive
  - id: file-search-submit
    selector: '[data-testid="file-search-submit"]'
    kind: interactive
  - id: file-search-cancel
    selector: '[data-testid="file-search-cancel"]'
    kind: interactive
  - id: file-search-result
    selector: '[data-testid="file-search-result"]'
    aliases:
    - '[data-testid="file-search-result"]${fixture.global_dir_match}'
    - '[data-testid="file-search-result"]${fixture.global_file_match}'
    - '[data-testid="file-search-result"]${fixture.index_probe_result}'
    kind: interactive
  - id: file-search-status
    selector: '[data-testid="file-search-status"]'
    kind: display
  - id: file-search-close
    selector: '[data-testid="file-search-close"]'
    kind: interactive
  - id: explorer-main-menu-entry
    selector: '[data-testid="context-menu-item-file-explorer"]'
    kind: interactive
  - id: explorer-delete-dialog
    selector: '[data-testid="explorer-delete-dialog"]'
    kind: display
  - id: explorer-properties-dialog
    selector: '[data-testid="explorer-properties-dialog"]'
    kind: display
  - id: explorer-toast-error
    selector: '[data-testid="explorer-toast"].error'
    kind: display
  - id: explorer-rail-entry
    selector: '[data-testid="side-tab-explorer"]'
    kind: interactive
  - id: explorer-platform-view
    selector: '[data-testid="explorer-platform-view"]'
    kind: display
  - id: explorer-tools-entry-removed
    selector: '[data-testid="sidebar-tool-file-explorer"]'
    kind: display
    optional: true   # removed UI; only negative regression assertions remain
  - id: explorer-workspace-tab-ready
    selector: '[data-testid="explorer-workspace-tab"]'
    aliases:
    - ':nth-match([data-testid="explorer-workspace-tab"], 1)'
    - ':nth-match([data-testid="explorer-workspace-tab"][data-tab-type="file-browser"], 1)'
    - ':nth-match([data-testid="explorer-workspace-tab"][data-tab-type="file-browser"], 2)'
    - ':nth-match([data-testid="explorer-workspace-tab"][data-tab-type="file-browser"], 5)'
    - 'xpath=(//*[@data-testid="explorer-workspace-tab"][@data-tab-type="file-browser"])[2]'
    kind: interactive
  - id: explorer-tab-new-home
    selector: '[data-testid="explorer-tab-new-home"]'
    kind: interactive
  - id: explorer-tab-rename-input
    selector: '[data-testid="explorer-tab-rename-input"]'
    kind: interactive
  - id: explorer-tab-context-close
    selector: '[data-testid="explorer-tab-context-close"]'
    kind: interactive
  - id: explorer-tab-context-close-others
    selector: '[data-testid="explorer-tab-context-close-others"]'
    kind: display
  - id: explorer-tab-context-close-all
    selector: '[data-testid="explorer-tab-context-close-all"]'
    kind: display
  - id: explorer-tab-context-rename
    selector: '[data-testid="explorer-tab-context-rename"]'
    kind: interactive
  - id: explorer-tab-context-duplicate
    selector: '[data-testid="explorer-tab-context-duplicate"]'
    kind: display
  - id: explorer-tab-context-copy-path
    selector: '[data-testid="explorer-tab-context-copy-path"]'
    kind: display
  - id: explorer-tab-context-move-first
    selector: '[data-testid="explorer-tab-context-move-first"]'
    kind: interactive
  - id: explorer-tab-context-move-left
    selector: '[data-testid="explorer-tab-context-move-left"]'
    kind: display
  - id: explorer-tab-context-move-right
    selector: '[data-testid="explorer-tab-context-move-right"]'
    kind: display
  - id: explorer-tab-context-move-last
    selector: '[data-testid="explorer-tab-context-move-last"]'
    kind: display
  - id: explorer-tab-context-pin
    selector: '[data-testid="explorer-tab-context-pin"]'
    kind: display
  - id: explorer-sidebar-panel-removed
    selector: '[data-testid="explorer-sidebar-panel"]'
    kind: display
    optional: true   # removed UI; only negative regression assertions remain
  - id: code-workspace-tool-rail-explorer
    selector: '[data-testid="code-workspace-tool-rail-explorer"]'
    kind: interactive
  - id: code-workspace-tree-open-explorer
    selector: '[data-testid="code-workspace-tree-open-explorer"]'
    kind: interactive
  - id: code-workspace-tree-open-explorer-new
    selector: '[data-testid="code-workspace-tree-open-explorer-new"]'
    kind: interactive
  - id: explorer-address
    selector: '[data-testid="explorer-address"]'
    kind: interactive
  - id: explorer-address-bar
    selector: '[data-testid="explorer-address-bar"]'
    kind: interactive
  - id: explorer-address-error
    selector: '[data-testid="explorer-address-error"]'
    kind: display
  - id: explorer-back
    selector: '[data-testid="explorer-back"]'
    kind: interactive
  - id: explorer-cmd-copy
    selector: '[data-testid="explorer-cmd-copy"]'
    kind: interactive
  - id: explorer-cmd-cut
    selector: '[data-testid="explorer-cmd-cut"]'
    kind: interactive
  - id: explorer-cmd-delete
    selector: '[data-testid="explorer-cmd-delete"]'
    kind: interactive
  - id: explorer-cmd-more
    selector: '[data-testid="explorer-cmd-more"]'
    kind: interactive
  - id: explorer-cmd-navigation
    selector: '[data-testid="explorer-cmd-navigation"]'
    kind: interactive
  - id: explorer-nav-resize
    selector: '[data-testid="explorer-nav-resize"]'
    kind: interactive
  - id: explorer-cmd-new
    selector: '[data-testid="explorer-cmd-new"]'
    kind: interactive
  - id: explorer-cmd-newtab
    selector: '[data-testid="explorer-cmd-newtab"]'
    kind: interactive
  - id: explorer-cmd-paste
    selector: '[data-testid="explorer-cmd-paste"]'
    kind: interactive
  - id: explorer-cmd-preview
    selector: '[data-testid="explorer-cmd-preview"]'
    kind: interactive
  - id: explorer-cmd-rename
    selector: '[data-testid="explorer-cmd-rename"]'
    kind: interactive
  - id: explorer-cmd-sort
    selector: '[data-testid="explorer-cmd-sort"]'
    kind: interactive
  - id: explorer-cmd-local-terminal
    selector: '[data-testid="explorer-cmd-local-terminal"]'
    kind: interactive
  - id: explorer-cmd-terminal
    selector: '[data-testid="explorer-cmd-terminal"]'
    kind: interactive
  - id: explorer-cmd-view
    selector: '[data-testid="explorer-cmd-view"]'
    kind: interactive
  - id: explorer-column-mtime
    selector: '[data-testid="explorer-column-mtime"]'
    kind: interactive
  - id: explorer-column-name
    selector: '[data-testid="explorer-column-name"]'
    kind: interactive
  - id: explorer-column-resize-name
    selector: '[data-testid="explorer-column-resize-name"]'
    kind: interactive
  - id: explorer-column-resize-mtime
    selector: '[data-testid="explorer-column-resize-mtime"]'
    kind: interactive
  - id: explorer-column-resize-type
    selector: '[data-testid="explorer-column-resize-type"]'
    kind: interactive
  - id: explorer-column-resize-size
    selector: '[data-testid="explorer-column-resize-size"]'
    kind: interactive
  - id: explorer-column-size
    selector: '[data-testid="explorer-column-size"]'
    kind: interactive
  - id: explorer-column-type
    selector: '[data-testid="explorer-column-type"]'
    kind: interactive
  - id: explorer-command-bar
    selector: '[data-testid="explorer-command-bar"]'
    kind: display
  - id: explorer-context-copy
    selector: '[data-testid="explorer-context-copy"]'
    kind: interactive
  - id: explorer-context-copy-path
    selector: '[data-testid="explorer-context-copy-path"]'
    kind: interactive
  - id: explorer-context-cut
    selector: '[data-testid="explorer-context-cut"]'
    kind: interactive
  - id: explorer-context-delete
    selector: '[data-testid="explorer-context-delete"]'
    kind: interactive
  - id: explorer-context-open-with
    selector: '[data-testid="explorer-context-open-with"]'
    kind: interactive
  - id: explorer-context-new-file
    selector: '[data-testid="explorer-context-new-file"]'
    kind: interactive
  - id: explorer-context-new-folder
    selector: '[data-testid="explorer-context-new-folder"]'
    kind: interactive
  - id: explorer-context-newtab
    selector: '[data-testid="explorer-context-newtab"]'
    kind: interactive
  - id: explorer-context-open
    selector: '[data-testid="explorer-context-open"]'
    kind: interactive
  - id: explorer-context-paste
    selector: '[data-testid="explorer-context-paste"]'
    kind: interactive
  - id: explorer-context-properties
    selector: '[data-testid="explorer-context-properties"]'
    kind: interactive
  - id: explorer-context-refresh
    selector: '[data-testid="explorer-context-refresh"]'
    kind: interactive
  - id: explorer-context-rename
    selector: '[data-testid="explorer-context-rename"]'
    kind: interactive
  - id: explorer-context-reveal
    selector: '[data-testid="explorer-context-reveal"]'
    kind: interactive
  - id: explorer-context-terminal
    selector: '[data-testid="explorer-context-terminal"]'
    kind: interactive
  - id: explorer-crumb
    selector: '[data-testid="explorer-crumb"]'
    aliases:
    - '[data-testid="explorer-crumb"]${fixture.explorer_crumb_folder_match}'
    kind: interactive
  - id: explorer-delete-cancel
    selector: '[data-testid="explorer-delete-cancel"]'
    kind: interactive
  - id: explorer-delete-confirm
    selector: '[data-testid="explorer-delete-confirm"]'
    kind: interactive
  - id: explorer-delete-trash
    selector: '[data-testid="explorer-delete-trash"]'
    kind: interactive
  - id: explorer-file-list
    selector: '[data-testid="explorer-file-list"]'
    kind: interactive
  - id: explorer-file-row
    selector: '[data-testid="explorer-file-row"]'
    aliases:
    - '[data-testid="explorer-file-row"] .ex-name'
    kind: interactive
  - id: explorer-workspace-tab-icon
    selector: '[data-testid="explorer-workspace-tab"][data-tab-type="file-browser"] .taomni-explorer-tab-icon path'
    kind: display
  - id: explorer-files
    selector: '[data-testid="explorer-files"]'
    kind: display
  - id: explorer-filter
    selector: '[data-testid="explorer-filter"]'
    kind: interactive
  - id: explorer-search-recursive
    selector: '[data-testid="explorer-search-recursive"]'
    kind: interactive
  - id: explorer-search-clear
    selector: '[data-testid="explorer-search-clear"]'
    kind: interactive
  - id: explorer-search-cancel
    selector: '[data-testid="explorer-search-cancel"]'
    kind: interactive
  - id: explorer-search-retry
    selector: '[data-testid="explorer-search-retry"]'
    kind: interactive
  - id: explorer-search-status
    selector: '[data-testid="explorer-search-status"]'
    kind: display
  - id: explorer-search-result-path
    selector: '[data-testid="explorer-search-result-path"]'
    kind: display
  - id: explorer-forward
    selector: '[data-testid="explorer-forward"]'
    kind: interactive
  - id: explorer-nav-newtab
    selector: '[data-testid="explorer-nav-newtab"]'
    kind: interactive
  - id: explorer-nav-node
    selector: '[data-testid="explorer-nav-node"]'
    aliases:
    - '[data-testid="explorer-nav-node"]${fixture.explorer_source_folder_match}'
    - '[data-testid="explorer-nav-node"]${fixture.explorer_source_match} button'
    kind: interactive
  - id: explorer-nav-shortcut
    selector: '[data-testid="explorer-nav-shortcut"]'
    kind: interactive
  - id: explorer-nav-tree
    selector: '[data-testid="explorer-nav-tree"]'
    kind: display
  - id: explorer-new-typed-file
    selector: '[data-testid="explorer-new-typed-file"]'
    kind: interactive
  - id: explorer-new-taoffice-types
    selector: '[data-testid="explorer-new-taoffice-types"]'
    kind: interactive
  - id: explorer-new-office-docx
    selector: '[data-testid="explorer-new-office-docx"]'
    kind: interactive
  - id: explorer-new-office-xlsx
    selector: '[data-testid="explorer-new-office-xlsx"]'
    kind: interactive
  - id: explorer-new-office-pptx
    selector: '[data-testid="explorer-new-office-pptx"]'
    kind: interactive
  - id: explorer-new-office-pdf
    selector: '[data-testid="explorer-new-office-pdf"]'
    kind: interactive
  - id: explorer-new-office-vsdx
    selector: '[data-testid="explorer-new-office-vsdx"]'
    kind: interactive
  - id: explorer-new-office-drawio
    selector: '[data-testid="explorer-new-office-drawio"]'
    kind: interactive
  - id: explorer-new-office-mppx
    selector: '[data-testid="explorer-new-office-mppx"]'
    kind: interactive
  - id: explorer-new-office-png
    selector: '[data-testid="explorer-new-office-png"]'
    kind: interactive
  - id: explorer-new-office-jpg
    selector: '[data-testid="explorer-new-office-jpg"]'
    kind: interactive
  - id: explorer-context-new-taoffice-file
    selector: '[data-testid="explorer-context-new-taoffice-file"]'
    kind: interactive
    optional: true
  - id: explorer-context-new-typed-file
    selector: '[data-testid="explorer-context-new-typed-file"]'
    kind: interactive
  - id: explorer-new-file-dialog
    selector: '[data-testid="explorer-new-file-dialog"]'
    kind: display
  - id: explorer-new-file-type
    selector: '[data-testid="explorer-new-file-type"]'
    kind: interactive
  - id: explorer-new-file-name
    selector: '[data-testid="explorer-new-file-name"]'
    kind: interactive
  - id: explorer-new-file-error
    selector: '[data-testid="explorer-new-file-error"]'
    kind: display
  - id: explorer-new-file-unavailable
    selector: '[data-testid="explorer-new-file-unavailable"]'
    kind: display
    optional: true
  - id: explorer-new-file-cancel
    selector: '[data-testid="explorer-new-file-cancel"]'
    kind: interactive
  - id: explorer-new-file-create
    selector: '[data-testid="explorer-new-file-create"]'
    kind: interactive
  - id: explorer-new-file
    selector: '[data-testid="explorer-new-file"]'
    kind: interactive
  - id: explorer-new-file-md
    selector: '[data-testid="explorer-new-file-md"]'
    kind: interactive
  - id: explorer-new-file-html
    selector: '[data-testid="explorer-new-file-html"]'
    kind: interactive
  - id: explorer-new-file-css
    selector: '[data-testid="explorer-new-file-css"]'
    kind: interactive
  - id: explorer-new-file-js
    selector: '[data-testid="explorer-new-file-js"]'
    kind: interactive
  - id: explorer-new-file-ts
    selector: '[data-testid="explorer-new-file-ts"]'
    kind: interactive
  - id: explorer-new-file-json
    selector: '[data-testid="explorer-new-file-json"]'
    kind: interactive
  - id: explorer-new-folder
    selector: '[data-testid="explorer-new-folder"]'
    kind: interactive
  - id: explorer-preview
    selector: '[data-testid="explorer-preview"]'
    kind: display
  - id: explorer-preview-action-error
    selector: '[data-testid="explorer-preview-action-error"]'
    kind: display
  - id: explorer-preview-bottom
    selector: '[data-testid="explorer-preview-bottom"]'
    kind: interactive
  - id: explorer-preview-maximize
    selector: '[data-testid="explorer-preview-maximize"]'
    kind: interactive
    optional: true
  - id: explorer-preview-close
    selector: '[data-testid="explorer-preview-close"]'
    kind: interactive
  - id: explorer-preview-copy-path
    selector: '[data-testid="explorer-preview-copy-path"]'
    kind: interactive
  - id: explorer-preview-csv
    selector: '[data-testid="explorer-preview-csv"]'
    kind: display
  - id: explorer-preview-error
    selector: '[data-testid="explorer-preview-error"]'
    kind: display
  - id: explorer-preview-image
    selector: '[data-testid="explorer-preview-image"]'
    kind: display
  - id: explorer-preview-loading
    selector: '[data-testid="explorer-preview-loading"]'
    kind: display
  - id: explorer-preview-markdown
    selector: '[data-testid="explorer-preview-markdown"]'
    kind: display
  - id: explorer-preview-metadata
    selector: '[data-testid="explorer-preview-metadata"]'
    kind: display
  - id: explorer-cmd-open
    selector: '[data-testid="explorer-cmd-open"]'
    kind: interactive
  - id: explorer-preview-open
    selector: '[data-testid="explorer-preview-open"]'
    kind: interactive
  - id: explorer-preview-right
    selector: '[data-testid="explorer-preview-right"]'
    kind: interactive
  - id: explorer-preview-sanitized
    selector: '[data-testid="explorer-preview-sanitized"]'
    kind: display
  - id: explorer-preview-settings
    selector: '[data-testid="explorer-preview-settings"]'
    kind: interactive
  - id: explorer-preview-system
    selector: '[data-testid="explorer-preview-system"]'
    kind: interactive
  - id: explorer-preview-text
    selector: '[data-testid="explorer-preview-text"]'
    kind: display
  - id: explorer-preview-truncated
    selector: '[data-testid="explorer-preview-truncated"]'
    kind: display
  - id: explorer-preview-wrap
    selector: '[data-testid="explorer-preview-wrap"]'
    kind: interactive
  - id: explorer-progress
    selector: '[data-testid="explorer-progress"]'
    kind: display
  - id: explorer-properties-close
    selector: '[data-testid="explorer-properties-close"]'
    kind: interactive
  - id: explorer-properties-size
    selector: '[data-testid="explorer-properties-size"]'
    kind: display
  - id: explorer-refresh
    selector: '[data-testid="explorer-refresh"]'
    kind: interactive
  - id: explorer-rename-error
    selector: '[data-testid="explorer-rename-error"]'
    kind: display
  - id: explorer-rename-input
    selector: '[data-testid="explorer-rename-input"]'
    kind: interactive
  - id: explorer-restore-tabs
    selector: '[data-testid="explorer-restore-tabs"]'
    kind: interactive
  - id: explorer-sort-asc
    selector: '[data-testid="explorer-sort-asc"]'
    kind: interactive
  - id: explorer-sort-desc
    selector: '[data-testid="explorer-sort-desc"]'
    kind: interactive
  - id: explorer-sort-mtime
    selector: '[data-testid="explorer-sort-mtime"]'
    kind: interactive
  - id: explorer-sort-name
    selector: '[data-testid="explorer-sort-name"]'
    kind: interactive
  - id: explorer-sort-size
    selector: '[data-testid="explorer-sort-size"]'
    kind: interactive
  - id: explorer-sort-type
    selector: '[data-testid="explorer-sort-type"]'
    kind: interactive
  - id: explorer-status
    selector: '[data-testid="explorer-status"]'
    kind: display
  - id: explorer-tab
    selector: '[data-testid="explorer-tab"]'
    aliases:
    - '[data-testid="explorer-tab"]${fixture.explorer_previews_match}'
    kind: interactive
  - id: explorer-tab-filter-chip
    selector: '[data-testid="explorer-tab-filter-chip"]'
    kind: interactive
  - id: explorer-tab-filter-empty
    selector: '[data-testid="explorer-tab-filter-empty"]'
    kind: display
  - id: explorer-tab-filter-files
    selector: '[data-testid="explorer-tab-filter-files"]'
    kind: interactive
  - id: explorer-tab-filter-folders
    selector: '[data-testid="explorer-tab-filter-folders"]'
    kind: interactive
  - id: explorer-tab-scroll-left
    selector: '[data-testid="explorer-tab-scroll-left"]'
    kind: interactive
  - id: explorer-tab-scroll-right
    selector: '[data-testid="explorer-tab-scroll-right"]'
    kind: interactive
  - id: explorer-tabs-filter-clear
    selector: '[data-testid="explorer-tabs-filter-clear"]'
    kind: interactive
  - id: explorer-tabs-filter-menu
    selector: '[data-testid="explorer-tabs-filter-menu"]'
    kind: display
  - id: explorer-tabs-filter-row
    selector: '[data-testid="explorer-tabs-filter-row"]'
    kind: interactive
  - id: explorer-tabs-filter-search
    selector: '[data-testid="explorer-tabs-filter-search"]'
    kind: interactive
  - id: explorer-tabs-filter-trigger
    selector: '[data-testid="explorer-tabs-filter-trigger"]'
    kind: interactive
  - id: explorer-toast
    selector: '[data-testid="explorer-toast"]'
    kind: display
  - id: explorer-trash-unavailable
    selector: '[data-testid="explorer-trash-unavailable"]'
    kind: display
  - id: explorer-undo
    selector: '[data-testid="explorer-undo"]'
    kind: interactive
  - id: explorer-up
    selector: '[data-testid="explorer-up"]'
    kind: interactive
  - id: explorer-view-details
    selector: '[data-testid="explorer-view-details"]'
    kind: interactive
  - id: explorer-view-hidden
    selector: '[data-testid="explorer-view-hidden"]'
    kind: interactive
  - id: explorer-view-icons
    selector: '[data-testid="explorer-view-icons"]'
    kind: interactive
  - id: explorer-view-list
    selector: '[data-testid="explorer-view-list"]'
    kind: interactive
  - id: terminal-context-explorer
    selector: '[data-testid="terminal-context-explorer"]'
    kind: interactive
  - id: terminal-context-explorer-new
    selector: '[data-testid="terminal-context-explorer-new"]'
    kind: interactive
  - id: explorer-preview-html
    selector: '[data-testid="explorer-preview-html"]'
    kind: display
-->

File Explorer 是 Sessions 下方的独立工作区，Tools 面板不再提供入口；主菜单、工作区导航、项目树、本地终端、Home 与历史恢复统一跳转到这里。目录与支持内部查看的文件共用独立标签，只有显式选择 Code Workspace 或系统应用才离开。新建支持 TXT、MD、HTML、CSS、JS、TS、JSON；搜索支持普通文本、递归、`*`/`?`/`**`/字符类、两种路径分隔符、相对路径、错误重试、进度与取消。Explorer 激活后是 rail-only 表面：左侧重复的 Explorer 边栏与 `toggle-left-sidebar` 不再渲染，切回 Sessions/Workspaces 后各模式的侧栏控件恢复；标签使用 Sessions 同款 `.taomni-tab` 样式、类型图标与共享顺序右键菜单，空白处按下即关闭菜单。TC-EXPLORER-001..011 覆盖导航、预览、选择、文件操作、恢复、多类型新建、真实磁盘搜索、标签溢出分页/过滤、Overview 纳入与删除方式选择、rail-only 侧栏与 Sessions 对齐标签/菜单空白关闭；当前执行证据见 `docs-feature/file-explorer/implementation.md`，不以静态清单宣称原生通过。

TC-EXPLORER-024 覆盖系统“打开方式”传入本地文件后，文件浏览器打开文档、按目录复用标签、选择文件、显示预览并报告失效路径。TC-EXPLORER-025 验证缺少 PDF 模块时保留文档标签并提示安装，用户主动进入模块商店。TC-EXPLORER-026 验证应用已运行时再次通过系统打开文件会复用同 profile 已有实例并交付到现有窗口。
TC-EXPLORER-017 覆盖多选文件夹发送到 SFTP、搜索未打开的 SSH 会话和取消。TC-EXPLORER-018 和 TC-EXPLORER-019 分别验证独立窗口与已打开的 SSH 侧栏预选本地项目、等待确认目标目录并递归上传。TC-EXPLORER-020 验证单个文件、多个文件和文件夹混选的预览与取消，TC-EXPLORER-021 验证独立窗口将混选的文件和文件夹上传到服务器。TC-EXPLORER-022 验证已打开会话的默认目录确认、其他目录的勾选与取消。TC-EXPLORER-023 验证 POSIX 终端所在目录和 /tmp 快捷发送。TC-UIC-DLG-explorer-sftp 验证选择窗口的焦点循环与回焦。
TC-EXPLORER-015 覆盖两个本机文件名搜索入口、显式提交、目录导航与通过模糊名称打开文件。TC-EXPLORER-016 核对独立系统索引探针与检索结果。TC-UIC-DLG-explorer-global-search 验证键盘焦点循环和返回。

## 全局文件打开 / 预览 / 编辑

TC-FILE-OPEN-006 检查工作区入口去重和全局文件设置。TC-FILE-OPEN-049
检查 Mail 附件的只读副本、去重和最终关闭清理，并在完整模块回归中使用已启用的 Mail。
TC-TAOFFICE-009 验证核心查看器打开 gzip TAR、清除筛选与恢复焦点、只读预览、原始文件摘要和解压后的实际内容。
TC-TAOFFICE-010 验证单文件 gzip 预览、直接解压成文件，以及重复解压时保留原有内容。
TC-TAOFFICE-011 验证原生 7z 固实压缩包的预览和解压，TC-TAOFFICE-012 验证浏览器预览显示桌面打开提示。
TC-TAOFFICE-013 覆盖原生固实 RAR4/RAR5 解码、只读预览、准确解压和加密包提示。TC-TAOFFICE-014 覆盖浏览器桌面打开提示。
TC-TAOFFICE-051 在首个归档成员实际写入后验证提取进度、键盘取消、查看器重开及恢复。052 覆盖真实磁盘上的取消及原生应用重启。`archive-compat` 选中两项，均校验同一个 ZIP 中 Stored 和 Deflate 成员以及源压缩包的字节。
TC-TAOFFICE-015/016 覆盖独立 Excel 模块的工作表导航、选中单元格恢复、缓存值与原公式、隐藏工作表、输入文件散列以及原生签名安装和停用。
TC-TAOFFICE-033/034 在 PdfCraft 画布覆盖页面批注、撤销、旋转、排序和移除。033 用平台键盘绑定提交批注和撤销，独立读回关闭时下载的旋转页面、原批注和原件摘要。034 用签名桌面核对实际另存路径、两种页序及重开。[PDF 编辑用例](cases/TC-TAOFFICE-033-pdf-markup-browser.testcase.yaml)
TC-TAOFFICE-178/187 核对共享 PDF 编辑器中每份文档的撤销、系统另存取消、保存副本后关闭，以及磁盘或下载文件的页序和原始文件摘要。

TC-TAOFFICE-187/188 核对保留草稿和恢复页编辑。188 使用签名模块检查 Vault 锁定时的反馈、解锁后恢复和保存件读回。
TC-TAOFFICE-017/018 覆盖 PDF 表单填写、关闭守卫、保存副本和原生文件重新打开。
TC-TAOFFICE-035/036 覆盖跨工作表重算、撤销输入和副本重开后的公式缓存。
TC-TAOFFICE-019/020 覆盖 XLSX 表格列标题只读、数据行文字与数字编辑、输入校验、取消、保存副本、公式保留和原始文件摘要。
TC-TAOFFICE-021/022 覆盖 DOCX 页面、页眉、正文混合格式和表格单元格编辑，以及共享关闭守卫、签名安装、原生另存和副本重开。
TC-TAOFFICE-070/071 在 WordCraft 画布上编辑正文与页眉文本框。070 检查中文组词、正文焦点和撤销重做。两项均读回原路径 DOCX，核对锚点、尺寸和邻近内容，071 使用签名模块从磁盘重开。
TC-TAOFFICE-023/024 覆盖 MSPDI 任务列表及甘特条、筛选、键盘重命名、原生保存和副本重开。
TC-TAOFFICE-025/026 覆盖 WebM 解码、键盘定位完成、真实播放、离开标签暂停及原始媒体摘要。031/032 覆盖 Matroska 的同类行为。Media 0.3.2 在 macOS WKWebView 中通过签名宿主准备 MP4/H.264/AAC 播放副本；回执保留实际容器、解码状态、seeked 和切源历史。003/005 保留真实 WAV 时长及元数据记录，观察器只在已解码且时长有效后读取时间区间，避免 WebKitGTK 在加载初期将未知时长缓存为零。
TC-TAOFFICE-037/038 覆盖新增任务、日期和进度编辑、依赖重算、资源分配、任务删除和保存重开。
TC-TAOFFICE-027/028 覆盖改工期、避开日历例外、更新后续任务及关键路径。检查 MPPX 恢复草稿、另存副本、原路径保存和关闭时的磁盘冲突。签名桌面用例重启应用后恢复保留的排程草稿，保存原路径后检查草稿清理，从版本历史恢复并核对原始文件摘要。
TC-TAOFFICE-055/056 核对本地化 MPX 的任务、前置关系和时差，以及另存 XML 后的原件摘要。签名宿主按 512 MiB 的 MSPDI 输出上限接收 MPX 转换结果，056 打开一份转换后超过 32 MiB 的样本。MPP 导出仍采用 32 MiB 的上限。
TC-TAOFFICE-039/040 覆盖独立渲染文档的来源和隔离、PPTX 主画布与两张缩略图实际解码、缩略图键盘导航、文本编辑、关闭焦点、创建演示文稿与原生另存重开。
TC-TAOFFICE-053/054 和 TC-TAOFFICE-059/060 打开真实的二进制 DOC、PPT，验证随包 WebAssembly 转换器。用例同时覆盖 ODT、RTF 和 ODP，检查转换目标与版式提示，读回 DOCX/PPTX 的实际文字、表格和页序并复核原件摘要。Native 用例走系统保存面板、取消后重试并重开磁盘副本。
TC-TAOFFICE-176/186 验证含易损部件或实际 VBA 项目的 XLSX 保存到独立副本，检查正在输入的单元格、保存后的再次编辑与撤销，保留原件摘要。普通工作簿的原路径冲突见 184，关闭时的保存冲突见 062/183。
TC-TAOFFICE-203 在原生 WebView 验证签名 GridCraft 首次打开、关闭和重开 XLSX，检查两次实际画布内容和原件摘要。
TC-TAOFFICE-180 在启用四个 Craft 模块的冷启动后打开 Word，核对首次打开时的模块状态及双文档共用一次已验签 Wasm 读取。

TC-TAOFFICE-089/090 验证 GridCraft 草稿自动落盘、关闭时保留正在编辑的单元格、重载或重启后的恢复，以及原路径保存和版本还原。Browser 确认 B2 编辑器接收新值，重载后通过恢复对话框读回 B2 和依赖公式。版本历史和草稿恢复位于 File → Info。

TC-TAOFFICE-066/067 验证 WordCraft 的自动草稿、全量撤销、关闭保留、重启恢复及原件版本还原。
TC-TAOFFICE-118/119 对连续分节调整第二节的纸张方向，检查分页、撤销重做、焦点和原路径 DOCX 的两节尺寸、页眉与表格。118 覆盖中文组词期间的键盘焦点，119 使用签名 WordCraft 核对缩放并通过 Ctrl+S 或 ⌘S 保存中文编辑后重开。
TC-TAOFFICE-181/182/190/191 通过签名 WordCraft、DeckCraft、GridCraft 和 PdfCraft 打开包含常规、粗体或未嵌入 CJK 及缺失字体的文档，核对 WASM 启动或打开时的预算内宿主字体请求、引擎注册的真实系统字体、缺失对照反馈以及后续打开的字体结果。画布和打开流程沿用 EXC-CRAFT-CANVAS。

TC-TAOFFICE-177/189 验证 DeckCraft 在撤销时解除关闭保护，保留草稿后恢复添加的幻灯片，并独立读回签名桌面模块写出的原件或 Browser 下载的副本。177 在已编辑文稿中切换简体中文和英文，分别识别放映设置按钮的实际文字。
TC-TAOFFICE-068/069 通过 DeckCraft 功能区选择已登记的版式，从缩略图用 Ctrl+D 或 ⌘D 复制选中的幻灯片，并检查删除后的选中页、撤销和重做。Browser 检查画布文字的中文组词、独立文本框，以及从标题栏菜单进入 File 后用 Escape 返回同一幻灯片。Native 通过签名模块保存原路径，按 PPTX 关系读取页序、图表、备注和新增文本框，再打开文件核对画布及备注。177 实点功能区收起和展开图标，核对画布空间和命令恢复。
TC-TAOFFICE-168 覆盖整行和整列清除内容、跨视口单元格、撤销及原件读回。
TC-TAOFFICE-170 核对行列标题菜单的整行复制和整列剪切、屏外单元格、相对公式和跟随移动的依赖公式、撤销重做及原路径重开。
TC-TAOFFICE-072/073 覆盖 Excel「数据」页签、工作表和结构化表的列筛选值、焦点回返、整行隐藏、撤销重做和 XLSX 保存后读回条件。
TC-TAOFFICE-074 通过实际 PdfCraft 画布验证聚焦 Contact 时用 Ctrl+A 或 ⌘A 全选并通过系统剪贴板替换整值，以及加密表单原路径保存、密码拒绝、权限保留和同路径读回。TC-TAOFFICE-092 验证同一表单的 Vault 草稿恢复及提交。两项用例独立读取保存件的保护参数、权限、表单值和页内容。
TC-UIC-DLG-pdf-password-browser/native 核对加密 PDF 在所属窗口的密码对话框、错密提示、正确密码打开、取消和焦点归还。通过原始文件摘要和仍需输入密码的重开记录核对源文件。
TC-TAOFFICE-079/080 覆盖 PDF 涂黑与清理的权限提示、键盘标记、原件备份确认、完整重写后的页序和表单值，以及恢复上一版本。
TC-TAOFFICE-075/076 覆盖 PPT 切换功能区、当前页效果预览、撤销重做和同路径重开。
TC-TAOFFICE-077/078 覆盖 PowerPoint 画布形状的指针移动、键盘缩放、焦点返回及原路径重开。
TC-TAOFFICE-041/042 覆盖 VSDX 和 VSD 渲染、跨页查找、缩放、恢复与 SVG 导出。
TC-TAOFFICE-043/044 覆盖视频裁剪、缩放、WebM 下载及旧编码播放器的恢复操作。
TC-TAOFFICE-045/046 验证已签名模块的旧格式播放和 MP4 副本裁剪、另存及重开。
TC-TAOFFICE-107 至 TC-TAOFFICE-110 验证 Word DOCM 和 Excel XLSM 只读打开、键盘浏览与源文件摘要。
TC-TAOFFICE-101/102 在 WordCraft 中拆分和合并带有混合格式的段落，检查撤销、输入焦点和原有表格。101 检查浏览器中文组词，102 保存到原路径后重开并独立读回。
TC-TAOFFICE-103/104 在 WordCraft 中添加选区批注，接受或拒绝修订，并独立读回批注和正文。104 另检查未处理修订是否保留在重开前的保存件中。
TC-TAOFFICE-111/112 从 WordCraft 画布进入查找与替换，检查跨格式 run 的匹配、Enter 连续查找后 Tab 进入替换框，以及 Esc 返回文档。111 核对中文组词和批量撤销，112 核对签名桌面单项替换、原路径内容和重开。
TC-TAOFFICE-113/114 通过画布快捷键和命令检索检查选区格式、段落对齐和内置样式。114 用签名 WordCraft 核对 OOXML 和磁盘重开。
TC-TAOFFICE-153 至 156 从 Explorer 打开图文 DOCX/PPTX，验证页面或画布就地编辑、图片像素、撤销重做、保存和重开。153/154 在含五张图的原件内拆段，核对新段焦点、图片与题注，154 另从磁盘核对原始绘图、关系和媒体。

TC-TAOFFICE-139/140 在 WordCraft 核对连续节、奇偶补页、页码、纸张尺寸和缩放。修改后读回正文及原有节、页眉、页脚，140 另从磁盘重开。
TC-TAOFFICE-149/150 验证 WordCraft 的长段落换页、手动分页、奇偶补页、页眉页脚、缩放、查找焦点和进入及离开阅读模式，保留源文件摘要。
TC-TAOFFICE-115 验证从资源管理器打开带签名的 APK 和 JAR、列出签名文件、提取条目及只读预览，并保持源文件摘要。
TC-TAOFFICE-116/117 验证键盘新建 ZIP 与 7z、原生文件选择、在独立归档副本增删成员及精确提取。

TC-TAOFFICE-206 验证 Word、Excel、PowerPoint 顶部功能区可直接切换分类，保留菜单入口，快捷栏默认显示新建和打开。
TC-TAOFFICE-204 验证 Word 和 PowerPoint 的快速访问功能区在打开另一个文档时沿用同一编辑器的设置。
TC-TAOFFICE-205 验证 Excel 空工作区的新建按钮与 GridCraft 内 Ctrl+N 均在独立标签打开新工作簿，不替换当前文件。

TC-FILE-OPEN-052 和 TC-FILE-OPEN-053 验证从 Workspace 双击打开工作簿与普通文件、复用并恢复标签，以及 Explorer 中的独立文档及其只读状态。

<!-- feature
id: F-FILEOPEN-1
title: Global File Opening and Shared Viewers
status: implemented
area: files/viewer
components: [ViewerShell, LiveWindow, GitSidebar, NotepadEditor, ImageViewer, MarkdownEditor, MarkdownImport, FileOpenSettings]
files:
  - src/components/viewer/ModuleDocumentPane.tsx
  - src/components/viewer/DelimitedDocumentPane.tsx
  - src-tauri/src/viewer/tiff_preview.rs
  - src/components/viewer/ArchiveViewer.tsx
  - src/components/viewer/ArchiveCompression.tsx
  - src-tauri/src/viewer/archive.rs
  - src-tauri/src/viewer/archive/tar_archive.rs
  - src-tauri/src/viewer/archive/compressed_file.rs
  - src-tauri/src/viewer/archive/seven_zip.rs
  - src-tauri/plugins/taoffice-video/frontend/index.js
  - src-tauri/plugins/taoffice-video/frontend/VideoExport.js
  - src-tauri/plugins/taoffice-video/src/**
  - src-tauri/plugins/taoffice-ppt/renderer/**
  - src-tauri/plugins/taoffice-visio/renderer/**
  - src-tauri/plugins/taoffice-image/renderer/**
  - src-tauri/plugins/taoffice-image/heif-wasm/src/**
  - src-tauri/src/viewer/document_copy.rs
  - src/lib/openFile/mediaStream.ts
  - src-tauri/plugins/taoffice-pdf/renderer/PdfViewer.jsx
  - src-tauri/plugins/taoffice-pdf/renderer/PdfPage.jsx
  - src-tauri/plugins/taoffice-pdf/renderer/PdfPageStrip.jsx
  - src-tauri/plugins/taoffice-pdf/renderer/usePdfPageStrip.js
  - src-tauri/plugins/taoffice-pdf/renderer/pdfPageStrip.js
  - src-tauri/plugins/taoffice-pdf/renderer/PdfNavigation.jsx
  - src-tauri/plugins/taoffice-pdf/renderer/PdfRibbon.jsx
  - src-tauri/plugins/taoffice-pdf/renderer/PdfReadingBar.jsx
  - src-tauri/plugins/taoffice-pdf/renderer/PdfPagePartition.jsx
  - src-tauri/plugins/taoffice-pdf/renderer/PdfPassword.jsx
  - src-tauri/plugins/taoffice-excel/renderer/**
  - src-tauri/plugins/taoffice-word/renderer/WordViewer.jsx
  - src-tauri/plugins/taoffice-word/renderer/WordEditingPage.jsx
  - src-tauri/plugins/taoffice-word/renderer/wordPageLayout.js
  - src-tauri/plugins/taoffice-word/renderer/wordPagedLayout.js
  - src-tauri/plugins/taoffice-word/renderer/wordPaginationWorker.js
  - src-tauri/plugins/taoffice-word/renderer/wordPreviewSections.js
  - src-tauri/plugins/taoffice-word/renderer/wordPreviewFlow.js
  - src-tauri/plugins/taoffice-word/renderer/wordPreviewLines.js
  - src-tauri/plugins/taoffice-word/renderer/wordPreviewMeasure.js
  - src-tauri/plugins/taoffice-word/renderer/WordParagraphEditor.jsx
  - src-tauri/plugins/taoffice-word/renderer/wordParagraphDom.js
  - src-tauri/plugins/taoffice-word/renderer/wordParagraphSelection.js
  - src-tauri/plugins/taoffice-project/renderer/**
  - src-tauri/src/viewer/document_workbook.rs
  - src-tauri/plugins/taoffice-project/src/import/**
  - src/lib/openFile/documentProvider.ts
  - src/components/viewer/markdown/MarkdownExportResultActions.tsx
  - src/lib/openFile/index.ts
  - src/lib/openFile/preferences.ts
  - src/lib/fileOpenTemp.ts
  - src/lib/fileOpenContext.ts
  - src/lib/filePathLinks.ts
  - src/lib/sftpController.ts
  - src/components/settings/FileOpenSettings.tsx
  - src/components/chat/useChatFileLinks.ts
  - src/components/terminal/panel/fileLinks.ts
  - src-tauri/plugins/mail/renderer/client/createAttachmentActions.tsx
  - src/components/viewer/ViewerShell.tsx
  - src/components/viewer/TextEditor.tsx
  - src/components/viewer/ImageViewer.tsx
  - src/components/viewer/markdown/MarkdownEditor.tsx
  - src/components/viewer/markdown/TableWidget.ts
  - src/components/viewer/markdown/TableCell.ts
  - src/components/viewer/markdown/markdownRender.ts
  - src/components/viewer/markdown/MarkdownExportMenu.tsx
  - src/components/viewer/markdown/DrawioExportSettings.tsx
  - src/components/viewer/markdown/DrawioImportDialog.tsx
  - src/components/viewer/markdown/MarkdownDrawioImport.tsx
  - src/components/viewer/markdown/MarkdownDiagramActions.tsx
  - src/components/viewer/markdown/MarkdownDiagramViewer.tsx
  - src/components/viewer/markdown/MarkdownLiveMenu.tsx
  - src/components/viewer/markdown/MarkdownRenderWarnings.tsx
  - src/components/viewer/markdown/markdownRenderFallback.ts
  - src/lib/markdownRemoteImages.ts
  - src-tauri/src/viewer/markdown_images.rs
  - src/components/viewer/markdown/drawioCodec.ts
  - src/components/viewer/markdown/drawioExport.ts
  - src/components/viewer/markdown/drawioImport.ts
  - src/components/viewer/markdown/drawioImageStyle.ts
  - src/components/viewer/markdown/drawioLabels.ts
  - src/components/viewer/markdown/drawioModel.ts
  - src/components/viewer/markdown/drawioRender.ts
  - src/components/viewer/markdown/drawioMermaid.ts
  - src/components/viewer/markdown/diagramActions.tsx
  - src/components/viewer/markdown/diagramExport.ts
  - src/components/viewer/markdown/diagramModel.ts
  - src/components/viewer/markdown/useDiagramView.ts
  - src/components/viewer/markdown/exportDirectory.ts
  - src/components/viewer/markdown/pdfCapture.ts
  - src/components/viewer/markdown/pdfRgb.ts
  - src/components/viewer/markdown/mathExportCss.ts
  - src/components/viewer/markdown/exportPdf.ts
  - src/components/viewer/markdown/pdfPages.ts
  - src/components/viewer/markdown/TableWidget.ts
  - src/components/viewer/markdown/drawioMermaidGeometry.ts
  - src/components/viewer/markdown/wordSvg.ts
  - src/components/viewer/markdown/docxImages.ts
  - src/components/viewer/markdown/exportDocx.ts
  - src-tauri/src/viewer/mod.rs
controls:
  - id: live-window
    selector: '[data-testid="live-window"]'
    kind: display
  - id: git-sidebar
    selector: '[data-testid="git-sidebar"]'
    aliases:
    - '[data-testid="terminal"] [data-testid="git-sidebar"]'
    kind: display
  - id: explorer-terminal-dock
    selector: '[data-testid="explorer-terminal-dock"]'
    kind: display
  - id: live-window-reattach
    selector: '[data-testid="live-window-reattach"]'
    kind: interactive
  - id: live-window-detach
    selector: '[data-testid="live-window-detach"]'
    aliases:
    - '[data-testid="explorer-tab-strip"] [data-testid="live-window-detach"]'
    kind: interactive
  - id: explorer-context-import-markdown
    selector: '[data-testid="explorer-context-import-markdown"]'
    kind: interactive
  - id: markdown-import
    selector: '[data-testid="markdown-import"]'
    kind: interactive
  - id: git-sidebar-resize
    selector: '[data-git-sidebar-resize="true"]'
    kind: interactive
  - id: git-sidebar-show
    selector: '[data-testid="git-sidebar-show"]'
    aliases:
    - '[data-testid="terminal"] [data-testid="git-sidebar-show"]'
    kind: interactive
  - id: git-sidebar-hide
    selector: '[data-testid="git-sidebar-hide"]'
    kind: interactive
  - id: terminal-context-sftp
    selector: '[data-testid="terminal-context-sftp"]'
    kind: interactive
  - id: terminal-context-open-file
    selector: '[data-testid="terminal-context-open-file"]'
    kind: interactive
  - id: explorer-terminal-resize
    selector: '[data-explorer-terminal-resize="true"]'
    kind: interactive
  - id: explorer-terminal-hide
    selector: '[data-testid="explorer-terminal-hide"]'
    kind: interactive
  - id: zmodem-cancel
    selector: '[data-testid="zmodem-cancel"]'
    kind: interactive
  - id: markdown-backlinks
    selector: '[data-testid="markdown-backlinks"]'
    kind: interactive
  - id: markdown-backlinks-list
    selector: '[data-testid="markdown-backlinks-list"]'
    kind: display
  - id: file-open-markdown-restrict-remote
    selector: '[data-testid="file-open-markdown-restrict-remote"]'
    kind: interactive
  - id: markdown-image-proxy-mode
    selector: '[data-testid="markdown-image-proxy-mode"]'
    kind: interactive
  - id: markdown-image-custom-proxy-panel
    selector: '[data-testid="markdown-image-custom-proxy-panel"]'
    kind: display
  - id: markdown-image-proxy-host
    selector: '[data-testid="markdown-image-custom-proxy-panel"] input[aria-label="Proxy host"]'
    kind: interactive
  - id: markdown-image-proxy-port
    selector: '[data-testid="markdown-image-custom-proxy-panel"] input[type="number"]'
    kind: interactive
  - id: markdown-live-context-menu
    selector: '[data-testid="markdown-live-context-menu"]'
    kind: display
  - id: markdown-live-copy-selection
    selector: '[data-testid="markdown-live-copy-selection"]'
    kind: interactive
  - id: markdown-live-select-all
    selector: '[data-testid="markdown-live-select-all"]'
    kind: interactive
  - id: markdown-image-tools
    selector: '[data-testid="markdown-image-tools"]'
    kind: display
  - id: markdown-export-open-tao
    selector: '[data-testid="markdown-export-open-tao"]'
    kind: interactive
    optional: true
  - id: markdown-export-show-system
    selector: '[data-testid="markdown-export-show-system"]'
    kind: interactive
    optional: true
  - id: file-viewer
    selector: '[data-testid="file-viewer"]'
    kind: display
  - id: document-module-state
    selector: '[data-testid="document-module-state"]'
    kind: display
  - id: document-open-store
    selector: '[data-testid="document-open-store"]'
    kind: interactive
  - id: document-open-system
    selector: '[data-testid="document-open-system"]'
    kind: interactive
  - id: document-readonly
    selector: '[data-testid="document-readonly"]'
    kind: display
  - id: delimited-table
    selector: '[data-testid="delimited-table"]'
    kind: display
  - id: delimited-source
    selector: '[data-testid="delimited-source"]'
    kind: interactive
  - id: taoffice-media
    selector: '[data-testid="taoffice-media"]'
    kind: display
    aliases:
    - 'section[data-testid="taoffice-media"]'
  - id: archive-filter
    selector: '[data-testid="archive-filter"]'
    kind: interactive
  - id: archive-filter-clear
    selector: '[data-testid="archive-filter-clear"]'
    kind: interactive
  - id: archive-entry
    selector: '[data-testid="archive-entry"]'
    kind: display
  - id: archive-extract-here
    selector: '[data-testid="archive-extract-here"]'
    kind: interactive
  - id: archive-extract-to
    selector: '[data-testid="archive-extract-to"]'
    kind: interactive
  - id: archive-extract-entry
    selector: '[data-testid="archive-extract-entry"]'
    kind: interactive
  - id: archive-extraction
    selector: '[data-testid="archive-extraction"]'
    kind: display
  - id: archive-extraction-progress
    selector: '[data-testid="archive-extraction-progress"]'
    kind: display
  - id: archive-extraction-bytes
    selector: '[data-testid="archive-extraction-bytes"]'
    kind: display
  - id: archive-extraction-cancel
    selector: '[data-testid="archive-extraction-cancel"]'
    kind: interactive
  - id: archive-extraction-resume
    selector: '[data-testid="archive-extraction-resume"]'
    kind: interactive
  - id: archive-extraction-discard
    selector: '[data-testid="archive-extraction-discard"]'
    kind: interactive
  - id: archive-preview
    selector: '[data-testid="archive-preview"]'
    kind: interactive
  - id: archive-compression-new
    selector: '[data-testid="archive-compression-new"]'
    kind: interactive
  - id: archive-compression-copy
    selector: '[data-testid="archive-compression-copy"]'
    kind: interactive
  - id: archive-compression-dialog
    selector: '[data-testid="archive-compression-dialog"]'
    kind: display
    optional: true
  - id: archive-compression-format
    selector: '[data-testid="archive-compression-format"]'
    kind: interactive
  - id: archive-compression-add
    selector: '[data-testid="archive-compression-add"]'
    kind: interactive
  - id: archive-compression-include
    selector: '[data-testid="archive-compression-include"]'
    kind: interactive
    optional: true
  - id: archive-compression-remove
    selector: '[data-testid="archive-compression-remove"]'
    kind: interactive
  - id: archive-compression-submit
    selector: '[data-testid="archive-compression-submit"]'
    kind: interactive
  - id: archive-compression-close
    selector: '[data-testid="archive-compression-close"]'
    kind: interactive
    optional: true
  - id: archive-compression-output
    selector: '[data-testid="archive-compression-output"]'
    kind: display
  - id: archive-compression-open
    selector: '[data-testid="archive-compression-open"]'
    kind: interactive
  - id: archive-compression-error
    selector: '[data-testid="archive-compression-error"]'
    kind: display
    optional: true
  - id: archive-output
    selector: '[data-testid="archive-output"]'
    kind: display
  - id: archive-error
    selector: '[data-testid="archive-error"]'
    kind: display
  - id: taoffice-media-player
    selector: '[data-testid="taoffice-media-player"]'
    kind: interactive
    aliases:
    - 'video[data-testid="taoffice-media-player"]'
    - 'video[data-testid="taoffice-media-player"][aria-label="rollout-large.webm"]'
  - id: taoffice-media-error
    selector: '[data-testid="taoffice-media-error"]'
    kind: display
  - id: taoffice-media-playback-mode
    selector: '[data-testid="taoffice-media-playback-mode"]'
    kind: interactive
  - id: taoffice-media-preparing
    selector: '[data-testid="taoffice-media-preparing"]'
    kind: display
    optional: true
  - id: taoffice-media-retry
    selector: '[data-testid="taoffice-media-retry"]'
    kind: interactive
  - id: taoffice-ppt
    selector: '[data-testid="taoffice-ppt"]'
    kind: display
  - id: taoffice-ppt-conversion
    selector: '[data-testid="taoffice-ppt-conversion"]'
    kind: display
  - id: taoffice-ppt-conversion-cancel
    selector: '[data-testid="taoffice-ppt-conversion-cancel"]'
    kind: interactive
  - id: taoffice-ppt-retry
    selector: '[data-testid="taoffice-ppt-retry"]'
    kind: interactive
  - id: taoffice-ppt-ribbon
    selector: '[data-testid="taoffice-ppt-ribbon"]'
    kind: display
  - id: taoffice-ppt-ribbon-undo
    selector: '[data-testid="taoffice-ppt-ribbon-undo"]'
    kind: interactive
  - id: taoffice-ppt-ribbon-redo
    selector: '[data-testid="taoffice-ppt-ribbon-redo"]'
    kind: interactive
  - id: taoffice-ppt-ribbon-tab-home
    selector: '[data-testid="taoffice-ppt-ribbon-tab-home"]'
    kind: interactive
  - id: taoffice-ppt-ribbon-tab-view
    selector: '[data-testid="taoffice-ppt-ribbon-tab-view"]'
    kind: interactive
  - id: taoffice-ppt-ribbon-tab-insert
    selector: '[data-testid="taoffice-ppt-ribbon-tab-insert"]'
    kind: interactive
  - id: taoffice-ppt-ribbon-tab-transition
    selector: '[data-testid="taoffice-ppt-ribbon-tab-transition"]'
    kind: interactive
  - id: taoffice-ppt-ribbon-tab-design
    selector: '[data-testid="taoffice-ppt-ribbon-tab-design"]'
    kind: interactive
  - id: taoffice-ppt-master-open
    selector: '[data-testid="taoffice-ppt-master-open"]'
    kind: interactive
  - id: taoffice-ppt-view-master
    selector: '[data-testid="taoffice-ppt-view-master"]'
    kind: interactive
  - id: taoffice-ppt-view-normal
    selector: '[data-testid="taoffice-ppt-view-normal"]'
    kind: interactive
  - id: taoffice-ppt-view-sorter
    selector: '[data-testid="taoffice-ppt-view-sorter"]'
    kind: interactive
  - id: taoffice-ppt-view-notes
    selector: '[data-testid="taoffice-ppt-view-notes"]'
    kind: interactive
  - id: taoffice-ppt-master-view
    selector: '[data-testid="taoffice-ppt-master-view"]'
    kind: display
  - id: taoffice-ppt-master-layout
    selector: '[data-testid="taoffice-ppt-master-layout"]'
    kind: interactive
  - id: taoffice-ppt-master-apply
    selector: '[data-testid="taoffice-ppt-master-apply"]'
    kind: interactive
  - id: taoffice-ppt-master-exit
    selector: '[data-testid="taoffice-ppt-master-exit"]'
    kind: interactive
  - id: taoffice-ppt-master-preview
    selector: '[data-testid="taoffice-ppt-master-preview"]'
    kind: display
  - id: taoffice-ppt-transition-effect
    selector: '[data-testid="taoffice-ppt-transition-effect"]'
    kind: interactive
  - id: taoffice-ppt-transition-preview
    selector: '[data-testid="taoffice-ppt-transition-preview"]'
    kind: interactive
  - id: taoffice-ppt-insert-textbox
    selector: '[data-testid="taoffice-ppt-insert-textbox"]'
    kind: interactive
  - id: taoffice-ppt-connect-shapes
    selector: '[data-testid="taoffice-ppt-connect-shapes"]'
    kind: interactive
  - id: taoffice-ppt-insert-rectangle
    selector: '[data-testid="taoffice-ppt-insert-rectangle"]'
    kind: interactive
  - id: taoffice-ppt-insert-picture
    selector: '[data-testid="taoffice-ppt-insert-picture"]'
    kind: interactive
  - id: taoffice-ppt-picture-file
    selector: '[data-testid="taoffice-ppt-picture-file"]'
    kind: interactive
  - id: taoffice-ppt-ribbon-tab-picture
    selector: '[data-testid="taoffice-ppt-ribbon-tab-picture"]'
    kind: interactive
  - id: taoffice-ppt-picture-align
    selector: '[data-testid="taoffice-ppt-picture-align"]'
    kind: interactive
  - id: taoffice-ppt-picture-forward
    selector: '[data-testid="taoffice-ppt-picture-forward"]'
    kind: interactive
  - id: taoffice-ppt-picture-backward
    selector: '[data-testid="taoffice-ppt-picture-backward"]'
    kind: interactive
  - id: taoffice-ppt-picture-align-dialog
    selector: '[data-testid="taoffice-ppt-picture-align-dialog"]'
    kind: display
  - id: taoffice-ppt-picture-align-target
    selector: '[data-testid="taoffice-ppt-picture-align-target"]'
    kind: interactive
  - id: taoffice-ppt-picture-align-side
    selector: '[data-testid="taoffice-ppt-picture-align-side"]'
    kind: interactive
  - id: taoffice-ppt-picture-align-cancel
    selector: '[data-testid="taoffice-ppt-picture-align-cancel"]'
    kind: interactive
  - id: taoffice-ppt-picture-align-apply
    selector: '[data-testid="taoffice-ppt-picture-align-apply"]'
    kind: interactive
  - id: taoffice-ppt-connector-status
    selector: '[data-testid="taoffice-ppt-connector-status"]'
    kind: display
  - id: taoffice-ppt-animation-open
    selector: '[data-testid="taoffice-ppt-animation-open"]'
    kind: interactive
  - id: taoffice-ppt-ribbon-tab-animation
    selector: '[data-testid="taoffice-ppt-ribbon-tab-animation"]'
    kind: interactive
  - id: taoffice-ppt-ribbon-tab-show
    selector: '[data-testid="taoffice-ppt-ribbon-tab-show"]'
    kind: interactive
  - id: taoffice-ppt-animation-close
    selector: '[data-testid="taoffice-ppt-animation-close"]'
    kind: interactive
  - id: taoffice-ppt-animation-preview
    selector: '[data-testid="taoffice-ppt-animation-preview"]'
    kind: interactive
  - id: taoffice-ppt-animation-clear
    selector: '[data-testid="taoffice-ppt-animation-clear"]'
    kind: interactive
  - id: taoffice-ppt-animation-target
    selector: '[data-testid="taoffice-ppt-animation-target"]'
    kind: interactive
  - id: taoffice-ppt-animation-appear
    selector: '[data-testid="taoffice-ppt-animation-appear"]'
    kind: interactive
  - id: taoffice-ppt-animation-fade
    selector: '[data-testid="taoffice-ppt-animation-fade"]'
    kind: interactive
  - id: taoffice-ppt-animation-fly
    selector: '[data-testid="taoffice-ppt-animation-fly"]'
    kind: interactive
  - id: taoffice-ppt-animation-zoom
    selector: '[data-testid="taoffice-ppt-animation-zoom"]'
    kind: interactive
  - id: taoffice-ppt-animation-none
    selector: '[data-testid="taoffice-ppt-animation-none"]'
    kind: interactive
  - id: taoffice-ppt-animation-pane
    selector: '[data-testid="taoffice-ppt-animation-pane"]'
    kind: display
  - id: taoffice-ppt-animation-item
    selector: '[data-testid="taoffice-ppt-animation-item"]'
    kind: display
  - id: taoffice-ppt-show-first
    selector: '[data-testid="taoffice-ppt-show-first"]'
    kind: interactive
  - id: taoffice-ppt-show-current
    selector: '[data-testid="taoffice-ppt-show-current"]'
    kind: interactive
  - id: taoffice-ppt-show-close
    selector: '[data-testid="taoffice-ppt-show-close"]'
    kind: interactive
  - id: taoffice-ppt-show-back
    selector: '[data-testid="taoffice-ppt-show-back"]'
    kind: interactive
  - id: taoffice-ppt-show-next
    selector: '[data-testid="taoffice-ppt-show-next"]'
    kind: interactive
  - id: taoffice-ppt-show
    selector: '[data-testid="taoffice-ppt-show"]'
    kind: display
  - id: taoffice-ppt-show-scene
    selector: '[data-testid="taoffice-ppt-show-scene"]'
    kind: display
  - id: taoffice-ppt-show-image
    selector: '[data-testid="taoffice-ppt-show-image"]'
    kind: display
  - id: taoffice-ppt-canvas
    selector: '[data-testid="taoffice-ppt-canvas"]'
    kind: display
  - id: taoffice-ppt-canvas-box
    selector: '[data-testid="taoffice-ppt-canvas-box"]'
    kind: interactive
    aliases:
    - '.taoffice-ppt-canvas-objects > .taoffice-ppt-canvas-box:first-child > [data-testid="taoffice-ppt-canvas-box"]'
    - '.taoffice-ppt-canvas-objects > .taoffice-ppt-canvas-box:last-child > [data-testid="taoffice-ppt-canvas-box"]'
  - id: taoffice-ppt-canvas-resize
    selector: '[data-testid="taoffice-ppt-canvas-resize"]'
    kind: interactive
  - id: taoffice-ppt-canvas-text
    selector: '[data-testid="taoffice-ppt-canvas-text"]'
    kind: interactive
  - id: taoffice-ppt-font-bold
    selector: '[data-testid="taoffice-ppt-font-bold"]'
    kind: interactive
  - id: taoffice-ppt-font-italic
    selector: '[data-testid="taoffice-ppt-font-italic"]'
    kind: interactive
  - id: taoffice-ppt-font-underline
    selector: '[data-testid="taoffice-ppt-font-underline"]'
    kind: interactive
  - id: taoffice-ppt-font-strike
    selector: '[data-testid="taoffice-ppt-font-strike"]'
    kind: interactive
  - id: taoffice-ppt-font-size
    selector: '[data-testid="taoffice-ppt-font-size"]'
    kind: interactive
  - id: taoffice-ppt-font-family
    selector: '[data-testid="taoffice-ppt-font-family"]'
    kind: interactive
  - id: taoffice-ppt-font-color
    selector: '[data-testid="taoffice-ppt-font-color"]'
    kind: interactive
  - id: taoffice-ppt-font-color-options
    selector: '[data-testid="taoffice-ppt-font-color-options"]'
    kind: interactive
  - id: taoffice-ppt-font-color-menu
    selector: '[data-testid="taoffice-ppt-font-color-menu"]'
    kind: display
  - id: taoffice-ppt-font-color-accent1
    selector: '[data-testid="taoffice-ppt-font-color-accent1"]'
    kind: interactive
  - id: taoffice-ppt-font-color-d9363e
    selector: '[data-testid="taoffice-ppt-font-color-d9363e"]'
    kind: interactive
  - id: taoffice-ppt-paragraph-bullets
    selector: '[data-testid="taoffice-ppt-paragraph-bullets"]'
    kind: interactive
  - id: taoffice-ppt-paragraph-numbering
    selector: '[data-testid="taoffice-ppt-paragraph-numbering"]'
    kind: interactive
  - id: taoffice-ppt-list-marker
    selector: '[data-testid="taoffice-ppt-list-marker"]'
    kind: display
  - id: taoffice-ppt-paragraph-align-left
    selector: '[data-testid="taoffice-ppt-paragraph-align-left"]'
    kind: interactive
  - id: taoffice-ppt-paragraph-align-center
    selector: '[data-testid="taoffice-ppt-paragraph-align-center"]'
    kind: interactive
  - id: taoffice-ppt-paragraph-align-right
    selector: '[data-testid="taoffice-ppt-paragraph-align-right"]'
    kind: interactive
  - id: taoffice-ppt-font-hint
    selector: '.taoffice-ppt-font-hint'
    kind: display
  - id: taoffice-ppt-edit
    selector: '[data-testid="taoffice-ppt-edit"]'
    kind: interactive
  - id: taoffice-ppt-error
    selector: '[data-testid="taoffice-ppt-error"]'
    kind: display
  - id: taoffice-ppt-new
    selector: '[data-testid="taoffice-ppt-new"]'
    kind: interactive
  - id: taoffice-ppt-new-output
    selector: '[data-testid="taoffice-ppt-new-output"]'
    kind: display
  - id: taoffice-ppt-new-save
    selector: '[data-testid="taoffice-ppt-new-save"]'
    kind: interactive
  - id: taoffice-ppt-new-subtitle
    selector: '[data-testid="taoffice-ppt-new-subtitle"]'
    kind: interactive
  - id: taoffice-ppt-new-title
    selector: '[data-testid="taoffice-ppt-new-title"]'
    kind: interactive
  - id: taoffice-ppt-new-title-label
    selector: '[data-testid="taoffice-ppt-new-title-label"]'
    kind: display
  - id: taoffice-ppt-next
    selector: '[data-testid="taoffice-ppt-next"]'
    kind: interactive
  - id: taoffice-ppt-output
    selector: '[data-testid="taoffice-ppt-output"]'
    kind: display
  - id: taoffice-ppt-paragraph
    selector: '[data-testid="taoffice-ppt-paragraph"]'
    kind: interactive
  - id: taoffice-ppt-position
    selector: '[data-testid="taoffice-ppt-position"]'
    kind: display
  - id: taoffice-ppt-prev
    selector: '[data-testid="taoffice-ppt-prev"]'
    kind: interactive
  - id: taoffice-ppt-move-slide-up
    selector: '[data-testid="taoffice-ppt-move-slide-up"]'
    kind: interactive
  - id: taoffice-ppt-insert-slide
    selector: '[data-testid="taoffice-ppt-insert-slide"]'
    kind: interactive
  - id: taoffice-ppt-slide-layouts
    selector: '[data-testid="taoffice-ppt-slide-layouts"]'
    kind: display
  - id: taoffice-ppt-slide-layout
    selector: '[data-testid="taoffice-ppt-slide-layout"]'
    kind: interactive
  - id: taoffice-ppt-thumbnail-menu
    selector: '[data-testid="taoffice-ppt-thumbnail-menu"]'
    kind: display
  - id: taoffice-ppt-context-new
    selector: '[data-testid="taoffice-ppt-context-new"]'
    kind: interactive
  - id: taoffice-ppt-context-duplicate
    selector: '[data-testid="taoffice-ppt-context-duplicate"]'
    kind: interactive
  - id: taoffice-ppt-context-delete
    selector: '[data-testid="taoffice-ppt-context-delete"]'
    kind: interactive
  - id: taoffice-ppt-context-hide
    selector: '[data-testid="taoffice-ppt-context-hide"]'
    kind: interactive
  - id: taoffice-ppt-context-layout
    selector: '[data-testid="taoffice-ppt-context-layout"]'
    kind: interactive
  - id: taoffice-ppt-canvas-menu
    selector: '[data-testid="taoffice-ppt-canvas-menu"]'
    kind: display
  - id: taoffice-ppt-context-bring-forward
    selector: '[data-testid="taoffice-ppt-context-bring-forward"]'
    kind: interactive
  - id: taoffice-ppt-context-send-backward
    selector: '[data-testid="taoffice-ppt-context-send-backward"]'
    kind: interactive
  - id: taoffice-ppt-context-bring-front
    selector: '[data-testid="taoffice-ppt-context-bring-front"]'
    kind: interactive
  - id: taoffice-ppt-context-send-back
    selector: '[data-testid="taoffice-ppt-context-send-back"]'
    kind: interactive
  - id: taoffice-ppt-context-animate
    selector: '[data-testid="taoffice-ppt-context-animate"]'
    kind: interactive
  - id: taoffice-ppt-context-edit-text
    selector: '[data-testid="taoffice-ppt-context-edit-text"]'
    kind: interactive
  - id: taoffice-ppt-context-copy-text
    selector: '[data-testid="taoffice-ppt-context-copy-text"]'
    kind: interactive
  - id: taoffice-ppt-context-slide-layout
    selector: '[data-testid="taoffice-ppt-context-slide-layout"]'
    kind: interactive
  - id: taoffice-ppt-context-insert-textbox
    selector: '[data-testid="taoffice-ppt-context-insert-textbox"]'
    kind: interactive
  - id: taoffice-ppt-context-insert-rectangle
    selector: '[data-testid="taoffice-ppt-context-insert-rectangle"]'
    kind: interactive
  - id: taoffice-ppt-context-slide-new
    selector: '[data-testid="taoffice-ppt-context-slide-new"]'
    kind: interactive
  - id: taoffice-ppt-context-slide-hide
    selector: '[data-testid="taoffice-ppt-context-slide-hide"]'
    kind: interactive
  - id: taoffice-ppt-context-slide-show
    selector: '[data-testid="taoffice-ppt-context-slide-show"]'
    kind: interactive
  - id: taoffice-ppt-hide-slide
    selector: '[data-testid="taoffice-ppt-hide-slide"]'
    kind: interactive
  - id: taoffice-ppt-duplicate-slide
    selector: '[data-testid="taoffice-ppt-duplicate-slide"]'
    kind: interactive
  - id: taoffice-ppt-delete-slide
    selector: '[data-testid="taoffice-ppt-delete-slide"]'
    kind: interactive
  - id: taoffice-ppt-move-slide-down
    selector: '[data-testid="taoffice-ppt-move-slide-down"]'
    kind: interactive
  - id: taoffice-ppt-notes-toggle
    selector: '[data-testid="taoffice-ppt-notes-toggle"]'
    aliases:
    - '.taoffice-ppt-statusbar [data-testid="taoffice-ppt-notes-toggle"]'
    kind: interactive
  - id: taoffice-ppt-notes-input
    selector: '[data-testid="taoffice-ppt-notes-input"]'
    kind: interactive
  - id: taoffice-ppt-slide-sorter
    selector: '[data-testid="taoffice-ppt-slide-sorter"]'
    kind: display
  - id: taoffice-ppt-notes-page
    selector: '[data-testid="taoffice-ppt-notes-page"]'
    kind: display
  - id: taoffice-ppt-notes-prev
    selector: '[data-testid="taoffice-ppt-notes-prev"]'
    kind: interactive
  - id: taoffice-ppt-notes-next
    selector: '[data-testid="taoffice-ppt-notes-next"]'
    kind: interactive
  - id: taoffice-ppt-status-normal
    selector: '[data-testid="taoffice-ppt-status-normal"]'
    kind: interactive
  - id: taoffice-ppt-status-sorter
    selector: '[data-testid="taoffice-ppt-status-sorter"]'
    kind: interactive
  - id: taoffice-ppt-status-notes
    selector: '[data-testid="taoffice-ppt-status-notes"]'
    kind: interactive
  - id: taoffice-ppt-zoom-out
    selector: '[data-testid="taoffice-ppt-zoom-out"]'
    kind: interactive
  - id: taoffice-ppt-zoom-slider
    selector: '[data-testid="taoffice-ppt-zoom-slider"]'
    kind: interactive
  - id: taoffice-ppt-zoom-in
    selector: '[data-testid="taoffice-ppt-zoom-in"]'
    kind: interactive
  - id: taoffice-ppt-zoom-value
    selector: '[data-testid="taoffice-ppt-zoom-value"]'
    kind: interactive
  - id: taoffice-ppt-zoom-fit
    selector: '[data-testid="taoffice-ppt-zoom-fit"]'
    kind: interactive
  - id: taoffice-ppt-zoom-limit
    selector: '[data-testid="taoffice-ppt-zoom-limit"]'
    kind: display
  - id: taoffice-ppt-slide-viewport
    selector: '[data-testid="taoffice-ppt-slide-viewport"]'
    kind: display
  - id: taoffice-ppt-slide-page
    selector: '[data-testid="taoffice-ppt-slide-page"]'
    kind: display
  - id: taoffice-ppt-preview
    selector: '[data-testid="taoffice-ppt-preview"]'
    kind: display
  - id: taoffice-ppt-save
    selector: '[data-testid="taoffice-ppt-save"]'
    kind: interactive
  - id: taoffice-ppt-save-hint
    selector: '[data-testid="taoffice-ppt-save-hint"]'
    kind: display
  - id: taoffice-ppt-thumbnail
    selector: '[data-testid="taoffice-ppt-thumbnail"]'
    kind: interactive
  - id: taoffice-ppt-thumbnails
    selector: '[data-testid="taoffice-ppt-thumbnails"]'
    kind: display
  - id: taoffice-visio
    selector: '[data-testid="taoffice-visio"]'
    kind: display
  - id: taoffice-visio-copy-output
    selector: '[data-testid="taoffice-visio-copy-output"]'
    kind: display
  - id: taoffice-visio-edit-shapes
    selector: '[data-testid="taoffice-visio-edit-shapes"]'
    kind: interactive
  - id: taoffice-visio-save-copy
    selector: '[data-testid="taoffice-visio-save-copy"]'
    kind: interactive
  - id: taoffice-visio-shape
    selector: '[data-testid="taoffice-visio-shape"]'
    kind: interactive
  - id: taoffice-visio-shape-color
    selector: '[data-testid="taoffice-visio-shape-color"]'
    kind: interactive
  - id: taoffice-visio-shape-position
    selector: '[data-testid="taoffice-visio-shape-position"]'
    kind: interactive
  - id: taoffice-visio-shape-validation
    selector: '.taoffice-visio-editor [role="alert"]'
    kind: display
  - id: taoffice-visio-shape-text
    selector: '[data-testid="taoffice-visio-shape-text"]'
    kind: interactive
    aliases:
    - '[data-testid="taoffice-visio-shape-text"]:enabled'
  - id: taoffice-visio-error
    selector: '[data-testid="taoffice-visio-error"]'
    kind: display
  - id: taoffice-visio-export
    selector: '[data-testid="taoffice-visio-export"]'
    kind: interactive
  - id: taoffice-visio-export-pdf
    selector: '[data-testid="taoffice-visio-export-pdf"]'
    kind: interactive
  - id: taoffice-visio-export-drawio
    selector: '[data-testid="taoffice-visio-export-drawio"]'
    kind: interactive
  - id: taoffice-visio-drawio-dialog
    selector: '[data-testid="taoffice-visio-drawio-dialog"]'
    kind: display
  - id: taoffice-visio-drawio-scope
    selector: '[data-testid="taoffice-visio-drawio-scope"]'
    kind: interactive
  - id: taoffice-visio-drawio-confirm
    selector: '[data-testid="taoffice-visio-drawio-confirm"]'
    kind: interactive
  - id: taoffice-visio-drawio-cancel
    selector: '[data-testid="taoffice-visio-drawio-cancel"]'
    kind: interactive
  - id: taoffice-visio-drawio-result
    selector: '[data-testid="taoffice-visio-drawio-result"]'
    kind: display
  - id: explorer-cmd-open-with
    selector: '[data-testid="explorer-cmd-open-with"]'
    kind: interactive
  - id: file-open-with-taoffice
    selector: '[data-testid="file-open-with-taoffice"]'
    kind: interactive
  - id: side-tab-notepad
    selector: '[data-testid="side-tab-notepad"]'
    kind: interactive
  - id: side-tab-taoffice
    selector: '[data-testid="side-tab-taoffice"]'
    kind: interactive
  - id: taoffice-workspace-drawer
    selector: '[data-testid="taoffice-workspace-drawer"]'
    kind: display
  - id: taoffice-workspace-word
    selector: '[data-testid="taoffice-workspace-word"]'
    kind: interactive
  - id: taoffice-workspace-excel
    selector: '[data-testid="taoffice-workspace-excel"]'
    kind: interactive
  - id: taoffice-workspace-ppt
    selector: '[data-testid="taoffice-workspace-ppt"]'
    kind: interactive
  - id: taoffice-workspace-pdf
    selector: '[data-testid="taoffice-workspace-pdf"]'
    kind: interactive
  - id: taoffice-workspace-visio
    selector: '[data-testid="taoffice-workspace-visio"]'
    kind: interactive
  - id: taoffice-workspace-project
    selector: '[data-testid="taoffice-workspace-project"]'
    kind: interactive
  - id: sidebar-tool-taoffice-image
    selector: '[data-testid="sidebar-tool-taoffice-image"]'
    kind: interactive
  - id: sidebar-tool-taoffice-video
    selector: '[data-testid="sidebar-tool-taoffice-video"]'
    kind: interactive
  - id: document-workspace
    selector: '[data-testid="document-workspace"]'
    kind: display
  - id: taoffice-new-file
    selector: '[data-testid="taoffice-new-file"]'
    kind: interactive
  - id: taoffice-open-file
    selector: '[data-testid="taoffice-open-file"]'
    kind: interactive
  - id: taoffice-main-menu
    selector: '[data-testid="taoffice-main-menu"]'
    kind: interactive
  - id: taoffice-main-menu-popup
    selector: '[data-testid="taoffice-main-menu-popup"]'
    kind: display
  - id: taoffice-menu-file
    selector: '[data-testid="taoffice-menu-file"]'
    kind: interactive
  - id: taoffice-menu-close
    selector: '[data-testid="taoffice-menu-close"]'
    kind: interactive
  - id: taoffice-menu-window
    selector: '[data-testid="taoffice-menu-window"]'
    kind: interactive
  - id: taoffice-menu-active-window
    selector: '[role="menu"] [role="menuitemradio"][aria-checked="true"]'
    kind: interactive
  - id: taoffice-menu-window-item
    selector: '[role="menu"] [role="menuitemradio"]'
    kind: interactive
  - id: taoffice-menu-new
    selector: '[data-testid="taoffice-menu-new"]'
    kind: interactive
  - id: taoffice-menu-open
    selector: '[data-testid="taoffice-menu-open"]'
    kind: interactive
  - id: taoffice-menu-edit
    selector: '[data-testid="taoffice-menu-edit"]'
    kind: interactive
  - id: taoffice-menu-view
    selector: '[data-testid="taoffice-menu-view"]'
    kind: interactive
  - id: taoffice-menu-reading
    selector: '[data-testid="taoffice-menu-reading"]'
    kind: interactive
  - id: taoffice-workspace-toolbar
    selector: '[data-testid="taoffice-workspace-toolbar"]'
    kind: display
  - id: taoffice-diagram-menu
    selector: 'button.taoffice-diagram-menu'
    aliases:
    - '[data-testid="taoffice-drawio-canvas"] >> internal:control=enter-frame >> button.taoffice-diagram-menu'
    kind: interactive
  - id: taoffice-drawio-editor
    selector: '[data-testid="taoffice-drawio-editor"]'
    aliases:
    - '[data-testid="taoffice-drawio-editor"][data-ready="true"][data-dirty="false"]'
    kind: display
  - id: taoffice-drawio-canvas
    selector: '[data-testid="taoffice-drawio-canvas"]'
    kind: display
  - id: taoffice-drawio-save
    selector: '[data-testid="taoffice-drawio-save"]'
    kind: interactive
  - id: taoffice-drawio-save-as
    selector: '[data-testid="taoffice-drawio-save-as"]'
    kind: interactive
  - id: taoffice-drawio-save-dialog
    selector: '[data-testid="taoffice-drawio-save-dialog"]'
    kind: display
  - id: taoffice-drawio-save-format
    selector: '[data-testid="taoffice-drawio-save-format"]'
    kind: interactive
  - id: taoffice-drawio-save-confirm
    selector: '[data-testid="taoffice-drawio-save-confirm"]'
    kind: interactive
  - id: taoffice-drawio-save-cancel
    selector: '[data-testid="taoffice-drawio-save-cancel"]'
    kind: interactive
  - id: taoffice-drawio-saved
    selector: '[data-testid="taoffice-drawio-saved"]'
    kind: display
  - id: taoffice-drawio-language-pending
    selector: '[data-testid="taoffice-drawio-language-pending"]'
    kind: display
    description: Explains when the current diagram will switch to the requested editor language.
  - id: taoffice-drawio-resolve-conflict
    selector: '[data-testid="taoffice-drawio-resolve-conflict"]'
    kind: interactive
    description: Opens a pending conflict after focus has moved away from the original save action.
    optional: true
  - id: taoffice-visio-drawio-error
    selector: '[data-testid="taoffice-visio-drawio-error"]'
    kind: display
  - id: taoffice-visio-export-error
    selector: '[data-testid="taoffice-visio-export-error"]'
    kind: display
  - id: taoffice-visio-export-pending
    selector: '[data-testid="taoffice-visio-export-pending"]'
    kind: display
  - id: taoffice-visio-export-status
    selector: '[data-testid="taoffice-visio-export-status"]'
    kind: display
  - id: taoffice-visio-fidelity
    selector: '[data-testid="taoffice-visio-fidelity"]'
    kind: display
  - id: taoffice-visio-find
    selector: '[data-testid="taoffice-visio-find"]'
    kind: interactive
  - id: taoffice-visio-find-close
    selector: '[data-testid="taoffice-visio-find-close"]'
    kind: interactive
  - id: taoffice-visio-find-input
    selector: '[data-testid="taoffice-visio-find-input"]'
    kind: interactive
  - id: taoffice-visio-find-next
    selector: '[data-testid="taoffice-visio-find-next"]'
    kind: interactive
  - id: taoffice-visio-find-previous
    selector: '[data-testid="taoffice-visio-find-previous"]'
    kind: interactive
  - id: taoffice-visio-find-status
    selector: '[data-testid="taoffice-visio-find-status"]'
    kind: display
  - id: taoffice-visio-fit
    selector: '[data-testid="taoffice-visio-fit"]'
    kind: interactive
  - id: taoffice-visio-next
    selector: '[data-testid="taoffice-visio-next"]'
    kind: interactive
  - id: taoffice-visio-open-system
    selector: '[data-testid="taoffice-visio-open-system"]'
    kind: interactive
  - id: taoffice-visio-page
    selector: '[data-testid="taoffice-visio-page"]'
    kind: display
  - id: taoffice-visio-page-name
    selector: '[data-testid="taoffice-visio-page-name"]'
    kind: display
  - id: taoffice-visio-previous
    selector: '[data-testid="taoffice-visio-previous"]'
    kind: interactive
  - id: taoffice-visio-retry
    selector: '[data-testid="taoffice-visio-retry"]'
    kind: interactive
  - id: taoffice-visio-viewport
    selector: '[data-testid="taoffice-visio-viewport"]'
    kind: interactive
  - id: taoffice-visio-zoom
    selector: '[data-testid="taoffice-visio-zoom"]'
    kind: display
  - id: taoffice-visio-zoom-in
    selector: '[data-testid="taoffice-visio-zoom-in"]'
    kind: interactive
  - id: taoffice-visio-zoom-out
    selector: '[data-testid="taoffice-visio-zoom-out"]'
    kind: interactive
  - id: taoffice-media-export
    selector: '[data-testid="taoffice-media-export"]'
    kind: display
  - id: taoffice-image-viewer
    selector: '[data-testid="taoffice-image-viewer"]'
    kind: display
  - id: taoffice-image-thumbnail
    selector: '[data-testid="taoffice-image-thumbnail"]'
    kind: display
  - id: taoffice-image-dimensions
    selector: '[data-testid="taoffice-image-dimensions"]'
    kind: display
  - id: taoffice-image-error
    selector: '[data-testid="taoffice-image-error"]'
    kind: display
  - id: taoffice-image-copy-error
    selector: '[data-testid="taoffice-image-copy-error"]'
    kind: interactive
  - id: taoffice-image-retry
    selector: '[data-testid="taoffice-image-retry"]'
    kind: interactive
  - id: taoffice-image-open-system
    selector: '[data-testid="taoffice-image-open-system"]'
    kind: interactive
  - id: taoffice-image-zoom
    selector: '[data-testid="taoffice-image-zoom"]'
    kind: interactive
  - id: image-edit-taoffice
    selector: '[data-testid="image-edit-taoffice"]'
    kind: interactive
  - id: taoffice-image-preview-source
    selector: '[data-testid="taoffice-image-preview-source"]'
    kind: display
  - id: taoffice-raster-editor
    selector: '[data-testid="taoffice-raster-editor"]'
    kind: display
  - id: taoffice-raster-size
    selector: '[data-testid="taoffice-raster-size"]'
    kind: display
  - id: taoffice-raster-preview
    selector: '[data-testid="taoffice-raster-preview"]'
    kind: display
  - id: taoffice-image-rotate-left
    selector: '[data-testid="taoffice-image-rotate-left"]'
    kind: interactive
  - id: taoffice-image-rotate-right
    selector: '[data-testid="taoffice-image-rotate-right"]'
    kind: interactive
  - id: taoffice-image-crop
    selector: '[data-testid="taoffice-image-crop"]'
    kind: interactive
  - id: taoffice-image-mark
    selector: '[data-testid="taoffice-image-mark"]'
    kind: interactive
  - id: taoffice-image-undo
    selector: '[data-testid="taoffice-image-undo"]'
    kind: interactive
  - id: taoffice-image-redo
    selector: '[data-testid="taoffice-image-redo"]'
    kind: interactive
  - id: taoffice-image-format
    selector: '[data-testid="taoffice-image-format"]'
    kind: interactive
  - id: taoffice-image-export
    selector: '[data-testid="taoffice-image-export"]'
    kind: interactive
  - id: taoffice-image-raster-error
    selector: '[data-testid="taoffice-image-raster-error"]'
    kind: display
  - id: taoffice-image-raster-output
    selector: '[data-testid="taoffice-image-raster-output"]'
    kind: display
  - id: taoffice-image-region-dialog
    selector: '[data-testid="taoffice-image-region-dialog"]'
    kind: display
  - id: taoffice-image-region-x
    selector: '[data-testid="taoffice-image-region-x"]'
    kind: interactive
  - id: taoffice-image-region-y
    selector: '[data-testid="taoffice-image-region-y"]'
    kind: interactive
  - id: taoffice-image-region-width
    selector: '[data-testid="taoffice-image-region-width"]'
    kind: interactive
  - id: taoffice-image-region-height
    selector: '[data-testid="taoffice-image-region-height"]'
    kind: interactive
  - id: taoffice-image-mark-color
    selector: '[data-testid="taoffice-image-mark-color"]'
    kind: interactive
  - id: taoffice-image-region-confirm
    selector: '[data-testid="taoffice-image-region-confirm"]'
    kind: interactive
  - id: taoffice-image-region-cancel
    selector: '[data-testid="taoffice-image-region-cancel"]'
    kind: interactive
  - id: taoffice-image-region-error
    selector: '[data-testid="taoffice-image-region-error"]'
    kind: display
  - id: taoffice-media-export-cancel
    selector: '[data-testid="taoffice-media-export-cancel"]'
    kind: interactive
  - id: taoffice-media-export-error
    selector: '[data-testid="taoffice-media-export-error"]'
    kind: display
  - id: taoffice-media-export-format
    selector: '[data-testid="taoffice-media-export-format"]'
    kind: interactive
  - id: taoffice-media-export-invalid
    selector: '[data-testid="taoffice-media-export-invalid"]'
    kind: display
  - id: taoffice-media-export-open
    selector: '[data-testid="taoffice-media-export-open"]'
    kind: interactive
  - id: taoffice-media-export-preview
    selector: '[data-testid="taoffice-media-export-preview"]'
    kind: interactive
  - id: taoffice-media-export-save
    selector: '[data-testid="taoffice-media-export-save"]'
    kind: interactive
  - id: taoffice-media-export-saved
    selector: '[data-testid="taoffice-media-export-saved"]'
    kind: display
  - id: taoffice-media-export-status
    selector: '[data-testid="taoffice-media-export-status"]'
    kind: display
  - id: taoffice-media-export-width
    selector: '[data-testid="taoffice-media-export-width"]'
    kind: interactive
  - id: taoffice-media-open-system
    selector: '[data-testid="taoffice-media-open-system"]'
    kind: interactive
  - id: taoffice-media-preparing-cancel
    selector: '[data-testid="taoffice-media-preparing-cancel"]'
    kind: interactive
  - id: taoffice-media-trim-end
    selector: '[data-testid="taoffice-media-trim-end"]'
    kind: interactive
  - id: taoffice-media-trim-start
    selector: '[data-testid="taoffice-media-trim-start"]'
    kind: interactive
  - id: taoffice-excel
    selector: '[data-testid="taoffice-excel"]'
    kind: display
  - id: taoffice-excel-sheet
    selector: '[data-testid="taoffice-excel-sheet"]'
    kind: interactive
  - id: taoffice-excel-grid
    selector: '[data-testid="taoffice-excel-grid"]'
    kind: display
  - id: taoffice-excel-clear-selection
    selector: '[data-testid="taoffice-excel-clear-selection"]'
    kind: interactive
  - id: taoffice-excel-selection-status
    selector: '[data-testid="taoffice-excel-selection-status"]'
    kind: display
  - id: taoffice-excel-calculation
    selector: '[data-testid="taoffice-excel-calculation"]'
    kind: display
  - id: taoffice-excel-cell
    selector: '[data-testid="taoffice-excel-cell"]'
    kind: interactive
  - id: taoffice-excel-cell-menu
    selector: '[data-testid="taoffice-excel-cell-menu"]'
    kind: display
  - id: taoffice-excel-context-copy
    selector: '[data-testid="taoffice-excel-context-copy"]'
    kind: interactive
  - id: taoffice-excel-context-cut
    selector: '[data-testid="taoffice-excel-context-cut"]'
    kind: interactive
  - id: taoffice-excel-context-paste
    selector: '[data-testid="taoffice-excel-context-paste"]'
    kind: interactive
  - id: taoffice-excel-context-clear
    selector: '[data-testid="taoffice-excel-context-clear"]'
    kind: interactive
  - id: taoffice-excel-context-filter
    selector: '[data-testid="taoffice-excel-context-filter"]'
    kind: interactive
  - id: taoffice-excel-context-sort
    selector: '[data-testid="taoffice-excel-context-sort"]'
    kind: interactive
  - id: taoffice-excel-home-copy
    selector: '[data-testid="taoffice-excel-home-copy"]'
    kind: interactive
  - id: taoffice-excel-home-cut
    selector: '[data-testid="taoffice-excel-home-cut"]'
    kind: interactive
  - id: taoffice-excel-home-paste
    selector: '[data-testid="taoffice-excel-home-paste"]'
    kind: interactive
  - id: taoffice-excel-menu-copy
    selector: '[data-testid="taoffice-excel-menu-copy"]'
    kind: interactive
  - id: taoffice-excel-menu-cut
    selector: '[data-testid="taoffice-excel-menu-cut"]'
    kind: interactive
  - id: taoffice-excel-menu-paste
    selector: '[data-testid="taoffice-excel-menu-paste"]'
    kind: interactive
  - id: taoffice-excel-row-header
    selector: '[data-testid="taoffice-excel-row-header"]'
    kind: interactive
  - id: taoffice-excel-column-header
    selector: '[data-testid="taoffice-excel-column-header"]'
    kind: interactive
  - id: taoffice-excel-header-menu
    selector: '[data-testid="taoffice-excel-header-menu"]'
    kind: display
  - id: taoffice-excel-row-copy
    selector: '[data-testid="taoffice-excel-row-copy"]'
    kind: interactive
  - id: taoffice-excel-row-cut
    selector: '[data-testid="taoffice-excel-row-cut"]'
    kind: interactive
  - id: taoffice-excel-row-paste
    selector: '[data-testid="taoffice-excel-row-paste"]'
    kind: interactive
  - id: taoffice-excel-row-insert-above
    selector: '[data-testid="taoffice-excel-row-insert-above"]'
    kind: interactive
  - id: taoffice-excel-row-insert-below
    selector: '[data-testid="taoffice-excel-row-insert-below"]'
    kind: interactive
  - id: taoffice-excel-row-delete
    selector: '[data-testid="taoffice-excel-row-delete"]'
    kind: interactive
  - id: taoffice-excel-row-hide
    selector: '[data-testid="taoffice-excel-row-hide"]'
    kind: interactive
  - id: taoffice-excel-row-unhide
    selector: '[data-testid="taoffice-excel-row-unhide"]'
    kind: interactive
  - id: taoffice-excel-row-height
    selector: '[data-testid="taoffice-excel-row-height"]'
    kind: interactive
  - id: taoffice-excel-copy-error
    selector: '[data-testid="taoffice-excel-copy-error"]'
    kind: display
  - id: taoffice-excel-row-clear
    selector: '[data-testid="taoffice-excel-row-clear"]'
    kind: interactive
  - id: taoffice-excel-col-copy
    selector: '[data-testid="taoffice-excel-col-copy"]'
    kind: interactive
  - id: taoffice-excel-col-cut
    selector: '[data-testid="taoffice-excel-col-cut"]'
    kind: interactive
  - id: taoffice-excel-col-paste
    selector: '[data-testid="taoffice-excel-col-paste"]'
    kind: interactive
  - id: taoffice-excel-col-insert-left
    selector: '[data-testid="taoffice-excel-col-insert-left"]'
    kind: interactive
  - id: taoffice-excel-col-insert-right
    selector: '[data-testid="taoffice-excel-col-insert-right"]'
    kind: interactive
  - id: taoffice-excel-col-delete
    selector: '[data-testid="taoffice-excel-col-delete"]'
    kind: interactive
  - id: taoffice-excel-col-hide
    selector: '[data-testid="taoffice-excel-col-hide"]'
    kind: interactive
  - id: taoffice-excel-col-unhide
    selector: '[data-testid="taoffice-excel-col-unhide"]'
    kind: interactive
  - id: taoffice-excel-col-width
    selector: '[data-testid="taoffice-excel-col-width"]'
    kind: interactive
  - id: taoffice-excel-col-clear
    selector: '[data-testid="taoffice-excel-col-clear"]'
    kind: interactive
  - id: taoffice-excel-sheet-menu
    selector: '[data-testid="taoffice-excel-sheet-menu"]'
    kind: display
  - id: taoffice-excel-sheet-insert
    selector: '[data-testid="taoffice-excel-sheet-insert"]'
    kind: interactive
  - id: taoffice-excel-sheet-rename
    selector: '[data-testid="taoffice-excel-sheet-rename"]'
    kind: interactive
  - id: taoffice-excel-sheet-delete
    selector: '[data-testid="taoffice-excel-sheet-delete"]'
    kind: interactive
  - id: taoffice-excel-sheet-move-left
    selector: '[data-testid="taoffice-excel-sheet-move-left"]'
    kind: interactive
  - id: taoffice-excel-sheet-move-right
    selector: '[data-testid="taoffice-excel-sheet-move-right"]'
    kind: interactive
  - id: taoffice-excel-dimension-dialog
    selector: '[data-testid="taoffice-excel-dimension-dialog"]'
    kind: display
  - id: taoffice-excel-dimension-input
    selector: '[data-testid="taoffice-excel-dimension-input"]'
    kind: interactive
  - id: taoffice-excel-dimension-apply
    selector: '[data-testid="taoffice-excel-dimension-apply"]'
    kind: interactive
  - id: taoffice-excel-dimension-cancel
    selector: '[data-testid="taoffice-excel-dimension-cancel"]'
    kind: interactive
  - id: taoffice-excel-sheet-rename-dialog
    selector: '[data-testid="taoffice-excel-sheet-rename-dialog"]'
    kind: display
  - id: taoffice-excel-sheet-add
    selector: '[data-testid="taoffice-excel-sheet-add"]'
    kind: interactive
  - id: taoffice-excel-tab-name
    selector: '[data-testid="taoffice-excel-tab-name"]'
    kind: interactive
  - id: taoffice-excel-sheet-rename-input
    selector: '[data-testid="taoffice-excel-sheet-rename-input"]'
    kind: interactive
  - id: taoffice-excel-sheet-rename-apply
    selector: '[data-testid="taoffice-excel-sheet-rename-apply"]'
    kind: interactive
  - id: taoffice-excel-sheet-rename-cancel
    selector: '[data-testid="taoffice-excel-sheet-rename-cancel"]'
    kind: interactive
  - id: taoffice-excel-cell-address
    selector: '[data-testid="taoffice-excel-cell-address"]'
    kind: display
  - id: taoffice-excel-formula
    selector: '[data-testid="taoffice-excel-formula"]'
    kind: interactive
  - id: taoffice-excel-formula-cancel
    selector: '[data-testid="taoffice-excel-formula-cancel"]'
    kind: interactive
  - id: taoffice-excel-formula-commit
    selector: '[data-testid="taoffice-excel-formula-commit"]'
    kind: interactive
  - id: taoffice-excel-reference-toggle
    selector: '[data-testid="taoffice-excel-reference-toggle"]'
    kind: interactive
  - id: taoffice-excel-error
    selector: '[data-testid="taoffice-excel-error"]'
    kind: display
  - id: taoffice-excel-readonly
    selector: '[data-testid="taoffice-excel-readonly"]'
    kind: display
    description: Marks legacy workbook tabs as read-only while their worksheet data loads independently.
  - id: taoffice-excel-ribbon
    selector: '[data-testid="taoffice-excel-ribbon"]'
    kind: display
  - id: taoffice-ribbon-more
    selector: '[data-testid="taoffice-ribbon-more"]'
    kind: interactive
  - id: taoffice-ribbon-overflow
    selector: '[data-testid="taoffice-ribbon-overflow"]'
    kind: display
    note: Shows command groups that do not fit the current document workspace.
  - id: taoffice-excel-compatibility
    selector: '[data-testid="taoffice-excel-compatibility"]'
    kind: display
  - id: taoffice-excel-ribbon-tab-home
    selector: '[data-testid="taoffice-excel-ribbon-tab-home"]'
    kind: interactive
  - id: taoffice-excel-ribbon-tab-insert
    selector: '[data-testid="taoffice-excel-ribbon-tab-insert"]'
    kind: interactive
  - id: taoffice-excel-ribbon-tab-data
    selector: '[data-testid="taoffice-excel-ribbon-tab-data"]'
    kind: interactive
  - id: taoffice-excel-ribbon-tab-view
    selector: '[data-testid="taoffice-excel-ribbon-tab-view"]'
    kind: interactive
  - id: taoffice-excel-ribbon-undo
    selector: '[data-testid="taoffice-excel-ribbon-undo"]'
    kind: interactive
  - id: taoffice-excel-ribbon-redo
    selector: '[data-testid="taoffice-excel-ribbon-redo"]'
    kind: interactive
  - id: taoffice-excel-alignment
    selector: '[data-testid="taoffice-excel-alignment"]'
    kind: display
    optional: true
  - id: taoffice-excel-align-left
    selector: '[data-testid="taoffice-excel-align-left"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-align-center
    selector: '[data-testid="taoffice-excel-align-center"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-align-right
    selector: '[data-testid="taoffice-excel-align-right"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-merge
    selector: '[data-testid="taoffice-excel-merge"]'
    kind: interactive
  - id: taoffice-excel-merge-options-menu
    selector: '[data-testid="taoffice-excel-merge-options-menu"]'
    kind: display
  - id: taoffice-excel-merge-options
    selector: '[data-testid="taoffice-excel-merge-options"]'
    kind: interactive
  - id: taoffice-excel-merge-center
    selector: '[data-testid="taoffice-excel-merge-center"]'
    kind: interactive
  - id: taoffice-excel-merge-cells
    selector: '[data-testid="taoffice-excel-merge-cells"]'
    kind: interactive
  - id: taoffice-excel-merge-across
    selector: '[data-testid="taoffice-excel-merge-across"]'
    kind: interactive
  - id: taoffice-excel-merge-unmerge
    selector: '[data-testid="taoffice-excel-merge-unmerge"]'
    kind: interactive
  - id: taoffice-excel-menu-format
    selector: '[data-testid="taoffice-excel-menu-format"]'
    kind: interactive
  - id: taoffice-excel-menu-merge
    selector: '[data-testid="taoffice-excel-menu-merge"]'
    kind: interactive
  - id: taoffice-excel-merge-content
    selector: '[data-testid="taoffice-excel-merge-content"]'
    kind: interactive
  - id: taoffice-excel-merge-fill
    selector: '[data-testid="taoffice-excel-merge-fill"]'
    kind: interactive
  - id: taoffice-excel-merge-cancel
    selector: '[data-testid="taoffice-excel-merge-cancel"]'
    kind: interactive
  - id: taoffice-excel-merge-continue
    selector: '[data-testid="taoffice-excel-merge-continue"]'
    kind: interactive
  - id: taoffice-excel-decimal-increase
    selector: '[data-testid="taoffice-excel-decimal-increase"]'
    kind: interactive
  - id: taoffice-excel-decimal-decrease
    selector: '[data-testid="taoffice-excel-decimal-decrease"]'
    kind: interactive
  - id: taoffice-excel-wrap-text
    selector: '[data-testid="taoffice-excel-wrap-text"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-font-family
    selector: '[data-testid="taoffice-excel-font-family"]'
    kind: interactive
  - id: taoffice-excel-borders
    selector: '[data-testid="taoffice-excel-borders"]'
    kind: interactive
  - id: taoffice-excel-borders-options
    selector: '[data-testid="taoffice-excel-borders-options"]'
    kind: interactive
  - id: taoffice-excel-borders-menu
    selector: '[data-testid="taoffice-excel-borders-menu"]'
    kind: display
  - id: taoffice-excel-borders-all
    selector: '[data-testid="taoffice-excel-borders-all"]'
    kind: interactive
  - id: taoffice-excel-borders-outer
    selector: '[data-testid="taoffice-excel-borders-outer"]'
    kind: interactive
  - id: taoffice-excel-borders-bottom
    selector: '[data-testid="taoffice-excel-borders-bottom"]'
    kind: interactive
  - id: taoffice-excel-borders-none
    selector: '[data-testid="taoffice-excel-borders-none"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-borders-line-color
    selector: '[data-testid="taoffice-excel-borders-line-color"]'
    kind: interactive
    aliases:
      - '[data-testid="taoffice-excel-borders-line-color-automatic"]'
      - '[data-testid="taoffice-excel-borders-line-color-1f2328"]'
      - '[data-testid="taoffice-excel-borders-line-color-d9363e"]'
      - '[data-testid="taoffice-excel-borders-line-color-c77700"]'
      - '[data-testid="taoffice-excel-borders-line-color-1f8a4c"]'
      - '[data-testid="taoffice-excel-borders-line-color-2f6fed"]'
      - '[data-testid="taoffice-excel-borders-line-color-6b3fa0"]'
      - '[data-testid="taoffice-excel-borders-line-color-5b616b"]'
      - '[data-testid="taoffice-excel-borders-line-color-ffffff"]'
  - id: taoffice-excel-borders-line-style
    selector: '[data-testid="taoffice-excel-borders-line-style"]'
    kind: interactive
    aliases:
      - '[data-testid="taoffice-excel-borders-line-style-solid"]'
      - '[data-testid="taoffice-excel-borders-line-style-dashed"]'
      - '[data-testid="taoffice-excel-borders-line-style-dotted"]'
      - '[data-testid="taoffice-excel-borders-line-style-double"]'
      - '[role="menu"]:has([data-testid="taoffice-excel-borders-line-style-solid"])'
  - id: taoffice-excel-underline
    selector: '[data-testid="taoffice-excel-underline"]'
    kind: interactive
  - id: taoffice-excel-vertical-alignment
    selector: '[data-testid="taoffice-excel-vertical-alignment"]'
    kind: display
  - id: taoffice-excel-align-top
    selector: '[data-testid="taoffice-excel-align-top"]'
    kind: interactive
  - id: taoffice-excel-align-middle
    selector: '[data-testid="taoffice-excel-align-middle"]'
    kind: interactive
  - id: taoffice-excel-align-bottom
    selector: '[data-testid="taoffice-excel-align-bottom"]'
    kind: interactive
  - id: taoffice-excel-font-size
    selector: '[data-testid="taoffice-excel-font-size"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-bold
    selector: '[data-testid="taoffice-excel-bold"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-italic
    selector: '[data-testid="taoffice-excel-italic"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-strikethrough
    selector: '[data-testid="taoffice-excel-strikethrough"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-font-color
    selector: '[data-testid="taoffice-excel-font-color"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-font-color-options
    selector: '[data-testid="taoffice-excel-font-color-options"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-font-color-group
    selector: '[data-testid="taoffice-excel-font-color-group"]'
    kind: display
    optional: true
  - id: taoffice-excel-font-color-menu
    selector: '[data-testid="taoffice-excel-font-color-menu"]'
    kind: display
    optional: true
  - id: taoffice-excel-fill-color
    selector: '[data-testid="taoffice-excel-fill-color"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-fill-color-options
    selector: '[data-testid="taoffice-excel-fill-color-options"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-fill-color-group
    selector: '[data-testid="taoffice-excel-fill-color-group"]'
    kind: display
    optional: true
  - id: taoffice-excel-fill-color-menu
    selector: '[data-testid="taoffice-excel-fill-color-menu"]'
    kind: display
    optional: true
  - id: taoffice-excel-font-color-reset
    selector: '[data-testid="taoffice-excel-font-color-reset"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-font-color-1f2328
    selector: '[data-testid="taoffice-excel-font-color-1f2328"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-font-color-d9363e
    selector: '[data-testid="taoffice-excel-font-color-d9363e"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-font-color-c77700
    selector: '[data-testid="taoffice-excel-font-color-c77700"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-font-color-1f8a4c
    selector: '[data-testid="taoffice-excel-font-color-1f8a4c"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-font-color-2f6fed
    selector: '[data-testid="taoffice-excel-font-color-2f6fed"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-font-color-6b3fa0
    selector: '[data-testid="taoffice-excel-font-color-6b3fa0"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-font-color-5b616b
    selector: '[data-testid="taoffice-excel-font-color-5b616b"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-font-color-ffffff
    selector: '[data-testid="taoffice-excel-font-color-ffffff"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-fill-color-reset
    selector: '[data-testid="taoffice-excel-fill-color-reset"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-fill-color-ffe27a
    selector: '[data-testid="taoffice-excel-fill-color-ffe27a"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-fill-color-ffd6a5
    selector: '[data-testid="taoffice-excel-fill-color-ffd6a5"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-fill-color-b9fbc0
    selector: '[data-testid="taoffice-excel-fill-color-b9fbc0"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-fill-color-a0c4ff
    selector: '[data-testid="taoffice-excel-fill-color-a0c4ff"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-fill-color-ffadad
    selector: '[data-testid="taoffice-excel-fill-color-ffadad"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-fill-color-d0bfff
    selector: '[data-testid="taoffice-excel-fill-color-d0bfff"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-fill-color-eef2fb
    selector: '[data-testid="taoffice-excel-fill-color-eef2fb"]'
    kind: interactive
    optional: true
  - id: taoffice-excel-currency
    selector: '[data-testid="taoffice-excel-currency"]'
    kind: interactive
  - id: taoffice-excel-percent
    selector: '[data-testid="taoffice-excel-percent"]'
    kind: interactive
  - id: taoffice-excel-column-width
    selector: '[data-testid="taoffice-excel-column-width"]'
    kind: interactive
  - id: taoffice-excel-apply-width
    selector: '[data-testid="taoffice-excel-apply-width"]'
    kind: interactive
  - id: taoffice-excel-freeze
    selector: '[data-testid="taoffice-excel-freeze"]'
    kind: interactive
  - id: taoffice-excel-auto-filter
    selector: '[data-testid="taoffice-excel-auto-filter"]'
    kind: interactive
  - id: taoffice-excel-sort
    selector: '[data-testid="taoffice-excel-sort"]'
    kind: interactive
  - id: taoffice-excel-sort-popover
    selector: '[data-testid="taoffice-excel-sort-popover"]'
    kind: display
  - id: taoffice-excel-sort-column
    selector: '[data-testid="taoffice-excel-sort-column"]'
    kind: interactive
  - id: taoffice-excel-sort-ascending
    selector: '[data-testid="taoffice-excel-sort-ascending"]'
    kind: interactive
  - id: taoffice-excel-sort-descending
    selector: '[data-testid="taoffice-excel-sort-descending"]'
    kind: interactive
  - id: taoffice-excel-sort-cancel
    selector: '[data-testid="taoffice-excel-sort-cancel"]'
    kind: interactive
  - id: taoffice-excel-sort-apply
    selector: '[data-testid="taoffice-excel-sort-apply"]'
    kind: interactive
  - id: taoffice-excel-insert-column-chart
    selector: '[data-testid="taoffice-excel-insert-column-chart"]'
    kind: interactive
  - id: taoffice-excel-create-table
    selector: '[data-testid="taoffice-excel-create-table"]'
    kind: interactive
  - id: taoffice-excel-table-dialog
    selector: '[data-testid="taoffice-excel-table-dialog"]'
    kind: display
  - id: taoffice-excel-table-range
    selector: '[data-testid="taoffice-excel-table-range"]'
    kind: display
  - id: taoffice-excel-table-name
    selector: '[data-testid="taoffice-excel-table-name"]'
    kind: interactive
  - id: taoffice-excel-table-create
    selector: '[data-testid="taoffice-excel-table-create"]'
    kind: interactive
  - id: taoffice-excel-table-error
    selector: '[data-testid="taoffice-excel-table-error"]'
    kind: display
  - id: taoffice-excel-table-created
    selector: '[data-testid="taoffice-excel-table-created"]'
    kind: display
  - id: taoffice-excel-create-pivot
    selector: '[data-testid="taoffice-excel-create-pivot"]'
    kind: interactive
  - id: taoffice-excel-pivot-dialog
    selector: '[data-testid="taoffice-excel-pivot-dialog"]'
    kind: display
  - id: taoffice-excel-pivot-source
    selector: '[data-testid="taoffice-excel-pivot-source"]'
    kind: display
  - id: taoffice-excel-pivot-group
    selector: '[data-testid="taoffice-excel-pivot-group"]'
    kind: interactive
  - id: taoffice-excel-pivot-value
    selector: '[data-testid="taoffice-excel-pivot-value"]'
    kind: interactive
  - id: taoffice-excel-pivot-destination
    selector: '[data-testid="taoffice-excel-pivot-destination"]'
    kind: interactive
  - id: taoffice-excel-pivot-create
    selector: '[data-testid="taoffice-excel-pivot-create"]'
    kind: interactive
  - id: taoffice-excel-pivot-error
    selector: '[data-testid="taoffice-excel-pivot-error"]'
    kind: display
  - id: taoffice-excel-pivot-status
    selector: '[data-testid="taoffice-excel-pivot-status"]'
    kind: display
  - id: taoffice-excel-refresh-pivot
    selector: '[data-testid="taoffice-excel-refresh-pivot"]'
    kind: interactive
  - id: taoffice-excel-chart
    selector: '[data-testid="taoffice-excel-chart"]'
    kind: display
  - id: taoffice-excel-chart-data
    selector: '[data-testid="taoffice-excel-chart-data"]'
    kind: display
  - id: taoffice-excel-column-filter
    selector: '[data-testid="taoffice-excel-column-filter"]'
    kind: interactive
  - id: taoffice-excel-filter-popover
    selector: '[data-testid="taoffice-excel-filter-popover"]'
    kind: display
  - id: taoffice-excel-filter-value
    selector: '[data-testid="taoffice-excel-filter-value"]'
    kind: interactive
  - id: taoffice-excel-filter-clear
    selector: '[data-testid="taoffice-excel-filter-clear"]'
    kind: interactive
  - id: taoffice-excel-filter-apply
    selector: '[data-testid="taoffice-excel-filter-apply"]'
    kind: interactive
  - id: taoffice-excel-leading-frozen-cell
    selector: 'tr[data-frozen-row="true"] [data-testid="taoffice-excel-cell"][data-address="A1"][data-frozen-column="true"]'
    kind: display
  - id: taoffice-excel-find
    selector: '[data-testid="taoffice-excel-find"]'
    kind: interactive
  - id: taoffice-excel-replace
    selector: '[data-testid="taoffice-excel-replace"]'
    kind: interactive
  - id: taoffice-excel-find-dialog
    selector: '[data-testid="taoffice-excel-find-dialog"]'
    kind: display
  - id: taoffice-excel-find-input
    selector: '[data-testid="taoffice-excel-find-input"]'
    kind: interactive
  - id: taoffice-excel-replacement
    selector: '[data-testid="taoffice-excel-replacement"]'
    kind: interactive
  - id: taoffice-excel-find-close
    selector: '[data-testid="taoffice-excel-find-close"]'
    kind: interactive
  - id: taoffice-excel-find-next
    selector: '[data-testid="taoffice-excel-find-next"]'
    kind: interactive
  - id: taoffice-excel-replace-all
    selector: '[data-testid="taoffice-excel-replace-all"]'
    kind: interactive
  - id: taoffice-excel-find-status
    selector: '[data-testid="taoffice-excel-find-status"]'
    kind: display
  - id: taoffice-excel-edit-cell
    selector: '[data-testid="taoffice-excel-edit-cell"]'
    kind: interactive
  - id: taoffice-excel-cell-editor
    selector: '[data-testid="taoffice-excel-cell-editor"]'
    kind: display
  - id: taoffice-excel-input
    selector: '[data-testid="taoffice-excel-input"]'
    kind: interactive
  - id: taoffice-excel-input-error
    selector: '[data-testid="taoffice-excel-input-error"]'
    kind: display
  - id: taoffice-excel-table-readonly
    selector: '[data-testid="taoffice-excel-table-readonly"]'
    kind: display
  - id: taoffice-excel-save-copy
    selector: '[data-testid="taoffice-excel-save-copy"]'
    kind: interactive
  - id: taoffice-excel-copy-output
    selector: '[data-testid="taoffice-excel-copy-output"]'
    kind: display
  - id: taoffice-pdf-page
    selector: '[data-testid="taoffice-pdf-page"]'
    kind: display
  - id: taoffice-pdf-save-output
    selector: '[data-testid="taoffice-pdf-save-output"]'
    kind: display
  - id: taoffice-word-conversion
    selector: '[data-testid="taoffice-word-conversion"]'
    kind: display
  - id: taoffice-word-conversion-cancel
    selector: '[data-testid="taoffice-word-conversion-cancel"]'
    kind: interactive
  - id: taoffice-word-error
    selector: '[data-testid="taoffice-word-error"]'
    kind: display
  - id: taoffice-word-retry
    selector: '[data-testid="taoffice-word-retry"]'
    kind: interactive
  - id: taoffice-word-preview
    selector: '[data-testid="taoffice-word-preview"]'
    kind: display
  - id: taoffice-craft
    selector: '[data-testid="taoffice-craft"]'
    aliases:
    - 'body[data-live-window] [data-testid="taoffice-craft"] iframe'
    - '.file-workspace-pane:not([hidden]) [data-testid="taoffice-craft"][data-phase="ready"]'
    - '.file-workspace-pane:not([hidden]) [data-testid="taoffice-craft"][data-phase="saved"]'
    - '.file-workspace-pane:not([hidden]) [data-testid="taoffice-craft"][data-phase="dirty"]'
    - '.file-workspace-pane:not([hidden]) [data-testid="taoffice-craft"][data-phase="dirty"] iframe'
    - '.file-workspace-pane:not([hidden]) [data-testid="taoffice-craft"] iframe'
    description: Hosts the signed Craft canvas. Word, Excel and PowerPoint expose the main menu at the start of the title strip, the Collapse button at the right edge of the ribbon and the Expand button at the right edge of the title strip. They save writable documents at their opened paths. File Open from any Craft editor uses the native picker and activates the workspace tab for the selected path. PDF tabs share one editor and keep edits during rapid switching. Word inherits the body's theme font when the DOCX leaves it implicit and uses installed CJK families to render East Asian text. All four editors follow the system’s language preferences until the user chooses the desktop language.
    kind: display
  - id: document-original-save-notice
    selector: '[data-testid="document-original-save-notice"]'
    description: Displays a failure acquiring original-file save or recovery access.
    kind: display
  - id: taoffice-craft-copy
    selector: '[data-testid="taoffice-craft-copy"]'
    kind: interactive
  - id: taoffice-craft-conversion
    selector: '[data-testid="taoffice-craft-conversion"]'
    description: Displays the source and target formats and the layout fidelity limit for imported files.
    kind: display
  - id: taoffice-craft-copy-only
    selector: '[data-testid="taoffice-craft-copy-only"]'
    aliases:
    - '.file-workspace-pane:not([hidden]) [data-testid="taoffice-craft-copy-only"]'
    description: Explains why saving an affected workbook creates a separate XLSX and preserves the original package.
    kind: display
  - id: taoffice-craft-save-conversion
    selector: '[data-testid="taoffice-craft-save-conversion"]'
    description: Saves an imported document to a copy in the current Office format.
    kind: interactive
  - id: taoffice-craft-source-name
    selector: '[data-testid="taoffice-craft-source-name"]'
    description: Shows the original name of the imported document in compatibility mode.
    kind: display
  - id: taoffice-craft-open-copy
    selector: '[data-testid="taoffice-craft-open-copy"]'
    description: Opens the last successfully written Office copy in its own tab.
    kind: interactive
  - id: taoffice-craft-conversion-output
    selector: '[data-testid="taoffice-craft-conversion-output"]'
    description: Shows the name of the saved copy.
    kind: display
  - id: taoffice-craft-failed
    selector: '[data-testid="taoffice-craft-failed"]'
    description: Full-editor failure overlay shown when the Craft sandbox dies or startup times out, with the startup message and retry action.
    kind: display
  - id: taoffice-craft-retry
    selector: '[data-testid="taoffice-craft-retry"]'
    description: Retries opening a file after a Craft startup or import error.
    kind: interactive
  - id: taoffice-craft-status
    selector: '[data-testid="taoffice-craft-status"]'
    kind: display
  - id: taoffice-craft-draft-status
    selector: '[data-testid="taoffice-craft-draft-status"]'
    description: Reports when the editor cannot persist the recovery draft.
    kind: display
    optional: true
  - id: taoffice-craft-export-error
    selector: '[data-testid="taoffice-craft-export-error"]'
    kind: display
    optional: true
    description: Reports failure to save the derived PDF.
  - id: taoffice-craft-copy-export-error
    selector: '[data-testid="taoffice-craft-copy-export-error"]'
    kind: interactive
    optional: true
  - id: taoffice-craft-dismiss-export-error
    selector: '[data-testid="taoffice-craft-dismiss-export-error"]'
    kind: interactive
    optional: true
  - id: taoffice-pdf-notice
    selector: '[data-testid="taoffice-pdf-notice"]'
    aliases:
    - '[data-testid="taoffice-pdf-notice"][data-kind="open"]'
    kind: display
    description: The shared PDF editor reports open, activation, save and runtime failures.
  - id: taoffice-pdf-notice-copy-status
    selector: '[data-testid="taoffice-pdf-notice"] [role="status"]'
    kind: display
    description: Reports whether the error details were copied.
  - id: taoffice-pdf-retry-action
    selector: '[data-testid="taoffice-pdf-retry-action"]'
    kind: interactive
    description: Retries the PDF operation that failed.
  - id: taoffice-pdf-copy-error
    selector: '[data-testid="taoffice-pdf-copy-error"]'
    kind: interactive
  - id: taoffice-pdf-dismiss-error
    selector: '[data-testid="taoffice-pdf-dismiss-error"]'
    kind: interactive
    optional: true
  - id: taoffice-craft-resolve-conflict
    selector: '[data-testid="taoffice-craft-resolve-conflict"]'
    description: Opens the pending save conflict when the editor no longer had focus at the time of the disk response.
    kind: interactive
  - id: taoffice-document-save
    selector: '[data-testid="taoffice-document-save"]'
    kind: interactive
  - id: taoffice-document-save-conflict
    selector: '[data-testid="taoffice-document-save-conflict"]'
    description: Offers a read-only view of the current disk bytes and a native chooser for exporting the unsaved draft.
    kind: display
  - id: taoffice-document-conflict-view
    selector: '[data-testid="taoffice-document-conflict-view"]'
    kind: interactive
  - id: taoffice-document-conflict-copy
    selector: '[data-testid="taoffice-document-conflict-copy"]'
    kind: interactive
  - id: taoffice-document-open-backups
    selector: '[data-testid="taoffice-document-open-backups"]'
    kind: interactive
  - id: taoffice-document-open-drafts
    selector: '[data-testid="taoffice-document-open-drafts"]'
    kind: interactive
    description: Opens recovery drafts for the current document, including automatic checkpoints during continuous Craft editing and editable MPPX schedules in Project.
  - id: document-backup-recovery
    selector: '[data-testid="document-backup-recovery"]'
    kind: display
  - id: document-backup-copy
    selector: '[data-testid="document-backup-copy"]'
    kind: interactive
  - id: document-backup-restore
    selector: '[data-testid="document-backup-restore"]'
    kind: interactive
  - id: document-draft-recovery
    selector: '[data-testid="document-draft-recovery"]'
    kind: display
  - id: document-draft-preview
    selector: '[data-testid="document-draft-preview"]'
    kind: interactive
  - id: document-draft-copy
    selector: '[data-testid="document-draft-copy"]'
    kind: interactive
  - id: document-draft-discard
    selector: '[data-testid="document-draft-discard"]'
    kind: interactive
  - id: document-draft-resume
    selector: '[data-testid="document-draft-resume"]'
    kind: interactive
  - id: document-draft-error
    selector: '[data-testid="document-draft-error"]'
    kind: display
  - id: document-draft-copy-error
    selector: '[data-testid="document-draft-copy-error"]'
    kind: interactive
  - id: document-draft-error-copy-status
    selector: '[data-testid="document-draft-error-copy-status"]'
    kind: display
  - id: document-recovery-cancel
    selector: '[data-testid="document-recovery-cancel"]'
    kind: interactive
  - id: taoffice-word-ribbon
    selector: '[data-testid="taoffice-word-ribbon"]'
    kind: display
  - id: taoffice-word-ribbon-undo
    selector: '[data-testid="taoffice-word-ribbon-undo"]'
    kind: interactive
  - id: taoffice-word-ribbon-redo
    selector: '[data-testid="taoffice-word-ribbon-redo"]'
    kind: interactive
  - id: taoffice-word-ribbon-tab-home
    selector: '[data-testid="taoffice-word-ribbon-tab-home"]'
    kind: interactive
  - id: taoffice-word-ribbon-tab-view
    selector: '[data-testid="taoffice-word-ribbon-tab-view"]'
    kind: interactive
  - id: taoffice-word-ribbon-tab-layout
    selector: '[data-testid="taoffice-word-ribbon-tab-layout"]'
    kind: display
  - id: taoffice-word-ribbon-tab-review
    selector: '[data-testid="taoffice-word-ribbon-tab-review"]'
    kind: interactive
  - id: taoffice-word-find
    selector: '[data-testid="taoffice-word-find"]'
    kind: display
  - id: taoffice-word-find-open
    selector: '[data-testid="taoffice-word-find-open"]'
    kind: interactive
  - id: taoffice-word-bold
    selector: '[data-testid="taoffice-word-bold"]'
    kind: interactive
  - id: taoffice-word-italic
    selector: '[data-testid="taoffice-word-italic"]'
    kind: interactive
  - id: taoffice-word-underline
    selector: '[data-testid="taoffice-word-underline"]'
    kind: interactive
  - id: taoffice-word-strike
    selector: '[data-testid="taoffice-word-strike"]'
    kind: interactive
  - id: taoffice-word-font-family
    selector: '[data-testid="taoffice-word-font-family"]'
    kind: interactive
  - id: taoffice-word-font-size
    selector: '[data-testid="taoffice-word-font-size"]'
    kind: interactive
  - id: taoffice-word-font-color
    selector: '[data-testid="taoffice-word-font-color"]'
    kind: interactive
  - id: taoffice-word-align-left
    selector: '[data-testid="taoffice-word-align-left"]'
    kind: interactive
  - id: taoffice-word-align-center
    selector: '[data-testid="taoffice-word-align-center"]'
    kind: interactive
  - id: taoffice-word-align-right
    selector: '[data-testid="taoffice-word-align-right"]'
    kind: interactive
  - id: taoffice-word-align-both
    selector: '[data-testid="taoffice-word-align-both"]'
    kind: interactive
  - id: taoffice-word-style-gallery
    selector: '[data-testid="taoffice-word-style-gallery"]'
    kind: display
  - id: taoffice-word-paragraph-style
    selector: '[data-testid="taoffice-word-paragraph-style"]'
    kind: interactive
  - id: taoffice-word-find-input
    selector: '[data-testid="taoffice-word-find-input"]'
    kind: interactive
  - id: taoffice-word-find-count
    selector: '[data-testid="taoffice-word-find-count"]'
    kind: display
  - id: taoffice-word-find-feedback
    selector: '[data-testid="taoffice-word-find-feedback"]'
    kind: display
  - id: taoffice-word-find-previous
    selector: '[data-testid="taoffice-word-find-previous"]'
    kind: interactive
    optional: true
  - id: taoffice-word-find-next
    selector: '[data-testid="taoffice-word-find-next"]'
    kind: interactive
    optional: true
  - id: taoffice-word-find-close
    selector: '[data-testid="taoffice-word-find-close"]'
    kind: interactive
  - id: taoffice-word-find-toggle-replace
    selector: '[data-testid="taoffice-word-find-toggle-replace"]'
    kind: interactive
  - id: taoffice-word-replace-open
    selector: '[data-testid="taoffice-word-replace-open"]'
    kind: interactive
  - id: taoffice-word-replace-input
    selector: '[data-testid="taoffice-word-replace-input"]'
    kind: interactive
  - id: taoffice-word-replace-current
    selector: '[data-testid="taoffice-word-replace-current"]'
    kind: interactive
  - id: taoffice-word-replace-all
    selector: '[data-testid="taoffice-word-replace-all"]'
    kind: interactive
  - id: taoffice-word-comment-new
    selector: '[data-testid="taoffice-word-comment-new"]'
    kind: interactive
  - id: taoffice-word-comments-toggle
    selector: '[data-testid="taoffice-word-comments-toggle"]'
    kind: interactive
  - id: taoffice-word-comments
    selector: '[data-testid="taoffice-word-comments"]'
    kind: display
  - id: taoffice-word-comment-dialog
    selector: '[data-testid="taoffice-word-comment-dialog"]'
    kind: display
  - id: taoffice-word-comment-range
    selector: '[data-testid="taoffice-word-comment-range"]'
    kind: display
  - id: taoffice-word-comment-text
    selector: '[data-testid="taoffice-word-comment-text"]'
    kind: interactive
  - id: taoffice-word-comment-author
    selector: '[data-testid="taoffice-word-comment-author"]'
    kind: interactive
  - id: taoffice-word-comment-add
    selector: '[data-testid="taoffice-word-comment-add"]'
    kind: interactive
  - id: taoffice-word-comment
    selector: '[data-testid="taoffice-word-comment"]'
    kind: display
  - id: taoffice-word-comment-locate
    selector: '[data-testid="taoffice-word-comment-locate"]'
    kind: interactive
  - id: taoffice-word-comment-cancel
    selector: '[data-testid="taoffice-word-comment-cancel"]'
    kind: interactive
  - id: taoffice-word-track-change
    selector: '[data-testid="taoffice-word-track-change"]'
    kind: interactive
  - id: taoffice-word-track-dialog
    selector: '[data-testid="taoffice-word-track-dialog"]'
    kind: display
  - id: taoffice-word-track-range
    selector: '[data-testid="taoffice-word-track-range"]'
    kind: display
  - id: taoffice-word-track-text
    selector: '[data-testid="taoffice-word-track-text"]'
    kind: interactive
  - id: taoffice-word-track-author
    selector: '[data-testid="taoffice-word-track-author"]'
    kind: interactive
  - id: taoffice-word-track-add
    selector: '[data-testid="taoffice-word-track-add"]'
    kind: interactive
  - id: taoffice-word-track-cancel
    selector: '[data-testid="taoffice-word-track-cancel"]'
    kind: interactive
  - id: taoffice-word-revisions-toggle
    selector: '[data-testid="taoffice-word-revisions-toggle"]'
    kind: interactive
  - id: taoffice-word-revisions-close
    selector: '[data-testid="taoffice-word-revisions-close"]'
    kind: interactive
  - id: taoffice-word-revision
    selector: '[data-testid="taoffice-word-revision"]'
    kind: display
  - id: taoffice-word-revision-accept
    selector: '[data-testid="taoffice-word-revision-accept"]'
    kind: interactive
  - id: taoffice-word-revision-reject
    selector: '[data-testid="taoffice-word-revision-reject"]'
    kind: interactive
  - id: taoffice-word-orientation
    selector: '[data-testid="taoffice-word-orientation"]'
    kind: interactive
  - id: taoffice-word-line-spacing
    selector: '[data-testid="taoffice-word-line-spacing"]'
    kind: interactive
  - id: taoffice-word-indent-increase
    selector: '[data-testid="taoffice-word-indent-increase"]'
    kind: interactive
  - id: taoffice-word-indent-decrease
    selector: '[data-testid="taoffice-word-indent-decrease"]'
    kind: interactive
  - id: taoffice-word-landscape-paper
    selector: '.taoffice-word-sheet[data-orientation="landscape"][style*="width: 11in"]'
    kind: display
  - id: taoffice-word-edit
    selector: '[data-testid="taoffice-word-edit"]'
    kind: interactive
  - id: taoffice-word-page-count
    selector: '[data-testid="taoffice-word-page-count"]'
    kind: display
  - id: taoffice-word-editor
    selector: '[data-testid="taoffice-word-editor"]'
    kind: display
  - id: taoffice-word-textbox
    selector: '[data-testid="taoffice-word-textbox"]'
    kind: display
  - id: taoffice-word-sheet
    selector: '[data-testid="taoffice-word-sheet"]'
    kind: display
  - id: taoffice-word-bullet-marker
    selector: '.taoffice-word-sheet .taoffice-word-bullet-marker'
    kind: display
  - id: taoffice-word-parity-blank
    selector: '[data-testid="taoffice-word-sheet"][data-parity-blank="true"]'
    kind: display
  - id: taoffice-word-textbox-select
    selector: '[data-testid="taoffice-word-textbox-select"]'
    kind: interactive
  - id: taoffice-word-textbox-paragraph
    selector: '[data-testid="taoffice-word-textbox-paragraph"]'
    kind: interactive
  - id: taoffice-word-zoom-in
    selector: '[data-testid="taoffice-word-zoom-in"]'
    kind: interactive
  - id: taoffice-word-zoom-out
    selector: '[data-testid="taoffice-word-zoom-out"]'
    kind: interactive
  - id: taoffice-word-zoom-reset
    selector: '[data-testid="taoffice-word-zoom-reset"]'
    kind: interactive
  - id: taoffice-word-paragraph
    selector: '[data-testid="taoffice-word-paragraph"]'
    kind: interactive
  - id: taoffice-word-structure-status
    selector: '[data-testid="taoffice-word-structure-status"]'
    kind: display
  - id: taoffice-word-save
    selector: '[data-testid="taoffice-word-save"]'
    kind: interactive
  - id: taoffice-word-output
    selector: '[data-testid="taoffice-word-output"]'
    kind: display
  - id: taoffice-word-context-menu
    selector: '[data-testid="taoffice-word-context-menu"]'
    kind: display
  - id: taoffice-word-context-copy
    selector: '[data-testid="taoffice-word-context-copy"]'
    kind: interactive
  - id: taoffice-word-context-cut
    selector: '[data-testid="taoffice-word-context-cut"]'
    kind: interactive
  - id: taoffice-word-context-paste
    selector: '[data-testid="taoffice-word-context-paste"]'
    kind: interactive
  - id: taoffice-word-context-select-all
    selector: '[data-testid="taoffice-word-context-select-all"]'
    kind: interactive
  - id: taoffice-word-context-bold
    selector: '[data-testid="taoffice-word-context-bold"]'
    kind: interactive
  - id: taoffice-word-context-italic
    selector: '[data-testid="taoffice-word-context-italic"]'
    kind: interactive
  - id: taoffice-word-context-underline
    selector: '[data-testid="taoffice-word-context-underline"]'
    kind: interactive
  - id: taoffice-word-context-align
    selector: '[data-testid="taoffice-word-context-align"]'
    kind: interactive
  - id: taoffice-word-context-align-left
    selector: '[data-testid="taoffice-word-context-align-left"]'
    kind: interactive
  - id: taoffice-word-context-align-center
    selector: '[data-testid="taoffice-word-context-align-center"]'
    kind: interactive
  - id: taoffice-word-context-align-right
    selector: '[data-testid="taoffice-word-context-align-right"]'
    kind: interactive
  - id: taoffice-word-context-align-both
    selector: '[data-testid="taoffice-word-context-align-both"]'
    kind: interactive
  - id: taoffice-word-context-indent-increase
    selector: '[data-testid="taoffice-word-context-indent-increase"]'
    kind: interactive
  - id: taoffice-word-context-indent-decrease
    selector: '[data-testid="taoffice-word-context-indent-decrease"]'
    kind: interactive
  - id: taoffice-word-context-comment
    selector: '[data-testid="taoffice-word-context-comment"]'
    kind: interactive
  - id: taoffice-word-context-track-change
    selector: '[data-testid="taoffice-word-context-track-change"]'
    kind: interactive
  - id: taoffice-word-context-caption
    selector: '[data-testid="taoffice-word-context-caption"]'
    kind: interactive
  - id: taoffice-word-context-save-picture
    selector: '[data-testid="taoffice-word-context-save-picture"]'
    kind: interactive
  - id: taoffice-project-schedule
    selector: '[data-testid="taoffice-project-schedule"]'
    kind: display
  - id: taoffice-project-task
    selector: '[data-testid="taoffice-project-task"]'
    kind: display
  - id: taoffice-project-bar
    selector: '[data-testid="taoffice-project-bar"]'
    kind: display
  - id: taoffice-project-filter
    selector: '[data-testid="taoffice-project-filter"]'
    kind: interactive
  - id: taoffice-project-rename
    selector: '[data-testid="taoffice-project-rename"]'
    kind: interactive
  - id: taoffice-project-task-name
    selector: '[data-testid="taoffice-project-task-name"]'
    kind: interactive
  - id: taoffice-project-duration
    selector: '[data-testid="taoffice-project-duration"]'
    kind: interactive
  - id: taoffice-project-duration-input
    selector: '[data-testid="taoffice-project-duration-input"]'
    kind: interactive
  - id: taoffice-project-recalculate
    selector: '[data-testid="taoffice-project-recalculate"]'
    kind: interactive
  - id: taoffice-project-critical
    selector: '[data-testid="taoffice-project-critical"]'
    kind: display
  - id: taoffice-project-save
    selector: '[data-testid="taoffice-project-save"]'
    kind: interactive
  - id: taoffice-project-save-original
    selector: '[data-testid="taoffice-project-save-original"]'
    kind: interactive
  - id: taoffice-project-version-history
    selector: '[data-testid="taoffice-project-version-history"]'
    kind: interactive
    aliases:
    - '[data-testid="file-viewer"][data-active="true"] [data-testid="taoffice-project-version-history"]'
  - id: taoffice-project-original-saved
    selector: '[data-testid="taoffice-project-original-saved"]'
    kind: display
  - id: taoffice-project-resolve-conflict
    selector: '[data-testid="taoffice-project-resolve-conflict"]'
    kind: interactive
    optional: true
  - id: taoffice-project-excel-export
    selector: '[data-testid="taoffice-project-excel-export"]'
    kind: interactive
  - id: taoffice-project-excel-import
    selector: '[data-testid="taoffice-project-excel-import"]'
    kind: interactive
  - id: taoffice-project-mpp-export
    selector: '[data-testid="taoffice-project-mpp-export"]'
    kind: interactive
  - id: taoffice-project-exchange-confirm
    selector: '[data-testid="taoffice-project-exchange-confirm"]'
    kind: interactive
  - id: taoffice-project-exchange-cancel
    selector: '[data-testid="taoffice-project-exchange-cancel"]'
    kind: interactive
  - id: taoffice-project-workbook-choose
    selector: '[data-testid="taoffice-project-workbook-choose"]'
    kind: interactive
  - id: taoffice-project-workbook-file
    selector: '[data-testid="taoffice-project-workbook-file"]'
    kind: interactive
  - id: taoffice-project-exchange-dialog
    selector: '[data-testid="taoffice-project-exchange-dialog"]'
    kind: display
  - id: taoffice-project-exchange-result
    selector: '[data-testid="taoffice-project-exchange-result"]'
    kind: display
  - id: taoffice-project-exchange-error
    selector: '[data-testid="taoffice-project-exchange-error"]'
    kind: display
  - id: taoffice-project-workbook-preview
    selector: '[data-testid="taoffice-project-workbook-preview"]'
    kind: display
  - id: taoffice-project-output
    selector: '[data-testid="taoffice-project-output"]'
    kind: display
  - id: taoffice-project-error
    selector: '[data-testid="taoffice-project-error"]'
    kind: display
  - id: taoffice-project-retry
    selector: '[data-testid="taoffice-project-retry"]'
    kind: interactive
  - id: taoffice-project-details
    selector: '[data-testid="taoffice-project-details"]'
    kind: display
  - id: taoffice-project-open-details
    selector: '[data-testid="taoffice-project-open-details"]'
    kind: interactive
  - id: taoffice-project-add-task
    selector: '[data-testid="taoffice-project-add-task"]'
    kind: interactive
  - id: taoffice-project-new-name
    selector: '[data-testid="taoffice-project-new-name"]'
    kind: interactive
  - id: taoffice-project-create-task
    selector: '[data-testid="taoffice-project-create-task"]'
    kind: interactive
  - id: taoffice-project-task-start
    selector: '[data-testid="taoffice-project-task-start"]'
    kind: interactive
  - id: taoffice-project-task-finish
    selector: '[data-testid="taoffice-project-task-finish"]'
    kind: interactive
  - id: taoffice-project-apply-dates
    selector: '[data-testid="taoffice-project-apply-dates"]'
    kind: interactive
  - id: taoffice-project-task-progress
    selector: '[data-testid="taoffice-project-task-progress"]'
    kind: interactive
  - id: taoffice-project-apply-progress
    selector: '[data-testid="taoffice-project-apply-progress"]'
    kind: interactive
  - id: taoffice-project-predecessor
    selector: '[data-testid="taoffice-project-predecessor"]'
    kind: interactive
  - id: taoffice-project-link-type
    selector: '[data-testid="taoffice-project-link-type"]'
    kind: interactive
  - id: taoffice-project-link-lag
    selector: '[data-testid="taoffice-project-link-lag"]'
    kind: interactive
  - id: taoffice-project-link-lag-unit
    selector: '[data-testid="taoffice-project-link-lag-unit"]'
    kind: interactive
  - id: taoffice-project-apply-link
    selector: '[data-testid="taoffice-project-apply-link"]'
    kind: interactive
  - id: taoffice-project-task-links
    selector: '[data-testid="taoffice-project-task-links"]'
    kind: display
  - id: taoffice-project-resource
    selector: '[data-testid="taoffice-project-resource"]'
    kind: interactive
  - id: taoffice-project-resource-units
    selector: '[data-testid="taoffice-project-resource-units"]'
    kind: interactive
  - id: taoffice-project-apply-resource
    selector: '[data-testid="taoffice-project-apply-resource"]'
    kind: interactive
  - id: taoffice-project-task-assignments
    selector: '[data-testid="taoffice-project-task-assignments"]'
    kind: display
  - id: taoffice-project-remove-task
    selector: '[data-testid="taoffice-project-remove-task"]'
    kind: interactive
  - id: taoffice-project-confirm-remove
    selector: '[data-testid="taoffice-project-confirm-remove"]'
    kind: interactive
  - id: taoffice-project-open-system
    selector: '[data-testid="taoffice-project-open-system"]'
    kind: interactive
  - id: taoffice-pdf-edit-toggle
    selector: '[data-testid="taoffice-pdf-edit-toggle"]'
    kind: interactive
  - id: taoffice-pdf-ribbon-home
    selector: '[data-testid="taoffice-pdf-ribbon-home"]'
    kind: interactive
  - id: taoffice-pdf-ribbon-annotate
    selector: '[data-testid="taoffice-pdf-ribbon-annotate"]'
    kind: interactive
  - id: taoffice-pdf-ribbon-protect
    selector: '[data-testid="taoffice-pdf-ribbon-protect"]'
    kind: interactive
  - id: taoffice-pdf-ribbon-expand
    selector: '[data-testid="taoffice-pdf-ribbon-expand"]'
    kind: interactive
  - id: taoffice-pdf
    selector: '[data-testid="taoffice-pdf"]'
    kind: display
  - id: taoffice-pdf-edit
    selector: '[data-testid="taoffice-pdf-edit"]'
    kind: display
  - id: taoffice-pdf-edit-save
    selector: '[data-testid="taoffice-pdf-edit-save"]'
    kind: interactive
  - id: taoffice-pdf-edit-close
    selector: '[data-testid="taoffice-pdf-edit-close"]'
    kind: interactive
  - id: taoffice-pdf-edit-earlier
    selector: '[data-testid="taoffice-pdf-edit-earlier"]'
    kind: interactive
  - id: taoffice-pdf-edit-later
    selector: '[data-testid="taoffice-pdf-edit-later"]'
    kind: interactive
  - id: taoffice-pdf-edit-remove
    selector: '[data-testid="taoffice-pdf-edit-remove"]'
    kind: interactive
  - id: taoffice-pdf-extract-page
    selector: '[data-testid="taoffice-pdf-extract-page"]'
    kind: interactive
  - id: taoffice-pdf-split-document
    selector: '[data-testid="taoffice-pdf-split-document"]'
    kind: interactive
  - id: taoffice-pdf-merge-pages
    selector: '[data-testid="taoffice-pdf-merge-pages"]'
    kind: interactive
  - id: taoffice-pdf-partition-status
    selector: '[data-testid="taoffice-pdf-partition-status"]'
    kind: display
  - id: taoffice-pdf-partition-dialog
    selector: '[data-testid="taoffice-pdf-partition-dialog"]'
    kind: display
  - id: taoffice-pdf-partition-ranges
    selector: '[data-testid="taoffice-pdf-partition-ranges"]'
    kind: display
  - id: taoffice-pdf-partition-cancel
    selector: '[data-testid="taoffice-pdf-partition-cancel"]'
    kind: interactive
  - id: taoffice-pdf-partition-confirm
    selector: '[data-testid="taoffice-pdf-partition-confirm"]'
    kind: interactive
  - id: taoffice-pdf-edit-rotate
    selector: '[data-testid="taoffice-pdf-edit-rotate"]'
    kind: interactive
    description: 旧 PDF 编辑器的旋转控件。033 和 034 在 PdfCraft 检查旋转流程。074 和 092 的旧禁用断言需随加密文档用例迁移。
  - id: taoffice-pdf-edit-note
    selector: '[data-testid="taoffice-pdf-edit-note"]'
    kind: interactive
  - id: taoffice-pdf-edit-tool
    selector: '[data-testid="taoffice-pdf-edit-tool"]'
    kind: interactive
  - id: taoffice-pdf-text-markup-highlight
    selector: '[data-testid="taoffice-pdf-text-markup-highlight"]'
    kind: interactive
  - id: taoffice-pdf-text-markup-underline
    selector: '[data-testid="taoffice-pdf-text-markup-underline"]'
    kind: interactive
  - id: taoffice-pdf-text-markup-strikeout
    selector: '[data-testid="taoffice-pdf-text-markup-strikeout"]'
    kind: interactive
  - id: taoffice-pdf-highlight-color
    selector: '[data-testid="taoffice-pdf-highlight-color"]'
    kind: interactive
  - id: taoffice-pdf-highlight-color-menu
    selector: '[data-testid="taoffice-pdf-highlight-color-menu"]'
    kind: display
  - id: taoffice-pdf-highlight-color-yellow
    selector: '[data-testid="taoffice-pdf-highlight-color-yellow"]'
    kind: interactive
  - id: taoffice-pdf-highlight-color-green
    selector: '[data-testid="taoffice-pdf-highlight-color-green"]'
    kind: interactive
  - id: taoffice-pdf-highlight-color-blue
    selector: '[data-testid="taoffice-pdf-highlight-color-blue"]'
    kind: interactive
  - id: taoffice-pdf-highlight-color-pink
    selector: '[data-testid="taoffice-pdf-highlight-color-pink"]'
    kind: interactive
  - id: taoffice-pdf-redact-apply
    selector: '[data-testid="taoffice-pdf-redact-apply"]'
    kind: interactive
  - id: taoffice-pdf-sanitize
    selector: '[data-testid="taoffice-pdf-sanitize"]'
    kind: interactive
  - id: taoffice-pdf-protection-dialog
    selector: '[data-testid="taoffice-pdf-protection-dialog"]'
    kind: display
  - id: taoffice-pdf-protection-status
    selector: '[data-testid="taoffice-pdf-protection-status"]'
    kind: display
  - id: taoffice-pdf-protection-cancel
    selector: '[data-testid="taoffice-pdf-protection-cancel"]'
    kind: interactive
  - id: taoffice-pdf-protection-confirm
    selector: '[data-testid="taoffice-pdf-protection-confirm"]'
    kind: interactive
  - id: taoffice-pdf-protection-undo
    selector: '[data-testid="taoffice-pdf-protection-undo"]'
    kind: interactive
    optional: true
  - id: taoffice-pdf-edit-undo
    selector: '[data-testid="taoffice-pdf-edit-undo"]'
    kind: interactive
  - id: taoffice-pdf-edit-output
    selector: '[data-testid="taoffice-pdf-edit-output"]'
    kind: display
  - id: taoffice-pdf-markup
    selector: '[data-testid="taoffice-pdf-markup"]'
    kind: display
  - id: taoffice-pdf-markup-surface
    selector: '[data-testid="taoffice-pdf-markup-surface"]'
    kind: interactive
  - id: taoffice-pdf-annotations
    selector: '[data-testid="taoffice-pdf-annotations"]'
    kind: display
  - id: taoffice-pdf-form-toggle
    selector: '[data-testid="taoffice-pdf-form-toggle"]'
    kind: interactive
  - id: taoffice-pdf-fill-mode
    selector: '[data-testid="taoffice-pdf-fill-mode"]'
    kind: interactive
  - id: taoffice-pdf-form
    selector: '[data-testid="taoffice-pdf-form"]'
    kind: display
  - id: taoffice-pdf-page-fields
    selector: '[data-testid="taoffice-pdf-page-fields"]'
    kind: display
  - id: taoffice-pdf-field-list
    selector: '[data-testid="taoffice-pdf-field-list"]'
    kind: interactive
  - id: taoffice-pdf-form-field
    selector: '[data-testid="taoffice-pdf-form-field"]'
    kind: interactive
  - id: taoffice-pdf-save-copy
    selector: '[data-testid="taoffice-pdf-save-copy"]'
    kind: interactive
  - id: taoffice-pdf-copy-output
    selector: '[data-testid="taoffice-pdf-copy-output"]'
    kind: display
  - id: taoffice-pdf-viewport
    selector: '[data-testid="taoffice-pdf-viewport"]'
    kind: interactive
  - id: taoffice-pdf-find
    selector: '[data-testid="taoffice-pdf-find"]'
    kind: interactive
  - id: taoffice-pdf-search-input
    selector: '[data-testid="taoffice-pdf-search-input"]'
    kind: interactive
  - id: taoffice-pdf-search-submit
    selector: '[data-testid="taoffice-pdf-search-submit"]'
    kind: interactive
  - id: taoffice-pdf-search-previous
    selector: '[data-testid="taoffice-pdf-search-previous"]'
    kind: interactive
  - id: taoffice-pdf-search-next
    selector: '[data-testid="taoffice-pdf-search-next"]'
    kind: interactive
  - id: taoffice-pdf-search-status
    selector: '[data-testid="taoffice-pdf-search-status"]'
    kind: display
  - id: taoffice-pdf-outline-toggle
    selector: '[data-testid="taoffice-pdf-outline-toggle"]'
    kind: interactive
  - id: taoffice-pdf-outline
    selector: '[data-testid="taoffice-pdf-outline"]'
    kind: display
  - id: taoffice-pdf-outline-item
    selector: '[data-testid="taoffice-pdf-outline-item"]'
    kind: interactive
  - id: taoffice-pdf-thumbnails-toggle
    selector: '[data-testid="taoffice-pdf-thumbnails-toggle"]'
    kind: interactive
  - id: taoffice-pdf-thumbnails
    selector: '[data-testid="taoffice-pdf-thumbnails"]'
    kind: display
  - id: taoffice-pdf-thumbnail
    selector: '[data-testid="taoffice-pdf-thumbnail"]'
    kind: interactive
  - id: taoffice-pdf-rail-thumbnails
    selector: '[data-testid="taoffice-pdf-rail-thumbnails"]'
    kind: interactive
  - id: taoffice-pdf-rail-outline
    selector: '[data-testid="taoffice-pdf-rail-outline"]'
    kind: interactive
  - id: taoffice-pdf-text
    selector: '[data-testid="taoffice-pdf-text"]'
    kind: display
  - id: taoffice-pdf-page-count
    selector: '[data-testid="taoffice-pdf-page-count"]'
    kind: display
  - id: taoffice-pdf-page-number
    selector: '[data-testid="taoffice-pdf-page-number"]'
    kind: interactive
  - id: taoffice-pdf-next
    selector: '[data-testid="taoffice-pdf-next"]'
    kind: interactive
  - id: taoffice-pdf-previous
    selector: '[data-testid="taoffice-pdf-previous"]'
    kind: interactive
  - id: taoffice-pdf-zoom-in
    selector: '[data-testid="taoffice-pdf-zoom-in"]'
    kind: interactive
  - id: taoffice-pdf-zoom-out
    selector: '[data-testid="taoffice-pdf-zoom-out"]'
    kind: interactive
  - id: taoffice-pdf-zoom-slider
    selector: '[data-testid="taoffice-pdf-zoom-slider"]'
    kind: interactive
  - id: taoffice-pdf-fit
    selector: '[data-testid="taoffice-pdf-fit"]'
    kind: interactive
  - id: taoffice-pdf-select-tool
    selector: '[data-testid="taoffice-pdf-select-tool"]'
    kind: interactive
  - id: taoffice-pdf-hand-tool
    selector: '[data-testid="taoffice-pdf-hand-tool"]'
    kind: interactive
  - id: taoffice-pdf-rotate
    selector: '[data-testid="taoffice-pdf-rotate"]'
    kind: interactive
  - id: taoffice-pdf-context-menu
    selector: '[data-testid="taoffice-pdf-context-menu"]'
    kind: display
  - id: taoffice-pdf-context-copy
    selector: '[data-testid="taoffice-pdf-context-copy"]'
    kind: interactive
  - id: taoffice-pdf-context-highlight
    selector: '[data-testid="taoffice-pdf-context-highlight"]'
    kind: interactive
  - id: taoffice-pdf-context-underline
    selector: '[data-testid="taoffice-pdf-context-underline"]'
    kind: interactive
  - id: taoffice-pdf-context-strikeout
    selector: '[data-testid="taoffice-pdf-context-strikeout"]'
    kind: interactive
  - id: taoffice-pdf-context-rotate-right
    selector: '[data-testid="taoffice-pdf-context-rotate-right"]'
    kind: interactive
  - id: taoffice-pdf-context-rotate-left
    selector: '[data-testid="taoffice-pdf-context-rotate-left"]'
    kind: interactive
  - id: taoffice-pdf-context-select-tool
    selector: '[data-testid="taoffice-pdf-context-select-tool"]'
    kind: interactive
  - id: taoffice-pdf-context-hand-tool
    selector: '[data-testid="taoffice-pdf-context-hand-tool"]'
    kind: interactive
  - id: taoffice-pdf-context-fit
    selector: '[data-testid="taoffice-pdf-context-fit"]'
    kind: interactive
  - id: taoffice-pdf-context-find
    selector: '[data-testid="taoffice-pdf-context-find"]'
    kind: interactive
  - id: taoffice-pdf-context-toggle-nav
    selector: '[data-testid="taoffice-pdf-context-toggle-nav"]'
    kind: interactive
  - id: taoffice-pdf-thumb-rotate-right
    selector: '[data-testid="taoffice-pdf-thumb-rotate-right"]'
    kind: interactive
  - id: taoffice-pdf-thumb-rotate-left
    selector: '[data-testid="taoffice-pdf-thumb-rotate-left"]'
    kind: interactive
  - id: taoffice-pdf-thumb-move-earlier
    selector: '[data-testid="taoffice-pdf-thumb-move-earlier"]'
    kind: interactive
  - id: taoffice-pdf-thumb-move-later
    selector: '[data-testid="taoffice-pdf-thumb-move-later"]'
    kind: interactive
  - id: taoffice-pdf-thumb-delete
    selector: '[data-testid="taoffice-pdf-thumb-delete"]'
    kind: interactive
  - id: taoffice-pdf-page-error
    selector: '[data-testid="taoffice-pdf-page-error"]'
    kind: display
  - id: taoffice-pdf-error
    selector: '[data-testid="taoffice-pdf-error"]'
    kind: display
  - id: taoffice-pdf-retry
    selector: '[data-testid="taoffice-pdf-retry"]'
    kind: interactive
  - id: taoffice-pdf-password-dialog
    selector: '[data-testid="taoffice-pdf-password-dialog"]'
    kind: display
  - id: taoffice-pdf-password
    selector: '[data-testid="taoffice-pdf-password"]'
    kind: interactive
  - id: taoffice-pdf-password-status
    selector: '[data-testid="taoffice-pdf-password-status"]'
    kind: display
  - id: taoffice-pdf-security
    selector: '[data-testid="taoffice-pdf-security"]'
    kind: display
  - id: taoffice-pdf-unlock
    selector: '[data-testid="taoffice-pdf-unlock"]'
    kind: interactive
  - id: taoffice-pdf-password-cancel
    selector: '[data-testid="taoffice-pdf-password-cancel"]'
    kind: interactive
  - id: taoffice-pdf-password-open
    selector: '[data-testid="taoffice-pdf-password-open"]'
    kind: interactive
  - id: viewer-editor
    selector: '[data-testid="viewer-editor"]'
    kind: interactive
  - id: viewer-save
    selector: '[data-testid="viewer-save"]'
    kind: interactive
  - id: viewer-readonly
    selector: '[data-testid="viewer-readonly"]'
    kind: display
  - id: viewer-save-as
    selector: '[data-testid="viewer-save-as"]'
    kind: interactive
  - id: viewer-conflict
    selector: '[data-testid="viewer-conflict"]'
    kind: display
  - id: viewer-reload
    selector: '[data-testid="viewer-reload"]'
    kind: interactive
  - id: viewer-compare
    selector: '[data-testid="viewer-compare"]'
    kind: interactive
  - id: viewer-keep
    selector: '[data-testid="viewer-keep"]'
    kind: interactive
  - id: viewer-diff
    selector: '[data-testid="viewer-diff"]'
    kind: display
  - id: viewer-error
    selector: '[data-testid="viewer-error"]'
    kind: display
  - id: viewer-retry
    selector: '[data-testid="viewer-retry"]'
    kind: interactive
  - id: viewer-system
    selector: '[data-testid="viewer-system"]'
    kind: interactive
  - id: viewer-operation-error
    selector: '[data-testid="viewer-operation-error"]'
    kind: display
  - id: viewer-cursor
    selector: '[data-testid="viewer-cursor"]'
    kind: display
  - id: viewer-status
    selector: '[data-testid="viewer-status"]'
    kind: display
  - id: viewer-draft-restored
    selector: '[data-testid="viewer-draft-restored"]'
    kind: display
    optional: true
  - id: viewer-large-file
    selector: '[data-testid="viewer-large-file"]'
    kind: display
  - id: viewer-enable-edit
    selector: '[data-testid="viewer-enable-edit"]'
    kind: interactive
  - id: viewer-chunk-next
    selector: '[data-testid="viewer-chunk-next"]'
    kind: interactive
  - id: viewer-chunk-previous
    selector: '[data-testid="viewer-chunk-previous"]'
    kind: interactive
  - id: viewer-find
    selector: '[data-testid="viewer-find"]'
    kind: interactive
  - id: viewer-wrap
    selector: '[data-testid="viewer-wrap"]'
    kind: interactive
  - id: viewer-font-size
    selector: '[data-testid="viewer-font-size"]'
    kind: interactive
  - id: viewer-encoding
    selector: '[data-testid="viewer-encoding"]'
    kind: interactive
  - id: viewer-eol
    selector: '[data-testid="viewer-eol"]'
    kind: interactive
  - id: viewer-close-dialog
    selector: '[data-testid="viewer-close-dialog"]'
    kind: display
    note: Viewers with explicit save or discard decisions (including File Explorer dirty and untitled drafts) use this confirmation. Tao Notepad workspace drafts close after recovery storage succeeds.
  - id: viewer-close-save
    selector: '[data-testid="viewer-close-save"]'
    kind: interactive
  - id: viewer-close-discard
    selector: '[data-testid="viewer-close-discard"]'
    kind: interactive
  - id: viewer-close-keep-draft
    selector: '[data-testid="viewer-close-keep-draft"]'
    kind: interactive
  - id: viewer-close-error
    selector: '[data-testid="viewer-close-error"]'
    kind: display
  - id: viewer-close-cancel
    selector: '[data-testid="viewer-close-cancel"]'
    kind: interactive
  - id: image-viewer
    selector: '[data-testid="image-viewer"]'
    kind: display
  - id: image-render
    selector: '[data-testid="image-render"]'
    kind: display
  - id: image-stage
    selector: '[data-testid="image-stage"]'
    kind: interactive
  - id: image-sanitized
    selector: '[data-testid="image-sanitized"]'
    kind: display
  - id: image-properties
    selector: '[data-testid="image-properties"]'
    kind: display
  - id: image-svg-mode-render
    selector: '[data-testid="image-svg-mode-render"]'
    kind: interactive
  - id: image-svg-mode-code
    selector: '[data-testid="image-svg-mode-code"]'
    kind: interactive
  - id: image-svg-mode-split
    selector: '[data-testid="image-svg-mode-split"]'
    kind: interactive
  - id: image-zoom-in
    selector: '[data-testid="image-zoom-in"]'
    kind: interactive
  - id: image-zoom-out
    selector: '[data-testid="image-zoom-out"]'
    kind: interactive
  - id: image-zoom-fit
    selector: '[data-testid="image-zoom-fit"]'
    kind: interactive
  - id: image-zoom-actual
    selector: '[data-testid="image-zoom-actual"]'
    kind: interactive
  - id: image-rotate-left
    selector: '[data-testid="image-rotate-left"]'
    kind: interactive
  - id: image-rotate-right
    selector: '[data-testid="image-rotate-right"]'
    kind: interactive
  - id: image-flip
    selector: '[data-testid="image-flip"]'
    kind: interactive
  - id: image-background-checker
    selector: '[data-testid="image-background-checker"]'
    kind: interactive
  - id: image-background-light
    selector: '[data-testid="image-background-light"]'
    kind: interactive
  - id: image-background-dark
    selector: '[data-testid="image-background-dark"]'
    kind: interactive
  - id: image-prev
    selector: '[data-testid="image-prev"]'
    kind: interactive
  - id: image-next
    selector: '[data-testid="image-next"]'
    kind: interactive
  - id: image-copy
    selector: '[data-testid="image-copy"]'
    kind: interactive
  - id: image-copy-path
    selector: '[data-testid="image-copy-path"]'
    kind: interactive
  - id: image-save
    selector: '[data-testid="image-save"]'
    kind: interactive
  - id: image-save-as
    selector: '[data-testid="image-save-as"]'
    kind: interactive
  - id: image-export-png
    selector: '[data-testid="image-export-png"]'
    kind: interactive
  - id: image-reveal
    selector: '[data-testid="image-reveal"]'
    kind: interactive
  - id: markdown-editor
    selector: '[data-testid="markdown-editor"]'
    kind: display
  - id: markdown-live
    selector: '[data-testid="markdown-live"]'
    kind: display
    aliases: ['.fv-md-live-surface .cm-cursorLayer']
  - id: markdown-source
    selector: '[data-testid="markdown-source"]'
    kind: display
    aliases: ['.fv-md-source-surface .cm-content']
  - id: markdown-split
    selector: '[data-testid="markdown-split"]'
    kind: display
  - id: markdown-mode-live
    selector: '[data-testid="markdown-mode-live"]'
    kind: interactive
  - id: markdown-mode-source
    selector: '[data-testid="markdown-mode-source"]'
    kind: interactive
  - id: markdown-mode-split
    selector: '[data-testid="markdown-mode-split"]'
    kind: interactive
  - id: markdown-focus
    selector: '[data-testid="markdown-focus"]'
    kind: interactive
  - id: markdown-format-bold
    selector: '[data-testid="markdown-format-bold"]'
    kind: interactive
  - id: markdown-format-italic
    selector: '[data-testid="markdown-format-italic"]'
    kind: interactive
  - id: markdown-format-quote
    selector: '[data-testid="markdown-format-quote"]'
    kind: interactive
  - id: markdown-insert-menu
    selector: '[data-testid="markdown-insert-menu"]'
    kind: interactive
  - id: markdown-outline
    selector: '[data-testid="markdown-outline"]'
    kind: interactive
  - id: markdown-outline-toggle
    selector: '[data-testid="markdown-outline-toggle"]'
    kind: interactive
  - id: markdown-preview
    selector: '[data-testid="markdown-preview"]'
    kind: display
  - id: markdown-live-edit
    selector: '[data-testid="markdown-live-edit"]'
    kind: interactive
  - id: markdown-split-resize
    selector: '[data-testid="markdown-split-resize"]'
    kind: interactive
  - id: markdown-preview-appearance
    selector: '[data-testid="markdown-preview-appearance"]'
    kind: interactive
  - id: markdown-preview-appearance-options
    selector: '[data-testid="markdown-preview-appearance-options"]'
    kind: display
  - id: markdown-heading-options
    selector: '[data-testid="markdown-heading-options"]'
    kind: display
  - id: markdown-heading
    selector: '[data-testid="markdown-heading"]'
    kind: interactive
  - id: markdown-table-widget
    selector: '[data-testid="markdown-table-widget"]'
    kind: interactive
  - id: markdown-image-widget
    selector: '[data-testid="markdown-image-widget"]'
    kind: interactive
  - id: markdown-paste-status
    selector: '[data-testid="markdown-paste-status"]'
    kind: display
  - id: markdown-render-warnings
    selector: '[data-testid="markdown-render-warnings"]'
    kind: display
  - id: markdown-render-warning-item
    selector: '[data-testid="markdown-render-warning-item"]'
    kind: display
  - id: markdown-render-warning-dismiss
    selector: '[data-testid="markdown-render-warning-dismiss"]'
    kind: interactive
  - id: markdown-render-placeholder
    selector: '[data-testid="markdown-render-placeholder"]'
    kind: display
  - id: markdown-export-fileHeader
    selector: '[data-testid="markdown-export-fileHeader"]'
    kind: interactive
  - id: markdown-export
    selector: '[data-testid="markdown-export"]'
    kind: interactive
  - id: markdown-export-menu
    selector: '[data-testid="markdown-export-menu"]'
    kind: display
  - id: markdown-export-html
    selector: '[data-testid="markdown-export-html"]'
    kind: interactive
  - id: markdown-export-pdf
    selector: '[data-testid="markdown-export-pdf"]'
    kind: interactive
  - id: markdown-export-png
    selector: '[data-testid="markdown-export-png"]'
    kind: interactive
  - id: markdown-export-docx
    selector: '[data-testid="markdown-export-docx"]'
    kind: interactive
  - id: markdown-export-markdown
    selector: '[data-testid="markdown-export-markdown"]'
    kind: interactive
  - id: markdown-export-richtext
    selector: '[data-testid="markdown-export-richtext"]'
    kind: interactive
  - id: markdown-export-html-source
    selector: '[data-testid="markdown-export-html-source"]'
    kind: interactive
  - id: markdown-export-print
    selector: '[data-testid="markdown-export-print"]'
    kind: interactive
  - id: markdown-export-settings
    selector: '[data-testid="markdown-export-settings"]'
    kind: display
  - id: markdown-export-toc
    selector: '[data-testid="markdown-export-toc"]'
    kind: interactive
  - id: markdown-export-confirm
    selector: '[data-testid="markdown-export-confirm"]'
    kind: interactive
  - id: markdown-rendered-mermaid
    selector: '.fv-md-mermaid'
    kind: interactive
  - id: markdown-rendered-drawio
    selector: '.fv-md-drawio'
    kind: display
  - id: markdown-original-drawio
    selector: '.fv-md-drawio-source'
    kind: display
  - id: markdown-export-drawio
    selector: '[data-testid="markdown-export-drawio"]'
    kind: interactive
  - id: markdown-import-drawio
    selector: '[data-testid="markdown-import-drawio"]'
    aliases:
    - '.fv-md-format [data-testid="markdown-import-drawio"]'
    - '.fv-md-format [data-testid="markdown-insert-image"] + [data-testid="markdown-import-drawio"]'
    kind: interactive
  - id: markdown-drawio-input
    selector: '[data-testid="markdown-drawio-input"]'
    kind: interactive
  - id: markdown-drawio-export-settings
    selector: '[data-testid="markdown-drawio-export-settings"]'
    kind: display
  - id: markdown-drawio-import-dialog
    selector: '[data-testid="markdown-drawio-import-dialog"]'
    kind: display
  - id: markdown-drawio-import-preview
    selector: '[data-testid="markdown-drawio-import-preview"]'
    kind: display
  - id: markdown-drawio-scope
    selector: '[data-testid="markdown-drawio-scope"]'
    kind: interactive
  - id: markdown-drawio-layout
    selector: '[data-testid="markdown-drawio-layout"]'
    kind: interactive
  - id: markdown-drawio-save
    selector: '[data-testid="markdown-drawio-save"]'
    kind: interactive
  - id: markdown-drawio-copy-link
    selector: '[data-testid="markdown-drawio-copy-link"]'
    kind: interactive
  - id: markdown-drawio-open-link
    selector: '[data-testid="markdown-drawio-open-link"]'
    kind: interactive
  - id: markdown-drawio-select-all
    selector: '[data-testid="markdown-drawio-select-all"]'
    kind: interactive
  - id: markdown-drawio-sheet-check
    selector: '[data-testid="markdown-drawio-sheet-check"]'
    kind: interactive
  - id: markdown-drawio-sheet-preview
    selector: '[data-testid="markdown-drawio-sheet-preview"]'
    kind: interactive
  - id: markdown-drawio-import-diagram
    selector: '[data-testid="markdown-drawio-import-diagram"]'
    kind: interactive
  - id: markdown-drawio-import-text
    selector: '[data-testid="markdown-drawio-import-text"]'
    kind: interactive
  - id: markdown-drawio-import-confirm
    selector: '[data-testid="markdown-drawio-import-confirm"]'
    kind: interactive
  - id: markdown-diagram-viewer
    selector: '[data-testid="markdown-diagram-viewer"]'
    kind: display
  - id: markdown-diagram-tools
    selector: '[data-testid="markdown-diagram-tools"]'
    kind: display
  - id: markdown-diagram-menu
    selector: '[data-testid="markdown-diagram-menu"]'
    kind: display
  - id: markdown-diagram-more
    selector: '[data-testid="markdown-diagram-more"]'
    kind: interactive
  - id: markdown-diagram-close
    selector: '[data-testid="markdown-diagram-close"]'
    kind: interactive
  - id: markdown-diagram-background
    selector: '[data-testid="markdown-diagram-background"]'
    kind: interactive
  - id: markdown-diagram-stage
    selector: '[data-testid="markdown-diagram-stage"]'
    kind: interactive
  - id: markdown-diagram-zoom
    selector: '[data-testid="markdown-diagram-zoom"]'
    kind: display
  - id: markdown-diagram-status
    selector: '[data-testid="markdown-diagram-status"]'
    kind: display
  - id: markdown-diagram-menu-open
    selector: '[data-testid="markdown-diagram-menu-open"]'
    kind: interactive
  - id: markdown-diagram-menu-zoom-in
    selector: '[data-testid="markdown-diagram-menu-zoom-in"]'
    kind: interactive
  - id: markdown-diagram-view-zoom-in
    selector: '[data-testid="markdown-diagram-view-zoom-in"]'
    kind: interactive
  - id: markdown-diagram-menu-zoom-out
    selector: '[data-testid="markdown-diagram-menu-zoom-out"]'
    kind: interactive
  - id: markdown-diagram-view-zoom-out
    selector: '[data-testid="markdown-diagram-view-zoom-out"]'
    kind: interactive
  - id: markdown-diagram-menu-actual
    selector: '[data-testid="markdown-diagram-menu-actual"]'
    kind: interactive
  - id: markdown-diagram-view-actual
    selector: '[data-testid="markdown-diagram-view-actual"]'
    kind: interactive
  - id: markdown-diagram-menu-fit
    selector: '[data-testid="markdown-diagram-menu-fit"]'
    kind: interactive
  - id: markdown-diagram-view-fit
    selector: '[data-testid="markdown-diagram-view-fit"]'
    kind: interactive
  - id: markdown-diagram-menu-width
    selector: '[data-testid="markdown-diagram-menu-width"]'
    kind: interactive
  - id: markdown-diagram-view-width
    selector: '[data-testid="markdown-diagram-view-width"]'
    kind: interactive
  - id: markdown-diagram-menu-rotate-left
    selector: '[data-testid="markdown-diagram-menu-rotate-left"]'
    kind: interactive
  - id: markdown-diagram-view-rotate-left
    selector: '[data-testid="markdown-diagram-view-rotate-left"]'
    kind: interactive
  - id: markdown-diagram-menu-rotate-right
    selector: '[data-testid="markdown-diagram-menu-rotate-right"]'
    kind: interactive
  - id: markdown-diagram-view-rotate-right
    selector: '[data-testid="markdown-diagram-view-rotate-right"]'
    kind: interactive
  - id: markdown-diagram-menu-flip-h
    selector: '[data-testid="markdown-diagram-menu-flip-h"]'
    kind: interactive
  - id: markdown-diagram-view-flip-h
    selector: '[data-testid="markdown-diagram-view-flip-h"]'
    kind: interactive
  - id: markdown-diagram-menu-flip-v
    selector: '[data-testid="markdown-diagram-menu-flip-v"]'
    kind: interactive
  - id: markdown-diagram-view-flip-v
    selector: '[data-testid="markdown-diagram-view-flip-v"]'
    kind: interactive
  - id: markdown-diagram-menu-reset
    selector: '[data-testid="markdown-diagram-menu-reset"]'
    kind: interactive
  - id: markdown-diagram-view-reset
    selector: '[data-testid="markdown-diagram-view-reset"]'
    kind: interactive
  - id: markdown-diagram-menu-save-svg
    selector: '[data-testid="markdown-diagram-menu-save-svg"]'
    kind: interactive
  - id: markdown-diagram-view-save-svg
    selector: '[data-testid="markdown-diagram-view-save-svg"]'
    kind: interactive
  - id: markdown-diagram-menu-save-png
    selector: '[data-testid="markdown-diagram-menu-save-png"]'
    kind: interactive
  - id: markdown-diagram-view-save-png
    selector: '[data-testid="markdown-diagram-view-save-png"]'
    kind: interactive
  - id: markdown-diagram-menu-save-drawio
    selector: '[data-testid="markdown-diagram-menu-save-drawio"]'
    kind: interactive
  - id: markdown-diagram-view-save-drawio
    selector: '[data-testid="markdown-diagram-view-save-drawio"]'
    kind: interactive
  - id: markdown-diagram-menu-copy-drawio-link
    selector: '[data-testid="markdown-diagram-menu-copy-drawio-link"]'
    kind: interactive
  - id: markdown-diagram-view-copy-drawio-link
    selector: '[data-testid="markdown-diagram-view-copy-drawio-link"]'
    kind: interactive
  - id: markdown-diagram-menu-copy-image
    selector: '[data-testid="markdown-diagram-menu-copy-image"]'
    kind: interactive
  - id: markdown-diagram-view-copy-image
    selector: '[data-testid="markdown-diagram-view-copy-image"]'
    kind: interactive
  - id: markdown-diagram-menu-copy-text
    selector: '[data-testid="markdown-diagram-menu-copy-text"]'
    kind: interactive
  - id: markdown-diagram-view-copy-text
    selector: '[data-testid="markdown-diagram-view-copy-text"]'
    kind: interactive
  - id: markdown-diagram-menu-copy-source
    selector: '[data-testid="markdown-diagram-menu-copy-source"]'
    kind: interactive
  - id: markdown-diagram-view-copy-source
    selector: '[data-testid="markdown-diagram-view-copy-source"]'
    kind: interactive
  - id: markdown-diagram-open
    selector: '[data-testid="markdown-diagram-open"]'
    kind: interactive
  - id: markdown-diagram-save-svg
    selector: '[data-testid="markdown-diagram-save-svg"]'
    kind: interactive
  - id: markdown-diagram-copy-text
    selector: '[data-testid="markdown-diagram-copy-text"]'
    kind: interactive
  - id: markdown-export-status
    selector: '[data-testid="markdown-export-status"]'
    kind: display
  - id: file-open-settings
    selector: '[data-testid="file-open-settings"]'
    kind: display
  - id: file-open-settings-reset
    selector: '[data-testid="file-open-settings-reset"]'
    kind: interactive
  - id: file-open-default-taomni
    selector: '[data-testid="file-open-default-taomni"]'
    kind: interactive
  - id: file-open-default-system
    selector: '[data-testid="file-open-default-system"]'
    kind: interactive
  - id: file-open-association-image
    selector: '[data-testid="file-open-association-image"]'
    kind: interactive
  - id: file-open-association-svg
    selector: '[data-testid="file-open-association-svg"]'
    kind: interactive
  - id: file-open-association-text
    selector: '[data-testid="file-open-association-text"]'
    kind: interactive
  - id: file-open-association-data
    selector: '[data-testid="file-open-association-data"]'
    kind: interactive
  - id: file-open-association-markdown
    selector: '[data-testid="file-open-association-markdown"]'
    kind: interactive
  - id: file-open-association-html
    selector: '[data-testid="file-open-association-html"]'
    kind: interactive
  - id: file-open-association-source
    selector: '[data-testid="file-open-association-source"]'
    kind: interactive
  - id: file-open-association-binary
    selector: '[data-testid="file-open-association-binary"]'
    kind: interactive
  - id: file-open-association-custom
    selector: '[data-testid="file-open-association-custom"]'
    kind: interactive
  - id: file-open-extension
    selector: '[data-testid="file-open-extension"]'
    kind: interactive
  - id: file-open-extension-handler
    selector: '[data-testid="file-open-extension-handler"]'
    kind: interactive
  - id: file-open-association-add
    selector: '[data-testid="file-open-association-add"]'
    kind: interactive
  - id: file-open-association-remove
    selector: '[data-testid="file-open-association-remove"]'
    kind: interactive
  - id: file-open-image-dir
    selector: '[data-testid="file-open-image-dir"]'
    kind: interactive
  - id: file-open-image-template
    selector: '[data-testid="file-open-image-template"]'
    kind: interactive
  - id: file-open-convert-tables
    selector: '[data-testid="file-open-convert-tables"]'
    kind: interactive
  - id: file-open-wrap
    selector: '[data-testid="file-open-wrap"]'
    kind: interactive
  - id: file-open-office-limit
    selector: '[data-testid="file-open-office-limit"]'
    kind: interactive
  - id: file-open-font-size
    selector: '[data-testid="file-open-font-size"]'
    kind: interactive
  - id: file-open-with-notepad
    selector: '[data-testid="file-open-with-notepad"]'
    kind: interactive
  - id: file-open-with-taomni
    selector: '[data-testid="file-open-with-taomni"]'
    kind: interactive
  - id: file-open-with-workspace
    selector: '[data-testid="file-open-with-workspace"]'
    kind: interactive
  - id: file-open-with-source
    selector: '[data-testid="file-open-with-source"]'
    kind: interactive
  - id: file-open-with-system
    selector: '[data-testid="file-open-with-system"]'
    kind: interactive
  - id: file-open-with-remember
    selector: '[data-testid="file-open-with-remember"]'
    kind: interactive
  - id: file-open-with-remember-system
    selector: '[data-testid="file-open-with-remember-system"]'
    kind: interactive
  - id: code-workspace-tree-open-taomni
    selector: '[data-testid="code-workspace-tree-open-taomni"]'
    kind: interactive
  - id: git-file-preview
    selector: '[data-testid="git-file-preview"]'
    kind: interactive
  - id: mail-attachment-open
    selector: '[data-testid="mail-attachment-open"]'
    kind: interactive
  - id: mail-attachment-preview
    selector: '[data-testid="mail-attachment-preview"]'
    kind: interactive
  - id: mail-attachment-system
    selector: '[data-testid="mail-attachment-system"]'
    kind: interactive
  - id: file-open-chat-history
    selector: '[data-testid="ai-chat-drawer"] button[aria-label="History"]'
    kind: interactive
  - id: file-open-chat-thread
    selector: 'xpath=//*[@data-testid="ai-chat-drawer"]//div[text()="QA file path entry"]'
    kind: interactive
  - id: ai-file-link
    selector: '[data-testid="ai-file-link"]'
    kind: interactive
  - id: file-open-local-html-settings
    selector: '[data-testid="file-open-local-html-settings"]'
    kind: interactive
    optional: true
-->

- 文件管理器内的记事本和 Office 文档使用标签栏的分离按钮。TC-SURFACE-003 检查分离按钮与相邻按钮的尺寸、独立窗口中的菜单、焦点和编辑、连续两次并回后子窗口关闭，以及在原文件管理器内新建和打开。
- TC-SURFACE-004 检查文件管理器本地终端可上下拖动和键盘调整高度，收起图标紧邻新建按钮，重新展开保留会话输出。
- TC-SURFACE-005 至 008 分别用签名的 Word、Excel、PPT、PDF 模块验证首次新建、分离编辑、并回和打开另一份文件。

TC-FILE-OPEN-001..006 是可执行行为用例并纳入 crash-regression；当前仅静态/单元验证，浏览器与原生执行待匹配构建证据。002 原生文本保存/冲突、003 SVG 原始字节、005 HTML 自定义协议资源/隔离、006 IMAP 附件受控临时副本/清理由各自独立字节或桥接结果验证。004 浏览器剪贴板与下载不作为原生磁盘/剪贴板/打印证据。尚缺：完整入口矩阵运行、SFTP 暂停/取消/重启续传、Markdown 原生图片/打印及各导出格式产物、OS 菜单/快捷键与视觉保真；详见各 case verification.native。


### 文件打开补充验收矩阵（007–010，执行待 hosted evidence）

| 验收 | 用例 / 层级 | 真实动作与决定性结果 | 当前边界 |
|---|---|---|---|
| AC-12 | TC-FILE-OPEN-007 native | 独立 OS PNG clipboard + 实际 Ctrl/Cmd+V；存储图片像素与源 Markdown 相对路径原生读回 | 非 synthetic ClipboardEvent；三端执行待证据 |
| AC-15 | TC-FILE-OPEN-007 native | 真实保存/目录选择器；独立读取 HTML 图片内嵌、PNG、DOCX ZIP/XML/media、MD 图片夹；取消/图片缺失失败保持源 hash | 最终 PDF/物理打印输出未验证，仅页面设置取消 |
| AC-18 | TC-FILE-OPEN-008 browser/native | AI persisted transcript 的真实文件芯片、Git 右键预览、终端 SSH 路径 modifier-click 拒绝、SFTP 下载只读内容与清理 | 浏览器 Git/VFS 与 native Git/磁盘分别解释；不宣称现场 AI 生成 |
| AC-19 | TC-FILE-OPEN-008 browser/native | 实际 POSIX SSH/SFTP payload → 受控只读 temp，原生读回及关闭删除 | 大传输暂停/取消/重启续传独立场景待补；本地终端正向打开单列 |
| AC-16/17/20 | TC-FILE-OPEN-009 native | loopback origin/proxy 独立日志；app/custom/none、代理失败不回落、取消停止、越界与符号链接拒绝 | 不以 browser stub 认证 native 网络 |
| AC-16/17/22 | TC-FILE-OPEN-010 browser/native | 真实 iframe 目标指针；脚本禁用、外链父页面确认/取消、伪造 token/消息拒绝、焦点恢复 | macOS opaque frame 需 OS Accessibility/CoreGraphics 权限，拒绝时失败不伪证 |

| AC-18 | TC-FILE-OPEN-011 native | 本地真实 PTY 输出路径 → Ctrl/Cmd+点击 → 正确文本/只一标签/磁盘不变；手动切回终端超过 3 秒仍保持选中，重复打开去重，关闭查看器后 shell 独立锚定输出仍工作 | 不以 browser stub 或 handler 调用代替；hosted执行待证据 |

- TC-TAO-HOME-043: combined LLM and chat/agent defaults, one Vault-aware save, ordinary provider selection, capability gates and reload persistence (F1.11).
- TC-TAO-HOME-044: actual OpenAI/Anthropic/local Tao IPC, configured model routing, multi-turn history, socket cancellation, HTTP failure/recovery and restored per-thread preferences (F1.11).

- TC-TAO-HOME-045: real OS document selection for ordinary providers, scoped authorization, explicit reselection and reload persistence (F1.11; Linux/Windows native).
- TC-TAO-HOME-046: actual attachment bytes in an explicit conversation branch, persistent branch authorization after reload, and intact source messages/authorization (F1.11; Linux/Windows native).

The retired Tao-specific key/save selectors are retained as optional absence assertions in HOME043; credentials and saving are owned by the combined LLM panel.

- TC-FILE-OPEN-018: native release PDF performance comparison, three identical long-table/Mermaid/Unicode samples through actual save dialogs. Raw durations and PDF artifacts are reviewed against a fixed baseline; no speedup is inferred from pass status.

真实用户 testing.md 回归由 TC-FILE-OPEN-027/028 验证 Live 表格内联格式、Word 流程图线身、draw.io 时序连接点和可搜索 PDF，并核对原文 SHA。实际 draw.io Desktop / LibreOffice 视觉证据另行留存；不将内部 maxGraph 预览当作外部编辑器验收。

TC-FILE-OPEN-029/030 覆盖 Markdown Live 的实际拖选与选区对比度、深色源码标记与深色源码选区（聚焦/失焦且不遮盖活动行），以及 Live、源码和分栏的共享查找替换控件。
TC-FILE-OPEN-031/032 覆盖左侧工具栏的 draw.io 导入、Live 和分栏预览与 draw.io Desktop 原图的像素比较，以及导出后可编辑节点和连线的往返校验。
TC-FILE-OPEN-045 覆盖深色主题下 Markdown Live 编辑、源码与分栏模式的选区对比度（含局部浅色/深色预览外观覆盖）、格式工具栏（标题/粗体/斜体/引用）、专注模式、大纲切换与 `/` 插入菜单的真实保存往返。

## 16. Notepad 工作台（Notepad++ 对齐）

### 16.1 Notepad 工作台外壳与文件生命周期

TC-NP-009 覆盖 Notepad、Markdown 源码和 Code Workspace 的插入光标，检查主题切换、键盘定位、焦点和减少动态效果设置。

<!-- feature
id: F-NOTEPAD-1
title: Notepad Workbench Shell and File Lifecycle
status: implemented
area: editor/notepad
components: [NotepadEditor, NotepadToolbar, NotepadMenuBar, NotepadStatusBar, NotepadCodeMirrorPane, NotepadContextMenu, FileLifecycleDialogs]
files:
  - src/components/notepad/NotepadEditor.tsx
  - src/components/notepad/NotepadToolbar.tsx
  - src/components/notepad/NotepadMenuBar.tsx
  - src/components/notepad/NotepadStatusBar.tsx
  - src/components/notepad/NotepadCodeMirrorPane.tsx
  - src/components/notepad/NotepadContextMenu.tsx
  - src/components/notepad/notepad.css
  - src/components/notepad/dialogs/FileLifecycleDialogs.tsx
  - src/components/notepad/useNotepadActions.ts
  - src/components/notepad/actions/coreCommands.ts
  - src/components/notepad/actions/extraCommands.ts
  - src/components/notepad/actions/saveDefaults.ts
  - src/lib/notepad/persistence/savePath.ts
  - src/lib/notepad/commands/labels.ts
  - src/components/viewer/ViewerShell.tsx
  - src/components/viewer/ViewerDirtyIndicator.tsx
  - src/components/explorer/ExplorerTabStrip.tsx
  - src/lib/notepad/commands/catalog.ts
  - src/lib/notepad/commands/menus.ts
  - src/lib/notepad/host/viewerTabHost.ts
  - src/lib/openFile/closeGuard.ts
  - src/stores/notepadStore.ts
  - src/stores/notepadPreferences.ts
  - src/stores/documentStore.ts
  - src/stubs/commands/notepad.ts
controls:
  - id: notepad-workbench
    selector: '[data-testid="notepad-workbench"]'
    aliases:
    - 'body[data-live-window] [data-testid="notepad-workbench"] .cm-content'
    kind: display
  - id: notepad-toolbar
    selector: '[data-testid="notepad-toolbar"]'
    kind: display
  - id: notepad-menubar
    selector: '[data-testid="notepad-menubar"]'
    kind: display
  - id: notepad-status-bar
    selector: '[data-testid="notepad-status-bar"]'
    kind: display
  - id: notepad-status-stats
    selector: '[data-testid="notepad-status-stats"]'
    kind: display
  - id: notepad-status-eol
    selector: '[data-testid="notepad-status-eol"]'
    kind: interactive
  - id: notepad-status-encoding
    selector: '[data-testid="notepad-status-encoding"]'
    kind: interactive
  - id: notepad-status-ovr
    selector: '[data-testid="notepad-status-ovr"]'
    kind: interactive
  - id: notepad-status-zoom
    selector: '[data-testid="notepad-status-zoom"]'
    kind: interactive
  - id: viewer-tab-dirty
    selector: '[data-testid="viewer-tab-dirty"]'
    kind: display
  - id: notepad-status-sel
    selector: '[data-testid="notepad-status-sel"]'
    kind: display
    optional: true
    note: Selection chip is rendered only while the editor selection is non-empty.
  - id: explorer-tab-new-notepad
    selector: '[data-testid="explorer-tab-new-notepad"]'
    kind: interactive
  - id: notepad-tool-new
    selector: '[data-testid="notepad-tool-new"]'
    kind: interactive
  - id: notepad-tool-open
    selector: '[data-testid="notepad-tool-open"]'
    kind: interactive
    aliases:
    - '[data-testid="file-viewer"][data-active="true"] [data-testid="notepad-tool-open"]'
  - id: notepad-tool-wrap
    selector: '[data-testid="notepad-tool-wrap"]'
    kind: interactive
  - id: notepad-tool-symbols
    selector: '[data-testid="notepad-tool-symbols"]'
    kind: interactive
  - id: notepad-main-menu
    selector: '[data-testid="notepad-main-menu"]'
    aliases:
    - 'body[data-live-window] [data-testid="notepad-main-menu"]'
    kind: interactive
  - id: notepad-main-menu-popup
    selector: '[data-testid="notepad-main-menu-popup"]'
    kind: display
  - id: notepad-menu-file
    selector: '[data-testid="notepad-menu-file"]'
    aliases:
    - 'body[data-live-window] [data-testid="notepad-menu-file"]'
    kind: interactive
  - id: notepad-menu-help
    selector: '[data-testid="notepad-menu-help"]'
    kind: display
    optional: true
    note: Prototype-parity menu has no Help menu; asserted absent on purpose.
  - id: notepad-menu-item-file-new
    selector: '[data-testid="notepad-menu-item-file.new"]'
    kind: display
    note: Presence only; the New command itself is exercised through the toolbar.
  - id: notepad-menu-item-file-save
    selector: '[data-testid="notepad-menu-item-file.save"]'
    kind: interactive
  - id: notepad-menu-item-file-save-as
    selector: '[data-testid="notepad-menu-item-file.saveAs"]'
    kind: interactive
  - id: notepad-menu-item-file-save-copy
    selector: '[data-testid="notepad-menu-item-file.saveCopy"]'
    kind: interactive
  - id: notepad-menu-item-file-print
    selector: '[data-testid="notepad-menu-item-file.print"]'
    kind: interactive
  - id: notepad-menu-item-file-close
    selector: '[data-testid="notepad-menu-item-file.close"]'
    kind: interactive
  - id: notepad-save-as-dialog
    selector: '[data-testid="notepad-save-as-dialog"]'
    kind: display
  - id: notepad-save-as-input
    selector: '[data-testid="notepad-save-as-input"]'
    kind: interactive
  - id: notepad-save-as-confirm
    selector: '[data-testid="notepad-save-as-confirm"]'
    kind: interactive
  - id: notepad-active-editor
    selector: '[data-testid="file-viewer"][data-active="true"] [data-testid="viewer-editor"]'
    kind: interactive
    aliases: ['.np-workbench .cm-content']
  - id: notepad-context-undo
    selector: '[data-testid="notepad-context-undo"]'
    kind: display
    note: Row presence is asserted; the Undo action itself is exercised through toolbar/menu cases.
  - id: notepad-context-redo
    selector: '[data-testid="notepad-context-redo"]'
    kind: display
  - id: notepad-context-cut
    selector: '[data-testid="notepad-context-cut"]'
    kind: display
  - id: notepad-context-copy
    selector: '[data-testid="notepad-context-copy"]'
    kind: display
  - id: notepad-context-paste
    selector: '[data-testid="notepad-context-paste"]'
    kind: display
  - id: notepad-context-paste-special
    selector: '[data-testid="notepad-context-paste-special"]'
    kind: display
  - id: notepad-context-delete
    selector: '[data-testid="notepad-context-delete"]'
    kind: display
  - id: notepad-context-select-all
    selector: '[data-testid="notepad-context-select-all"]'
    kind: display
  - id: notepad-context-duplicate-line
    selector: '[data-testid="notepad-context-duplicate-line"]'
    kind: display
  - id: notepad-context-delete-line
    selector: '[data-testid="notepad-context-delete-line"]'
    kind: display
  - id: notepad-context-move-line-up
    selector: '[data-testid="notepad-context-move-line-up"]'
    kind: display
  - id: notepad-context-move-line-down
    selector: '[data-testid="notepad-context-move-line-down"]'
    kind: display
  - id: notepad-context-find
    selector: '[data-testid="notepad-context-find"]'
    kind: display
  - id: notepad-context-find-next
    selector: '[data-testid="notepad-context-find-next"]'
    kind: display
  - id: notepad-context-replace
    selector: '[data-testid="notepad-context-replace"]'
    kind: display
  - id: notepad-context-go-to
    selector: '[data-testid="notepad-context-go-to"]'
    kind: display
  - id: notepad-context-toggle-bookmark
    selector: '[data-testid="notepad-context-toggle-bookmark"]'
    kind: display
  - id: notepad-context-copy-path
    selector: '[data-testid="notepad-context-copy-path"]'
    kind: display
  - id: notepad-context-save
    selector: '[data-testid="notepad-context-save"]'
    kind: interactive
  - id: notepad-context-save-as
    selector: '[data-testid="notepad-context-save-as"]'
    kind: display
  - id: notepad-menu-edit
    selector: '[data-testid="notepad-menu-edit"]'
    kind: interactive
  - id: notepad-menu-item-edit-copy
    selector: '[data-testid="notepad-menu-item-edit.copy"]'
    kind: interactive
  - id: notepad-menu-item-edit-paste
    selector: '[data-testid="notepad-menu-item-edit.paste"]'
    kind: interactive
  - id: notepad-menu-item-edit-paste-special
    selector: '[data-testid="notepad-menu-item-edit.pasteSpecial"]'
    kind: interactive
  - id: notepad-paste-plain
    selector: '[data-testid="notepad-paste-plain"]'
    kind: interactive
  - id: notepad-menu-item-edit-clipboard-history
    selector: '[data-testid="notepad-menu-item-edit.clipboardHistory"]'
    kind: interactive
  - id: notepad-clipboard-history-dialog
    selector: '[data-testid="notepad-clipboard-history-dialog"]'
    kind: display
  - id: notepad-clipboard-history-empty
    selector: '[data-testid="notepad-clipboard-history-empty"]'
    kind: display
  - id: notepad-clipboard-history-item
    selector: '[data-testid="notepad-clipboard-history-item-0"]'
    kind: interactive
  - id: notepad-menu-item-file-toggle-readonly
    selector: '[data-testid="notepad-menu-item-file.toggleReadonly"]'
    kind: interactive
  - id: notepad-status-readonly
    selector: '[data-testid="notepad-status-readonly"]'
    kind: interactive
  - id: notepad-menu-item-file-open
    selector: '[data-testid="notepad-menu-item-file.open"]'
    kind: interactive
  - id: notepad-menu-item-file-open-with
    selector: '[data-testid="notepad-menu-item-file.openWith"]'
    kind: interactive
  - id: notepad-open-with-dialog
    selector: '[data-testid="notepad-open-with-dialog"]'
    kind: display
  - id: notepad-open-with-notepad
    selector: '[data-testid="notepad-open-with-notepad"]'
    kind: display
  - id: notepad-open-with-taoffice
    selector: '[data-testid="notepad-open-with-taoffice"]'
    kind: display
  - id: notepad-open-with-close
    selector: '[data-testid="notepad-open-with-close"]'
    kind: interactive
  - id: notepad-menu-item-edit-select-all
    selector: '[data-testid="notepad-menu-item-edit.selectAll"]'
    kind: interactive
  - id: notepad-menu-group-case
    selector: '[data-testid="notepad-menu-group-case"]'
    kind: interactive
  - id: notepad-menu-item-edit-to-upper-case
    selector: '[data-testid="notepad-menu-item-edit.toUpperCase"]'
    kind: interactive
  - id: notepad-menu-group-line-ops
    selector: '[data-testid="notepad-menu-group-line-ops"]'
    kind: interactive
  - id: notepad-menu-group-sort
    selector: '[data-testid="notepad-menu-group-sort"]'
    kind: interactive
  - id: notepad-menu-item-edit-sort-asc
    selector: '[data-testid="notepad-menu-item-edit.sortAsc"]'
    kind: interactive
  - id: notepad-whole-doc-dialog
    selector: '[data-testid="notepad-whole-doc-dialog"]'
    kind: display
  - id: notepad-whole-doc-confirm
    selector: '[data-testid="notepad-whole-doc-confirm"]'
    kind: interactive
-->

### 16.2 Notepad 查找、替换与搜索结果

<!-- feature
id: F-NOTEPAD-2
title: Notepad Find Replace and Search Results
status: implemented
area: editor/notepad-search
components: [FindReplaceBar, SearchResultsPanel, NotepadToolbar]
files:
  - src/components/notepad/FindReplaceBar.tsx
  - src/components/notepad/notepad-findbar.css
  - src/components/notepad/panels/SearchResultsPanel.tsx
  - src/components/notepad/actions/coreCommands.ts
  - src/components/notepad/useNotepadActions.ts
  - src/lib/notepad/search/engine.ts
  - src/lib/notepad/search/findInFiles.ts
  - src/lib/notepad/transforms/escape.ts
  - src/stores/notepadStore.ts
controls:
  - id: notepad-tool-find
    selector: '[data-testid="notepad-tool-find"]'
    kind: interactive
  - id: notepad-find-bar
    selector: '[data-testid="notepad-find-bar"]'
    kind: display
  - id: notepad-find-all-current
    selector: '[data-testid="notepad-find-all-current"]'
    kind: interactive
  - id: np-find-input
    selector: '[data-testid="np-find-input"]'
    kind: interactive
  - id: notepad-find-status
    selector: '[data-testid="notepad-find-status"]'
    kind: display
  - id: np-find-next
    selector: '[data-testid="np-find-next"]'
    kind: interactive
  - id: np-find-count
    selector: '[data-testid="np-find-count"]'
    kind: interactive
  - id: np-find-tab-find
    selector: '[data-testid="np-find-tab-find"]'
    kind: interactive
  - id: np-find-tab-replace
    selector: '[data-testid="np-find-tab-replace"]'
    kind: interactive
  - id: np-find-tab-mark
    selector: '[data-testid="np-find-tab-mark"]'
    kind: interactive
  - id: np-find-tab-files
    selector: '[data-testid="np-find-tab-files"]'
    kind: interactive
  - id: np-find-replace-input
    selector: '[data-testid="np-find-replace-input"]'
    kind: interactive
  - id: np-find-replace-all
    selector: '[data-testid="np-find-replace-all"]'
    kind: interactive
  - id: np-find-all-current
    selector: '[data-testid="np-find-all-current"]'
    kind: interactive
  - id: np-find-mark-all
    selector: '[data-testid="np-find-mark-all"]'
    kind: interactive
  - id: np-find-in-files
    selector: '[data-testid="np-find-in-files"]'
    kind: interactive
  - id: np-find-close
    selector: '[data-testid="np-find-close"]'
    kind: interactive
  - id: notepad-files-dir
    selector: '[data-testid="notepad-files-dir"]'
    kind: interactive
  - id: notepad-files-filter
    selector: '[data-testid="notepad-files-filter"]'
    kind: interactive
  - id: notepad-panel-results
    selector: '[data-testid="notepad-panel-results"]'
    kind: display
  - id: notepad-search-results
    selector: '[data-testid="notepad-search-results"]'
    kind: display
  - id: notepad-result-hit
    selector: '[data-testid^="notepad-result-hit-"]'
    kind: display
  - id: notepad-mode-re
    selector: '[data-testid="notepad-mode-re"]'
    kind: interactive
-->

### 16.3 Notepad 分屏、面板与视图状态

<!-- feature
id: F-NOTEPAD-3
title: Notepad Split Panes Panels and View State
status: implemented
area: editor/notepad-view
components: [NotepadSplitPanes, NotepadCodeMirrorPane, PanelHost, DocumentMapPanel, CharPanel, EncodingDialog, NotepadMenuBar]
files:
  - src/components/notepad/NotepadSplitPanes.tsx
  - src/components/notepad/NotepadCodeMirrorPane.tsx
  - src/components/notepad/panels/PanelHost.tsx
  - src/components/notepad/panels/DocumentMapPanel.tsx
  - src/components/notepad/panels/CharPanel.tsx
  - src/components/notepad/panels/DocumentListPanel.tsx
  - src/components/notepad/dialogs/EncodingDialog.tsx
  - src/components/notepad/actions/coreCommands.ts
  - src/components/notepad/actions/extraCommands.ts
  - src/lib/notepad/cm6/splitSync.ts
  - src/lib/notepad/cm6/extensions.ts
  - src/lib/notepad/commands/menus.ts
  - src/stores/notepadStore.ts
  - src/stores/notepadPreferences.ts
controls:
  - id: notepad-tool-split
    selector: '[data-testid="notepad-tool-split"]'
    kind: interactive
  - id: notepad-tool-docmap
    selector: '[data-testid="notepad-tool-docmap"]'
    kind: interactive
  - id: notepad-editor-secondary
    selector: '[data-testid="notepad-editor-secondary"]'
    kind: display
  - id: notepad-menu-item-view.toggleSplit
    selector: '[data-testid="notepad-menu-item-view.toggleSplit"]'
    kind: interactive
  - id: notepad-menu-syntax
    selector: '[data-testid="notepad-menu-syntax"]'
    kind: interactive
  - id: notepad-syntax-auto
    selector: '[data-testid="notepad-syntax-auto"]'
    kind: interactive
  - id: notepad-syntax-plain
    selector: '[data-testid="notepad-syntax-plain"]'
    kind: interactive
  - id: notepad-syntax-cpp
    selector: '[data-testid="notepad-syntax-cpp"]'
    kind: interactive
  - id: notepad-syntax-css
    selector: '[data-testid="notepad-syntax-css"]'
    kind: interactive
  - id: notepad-syntax-go
    selector: '[data-testid="notepad-syntax-go"]'
    kind: interactive
  - id: notepad-syntax-html
    selector: '[data-testid="notepad-syntax-html"]'
    kind: interactive
  - id: notepad-syntax-java
    selector: '[data-testid="notepad-syntax-java"]'
    kind: interactive
  - id: notepad-syntax-js
    selector: '[data-testid="notepad-syntax-js"]'
    kind: interactive
  - id: notepad-syntax-json
    selector: '[data-testid="notepad-syntax-json"]'
    kind: interactive
  - id: notepad-syntax-md
    selector: '[data-testid="notepad-syntax-md"]'
    kind: interactive
  - id: notepad-syntax-php
    selector: '[data-testid="notepad-syntax-php"]'
    kind: interactive
  - id: notepad-syntax-py
    selector: '[data-testid="notepad-syntax-py"]'
    kind: interactive
  - id: notepad-syntax-rs
    selector: '[data-testid="notepad-syntax-rs"]'
    kind: interactive
  - id: notepad-syntax-sql
    selector: '[data-testid="notepad-syntax-sql"]'
    kind: interactive
  - id: notepad-syntax-ts
    selector: '[data-testid="notepad-syntax-ts"]'
    kind: interactive
  - id: notepad-syntax-tsx
    selector: '[data-testid="notepad-syntax-tsx"]'
    kind: interactive
  - id: notepad-syntax-xml
    selector: '[data-testid="notepad-syntax-xml"]'
    kind: interactive
  - id: notepad-syntax-yaml
    selector: '[data-testid="notepad-syntax-yaml"]'
    kind: interactive
  - id: notepad-menu-view
    selector: '[data-testid="notepad-menu-view"]'
    kind: interactive
  - id: notepad-menu-search
    selector: '[data-testid="notepad-menu-search"]'
    kind: interactive
  - id: notepad-menu-item-view-rotate-split
    selector: '[data-testid="notepad-menu-item-view.rotateSplit"]'
    kind: interactive
  - id: notepad-menu-item-view-toggle-char-panel
    selector: '[data-testid="notepad-menu-item-view.toggleCharPanel"]'
    kind: interactive
  - id: notepad-menu-group-zoom
    selector: '[data-testid="notepad-menu-group-zoom"]'
    kind: interactive
  - id: notepad-menu-item-view-zoom-reset
    selector: '[data-testid="notepad-menu-item-view.zoomReset"]'
    kind: interactive
  - id: notepad-menu-item-view-zoom-in
    selector: '[data-testid="notepad-menu-item-view.zoomIn"]'
    kind: interactive
  - id: notepad-panel-minimap
    selector: '[data-testid="notepad-panel-minimap"]'
    kind: display
  - id: notepad-panel-chars
    selector: '[data-testid="notepad-panel-chars"]'
    kind: display
  - id: notepad-char-panel
    selector: '[data-testid="notepad-char-panel"]'
    kind: display
  - id: notepad-dock-right
    selector: '[data-testid="notepad-dock-right"]'
    kind: display
  - id: notepad-dock-bottom
    selector: '[data-testid="notepad-dock-bottom"]'
    kind: display
  - id: notepad-panel-dock-menu-minimap
    selector: '[data-testid="notepad-panel-dock-menu-minimap"]'
    kind: interactive
  - id: notepad-panel-dock-minimap-float
    selector: '[data-testid="notepad-panel-dock-minimap-float"]'
    kind: interactive
  - id: notepad-float-layer
    selector: '[data-testid="notepad-float-layer"]'
    kind: display
  - id: notepad-encoding-dialog
    selector: '[data-testid="notepad-encoding-dialog"]'
    kind: display
  - id: notepad-enc-apply
    selector: '[data-testid="notepad-enc-apply"]'
    kind: display
  - id: notepad-enc-option-gbk
    selector: '[data-testid="notepad-enc-option-GBK"]'
    kind: display
  - id: notepad-menu-item-view-distraction-free
    selector: '[data-testid="notepad-menu-item-view.distractionFree"]'
    kind: interactive
  - id: notepad-exit-view-mode
    selector: '[data-testid="notepad-exit-view-mode"]'
    kind: interactive
  - id: notepad-char-row-65
    selector: '[data-testid="notepad-char-row-65"]'
    kind: interactive
-->

### 16.4 Notepad 工具、对话框与设置

<!-- feature
id: F-NOTEPAD-4
title: Notepad Tools Dialogs Macro and Settings
status: implemented
area: editor/notepad-tools
components: [PreferencesDialog, ShortcutMapperDialog, CompareOverlay, ToolboxDialogs, PrintDialog, MacroDialogs, NotepadMenuBar, NotepadSettingsPanel]
files:
  - src/components/notepad/dialogs/PreferencesDialog.tsx
  - src/components/notepad/dialogs/ShortcutMapperDialog.tsx
  - src/components/notepad/dialogs/CompareOverlay.tsx
  - src/components/notepad/dialogs/ToolboxDialogs.tsx
  - src/components/notepad/dialogs/PrintDialog.tsx
  - src/components/notepad/dialogs/MacroDialogs.tsx
  - src/components/notepad/dialogs/PickerDialogs.tsx
  - src/components/settings/NotepadSettingsPanel.tsx
  - src/lib/notepad/commands/keymap.ts
  - src/lib/notepad/commands/catalog.ts
  - src/lib/notepad/commands/menus.ts
  - src/lib/notepad/macro/macroManager.ts
  - src/lib/notepad/print/printDocument.ts
  - src/lib/notepad/ipc.ts
  - src/stores/notepadStore.ts
  - src/stores/notepadPreferences.ts
  - src/stubs/commands/notepad.ts
controls:
  - id: notepad-menu-tools
    selector: '[data-testid="notepad-menu-tools"]'
    kind: interactive
  - id: notepad-menu-compare
    selector: '[data-testid="notepad-menu-compare"]'
    kind: interactive
  - id: notepad-menu-item-tools-preferences
    selector: '[data-testid="notepad-menu-item-tools.preferences"]'
    kind: interactive
  - id: notepad-menu-item-tools-shortcut-mapper
    selector: '[data-testid="notepad-menu-item-tools.shortcutMapper"]'
    kind: interactive
  - id: notepad-menu-item-tools-compare-disk
    selector: '[data-testid="notepad-menu-item-tools.compareDisk"]'
    kind: interactive
  - id: notepad-menu-item-tools-hash-dialog
    selector: '[data-testid="notepad-menu-item-tools.hashDialog"]'
    kind: interactive
  - id: notepad-preferences-dialog
    selector: '[data-testid="notepad-preferences-dialog"]'
    kind: display
  - id: notepad-settings
    selector: '[data-testid="notepad-settings"]'
    kind: display
  - id: notepad-pref-eol
    selector: '[data-testid="notepad-pref-eol"]'
    kind: display
  - id: notepad-pref-encoding
    selector: '[data-testid="notepad-pref-encoding"]'
    kind: display
  - id: notepad-pref-backup-mode
    selector: '[data-testid="notepad-pref-backup-mode"]'
    kind: display
  - id: notepad-pref-line-numbers
    selector: '[data-testid="notepad-pref-line-numbers"]'
    kind: interactive
  - id: notepad-shortcut-mapper-dialog
    selector: '[data-testid="notepad-shortcut-mapper-dialog"]'
    kind: display
  - id: notepad-keymap-filter
    selector: '[data-testid="notepad-keymap-filter"]'
    kind: display
  - id: notepad-keymap-bind
    selector: '[data-testid^="notepad-keymap-bind-"]'
    kind: display
  - id: notepad-compare-dialog
    selector: '[data-testid="notepad-compare-dialog"]'
    kind: display
  - id: notepad-hash-dialog
    selector: '[data-testid="notepad-hash-dialog"]'
    kind: display
  - id: notepad-hash-generate
    selector: '[data-testid="notepad-hash-generate"]'
    kind: interactive
  - id: notepad-hash-output
    selector: '[data-testid="notepad-hash-output"]'
    kind: display
  - id: notepad-print-dialog
    selector: '[data-testid="notepad-print-dialog"]'
    kind: display
  - id: notepad-print-confirm
    selector: '[data-testid="notepad-print-confirm"]'
    kind: display
  - id: notepad-tool-macro-record
    selector: '[data-testid="notepad-tool-macro-record"]'
    kind: interactive
  - id: notepad-tool-macro-stop
    selector: '[data-testid="notepad-tool-macro-stop"]'
    kind: interactive
  - id: notepad-menubar-recording
    selector: '[data-testid="notepad-menubar-recording"]'
    kind: display
  - id: notepad-status-rec
    selector: '[data-testid="notepad-status-rec"]'
    kind: display
  - id: notepad-menu-macro
    selector: '[data-testid="notepad-menu-macro"]'
    kind: interactive
  - id: notepad-menu-item-macro-save-current
    selector: '[data-testid="notepad-menu-item-macro.saveCurrent"]'
    kind: interactive
  - id: notepad-macro-save-dialog
    selector: '[data-testid="notepad-macro-save-dialog"]'
    kind: display
  - id: notepad-macro-name-input
    selector: '[data-testid="notepad-macro-name-input"]'
    kind: interactive
  - id: notepad-macro-save-confirm
    selector: '[data-testid="notepad-macro-save-confirm"]'
    kind: interactive
  - id: notepad-menu-macro-echo-upper
    selector: '[data-testid="notepad-menu-macro-EchoUpper"]'
    kind: interactive
-->

### 16.2 Notepad 真实磁盘与文件系统边界（native）

<!-- feature
id: F-NOTEPAD-5
title: Notepad Native Real-Disk Save Conflict and Copy Semantics
status: implemented
area: editor/notepad-native
components: [NotepadEditor, FileLifecycleDialogs, ViewerShell, ExplorerFileList]
files:
  - src/components/notepad/NotepadEditor.tsx
  - src/components/notepad/dialogs/FileLifecycleDialogs.tsx
  - src/components/notepad/actions/coreCommands.ts
  - src/components/notepad/actions/extraCommands.ts
  - src/components/notepad/useNotepadActions.ts
  - src/components/viewer/ViewerShell.tsx
  - src/lib/notepad/ipc.ts
  - src/stores/notepadStore.ts
  - src-tauri/src/commands/notepad.rs
  - src-tauri/src/viewer/text.rs
controls: []
-->

TC-NP-101/102 在 Linux/Windows/macOS 的 native 模式下用 `file_open_files` 真实宿主机目录验证：Notepad 打开 `notes.txt` 后
Ctrl/Cmd+S 通过 `viewer_write_text` 写出真实字节；外部进程改写后保存出现冲突横幅，重新加载应用磁盘内容；另存为把文档重键到
新路径并更新标签，保存副本写出第二个真实文件而当前文档仍指向另存为目标。浏览器 VFS 无法证明这些主机侧效果，因此这两个用例
只登记 native；真机平台结果以各次托管运行的 shard 报告为准，未执行平台保持未验证。

TC-NP-103 在同一 native 边界验证 U2 的 Save As 默认目录：未命名文档的默认路径必须是真实 `get_home_dir` 下的绝对 `.txt` 路径，
确认后由 `assert_file_open_bytes` 独立读取宿主机字节；随后新未命名文档的默认目录必须复用真实 localStorage 记住的上次保存目录。
TC-NP-007 在浏览器补齐 AC-1..AC-4 的渲染层断言：深浅主题下 Save As 弹窗计算背景/文字色、`/preview` HOME 默认路径与上次目录记忆、
编辑器右键应用菜单（行 testid、命令执行与外点关闭）。原生 OS HOME、文件对话框与物理快捷输入不由这些浏览器断言证明。
TC-TAOFFICE-153/154 还核对微软成本表的列宽比例、底色以及未锁定内容控件中的表格行，编辑后重开原件。TC-TAOFFICE-157 使用签名 Excel 宿主打开微软销售工作簿，修改 Output 表的季度销量并从磁盘重开。

TC-TAOFFICE-157 和 162 核对微软销售模板的五列合并标题、跨合并区域的方向键、表头填充、数值色阶、隐藏网格线和嵌入图片。

TC-TAOFFICE-158 至 161 从独立工作区的系统选择器打开真实文件。Word 用微软成本表执行查找替换、居中、改价和撤销重做；PPT 在 POI 裁剪图片上加入文本框与演讲者备注；Excel 在微软销售表改销量、计算合计并设置粗体。独立解包核对修改、图像、表格与版式，随后重开原件。三组用例还覆盖表格金额的选区批注、带图幻灯片的复制和重排、系统剪贴板四格批量粘贴与整次撤销，以及已有合计公式的重算。边界用例在 127 MiB 设置下验证拒绝，将上限调回 128 MiB 后编辑同一份恰好 128 MiB 的带图 DOCX 并核对五个媒体部件、纸面上的实际图像像素及原图在文档内的宽高。

TC-TAOFFICE-153、158 核对 Word 编辑页的悬挂项目符号。158 在微软成本表内用 Enter 续写交付项，保存重开后核对新增行、15 个圆点和原始编号定义。

TC-TAOFFICE-163/164 覆盖 Word 跨段选择、替换、撤销和重做。164 通过签名桌面模块保存原件，独立核对段落数量、保留文字的字形和原表格，再重开同一路径。

TC-TAOFFICE-114 通过 WordCraft 命令检索应用标题 1 和标题 2，核对版式、原路径写回和重开结果。

## Built-in Browser and Local HTML Migration

<!-- feature
id: F-BROWSER-1
title: Built-in Browser, Local HTML and Web Link Routing
status: implemented
area: browser
components: [BrowserChrome, BrowserWorkspace, BrowserDetachedWindow, BrowserToolbar, BrowserAddressBar, BrowserTabStrip, BrowserHome, BrowserDownloadsPanel, BrowserBookmarksPanel, BrowserHistoryPanel, BrowserDialogs, BrowserCloseDialog, BrowserNotice, BrowserErrorView, BrowserFindBar, BrowserPanels, LocalHtmlPane, LocalHtmlToolbar, LocalHtmlStage, LocalHtmlConsole, LocalHtmlExternalLinkDialog, LocalHtmlNeedsOpen, LocalHtmlPendingPanel, HtmlThumbnail, BrowserSettingsPanel, BrowserLinkSearchSection, BrowserProxySection, BrowserDataSection, BrowserLocalHtmlSection]
files:
  - src/components/browser/**
  - src/components/browser/local/**
  - src/components/settings/BrowserSettingsPanel.tsx
  - src/components/settings/browser/**
  - src/components/settings/FileOpenSettings.tsx
  - src/lib/browser/**
  - src/lib/ipc/browser.ts
  - src/stores/browserStore.ts
  - src/stubs/commands/browser*.ts
  - src/stubs/browserLocalHtml.ts
  - src/layouts/main/BrowserSurfaceSlot.tsx
  - src/layouts/main/useBrowserShellIntegration.ts
  - src/layouts/main/BrowserSurfaceSlot.tsx
  - src-tauri/src/browser/**
  - src-tauri/src/browser/local/**
  - src-tauri/src/commands/browser.rs
controls:
  - id: html-external-dialog
    selector: '[data-testid="html-external-dialog"]'
    kind: display
  - id: html-external-origin
    selector: '[data-testid="html-external-origin"]'
    kind: display
  - id: html-external-url
    selector: '[data-testid="html-external-url"]'
    kind: display
  - id: html-external-cancel
    selector: '[data-testid="html-external-cancel"]'
    kind: interactive
  - id: html-external-open
    selector: '[data-testid="html-external-open"]'
    kind: interactive
  - id: html-preview
    selector: '[data-testid="html-preview"]'
    kind: display
  - id: html-frame
    selector: '[data-testid="html-frame"]'
    kind: display
  - id: html-address
    selector: '[data-testid="html-address"]'
    kind: interactive
  - id: html-back
    selector: '[data-testid="html-back"]'
    kind: interactive
  - id: html-forward
    selector: '[data-testid="html-forward"]'
    kind: interactive
  - id: html-refresh
    selector: '[data-testid="html-refresh"]'
    kind: interactive
  - id: html-device-desktop
    selector: '[data-testid="html-device-desktop"]'
    kind: interactive
  - id: html-device-tablet
    selector: '[data-testid="html-device-tablet"]'
    kind: interactive
  - id: html-device-mobile
    selector: '[data-testid="html-device-mobile"]'
    kind: interactive
  - id: html-zoom
    selector: '[data-testid="html-zoom"]'
    kind: interactive
  - id: html-mode-preview
    selector: '[data-testid="html-mode-preview"]'
    kind: interactive
  - id: html-mode-split
    selector: '[data-testid="html-mode-split"]'
    kind: interactive
  - id: html-source
    selector: '[data-testid="html-source"]'
    kind: display
  - id: html-console-toggle
    selector: '[data-testid="html-console-toggle"]'
    kind: interactive
  - id: html-console
    selector: '[data-testid="html-console"]'
    kind: display
  - id: html-console-clear
    selector: '[data-testid="html-console-clear"]'
    kind: interactive
  - id: html-network-allow
    selector: '[data-testid="html-network-allow"]'
    kind: interactive
  - id: html-network-block
    selector: '[data-testid="html-network-block"]'
    kind: interactive
  - id: html-network-proxy
    selector: '[data-testid="html-network-proxy"]'
    kind: display
  - id: html-network-banner
    selector: '[data-testid="html-network-banner"]'
    kind: display
  - id: html-save-refresh
    selector: '[data-testid="html-save-refresh"]'
    kind: interactive
  - id: html-console-count
    selector: '[data-testid="html-console-count"]'
    kind: display
  - id: html-dirty-banner
    selector: '[data-testid="html-dirty-banner"]'
    kind: display
  - id: html-external-target-system
    selector: '[data-testid="html-external-target-system"]'
    kind: interactive
  - id: html-local-badge
    selector: '[data-testid="html-local-badge"]'
    kind: display
  - id: browser-address
    selector: '[data-testid="browser-address"]'
    kind: interactive
  - id: browser-address-error
    selector: '[data-testid="browser-address-error"]'
    kind: display
  - id: browser-address-search-hint
    selector: '[data-testid="browser-address-search-hint"]'
    kind: display
  - id: browser-back
    selector: '[data-testid="browser-back"]'
    kind: interactive
  - id: browser-bookmark
    selector: '[data-testid="browser-bookmark"]'
    kind: interactive
  - id: browser-bookmark-dialog
    selector: '[data-testid="browser-bookmark-dialog"]'
    kind: display
  - id: browser-bookmark-list
    selector: '[data-testid="browser-bookmark-list"]'
    kind: display
  - id: browser-bookmark-name
    selector: '[data-testid="browser-bookmark-name"]'
    kind: interactive
  - id: browser-bookmark-row
    selector: '[data-testid="browser-bookmark-row"]'
    kind: display
  - id: browser-bookmark-save
    selector: '[data-testid="browser-bookmark-save"]'
    kind: interactive
  - id: browser-clear-cancel
    selector: '[data-testid="browser-clear-cancel"]'
    kind: interactive
  - id: browser-clear-dialog
    selector: '[data-testid="browser-clear-dialog"]'
    kind: display
  - id: browser-data-clear
    selector: '[data-testid="browser-data-clear"]'
    kind: interactive
  - id: browser-data-clear-confirm
    selector: '[data-testid="browser-data-clear-confirm"]'
    kind: interactive
  - id: browser-data-clear-dialog
    selector: '[data-testid="browser-data-clear-dialog"]'
    kind: display
  - id: browser-data-result
    selector: '[data-testid="browser-data-result"]'
    kind: display
  - id: browser-data-retention
    selector: '[data-testid="browser-data-retention"]'
    kind: display
  - id: browser-download-bytes
    selector: '[data-testid="browser-download-bytes"]'
    kind: display
  - id: browser-download-percent
    selector: '[data-testid="browser-download-percent"]'
    kind: display
  - id: browser-download-state
    selector: '[data-testid="browser-download-state"]'
    kind: display
  - id: browser-download-task
    selector: '[data-testid="browser-download-task"]'
    kind: display
  - id: browser-downloads
    selector: '[data-testid="browser-downloads"]'
    kind: interactive
  - id: browser-downloads-clear
    selector: '[data-testid="browser-downloads-clear"]'
    kind: display
  - id: browser-downloads-empty
    selector: '[data-testid="browser-downloads-empty"]'
    kind: display
  - id: browser-error
    selector: '[data-testid="browser-error"]'
    kind: display
  - id: browser-error-ignore
    selector: '[data-testid="browser-error-ignore"]'
    kind: display
  - id: browser-error-proxy-settings
    selector: '[data-testid="browser-error-proxy-settings"]'
    kind: display
  - id: browser-find
    selector: '[data-testid="browser-find"]'
    kind: display
  - id: browser-find-count
    selector: '[data-testid="browser-find-count"]'
    kind: display
  - id: browser-find-input
    selector: '[data-testid="browser-find-input"]'
    kind: interactive
  - id: browser-forward
    selector: '[data-testid="browser-forward"]'
    kind: interactive
  - id: browser-history-clear
    selector: '[data-testid="browser-history-clear"]'
    kind: interactive
  - id: browser-history-empty
    selector: '[data-testid="browser-history-empty"]'
    kind: display
  - id: browser-history-list
    selector: '[data-testid="browser-history-list"]'
    kind: display
  - id: browser-history-retention
    selector: '[data-testid="browser-history-retention"]'
    kind: display
  - id: browser-history-row
    selector: '[data-testid="browser-history-row"]'
    kind: display
  - id: browser-history-search
    selector: '[data-testid="browser-history-search"]'
    kind: interactive
  - id: browser-home
    selector: '[data-testid="browser-home"]'
    kind: display
  - id: browser-link-default-internal
    selector: '[data-testid="browser-link-default-internal"]'
    kind: display
  - id: browser-link-default-system
    selector: '[data-testid="browser-link-default-system"]'
    kind: interactive
  - id: browser-link-target
    selector: '[data-testid="browser-link-target"]'
    kind: display
  - id: browser-menu-bookmarks
    selector: '[data-testid="browser-menu-bookmarks"]'
    kind: interactive
  - id: browser-menu-history
    selector: '[data-testid="browser-menu-history"]'
    kind: interactive
  - id: browser-menu-reopen
    selector: '[data-testid="browser-menu-reopen"]'
    kind: interactive
  - id: browser-module-install-prompt
    selector: '[data-testid="browser-module-install-prompt"]'
    kind: display
  - id: browser-more
    selector: '[data-testid="browser-more"]'
    kind: interactive
  - id: browser-move-group
    selector: '[data-testid="browser-move-group"]'
    kind: interactive
  - id: browser-new-tab
    selector: '[data-testid="browser-new-tab"]'
    kind: interactive
  - id: browser-notice
    selector: '[data-testid="browser-notice"]'
    kind: display
  - id: browser-panel-close
    selector: '[data-testid="browser-panel-close"]'
    kind: interactive
  - id: browser-proxy-app-hint
    selector: '[data-testid="browser-proxy-app-hint"]'
    kind: display
  - id: browser-proxy-custom
    selector: '[data-testid="browser-proxy-custom"]'
    kind: interactive
  - id: browser-proxy-host
    selector: '[data-testid="browser-proxy-host"]'
    kind: interactive
  - id: browser-proxy-modal
    selector: '[data-testid="browser-proxy-modal"]'
    kind: display
  - id: browser-proxy-mode
    selector: '[data-testid="browser-proxy-mode"]'
    kind: interactive
  - id: browser-proxy-port
    selector: '[data-testid="browser-proxy-port"]'
    kind: interactive
  - id: browser-proxy-save
    selector: '[data-testid="browser-proxy-save"]'
    kind: interactive
  - id: browser-reattach
    selector: '[data-testid="browser-reattach"]'
    kind: interactive
  - id: browser-reload
    selector: '[data-testid="browser-reload"]'
    kind: display
  - id: browser-restore-card
    selector: '[data-testid="browser-restore-card"]'
    kind: display
  - id: browser-restore-dismiss
    selector: '[data-testid="browser-restore-dismiss"]'
    kind: interactive
  - id: browser-restore-dismissed-note
    selector: '[data-testid="browser-restore-dismissed-note"]'
    kind: display
  - id: browser-restore-list-clear
    selector: '[data-testid="browser-restore-list-clear"]'
    kind: display
  - id: browser-restore-session
    selector: '[data-testid="browser-restore-session"]'
    kind: interactive
  - id: browser-retry
    selector: '[data-testid="browser-retry"]'
    kind: interactive
  - id: browser-retry-blocked
    selector: '[data-testid="browser-retry-blocked"]'
    kind: display
    optional: true
  - id: browser-settings-modified-links
    selector: '[data-testid="browser-settings-modified-links"]'
    kind: display
  - id: browser-site-data-clear
    selector: '[data-testid="browser-site-data-clear"]'
    kind: display
  - id: browser-site-unknown
    selector: '[data-testid="browser-site-unknown"]'
    kind: interactive
    optional: true
  - id: browser-site-link-popup
    selector: '[data-testid="browser-site-link-popup"]'
    kind: interactive
    optional: true
  - id: browser-notice-action
    selector: '[data-testid="browser-notice-action"]'
    kind: interactive
    optional: true
  - id: browser-site-link-download
    selector: '[data-testid="browser-site-link-download"]'
    kind: interactive
  - id: browser-stop
    selector: '[data-testid="browser-stop"]'
    kind: interactive
  - id: browser-tab
    selector: '[data-testid="browser-tab"]'
    kind: interactive
  - id: browser-tab-close
    selector: '[data-testid="browser-tab-close"]'
    kind: interactive
  - id: browser-tab-menu-move-detached
    selector: '[data-testid="browser-tab-menu-move-detached"]'
    kind: interactive
  - id: browser-tab-strip
    selector: '[data-testid="browser-tab-strip"]'
    kind: display
  - id: browser-window
    selector: '[data-testid="browser-window"]'
    kind: display
  - id: browser-workspace
    selector: '[data-testid="browser-workspace"]'
    kind: display
  - id: browser-zoom-level
    selector: '[data-testid="browser-zoom-level"]'
    kind: display
  - id: browser-zoom-reset
    selector: '[data-testid="browser-zoom-reset"]'
    kind: interactive
  - id: context-menu-item-web-copy-link
    selector: '[data-testid="context-menu-item-web-copy-link"]'
    kind: display
  - id: context-menu-item-web-open-internal
    selector: '[data-testid="context-menu-item-web-open-internal"]'
    kind: interactive
  - id: context-menu-item-web-open-system
    selector: '[data-testid="context-menu-item-web-open-system"]'
    kind: display
  - id: settings-group-toggle-browser
    selector: '[data-testid="settings-group-toggle-browser"]'
    kind: interactive
  - id: html-action-error
    selector: '[data-testid="html-action-error"]'
    kind: display
    optional: true
  - id: html-action-retry
    selector: '[data-testid="html-action-retry"]'
    kind: interactive
    optional: true
  - id: html-console-close
    selector: '[data-testid="html-console-close"]'
    kind: interactive
    optional: true
  - id: html-conflict-keep
    selector: '[data-testid="html-conflict-keep"]'
    kind: interactive
    optional: true
  - id: html-conflict-reload
    selector: '[data-testid="html-conflict-reload"]'
    kind: interactive
    optional: true
  - id: html-error
    selector: '[data-testid="html-error"]'
    kind: display
    optional: true
  - id: html-error-explorer
    selector: '[data-testid="html-error-explorer"]'
    kind: interactive
    optional: true
  - id: html-error-retry
    selector: '[data-testid="html-error-retry"]'
    kind: interactive
    optional: true
  - id: html-error-system
    selector: '[data-testid="html-error-system"]'
    kind: interactive
    optional: true
  - id: html-external-error
    selector: '[data-testid="html-external-error"]'
    kind: display
    optional: true
  - id: html-external-retry
    selector: '[data-testid="html-external-retry"]'
    kind: interactive
    optional: true
  - id: html-external-target-internal
    selector: '[data-testid="html-external-target-internal"]'
    kind: interactive
    optional: true
  - id: html-needs-open
    selector: '[data-testid="html-needs-open"]'
    kind: display
    optional: true
  - id: html-needs-open-error
    selector: '[data-testid="html-needs-open-error"]'
    kind: display
    optional: true
  - id: html-needs-open-explorer
    selector: '[data-testid="html-needs-open-explorer"]'
    kind: interactive
    optional: true
  - id: html-needs-open-missing
    selector: '[data-testid="html-needs-open-missing"]'
    kind: display
    optional: true
  - id: html-needs-open-open
    selector: '[data-testid="html-needs-open-open"]'
    kind: interactive
    optional: true
  - id: html-needs-open-path
    selector: '[data-testid="html-needs-open-path"]'
    kind: display
    optional: true
  - id: html-needs-open-readonly
    selector: '[data-testid="html-needs-open-readonly"]'
    kind: display
    optional: true
  - id: html-needs-open-relocate
    selector: '[data-testid="html-needs-open-relocate"]'
    kind: interactive
    optional: true
  - id: html-needs-open-remove
    selector: '[data-testid="html-needs-open-remove"]'
    kind: interactive
    optional: true
  - id: html-needs-open-retry
    selector: '[data-testid="html-needs-open-retry"]'
    kind: interactive
    optional: true
  - id: html-needs-open-system
    selector: '[data-testid="html-needs-open-system"]'
    kind: interactive
    optional: true
  - id: html-pending-card
    selector: '[data-testid="html-pending-card"]'
    kind: display
    optional: true
  - id: html-pending-error
    selector: '[data-testid="html-pending-error"]'
    kind: display
    optional: true
  - id: html-pending-list
    selector: '[data-testid="html-pending-list"]'
    kind: display
    optional: true
  - id: html-pending-open
    selector: '[data-testid="html-pending-open"]'
    kind: interactive
    optional: true
  - id: html-pending-path
    selector: '[data-testid="html-pending-path"]'
    kind: display
    optional: true
  - id: html-pending-relocate
    selector: '[data-testid="html-pending-relocate"]'
    kind: interactive
    optional: true
  - id: html-pending-remove
    selector: '[data-testid="html-pending-remove"]'
    kind: interactive
    optional: true
  - id: html-readonly-reason
    selector: '[data-testid="html-readonly-reason"]'
    kind: display
    optional: true
  - id: html-return-entry
    selector: '[data-testid="html-return-entry"]'
    kind: interactive
    optional: true
  - id: html-stage
    selector: '[data-testid="html-stage"]'
    kind: display
    optional: true
  - id: html-system-open
    selector: '[data-testid="html-system-open"]'
    kind: interactive
    optional: true
  - id: html-toolbar
    selector: '[data-testid="html-toolbar"]'
    kind: display
    optional: true
  - id: html-workspace-open
    selector: '[data-testid="html-workspace-open"]'
    kind: interactive
    optional: true
  - id: browser-tab-strip-host
    selector: '[data-testid="browser-tab-strip-host"]'
    kind: display
    optional: true
  - id: browser-downloads-indicator
    selector: '[data-testid="browser-downloads-indicator"]'
    kind: display
    optional: true
  - id: browser-overflow-menu
    selector: '[data-testid="browser-overflow-menu"]'
    kind: display
    optional: true
  - id: browser-zoom-in
    selector: '[data-testid="browser-zoom-in"]'
    kind: interactive
    optional: true
  - id: browser-zoom-out
    selector: '[data-testid="browser-zoom-out"]'
    kind: interactive
    optional: true
  - id: browser-download-pause
    selector: '[data-testid="browser-download-pause"]'
    kind: interactive
    optional: true
  - id: browser-download-resume
    selector: '[data-testid="browser-download-resume"]'
    kind: interactive
    optional: true
  - id: browser-download-cancel
    selector: '[data-testid="browser-download-cancel"]'
    kind: interactive
    optional: true
  - id: browser-download-retry
    selector: '[data-testid="browser-download-retry"]'
    kind: interactive
    optional: true
  - id: browser-download-cleanup
    selector: '[data-testid="browser-download-cleanup"]'
    kind: interactive
    optional: true
  - id: browser-download-error
    selector: '[data-testid="browser-download-error"]'
    kind: display
    optional: true
  - id: browser-bookmark-edit
    selector: '[data-testid="browser-bookmark-edit"]'
    kind: interactive
    optional: true
  - id: browser-bookmark-remove
    selector: '[data-testid="browser-bookmark-remove"]'
    kind: interactive
    optional: true
  - id: browser-bookmark-open
    selector: '[data-testid="browser-bookmark-open"]'
    kind: interactive
    optional: true
  - id: browser-history-open
    selector: '[data-testid="browser-history-open"]'
    kind: interactive
    optional: true
  - id: browser-history-open-current
    selector: '[data-testid="browser-history-open-current"]'
    kind: interactive
    optional: true
  - id: browser-history-remove
    selector: '[data-testid="browser-history-remove"]'
    kind: interactive
    optional: true
  - id: browser-history-more
    selector: '[data-testid="browser-history-more"]'
    kind: interactive
    optional: true
  - id: browser-panel-back
    selector: '[data-testid="browser-panel-back"]'
    kind: interactive
    optional: true
  - id: browser-address-suggestion
    selector: '[data-testid="browser-address-suggestion"]'
    kind: display
    optional: true
  - id: browser-address-suggestions
    selector: '[data-testid="browser-address-suggestions"]'
    kind: display
    optional: true
  - id: browser-http-insecure
    selector: '[data-testid="browser-http-insecure"]'
    kind: display
    optional: true
  - id: browser-error-code
    selector: '[data-testid="browser-error-code"]'
    kind: display
    optional: true
  - id: browser-error-hint
    selector: '[data-testid="browser-error-hint"]'
    kind: display
    optional: true
  - id: browser-error-back
    selector: '[data-testid="browser-error-back"]'
    kind: interactive
    optional: true
  - id: browser-error-home
    selector: '[data-testid="browser-error-home"]'
    kind: interactive
    optional: true
  - id: browser-error-open-system
    selector: '[data-testid="browser-error-open-system"]'
    kind: interactive
    optional: true
  - id: browser-popup-once
    selector: '[data-testid="browser-popup-once"]'
    kind: interactive
  - id: browser-popup-always
    selector: '[data-testid="browser-popup-always"]'
    kind: interactive
  - id: browser-popup-remove
    selector: '[data-testid="browser-popup-remove"]'
    kind: interactive
  - id: browser-notice-dismiss
    selector: '[data-testid="browser-notice-dismiss"]'
    kind: interactive
    optional: true
  - id: browser-find-close
    selector: '[data-testid="browser-find-close"]'
    kind: interactive
    optional: true
  - id: browser-find-next
    selector: '[data-testid="browser-find-next"]'
    kind: interactive
    optional: true
  - id: browser-find-previous
    selector: '[data-testid="browser-find-previous"]'
    kind: interactive
    optional: true
  - id: browser-home-bookmark
    selector: '[data-testid="browser-home-bookmark"]'
    kind: interactive
    optional: true
  - id: browser-home-recent-item
    selector: '[data-testid="browser-home-recent-item"]'
    kind: interactive
    optional: true
  - id: browser-bookmark-undo
    selector: '[data-testid="browser-bookmark-undo"]'
    kind: interactive
    optional: true
  - id: browser-tab-pin
    selector: '[data-testid="browser-tab-pin"]'
    kind: display
    optional: true
  - id: browser-local-address
    selector: '[data-testid="browser-local-address"]'
    kind: display
    optional: true
  - id: browser-local-readonly
    selector: '[data-testid="browser-local-readonly"]'
    kind: display
    optional: true
  - id: browser-settings-changed
    selector: '[data-testid="browser-settings-changed"]'
    kind: display
    optional: true
  - id: browser-settings-status
    selector: '[data-testid="browser-settings-status"]'
    kind: display
    optional: true
  - id: browser-settings-reset
    selector: '[data-testid="browser-settings-reset"]'
    kind: interactive
    optional: true
  - id: browser-settings-error
    selector: '[data-testid="browser-settings-error"]'
    kind: display
    optional: true
  - id: browser-settings-retry
    selector: '[data-testid="browser-settings-retry"]'
    kind: interactive
    optional: true
  - id: browser-data-clear-cancel
    selector: '[data-testid="browser-data-clear-cancel"]'
    kind: interactive
    optional: true
  - id: browser-data-error
    selector: '[data-testid="browser-data-error"]'
    kind: display
    optional: true
  - id: browser-data-retry
    selector: '[data-testid="browser-data-retry"]'
    kind: interactive
    optional: true
  - id: browser-clear-confirm
    selector: '[data-testid="browser-clear-confirm"]'
    kind: interactive
    optional: true
  - id: browser-clear-history
    selector: '[data-testid="browser-clear-history"]'
    kind: display
    optional: true
  - id: browser-clear-restore
    selector: '[data-testid="browser-clear-restore"]'
    kind: interactive
    optional: true
  - id: browser-clear-site-data
    selector: '[data-testid="browser-clear-site-data"]'
    kind: interactive
    optional: true
  - id: browser-clear-downloads
    selector: '[data-testid="browser-clear-downloads"]'
    kind: interactive
    optional: true
  - id: browser-proxy-custom-summary
    selector: '[data-testid="browser-proxy-custom-summary"]'
    kind: display
    optional: true
  - id: browser-proxy-kind
    selector: '[data-testid^="browser-proxy-kind-"]'
    aliases:
    - '[data-testid="browser-proxy-kind-${fixture.browser_site_proxy_kind}"]'
    kind: interactive
  - id: browser-proxy-mode-session
    selector: '[data-testid="browser-proxy-mode-session"]'
    kind: interactive
    optional: true
  - id: browser-proxy-session
    selector: '[data-testid="browser-proxy-session"]'
    kind: interactive
    optional: true
  - id: browser-proxy-test
    selector: '[data-testid="browser-proxy-test"]'
    kind: interactive
    optional: true
  - id: browser-proxy-cancel
    selector: '[data-testid="browser-proxy-cancel"]'
    kind: interactive
    optional: true
  - id: browser-proxy-save-error
    selector: '[data-testid="browser-proxy-save-error"]'
    kind: display
    optional: true
  - id: browser-search-engine
    selector: '[data-testid="browser-search-engine"]'
    kind: interactive
    optional: true
  - id: browser-search-template-edit
    selector: '[data-testid="browser-search-template-edit"]'
    kind: interactive
    optional: true
  - id: browser-search-template
    selector: '[data-testid="browser-search-template"]'
    kind: interactive
    optional: true
  - id: browser-search-template-save
    selector: '[data-testid="browser-search-template-save"]'
    kind: interactive
    optional: true
  - id: browser-search-template-cancel
    selector: '[data-testid="browser-search-template-cancel"]'
    kind: interactive
    optional: true
  - id: browser-search-template-modal
    selector: '[data-testid="browser-search-template-modal"]'
    kind: display
    optional: true
  - id: browser-local-html-scripts
    selector: '[data-testid="browser-local-html-scripts"]'
    kind: interactive
    optional: true
  - id: browser-local-html-network
    selector: '[data-testid="browser-local-html-network"]'
    kind: interactive
    optional: true
  - id: browser-local-html-proxy-mode
    selector: '[data-testid="browser-local-html-proxy-mode"]'
    kind: interactive
    optional: true
  - id: browser-local-html-custom
    selector: '[data-testid="browser-local-html-custom"]'
    kind: interactive
    optional: true
  - id: browser-local-html-migration
    selector: '[data-testid="browser-local-html-migration"]'
    kind: display
    optional: true
  - id: browser-local-html-migration-retry
    selector: '[data-testid="browser-local-html-migration-retry"]'
    kind: interactive
    optional: true
  - id: browser-restore-session-inline
    selector: '[data-testid="browser-restore-session-inline"]'
    kind: interactive
    optional: true
  # Legacy local-HTML settings selectors still referenced by TC-FILE-OPEN-006/009
  # until those cases are migrated to Settings -> Browser -> Local HTML.
  - id: browser-local-proxy-modal
    selector: '[data-testid="browser-local-proxy-modal"]'
    kind: display
    optional: true
  - id: browser-local-proxy-mode-session
    selector: '[data-testid="browser-local-proxy-mode-session"]'
    kind: interactive
    optional: true
  - id: browser-local-proxy-host
    selector: '[data-testid="browser-local-proxy-host"]'
    kind: interactive
    optional: true
  - id: browser-local-proxy-port
    selector: '[data-testid="browser-local-proxy-port"]'
    kind: interactive
    optional: true
  - id: browser-local-proxy-save
    selector: '[data-testid="browser-local-proxy-save"]'
    kind: interactive
    optional: true
  - id: browser-local-proxy-cancel
    selector: '[data-testid="browser-local-proxy-cancel"]'
    kind: interactive
    optional: true
  - id: browser-local-proxy-test
    selector: '[data-testid="browser-local-proxy-test"]'
    kind: interactive
    optional: true
  - id: browser-close-dialog
    selector: '[data-testid="browser-close-dialog"]'
    kind: display
  - id: browser-close-meta
    selector: '[data-testid="browser-close-meta"]'
    kind: display
  - id: browser-close-path
    selector: '[data-testid="browser-close-path"]'
    kind: display
  - id: browser-close-progress
    selector: '[data-testid="browser-close-progress"]'
    kind: display
  - id: browser-close-cancel
    selector: '[data-testid="browser-close-cancel"]'
    kind: interactive
  - id: browser-close-discard
    selector: '[data-testid="browser-close-discard"]'
    kind: interactive
  - id: browser-close-save
    selector: '[data-testid="browser-close-save"]'
    kind: interactive
  - id: browser-close-readonly
    selector: '[data-testid="browser-close-readonly"]'
    kind: display
    optional: true
  - id: browser-close-conflict
    selector: '[data-testid="browser-close-conflict"]'
    kind: display
    optional: true
  - id: browser-close-error
    selector: '[data-testid="browser-close-error"]'
    kind: display
    optional: true
  - id: browser-close-error-detail
    selector: '[data-testid="browser-close-error-detail"]'
    kind: display
    optional: true
  - id: browser-leave-dialog
    selector: '[data-testid="browser-leave-dialog"]'
    kind: display
    optional: true
  - id: browser-leave-meta
    selector: '[data-testid="browser-leave-meta"]'
    kind: display
    optional: true
  - id: browser-leave-sources
    selector: '[data-testid="browser-leave-sources"]'
    kind: display
    optional: true
  - id: browser-leave-source
    selector: '[data-testid="browser-leave-source"]'
    kind: display
    optional: true
  - id: browser-leave-generic
    selector: '[data-testid="browser-leave-generic"]'
    kind: display
    optional: true
  - id: browser-leave-reload-count
    selector: '[data-testid="browser-leave-reload-count"]'
    kind: display
    optional: true
  - id: browser-leave-cancel
    selector: '[data-testid="browser-leave-cancel"]'
    kind: interactive
    optional: true
  - id: browser-leave-confirm
    selector: '[data-testid="browser-leave-confirm"]'
    kind: interactive
    optional: true
  - id: browser-content
    selector: '[data-testid="browser-content"]'
    kind: display
  - id: browser-notices
    selector: '[data-testid="browser-notices"]'
    kind: display
  - id: browser-workspace-error
    selector: '[data-testid="browser-workspace-error"]'
    kind: display
  - id: browser-settings-panel
    selector: '[data-testid="browser-settings-panel"]'
    kind: display
  - id: browser-download-progress
    selector: '[data-testid="browser-download-progress"]'
    kind: display
  - id: browser-download-restart-required
    selector: '[data-testid="browser-download-restart-required"]'
    kind: display
  - id: browser-download-restarted
    selector: '[data-testid="browser-download-restarted"]'
    kind: display
  - id: browser-download-route-changed
    selector: '[data-testid="browser-download-route-changed"]'
    kind: display
    optional: true
  - id: browser-download-needs-source
    selector: '[data-testid="browser-download-needs-source"]'
    kind: display
    optional: true
  - id: browser-download-needs-source-action
    selector: '[data-testid="browser-download-needs-source-action"]'
    kind: interactive
    optional: true
  - id: browser-download-cleanup-confirm
    selector: '[data-testid="browser-download-cleanup-confirm"]'
    kind: interactive
    optional: true
  - id: browser-download-cleanup-cancel
    selector: '[data-testid="browser-download-cleanup-cancel"]'
    kind: interactive
    optional: true
  - id: browser-download-cancel-keep
    selector: '[data-testid="browser-download-cancel-keep"]'
    kind: interactive
    optional: true
  - id: browser-download-cancel-delete
    selector: '[data-testid="browser-download-cancel-delete"]'
    kind: interactive
    optional: true
  - id: browser-download-cancel-stay
    selector: '[data-testid="browser-download-cancel-stay"]'
    kind: interactive
    optional: true
  - id: browser-local-html-migration-done
    selector: '[data-testid="browser-local-html-migration-done"]'
    kind: display
  - id: browser-local-html-proxy-summary
    selector: '[data-testid="browser-local-html-proxy-summary"]'
    kind: display
  - id: browser-local-html-migration-corrupt
    selector: '[data-testid="browser-local-html-migration-corrupt"]'
    kind: display
    optional: true
  - id: browser-local-html-migration-proxy-missing
    selector: '[data-testid="browser-local-html-migration-proxy-missing"]'
    kind: display
    optional: true
  - id: browser-local-html-migration-failed
    selector: '[data-testid="browser-local-html-migration-failed"]'
    kind: display
    optional: true
  - id: browser-local-html-migration-reason
    selector: '[data-testid="browser-local-html-migration-reason"]'
    kind: display
    optional: true
  - id: browser-local-html-migration-detail
    selector: '[data-testid="browser-local-html-migration-detail"]'
    kind: display
    optional: true
  - id: browser-tab-menu-close
    selector: '[data-testid="browser-tab-menu-close"]'
    kind: interactive
    optional: true
  - id: browser-tab-menu-close-others
    selector: '[data-testid="browser-tab-menu-close-others"]'
    kind: interactive
  - id: browser-tab-menu-close-right
    selector: '[data-testid="browser-tab-menu-close-right"]'
    kind: interactive
    optional: true
  - id: browser-tab-menu-close-all
    selector: '[data-testid="browser-tab-menu-close-all"]'
    kind: interactive
    optional: true
  - id: browser-tab-menu-pin
    selector: '[data-testid="browser-tab-menu-pin"]'
    kind: interactive
    optional: true
  - id: browser-tab-menu-move-left
    selector: '[data-testid="browser-tab-menu-move-left"]'
    kind: interactive
    optional: true
  - id: browser-tab-menu-move-right
    selector: '[data-testid="browser-tab-menu-move-right"]'
    kind: interactive
    optional: true
  - id: browser-tab-menu-copy-url
    selector: '[data-testid="browser-tab-menu-copy-url"]'
    kind: interactive
    optional: true
  - id: browser-tab-menu-open-system
    selector: '[data-testid="browser-tab-menu-open-system"]'
    kind: interactive
    optional: true
  - id: browser-tab-menu
    selector: '[data-testid="browser-tab-menu"]'
    kind: display
    optional: true
  - id: browser-app-proxy-enable-row
    selector: '[data-search-id="app-proxy"] section > div > div:nth-child(2)'
    kind: interactive
  - id: browser-app-proxy-kind
    selector: '[data-search-id="app-proxy"] input[name$="-kind"]'
    aliases:
    - '[data-search-id="app-proxy"] label:${fixture.browser_site_proxy_kind_position}-child input[name$="-kind"]'
    kind: interactive
  - id: browser-app-proxy-host
    selector: '[data-search-id="app-proxy"] input[aria-label="Proxy host"]'
    kind: interactive
  - id: browser-app-proxy-port
    selector: '[data-search-id="app-proxy"] input[aria-label="Port"]'
    kind: interactive
-->

- R48–R51 的 TC-MOBILE-022 使用生产 PWA 和固定 HTTP 响应检查分支与工作树基线、取消、冷启动重连只查回执及手动核验候选提交。TC-AGENT-032 对应设备授权。真实 Git 和监听器由托管移动路由测试验证。TC-AGENT-035 关联调度、预算及触发器的 Rust 回归。
