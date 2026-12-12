#!/bin/bash
# Interactive-widgets run over the stdio sidecar. Spawns `maleficium-mcp`,
# scripts grant -> compile -> poll against a scratch
# copy of e2e/fixtures/interactive/, then asserts the sidecar, the named
# PDF annotations, the table row cap, porcelain discipline, and the failing
# documents (bad ids, files, alt, unknown options, misplaced or malformed
# poster parameters, every \interactiveruntime error), the custom runtime
# widget's sidecar line, the options built-in macros pass through, and live
# equations (their records, range warnings, errors, and a formula only the
# widget list refuses).
# The table row text checks need `mutool` and print skip: without it.
# POLL_ROUNDS bounds polling.
set -euo pipefail

DEVROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="${CARGO_TARGET_DIR:-$DEVROOT/src-tauri/target}/debug/maleficium-mcp"
FIXTURE="$DEVROOT/e2e/fixtures/interactive"
SCRATCH="$(mktemp -d /tmp/maleficium-interactive-XXXXXX)"
trap 'rm -rf "$SCRATCH"' EXIT

fail() { echo "FAIL: $1"; exit 1; }
pass() { echo "ok: $1"; }

cargo build -q --manifest-path "$DEVROOT/src-tauri/Cargo.toml" --bin maleficium-mcp \
  || fail "cannot build maleficium-mcp"
[ -x "$BIN" ] || fail "sidecar missing after build: $BIN"

cp -r "$FIXTURE" "$SCRATCH/proj"
# A project holds its own package: copy the canonical file in, as a template does.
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
  ROUNDS=40
else
  ROUNDS=120
fi
export POLL_ROUNDS="$ROUNDS"

python3 - "$SCRATCH" <<'EOF'
import json, os, re, subprocess, sys, time, zlib
scratch = sys.argv[1]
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

mcp = McpClient([BIN], "interactive")
def call(name, args):
    return flat(mcp.tool(name, args))

def compile(rel, rounds=ROUNDS):
    r = call("paper", {"action": "start", "root_id": "ip", "main_rel": rel})
    job = r.get("job_id") or ""
    if not (r["ok"] and job):
        return {"status": "not-started", "log": str(r)}
    rec = {"status": "running"}
    for _ in range(rounds):
        time.sleep(3)
        rec = call("paper", {"action": "poll", "job_id": job, "tail_lines": 5})
        if rec.get("status") != "running":
            break
    return rec

g = call("session", {"root_id": "ip", "action": "grant", "root": ROOT})
check("grant project root", g["ok"] and g["path"] == ROOT, str(g))

sty = os.path.join(ROOT, "maleficium-interactive.sty")
check("the project holds the package, identical to the canonical source",
      open(sty, "rb").read() == open(os.path.join(os.environ["DEVROOT"], "embed-runtime/tex/maleficium-interactive.sty"), "rb").read())

rec = compile("main.tex")
check("fixture compiles", rec.get("status") == "success", str(rec)[:300])
pdf = (rec.get("pdf_url") or "")
check("compile reports the pdf", bool(pdf), str(rec)[:200])
outdir = os.path.dirname(pdf)
mfw = os.path.join(outdir, "main.mfw")
lines = open(mfw).read().splitlines() if os.path.isfile(mfw) else []
check("sidecar header", lines[:1] == ["mfw 1"], str(lines[:1]))
widgets = [l.split("|") for l in lines[1:] if l.startswith("widget|")]
check("sidecar lists six widgets", len(widgets) == 6, str(len(widgets)))
check("sidecar fields are complete", all(len(w) == 11 for w in widgets), str([len(w) for w in widgets]))
ids = {w[1] for w in widgets}
check("sidecar widget ids", ids == {"fig-mesh", "fig-clip", "tab-results", "fig-chart", "fig-plotly", "fig-demo"}, str(ids))
check("sidecar runtimes", {w[3] for w in widgets} == {"model@1", "video@1", "table@1", "chart@1", "plotly@1", ""}, str({w[3] for w in widgets}))
check("sidecar alts are non-empty", all(w[10].strip() for w in widgets), str([w[10] for w in widgets]))
by_id = {w[1]: w for w in widgets}
check("post-caption float captures label and figure",
      by_id["fig-mesh"][4] == "fig:mesh" and by_id["fig-mesh"][5] == "1", str(by_id["fig-mesh"][4:6]))
