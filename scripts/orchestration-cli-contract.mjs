// The CLI returns a wire command and a JSON payload. Validate nested domain actions
// separately, even when the same literal also occurs in a command position.
export function cliContractErrors(source, commands, domainSources) {
  const errors = new Set();
  const checked = source.replace(/"action"\s*:\s*"([a-z]+\.[a-z_]+)"/g, (_, action) => {
    if (!domainSources.some((rust) => rust.includes(JSON.stringify(action)))) {
      errors.add(`taomni-cli domain action '${action}' has no Core handler`);
    }
    return "";
  });
  for (const [, name] of checked.matchAll(/"([a-z]+\.[a-z_]+)"/g)) {
    if (/^(cli|orch|taomni)\./.test(name)) continue;
    if (!commands.includes(name)) {
      errors.add(`taomni-cli emits command '${name}' not present in orchestration.v1.schema.json`);
    }
  }
  return [...errors];
}
