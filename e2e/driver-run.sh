#!/bin/bash
# Driver-driven run over stdio MCP. Spawns `maleficium-cli --mcp`, scripts
# grant -> compile -> poll -> synctex -> delete -> undo over JSON-RPC against
# a scratch copy of e2e/fixtures/simple/, then asserts porcelain discipline +
# artifact homes.
#
# A second half runs heavy documents: a 1000-file folder, cancelling a
# 3000-page compile, and render budgets (PDF load, page render, peak memory)
# with the preview's pdf.js. Heavy fixtures come from src/test/make-fixture.ts
# and are reused from DRIVER_FIXTURES. DRIVER_LOG sets the JSONL run log,
# WARM_ONLY=1 stops after the first compile, POLL_ROUNDS bounds polling, and
# MCP_ROOT_OVERRIDE drives an existing folder in place. The render budgets
# need pdfjs-dist's optional @napi-rs/canvas; without it they print skip:.
set -euo pipefail

DEVROOT="$(cd "$(dirname "$0")/.." && pwd)"
# Honor a shared target dir (e.g. worktree runs reuse the main checkout's
# build cache via CARGO_TARGET_DIR): the binary lives where cargo put it.
BIN="${CARGO_TARGET_DIR:-$DEVROOT/target}/debug/maleficium-cli"
FIXTURE="$DEVROOT/e2e/fixtures/simple"
SCRATCH="$(mktemp -d /tmp/maleficium-driver-XXXXXX)"
trap 'rm -rf "$SCRATCH"' EXIT

fail() { echo "FAIL: $1"; exit 1; }
pass() { echo "ok: $1"; }

# Build what this checkout says, never trust a leftover binary: a pinned
# worktree run otherwise drives whatever server the target dir last held.
# A no-op when fresh.
cargo build -q --manifest-path "$DEVROOT/Cargo.toml" -p mfw-cli --bin maleficium-cli \
  || fail "cannot build maleficium-cli"
[ -x "$BIN" ] || fail "maleficium-cli missing after build: $BIN"

if [ -n "${MCP_ROOT_OVERRIDE:-}" ]; then
  # Drive a caller-owned tree in place (e.g. pre-warming the engine
  # cache the app will open). Porcelain baseline is taken as-is.
  ROOT="$MCP_ROOT_OVERRIDE"
  [ -d "$ROOT" ] || fail "override root missing: $ROOT"
  cd "$ROOT"
  if [ ! -d .git ]; then git init -q; git add -A; git -c user.email=driver@local -c user.name=driver commit -qm "fixture"; fi
else
  cp -r "$FIXTURE" "$SCRATCH/proj"
  cd "$SCRATCH/proj"
  git init -q
  git add -A
  git -c user.email=driver@local -c user.name=driver commit -qm "fixture"
  ROOT="$SCRATCH/proj"
fi
porcelain() { git status --porcelain; }
[[ -z "$(porcelain)" ]] || fail "fixture repo not clean at start"

export MCP_BIN="$BIN" MCP_ROOT="$ROOT"
export DEVROOT

# The app cache home holds the engine cache (TECTONIC_CACHE_DIR) and the
# output shards: keep it in OS tmp, reused across runs so only the first run
# pays the cold bundle download.
export XDG_CACHE_HOME="${DRIVER_CACHE:-${TMPDIR:-/tmp}/maleficium-driver-cache-$(id -u)}"
# App data (trash, readiness records) is per run: the scratch dir holds it.
export XDG_DATA_HOME="$SCRATCH/data"
ENGINE_RS="$DEVROOT/src-tauri/core/src/engine.rs"
BUNDLE_DIGEST="$(sed -n 's/^pub const BUNDLE_DIGEST: &str = "\([0-9a-f]*\)";/\1/p' "$ENGINE_RS")"
[ -n "$BUNDLE_DIGEST" ] || fail "pinned bundle digest not found in $ENGINE_RS"
export ENGINE_CACHE="$XDG_CACHE_HOME/io.github.wahahayes.maleficium/maleficium-tectonic/$BUNDLE_DIGEST"
export BUNDLE_DIGEST
# A cold cache means the first compile downloads the bundle's support files
# (minutes, not seconds): give that compile a longer poll budget.
if [ -f "$ENGINE_CACHE/bundles/data/$BUNDLE_DIGEST.index" ]; then COLD_ROUNDS=30; else COLD_ROUNDS=90; fi
export COLD_ROUNDS

# Heavy fixtures are generated megabytes: they live only in OS tmp (RULES §4)
# and are rebuilt from src/test/fixtures.ts whenever they are absent.
FIXTURES="${DRIVER_FIXTURES:-${TMPDIR:-/tmp}/maleficium-driver-fixtures-$(id -u)}"
PAGES_ROOT="$FIXTURES/pages"
TREE_ROOT="$FIXTURES/tree"
export PAGES_ROOT TREE_ROOT
if [ ! -f "$PAGES_ROOT/doc.tex" ] || [ ! -f "$TREE_ROOT/main.tex" ]; then
  echo "generating heavy fixtures under $FIXTURES (3000pp + 1000 files)"
  GEN="$SCRATCH/gen"
  mkdir -p "$GEN"
  (cd "$DEVROOT" && ./node_modules/.bin/tsc --ignoreConfig src/test/make-fixture.ts \
    --outDir "$GEN" --module commonjs --target es2022 --skipLibCheck \
    --esModuleInterop --types node)
  node "$GEN/make-fixture.js" pages 3000 "$PAGES_ROOT" >/dev/null
  node "$GEN/make-fixture.js" flat 1000 "$TREE_ROOT" >/dev/null
