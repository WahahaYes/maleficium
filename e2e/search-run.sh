#!/bin/bash
# Search driver over stdio MCP: spawns `maleficium-cli --mcp` and scripts
# the project-index tools (search, find_files, the structure tools that read
# the index) over JSON-RPC against a scratch copy of e2e/fixtures/simple/.
# No compile, no network. Writes nothing outside OS tmp.
set -euo pipefail

DEVROOT="$(cd "$(dirname "$0")/.." && pwd)"
export MFW_ENGINE="${MFW_ENGINE:-$(sh "$DEVROOT/scripts/engine-path.sh")}"
BIN="${CARGO_TARGET_DIR:-$DEVROOT/target}/debug/maleficium-cli"
SCRATCH="$(mktemp -d /tmp/maleficium-search-XXXXXX)"
trap 'rm -rf "$SCRATCH"' EXIT

[ -x "$BIN" ] || { echo "FAIL: maleficium-cli missing: build with cargo build -p mfw-cli --bin maleficium-cli"; exit 1; }

cp -r "$DEVROOT/e2e/fixtures/simple" "$SCRATCH/proj"
BEFORE="$(cd "$SCRATCH/proj" && find . -type f | sort)"
export MCP_BIN="$BIN" MCP_ROOT="$SCRATCH/proj" E2E_DIR="$DEVROOT/e2e"
# App data (history) is per run.
export XDG_DATA_HOME="$SCRATCH/data" XDG_CACHE_HOME="$SCRATCH/cache"

python3 - <<'EOF'
import json, os, subprocess, sys, time
BIN, ROOT = os.environ["MCP_BIN"], os.environ["MCP_ROOT"]
fails = []
def check(name, cond, detail=""):
    print(("ok: " if cond else "FAIL: ") + name + (f" ({str(detail)[:300]})" if not cond else ""))
    if not cond:
        fails.append(name)

sys.path.insert(0, os.environ["E2E_DIR"])
from mcp_client import McpClient

mcp = McpClient([BIN, "--mcp"], "search-driver")
def call(name, args):
    ok, r = mcp.tool(name, args)
    return {"ok": True, **r} if ok else {"ok": False, "error": r}

check("grant", call("session", {"root_id": "s", "action": "grant", "root": ROOT})["ok"])

t0 = time.time()
r = call("search", {"root_id": "s", "action": "search", "pattern": "figure", "main_rel": "main.tex"})
ms = (time.time() - t0) * 1000
files = [f["rel"] for f in r.get("files", [])]
check("literal search returns ranked rows, main document first", r["ok"] and files and files[0] == "main.tex", r)
print(f"   search: {r.get('hits')} hits in {len(files)} files, {r.get('searched')} searched, {ms:.0f} ms")
check("every file carries source and revision", all(f["source"] == "disk" and len(f["revision"]) == 16 for f in r["files"]), r)
hit = r["files"][0]["hits"][0]
line = open(os.path.join(ROOT, "main.tex"), encoding="utf-8").read().split("\n")[hit["line"] - 1]
check("hit line and column point at the match", line[hit["col"]:hit["col"] + hit["len"]].lower() == "figure", (hit, line))

r = call("search", {"root_id": "s", "action": "search", "pattern": r"\\ref\{[^}]*\}", "regex": True, "case_sensitive": True})
check("regex search", r["ok"] and r["hits"] > 0, r)
r = call("search", {"root_id": "s", "action": "search", "pattern": "(", "regex": True})
check("an invalid regex is an error result", not r["ok"] and "invalid pattern" in r["error"], r)
r = call("search", {"root_id": "s", "action": "search", "pattern": "e", "max": 5})
check("cap truncates and counts the rest", r["ok"] and r["hits"] == 5 and r["truncated"] > 0, r)

open(os.path.join(ROOT, "chapters", "fresh.tex"), "w").write("a brand new zebracorn\n")
r = call("search", {"root_id": "s", "action": "search", "pattern": "zebracorn"})
check("a file written after the first search is found (no watcher: stat walk)", r["ok"] and [f["rel"] for f in r["files"]] == ["chapters/fresh.tex"], r)

r = call("search", {"root_id": "s", "action": "find_files", "query": "meth"})
check("find_files ranks the fuzzy match first", r["ok"] and r["files"][0]["rel"] == "chapters/method.tex", r)

