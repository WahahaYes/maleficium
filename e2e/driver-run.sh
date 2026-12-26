#!/bin/bash
# Driver-driven run over stdio MCP. Spawns `maleficium-cli --mcp`, scripts
# grant -> compile -> poll -> synctex -> delete -> undo over JSON-RPC against
# a scratch copy of e2e/fixtures/simple/, then asserts porcelain discipline +
# artifact homes.
#
# WARM_ONLY=1 stops after the first compile, and MCP_ROOT_OVERRIDE drives an
# existing folder in place. The TeX files are the app's, or MFW_TEX's.
set -euo pipefail

DEVROOT="$(cd "$(dirname "$0")/.." && pwd)"
export MFW_ENGINE="${MFW_ENGINE:-$(sh "$DEVROOT/scripts/engine-path.sh")}"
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
  # Drive a caller-owned tree in place (e.g. to compile what the app will
  # open). Porcelain baseline is taken as-is.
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

# The cache dir holds the LaTeX format and the output shards: keep it in OS
# tmp, reused across runs so only the first run builds the format.
export MFW_CACHE_DIR="${DRIVER_CACHE:-${TMPDIR:-/tmp}/maleficium-driver-cache-$(id -u)}/io.github.wahahayes.maleficium"
# The data dir (trash) is per run: the scratch dir holds it.
export MFW_DATA_DIR="$SCRATCH/data"

python3 - "$SCRATCH" <<'EOF'
import json, os, subprocess, sys, time, zipfile
scratch = sys.argv[1]
BIN = os.environ["MCP_BIN"]
ROOT = os.environ["MCP_ROOT"]
fails = []
def check(name, cond, detail=""):
    print(("ok: " if cond else "FAIL: ") + name + (f" ({str(detail)[:300]})" if detail and not cond else ""))
    if not cond:
        fails.append(name)

sys.path.insert(0, os.path.join(os.environ["DEVROOT"], "e2e"))
from mcp_client import McpClient

class Project:
    """One server with a project granted to it."""
    def __init__(self, root, argv=()):
        self.mcp = McpClient([*argv, BIN, "--mcp"], "driver")
        self.granted = self.grant(root)

    def grant(self, root):
        r = self.bare("session", "grant", path=root)
        self.id = r.get("rootId", "")
        return r

    def bare(self, tool, action, **args):
        """A tool's reply and its failure as one dict."""
        ok, r = self.mcp.tool(tool, {"action": action, **args})
        return {"ok": True, **r} if ok else {"ok": False, "error": r}

    def call(self, tool, action, **args):
        return self.bare(tool, action, rootId=self.id, **args)

    def compile(self, rel, timeout=900):
        """What `paper start` answered, and the finished job with its outcome's
        fields beside its own."""
        started = self.call("paper", "start", mainRel=rel)
        rec, until = {}, time.time() + timeout
        while started["ok"] and not rec.get("outcome") and time.time() < until:
            rec = self.bare("paper", "poll", job=started["job"], waitMs=30000)
            if not rec["ok"]:
                break
        return started, {"status": "running", **rec, **(rec.get("outcome") or {})}

drv = Project(ROOT)
check("grant project root", drv.granted["ok"] and drv.granted["path"] == ROOT, drv.granted)

e = drv.call("file", "read", rel="../outside.tex")
check("escape fails closed", not e["ok"], e)

started, sc = drv.compile("main.tex")
check("compile succeeds", sc["status"] == "success", sc)
check("paper start names the main file it compiles", started.get("mainRel") == "main.tex", started)
prog = sc.get("progress") or {}
check("paper poll reports the phase reached and the passes", prog.get("phase") in ("writing", "xdvipdfmx", "tex") and prog.get("pass", 0) >= 1, prog)
again = drv.bare("paper", "poll", job=started.get("job", ""))
check("a finished compile answers a later poll the same", again.get("outcome") == sc.get("outcome"), again)
if os.environ.get("WARM_ONLY") == "1":
    drv.mcp.close()
    sys.exit(1 if fails else 0)
