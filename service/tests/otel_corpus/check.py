#!/usr/bin/env python3
"""Assertions over the captured OTLP corpus.

Every check states a fact we measured about what the producers send — the
content that is there, the content that is not, and which switch decides.
They are the facts our own model has to respect: what can be joined with
what, what can be trusted, and what is simply missing.

Usage:
    check.py --corpus DIR --normalized DIR
"""

import argparse
import glob
import gzip
import json
import os
import sys


def read_rows(path):
    if path.endswith(".gz"):
        with gzip.open(path, "rt") as f:
            return [json.loads(l) for l in f if l.strip()]
    with open(path) as f:
        return [json.loads(l) for l in f if l.strip()]


def load_scenarios():
    """Read the prompts and files from capture.py so the two cannot drift."""
    here = os.path.dirname(os.path.abspath(__file__))
    src = open(os.path.join(here, "capture.py")).read()
    ns = {}
    start = src.index("SCENARIOS = {")
    end = src.index("\ndef build_lab", start)
    exec(src[start:end], ns)
    return ns["SCENARIOS"]


def read_bytes(path):
    with open(path, "rb") as f:
        return f.read()


def source_files(*dests):
    out = []
    for dest in dests:
        src = os.path.join(dest, "source")
        if not os.path.isdir(src):
            continue
        for dirpath, _, files in os.walk(src):
            for fn in files:
                out.append(os.path.join(dirpath, fn))
    return out


def build_haystack(dest, rows, opaque):
    """Everything the payload contained, as bytes.

    With the raw .bin files we use them; otherwise we rebuild it from the
    normalized rows and the printable strings of the opaque (protobuf)
    payloads, so the corpus can be checked without the binaries.
    """
    bins = sorted(glob.glob(os.path.join(dest, "*.bin")))
    if bins:
        return b"".join(read_bytes(p) for p in bins)
    parts = []
    for r in rows:
        for v in (r.get("attrs") or {}).values():
            parts.append(json.dumps(v, ensure_ascii=False))
        if r.get("body"):
            parts.append(r["body"])
    for o in opaque:
        parts.extend(o.get("strings", []))
    return "\n".join(parts).encode("utf-8")


def session_id(rows):
    for r in rows:
        a = r.get("attrs") or {}
        if a.get("session.id"):
            return a["session.id"]
        if a.get("conversation.id"):
            return a["conversation.id"]
    return None


def matched_source(srcs, sid):
    """The transcript this payload came from — not any other run's."""
    if not sid:
        return None
    for s in srcs:
        base = os.path.basename(s).replace(".jsonl", "")
        if base == sid or sid in base:
            return s
    return None


def tool_results_in(path, facts=None):
    """(executed, blocked) tool results in a transcript.

    The corpus ships the extracted facts, so the transcripts themselves do
    not have to be committed.
    """
    if facts and facts.get("session_id"):
        return facts.get("tool_results", 0), facts.get("blocked_results", 0)
    if not path or not path.endswith(".jsonl"):
        return 0, 0
    n = blocked = 0
    try:
        for line in open(path, errors="ignore"):
            try:
                d = json.loads(line)
            except Exception:
                continue
            msg = d.get("message") or {}
            for c in (msg.get("content") or []):
                if isinstance(c, dict) and c.get("type") == "tool_result":
                    n += 1
                    t = json.dumps(c.get("content"), ensure_ascii=False)
                    if "requires approval" in t or "rejected" in t:
                        blocked += 1
            s = json.dumps(d, ensure_ascii=False)
            if '"function_call_output"' in s or '"custom_tool_call_output"' in s:
                n += 1
    except Exception:
        pass
    return n, blocked


def rows_of(rows, event):
    return [r for r in rows if r["event"] == event]


def has_content(rows, key_contains):
    """Any attribute whose name contains key_contains and whose value is
    longer than a token — i.e. actual content, not an id or a size."""
    for r in rows:
        for k, v in (r.get("attrs") or {}).items():
            if key_contains in k and isinstance(v, str) and len(v) > 12:
                return True
    return False