check("pre-caption float stays honest",
      by_id["fig-clip"][4] == "" and by_id["fig-clip"][5] == "", str(by_id["fig-clip"][4:6]))

check("widgets outside a captioned float record no label or figure",
      all(by_id[i][4] == "" and by_id[i][5] == "" for i in ("tab-results", "fig-chart", "fig-plotly", "fig-demo")),
      str({i: by_id[i][4:6] for i in ("tab-results", "fig-chart", "fig-plotly", "fig-demo")}))

def streams(pdf_path):
    data = open(pdf_path, "rb").read()
    blobs = [data]
    for m in re.finditer(rb"<<(.*?)>>\s*stream\r?\n(.*?)endstream", data, re.S):
        body = m.group(2).rstrip(b"\r\n")
        try:
            blobs.append(zlib.decompress(body))
        except zlib.error:
            blobs.append(body)
    return b"\n".join(blobs)

blob = streams(pdf)
marks = re.findall(rb"/NM\s*\(mfw:([^)]+)\)", blob)
check("pdf carries six named annotations", sorted(marks) == sorted([b"fig-mesh", b"fig-clip", b"tab-results", b"fig-chart", b"fig-plotly", b"fig-demo"]), str(marks))
uris = re.findall(rb"/URI\s*\(", blob)
check("the pdf carries no text links", not uris, str(uris))
rects = re.findall(rb"/Rect\s*\[([\d.]+) ([\d.]+) ([\d.]+) ([\d.]+)\]", blob)
check("annotation rects are well-formed", len(rects) >= 5 and all(float(a) < float(c) and float(b) < float(d) for a, b, c, d in rects), str(rects[:6]))

# The core joins the sidecar with the annotation rects: one typed list.
w = call("widget", {"action": "list", "root_id": "ip", "main_rel": "main.tex"})
check("widget list shows the compiled fixture", w["ok"], str(w)[:300])
wl = w.get("widgets") or []
check("widget list returns every widget in document order",
      # Without the per-widget mark lines both floats fit on page 1, so the
      # pre-caption clip float sorts before the inline widgets that follow.
      [x["id"] for x in wl] == ["fig-mesh", "fig-clip", "tab-results", "fig-chart", "fig-plotly", "fig-demo"],
      str([x["id"] for x in wl]))
wby = {x["id"]: x for x in wl}
# A built-in with no package hook is recorded custom and listed as itself.
src = os.path.join(os.environ["DEVROOT"], "embed-runtime/src")
BUILTINS = {d for d in os.listdir(src) if os.path.isfile(os.path.join(src, d, "runtime.json"))}
def listed_type(rec):
    name = rec[3].split("@")[0]
    return name if rec[2] == "custom" and name in BUILTINS else rec[2]
check("widget list agrees with the sidecar on type and runtime",
      all(x["type"] == listed_type(by_id[x["id"]]) and x.get("runtime", "") == by_id[x["id"]][3] for x in wl),
      str(wl)[:300])
check("widget rects are the pdf annotation rects",
      all(any(all(abs(float(r[i]) - x["rect"][k]) < 0.01 for i, k in enumerate(["x0", "y0", "x1", "y1"]))
              for r in rects) for x in wl),
      str([x["rect"] for x in wl])[:300])
check("widget pages and rects are well-formed",
      all(x["page"] >= 1 and x["rect"]["x0"] < x["rect"]["x1"] and x["rect"]["y0"] < x["rect"]["y1"] for x in wl))
check("widget sources and options are typed",
      wby["fig-mesh"]["sources"] == [{"role": "model", "path": "models/mesh.glb"}]
      and {"key": "pdfrows", "value": "2"} in wby["tab-results"]["options"]
      and wby["fig-demo"]["sources"][0]["role"] == "bundle", str(wby)[:300])
check("pre-caption widget takes its float's label and figure number",
      wby["fig-clip"].get("label") == "fig:clip" and wby["fig-clip"].get("figure") == "2", str(wby["fig-clip"]))
check("widgets outside a float list no label or figure",
      all("label" not in wby[i] and "figure" not in wby[i] for i in ("tab-results", "fig-chart", "fig-plotly", "fig-demo")),
      str({i: wby[i] for i in ("tab-results", "fig-chart", "fig-plotly", "fig-demo")})[:300])