fi

# Render budget probe: replicates the preview's load + render timings headlessly
# (same pdf.js build, same viewport formula) and reports one JSON line.
PDF_PROBE="$SCRATCH/pdf-probe.mjs"
export PDF_PROBE
cat > "$PDF_PROBE" <<'PROBE'
const [devroot, pdfPath] = process.argv.slice(2);
const { readFileSync } = await import('node:fs');
// @napi-rs/canvas is an OPTIONAL dependency of pdfjs-dist: present on a full
// npm install, absent with --no-optional or on platforms without a prebuilt
// binary. Without it pdfjs cannot even polyfill DOMMatrix headlessly, so both
// imports live inside the skip guard: skip with a stated reason instead of
// failing the whole driver run.
let pdfjs, createCanvas;
try {
  pdfjs = await import(`file://${devroot}/node_modules/pdfjs-dist/legacy/build/pdf.mjs`);
  ({ createCanvas } = await import(`file://${devroot}/node_modules/@napi-rs/canvas/index.js`));
} catch (e) {
  process.stdout.write(
    JSON.stringify({
      skipped:
        'Render budgets need pdfjs-dist with its @napi-rs/canvas optional dependency (' +
        String((e && e.message) || e).slice(0, 160) +
        ')',
    }) + '\n',
  );
  process.exit(0);
}
pdfjs.GlobalWorkerOptions.workerSrc = `${devroot}/node_modules/pdfjs-dist/legacy/build/pdf.worker.mjs`;

// Load window matches the `pdf loaded N pages in Xms` stream line: bytes in,
// document open, page count known.
const t0 = Date.now();
const data = new Uint8Array(readFileSync(pdfPath));
const doc = await pdfjs.getDocument({
  data,
  useSystemFonts: true,
  standardFontDataUrl: `${devroot}/node_modules/pdfjs-dist/standard_fonts/`,
}).promise;
const loadMs = Date.now() - t0;

// Render window matches `page N rendered in Xms`: raster plus text layer, at
// the shell-width scale the preview uses (dpr folded in, 1 backing px per CSS px).
const CSS_WIDTH = 820;
async function renderPage(n) {
  const page = await doc.getPage(n);
  const probe = page.getViewport({ scale: 1 });
  const viewport = page.getViewport({ scale: CSS_WIDTH / Math.max(1, probe.width) });
  const canvas = createCanvas(Math.floor(viewport.width), Math.floor(viewport.height));
  const ctx = canvas.getContext('2d');
  const t1 = Date.now();
  await page.render({ canvasContext: ctx, canvas, viewport }).promise;
  await page.getTextContent();
  return Date.now() - t1;
}
const firstMs = await renderPage(1);
const lastMs = await renderPage(doc.numPages);

process.stdout.write(
  JSON.stringify({
    pages: doc.numPages,
    load_ms: loadMs,
    render_first_ms: firstMs,
    render_last_ms: lastMs,
    rss_mb: Math.round(process.resourceUsage().maxRSS / 1024),
  }) + '\n',
);
PROBE

export DRIVER_LOG="${DRIVER_LOG:-/tmp/maleficium-driver-log.jsonl}"
python3 - "$SCRATCH" <<'EOF'
import json, os, subprocess, sys, tempfile, time
scratch = sys.argv[1]
BIN = os.environ["MCP_BIN"]
ROOT = os.environ["MCP_ROOT"]
LOG = os.environ["DRIVER_LOG"]
WARM_ONLY = os.environ.get("WARM_ONLY") == "1"
ROUNDS = int(os.environ.get("POLL_ROUNDS", os.environ["COLD_ROUNDS"]))
fails = []
logf = open(LOG, "w")
def check(name, cond, detail="", ms=None):
    print(("ok: " if cond else "FAIL: ") + name + (f" ({detail})" if detail and not cond else ""))
    rec = {"check": name, "pass": bool(cond), "detail": str(detail)[:300]}
    if ms is not None:
        rec["ms"] = round(ms)
    logf.write(json.dumps(rec) + "\n"); logf.flush()
    if not cond:
        fails.append(name)

sys.path.insert(0, os.path.join(os.environ["DEVROOT"], "e2e"))
from mcp_client import McpClient

def flat(result):
    # Tool failures are isError results with the reason as text; successes
    # carry the record as structuredContent. Flatten both into one dict.
    ok, r = result
    return {"ok": True, **r} if ok else {"ok": False, "error": r}

mcp = McpClient([BIN, "--mcp"], "driver")
p = mcp.p
def call(name, args):
    return flat(mcp.tool(name, args))

g = call("session", {"root_id": "drv", "action": "grant", "root": ROOT})
check("grant project root", g["ok"] and g["path"] == ROOT, str(g))

e = call("file", {"root_id": "drv", "action": "read", "rel": "../outside.tex"})
check("escape fails closed", not e["ok"], str(e))

r = call("paper", {"action": "start", "root_id": "drv", "main_rel": "main.tex"})
job = (r.get("job_id") or "")
check("compile starts", r["ok"] and bool(job), str(r))
t0 = time.time()
polls = 0
sc = {"status": "running"}
for _ in range(ROUNDS):
    time.sleep(4)
    polls += 1
    sc = call("paper", {"action": "poll", "job_id": job, "tail_lines": 3})
    if sc.get("status") != "running":
        break