out = drv.call("paper", "output", mainRel="main.tex")
st1 = out.get("stamp")
check("output stamp names the compiled pdf", bool(st1) and st1.get("bytes", 0) > 0, st1)
check("diagnostics after a clean compile", out["ok"] and out["diagnostics"]["compiled"] and ROOT not in json.dumps(out), out)
time.sleep(1.1)
drv.compile("main.tex")
st2 = drv.call("paper", "output", mainRel="main.tex").get("stamp")
check("an MCP recompile moves the output stamp", bool(st2) and st2 != st1, f"{st1} -> {st2}")
pdf = sc.get("pdfPath") or ""
check("pdf outside project", pdf and not pdf.startswith(ROOT), pdf)
check("pdf exists", bool(pdf) and os.path.exists(pdf), pdf)

fw = drv.call("sync", "forward", mainRel="main.tex", texRel="main.tex", line=10)
check("forward query", fw["ok"] and (fw.get("page") or 0) >= 1, fw)
iv = drv.call("sync", "inverse", mainRel="main.tex", page=1, x=100, y=600)
check("inverse query", iv["ok"] and (iv.get("line") or 0) >= 1, iv)
check("inverse hit is root-relative", bool(iv.get("relPath")) and not iv["relPath"].startswith("/"), iv)

st = drv.call("structure", "file_graph", mainRel="main.tex")
st_files = {f["rel"]: f["exists"] for f in (st.get("files") or [])}
check("file graph walks inputs", st["ok"] and st_files.get("chapters/method.tex") is True and st_files.get("chapters/background.tex") is True, st)
check("structure is disk-sourced + revisioned", st.get("source") == "disk" and len(st.get("revision") or "") == 16, st)
check("structure paths are root-relative", ROOT not in json.dumps(st), st)
ol = drv.call("structure", "outline", rel="main.tex")
check("outline lists sections", ol["ok"] and any(e["kind"] == "section" and e["title"] == "Introduction" for e in ol.get("entries") or []), ol)
lrf = drv.call("structure", "labels_refs", mainRel="main.tex")
check("refs resolve", lrf["ok"] and any(r["key"] == "fig:diagram" and r["resolved"] for r in lrf.get("refs") or []), lrf)
ci = drv.call("structure", "citations", mainRel="main.tex")
check("cites resolve against refs.bib", ci["ok"] and any(c["key"] == "knuth1984texbook" and c["resolved"] for c in ci.get("cites") or []), ci)
esc = drv.call("structure", "outline", rel="../outside.tex")
check("structure escape is a tool error", not esc["ok"] and "forbidden" in esc.get("error", ""), esc)

method = "chapters/method.tex"
d0 = drv.call("file_mutate", "delete", rel=method)
check("delete needs confirm", not d0["ok"] and "confirm" in d0["error"] and os.path.exists(f"{ROOT}/{method}"), d0)
d1 = drv.call("file_mutate", "delete", rel=method, confirm=method)
check("delete trashes", d1["ok"] and bool(d1["token"]) and not os.path.exists(f"{ROOT}/{method}"), d1)
u = drv.call("file_mutate", "undo", token=d1.get("token", ""))
check("undo restores", u["ok"] and u["result"].endswith(method), u)

with open(ROOT + "/fail.tex", "w") as f:
    f.write("\\documentclass{article}\n\\begin{document}\n\\badcommand\n\\end{document}\n")
_, fsc = drv.compile("fail.tex")
check("failure reports failed", fsc["status"] == "failed", fsc)
check("failure names the cause", "Undefined control sequence" in "\n".join(fsc.get("lines") or []), fsc)
check("failure writes no pdf", not fsc.get("pdfPath"), fsc)
def at_line_3(diagnostics):
    return any(d.get("path") == "fail.tex" and d["line"] == 3 and d["severity"] == "error" for d in diagnostics)
fd = drv.call("paper", "output", mainRel="fail.tex")
check("failure diagnostics are structured", at_line_3(fsc.get("diagnostics") or []) and fd["ok"] and at_line_3(fd["diagnostics"]["diagnostics"]), fd)
os.remove(ROOT + "/fail.tex")

