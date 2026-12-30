#!/usr/bin/env python3
"""Capture the OTLP payloads the four agents really send.

Every agent is run once per scenario with telemetry pointed at a local
receiver, so the corpus holds what the producers actually emit — not what
their binaries mention.

Usage:
    capture.py --out DIR [--agents claude,codex,opencode] [--scenarios qa,read_file]
    capture.py --out DIR --list
"""

import argparse
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import threading
import time
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
LAB = "/tmp/otel-lab"
PORT = 4318

# ---------------------------------------------------------------- scenarios
# Each scenario is a prompt plus the files it needs. The shapes matter more
# than the wording: a turn with several tool calls, a call that fails, a
# result too big to read, a sub-agent.
SCENARIOS = {
    "qa": {
        "prompt": "回答这个问题，只回数字：2+2 等于几？",
        "files": {},
    },
    "read_file": {
        "prompt": "读 /tmp/otel-lab/note.txt，用一句话告诉我里面写了什么。",
        "files": {"note.txt": "这是一份测试用的小文件。\n第二行。\n"},
    },
    "fail_cmd": {
        "prompt": "运行这条命令并把输出告诉我：this_command_does_not_exist_xyz --version",
        "files": {},
    },
    "multi_step": {
        "prompt": "分别读 /tmp/otel-lab/a.txt 和 /tmp/otel-lab/b.txt，然后告诉我两个文件里的内容各是什么。",
        "files": {"a.txt": "A 文件的内容。\n", "b.txt": "B 文件的内容。\n"},
    },
    "big_output": {
        "prompt": "读 /tmp/otel-lab/big.txt，然后只告诉我它的第一行。",
        "files": {"big.txt": "".join("第 %d 行：%s\n" % (i, "x" * 60) for i in range(1, 1200))},
    },
    "subagent": {
        "prompt": "用 Agent 工具派一个子代理去读 /tmp/otel-lab/note.txt，然后告诉我它读到了什么。",
        "files": {"note.txt": "子代理应当读到这个文件。\n"},
    },
}


def build_lab():
    shutil.rmtree(LAB, ignore_errors=True)
    os.makedirs(LAB, exist_ok=True)
    for name, spec in SCENARIOS.items():
        for fname, content in spec["files"].items():
            with open(os.path.join(LAB, fname), "w") as f:
                f.write(content)


# ---------------------------------------------------------------- receiver
class Receiver(threading.Thread):
    """Accepts OTLP HTTP posts and writes each body to disk."""

    def __init__(self, outdir):
        super().__init__(daemon=True)
        self.outdir = outdir
        self.sock = socket.socket()
        self.sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.sock.bind(("127.0.0.1", PORT))
        self.sock.listen(64)
        self.count = 0
        self.paths = []

    def run(self):
        while True:
            try:
                conn, _ = self.sock.accept()
            except OSError:
                return
            threading.Thread(target=self._handle, args=(conn,), daemon=True).start()

    def _handle(self, conn):
        try:
            conn.settimeout(30)
            buf = b""
            while b"\r\n\r\n" not in buf:
                d = conn.recv(65536)
                if not d:
                    return
                buf += d
            head, rest = buf.split(b"\r\n\r\n", 1)
            lines = head.decode("latin1").split("\r\n")
            hdr = {}
            for line in lines[1:]:
                if ":" in line:
                    k, v = line.split(":", 1)
                    hdr[k.strip().lower()] = v.strip()
            if "chunked" in hdr.get("transfer-encoding", ""):
                body = rest
                while True:
                    while b"\r\n" not in body:
                        d = conn.recv(65536)
                        if not d:
                            break
                        body += d
                    size_line, body = body.split(b"\r\n", 1)
                    size = int(size_line.split(b";")[0], 16)
                    if size == 0:
                        break
                    while len(body) < size + 2:
                        body += conn.recv(65536)
                    body = body[size + 2:]
            else:
                want = int(hdr.get("content-length", "0"))
                body = rest
                while len(body) < want:
                    d = conn.recv(65536)
                    if not d:
                        break
                    body += d
                body = body[:want]
            self.count += 1
            path = lines[0].split()[1] if len(lines[0].split()) > 1 else "/"
            tag = re.sub(r"[^a-z0-9]+", "_", path.lower()).strip("_") or "root"
            self.paths.append(path)
            base = os.path.join(self.outdir, "%03d_%s" % (self.count, tag))
            with open(base + ".bin", "wb") as f:
                f.write(body)
            with open(base + ".head", "wb") as f:
                f.write(head)
            conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}")
        except Exception:
            pass
        finally:
            try:
                conn.close()
            except Exception:
                pass