compile_ms = (time.time() - t0) * 1000
check("compile succeeds", sc.get("status") == "success", str(sc)[:200], ms=compile_ms)
check("paper start names the main file it compiles", r.get("main_rel") == "main.tex", str(r))
prog = sc.get("progress") or {}
check("paper poll reports the phase reached and downloads", prog.get("phase") in ("writing", "xdvipdfmx", "tex") and isinstance(prog.get("fetched"), int), str(prog))
again = [call("paper", {"action": "poll", "job_id": job, "tail_lines": 3}).get("status") for _ in range(3)]
check("a finished compile answers later polls the same", again == [sc.get("status")] * 3, str(again))
check("compile polls bounded", polls < ROUNDS, f"{polls} polls")
if WARM_ONLY:
    logf.close()
    p.kill()
    sys.exit(0)
EC = os.environ["ENGINE_CACHE"]
pinned = os.path.join(EC, "bundles", "hashes", "https,58,,47,,47,data1b.fullyjustified.net,47,tlextras-2022.0r0.tar")
check("engine cache is app-owned under OS tmp", EC.startswith(tempfile.gettempdir()) and os.path.isdir(EC), EC)
check("compile resolved the pinned bundle", os.path.isfile(pinned) and open(pinned).read().strip() == os.environ["BUNDLE_DIGEST"], pinned)
st1 = call("paper", {"action": "output", "root_id": "drv", "main_rel": "main.tex"}).get("stamp")
check("output stamp names the compiled pdf", bool(st1) and st1.get("bytes", 0) > 0, str(st1))
time.sleep(1.1)
rj = call("paper", {"action": "start", "root_id": "drv", "main_rel": "main.tex"}).get("job_id") or ""
for _ in range(30):
    time.sleep(1)
    if call("paper", {"action": "poll", "job_id": rj, "tail_lines": 1}).get("status") != "running":
        break
st2 = call("paper", {"action": "output", "root_id": "drv", "main_rel": "main.tex"}).get("stamp")
check("an MCP recompile moves the output stamp (what the app polls)", bool(st2) and st2 != st1, f"{st1} -> {st2}")
pdf = sc.get("pdf_url") or ""
check("pdf outside project", pdf and not pdf.startswith(ROOT), pdf)
import os as _os
check("pdf exists", bool(pdf) and _os.path.exists(pdf), pdf)

fw = call("sync_view", {"root_id": "drv", "action": "forward", "main_rel": "main.tex", "tex_rel": "main.tex", "line": 10})
check("forward query", fw["ok"] and (fw.get("page") or 0) >= 1, str(fw)[:120])

iv = call("sync_view", {"root_id": "drv", "action": "inverse", "main_rel": "main.tex", "page": 1, "x": 100, "y": 600})
ivh = iv
check("inverse query", iv["ok"] and (ivh.get("line") or 0) >= 1, str(iv)[:120])
check("inverse hit is root-relative", bool(ivh.get("relPath")) and not ivh["relPath"].startswith("/"), str(ivh))

sn = call("sync_view", {"root_id": "drv", "action": "snippet", "main_rel": "main.tex", "tex_rel": "main.tex", "line": 10})
check("sync_view snippet places a source line", sn["ok"] and sn.get("page", 0) >= 1 and sn.get("region") and (sn.get("source") or {}).get("rel") == "main.tex", str(sn)[:200])
check("sync_view snippet sends no image unless asked", sn["ok"] and sn.get("image") is None, str(sn.get("image")))
import base64 as _b64
raw = mcp.request("tools/call", {"name": "sync_view", "arguments": {"root_id": "drv", "action": "snippet", "main_rel": "main.tex", "label": "fig:diagram", "with_image": True}})["result"]
blocks = raw.get("content") or []
img = next((b for b in blocks if b.get("type") == "image"), None)
png = _b64.b64decode(img["data"]) if img else b""
meta = (raw.get("structuredContent") or {}).get("image") or {}
check("sync_view snippet with_image returns a png of the label's region", not raw.get("isError") and img and img.get("mimeType") == "image/png" and png[:8] == b"\x89PNG\r\n\x1a\n" and meta.get("bytes") == len(png), str(meta))
check("sync_view snippet structure is root-relative", ROOT not in json.dumps(raw.get("structuredContent")), json.dumps(raw.get("structuredContent"))[:200])
pg = call("sync_view", {"root_id": "drv", "action": "snippet", "main_rel": "main.tex", "page": 1, "with_image": True})
fl = call("sync_view", {"root_id": "drv", "action": "snippet", "main_rel": "main.tex", "label": "fig:diagram"})
fi = call("sync_view", {"root_id": "drv", "action": "snippet", "main_rel": "main.tex", "tex_rel": "main.tex", "line": 32})
check("a label lands where its figure is, not on the page body", fl["ok"] and fi["ok"] and fl["page"] == fi["page"] and (fl.get("region") or {}).get("height", 999) < 400, str(fl.get("region")) + " vs " + str(fi.get("region")))
check("sync_view snippet renders a whole page", pg["ok"] and pg.get("region") is None and (pg.get("image") or {}).get("height", 0) > 1000, str(pg.get("image")))
two = call("sync_view", {"root_id": "drv", "action": "snippet", "main_rel": "main.tex", "page": 1, "label": "fig:diagram"})
check("sync_view snippet refuses two targets", not two["ok"] and "exactly one target" in two.get("error", ""), str(two))