def check_claude(rows, raw, redacted, spec, srcs, facts):
    out = []
    def ck(name, ok, detail=""):
        out.append((name, bool(ok), detail))

    logs = rows_of(rows, "user_prompt")
    api = rows_of(rows, "api_request")
    sysp = rows_of(rows, "system_prompt")
    tool = rows_of(rows, "tool")
    tres = rows_of(rows, "tool_result")
    tdec = rows_of(rows, "tool_decision")
    llm = rows_of(rows, "claude_code.llm_request")
    inter = rows_of(rows, "claude_code.interaction")

    ck("有 user_prompt 事件", bool(logs), "%d" % len(logs))
    ck("有 api_request 事件（带 token 与成本）", bool(api), "%d" % len(api))
    if api:
        a = api[0]["attrs"]
        ck("api_request 带 token 与 cost_usd 与 duration_ms",
           all(k in a for k in ("input_tokens", "output_tokens", "cost_usd", "duration_ms")),
           str(sorted(a.keys()))[:120])
    ck("有 tool 事件（工具定义）", bool(tool), "%d" % len(tool))
    ck("turn 树：interaction → llm_request",
       bool(inter) and bool(llm) and any(
           l.get("parent_span_id") == i.get("span_id") for l in llm for i in inter),
       "interaction=%d llm=%d" % (len(inter), len(llm)))

    # the tool_result event only appears for calls that actually ran; a
    # blocked call shows up in the transcript but not here
    src = matched_source(srcs, session_id(rows))
    n_res, n_blocked = tool_results_in(src, facts)
    ck("tool_result 事件数 = 转录里跑通的结果数（子代理会多几个）",
       len(tres) >= (n_res - n_blocked) and (len(tres) == 0) == (n_res - n_blocked == 0),
       "events=%d transcript=%d blocked=%d" % (len(tres), n_res, n_blocked))
    if tres:
        a = tres[0]["attrs"]
        ck("tool_result 事件只有大小与结果标记，没有内容",
           "tool_result_size_bytes" in a and "tool_input_size_bytes" in a
           and not has_content(tres, "output"),
           str(sorted(a.keys()))[:140])
    ck("工具决定事件与跑通的调用数一致", len(tdec) >= len(tres),
       "decision=%d result=%d" % (len(tdec), len(tres)))

    # the switch decides whether content leaves the process
    if redacted:
        ck("关掉开关后：prompt 原文不在载荷里",
           spec["prompt"][:12].encode("utf-8") not in raw)
        ck("关掉开关后：system_prompt 事件整个消失", not sysp, "%d 条" % len(sysp))
        ck("关掉开关后：模型输出不在载荷里", not has_content(llm, "response.model_output"))
        ck("关掉开关后：新上下文不在载荷里", not has_content(llm, "new_context"))
        ck("关掉开关后：用量与树仍在",
           bool(api) and bool(inter) and bool(tres))
    else:
        ck("开着开关：prompt 原文在载荷里",
           spec["prompt"][:12].encode("utf-8") in raw)
        ck("有 system_prompt 事件（带 hash 与长度）",
           bool(sysp) and "system_prompt_hash" in sysp[0]["attrs"],
           (sysp[0]["attrs"].get("system_prompt_hash") if sysp else ""))
        ck("开着开关：系统提示原文在载荷里", has_content(sysp, "system_prompt"))
        ck("开着开关：模型输出在载荷里（response.model_output）",
           any((r.get("attrs") or {}).get("response.model_output") for r in llm))
        ck("开着开关：工具结果在新上下文里（new_context）",
           has_content(llm, "new_context"))
    return out


def check_plain_claude(rows, opaque, raw, spec):
    """Claude Code on its default telemetry path.

    That path sends protobuf, so the checks work on the printable strings
    of the payload: which events are in it, and which are not.
    """
    out = []
    def ck(name, ok, detail=""):
        out.append((name, bool(ok), detail))
    text = "\n".join(s for o in opaque for s in o.get("strings", []))
    ck("默认路径：有 user_prompt 事件", "claude_code.user_prompt" in text)
    ck("默认路径：有 api_request 事件", "claude_code.api_request" in text)
    ck("默认路径：有 tool_decision 与 tool_result 事件（只有大小）",
       "claude_code.tool_decision" in text and "claude_code.tool_result" in text
       and "tool_result_size_bytes" in text and "tool_input_size_bytes" in text)
    ck("默认路径：没有工具定义事件（没有 tool_hash）", "tool_hash" not in text)
    ck("默认路径：没有 system_prompt 事件", "claude_code.system_prompt" not in text)
    ck("默认路径：没有 turn 树",
       "claude_code.interaction" not in text and "claude_code.llm_request" not in text)
    ck("默认路径：prompt 原文在载荷里（开关开着）",
       spec["prompt"][:12].encode("utf-8") in raw)
    ck("默认路径：工具结果内容不在载荷里",
       not [f for f in spec["files"].values()
            if f.strip().splitlines()[0][:12].encode("utf-8") in raw])
    ck("默认路径：只有日志与指标，没有 trace",
       not [r for r in rows if r["signal"] == "trace"])
    return out


