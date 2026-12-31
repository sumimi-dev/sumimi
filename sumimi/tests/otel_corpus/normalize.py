#!/usr/bin/env python3
"""Turn captured OTLP payloads into one flat event stream per scenario.

The point is a shape our own model can be tested against: one row per
event, with the identity fields pulled out and the rest kept as
attributes. Payloads that are not JSON (Claude Code's default exporter
sends protobuf) are kept as bytes and marked opaque — they are still
usable for the assertions that only need to know what is *not* in them.

Usage:
    normalize.py --corpus DIR --out DIR
"""

import argparse
import glob
import json
import os
import re
import sys

OPTS = {
    "intValue": int,
    "doubleValue": float,
    "boolValue": bool,
}


def value(v):
    if "stringValue" in v:
        return v["stringValue"]
    if "intValue" in v:
        return int(v["intValue"])
    if "doubleValue" in v:
        return float(v["doubleValue"])
    if "boolValue" in v:
        return bool(v["boolValue"])
    if "arrayValue" in v:
        return [value(x) for x in v["arrayValue"].get("values", [])]
    if "kvlistValue" in v:
        return {x["key"]: value(x["value"]) for x in v["kvlistValue"].get("values", [])}
    if "bytesValue" in v:
        return "<bytes %d>" % len(v["bytesValue"])
    return None


def attrs(items):
    return {a["key"]: value(a["value"]) for a in items or []}


def nano_to_iso(ns):
    if not ns:
        return None
    import datetime
    return datetime.datetime.utcfromtimestamp(int(ns) / 1e9).isoformat() + "Z"


def rows_from_payload(payload, source_file):
    """One row per log record / span / metric data point."""
    rows = []
    for r in payload.get("resourceLogs", []):
        res = attrs(r.get("resource", {}).get("attributes", []))
        for s in r.get("scopeLogs", []):
            scope = (s.get("scope") or {}).get("name")
            for rec in s.get("logRecords", []):
                a = attrs(rec.get("attributes", []))
                rows.append({
                    "signal": "log",
                    "source": source_file,
                    "scope": scope,
                    "event": a.get("event.name") or (rec.get("body") or {}).get("stringValue"),
                    "ts": nano_to_iso(rec.get("timeUnixNano") or rec.get("observedTimeUnixNano")),
                    "ts_event": a.get("event.timestamp"),
                    "trace_id": rec.get("traceId"),
                    "span_id": rec.get("spanId"),
                    "severity": rec.get("severityText"),
                    "body": (rec.get("body") or {}).get("stringValue"),
                    "resource": res,
                    "attrs": a,
                })
    for r in payload.get("resourceSpans", []):
        res = attrs(r.get("resource", {}).get("attributes", []))
        for s in r.get("scopeSpans", []):
            scope = (s.get("scope") or {}).get("name")
            for sp in s.get("spans", []):
                a = attrs(sp.get("attributes", []))
                rows.append({
                    "signal": "trace",
                    "source": source_file,
                    "scope": scope,
                    "event": sp.get("name"),
                    "ts": nano_to_iso(sp.get("startTimeUnixNano")),
                    "ts_end": nano_to_iso(sp.get("endTimeUnixNano")),
                    "trace_id": sp.get("traceId"),
                    "span_id": sp.get("spanId"),
                    "parent_span_id": sp.get("parentSpanId"),
                    "resource": res,
                    "attrs": a,
                })
    for r in payload.get("resourceMetrics", []):
        res = attrs(r.get("resource", {}).get("attributes", []))
        for s in r.get("scopeMetrics", []):
            scope = (s.get("scope") or {}).get("name")
            for m in s.get("metrics", []):
                rows.append({
                    "signal": "metric",
                    "source": source_file,
                    "scope": scope,
                    "event": m.get("name"),
                    "attrs": attrs(m.get("attributes", [])),
                    "resource": res,
                    "data_points": [
                        {"ts": nano_to_iso(p.get("timeUnixNano")),
                         "value": value(p.get("value", {})),
                         "attrs": attrs(p.get("attributes", []))}
                        for p in m.get("dataPoints", [])
                    ],
                })
    return rows