tl = mcp.request("tools/list")["result"]["tools"]
ui_of = {t["name"]: (t.get("_meta") or {}).get("ui") for t in tl}
check("only the sync tools and paper carry a View", sorted(k for k, v in ui_of.items() if v) == ["paper", "sync_render", "sync_view"], str(sorted(k for k, v in ui_of.items() if v)))
check("paper names the dashboard and stays model-callable", ui_of["paper"] == {"resourceUri": "ui://maleficium/compile/v1", "visibility": ["model", "app"]}, str(ui_of["paper"]))
check("paper is the only compile-flow tool with a View", [k for k, v in ui_of.items() if v and "compile" in (v.get("resourceUri") or "")] == ["paper"], str(ui_of))
dash = mcp.request("resources/read", {"uri": "ui://maleficium/compile/v1"})["result"]["contents"][0]
check("the dashboard is served as an MCP App html page", dash["mimeType"] == "text/html;profile=mcp-app" and dash["text"].lstrip().lower().startswith("<!doctype html>") and (dash.get("_meta") or {}).get("ui", {}).get("prefersBorder") is True and "csp" not in (dash.get("_meta") or {}).get("ui", {}), str(dash)[:160])
check("the dashboard is self-contained", "src=\"http" not in dash["text"] and "href=\"http" not in dash["text"] and "@import" not in dash["text"])
check("an unknown version of the dashboard is refused", "error" in mcp.request("resources/read", {"uri": "ui://maleficium/compile/v2"}))
check("sync_view names its View and stays model-callable", ui_of["sync_view"]["resourceUri"] == "ui://maleficium/snippet/v1" and "model" in ui_of["sync_view"]["visibility"], str(ui_of["sync_view"]))
check("sync_render is app-only", ui_of["sync_render"]["visibility"] == ["app"], str(ui_of["sync_render"]))
view = mcp.request("resources/read", {"uri": "ui://maleficium/snippet/v1"})["result"]["contents"][0]
check("the View is served as an MCP App html page", view["mimeType"] == "text/html;profile=mcp-app" and view["text"].lstrip().lower().startswith("<!doctype html>") and (view.get("_meta") or {}).get("ui", {}).get("prefersBorder") is True and "csp" not in (view.get("_meta") or {}).get("ui", {}), str(view)[:160])
check("the View is self-contained", "src=\"http" not in view["text"] and "href=\"http" not in view["text"] and "@import" not in view["text"])
check("an unknown ui resource is refused", "error" in mcp.request("resources/read", {"uri": "ui://maleficium/nope/v1"}))
check("Views stay out of resources/list", mcp.request("resources/list")["result"].get("resources") == [])
sr = mcp.request("tools/call", {"name": "sync_render", "arguments": {"root_id": "drv", "action": "render", "main_rel": "main.tex", "page": 1, "scale": 1}})["result"]
srimg = next((b for b in sr.get("content") or [] if b.get("type") == "image"), None)
check("sync_render returns the page as a png", not sr.get("isError") and srimg and _b64.b64decode(srimg["data"])[:8] == b"\x89PNG\r\n\x1a\n" and ROOT not in json.dumps(sr.get("structuredContent")), str(sr.get("structuredContent")))
sr2 = mcp.request("tools/call", {"name": "sync_render", "arguments": {"root_id": "drv", "action": "render", "main_rel": "main.tex", "page": 999}})["result"]
check("sync_render refuses a page past the end", sr2.get("isError") is True, str(sr2)[:160])

st = call("structure", {"root_id": "drv", "action": "file_graph", "main_rel": "main.tex"})
st_files = {f["rel"]: f["exists"] for f in (st.get("files") or [])}
check("file graph walks inputs", st["ok"] and st_files.get("chapters/method.tex") is True and st_files.get("chapters/background.tex") is True, str(st)[:200])
check("structure is disk-sourced + revisioned", st.get("source") == "disk" and len(st.get("revision") or "") == 16, str(st)[:120])
check("structure paths are root-relative", ROOT not in json.dumps(st), json.dumps(st)[:200])
ol = call("structure", {"root_id": "drv", "action": "outline", "rel": "main.tex"})
check("outline lists sections", ol["ok"] and any(e["kind"] == "section" and e["title"] == "Introduction" for e in ol.get("entries") or []), str(ol)[:200])
lrf = call("structure", {"root_id": "drv", "action": "labels_refs", "main_rel": "main.tex"})
check("refs resolve", lrf["ok"] and any(r["key"] == "fig:diagram" and r["resolved"] for r in lrf.get("refs") or []), str(lrf)[:200])
ci = call("structure", {"root_id": "drv", "action": "citations", "main_rel": "main.tex"})
check("cites resolve against refs.bib", ci["ok"] and any(c["key"] == "knuth1984texbook" and c["resolved"] for c in ci.get("cites") or []), str(ci)[:200])
dg = call("paper", {"action": "diagnostics", "root_id": "drv", "main_rel": "main.tex"})
check("diagnostics after a clean compile", dg["ok"] and ROOT not in json.dumps(dg), str(dg)[:200])
esc = call("structure", {"root_id": "drv", "action": "outline", "rel": "../outside.tex"})
check("structure escape is a tool error", not esc["ok"] and "forbidden" in esc.get("error", ""), str(esc))

