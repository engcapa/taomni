#!/usr/bin/env python3
"""只读比对 Agent 设计覆盖清单和仓库声明，不能替代执行或签收。"""

import argparse
import contextlib
import json
from collections import Counter
from functools import lru_cache
from pathlib import Path
import re
import sys
from typing import NamedTuple

DOC = "docs-feature/taomni-agent-platform"
ORCH = "src-tauri/src/orchestration"
WORKER = ORCH + "/worker_sessions"
QA = "qa-ui-auto-tests"
# Delivery also relies on these existing journeys outside the Agent suite.
# Keep the release-only RDP performance profile in its own G5 run.
COMPANION_CASES = {
    "TC-WS-011": "BN",
    "TC-MOBILE-003": "N",
    "TC-MOBILE-024": "B",
    "TC-MODULES-013": "N",
    "TC-MODULES-014": "N",
    "TC-MODULES-015": "N",
    "TC-MODULES-047": "N",
    "TC-MODULES-061": "N",
    "TC-MODULES-067": "N",
    "TC-MODULES-110": "N",
    "TC-MFA-103": "N",
    "TC-VOICE-003": "B",
    "TC-VOICE-004": "B",
    "TC-UIC-031-backup-restore-cancel": "BN",
    "TC-UIC-DLG-agent-public-headers-browser": "B",
    "TC-UIC-DLG-agent-retained-conflicts-browser": "B",
    "TC-UIC-DLG-agent-note-timeline-browser": "B",
    "TC-TAO-HOME-027": "N",
    "TC-AI-869-01-approval-window-routing-browser": "B",
    "TC-AI-869-02-detached-window-approval-native": "N",
    "TC-AI-869-03-closed-owner-fallback-native": "N",
    "TC-AI-869-04-pending-owner-reattach-native": "N",
}
ROOTS = {
    "T": "src-tauri/src",
    "O": ORCH,
    "W": WORKER,
    "C": "src-tauri/crates/taomni-cli/src",
    "A": "src/components/agents",
    "L": "src/lib/orchestration",
    "S": "src",
    "F": "src-tauri/tests/fixtures",
    "G": ".github",
    "R": ".",
}
SPLITS = {"07": "abc", "09": "ab", "14": "ab", "17": "abc", "19": "ab",
          "20": "abcd", "21": "abc", "22": "abcd", "24": "abc"}
PRESET = re.compile(
    r'\(\s*"([^"]+)",\s*"([^"]+)",\s*"(tier\d)",\s*"([^"]+)",'
    r'\s*CapabilityLevel::(\w+),?\s*\)'
)
SYMBOL = re.compile(r'([UH]?)`([A-Z])/([\w./-]+)#([\w.-]+)`')
CASE = re.compile(r'\b(TC-(?:AGENT|MOBILE)-[A-Z0-9-]+)\((B|N|BN)\)')


def groups(text, pattern):
    return [line for line in text.splitlines() if re.match(pattern, line)]


def numbered(rows, prefix):
    return [row.split("|")[1].strip().removeprefix(prefix) for row in rows]


class Preset(NamedTuple):
    key: str
    name: str
    tier: str
    transport: str
    support: str
    boundary: str


def agent_catalog(source):
    catalog = source.split("pub fn agent_catalog()", 1)[1].split("let extended:", 1)
    entries = []
    for key, name, tier, transport, support in PRESET.findall(catalog[0]):
        boundary = "local_inspection" if transport == "builtin" else (
            "managed_prerequisites" if support == "Supported" else "not_dispatchable"
        )
        entries.append(Preset(key, name, tier, transport, support.lower(), boundary))
    for key, name in re.findall(r'\("([\w-]+)",\s*"([^"]+)"\)', catalog[1].split("];", 1)[0]):
        entries.append(Preset(key, name, "tier3", "pty", "unverified", "not_dispatchable"))
    return entries


