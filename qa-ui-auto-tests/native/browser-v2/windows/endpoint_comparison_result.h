#pragma once
// Only after ProcessTrace and the scoped watcher have both joined. Numeric
// PID/birth pairs travel on the private pipe, never into the CI receipts.
int ComparisonResult(Selection& selection, bool healthy, bool probe) {
  auto& sample = selection.sample;
  auto& rows = selection.traffic.rows;
  const bool retired = selection.Retired();
  selection.FinishWitness(probe);
  const auto& result = selection.traffic.witness.result;
  auto stages = [&] {
    std::printf("broker-stages");
    for (auto count : result.stages) std::printf(" %llu", static_cast<unsigned long long>(count));
    std::putchar('\n');
  };
  if (probe) {
    stages();
    // Keep failure classes distinct without printing any event payload.
    if (!healthy || !retired) return 10;
    if (!sample.kernel || !sample.transport) return 11;
    if (selection.Count() != 2 || selection.Services() != 1) return 12;
    if (sample.malformed || sample.outside || sample.queries || sample.udp_messages) return 13;
    if (sample.kernel_connects != 1 || sample.kernel_sends != 1 || sample.kernel_datagrams) return 14;
    if (rows.size() != 1 || !rows.contains(GetCurrentProcessId())) return 15;
    if (result.links.size() != 1 ||
        result.stages[browser_compare::broker::Duplicates] ||
        result.stages[browser_compare::broker::Stale] ||
        result.stages[browser_compare::broker::Overflow] ||
        result.stages[browser_compare::broker::PostUnsupported]) return 5;
    const auto& [link, proof] = *result.links.begin();
    return link.browser == GetCurrentProcessId() && link.service != link.browser &&
           proof.local == 1 && !proof.v4 && !proof.v6 && proof.bytes == 1 ? 0 : 5;
  }
  std::printf("summary %u %u %u %u %zu %zu %lu %lu %lu %lu %lu %lu %lu %lu %lu %lu %lu %lu %lu\n",
              healthy, retired, sample.kernel, sample.transport, selection.Count(), selection.Services(),
              sample.malformed.load(), sample.queries.load(), sample.udp_messages.load(),
              sample.udp_owner_matched.load(), sample.udp_owner_conflict.load(),
              sample.kernel_connects.load(), sample.kernel_sends.load(), sample.kernel_datagrams.load(),
              sample.route_checks.load(), sample.routes.quiet, sample.routes.sent, sample.routes.Pending(),
              sample.service_checks);
  for (const auto& [pid, row] : rows) {
    std::printf("owner %lu %llu %u", pid, static_cast<unsigned long long>(selection.processes.at(pid).birth),
                selection.Service(pid));
    for (auto item : row) std::printf(" %llu", static_cast<unsigned long long>(item));
    std::putchar('\n');
  }
  stages();
  for (const auto& [link, proof] : result.links) {
    std::printf("broker %u %llu %u %llu %llu %llu %llu %llu\n",
        link.browser, static_cast<unsigned long long>(selection.processes.at(link.browser).birth),
        link.service, static_cast<unsigned long long>(selection.processes.at(link.service).birth),
        static_cast<unsigned long long>(proof.local), static_cast<unsigned long long>(proof.v4),
        static_cast<unsigned long long>(proof.v6), static_cast<unsigned long long>(proof.bytes));
  }
  return healthy && retired && sample.kernel && sample.transport && selection.Services() &&
         !sample.malformed && !sample.udp_owner_conflict && !sample.routes.sent && !sample.routes.Pending() &&
         sample.kernel_sends && sample.kernel_connects && !rows.empty() ? 0 : 5;
}
