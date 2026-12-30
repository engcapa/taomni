# Run alongside the v1 Java checks from src-tauri.
set -euo pipefail
test "$GITHUB_ACTIONS" = true
test "$RUNNER_OS" = Linux
jdk="${JAVA_HOME_17_X64:?JDK 17 is required}"
test -x "$jdk/bin/javac"
dir="$(mktemp -d "$RUNNER_TEMP/agent-hbase-group.XXXXXXXX")"
trap 'rm -rf -- "$dir"' EXIT
"$jdk/bin/javac" --release 17 -proc:none -d "$dir" ../scripts/agent-hbase/{FlagPolicy,FlagSetPolicy,FlagJobs,FlagSetPolicyTest}.java
"$jdk/bin/java" -ea -cp "$dir" com.taomni.agent.hbase.FlagSetPolicyTest | tee ../evidence/hbase-flags-policy.log
test "$(grep -Fxc 'HBase grouped flag contract passed' ../evidence/hbase-flags-policy.log)" -eq 1