def scope_actions(read):
    engine = read(WORKER + "/engine.rs")
    arms = engine.split("fn from_action(", 1)[1].split("fn action(", 1)
    forward = arms[0]
    backward = arms[1].split("fn destination(", 1)[0]
    pairs = re.findall(r'super::((?:workspace::)?[A-Z0-9_]+) => Some\(Self::(\w+)\)', forward)
    reverse = re.findall(r'Self::(\w+) => super::((?:workspace::)?[A-Z0-9_]+),', backward)
    if (not pairs or forward.count("=>") != len(pairs) + 1 or "_ => None," not in forward
            or backward.count("=>") != len(reverse)
            or len({key for key, _ in pairs}) != len(pairs)
            or len({value for _, value in pairs}) != len(pairs)
            or sorted(pairs) != sorted((key, value) for value, key in reverse)):
        raise ValueError("Scope::from_action 和 Scope::action 映射不一致")
    constants = {}
    for suffix, prefix in [("/mod.rs", ""), ("/workspace/mod.rs", "workspace::")]:
        for key, name in re.findall(r'const (\w+): &str = "([^"]+)"', read(WORKER + suffix)):
            if prefix + key in constants:
                raise ValueError("Worker 动作常量重名 " + prefix + key)
            constants[prefix + key] = name
    missing = {k for k, _ in pairs}.difference(constants)
    if missing:
        raise ValueError("未找到动作常量 " + ", ".join(sorted(missing)))
    actions = [constants[key] for key, _ in pairs]
    if len(set(actions)) != len(actions):
        raise ValueError("多个 Worker 使用同一动作名")
    return actions


def case_header(text):
    # The catalog currently uses plain identifiers and either inline or block lists.
    # Reject other forms so a syntax change cannot silently change the declared modes.
    clean = re.sub(r'(?m)[ \t]+#[^\n]*|^#[^\n]*', '', text)
    case_id = re.findall(r'(?m)^id:[ \t]*(TC-[A-Za-z0-9-]+)[ \t]*$', clean)
    modes = re.findall(r'(?m)^modes:([\s\S]*?)(?=^[\w_]+:|\Z)', clean)
    if len(case_id) != 1 or len(re.findall(r"(?m)^id:", clean)) != 1 or len(modes) != 1:
        raise ValueError("无法读取唯一的用例 id 与 modes，请核对 YAML 表头")
    value = modes[0].strip()
    if value.startswith("[") and value.endswith("]"):
        labels = [m.strip() for m in value[1:-1].split(",")]
    else:
        rows = [line.strip() for line in value.splitlines() if line.strip()]
        if not all(row.startswith("- ") for row in rows):
            raise ValueError("不能辨认用例模式 " + case_id[0])
        labels = [line[2:].strip() for line in rows]
    if (not labels or len(labels) != len(set(labels))
            or set(labels).difference({"browser", "native"})):
        raise ValueError("用例模式缺失、重复或不在登记范围 " + case_id[0])
    return case_id[0], "".join(k for label, k in (("browser", "B"), ("native", "N")) if label in labels)


def review_matrix(root, review, audit, items, errors):
    queues = [str(n) for n in range(1, 9)]
    section = audit.partition("### 5.1 ·")[2].partition("## 6 ·")[0]
    audit_rows = groups(section, r"^\| \d+ ·")
    review_rows = groups(review.split("## 任务", 1)[0], r"^\| \d+ \|")
    if [row.split()[1] for row in audit_rows] != queues:
        errors.append("终审队列编号不完整或重复")
    if numbered(review_rows, "") != queues:
        errors.append("复核队列编号不完整或重复")
    for table, width in [(audit_rows, 3), (review_rows, 4)]:
        for row in table:
            fields = row.split("|")[1:-1]
            if len(fields) != width or not all(s.strip() for s in fields):
                errors.append("队列缺少开发范围或独立验收条件 " + row.split()[1])
    rows = groups(review, r"^\| (?:TASK-|AC-|D\d)")
    if [row.split()[1] for row in rows] != items:
        errors.append("复核条目与 TASK 子项、AC 或业务域清单不一致")
    for row in rows:
        key = row.split()[1]
        fields = [s.strip() for s in row.split("|")[1:-1]]
        if len(fields) != 6 or not all(fields):
            errors.append("复核条目缺少证据或验收范围 " + key)
            continue
        allowed = ["P3"] if key.startswith("TASK-24") or key == "AC-16" else queues
        if fields[4] not in allowed:
            errors.append("复核条目所属队列不符 " + key)
        if (not re.search(r"\]\(\.\./\.\./(?:src-tauri/src|src|src-tauri/crates)/[^)]+\)", fields[1])
                or not re.search(r"\[\d{3}\]\([^)]+/TC-AGENT-", fields[2])):
            errors.append("复核条目缺少生产入口或用例 " + key)
    links = re.findall(r"\[([^\]]+)\]\(([^)]+)\)", review)
    for label, path in sorted(set(links)):
        target = (root / DOC / path).resolve()
        if not target.is_relative_to(root) or not target.is_file():
            errors.append("复核表失效链接 " + path)
        if target.name.startswith("TC-AGENT-") or label.isdigit():
            if (target.parent != root / QA / "cases" or not re.fullmatch(r"\d{3}", label)
                    or not target.name.startswith("TC-AGENT-" + label + "-")
                    or not target.name.endswith(".testcase.yaml")):
                errors.append("复核表用例编号与路径不一致 " + label)
    print(f"终审队列 {len(audit_rows)}，复核条目 {len(rows)}，复核表链接目标 {len(set(p for _, p in links))}")
    return rows, groups(review.split("## 预设逐项对照", 1)[-1], r"^\| \d+ \|")


