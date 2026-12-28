import { writeFileSync } from "node:fs";

// Vitest's JSON reporter omits unhandled errors and the run-end reason.
// Capture the runner's own selection and terminal states without changing tests.
const errorInfo = (error) => ({
  name: String(error?.name ?? ""),
  message: String(error?.message ?? error),
});

export default class QaVitestReporter {
  onTestRunStart(specifications) {
    // Vitest v4 calls run-start before the pool applies --shard.
    this.globalSelected = specifications.map((spec) => spec.taskId);
    this.selected = [];
  }

  onTestModuleQueued(module) {
    this.selected.push(module.id);
  }

  onTestRunEnd(modules, unhandledErrors, reason) {
    const receipt = {
      head: process.env.QA_VITEST_HEAD,
      run_id: process.env.GITHUB_RUN_ID,
      run_attempt: process.env.GITHUB_RUN_ATTEMPT,
      shard: process.env.QA_VITEST_SHARD,
      global_selected: this.globalSelected,
      selected: this.selected,
      reason,
      unhandled_errors: unhandledErrors.map(errorInfo),
      modules: modules.map((module) => ({
        id: module.id,
        file: module.relativeModuleId,
        state: module.state(),
        errors: [...module.errors(), ...[...module.children.allSuites()].flatMap((suite) => suite.errors())].map(errorInfo),
        cases: [...module.children.allTests()].map((test) => {
          const result = test.result();
          return { id: test.id, name: test.fullName, state: result.state, errors: (result.errors ?? []).map(errorInfo) };
        }),
      })),
    };
    writeFileSync(process.env.QA_VITEST_RECEIPT, JSON.stringify(receipt, null, 2) + "\n", { flag: "wx" });
  }
}
