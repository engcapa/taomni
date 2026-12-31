#!/usr/bin/env bash
# Hosted Linux only. Preserve one independent, serial receipt per denied request.
set -euo pipefail

verify_denial() {
  local name="orchestration::model_gateway::tests::hosted::$1"
  local log="../evidence/$2.log"
  timeout 5m cargo test --locked --lib "$name" -- --ignored --exact --test-threads=1 2>&1 | tee "$log"
  grep -Fx "test $name ... ok" "$log"
  grep -F 'test result: ok. 1 passed; 0 failed; 0 ignored' "$log"
}

verify_denial orchestration_native_reviewed_gemini_denial gemini-denial
verify_denial orchestration_native_reviewed_gemini_stream_denial gemini-stream-denial
verify_denial orchestration_native_reviewed_gemini_context_denial gemini-context-denial
verify_denial orchestration_native_withdrawn_gemini_dialog_denial gemini-withdrawn-dialog-denial
verify_denial orchestration_native_reviewed_deepseek_denial deepseek-denial
verify_denial orchestration_native_reviewed_deepseek_stream_denial deepseek-stream-denial
