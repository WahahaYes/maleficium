#!/bin/bash
# Playground-paper run over the stdio sidecar. Spawns `maleficium-mcp`,
# copies the interactive package into a scratch copy of
# e2e/fixtures/playground/, compiles main.tex, and asserts both that the PDF
# builds cleanly (bibliography resolved, no undefined references) and that
# the MCP `widget` tool (action list) lists every widget the paper declares and the
# sidecar its live equations, document params and binds. Then exports the single-file bundle and drives
# its article in each browser with e2e/article-run.mjs (whose header says
# what it checks), and its frame under the app window's CSP with
# e2e/article-frame-run.mjs.
set -euo pipefail

DEVROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="${CARGO_TARGET_DIR:-$DEVROOT/src-tauri/target}/debug/maleficium-mcp"
FIXTURE="$DEVROOT/e2e/fixtures/playground"
SCRATCH="$(mktemp -d /tmp/maleficium-playground-XXXXXX)"
trap 'rm -rf "$SCRATCH"' EXIT

fail() { echo "FAIL: $1"; exit 1; }
pass() { echo "ok: $1"; }

cargo build -q --manifest-path "$DEVROOT/src-tauri/Cargo.toml" --bin maleficium-mcp \
  || fail "cannot build maleficium-mcp"
[ -x "$BIN" ] || fail "sidecar missing after build: $BIN"

# The by-hand route: scripts/playground.sh yields a folder with real media and
# and the package, as a project made from a template holds it.
sh "$DEVROOT/scripts/playground.sh" "$SCRATCH/hand" >/dev/null || fail "playground.sh failed"
HAND="$SCRATCH/hand/interactive-paper"
[ -f "$HAND/main.tex" ] && cmp -s "$HAND/maleficium-interactive.sty" "$DEVROOT/embed-runtime/tex/maleficium-interactive.sty" \
  || fail "by-hand copy must hold main.tex and the package"
[ "$(head -c 4 "$HAND/models/mesh.glb")" = "glTF" ] || fail "model is not a binary glTF"
[ "$(dd if="$HAND/media/clip.mp4" bs=1 skip=4 count=4 2>/dev/null)" = "ftyp" ] || fail "clip is not an mp4"
[ -s "$HAND/NOTICE" ] || fail "media provenance NOTICE missing"
[ ! -e "$HAND/fixture.json" ] || fail "fixture.json leaked into the by-hand copy"
pass "playground.sh yields an interactive-paper with the package with real media and a NOTICE"

cp -r "$FIXTURE" "$SCRATCH/proj"
cp "$DEVROOT/embed-runtime/tex/maleficium-interactive.sty" "$SCRATCH/proj/"
cd "$SCRATCH/proj"
git init -q
git add -A
git -c user.email=driver@local -c user.name=driver commit -qm "fixture"
ROOT="$SCRATCH/proj"

export MCP_BIN="$BIN" MCP_ROOT="$ROOT"
export DEVROOT
# Reuse the warm engine cache: the first cold download is minutes.
export XDG_CACHE_HOME="${DRIVER_CACHE:-$HOME/.cache}"
export XDG_DATA_HOME="$SCRATCH/data"
ENGINE_RS="$DEVROOT/src-tauri/core/src/engine.rs"
BUNDLE_DIGEST="$(sed -n 's/^pub const BUNDLE_DIGEST: &str = "\([0-9a-f]*\)";/\1/p' "$ENGINE_RS")"
[ -n "$BUNDLE_DIGEST" ] || fail "pinned bundle digest not found in $ENGINE_RS"
export BUNDLE_DIGEST
if [ -f "$XDG_CACHE_HOME/io.github.wahahayes.maleficium/maleficium-tectonic/$BUNDLE_DIGEST/bundles/data/$BUNDLE_DIGEST.index" ]; then
  export POLL_ROUNDS="${POLL_ROUNDS:-40}"
else
  export POLL_ROUNDS="${POLL_ROUNDS:-120}"
fi

python3 - <<'PYEOF'
import os, re, sys, time, zlib
BIN = os.environ["MCP_BIN"]
ROOT = os.environ["MCP_ROOT"]
ROUNDS = int(os.environ["POLL_ROUNDS"])
fails = []
def check(name, cond, detail=""):
    print(("ok: " if cond else "FAIL: ") + name + (f" ({detail})" if detail and not cond else ""))
    if not cond:
        fails.append(name)