d0 = call("file_mutate", {"root_id": "drv", "action": "delete", "rel": "chapters/method.tex"})
check("delete needs confirm", not d0["ok"] and "confirm" in (d0.get("error") or ""), str(d0))
abs_target = ROOT + "/chapters/method.tex"
d1 = call("file_mutate", {"root_id": "drv", "action": "delete", "rel": "chapters/method.tex", "confirm": abs_target})
trash = d1.get("trash_path") or ""
check("delete trashes", d1["ok"] and bool(trash), str(d1))
check("trash outside project", trash and not trash.startswith(ROOT), trash)

u = call("file_mutate", {"root_id": "drv", "action": "undo", "trash_path": trash})
check("undo restores", u["ok"] and u.get("path", "").endswith("chapters/method.tex"), str(u))

with open(ROOT + "/fail.tex", "w") as f:
    f.write("\\documentclass{article}\n\\begin{document}\n\\badcommand\n\\end{document}\n")
fr = call("paper", {"action": "start", "root_id": "drv", "main_rel": "fail.tex"})
fjob = (fr.get("job_id") or "")
check("failure compile starts", fr["ok"] and bool(fjob), str(fr))
ft0 = time.time()
fsc = {"status": "running"}
for _ in range(30):
    time.sleep(4)
    fsc = call("paper", {"action": "poll", "job_id": fjob, "tail_lines": 5})
    if fsc.get("status") != "running":
        break
fail_ms = (time.time() - ft0) * 1000
flog = (fsc.get("log") or "") + "\n" + "\n".join(fsc.get("lines") or [])
check("failure reports failed", fsc.get("status") == "failed", str(fsc)[:200], ms=fail_ms)
check("failure names the cause", "Undefined control sequence" in flog, flog[:200])
check("failure writes no pdf", not fsc.get("pdf_url"), str(fsc.get("pdf_url")))
fd = call("paper", {"action": "diagnostics", "root_id": "drv", "main_rel": "fail.tex"})
fdd = fd.get("diagnostics") or []
check("failure diagnostics are structured", fd["ok"] and any(d.get("path") == "fail.tex" and d["line"] == 3 and d["severity"] == "error" for d in fdd), str(fd)[:300])
_os.remove(ROOT + "/fail.tex")

# ---- export: pdf copy and source zip, always outside the project ----
import zipfile
xp = os.path.join(scratch, "export")
os.makedirs(xp, exist_ok=True)
ep = call("export_write", {"root_id": "drv", "action": "pdf", "main_rel": "main.tex", "dest": xp + "/paper.pdf"})
check("export pdf copies the compiled bytes", ep["ok"] and open(xp + "/paper.pdf", "rb").read() == open(pdf, "rb").read() and ep.get("bytes") == os.path.getsize(pdf), str(ep)[:200])
ez = call("export_write", {"root_id": "drv", "action": "zip", "dest": xp + "/proj.zip"})
names = sorted(zipfile.ZipFile(xp + "/proj.zip").namelist()) if ez["ok"] else []
want = sorted(subprocess.run(["git", "ls-files"], cwd=ROOT, capture_output=True, text=True).stdout.split())
check("export zip holds exactly the sources (a standard reader agrees)", names == want and zipfile.ZipFile(xp + "/proj.zip").testzip() is None, f"{len(names)} vs {len(want)}: {sorted(set(names) ^ set(want))[:5]}")
check("export zip leaves out outputs, trash and dot files", not any(n.endswith((".aux", ".log", ".pdf")) or n.startswith(".") or "/." in n for n in names), str(names[:10]))
ei = call("export_write", {"root_id": "drv", "action": "zip", "dest": ROOT + "/inside.zip"})
check("export into the project is refused", not ei["ok"] and "inside the project" in ei.get("error", "") and not os.path.exists(ROOT + "/inside.zip"), str(ei))

# ---- templates: every bundled template (and the welcome tour) compiles ----
tl = call("scaffold", {"action": "list"})
tids = [t["id"] for t in tl.get("templates") or [] if not t.get("user")]
check("templates list the bundled set, not the welcome tour", tl["ok"] and set(["article", "report", "book", "letter", "beamer", "assignment", "cv", "resume", "journal"]) <= set(tids) and "welcome" not in tids, str(tids))
tp = os.path.join(scratch, "from-templates")
os.makedirs(tp, exist_ok=True)
bad = []
for tid in tids + ["welcome"]:
    nc = call("scaffold", {"action": "create", "template": tid, "parent_dir": tp, "name": tid})
    if not nc["ok"]:
        bad.append(f"{tid}: {nc.get('error')}")
        continue
    g = call("session", {"root_id": "tpl-" + tid, "action": "grant", "root": nc["root"]})
    j = call("paper", {"action": "start", "root_id": "tpl-" + tid, "main_rel": nc["main"]}).get("job_id") or ""
    rec = {"status": "running"}
    for _ in range(15):
        rec = call("paper", {"action": "poll", "job_id": j, "tail_lines": 5, "wait_ms": 20000})
        if rec.get("status") != "running":
            break
    if rec.get("status") != "success" or not os.path.exists(rec.get("pdf_url") or ""):
        bad.append(f"{tid}: {rec.get('status')} {rec.get('missing')} {str(rec.get('log'))[:160]}")
