#!/usr/bin/env python3
"""只读比对 Agent 设计覆盖清单和仓库声明，不能替代执行或签收。"""

import argparse
from collections import Counter
from functools import lru_cache
from pathlib import Path
import re
import sys

DOC = "docs-feature/taomni-agent-platform"
ORCH = "src-tauri/src/orchestration"
WORKER = ORCH + "/worker_sessions"
QA = "qa-ui-auto-tests"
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
    r'\(\s*"([^"]+)",\s*"[^"]+",\s*"(tier\d)",\s*"([^"]+)",'
    r'\s*CapabilityLevel::(\w+),?\s*\)'
)
SYMBOL = re.compile(r'([UH]?)`([A-Z])/([\w./-]+)#([\w.-]+)`')
CASE = re.compile(r'\b(TC-(?:AGENT|MOBILE)-[A-Z0-9-]+)\((B|N|BN)\)')


def groups(text, pattern):
    return [line for line in text.splitlines() if re.match(pattern, line)]


def numbered(rows, prefix):
    return [row.split("|")[1].strip().removeprefix(prefix) for row in rows]


def agent_catalog(source):
    catalog = source.split("pub fn agent_catalog()", 1)[1].split("let extended:", 1)
    entries = []
    for key, tier, transport, support in PRESET.findall(catalog[0]):
        boundary = "local_inspection" if transport == "builtin" else (
            "managed_prerequisites" if support == "Supported" else "not_dispatchable"
        )
        entries.append((key, tier, transport, support.lower(), boundary))
    for key in re.findall(r'\("([\w-]+)",\s*"[^"]+"\)', catalog[1].split("];", 1)[0]):
        entries.append((key, "tier3", "pty", "unverified", "not_dispatchable"))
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
    case_id = re.findall(r'(?m)^id:[ \t]*([A-Z0-9-]+)[ \t]*$', clean)
    modes = re.findall(r'(?m)^modes:([\s\S]*?)(?=^[\w_]+:|\Z)', clean)
    if len(case_id) != 1 or len(modes) != 1:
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


def check(root, document):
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
    expected = agent_catalog(read(ORCH + "/adapters.rs"))
    preset_rows = groups(draft, r"^\| P\d\d ")
    compare("预设数", len(expected), 42)
    compare("预设序号", numbered(preset_rows, "P"), [f"{n:02}" for n in range(1, 43)])
    compare("预设身份、级别与边界", expected,
            [tuple(x.strip() for x in row.split("|")[2:7]) for row in preset_rows])
    audit_catalog = re.findall(
        r"(?m)^\| \d+ \| ([\w-]+) \| (stream_json|json_rpc|acp_v[12]|builtin|pty) \|", audit
    )
    compare("审计预设身份与传输", audit_catalog, [(x[0], x[2]) for x in expected])
    db = re.findall(r'engine: "([\w_]+)"', read(ORCH + "/db_qualification.rs"))
    compare("引擎策略", sorted(db), sorted(numbered(groups(draft, r"^\| DB-"), "DB-")))
    actions = scope_actions(read)
    compare("Worker 独立动作", sorted(actions), sorted(re.findall(r'w`([\w.]+)`', "\n".join(domains))))
    scope_source = read(ORCH + "/plan_permissions.rs")
    optional = scope_source.split("fn approve_requested_scope", 1)[0]
    narrow = scope_source.split("fn narrow_plan_scope", 1)[1].split("fn pending_gemini", 1)[0]
    for action in actions:
        if f'"{action}"' not in optional:
            errors.append("计划缺少可选权限 " + action)
        if f'"{action}"' not in narrow:
            errors.append("收窄计划时需复核动作 " + action)
    cases = {}
    for pattern in ("TC-AGENT-*", "TC-MOBILE-*"):
        for path in sorted((root / QA / "cases").glob(pattern + ".testcase.yaml")):
            key, mode = case_header(path.read_text(encoding="utf-8"))
            if key in cases or not path.name.startswith(key + "-"):
                errors.append("用例重名或文件名错配 " + key)
            cases[key] = mode
    policy = set(re.findall(r"(?m)^\s*-\s+(TC-[A-Z0-9-]+)\s*$", read(QA + "/ci/policy.yaml")))
    dependencies = set(re.findall(r"(?m)^(TC-[A-Z0-9-]+):", read(QA + "/ci/dependencies.yaml")))
    unparsed = re.findall(r'\bTC-(?:AGENT|MOBILE)-[A-Z0-9-]+', CASE.sub('', draft))
    if unparsed:
        errors.append("用例引用应注明对应模式 " + ", ".join(sorted(set(unparsed))))
    refs = set(CASE.findall(draft))
    for key, mode in sorted(refs):
        compare(key + " 模式", cases.get(key), mode)
    active = {k for k in cases if k.startswith("TC-AGENT-")}
    for key in sorted(active.union(k for k, _ in refs)):
        if key not in policy or key not in dependencies:
            errors.append("实际用例缺少登记 " + key)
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
    args = parser.parse_args()
    try:
        return check(args.root.resolve(), args.document)
    except (OSError, ValueError, IndexError, KeyError) as error:
        print("请复核目录或声明格式变化", error, file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