sys.path.insert(0, os.path.join(os.environ["DEVROOT"], "e2e"))
from mcp_client import McpClient

def flat(result):
    ok, r = result
    return {"ok": True, **r} if ok else {"ok": False, "error": r}

mcp = McpClient([BIN], "playground")
def call(name, args):
    return flat(mcp.tool(name, args))

g = call("session", {"root_id": "pg", "action": "grant", "root": ROOT})
check("grant project root", g["ok"] and g["path"] == ROOT, str(g))

# subcaption is not in the warm cache on a fresh machine; networked lets the
# first run fetch it, later runs are offline.
r = call("paper", {"action": "start", "root_id": "pg", "main_rel": "main.tex", "networked": True})
job = r.get("job_id") or ""
check("compile starts", r["ok"] and bool(job), str(r))
rec = {"status": "running"}
for _ in range(ROUNDS):
    time.sleep(3)
    rec = call("paper", {"action": "poll", "job_id": job, "tail_lines": 40})
    if rec.get("status") != "running":
        break
check("playground compiles", rec.get("status") == "success", str(rec)[:400])
pdf = rec.get("pdf_url") or ""
check("compile reports the pdf", bool(pdf) and os.path.isfile(pdf), str(rec)[:200])
log = (rec.get("log") or "") + "\n" + "\n".join(rec.get("lines") or [])
for bad in ("undefined", "Citation", "Overfull", "! "):
    if bad == "undefined":
        check("no undefined references", not re.search(r"(Reference|Citation).*undefined", log), log[-400:])
    elif bad == "! ":
        check("no TeX errors in the log", not re.search(r"^! ", log, re.M), log[-400:])

outdir = os.path.dirname(pdf)
mfw = os.path.join(outdir, "main.mfw")
lines = open(mfw).read().splitlines() if os.path.isfile(mfw) else []
check("sidecar header", lines[:1] == ["mfw 1"], str(lines[:1]))
rows = [l.split("|") for l in lines[1:] if l.startswith("widget|")]

EXPECT = {  # id: (type, runtime, label)
    "fig-model": ("model", "model@1", "fig:model"),
    "fig-model-pose": ("model", "model@1", "fig:model-pose"),
    "fig-video": ("video", "video@1", "fig:video"),
    "fig-video-remote": ("video", "video@1", "fig:video-remote"),
    "tab-results": ("table", "table@1", "tab:results"),
    "fig-chart": ("chart", "chart@1", "fig:chart"),
    "fig-chart-split": ("chart", "chart@1", "fig:chart-split"),
    "fig-chart-styled": ("chart", "chart@1", "fig:chart-styled"),
    "fig-plotly-tradeoff": ("plotly", "plotly@1", "fig:plotly-tradeoff"),
    "fig-plotly-latency": ("plotly", "plotly@1", "fig:plotly-latency"),
    "fig-html": ("html", "", "fig:html"),
    "fig-bridge": ("html", "", "fig:bridge"),
    "fig-framed": ("html", "", "fig:framed"),
    "fig-wave": ("custom", "wave@1", "fig:wave"),
    "chart-bare": ("chart", "chart@1", ""),
    "chart-inline": ("chart", "chart@1", ""),
    "fig-pair-a": ("chart", "chart@1", ""),
    "fig-pair-b": ("chart", "chart@1", ""),
    "fig-cutoff": ("chart", "chart@1", "fig:cutoff"),
    "fig-smooth": ("custom", "smooth@1", "fig:smooth"),
    "fig-kernel": ("custom", "chart-kernel@1", "fig:kernel"),
    "fig-lag": ("custom", "lag-readout@1", "fig:lag"),
    "fig-steps": ("chart", "chart@1", "fig:steps"),
}
check("sidecar lists every widget", {w[1] for w in rows} == set(EXPECT), str([w[1] for w in rows]))
leqs = [l.split("|")[1] for l in lines if l.startswith("liveeq|")]
check("sidecar records the live equations", leqs == ["eq-binary-entropy", "eq-parabola", "eq-margin", "eq-gap", "eq-lag"], str(leqs))
docs = [l for l in lines if l.split("|")[0] in ("docparam", "bind", "docref")]
check("sidecar records the document param, its bind and the equations using it",
      docs == ["docparam|cutoff|0.80|0.70|0.90|0.01|2|0.80", "docref|eq-margin|cutoff",
               "docref|eq-gap|cutoff", "bind|fig-cutoff|cutoff|cutoff",
               "docparam|window|5|1|25|1|0|5", "docref|eq-lag|window",
               "bind|fig-smooth|window|window", "bind|fig-smooth|steps|steps",
               "bind|fig-kernel|window|window", "bind|fig-lag|window|window",
               "bind|fig-steps|brush|steps"], str(docs))
