"""Lets fresh agents do the tasks and counts what they use: python3 run.py <out folder> <engine>-<task>-<number> ...

Needs in the environment: COST_CHROME (a chrome-headless-shell), COST_THREE (a folder with three.js),
COST_SETTINGS (a settings file for the agents), and on the PATH `smolengine` and `browser` (which runs a copy
of browser.mjs from a folder without the checks, because agents look). This costs money: every run has a limit.
"""
import json, os, shutil, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor
from grade import HERE, grade

MODEL, EFFORT, DOLLARS, SECONDS = "claude-sonnet-5-6", "medium", 2.5, 1800
TOOLS = "Bash,Read,Edit,Write,Glob,Grep"
ALLOW = "Read,Edit,Write,Glob,Grep," + ",".join(f"Bash({c}:*)" for c in
    "smolengine browser node ls cat head tail grep sed awk mkdir cp mv wc echo cd pwd sleep find diff python3 jq".split())

def agent(folder, log, prompt, resume=None):
    env = {k: os.environ[k] for k in ("HOME", "PATH", "USER", "SHELL", "TMPDIR", "LANG", "COST_CHROME") if k in os.environ}
    command = ["claude", "-p", prompt, "--model", MODEL, "--effort", EFFORT, "--output-format", "stream-json", "--verbose",
               "--setting-sources", "", "--settings", os.environ["COST_SETTINGS"], "--strict-mcp-config", "--disable-slash-commands",
               "--tools", TOOLS, "--allowedTools", ALLOW, "--max-budget-usd", str(DOLLARS)] + (["--resume", resume] if resume else [])
    with open(log, "w") as out:
        try:
            subprocess.run(command, cwd=folder, env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=subprocess.STDOUT, timeout=SECONDS)
        except subprocess.TimeoutExpired:
            pass
    last, sent = {}, {}
    for line in open(log):
        try:
            d = json.loads(line)
        except ValueError:
            continue
        if d.get("type") == "result":
            last = d
        elif d.get("type") == "assistant":
            sent[d["message"]["id"]] = d["message"]["usage"]
    used = list(last.get("modelUsage", {}).values())
    if not used:
        # It ran out of time. What it used until then still counts, except its price, which only the end tells.
        used = [{"outputTokens": u.get("output_tokens", 0), "inputTokens": u.get("input_tokens", 0),
                 "cacheCreationInputTokens": u.get("cache_creation_input_tokens", 0), "cacheReadInputTokens": u.get("cache_read_input_tokens", 0)}
                for u in sent.values()]
    total = lambda *names: sum(u.get(n, 0) for u in used for n in names)
    return {"session": last.get("session_id"), "end": last.get("subtype", "no result"), "turns": last.get("num_turns", 0),
            "refused": len(last.get("permission_denials", [])), "seconds": round(last.get("duration_ms", 0) / 1000),
            "dollars": last.get("total_cost_usd", 0), "output": total("outputTokens"), "fresh": total("inputTokens", "cacheCreationInputTokens"),
            "cached": total("cacheReadInputTokens"), "answer": str(last.get("result", ""))[:300]}

def one(out, name):
    engine, task, _ = name.split("-")
    folder = f"{out}/{name}"
    if task == "change":
        shutil.copytree(f"{out}/{engine}-base", folder, symlinks=True)
    else:
        os.makedirs(folder)
        if engine == "threejs":
            os.makedirs(f"{folder}/node_modules")
            shutil.copytree(os.environ["COST_THREE"], f"{folder}/node_modules/three")
    prompt = open(f"{HERE}/{task}.md").read() + "\n" + open(f"{HERE}/{engine}.md").read()
    first = agent(folder, f"{out}/{name}.1.jsonl", prompt)
    tries, checks = [first], grade(engine, task, folder)
    passed_first = not any(c[3] for c in checks)
    if not passed_first and first["session"]:
        failed = "\n".join(f"- {n}: with the keys \"{k}\", after {t / 60:g} seconds {' and '.join(w)}. The screen said: {s}" for n, k, t, w, s in checks if w)
        tries.append(agent(folder, f"{out}/{name}.2.jsonl", "These checks failed. Repair the game, then answer with one short sentence.\n" + failed, first["session"]))
        checks = grade(engine, task, folder)
    r = {"name": name, "passed_first": passed_first, "failed": [[c[0], c[3], c[4]] for c in checks if c[3]], "tries": tries}
    # A continued session reports everything since its start, unless it ran out of time.
    whole = [t for t in tries if t["end"] != "no result"][-1:] + [t for t in tries if t["end"] == "no result"]
    r["dollars"] = round(sum(t["dollars"] for t in whole), 3)
    r["tokens"] = sum(t[k] for t in whole for k in ("output", "fresh", "cached"))
    json.dump(r, open(f"{out}/{name}.json", "w"), indent=1)
    print(json.dumps({k: v for k, v in r.items() if k != "tries"}), [{k: t[k] for k in ("end", "turns", "refused", "seconds", "output", "fresh", "cached")} for t in tries], flush=True)

if __name__ == "__main__":
    out = os.path.abspath(sys.argv[1])
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(lambda n: one(out, n), sys.argv[2:]))