def check_catalog(catalog, preset_rows, audit, reviewed, compare, errors):
    compare("预设数", len(catalog), 42)
    compare("预设身份去重后数量", len({item.key for item in catalog}), len(catalog))
    compare("预设序号", numbered(preset_rows, "P"), [f"{n:02}" for n in range(1, 43)])
    compare("预设身份、级别与边界",
            [(p.key, p.tier, p.transport, p.support, p.boundary) for p in catalog],
            [tuple(x.strip() for x in row.split("|")[2:7]) for row in preset_rows])
    audit_rows = groups(audit, r"^\| \d+ \| [\w-]+ \| (?:stream_json|json_rpc|acp_v[12]|builtin|pty) \|")
    compare("审计预设身份与传输",
            [(str(n), p.key, p.transport) for n, p in enumerate(catalog, 1)],
            [tuple(x.strip() for x in row.split("|")[1:4]) for row in audit_rows])
    compare("复核预设编号、身份、名称与传输",
            [(str(n), p.key, p.name, p.transport) for n, p in enumerate(catalog, 1)],
            [tuple(x.strip() for x in row.split("|")[1:5]) for row in reviewed])
    for row in preset_rows:
        if len(row.split("|")) != 9 or not row.split("|")[-2].strip():
            errors.append("缺少预设独立检查 " + row.split()[1])
    for row in reviewed:
        if not re.search(r"\[\d{3}\]\([^)]+/TC-AGENT-", row):
            errors.append("预设缺少代表用例 " + row.split()[1])
    for label, rows in [("证据", preset_rows), ("终审", audit_rows), ("复核", reviewed)]:
        for item, row in zip(catalog, rows):
            if item.transport == "pty" and re.findall(r"`pty:([\w-]+)`", row) != [item.key]:
                errors.append(label + "预设终端标识不匹配 " + item.key)


def plan_crosswalk(text, delivery, ac_rows, cases, errors):
    """Resolve historical plans into partial evidence only. Never generate dispatch aliases."""
    expected = []
    for row in groups(delivery, r"^\| AC-\d"):
        key = row.split()[1]
        references = re.findall(r"\b(V-\d{2}) ([UBN/]+) (TC-ORCH-\d{3})\b", row)
        if len(references) != 1 or references[0][0] != "V-" + key[3:]:
            errors.append("交付计划缺少唯一的原计划、核验或层级 " + key)
            continue
        check_id, levels, plan = references[0]
        expected.append((plan, check_id, key, levels))
    counts = Counter(plan for plan, *_ in expected)
    if counts != Counter(["TC-ORCH-001"] + [f"TC-ORCH-{i:03}" for i in range(1, 19)]):
        errors.append("原计划须覆盖 18 个编号，其中 001 对应两项条件")
    evidence = {row.split()[1]: set(CASE.findall(row)) for row in ac_rows}
    entries = groups(text, r"^\| TC-ORCH-")
    seen = []
    for row in entries:
        parts = [cell.strip() for cell in row.split("|")[1:-1]]
        if len(parts) != 7 or not all(parts):
            errors.append("计划映射缺少分项或独立验证 " + row.split()[1])
            continue
        plan, check_id, key, levels, references, covered, outstanding = parts
        seen.append((plan, check_id, key, levels))
        refs = references.split("、")
        if len(set(refs)) != len(refs) or covered == outstanding:
            errors.append("计划映射的登记入口或验证范围重复 " + key)
        for ref in refs:
            match = CASE.fullmatch(ref)
            if (not match or match.groups() not in evidence.get(key, set())
                    or cases.get(match[1]) != match[2]):
                errors.append("计划映射与该条件的证据或模式不符 " + key + " " + ref)
    if seen != expected:
        errors.append("计划映射与交付计划的原编号、核验、条件或层级不一致")
    return entries