check("every bundled template and the welcome tour compiles to a pdf", not bad, "; ".join(bad))
again = call("scaffold", {"action": "create", "template": "article", "parent_dir": tp, "name": "article"})
check("a template never writes into a folder that is in use", not again["ok"] and "not empty" in again.get("error", ""), str(again))
rel = call("scaffold", {"action": "create", "template": "beamer", "parent_dir": "talks", "name": "beamer"})
check("a relative parent folder is refused and nothing lands in the working directory", not rel["ok"] and "absolute" in rel.get("error", "") and not os.path.exists(os.path.join(os.getcwd(), "talks")) and not os.path.exists(os.path.join(os.getcwd(), "beamer")), str(rel))

# ---- pre-compile checks: every missing dependency at once ----
with open(ROOT + "/three.tex", "w") as f:
    f.write("\\documentclass{article}\n\\usepackage{amsmath,nopkga}\n\\usepackage{nopkgb}\n\\usepackage[style=alpha]{biblatex}\n\\RequirePackage{nopkgc}\n\\usepackage{minted}\n\\begin{document}\nx\n\\end{document}\n")
pc = call("paper", {"action": "prechecks", "root_id": "drv", "main_rel": "three.tex"})
found = [(f["kind"], f["name"], f["line"]) for f in pc.get("findings") or []]
check("pre-compile checks ran against the bundle index", pc["ok"] and pc.get("bundleChecked") is True, str(pc)[:200])
check("a doc with 3 missing packages lists all 3 before compiling", [x for x in found if x[0] == "not-in-bundle"] == [("not-in-bundle", "nopkga.sty", 2), ("not-in-bundle", "nopkgb.sty", 3), ("not-in-bundle", "nopkgc.sty", 5)], str(found))
check("pre-compile checks flag biber and shell escape", ("external-tool", "biber", 4) in found and ("shell-escape", "minted", 6) in found, str(found))
tr = call("paper", {"action": "start", "root_id": "drv", "main_rel": "three.tex"})
tj = tr.get("job_id") or ""
ts = {"status": "running"}
for _ in range(30):
    time.sleep(2)
    ts = call("paper", {"action": "poll", "job_id": tj, "tail_lines": 5})
    if ts.get("status") != "running":
        break
check("the compile itself stops at the first of them", ts.get("missing") == {"file": "nopkga.sty", "reason": "not-in-bundle"}, str(ts.get("missing")))
_os.remove(ROOT + "/three.tex")

# ---- offline-first: -C first, typed missing dependencies, true offline ----
first_lines = sc.get("lines") or []
if os.environ["COLD_ROUNDS"] == "30":
    check("warm compile runs from the cache first", "note: using only cached resource files" in first_lines, str(first_lines[:3]))
else:
    check("cold compile resolves the bundle online first", first_lines[:1] == ["first compile: downloading TeX support files"] and "note: using only cached resource files" not in first_lines and any(l.startswith("note: downloading ") for l in first_lines), str(first_lines[:3]))

def session(env, offline):
    # A second server with its own cache home; offline ones run in a fresh
    # network namespace (no routes, so the engine cannot fetch).
    argv = (["unshare", "-rn"] if offline else []) + [BIN, "--mcp"]
    client = McpClient(argv, "driver", env=env)
    q = client.p
    def tool(name, args):
        return flat(client.tool(name, args))
    def compile_doc(rel):
        j = tool("paper", {"action": "start", "root_id": "off", "main_rel": rel}).get("job_id") or ""
        rec = {"status": "running"}
        for _ in range(60):
            time.sleep(1)
            rec = tool("paper", {"action": "poll", "job_id": j, "tail_lines": 400})
            if rec.get("status") != "running":
                break
        return rec
    g = tool("session", {"root_id": "off", "action": "grant", "root": ROOT})
    return q, tool, compile_doc, g["ok"]

BIN = os.environ["MCP_BIN"]
has_netns = subprocess.run(["unshare", "-rn", "true"], capture_output=True).returncode == 0
if not has_netns:
    print("skip: true-offline proofs (unshare -rn unavailable: no unprivileged network namespaces)")
