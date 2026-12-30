"""Plays the hidden checks: python3 grade.py <smolengine|threejs> <build|change> <folder>. Reads only the text on the screen."""
import json, os, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

KEYS = {"left": "A", "right": "D", "up": "W", "down": "S", "space": "Space"}
HERE = os.path.dirname(os.path.abspath(__file__))

def screen(engine, folder, keys, ticks):
    if engine == "smolengine":
        r = subprocess.run(["smolengine", "play", folder, keys, "--ticks", str(ticks)], capture_output=True, text=True, timeout=120)
        return "\n".join(re.findall(r"^on screen, [a-z ]+: (.*)$", r.stdout, re.M)), r.stderr[-600:] + r.stdout[:600] if r.returncode else ""
    r = subprocess.run(["node", f"{HERE}/browser.mjs", keys, "--ticks", str(ticks)], cwd=folder, capture_output=True, text=True, timeout=240)
    # Not what the page writes to the console: a player does not see that.
    text = re.search(r"^after \d+ frames .*? the page says:\n(.*?)(?=^errors:|\Z)", r.stdout, re.M | re.S)
    return text[1] if text else "", (r.stdout + r.stderr)[-600:] if r.returncode else ""

def grade(engine, task, folder):
    names = controls(folder) if engine == "smolengine" else {}
    def one(check):
        name, keys, ticks, need, never = check
        if engine == "smolengine":
            keys = re.sub(r"\b(left|right|up|down|space)\b", lambda m: names.get(KEYS[m[0]], m[0]), keys)
        try:
            text, error = screen(engine, folder, keys, ticks)
        except subprocess.TimeoutExpired:
            text, error = "", "it took too long"
        text = re.sub(r"\s+", " ", text)
        wrong = [f'"{n}" is missing' for n in need if not re.search(re.escape(n) + r"(?![\d.])", text, re.I)]
        wrong += [f'"{n}" should not be there' for n in never if n.lower() in text.lower()]
        wrong += ["an error: " + re.sub(r"\s+", " ", error)] if error else []
        return (name, keys, ticks, wrong, text[:300])
    with ThreadPoolExecutor(3) as pool:
        return list(pool.map(one, json.load(open(f"{HERE}/checks.json"))[task]))

def controls(folder):
    """The name of the control on each key: agents choose it."""
    try:
        found = json.load(open(f"{folder}/game.json")).get("controls", {})
    except (OSError, ValueError):
        return {}
    return {key: name for name, keys in found.items() for key in (keys if isinstance(keys, list) else [keys])}

if __name__ == "__main__":
    results = grade(*sys.argv[1:4])
    for name, _, _, wrong, text in results:
        print("ok    " if not wrong else "FAILED", name, "" if not wrong else f": {'; '.join(wrong)} | {text}")
    sys.exit(any(r[3] for r in results))