def delivery_cases(root, read, errors):
    cases = {}
    prefixes = {"TC-AGENT-", "TC-MOBILE-", *COMPANION_CASES}
    for path in sorted((root / QA / "cases").glob("TC-*.testcase.yaml")):
        if not path.name.startswith(tuple(prefixes)):
            continue
        key, mode = case_header(read(f"{QA}/cases/{path.name}"))
        stem = path.name.removesuffix(".testcase.yaml")
        matches = [name for name in COMPANION_CASES if stem == name or stem.startswith(name + "-")]
        if (key in cases or (stem != key and not stem.startswith(key + "-"))
                or (matches and matches != [key])):
            errors.append("用例重名或文件名错配 " + path.name)
        cases[key] = mode
    for key, mode in COMPANION_CASES.items():
        if cases.get(key) != mode:
            errors.append("交付关联用例缺失或模式错配 " + key)
    return cases


def pending_work(text):
    """Read only the pending column. An inline hosted source begins with H and a backtick."""
    categories = {"D": "development", "H": "hosted", "X": "external"}
    # Require a label at a clause boundary, not the H in SSH or an action
    # marker inside the note. Keep repeated entries in their original order.
    pieces = re.split(r"(?:^|[。，])\s*([DHX])(?=\s|`|$)", text.strip())
    if pieces[0] or len(pieces) == 1:
        raise ValueError("缺少开发、受控运行或外部验收标记 " + text[:40])
    result = {}
    for label, note in zip(pieces[1::2], pieces[2::2], strict=True):
        if not note.strip():
            raise ValueError("待办标记缺少说明 " + label)
        result.setdefault(categories[label], []).append(note.strip())
    return result


# An empty list means the domain currently has no independently dispatched
# Worker action. Desktop tools and connected readers use separate grants.
WORKER_DOMAINS = {
    "session": "D01", "terminal": "D02", "ssh": "D02", "fs": "D03", "sftp": "D03",
    "workspace": "D04", "lsp": "D05", "dap": "D05", "db": "D07",
    "redis": "D08", "hbase": "D08", "storage": "D10", "archive": "D11", "notes": "D11",
    "viewer": "D11", "browser": "D13", "tunnel": "D15", "llm": "D17",
}


def domain_index(domains, draft):
    """Group the already checked action names and include zero-action policies."""
    result = {}
    for row in domains:
        key = row.split()[1]
        actions = re.findall(r'w`([\w.]+)`', row)
        for action in actions:
            expected = WORKER_DOMAINS.get(action.partition(".")[0])
            if expected != key:
                raise ValueError(f"{key} 的 Worker 动作 {action} 应核对所属域 {expected}")
        result[key] = {"workerActions": actions}
    for key in ("D07", "D08"):
        result[key]["databasePolicies"] = {}
    for n, row in enumerate(draft.splitlines(), 1):
        if not row.startswith("| DB-"):
            continue
        engine = row.split()[1].removeprefix("DB-")
        key = "D08" if engine in ("redis", "hbase") else "D07"
        result[key]["databasePolicies"][engine] = {
            "workerActions": [], "line": n, "cases": dict(CASE.findall(row)),
        }
    for key in ("D07", "D08"):
        policies = result[key]["databasePolicies"]
        for action in result[key]["workerActions"]:
            engine = action.split(".")[1 if key == "D07" else 0]
            # These are policy families, not interchangeable protocol implementations.
            family = {"mariadb": "mysql", "trino": "presto_trino", "presto": "presto_trino"}.get(engine, engine)
            if family not in policies:
                raise ValueError(f"{key} 的 Worker 动作 {action} 缺少对应数据库策略")
            policies[family]["workerActions"].append(action)
    return result


