#!/usr/bin/env python3
"""**The batch runner** — every agent, every task, in its own sealed directory.

Each agent's storage is redirected into the work directory, so a run's
transcripts are where the run is:

    pi        --session-dir <work>/pi
    opencode  XDG_DATA_HOME=<work>/data
    codex     CODEX_HOME=<work>/codex
"""
import os, shutil, subprocess, sys, time, json, pathlib

BENCH = pathlib.Path("/tmp/bench")
RUNS = BENCH / "runs"
TASKS = sorted(p.name for p in (BENCH / "tasks").iterdir() if p.is_dir())
AGENTS = sys.argv[1].split(",") if len(sys.argv) > 1 else ["pi", "opencode", "codex"]
ONLY = sys.argv[2].split(",") if len(sys.argv) > 2 else TASKS

def run_one(agent, task):
    work = RUNS / agent / task
    if work.exists(): shutil.rmtree(work)
    work.mkdir(parents=True)
    shutil.copytree(BENCH / "tasks" / task / "files", work, dirs_exist_ok=True) if (BENCH/"tasks"/task/"files").exists() else None
    subprocess.run(["bash", str(BENCH/"tasks"/task/"setup.sh")], cwd=work, check=False)
    # **A git repository, because that is where an agent's project root is.**
    # Without it opencode resolved the write path against the bench root
    # instead of the run's own directory.
    subprocess.run(["git","init","-q"], cwd=work, check=False)
    prompt = (BENCH/"tasks"/task/"prompt.txt").read_text()
    env = dict(os.environ)
    if agent == "pi":
        cmd = ["pi","-p",prompt,"--provider","anthropic","--model","MiniMax-M3","--session-dir",str(work/"pi")]
    elif agent == "opencode":
        env["XDG_DATA_HOME"] = str(work/"data")
        # **A fresh store asks for permission on the first edit**, and with
        # no terminal to ask on, it refuses. So the permission is granted
        # up front, in the config, inside the run's own directory.
        cfg = work/"config"; (cfg/"opencode").mkdir(parents=True, exist_ok=True)
        (cfg/"opencode"/"opencode.json").write_text(json.dumps({
            "$schema": "https://opencode.ai/config.json",
            "permission": {"edit": "allow", "bash": "allow", "webfetch": "allow"},
            "model": "local/MiniMax-M3",
            "provider": {"local": {"npm": "@ai-sdk/anthropic", "name": "Local",
                "options": {"baseURL": "{env:ANTHROPIC_BASE_URL}/v1",
                            "apiKey": "{env:ANTHROPIC_AUTH_TOKEN}"},
                "models": {"MiniMax-M3": {"name": "MiniMax M3"}}}},
        }, indent=2))
        env["XDG_CONFIG_HOME"] = str(cfg)
        cmd = ["opencode","run",prompt]
    elif agent == "codex":
        home = work/"codex"; home.mkdir(parents=True, exist_ok=True)
        env["CODEX_HOME"] = str(home)
        # **A different CODEX_HOME means a different codex**: its config and
        # its login live there, so both are carried into the run.
        src_cfg = pathlib.Path(os.environ.get("HOME","")) / ".codex" / "config.toml"
        if src_cfg.exists():
            shutil.copy(src_cfg, home/"config.toml")
        env["CODEX_API_KEY"] = os.environ.get("ANTHROPIC_AUTH_TOKEN", "")
        # **`--sandbox` and `--approve-for-me` cannot be combined** — the
        # second one already means "workspace-write, auto-reviewed".
        cmd = ["codex","exec","--approve-for-me","--skip-git-repo-check",prompt]
    else:
        raise SystemExit(f"unknown agent {agent}")
    t0 = time.time()
    r = subprocess.run(cmd, cwd=work, env=env, stdin=subprocess.DEVNULL,
                       capture_output=True, text=True, timeout=900)
    dt = time.time() - t0
    chk = subprocess.run(["bash", str(BENCH/"tasks"/task/"check.sh")], cwd=work, capture_output=True, text=True)
    out = {"agent": agent, "task": task, "passed": chk.returncode == 0,
           "seconds": round(dt,1), "exit": r.returncode,
           "stdout_tail": (r.stdout or "")[-800:],
           "stderr_tail": (r.stderr or "")[-500:]}
    (BENCH/"results").mkdir(exist_ok=True)
    (BENCH/"results"/f"{agent}__{task}.json").write_text(json.dumps(out, indent=2))
    print(f"{agent:9} {task:14} {'PASS' if out['passed'] else 'FAIL'}  {dt:6.1f}s", flush=True)
    return out

if __name__ == "__main__":
    RUNS.mkdir(parents=True, exist_ok=True)
    for agent in AGENTS:
        for task in ONLY:
            try: run_one(agent, task)
            except Exception as e:
                print(f"{agent:9} {task:14} ERROR {e}", flush=True)