else:
    import shutil
    xc = os.path.join(scratch, "xc")
    ec = os.path.join(xc, "io.github.wahahayes.maleficium", "maleficium-tectonic", os.environ["BUNDLE_DIGEST"])
    shutil.copytree(os.environ["ENGINE_CACHE"], ec, symlinks=True)
    index = set(l.split(" ", 1)[0] for l in open(os.path.join(ec, "bundles", "data", os.environ["BUNDLE_DIGEST"] + ".index")))
    cached = set(os.listdir(os.path.join(ec, "bundles", "data", os.environ["BUNDLE_DIGEST"])))
    pick = next((p for p in ["booktabs", "multirow", "tabularx", "enumitem", "xspace", "siunitx", "microtype"]
                 if p + ".sty" in index and p + ".sty" not in cached), None)
    check("an uncached bundle package exists to probe", pick is not None, sorted(cached)[:5])
    env = dict(os.environ, XDG_CACHE_HOME=xc)
    with open(ROOT + "/pkg.tex", "w") as f:
        f.write("\\documentclass{article}\n\\usepackage{%s}\n\\begin{document}\nx\n\\end{document}\n" % pick)
    with open(ROOT + "/nib.tex", "w") as f:
        f.write("\\documentclass{article}\n\\usepackage{nonexistentpkgxyz}\n\\begin{document}\nx\n\\end{document}\n")

    q, tool, compile_doc, granted = session(env, offline=True)
    check("offline session grants the project", granted)
    r = compile_doc("main.tex")
    check("true-offline recompile succeeds from the cache", r.get("status") == "success" and bool(r.get("pdf_url")), str(r)[:300])
    rd = tool("paper", {"action": "readiness", "root_id": "off"})
    check("an offline recompile makes the project ready offline", rd.get("state") == "ready" and rd.get("needs") == [], str(rd))
    r = compile_doc("pkg.tex")
    check("offline: an uncached bundle package is not-cached", r.get("status") == "failed" and r.get("missing") == {"file": pick + ".sty", "reason": "not-cached"}, str(r.get("missing")) + " " + str(r.get("log"))[:200])
    d = tool("paper", {"action": "diagnostics", "root_id": "off", "main_rel": "pkg.tex"})
    check("diagnostics report the missing dependency", d.get("missing") == {"file": pick + ".sty", "reason": "not-cached"}, str(d)[:300])
    rd = tool("paper", {"action": "readiness", "root_id": "off"})
    check("readiness names what needs network", rd.get("state") == "needs-network" and rd.get("needs") == [pick + ".sty"], str(rd))
    r = compile_doc("nib.tex")
    check("offline: a package outside the bundle is not-in-bundle", r.get("status") == "failed" and r.get("missing") == {"file": "nonexistentpkgxyz.sty", "reason": "not-in-bundle"}, str(r.get("missing")))
    q.kill()

    q, tool, compile_doc, granted = session(env, offline=False)
    r = compile_doc("nib.tex")
    lines = r.get("lines") or []
    check("online: not-in-bundle stops without fetching", r.get("missing") == {"file": "nonexistentpkgxyz.sty", "reason": "not-in-bundle"} and not any(l.startswith("note: downloading") for l in lines), str(r.get("missing")))
    r = compile_doc("pkg.tex")
    lines = r.get("lines") or []
    check("online: a cache miss is fetched by one online rerun", r.get("status") == "success" and "note: using only cached resource files" in lines and ("note: downloading " + pick + ".sty") in lines, str(r)[:300])
    rd = tool("paper", {"action": "readiness", "root_id": "off"})
    check("an online success leaves readiness unverified", rd.get("state") == "unverified", str(rd))
    j = tool("paper", {"action": "start", "root_id": "off", "main_rel": "pkg.tex", "networked": True}).get("job_id") or ""
    r = {"status": "running"}
    for _ in range(60):
        time.sleep(1)
        r = tool("paper", {"action": "poll", "job_id": j, "tail_lines": 400})
        if r.get("status") != "running":
            break
    lines = r.get("lines") or []
    check("make available offline: one networked compile, then a cached-only proof", r.get("status") == "success" and lines.index("verifying offline: compiling from cached files only") < max(i for i, l in enumerate(lines) if l == "note: using only cached resource files"), str(lines[:4]))
    rd = tool("paper", {"action": "readiness", "root_id": "off"})
    check("make available offline leaves the project ready offline", rd.get("state") == "ready", str(rd))
    q.kill()

    q, tool, compile_doc, granted = session(env, offline=True)
    r = compile_doc("pkg.tex")
    check("offline again: once fetched, it compiles offline", r.get("status") == "success", str(r)[:300])
    q.kill()

    empty = os.path.join(scratch, "xc-empty")
    q, tool, compile_doc, granted = session(dict(os.environ, XDG_CACHE_HOME=empty), offline=True)
    r = compile_doc("main.tex")
    lines = r.get("lines") or []
    check("offline with nothing cached tries online, then reads cache-empty", r.get("status") == "failed" and r.get("missing") == {"reason": "cache-empty"} and "first compile: downloading TeX support files" in lines and "offline: the online attempt failed" in lines, str(r)[:300])
    q.kill()
    for f in ("pkg.tex", "nib.tex"):
        _os.remove(ROOT + "/" + f)

# ---- heavy-document probes: 1000-file open, cancel mid-compile, render budgets ----
stream = []
def record(line):
    stream.append(line)
    logf.write(json.dumps({"stream": line}) + "\n"); logf.flush()

PAGES_ROOT = os.environ["PAGES_ROOT"]
TREE_ROOT = os.environ["TREE_ROOT"]

gt = call("session", {"root_id": "tree", "action": "grant", "root": TREE_ROOT})
check("grant 1000-file root", gt["ok"], str(gt))
t = time.time()
lr = call("file", {"root_id": "tree", "action": "list", "rel": "."})
open_ms = (time.time() - t) * 1000
names = [e["name"] for e in (lr.get("entries") or [])]
check("1000-file open lists the whole level", lr["ok"] and len(names) == 1003, f"{len(names)} entries", ms=open_ms)
check("1000-file open stays depth 1", "deep" in names and "d1.tex" not in names, ",".join(names[:5]))
check("1000-file open under 750ms", open_ms < 750, f"{open_ms:.0f}ms", ms=open_ms)
t = time.time()
ls = call("file", {"root_id": "tree", "action": "list", "rel": "small"})
small_ms = (time.time() - t) * 1000
check(
    "open cost tracks the listed level, not the tree",
    ls["ok"] and len(ls.get("entries") or []) == 10 and small_ms <= open_ms + 5,
    f"10-entry {small_ms:.1f}ms vs 1003-entry {open_ms:.1f}ms",
    ms=small_ms,
)