# A sidecar that lost track of the pdf is an error, not a shorter list.
mfw_good = open(mfw).read()
open(mfw, "w").write(mfw_good + "widget|ghost|chart|chart@1|||house|p.png|spec=a.json|height=1pt|Ghost\n")
ws = call("widget", {"action": "list", "root_id": "ip", "main_rel": "main.tex"})
check("stale sidecar is an error naming the id",
      not ws["ok"] and "ghost" in ws["error"] and "recompile" in ws["error"], str(ws)[:300])
os.remove(mfw)
wm = call("widget", {"action": "list", "root_id": "ip", "main_rel": "main.tex"})
check("missing sidecar beside an annotated pdf is an error",
      not wm["ok"] and "no widget sidecar" in wm["error"], str(wm)[:300])
open(mfw, "w").write(mfw_good)
wn = call("widget", {"action": "list", "root_id": "ip", "main_rel": "bad-id.tex"})
check("widget list before any compile is an error", not wn["ok"] and "compile it first" in wn["error"], str(wn)[:300])
wu = call("widget", {"action": "list", "root_id": "nope", "main_rel": "main.tex"})
check("widget list refuses unknown roots", not wu["ok"], str(wu)[:200])
wtool = next((t for t in mcp.request("tools/list")["result"]["tools"] if t["name"] == "widget"), {})
check("widget is advertised read-only and idempotent",
      (wtool.get("annotations") or {}).get("readOnlyHint") is True
      and (wtool.get("annotations") or {}).get("idempotentHint") is True, str(wtool)[:300])
import shutil
if shutil.which("mutool"):
    txt = subprocess.run(["mutool", "draw", "-F", "txt", "-o", "-", pdf],
                         capture_output=True).stdout.decode("utf-8", "replace")
    check("no bundle url in the text", "example.org/papers/demo" not in txt, txt[-300:])
    check("no interactive mark in the text", "Interactive version" not in txt, txt[-300:])
    check("table keeps the header and two rows",
          "alpha" in txt and "beta" in txt, txt[:200])
    check("table drops rows past pdfrows",
          "gamma" not in txt and "delta" not in txt, txt[:200])
else:
    print("skip: table row text needs mutool draw (absent)")

for bad_doc, want in [("bad-duplicate.tex", "Duplicate widget id"),
                      ("bad-id.tex", "must match [a-z0-9]"),
                      ("bad-missing.tex", "not found"),
                      ("bad-noalt.tex", "alt= is required"),
                      ("bad-builtin-option.tex", "table widgets take no option `zoom'"),
                      ("bad-builtin-comma.tex", "character `,' is not allowed in columns"),
                      ("bad-origins.tex", "framedomains= `http://a.example.org' is malformed"),
                      ("bad-origins-type.tex", "framedomains= does not apply to video widgets"),
                      ("bad-size.tex", "size= `large' is malformed"),
                      # \interactiveruntime: one document per .sty message.
                      ("bad-runtime-missing.tex", "\\interactiveruntime needs runtime=<name>@<major>"),
                      ("bad-runtime-ref.tex", "runtime= `Stl_Viewer' must be <name>@<major>: a lowercase letter, 1 to 39 letters, digits or dashes, then @ and a major version 1 to 9999"),
                      ("bad-runtime-reserved.tex", "runtime name `html' is reserved"),
                      ("bad-runtime-reserved-prefix.tex", "runtime name `maleficium-x' is reserved"),
                      ("bad-runtime-noalt.tex", "alt= is required"),
                      ("bad-runtime-missing-file.tex", "File `figures/no-such.png' not found"),
                      ("bad-runtime-source.tex", "sources= entry `figures/runtime-texture.png' must be role=path"),
                      ("bad-runtime-role.tex", "source role `Tex' must be a lowercase letter then up to 15 letters or digits, and not primary"),
                      ("bad-runtime-role-primary.tex", "source role `primary' must be a lowercase letter then up to 15 letters or digits, and not primary"),
                      ("bad-runtime-source-missing.tex", "File `figures/no-such.png' not found"),
                      ("bad-runtime-novalue.tex", "option `autorotate' needs a value: write autorotate=..."),
                      ("bad-runtime-reserved-key.tex", "option key `inline' is an argument of \\interactiveruntime, not a runtime option"),
                      ("bad-runtime-key.tex", "option key `Color' must be a lowercase letter then up to 23 letters or digits"),
                      ("bad-runtime-comma.tex", "character `,' is not allowed in color"),
                      ("bad-runtime-comma-path.tex", "character `,' is not allowed in tex"),
                      ("bad-runtime-bar.tex", "character `|' is not allowed"),
                      # Live equations: one document per .sty message.
                      ("bad-liveeq-implicit.tex", "implicit multiplication is not allowed in `2k'"),
                      ("bad-liveeq-name.tex", "unknown name 'q' in `q+1'"),
                      ("bad-liveeq-range.tex", "default 3 is outside [0,2]"),
                      ("bad-liveeq-noparam.tex", "declares or uses no param"),
                      ("bad-liveeq-outside.tex", "\\liveresult is only allowed inside liveequation"),
                      ("bad-liveeq-undefined.tex", "is undefined at the defaults: `ln(k)'"),
                      # Reader flags: one document per .sty message.
                      ("bad-contents.tex", "Contents flag `sideways' must be left, margin, top, inline or off"),
                      ("bad-pdfnote.tex", "Reader pdf note flag `sideways' must be on or off"),
                      ("bad-measure.tex", "Measure flag `huge' must be narrow, default, wide or full")]:
    fr = compile(bad_doc, rounds=15)
    flog = (fr.get("log") or "") + "\n" + "\n".join(fr.get("lines") or [])
    check(f"{bad_doc} fails", fr.get("status") == "failed", str(fr)[:200])
    check(f"{bad_doc} names the cause", want in flog, flog[:300])
    check(f"{bad_doc} writes no pdf", not fr.get("pdf_url"), str(fr.get("pdf_url")))

