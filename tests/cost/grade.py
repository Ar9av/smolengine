"""Plays the hidden checks: python3 grade.py <smolengine|threejs> <build|change> <folder>. Reads only the text on the screen."""
import json, os, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))

def screen(engine, folder, keys, ticks):
    if engine == "smolengine":
        r = subprocess.run(["smolengine", "play", folder, keys, "--ticks", str(ticks)], capture_output=True, text=True, timeout=120)
        return "\n".join(re.findall(r"^on screen, [a-z ]+: (.*)$", r.stdout, re.M)) or r.stdout[-600:] + r.stderr[-600:]
    r = subprocess.run(["node", f"{HERE}/browser.mjs", keys, "--ticks", str(ticks)], cwd=folder, capture_output=True, text=True, timeout=240)
    return r.stdout + r.stderr

def grade(engine, task, folder):
    def one(check):
        name, keys, ticks, need, never = check
        if engine == "smolengine":
            keys = re.sub(r"\bspace\b", os.environ.get("COST_SHOOT") or shoot(folder), keys)
        try:
            text = re.sub(r"\s+", " ", screen(engine, folder, keys, ticks))
        except subprocess.TimeoutExpired:
            text = "it took too long"
        wrong = [f'"{n}" is missing' for n in need if not re.search(re.escape(n) + r"(?!\d)", text, re.I)]
        wrong += [f'"{n}" should not be there' for n in never if n.lower() in text.lower()]
        return (name, keys, ticks, wrong, text[:300])
    with ThreadPoolExecutor(3) as pool:
        return list(pool.map(one, json.load(open(f"{HERE}/checks.json"))[task]))

def shoot(folder):
    """The name of the control on Space: agents choose it."""
    controls = json.load(open(f"{folder}/game.json")).get("controls", {})
    return next((n for n, k in controls.items() if "Space" in (k if isinstance(k, list) else [k])), "space")

if __name__ == "__main__":
    results = grade(*sys.argv[1:4])
    for name, _, _, wrong, text in results:
        print("ok    " if not wrong else "FAILED", name, "" if not wrong else f": {'; '.join(wrong)} | {text}")
    sys.exit(any(r[3] for r in results))