gp = call("session", {"root_id": "pages", "action": "grant", "root": PAGES_ROOT})
check("grant 3000pp root", gp["ok"], str(gp))
cr = call("paper", {"action": "start", "root_id": "pages", "main_rel": "doc.tex"})
cjob = cr.get("job_id") or ""
check("cancel probe compile starts", cr["ok"] and bool(cjob), str(cr))
cancel_t0 = time.time()
time.sleep(0.3)
cs = call("paper", {"action": "poll", "job_id": cjob, "tail_lines": 3})
check("cancel probe finds the engine still running", cs.get("status") == "running", str(cs)[:200])
# cancel only succeeds while the job still owns a live child, so an accepted
# cancel is itself proof the engine was mid-run.
cc = call("paper", {"action": "cancel", "job_id": cjob})
check("cancel accepted mid-compile", cc["ok"], str(cc))
for _ in range(100):
    time.sleep(0.1)
    cs = call("paper", {"action": "poll", "job_id": cjob, "tail_lines": 5})
    if cs.get("status") != "running":
        break
cancel_ms = (time.time() - cancel_t0) * 1000
check("cancelled compile reports cancelled", cs.get("status") == "cancelled", str(cs)[:200], ms=cancel_ms)
check("cancelled compile writes no pdf", not cs.get("pdf_url"), str(cs.get("pdf_url")))

hr = call("paper", {"action": "start", "root_id": "pages", "main_rel": "doc.tex"})
hjob = hr.get("job_id") or ""
check("3000pp compile starts", hr["ok"] and bool(hjob), str(hr))
ht0 = time.time()
hs = {"status": "running"}
for _ in range(180):
    time.sleep(1)
    hs = call("paper", {"action": "poll", "job_id": hjob, "tail_lines": 5})
    if hs.get("status") != "running":
        break
heavy_ms = (time.time() - ht0) * 1000
check("3000pp compile succeeds", hs.get("status") == "success", str(hs)[:200], ms=heavy_ms)
check(
    "cancel returned long before the compile could finish",
    cancel_ms * 2 < heavy_ms,
    f"cancelled in {cancel_ms:.0f}ms vs {heavy_ms:.0f}ms full compile",
)
record(f"cancel mid-compile: settled cancelled in {cancel_ms:.0f}ms; same document compiles in {heavy_ms:.0f}ms")
record(f"1000-file open in {open_ms:.0f}ms ({len(names)} entries, depth 1); 10-entry level {small_ms:.1f}ms")

heavy_pdf = hs.get("pdf_url") or ""
check("3000pp pdf exists outside the project", bool(heavy_pdf) and _os.path.exists(heavy_pdf) and not heavy_pdf.startswith(PAGES_ROOT), heavy_pdf)
probe = subprocess.run(
    ["node", os.environ["PDF_PROBE"], os.environ["DEVROOT"], heavy_pdf],
    capture_output=True, text=True, timeout=600,
)
d5 = {}
d5_skipped = ""
if probe.returncode == 0 and probe.stdout.strip():
    out = json.loads(probe.stdout.strip().splitlines()[-1])
    if out.get("skipped"):
        d5_skipped = out["skipped"]
    else:
        d5 = out
if d5_skipped:
    print("skip: render budget probe (" + d5_skipped + ")")
    record("render budget probe SKIPPED: " + d5_skipped)
else:
    check("render budget probe runs", bool(d5), (probe.stderr or "no output")[-300:])
if d5:
    pages = d5["pages"]
    check("3000pp fixture really is 3000 pages", pages >= 3000, str(pages))
    check("pdf load within the 1313ms baseline", d5["load_ms"] <= 1313, f"{d5['load_ms']}ms", ms=d5["load_ms"])
    check("far-page render within the 3806ms baseline", d5["render_last_ms"] <= 3806, f"{d5['render_last_ms']}ms", ms=d5["render_last_ms"])
    check("first-page render within the 3806ms baseline", d5["render_first_ms"] <= 3806, f"{d5['render_first_ms']}ms", ms=d5["render_first_ms"])
    check("pdf memory within the 294MB baseline", d5["rss_mb"] <= 294, f"{d5['rss_mb']}MB")
    record(f"pdf loaded {pages} pages in {d5['load_ms']}ms (baseline 1313ms)")
    record(f"page 1 rendered in {d5['render_first_ms']}ms (baseline 3806ms)")
    record(f"page {pages} rendered in {d5['render_last_ms']}ms (baseline 3806ms)")
    record(f"pager turn 1 -> {pages} costs {d5['render_last_ms']}ms")
    record(f"peak rss {d5['rss_mb']}MB over load + render (baseline 294MB)")

print("")
print("RENDER BUDGETS + PROBES (observed vs recorded baseline):")
for line in stream:
    print("  stream: " + line)

logf.close()
p.kill()
sys.exit(1 if fails else 0)
EOF
driver_status=$?
[ "$driver_status" -eq 0 ] || fail "driver run failed"

[[ -z "$(porcelain)" ]] || fail "project dirty after driver round-trip: $(porcelain)"
pass "porcelain clean after grant/compile/delete/undo"
[ -f "$ROOT/chapters/method.tex" ] || fail "method.tex missing after undo"
pass "delete-undo round-trips through app-data"

echo ""
echo "DRIVER PROOFS COMPLETE: live MCP run green."
echo "  root: $ROOT"