def check_codex(rows, raw, redacted, spec, srcs, facts):
    out = []
    def ck(name, ok, detail=""):
        out.append((name, bool(ok), detail))

    api = rows_of(rows, "codex.api_request")
    tres = rows_of(rows, "codex.tool_result")
    tdec = rows_of(rows, "codex.tool_decision")
    up = rows_of(rows, "codex.user_prompt")
    sse = rows_of(rows, "codex.sse_event")
    spans = [r for r in rows if r["signal"] == "trace"]

    ck("有 api_request 事件", bool(api), "%d" % len(api))
    src = matched_source(srcs, session_id(rows))
    n_res, _ = tool_results_in(src, facts)
    ck("tool_result 事件数 = 转录里跑通的结果数",
       len(tres) >= n_res and (len(tres) == 0) == (n_res == 0),
       "events=%d transcript=%d" % (len(tres), n_res))
    if tres:
        a = tres[0]["attrs"]
        ck("tool_result 带 arguments 与 output（内容在）",
           "arguments" in a and "output" in a and has_content(tres, "output"),
           str(sorted(a.keys()))[:140])
        ck("tool_result 带 call_id 与 success 与 duration_ms",
           all(k in a for k in ("call_id", "success", "duration_ms")),
           str(sorted(a.keys()))[:140])
    # codex emits a decision per call it approves, but a sub-agent's results
    # arrive without one, so decisions can be fewer than results
    ck("工具决定事件数不超过结果数", len(tdec) <= len(tres),
       "decision=%d result=%d" % (len(tdec), len(tres)))
    ck("span 有父子关系（树存在）",
       any(r.get("parent_span_id") for r in spans), "%d 个 span" % len(spans))

    if up:
        p = up[0]["attrs"].get("prompt")
        if redacted:
            ck("关掉开关后：prompt 是 [REDACTED] 但长度还在",
               p == "[REDACTED]" and up[0]["attrs"].get("prompt_length"),
               str(p)[:60])
        else:
            ck("开着开关：prompt 原文在载荷里",
               spec["prompt"][:12].encode("utf-8") in raw)

    completed = [r for r in sse if r["attrs"].get("event.kind") == "response.completed"]
    withtok = [r for r in completed if r["attrs"].get("input_token_count") is not None]
    ck("response.completed 带 token（至少一条）", bool(withtok),
       "%d/%d" % (len(withtok), len(completed)))
    ck("有 turn_ttft 事件（首 token 时间）", bool(rows_of(rows, "codex.turn_ttft")))
    return out


def check_opencode(rows, raw, redacted, spec, srcs, facts):
    out = []
    def ck(name, ok, detail=""):
        out.append((name, bool(ok), detail))
    traces = [r for r in rows if r["signal"] == "trace"]
    ck("只有应用日志，没有 span", not traces, "%d 个 span" % len(traces))
    ck("没有 gen_ai 属性",
       not [r for r in rows if any(k.startswith("gen_ai.") for k in (r.get("attrs") or {}))])
    ck("prompt 原文不在载荷里", spec["prompt"][:12].encode("utf-8") not in raw)
    ck("没有工具结果内容",
       not [r for r in rows if has_content([r], "output")])
    return out


def run_checks(scenario, rows, opaque, spec, srcs, raw, facts):
    agent, _, label = scenario.partition("__")
    redacted = label.endswith("_redacted")
    if agent == "claude":
        if label.endswith("_plain"):
            return check_plain_claude(rows, opaque, raw, spec)
        return check_claude(rows, raw, redacted, spec, srcs, facts)
    if agent == "codex":
        return check_codex(rows, raw, redacted, spec, srcs, facts)
    if agent == "opencode":
        return check_opencode(rows, raw, redacted, spec, srcs, facts)
    return [("没有这个 agent 的检查", False, agent)]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--corpus", required=True)
    ap.add_argument("--normalized", required=True)
    ap.add_argument("--json", action="store_true")
    args = ap.parse_args()

    specs = load_scenarios()
    report = []
    failures = 0
    paths = sorted(glob.glob(os.path.join(args.normalized, "*.jsonl")) +
                   glob.glob(os.path.join(args.normalized, "*.jsonl.gz")))
    for path in paths:
        scenario = os.path.basename(path).split(".")[0]
        rows = read_rows(path)
        opaque_path = os.path.join(args.normalized, scenario + ".opaque.json")
        opaque = json.load(open(opaque_path)) if os.path.exists(opaque_path) else []
        label = scenario.split("__")[1]
        base = label
        for suffix in ("_redacted", "_plain"):
            if base.endswith(suffix):
                base = base[:-len(suffix)]
        spec = specs.get(base, {"prompt": "", "files": {}})
        dest = os.path.join(args.corpus, scenario)
        norm_dest = os.path.join(args.normalized, scenario)
        srcs = source_files(dest, norm_dest)
        raw = build_haystack(dest, rows, opaque)
        facts_path = os.path.join(args.normalized, scenario + ".source.json")
        facts = json.load(open(facts_path)) if os.path.exists(facts_path) else None
        for name, ok, detail in run_checks(scenario, rows, opaque, spec, srcs, raw, facts):
            report.append({"scenario": scenario, "check": name, "ok": ok, "detail": detail})
            if not ok:
                failures += 1

    if args.json:
        json.dump(report, sys.stdout, indent=1, ensure_ascii=False)
        print()
    else:
        last = None
        for r in report:
            if r["scenario"] != last:
                print("\n== %s" % r["scenario"])
                last = r["scenario"]
            print("   %s  %s  %s" % ("PASS" if r["ok"] else "FAIL", r["check"], r["detail"]))
    print("\n%d checks, %d failed" % (len(report), failures))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