lr = call("structure", {"root_id": "s", "action": "labels_refs", "main_rel": "main.tex"})
check("labels_refs reads the index", lr["ok"] and lr["source"] == "disk" and any(l["key"] == "sec:intro" for l in lr["labels"]), lr)
fg = call("structure", {"root_id": "s", "action": "file_graph", "main_rel": "main.tex"})
check("file_graph reads the index", fg["ok"] and any(f["rel"] == "chapters/method.tex" for f in fg["files"]), fg)

check("escape fails closed", not call("search", {"root_id": "nope", "action": "search", "pattern": "x"})["ok"])

# Replace: preview writes nothing, apply by token, stale plans refused
# whole, undo restores exact bytes.
def snap():
    out = {}
    for d, _, fs in os.walk(ROOT):
        for f in fs:
            path = os.path.join(d, f)
            out[os.path.relpath(path, ROOT)] = open(path, "rb").read()
    return out
orig = snap()
pv = call("replace", {"root_id": "s", "action": "preview", "pattern": r"\\ref\{(sec:\w+)\}", "regex": True, "case_sensitive": True, "replacement": r"\cref{$1}"})
check("replace preview plans files and writes nothing", pv["ok"] and pv["replacements"] > 0 and snap() == orig, pv)
ap = call("replace", {"root_id": "s", "action": "apply", "token": pv["token"]})
check("replace apply writes every planned file", ap["ok"] and sorted(ap["written"]) == sorted(f["rel"] for f in pv["files"]), ap)
after = snap()
changed = [k for k in orig if orig[k] != after[k]]
check("only planned files changed, with groups expanded", sorted(changed) == sorted(ap["written"]) and b"\\cref{sec:" in after[changed[0]], changed)
check("a plan applies once", not call("replace", {"root_id": "s", "action": "apply", "token": pv["token"]})["ok"])
un = call("replace", {"root_id": "s", "action": "undo", "batch": ap["batch"]})
check("replace undo restores the exact bytes", un["ok"] and snap() == orig, un)

d = call("structure", {"root_id": "s", "action": "definition", "kind": "label", "key": "sec:intro"})
check("definition finds a label", d["ok"] and d["lookup"]["definitions"][0]["rel"] == "main.tex", d)
d = call("structure", {"root_id": "s", "action": "definition", "kind": "citation", "key": "knuth1984texbook"})
check("definition summarizes a bib entry", d["ok"] and d["lookup"]["definitions"][0]["rel"] == "refs.bib" and "—" in d["lookup"]["definitions"][0]["summary"], d)
main_lines = open(os.path.join(ROOT, "main.tex"), encoding="utf-8").read().split("\n")
ln = next(i for i, l in enumerate(main_lines) if "\\input{chapters/method}" in l)
d = call("structure", {"root_id": "s", "action": "definition", "rel": "main.tex", "line": ln + 1, "col": main_lines[ln].index("chapters"), "main_rel": "main.tex"})
check("definition at a position resolves an input", d["ok"] and d["lookup"]["definitions"][0]["rel"] == "chapters/method.tex", d)
d = call("structure", {"root_id": "s", "action": "definition", "kind": "label", "key": "no:such"})
check("an undefined key has no definitions", d["ok"] and d["lookup"]["definitions"] == [], d)

pv = call("replace", {"root_id": "s", "action": "preview", "pattern": "Figure", "case_sensitive": True, "replacement": "Fig."})
target = os.path.join(ROOT, pv["files"][-1]["rel"])
open(target, "a").write("\n% edited after the preview\n")
before_apply = snap()
ap = call("replace", {"root_id": "s", "action": "apply", "token": pv["token"]})
check("a stale plan is refused whole", not ap["ok"] and "changed since the preview" in ap["error"] and snap() == before_apply, ap)

mcp.close()
if fails:
    print(f"SEARCH DRIVER: {len(fails)} failed"); sys.exit(1)
print("SEARCH DRIVER: all checks green")
EOF

# The project holds nothing of ours.
AFTER="$(cd "$SCRATCH/proj" && find . -type f ! -name fresh.tex | sort)"
[ "$BEFORE" = "$AFTER" ] || { echo "FAIL: files appeared in the project: $(comm -13 <(echo "$BEFORE") <(echo "$AFTER"))"; exit 1; }
echo "ok: nothing written into the project"