def review_index(review, draft, entries, evidence, catalog, read, by_domain):
    """Keep the two sources distinct. A case reference carries no execution status."""
    review_lines = {line: n for n, line in enumerate(review.splitlines(), 1)}
    evidence_lines = {line: n for n, line in enumerate(draft.splitlines(), 1)}
    presets = {f"P{n:02}": item for n, item in enumerate(catalog, 1)}
    result = []
    for entry, row in zip(entries, evidence, strict=True):
        key = row.split()[1]
        preset = presets.get(key)
        expected = str(int(key[1:])) if preset else key
        if entry.split()[1] != expected:
            raise ValueError("复核表与证据表行错位 " + key)
        paths = re.findall(r"\[\d{3}\]\(\.\./\.\./(qa-ui-auto-tests/cases/TC-AGENT-[^)]+)\)", entry)
        if not paths:
            raise ValueError("复核表缺少可定位用例 " + key)
        result.append({
            "id": key,
            **by_domain.get(key, {}),
            "queue": None if preset else entry.split("|")[5].strip(),
            "review": {"line": review_lines[entry], "cases": dict(case_header(read(p)) for p in paths)},
            "evidence": {"line": evidence_lines[row], "cases": dict(CASE.findall(row))},
            **({"preset": preset._asdict(), "independentCheck": row.split("|")[-2].strip()}
               if preset else {"pending": pending_work(row.split("|")[-2])}),
        })
    return result


def pending_summary(rows):
    """Count an item once in each applicable category, even with repeated notes."""
    counts = Counter()
    for row in rows:
        if len(row.split("|")) != 6:
            raise ValueError("证据表字段数量变化 " + row.split()[1])
        counts.update(pending_work(row.split("|")[-2]).keys())
    return (f"前 {len(rows)} 条中有 {counts['development']} 条明确列出开发工作，"
            f"{counts['hosted']} 条涉及受控环境，{counts['external']} 条涉及外部条件。")