by_id = {w[1]: w for w in rows}
# A built-in with no package hook is recorded custom and listed as itself.
src = os.path.join(os.environ["DEVROOT"], "embed-runtime/src")
BUILTINS = {d for d in os.listdir(src) if os.path.isfile(os.path.join(src, d, "runtime.json"))}
def listed_type(rec):
    name = rec[3].split("@")[0]
    return name if rec[2] == "custom" and name in BUILTINS else rec[2]
check("every widget type is covered",
      {listed_type(w) for w in rows} == {"model", "video", "table", "chart", "plotly", "html", "custom"}, str({w[2] for w in rows}))
check("every widget has alt text", all(len(w) == 11 and w[10].strip() for w in rows), str([w[-1] for w in rows]))
for wid, (typ, rt, label) in EXPECT.items():
    w = by_id.get(wid)
    check(f"{wid} type, runtime and label",
          bool(w) and listed_type(w) == typ and w[3] == rt and w[4] == label, str(w))
check("uncaptioned and floatless widgets have no figure number",
      all(by_id[i][5] == "" for i in ("chart-bare", "chart-inline")), str([by_id[i] for i in ("chart-bare", "chart-inline")]))
check("captioned widgets carry a figure number",
      all(by_id[i][5] != "" for i in ("fig-model", "fig-video", "fig-chart", "fig-plotly-tradeoff", "fig-plotly-latency", "fig-html")), str([by_id[i][5] for i in by_id]))
check("pre-caption subfigure widgets record no label or figure",
      all(by_id[i][4] == "" and by_id[i][5] == "" for i in ("fig-pair-a", "fig-pair-b")),
      str({i: by_id[i][4:6] for i in ("fig-pair-a", "fig-pair-b")}))

data = open(pdf, "rb").read()
blobs = [data]
for m in re.finditer(rb"<<(.*?)>>\s*stream\r?\n(.*?)endstream", data, re.S):
    body = m.group(2).rstrip(b"\r\n")
    try:
        blobs.append(zlib.decompress(body))
    except zlib.error:
        blobs.append(body)
blob = b"\n".join(blobs)
marks = re.findall(rb"/NM\s*\(mfw:([^)]+)\)", blob)
check("pdf carries one annotation per widget", sorted(marks) == sorted(i.encode() for i in EXPECT), str(marks))

uris = re.findall(rb"/URI\s*\(", blob)
check("the pdf carries no text links", not uris, str(uris))

w = call("widget", {"action": "list", "root_id": "pg", "main_rel": "main.tex"})
check("widget list shows the compiled paper", w["ok"], str(w)[:300])
wl = w.get("widgets") or []
check("widget list returns every widget",
      sorted(x["id"] for x in wl) == sorted(EXPECT), str([x["id"] for x in wl]))
check("widget list covers all seven types",
      {x["type"] for x in wl} == {"model", "video", "table", "chart", "plotly", "html", "custom"}, str({x["type"] for x in wl}))
check("widget list entries follow the pdf, page by page",
      [x["page"] for x in wl] == sorted(x["page"] for x in wl), str([(x["id"], x["page"]) for x in wl]))
check("widget pages and rects are well-formed",
      all(x["page"] >= 1 and x["rect"]["x0"] < x["rect"]["x1"] and x["rect"]["y0"] < x["rect"]["y1"] for x in wl))