# ---------------------------------------------------------------- runners
def env_common():
    env = dict(os.environ)
    # This machine has a system HTTP proxy on 127.0.0.1:2023 whose exception
    # list does not cover 127.0.0.1. codex's reqwest honours it, so without
    # this the request never reaches the receiver.
    env["NO_PROXY"] = "127.0.0.1,localhost"
    env["no_proxy"] = "127.0.0.1,localhost"
    return env


def run_claude(prompt, env, outdir, redact=False, plain=False):
    e = env_common()
    e.update({
        "CLAUDE_CODE_ENABLE_TELEMETRY": "1",
        "OTEL_LOGS_EXPORTER": "otlp",
        "OTEL_METRICS_EXPORTER": "otlp",
        "OTEL_EXPORTER_OTLP_PROTOCOL": "http/protobuf",
        "OTEL_EXPORTER_OTLP_ENDPOINT": "http://127.0.0.1:%d" % PORT,
        # one switch decides whether any content leaves the process
        "OTEL_LOG_USER_PROMPTS": "0" if redact else "1",
    })
    if not plain:
        # the beta path emits JSON, and it is the only path that carries the
        # turn tree and the tool definitions — but it also takes over the
        # global logger provider, so the default exporter stops sending
        e.update({
            "ENABLE_BETA_TRACING_DETAILED": "1",
            "BETA_TRACING_ENDPOINT": "http://127.0.0.1:%d" % PORT,
        })
    p = subprocess.run(
        ["claude", "-p", prompt, "--model", "MiniMax-M3.1-Flash"],
        env=e, cwd=LAB, capture_output=True, text=True, timeout=300)
    return p.returncode, p.stdout[-2000:], p.stderr[-2000:]


def run_codex(prompt, env, outdir, redact=False):
    e = env_common()
    cfg = os.path.expanduser("~/.codex/config.toml")
    backup = cfg + ".otel-corpus.bak"
    shutil.copy(cfg, backup)
    try:
        with open(cfg, "a") as f:
            f.write(
                '\n[otel]\n'
                'exporter = { otlp-http = { endpoint = "http://127.0.0.1:%d", protocol = "json" } }\n'
                'metrics_exporter = { otlp-http = { endpoint = "http://127.0.0.1:%d", protocol = "json" } }\n'
                'trace_exporter = { otlp-http = { endpoint = "http://127.0.0.1:%d", protocol = "json" } }\n'
                'log_user_prompt = %s\n'
                'log_agent_responses = %s\n'
                'log_sse_deltas = %s\n' % (
                    PORT, PORT, PORT,
                    "false" if redact else "true",
                    "false" if redact else "true",
                    "false" if redact else "true"))
        p = subprocess.run(
            ["codex", "exec", "--approve-for-me", "--skip-git-repo-check", prompt],
            env=e, cwd=LAB, capture_output=True, text=True, timeout=300,
            stdin=subprocess.DEVNULL)
        return p.returncode, p.stdout[-2000:], p.stderr[-2000:]
    finally:
        shutil.move(backup, cfg)


def run_opencode(prompt, env, outdir, redact=False):
    e = env_common()
    e["OTEL_EXPORTER_OTLP_ENDPOINT"] = "http://127.0.0.1:%d" % PORT
    e["OTEL_SERVICE_NAME"] = "opencode"
    e["XDG_DATA_HOME"] = os.path.expanduser("~/.local/share")
    e["XDG_CONFIG_HOME"] = os.path.expanduser("~/.config")
    p = subprocess.run(
        ["opencode", "run", prompt],
        env=e, cwd=LAB, capture_output=True, text=True, timeout=300)
    return p.returncode, p.stdout[-2000:], p.stderr[-2000:]