def opaque_payload(path):
    """A payload we cannot parse (protobuf). Keep the bytes so the checks
    that ask 'what is NOT in there' still work.

    The printable runs are not enough on their own: a protobuf payload
    holds UTF-8 text, and an ASCII scan drops anything that is not ASCII.
    So the whole blob, decoded, goes in as well.
    """
    with open(path, "rb") as f:
        blob = f.read()
    strings = [s.decode("latin1") for s in re.findall(rb"[ -~]{4,}", blob)]
    strings.append(blob.decode("utf-8", errors="ignore"))
    return {
        "signal": "opaque",
        "source": os.path.basename(path),
        "bytes": len(blob),
        "strings": strings,
    }


def normalize_dir(dest):
    rows = []
    opaques = []
    for path in sorted(glob.glob(os.path.join(dest, "*.bin"))):
        with open(path, "rb") as f:
            blob = f.read()
        try:
            payload = json.loads(blob.decode("utf-8"))
        except Exception:
            opaques.append(opaque_payload(path))
            continue
        rows.extend(rows_from_payload(payload, os.path.basename(path)))
    return rows, opaques


def source_facts(dest, sid):
    """The facts we need from the transcript this run produced.

    Kept separately so the corpus can be checked without shipping the
    transcripts themselves. Only the transcript that matches the session
    the payload is about counts — the snapshot holds earlier runs too.
    """
    facts = {"session_id": sid, "prompt_ids": [], "tool_results": 0,
             "blocked_results": 0, "replies": 0}
    src = os.path.join(dest, "source")
    if not os.path.isdir(src):
        return facts
    for dirpath, _, files in os.walk(src):
        for fn in files:
            if not fn.endswith(".jsonl"):
                continue
            path = os.path.join(dirpath, fn)
            if sid and sid not in fn:
                continue
            try:
                for line in open(path, errors="ignore"):
                    try:
                        d = json.loads(line)
                    except Exception:
                        continue
                    facts["tool_results"] += line.count('"function_call_output"')
                    pid = d.get("promptId")
                    if pid and pid not in facts["prompt_ids"]:
                        facts["prompt_ids"].append(pid)
                    msg = d.get("message") or {}
                    content = msg.get("content")
                    if not isinstance(content, list):
                        continue
                    for c in content:
                        if not isinstance(c, dict):
                            continue
                        if c.get("type") == "tool_result":
                            facts["tool_results"] += 1
                            t = json.dumps(c.get("content"), ensure_ascii=False)
                            if "requires approval" in t or "rejected" in t:
                                facts["blocked_results"] += 1
                        if c.get("type") == "text" and c.get("text"):
                            facts["replies"] += 1
            except Exception:
                continue
    return facts


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--corpus", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--gzip", action="store_true", help="write .jsonl.gz (for committing)")
    args = ap.parse_args()
    os.makedirs(args.out, exist_ok=True)
    summary = []
    for dest in sorted(glob.glob(os.path.join(args.corpus, "*__*"))):
        if not os.path.isdir(dest):
            continue
        name = os.path.basename(dest)
        rows, opaques = normalize_dir(dest)
        if args.gzip:
            import gzip
            with gzip.open(os.path.join(args.out, name + ".jsonl.gz"), "wt") as f:
                for r in rows:
                    f.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")
        else:
            with open(os.path.join(args.out, name + ".jsonl"), "w") as f:
                for r in rows:
                    f.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")
        with open(os.path.join(args.out, name + ".opaque.json"), "w") as f:
            json.dump(opaques, f, indent=1, ensure_ascii=False)
        sid = None
        for r in rows:
            a = r.get("attrs") or {}
            sid = a.get("session.id") or a.get("conversation.id") or sid
        with open(os.path.join(args.out, name + ".source.json"), "w") as f:
            json.dump(source_facts(dest, sid), f, indent=1, ensure_ascii=False)
        summary.append({
            "scenario": name,
            "rows": len(rows),
            "logs": sum(1 for r in rows if r["signal"] == "log"),
            "traces": sum(1 for r in rows if r["signal"] == "trace"),
            "metrics": sum(1 for r in rows if r["signal"] == "metric"),
            "opaque": len(opaques),
            "events": sorted({r["event"] for r in rows if r["event"]}),
        })
    with open(os.path.join(args.out, "summary.json"), "w") as f:
        json.dump(summary, f, indent=2, ensure_ascii=False)
    for s in summary:
        print("%-24s rows=%-5d logs=%-4d traces=%-4d metrics=%-3d opaque=%d"
              % (s["scenario"], s["rows"], s["logs"], s["traces"], s["metrics"], s["opaque"]))
    return 0


if __name__ == "__main__":
    sys.exit(main())