wby = {x["id"]: x for x in wl}
check("widget sources and options are typed",
      wby["fig-model"]["sources"] == [{"role": "model", "path": "models/mesh.glb"}]
      and {"key": "pdfrows", "value": "3"} in wby["tab-results"]["options"]
      and wby["fig-html"]["sources"][0]["role"] == "bundle"
      and wby["fig-pair-a"]["sources"] == [{"role": "spec", "path": "charts/ablation.vl.json"}]
      and wby["fig-pair-b"]["sources"] == wby["fig-pair-a"]["sources"], str(wl)[:300])
opt = lambda wid: {o["key"]: o["value"] for o in wby[wid]["options"]}
check("the posed model carries its camera, size and background",
      wby["fig-model-pose"]["sources"] == [{"role": "model", "path": "models/mesh.glb"}]
      and opt("fig-model-pose").get("size") == "640x480"
      and opt("fig-model-pose").get("background") == "#ffffff"
      and len(opt("fig-model-pose").get("camera", "").split()) == 16, str(opt("fig-model-pose")))
check("the quiet clip loops muted",
      opt("fig-video").get("loop") == "true" and opt("fig-video").get("muted") == "true", str(opt("fig-video")))
check("the remote clip names its hosted copy and moment",
      opt("fig-video-remote").get("remote") == "https://example.org/media/clip.mp4"
      and opt("fig-video-remote").get("sha256") == "20ae41ca929a117aa92fd403bff6fd7734b5d97ff223d91f7873d7d62050f738"
      and opt("fig-video-remote").get("at") == "1", str(opt("fig-video-remote")))
check("the table carries its live options",
      opt("tab-results").get("sort") == "accuracy desc"
      and opt("tab-results").get("filter") == "ours"
      and opt("tab-results").get("columns") == "method;accuracy;latency"
      and opt("tab-results").get("format") == "accuracy=fixed:2;latency=fixed:0"
      and opt("tab-results").get("maxrows") == "3", str(opt("tab-results")))
check("chart and plotly scales are typed",
      opt("fig-chart").get("scale") == "2"
      and opt("fig-plotly-tradeoff").get("scale") == "2", str((opt("fig-chart"), opt("fig-plotly-tradeoff"))))
check("the split chart binds two data files",
      wby["fig-chart-split"]["sources"] == [{"role": "spec", "path": "charts/compare.vl.json"},
                                            {"role": "data", "path": "data/accuracy.csv"},
                                            {"role": "data", "path": "data/latency.csv"}], str(wby["fig-chart-split"]["sources"]))
check("the styled chart carries poster, width and plate",
      wby["fig-chart-styled"].get("poster") == "figures/chart-poster.png"
      and wby["fig-chart-styled"].get("plate") == "#FFF4E0"
      and "width" in opt("fig-chart-styled"), str(wby["fig-chart-styled"]))
check("the custom runtime binds its greeting, under the role its runtime declares",
      wby["fig-wave"]["sources"] == [{"role": "greeting", "path": "words/greeting.txt"}]
      and wby["fig-wave"].get("plate") == "#1A1233"
      and "width" in opt("fig-wave"), str(wby["fig-wave"]))
check("the composed widgets bind their data and spec, under their declared roles (spec from the extended chart@1)",
      wby["fig-smooth"]["sources"] == [{"role": "data", "path": "data/loss.csv"}]
      and wby["fig-kernel"]["sources"] == [{"role": "spec", "path": "charts/kernel.vl.json"}],
      str([wby[i]["sources"] for i in ("fig-smooth", "fig-kernel")]))
check("a runtime with no sources takes an empty main argument and records none",
      by_id["fig-lag"][8] == "" and wby["fig-lag"]["sources"] == [], str((by_id["fig-lag"], wby["fig-lag"])))
d = call("paper", {"action": "diagnostics", "root_id": "pg", "main_rel": "main.tex"})
check("diagnostics report nothing the export would refuse",
      d["ok"] and not [x for x in d.get("diagnostics", []) if x.get("severity") == "error"], str(d)[:400])
check("the bridge widget takes the author's poster and no origins",
      wby["fig-bridge"].get("poster") == "figures/bridge-poster.png"
      and "csp" not in wby["fig-bridge"], str(wby["fig-bridge"]))
check("origins stay with the widgets that declare them",
      wby["fig-html"].get("csp", {}).get("connectDomains") == ["https://example.org"]
      and wby["fig-framed"].get("csp", {}).get("frameDomains") == ["https://example.org"]
      and wby["fig-framed"].get("csp", {}).get("resourceDomains") == ["https://cdn.example.org"]
      and all("csp" not in wby[i] for i in wby if i not in ("fig-html", "fig-framed")),
      str({i: wby[i].get("csp") for i in ("fig-html", "fig-framed", "fig-bridge")}))