RUNNERS = {"claude": run_claude, "codex": run_codex, "opencode": run_opencode}
# pi has no OTLP output at all (its own dist has no gen_ai/OTLP reference),
# so there is nothing to capture.


def snapshot_transcripts(dest, agent):
    """Copy the source the run produced, so the payloads can be checked
    against the transcript they came from."""
    os.makedirs(dest, exist_ok=True)
    n = 0
    if agent == "claude":
        base = os.path.expanduser("~/.claude/projects")
        for d in os.listdir(base) if os.path.isdir(base) else []:
            if "otel-lab" not in d:
                continue
            for fn in os.listdir(os.path.join(base, d)):
                src = os.path.join(base, d, fn)
                if os.path.isfile(src):
                    shutil.copy(src, os.path.join(dest, fn))
                    n += 1
    elif agent == "codex":
        base = os.path.expanduser("~/.codex/sessions")
        newest, newest_t = None, 0
        for dirpath, _, files in os.walk(base):
            for fn in files:
                if not fn.endswith(".jsonl"):
                    continue
                p = os.path.join(dirpath, fn)
                t = os.path.getmtime(p)
                if t > newest_t:
                    newest, newest_t = p, t
        if newest:
            shutil.copy(newest, os.path.join(dest, os.path.basename(newest)))
            n = 1
    elif agent == "opencode":
        db = os.path.expanduser("~/.local/share/opencode/opencode.db")
        if os.path.exists(db):
            shutil.copy(db, os.path.join(dest, "opencode.db"))
            n = 1
    return n


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--agents", default="claude,codex,opencode")
    ap.add_argument("--scenarios", default=",".join(SCENARIOS))
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--redact", action="store_true",
                    help="also run every scenario with the producers' content switches off")
    ap.add_argument("--plain", action="store_true",
                    help="also run Claude Code on its default telemetry path (no beta tracing)")
    args = ap.parse_args()

    if args.list:
        for k in SCENARIOS:
            print(k, "-", SCENARIOS[k]["prompt"][:60])
        return 0

    agents = [a for a in args.agents.split(",") if a]
    scenarios = [s for s in args.scenarios.split(",") if s]
    build_lab()
    os.makedirs(args.out, exist_ok=True)
    manifest = []
    # "redacted" is the same run with the producers' content switches off:
    # what a user gets who never opts in.
    modes = ["normal", "redacted"] if args.redact else ["normal"]
    if args.plain:
        modes.append("plain")

    for mode in modes:
        for scenario in scenarios:
            spec = SCENARIOS[scenario]
            for agent in agents:
                label = {"normal": scenario, "redacted": scenario + "_redacted",
                         "plain": scenario + "_plain"}[mode]
                dest = os.path.join(args.out, "%s__%s" % (agent, label))
                shutil.rmtree(dest, ignore_errors=True)
                os.makedirs(dest)
                rx = Receiver(dest)
                rx.start()
                time.sleep(0.4)
                try:
                    kwargs = {"redact": (mode == "redacted")}
                    if mode == "plain":
                        kwargs["plain"] = True
                    rc, out, err = RUNNERS[agent](spec["prompt"], os.environ, dest, **kwargs)
                finally:
                    time.sleep(3.0)  # let the batch processors flush
                    rx.sock.close()
                n_trans = snapshot_transcripts(os.path.join(dest, "source"), agent)
                manifest.append({
                    "agent": agent, "scenario": label, "mode": mode, "exit_code": rc,
                    "payloads": rx.count, "paths": rx.paths,
                    "stdout_tail": out, "stderr_tail": err,
                    "source_files": n_trans,
                })
                print("%s/%s [%s] -> %d payloads, %d source files"
                      % (agent, label, mode, rx.count, n_trans), flush=True)

    with open(os.path.join(args.out, "manifest.json"), "w") as f:
        json.dump(manifest, f, indent=2, ensure_ascii=False)
    print("manifest -> %s" % os.path.join(args.out, "manifest.json"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
