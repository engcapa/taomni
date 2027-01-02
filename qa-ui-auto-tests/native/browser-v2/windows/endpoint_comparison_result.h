#pragma once
// Only after ProcessTrace and the scoped watcher have both joined. Numeric
// PID/birth pairs travel on the private pipe, never into the CI receipts.
int ComparisonResult(Selection& selection, bool healthy) {
  auto& sample = selection.sample;
  auto& rows = selection.traffic.rows;
  const bool retired = selection.Retired();
  std::printf("summary %u %u %u %u %zu %zu %lu %lu %lu %lu %lu %lu %lu %lu %lu %lu %lu %lu %lu\n",
              healthy, retired, sample.kernel, sample.transport, selection.Count(), selection.Services(),
              sample.malformed.load(), sample.queries.load(), sample.udp_messages.load(),
              sample.udp_owner_matched.load(), sample.udp_owner_conflict.load(),
              sample.kernel_connects.load(), sample.kernel_sends.load(), sample.kernel_datagrams.load(),
              sample.route_checks.load(), sample.routes.quiet, sample.routes.sent, sample.routes.Pending(),
              sample.service_checks);
  for (const auto& [pid, row] : rows) {
    std::printf("owner %lu %llu %u", pid, static_cast<unsigned long long>(selection.births.at(pid)),
                selection.Service(pid));
    for (auto item : row) std::printf(" %llu", static_cast<unsigned long long>(item));
    std::putchar('\n');
  }
  return healthy && retired && sample.kernel && sample.transport && selection.Services() &&
         !sample.malformed && !sample.udp_owner_conflict && !sample.routes.sent && !sample.routes.Pending() &&
         sample.kernel_sends && sample.kernel_connects && !rows.empty() ? 0 : 5;
}