check("uncaptioned and floatless widgets list no label",
      all("label" not in wby[i] for i in ("chart-bare", "chart-inline")), str([wby[i] for i in ("chart-bare", "chart-inline")]))
check("subfigure widgets sit side by side",
      wby["fig-pair-a"]["page"] == wby["fig-pair-b"]["page"]
      and (wby["fig-pair-a"]["rect"]["x1"] <= wby["fig-pair-b"]["rect"]["x0"]
           or wby["fig-pair-b"]["rect"]["x1"] <= wby["fig-pair-a"]["rect"]["x0"]),
      str([(wby[i]["page"], wby[i]["rect"]) for i in ("fig-pair-a", "fig-pair-b")]))

import shutil, subprocess
if shutil.which("mutool"):
    txt = subprocess.run(["mutool", "draw", "-F", "txt", "-o", "-", pdf], capture_output=True).stdout.decode("utf-8", "replace")
    check("no bundle url in the text", "example.org/papers/playground" not in txt, txt[-300:])
    check("no interactive mark in the text", "Interactive version" not in txt, txt[-300:])
    check("bibliography resolved in the pdf", "theory of communication" in txt.lower() and "[1]" in txt, txt[-300:])
    check("table keeps pdfrows rows", "ours-base" in txt and "ours-large" not in txt, txt[:200])
    check("subfigure captions print", "First panel" in txt and "Second panel" in txt)
    check("widget subfigure captions print", "Left panel" in txt and "Right panel" in txt)
else:
    print("skip: pdf text checks need mutool (absent)")

# The single-file export, outside the project, for the article checks below.
out = os.path.join(os.path.dirname(ROOT), "out", "single.html")
os.makedirs(os.path.dirname(out), exist_ok=True)
ex = call("export_write", {"root_id": "pg", "action": "bundle", "main_rel": "main.tex", "dest": out, "profile": "single-file"})
check("single-file export of the playground", ex["ok"] and os.path.isfile(out), str(ex)[:300])

mcp.p.kill()
sys.exit(1 if fails else 0)
PYEOF
driver_status=$?
[ "$driver_status" -eq 0 ] || fail "playground run failed"

# The article's proofs and citation cards, in each headless browser. The
# compile above points XDG_CACHE_HOME at the engine cache; playwright's
# browsers stay where npx playwright-core install put them.
for browser in chromium firefox webkit; do
  PLAYWRIGHT_BROWSERS_PATH="${PLAYWRIGHT_BROWSERS_PATH:-$HOME/.cache/ms-playwright}" \
    timeout 300 node "$DEVROOT/e2e/article-run.mjs" --single "$SCRATCH/out/single.html" \
    --browser "$browser" || fail "article run failed in $browser"
done
pass "article proofs and citation cards in chromium, firefox and webkit"

# The in-app Article tab's frame under the app window's CSP: loaded from its
# own url every widget mounts; as srcdoc (the control) none does.
for browser in chromium firefox webkit; do
  PLAYWRIGHT_BROWSERS_PATH="${PLAYWRIGHT_BROWSERS_PATH:-$HOME/.cache/ms-playwright}" \
    timeout 300 node "$DEVROOT/e2e/article-frame-run.mjs" --single "$SCRATCH/out/single.html" \
    --browser "$browser" || fail "article frame run failed in $browser"
done
pass "article frame mounts its widgets under the window csp in chromium, firefox and webkit"

cd "$ROOT"
# .maleficium/ is the poster cache: with a display the compile renders the
# model and chart posters into it (the standing exception to "no writes").
new="$(git status --porcelain | grep -v -e '^?? main\.\(aux\|bbl\|blg\|log\|out\|pdf\|xdv\|mfw\)$' -e '^?? \.maleficium/$' || true)"
[ -z "$new" ] || fail "unexpected project writes: $new"
pass "porcelain shows no project writes (apart from the poster cache)"

echo ""
echo "PLAYGROUND PROOFS COMPLETE: live MCP run green."
echo "  root: $ROOT"