# A live equation compiles to its values at the defaults and records itself,
# its params and its results; a result undefined somewhere in a param's
# range warns. The widget list reads the records with the widgets.
# The first documents with math: a TeX cache that predates them fetches the
# math fonts online here, so they get the full poll budget.
lr = compile("liveeq.tex")
check("live equation document compiles", lr.get("status") == "success", str(lr)[:200])
lmfw = os.path.join(os.path.dirname(lr.get("pdf_url") or ""), "liveeq.mfw")
llines = open(lmfw).read().splitlines() if os.path.isfile(lmfw) else []
check("live equation sidecar lines are exact",
      [l for l in llines if l.split("|")[0] in ("liveeq", "param", "result")] == [
          "liveeq|eq-decay|eq:decay|1|inline|Exponential decay with a live rate k",
          "param|eq-decay|k|0.5|0|2|0.05|2|0.50",
          "result|eq-decay|1|1|22.3|100*exp(-3*k)",
          "liveeq|eq-2|||inline|",
          "param|eq-2|x|1|0|10|1|0|1",
          "result|eq-2|1|2|0.00|ln(x)"],
      str(llines)[:400])
# Warnings are read from the TeX log beside the sidecar: the poll returns
# only the tail.
ltex = os.path.join(os.path.dirname(lmfw), "liveeq.log")
llog = open(ltex, errors="replace").read() if os.path.isfile(ltex) else ""
check("a result undefined in its range warns", "result 1 of eq-2 is undefined at x = 0" in llog, ltex)
check("a result that outgrows its static value warns",
      "result 1 of eq-decay shows 100.0" in llog, ltex)
lw = call("widget", {"action": "list", "root_id": "ip", "main_rel": "liveeq.tex"})
check("the widget list reads live equation records", lw["ok"], str(lw)[:300])
cr = compile("liveeq-chained.tex")
check("a formula only the app refuses still compiles", cr.get("status") == "success", str(cr)[:200])
cw = call("widget", {"action": "list", "root_id": "ip", "main_rel": "liveeq-chained.tex"})
check("the widget list refuses it, naming why",
      not cw["ok"] and "chained comparisons are not allowed" in cw.get("error", ""), str(cw)[:300])

pr = compile("plain.tex", rounds=20)
check("package-free document compiles", pr.get("status") == "success", str(pr)[:200])
wp = call("widget", {"action": "list", "root_id": "ip", "main_rel": "plain.tex"})
check("package-free document lists no widgets", wp["ok"] and wp.get("widgets") == [], str(wp)[:200])