# ---- export: pdf copy and source zip, always outside the project ----
xp = os.path.join(scratch, "export")
os.makedirs(xp, exist_ok=True)
ep = drv.call("export_write", "pdf", mainRel="main.tex", dest=xp + "/paper.pdf")
check("export pdf copies the compiled bytes", ep["ok"] and open(xp + "/paper.pdf", "rb").read() == open(pdf, "rb").read() and ep.get("bytes") == os.path.getsize(pdf), ep)
over = drv.call("export_write", "pdf", mainRel="main.tex", dest=xp + "/paper.pdf")
check("a second export there needs overwrite", not over["ok"] and "overwrite" in over["error"] and drv.call("export_write", "pdf", mainRel="main.tex", dest=xp + "/paper.pdf", overwrite=True)["ok"], over)
ez = drv.call("export_write", "zip", dest=xp + "/proj.zip")
names = sorted(zipfile.ZipFile(xp + "/proj.zip").namelist()) if ez["ok"] else []
want = sorted(subprocess.run(["git", "ls-files"], cwd=ROOT, capture_output=True, text=True).stdout.split())
check("export zip holds exactly the sources (a standard reader agrees)", names == want and zipfile.ZipFile(xp + "/proj.zip").testzip() is None, f"{len(names)} vs {len(want)}: {sorted(set(names) ^ set(want))[:5]}")
check("export zip leaves out outputs, trash and dot files", not any(n.endswith((".aux", ".log", ".pdf")) or n.startswith(".") or "/." in n for n in names), names[:10])
ei = drv.call("export_write", "zip", dest=ROOT + "/inside.zip")
check("export into the project is refused", not ei["ok"] and "inside the project" in ei.get("error", "") and not os.path.exists(ROOT + "/inside.zip"), ei)

# ---- templates: every bundled template (and the welcome tour) compiles ----
tl = drv.bare("scaffold", "list")
tids = [t["id"] for t in tl.get("templates") or []]
check("templates list the bundled set, not the welcome tour", tl["ok"] and set(["article", "report", "book", "letter", "beamer", "assignment", "cv", "resume", "journal"]) <= set(tids) and "welcome" not in tids, tids)
tp = os.path.join(scratch, "from-templates")
os.makedirs(tp, exist_ok=True)
bad = []
tpl = Project(ROOT)
for tid in tids + ["welcome"]:
    nc = tpl.bare("scaffold", "create", template=tid, parent=tp, name=tid)
    if not nc["ok"]:
        bad.append(f"{tid}: {nc['error']}")
        continue
    tpl.grant(nc["root"])
    _, rec = tpl.compile(nc["main"])
    if rec["status"] != "success" or not os.path.exists(rec.get("pdfPath") or ""):
        bad.append(f"{tid}: {rec['status']} {rec.get('missing')} {rec.get('message')}")
tpl.mcp.close()
check("every bundled template and the welcome tour compiles to a pdf", not bad, "; ".join(bad))
again = drv.bare("scaffold", "create", template="article", parent=tp, name="article")
check("a template never writes into a folder that is in use", not again["ok"] and "not empty" in again.get("error", ""), again)
rel = drv.bare("scaffold", "create", template="beamer", parent="talks", name="beamer")
check("a relative parent folder is refused and nothing lands in the working directory", not rel["ok"] and "absolute" in rel.get("error", "") and not os.path.exists("talks") and not os.path.exists("beamer"), rel)

# ---- pre-compile checks: every missing dependency at once ----
with open(ROOT + "/three.tex", "w") as f:
    f.write("\\documentclass{article}\n\\usepackage{amsmath,nopkga}\n\\usepackage{nopkgb}\n\\usepackage[style=alpha]{biblatex}\n\\RequirePackage{nopkgc}\n\\usepackage{minted}\n\\begin{document}\nx\n\\end{document}\n")
started, ts = drv.compile("three.tex")
found = [(f["kind"], f["name"], f["line"]) for f in started.get("prechecks") or []]
check("a start lists all 3 missing packages of a doc", [x for x in found if x[0] == "not-in-bundle"] == [("not-in-bundle", "nopkga.sty", 2), ("not-in-bundle", "nopkgb.sty", 3), ("not-in-bundle", "nopkgc.sty", 5)], found)
check("pre-compile checks flag biber and shell escape", ("external-tool", "biber", 4) in found and ("shell-escape", "minted", 6) in found, found)
check("the compile itself stops at the first of them", ts.get("missing") == {"file": "nopkga.sty", "reason": "not-in-bundle"}, ts)
os.remove(ROOT + "/three.tex")

drv.mcp.close()

# ---- the TeX files are here: no compile needs the network ----
if subprocess.run(["unshare", "-rn", "true"], capture_output=True).returncode == 0:
    off = Project(ROOT, ["unshare", "-rn"])
    _, r = off.compile("main.tex")
    check("a compile with no network succeeds", r["status"] == "success" and bool(r.get("pdfPath")), r)
    off.mcp.close()
else:
    print("skip: a compile with no network (unshare -rn unavailable: no unprivileged network namespaces)")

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