def check(root, document, inspect_plan=None, case_ids=None, index=None):
    errors = []

    @lru_cache(maxsize=None)
    def read(path):
        item = (root / path).resolve()
        if not item.is_relative_to(root) or not item.is_file():
            raise ValueError("缺少仓库内文件 " + path)
        return item.read_text(encoding="utf-8")

    def compare(label, actual, expected):
        if actual != expected:
            errors.append(f"{label} 不一致，仓库 {actual!r}，清单 {expected!r}")

    draft = document.read_text(encoding="utf-8")
    delivery = read(DOC + "/delivery.md")
    audit = read(DOC + "/final-p0-p2-audit.md")
    design = read("docs-feature/taomni-agent-platform-design.md")
    detail = read("docs-feature/taomni-agent-platform-detailed-design.md")
    roots = re.findall(r"(?m)^\| TASK-(\d{2})\s", delivery)
    ac = re.findall(r"(?m)^\| AC-(\d{2})\s", delivery)
    compare("TASK 主项", roots, [f"{n:02}" for n in range(1, 27)])
    compare("AC", ac, [f"{n:02}" for n in range(1, 20)])
    tasks = [k + letter for k in roots for letter in SPLITS.get(k, [""])]
    task_rows = groups(draft, r"^\| TASK-\d")
    ac_rows = groups(draft, r"^\| AC-\d")
    domains = groups(draft, r"^\| D\d\d ")
    compare("任务子项", tasks, numbered(task_rows, "TASK-"))
    compare("AC 条目", ac, numbered(ac_rows, "AC-"))
    compare("P0–P2 TASK 对应", re.findall(r"(?m)^\| (\d\d[a-z]?) · ", audit),
            [t for t in tasks if t[:2] != "24"])
    compare("P0–P2 AC 对应", re.findall(r"(?m)^\| (\d\d) \|", audit.split("## 2 · AC-", 1)[1].split("## 3 ", 1)[0]),
            [x for x in ac if x != "16"])
    compare("设计业务域序号", numbered(domains, "D"), [f"{n:02}" for n in range(1, 20)])
    compare("设计业务域名", [r.split("|")[2].strip() for r in domains],
            [x.split("|")[1].strip() for x in design.split(
                "| 域 | 工具面（要点）", 1)[1].split("\n\n", 1)[0].splitlines()[2:]
             if x.startswith("| ")])
    if "DEC-06" not in detail or "operation_kind" not in detail:
        errors.append("详细设计插件边界已变，请复核")
    initial_domains = audit.split("## 3 ·", 1)[1].split("### 3.1", 1)[0]
    compare("终审域数与顺序", re.findall(r"(?m)^\| (\d+) [^|]+\|", initial_domains),
            [str(n) for n in range(1, 20)])
    expected_by_ac = {item: set() for item in ac}
    for row in groups(delivery, r"^\| TASK-\d\d "):
        task = numbered([row], "TASK-")[0][:2]
        mapping = row.split("|")[-2].strip()
        if task == "25" and mapping == "对应期全部 AC":
            targets = ac
        elif re.fullmatch(r"AC-\d\d(?:、\d\d)*", mapping):
            targets = mapping[3:].split("、")
        else:
            raise ValueError("请核实交付计划的 AC 对应 " + task)
        for target in targets:
            expected_by_ac[target].add(task)
    represented = set()
    for row in ac_rows:
        fields = row.split("|")
        keys = fields[2].strip().split()
        acceptance = fields[1].strip().removeprefix("AC-")
        compare("AC-" + acceptance + " 主任务范围", sorted(expected_by_ac.get(acceptance, set())),
                sorted({ref[:2] for ref in keys}))
        represented.update(keys)
        if not keys or len(set(keys)) != len(keys) or any(ref not in tasks for ref in keys):
            errors.append("AC 未指向叶子任务 " + fields[1])
    compare("AC 覆盖全部任务", sorted(represented), sorted(tasks))
    for row in task_rows + domains + ac_rows + groups(draft, r"^\| DB-"):
        if not CASE.search(row):
            errors.append("缺少代表用例 " + row.split("|")[1])
    for row in task_rows + domains:
        if not SYMBOL.search(row):
            errors.append("缺少定位符 " + row.split("|")[1])
    anchors = set(SYMBOL.findall(draft))
    for kind, key, path, symbol in sorted(anchors):
        code = read(ROOTS[key] + "/" + path)
        if not re.search(r'(?<!\w)' + re.escape(symbol) + r'(?!\w)', code):
            errors.append(f"符号定位失败 {key}/{path}#{symbol}")
        if kind in ("U", "H") and path.endswith(".rs"):
            found = re.search(r'\bfn\s+' + re.escape(symbol) + r'\s*\(', code)
            if not found or not re.search(r'#\[(?:(?:tokio|async_std)::)?test\b',
                                          code[max(0, found.start()-280):found.start()]):
                errors.append("测试声明需复核 " + symbol)
    summary = pending_summary(task_rows + ac_rows + domains)
    declared = re.findall(r"前 [0-9]+ 条中有 [^。\n]+条涉及外部条件。", draft)
    if declared != [summary]:
        errors.append("待办统计需与逐项证据同步。应为 " + summary)
    expected = agent_catalog(read(ORCH + "/adapters.rs"))
    preset_rows = groups(draft, r"^\| P\d\d ")
    items = (["TASK-" + key for key in tasks] + ["AC-" + key for key in ac]
             + ["D" + key for key in numbered(domains, "D")])
    review = read(DOC + "/review-1531-1575.md")
    reviewed_items, reviewed = review_matrix(root, review, audit, items, errors)
    check_catalog(expected, preset_rows, audit, reviewed, compare, errors)
    db = re.findall(r'engine: "([\w_]+)"', read(ORCH + "/db_qualification.rs"))
    compare("引擎策略", sorted(db), sorted(numbered(groups(draft, r"^\| DB-"), "DB-")))
    actions = scope_actions(read)
    compare("Worker 独立动作", sorted(actions), sorted(re.findall(r'w`([\w.]+)`', "\n".join(domains))))
    by_domain = domain_index(domains, draft)
    scope_source = read(ORCH + "/plan_permissions.rs")
    optional = scope_source.split("fn approve_requested_scope", 1)[0]
    narrow = scope_source.split("fn narrow_plan_scope", 1)[1].split("fn pending_gemini", 1)[0]
    for action in actions:
        if f'"{action}"' not in optional:
            errors.append("计划缺少可选权限 " + action)
        if f'"{action}"' not in narrow:
            errors.append("收窄计划时需复核动作 " + action)
    cases = delivery_cases(root, read, errors)
    policy = Counter(re.findall(r"(?m)^\s*-\s+(TC-[A-Za-z0-9-]+)\s*$",
                                read(QA + "/ci/policy.yaml").split("\ncases:\n", 1)[1]))
    dependencies = Counter(re.findall(r"(?m)^(TC-[A-Za-z0-9-]+):", read(QA + "/ci/dependencies.yaml")))
    mapped = plan_crosswalk(read(DOC + "/acceptance-plan-map.md"), delivery, ac_rows, cases, errors)
    if (any(key.startswith("TC-ORCH-") for key in policy.keys() | dependencies.keys())
            or any((root / QA / "cases").glob("TC-ORCH-*.testcase.yaml"))):
        errors.append("原计划编号已出现实际登记，请先复核历史映射")
    if inspect_plan is not None:
        selected = [row for row in mapped if row.split()[1] == inspect_plan]
        if not selected:
            errors.append("未找到原计划 " + inspect_plan)
        elif not errors:
            print("原计划仅供对照，列出的登记用例不能代替整项验收。")
            print(*selected, sep="\n")
    unparsed = re.findall(r'\bTC-(?:AGENT|MOBILE)-[A-Z0-9-]+', CASE.sub('', draft))
    if unparsed:
        errors.append("用例引用应注明对应模式 " + ", ".join(sorted(set(unparsed))))
    refs = set(CASE.findall(draft))
    for key, mode in sorted(refs):
        compare(key + " 模式", cases.get(key), mode)
    active = {k for k in cases if k.startswith("TC-AGENT-")}
    selected = active.union(COMPANION_CASES, (key for key, _ in refs))
    registered = {k for k in policy.keys() | dependencies.keys() if k.startswith("TC-AGENT-")}
    for key in sorted(selected | registered):
        if key not in cases or policy[key] != 1 or dependencies[key] != 1:
            errors.append("实际用例缺失或登记不唯一 " + key)
    if index is not None and not errors:
        index.extend(review_index(review, draft, reviewed_items + reviewed,
                                  task_rows + ac_rows + domains + preset_rows, expected, read, by_domain))
    if case_ids is not None and not errors:
        case_ids.extend(sorted(selected))
    print(summary)
    print(f"声明范围：{len(roots)} 主项、{len(tasks)} 子项、{len(ac)} AC、{len(domains)} 域、"
          f"{len(db)} 引擎策略、{len(actions)} 独立动作、{len(expected)} 预设")
    print(f"锚点 {len(anchors)}，引用用例 {len(refs)}，Agent 用例 {len(active)}，"
          f"模式 {sorted(Counter(cases[k] for k in active).items())}")
    print("只检查声明、路径和文本，不运行应用或测试，不推断权限、线上可用性或托管通过。")
    for message in errors:
        print(message, file=sys.stderr)
    return int(bool(errors))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[1])
    parser.add_argument("--document", type=Path, default=Path(__file__).resolve().parents[1] /
                        DOC / "runtime-evidence-audit.md")
    output = parser.add_mutually_exclusive_group()
    output.add_argument("--case-ids", action="store_true", help="校验后仅向标准输出写入逗号分隔的交付用例 ID")
    output.add_argument("--inspect-plan", metavar="TC-ORCH-NNN", help="查看原计划的已登记入口和独立验证范围")
    output.add_argument("--review-index", action="store_true", help="校验后导出任务、AC、业务域和预设的 JSON 索引")
    args = parser.parse_args()
    try:
        if not args.case_ids and not args.review_index:
            return check(args.root.resolve(), args.document, args.inspect_plan)
        selected = []
        with contextlib.redirect_stdout(sys.stderr):
            if args.review_index:
                status = check(args.root.resolve(), args.document, index=selected)
            else:
                status = check(args.root.resolve(), args.document, case_ids=selected)
        if not status:
            print(json.dumps(selected, ensure_ascii=False, indent=2) if args.review_index else ",".join(selected))
        return status
    except (OSError, ValueError, IndexError, KeyError) as error:
        print("请复核目录或声明格式变化", error, file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