# A custom runtime widget compiles with no runtimes/ folder in the project and
# writes exactly one sidecar line: type custom, the main argument under the
# reserved role primary, option values verbatim.
rr = compile("runtime.tex", rounds=20)
check("custom runtime document compiles with no runtimes/ folder",
      rr.get("status") == "success" and not os.path.exists(os.path.join(ROOT, "runtimes")), str(rr)[:200])
rmfw = os.path.join(os.path.dirname(rr.get("pdf_url") or ""), "runtime.mfw")
rlines = open(rmfw).read().splitlines() if os.path.isfile(rmfw) else []
check("custom runtime sidecar line is exact",
      [l for l in rlines if l.startswith("widget|")] == [
          "widget|fig-part|custom|stl-viewer@1|||house|figures/runtime-poster.png"
          "|primary=models/mesh.glb,texture=figures/runtime-texture.png,labels=data/results.csv"
          "|height=170.71652pt,color=accent,autorotate=true,expr=a=b,ratio=0.5|Orbitable flange"],
      str(rlines)[:400])

# poster= is optional for a custom runtime: without one the document still
# compiles, records an empty poster field, and the pdf shows a placeholder
# until the runtime is approved and proposes one.
nr = compile("runtime-noposter.tex", rounds=20)
check("custom runtime without poster= compiles",
      nr.get("status") == "success", str(nr)[:200])
nmfw = os.path.join(os.path.dirname(nr.get("pdf_url") or ""), "runtime-noposter.mfw")
nlines = open(nmfw).read().splitlines() if os.path.isfile(nmfw) else []
check("custom runtime without poster= records an empty poster field",
      [l for l in nlines if l.startswith("widget|")] == [
          "widget|fig-noposter|custom|stl-viewer@1|||house||primary=models/mesh.glb"
          "|height=170.71652pt|Orbitable flange"],
      str(nlines)[:400])

# A built-in macro passes the options its runtime.json declares through to
# the sidecar, as written; the widget list checks and keeps them, and a
# value of the wrong type fails the list, naming the option.
br = compile("builtin-options.tex", rounds=20)
check("built-in runtime options compile", br.get("status") == "success", str(br)[:200])
bw = call("widget", {"action": "list", "root_id": "ip", "main_rel": "builtin-options.tex"})
bby = {w["id"]: {o["key"]: o["value"] for o in w["options"]} for w in bw.get("widgets", [])} if bw["ok"] else {}
check("video options ride to the widget list",
      bby.get("fig-loop", {}).get("loop") == "true" and bby["fig-loop"].get("muted") == "true", str(bby)[:300])
check("table options ride to the widget list as written",
      {k: bby.get("tab-sorted", {}).get(k) for k in ("pdfrows", "sort", "columns", "format", "maxrows")}
      == {"pdfrows": "2", "sort": "score desc", "columns": "name;score", "format": "score=fixed:1", "maxrows": "3"},
      str(bby)[:300])
tr = compile("builtin-option-type.tex", rounds=20)
check("a mistyped built-in option still compiles", tr.get("status") == "success", str(tr)[:200])
tw = call("widget", {"action": "list", "root_id": "ip", "main_rel": "builtin-option-type.tex"})
check("...and the widget list names it",
      not tw["ok"] and "fig-yes" in tw["error"] and "option loop=`yes` is not a boolean" in tw["error"], str(tw)[:300])
# A hookless built-in takes any key the package lets through; its runtime
# refuses what it does not declare when the widget is listed.
for doc, want in [("bad-option.tex", "runtime model@1 has no option `zoom`"),
                  ("bad-param.tex", "camera")]:
    r = compile(doc, rounds=20)
    check(f"{doc} compiles", r.get("status") == "success", str(r)[:200])
    w = call("widget", {"action": "list", "root_id": "ip", "main_rel": doc})
    check(f"...and the widget list refuses it", not w["ok"] and want in w["error"], str(w)[:300])

mcp.p.kill()
sys.exit(1 if fails else 0)
EOF
driver_status=$?
[ "$driver_status" -eq 0 ] || fail "interactive run failed"

cd "$ROOT"
new="$(git status --porcelain)"
[ -z "$new" ] || fail "unexpected project writes: $new"
pass "porcelain shows no project writes"

echo ""
echo "INTERACTIVE PROOFS COMPLETE: live MCP run green."
echo "  root: $ROOT"
