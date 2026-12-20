#!/bin/bash
# Auto-poster run, in two halves under its own Xvfb (GDK_BACKEND=x11).
#
# Compiles over stdio MCP (`maleficium-cli --mcp`, whose poster child is the
# app binary beside it) render e2e/fixtures/interactive/posters.tex's
# auto-posters into .maleficium/posters and map them: one fixture model from
# two cameras (pos/target/up and a matrix) gives two distinct non-blank PNGs
# of the requested size; a chart and a Plotly figure fill their frames at
# 2x; youtube@1 renders its thumbnail with a play mark; frame-indexed H.264
# and VP9 clips render the exact frame their at= asks for (mid-GOP and past
# the end included); a table and a video with no at= get none. The html
# gate: a probe folder whose script paints its snapshot magenta gets an
# approval_required line and no map entry until its runtime
# html:widgets/probe is approved in the app data store (as the desktop's
# decision writes it); approved, its magenta poster is rendered and mapped;
# edited, it asks again and its cached poster is unmapped. The project is
# untouched outside .maleficium.
#
# The poster child itself (`maleficium --render-posters --webview-dir
# <dir>`, one JSON job per stdin line, one reply per stdout line): a job
# renders its document's snapshot; the hang@1 test runtime is killed at its
# job's time limit, its web process is gone, and the next job still renders;
# only a job with a moment turns hardware acceleration off in its window;
# a document with preconnect links opens no TCP connection (LinkPreconnect
# is off in every render window); the child exits 0 at end of input; with
# no display it answers each job with what it needs.
#
# runtime_install over MCP: a draft outside the project validates in place
# and installs from its folder, asking the user to approve; a folder that
# fails the scan is refused.
#
# Needs Xvfb. POSTER_SHOTS=<dir> keeps the PNGs.
set -euo pipefail

DEVROOT="$(cd "$(dirname "$0")/.." && pwd)"
export MFW_ENGINE="${MFW_ENGINE:-$(sh "$DEVROOT/scripts/engine-path.sh")}"
TARGET="${CARGO_TARGET_DIR:-$DEVROOT/target}/debug"
FIXTURE="$DEVROOT/e2e/fixtures/interactive"
SCRATCH="$(mktemp -d /tmp/maleficium-posters-XXXXXX)"
XVFB_PID=""
cleanup() {
  [ -n "$XVFB_PID" ] && kill "$XVFB_PID" 2>/dev/null || true
  # POSTER_SHOTS=<dir> keeps the rendered posters for a look.
  [ -n "${POSTER_SHOTS:-}" ] && mkdir -p "$POSTER_SHOTS" && cp "$SCRATCH"/out/* "$POSTER_SHOTS"/ 2>/dev/null
  rm -rf "$SCRATCH"
}
trap cleanup EXIT

fail() { echo "FAIL: $1"; exit 1; }

command -v Xvfb >/dev/null || fail "Xvfb is required"
cargo build -q --manifest-path "$DEVROOT/Cargo.toml" -p mfw-cli --bin maleficium-cli -p maleficium --bin maleficium \
  || fail "cannot build maleficium-cli and the app"

cp -r "$FIXTURE" "$SCRATCH/proj"
cp "$DEVROOT/embed-runtime/tex/maleficium-interactive.sty" "$SCRATCH/proj/"
mkdir "$SCRATCH/out"
# The probe: an html folder with no poster= whose script, when run, answers
# the bridge with a magenta snapshot.
mkdir -p "$SCRATCH/proj/widgets/probe"
cat > "$SCRATCH/proj/widgets/probe/index.html" <<'HTML'
<!doctype html><html><head><meta charset="utf-8"></head>
<body><canvas id="c" width="64" height="48"></canvas><script src="probe.js"></script></body></html>
HTML
cat > "$SCRATCH/proj/widgets/probe/probe.js" <<'JS'
var c = document.getElementById("c"), g = c.getContext("2d");
g.fillStyle = "#ff00ff"; g.fillRect(0, 0, 64, 48);
addEventListener("message", function (e) {
  if (e.source !== parent || !e.data || e.data.mfw !== 1) return;
  if (e.data.type === "init") parent.postMessage({ mfw: 1, type: "status", state: "loaded" }, "*");
  else if (e.data.type === "snapshot-request")
    parent.postMessage({ mfw: 1, type: "snapshot", requestId: e.data.requestId, png: c.toDataURL("image/png") }, "*");
});
parent.postMessage({ mfw: 1, type: "ready" }, "*");
JS
sed -i 's|^\\interactiveruntime\[runtime=table@1|\\interactive[height=3cm, id=html-probe, alt={Probe widget}]{widgets/probe/}\n\n\\interactiveruntime[runtime=table@1|' "$SCRATCH/proj/posters.tex"
grep -q "id=html-probe" "$SCRATCH/proj/posters.tex" || fail "cannot add the probe widget"

# A private display: the renderer's window is never shown, but GTK needs one.
exec 3< <(Xvfb -displayfd 1 -screen 0 1280x800x24 -nolisten tcp 2>/dev/null & echo "pid $!")
read -r -t 20 _ XVFB_PID <&3 || fail "Xvfb did not start"
read -r -t 20 DISPNUM <&3 || fail "Xvfb gave no display"
export DISPLAY=":$DISPNUM" GDK_BACKEND=x11

export MCP_BIN="$TARGET/maleficium-cli" APP_BIN="$TARGET/maleficium"
export ROOT="$SCRATCH/proj" OUT="$SCRATCH/out" SCRATCH DEVROOT
# Reuse the warm engine cache: the first cold download is minutes.
export XDG_CACHE_HOME="${DRIVER_CACHE:-$HOME/.cache}"
export XDG_DATA_HOME="$SCRATCH/data"

python3 - <<'EOF'
import base64, hashlib, json, os, re, subprocess, sys, time, zlib
ROOT, OUT = os.environ["ROOT"], os.environ["OUT"]
fails = []
def check(name, cond, detail=""):
    print(("ok: " if cond else "FAIL: ") + name + (f" ({detail})" if detail and not cond else ""))
    if not cond:
        fails.append(name)

sys.path.insert(0, os.path.join(os.environ["DEVROOT"], "e2e"))
from mcp_client import McpClient

# The loopback listener the child's preconnect probe (below) aims at.
import socket, threading
pc_sock = socket.socket()
pc_sock.bind(("127.0.0.1", 0))
pc_sock.listen(16)
PC_PORT, pc_hits = pc_sock.getsockname()[1], []
def pc_accept():
    while True:
        try:
            c, _ = pc_sock.accept()
        except OSError:
            return
        pc_hits.append(time.time())
        c.close()
threading.Thread(target=pc_accept, daemon=True).start()
def tree(root):
    out = {}
    for d, _, files in os.walk(root):
        for f in files:
            p = os.path.join(d, f)
            out[os.path.relpath(p, root)] = hashlib.sha256(open(p, "rb").read()).hexdigest()
    return out

# Auto-posters for the built-ins: drop their explicit poster= in this copy.
tex = os.path.join(ROOT, "posters.tex")
open(tex, "w").write(re.sub(r"(\\interactiveruntime\[runtime=(?:model|chart|youtube|plotly|video)@1, )poster=figures/[a-z.]+, ",
                            r"\1", open(tex).read()))
check("the built-ins give no poster= in the copy", "runtime=model@1, poster=" not in open(tex).read())

mcp = McpClient([os.environ["MCP_BIN"], "--mcp"], "posters")
def call(name, args):
    ok, r = mcp.tool(name, args)
    return {"ok": True, **r} if ok else {"ok": False, "error": r}

def compile_lines():
    """Compiles posters.tex through the current `mcp`: the job's last record, its log's last 400 lines."""
    r = call("paper", {"action": "start", "root_id": "pp", "main_rel": "posters.tex"})
    rec = {"status": "not-started", "log": str(r)}
    for _ in range(180 if r.get("job_id") else 0):
        time.sleep(2)
        rec = call("paper", {"action": "poll", "job_id": r["job_id"], "tail_lines": 400})
        if rec.get("status") != "running":
            break
    return rec

POSTERS = os.path.join(ROOT, ".maleficium", "posters")
MAP = os.path.join(POSTERS, "posters.map")
def mapped():
    """Widget id -> its mapped poster file."""
    text = open(MAP).read() if os.path.isfile(MAP) else ""
    return {m.group(1): os.path.join(POSTERS, m.group(2) + ".png")
            for m in re.finditer(r"\\mfw@postermap\{([^}]*)\}\{[^}]*\}\{([0-9a-f]{64})\}", text)}
def poster_lines(rec):
    return [l for l in rec.get("lines") or [] if l.startswith("poster")]

check("grant project root", call("session", {"root_id": "pp", "action": "grant", "root": ROOT})["ok"])
before = tree(ROOT)
rec = compile_lines()
check("posters.tex compiles", rec.get("status") == "success", str(rec)[:400])
lines = poster_lines(rec)
wl = call("widget", {"action": "list", "root_id": "pp", "main_rel": "posters.tex"})
ws = {w["id"]: w for w in wl.get("widgets") or []}
opt = lambda w, k: next((o["value"] for o in ws.get(w, {}).get("options", []) if o["key"] == k), None)
check("the pos/target/up camera is recorded as a canonical matrix",
      opt("cam-front", "camera") == "1 0 0 0 0 1 0 0 0 0 1 0 0 0 3 1", str(ws.get("cam-front"))[:300])
cam = [float(v) for v in (opt("cam-oblique", "camera") or "").split()]
check("the matrix camera is recorded canonical and rigid",
      len(cam) == 16 and abs(cam[12] - 2) < 1e-6 and abs(cam[13] - 1.5) < 1e-6
      and abs(sum(v * v for v in cam[0:3]) - 1) < 1e-4, str(cam))
check("size, background and scale are recorded",
      opt("cam-front", "size") == "320x240" and opt("cam-front", "background") == "#ffffff"
      and opt("chart", "scale") == "2", str(ws)[:300])
check("a hookless built-in is listed as itself with its primary role",
      ws.get("plotly", {}).get("type") == "plotly" and opt("plotly", "scale") == "2"
      and [s["role"] for s in ws.get("plotly", {}).get("sources", [])] == ["figure"], str(ws.get("plotly"))[:300])

def png_rows(b, w, h, bpp):
    """The unfiltered pixel rows of an 8-bit, non-interlaced png's bytes."""
    idat, i = b"", 8
    while i < len(b):
        n = int.from_bytes(b[i:i + 4], "big")
        if b[i + 4:i + 8] == b"IDAT":
            idat += b[i + 8:i + 8 + n]
        i += 12 + n
    raw, stride, prev, rows = zlib.decompress(idat), w * bpp, bytearray(w * bpp), []
    for y in range(h):
        f, line = raw[y * (stride + 1)], bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for x in range(stride):
            a = line[x - bpp] if x >= bpp else 0
            c = prev[x - bpp] if x >= bpp else 0
            up = prev[x]
            if f == 1: line[x] = (line[x] + a) & 255
            elif f == 2: line[x] = (line[x] + up) & 255
            elif f == 3: line[x] = (line[x] + (a + up) // 2) & 255
            elif f == 4:
                p = a + up - c
                pa, pb, pc = abs(p - a), abs(p - up), abs(p - c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else up if pb <= pc else c)) & 255
        rows.append(bytes(line))
        prev = line
    return rows

def png_info(path):
    """(width, height, share of pixels unlike the top-left one, sha256, the
    top-left pixel) of an 8-bit RGB or RGBA png."""
    b = open(path, "rb").read()
    if b[:8] != b"\x89PNG\r\n\x1a\n":
        return None
    w, h = int.from_bytes(b[16:20], "big"), int.from_bytes(b[20:24], "big")
    bpp = {2: 3, 6: 4}.get(b[25])
    if b[24] != 8 or bpp is None or b[28] != 0:
        return w, h, None, hashlib.sha256(b).hexdigest(), None
    rows, stride = png_rows(b, w, h, bpp), w * bpp
    corner = rows[0][:bpp]
    other = sum(1 for r in rows for x in range(0, stride, bpp) if r[x:x + bpp] != corner)
    return w, h, other / (w * h), hashlib.sha256(b).hexdigest(), tuple(corner)

def web_processes(pid):
    """WebKitWebProcess descendants of pid."""
    kids, found, todo = {}, [], [pid]
    for d in os.listdir("/proc"):
        if d.isdigit():
            try:
                stat = open(f"/proc/{d}/stat").read()
                ppid = int(stat.rsplit(")", 1)[1].split()[1])
                kids.setdefault(ppid, []).append(int(d))
            except (OSError, ValueError, IndexError):
                pass
    while todo:
        p = todo.pop()
        for c in kids.get(p, []):
            todo.append(c)
            try:
                if "WebKitWebProcess" in open(f"/proc/{c}/cmdline", "rb").read().decode("utf-8", "replace"):
                    found.append(c)
            except OSError:
                pass
    return found

def web_processes_left(pid):
    """The WebKitWebProcess descendants of pid still there after up to 5 s."""
    end = time.time() + 5
    while (left := web_processes(pid)) and time.time() < end:
        time.sleep(0.2)
    return left

def frame_px(widget):
    """The widget's frame in CSS px (96 per inch) from its pt rect, or (0, 0)."""
    r = ws.get(widget, {}).get("rect")
    return (round((r["x1"] - r["x0"]) * 96 / 72), round((r["y1"] - r["y0"]) * 96 / 72)) if r else (0, 0)
def density_ok(pw, ph, fw, fh):
    if not fw or not fh:
        return False
    dw, dh = pw / fw, ph / fh
    if not (1.9 <= dw <= 2.3 and 1.9 <= dh <= 2.3):
        return False
    # chart posters run ~6% taller than wide (e.g. 302x320 in a 151x151 frame);
    # allow that while still catching placeholder-vs-frame mismatches.
    if abs(dw - dh) / ((dw + dh) / 2) > 0.10:
        return False
    return abs(pw / ph - fw / fh) / (fw / fh) <= 0.08
posters = mapped()
for w in ["cam-front", "cam-oblique", "chart", "youtube", "plotly", "vid-h264", "vid-gop", "vid-vp9", "vid-end"]:
    check(f"{w}: rendered by the compile and mapped", w in posters and os.path.isfile(posters[w])
          and any(l.startswith(f"poster {w}: rendered ") for l in lines), str(lines)[:400])
info = lambda w: png_info(posters[w]) if w in posters and os.path.isfile(posters[w]) else None
fi, oi = info("cam-front"), info("cam-oblique")
check("the front poster is a 320x240 png", fi is not None and fi[:2] == (320, 240), str(fi))
check("the front poster shows the model over a white background",
      fi is not None and fi[2] is not None and 0.1 < fi[2] < 0.9, str(fi))
check("the oblique poster is a 320x240 png", oi is not None and oi[:2] == (320, 240), str(oi))
check("the two cameras give two different posters", fi and oi and fi[3] != oi[3], str((fi, oi)))
check("the oblique poster shows the model", oi is not None and oi[2] is not None and 0.1 < oi[2] < 0.9, str(oi))
check("background=ffffff paints white, background=transparent leaves alpha 0",
      fi and oi and fi[4][:3] == (255, 255, 255) and (len(fi[4]) == 3 or fi[4][3] == 255)
      and len(oi[4]) == 4 and oi[4][3] == 0, str((fi and fi[4], oi and oi[4])))
check("the compile line reports the poster's size", "poster cam-oblique: rendered 320x240" in lines, str(lines)[:400])
ci = info("chart")
chart_fw, chart_fh = frame_px("chart")
check("the chart poster fills its frame at uniform ~2x density",
      ci is not None and density_ok(ci[0], ci[1], chart_fw, chart_fh) and ci[2] is not None and ci[2] > 0.1,
      str((ci, (chart_fw, chart_fh))))
yi = info("youtube")
check("the youtube poster is the thumbnail at 640 px wide with its play mark",
      yi is not None and yi[:2] == (640, 640) and yi[2] is not None and 0.001 < yi[2] < 0.2, str(yi))
pi = info("plotly")
plotly_fw, plotly_fh = frame_px("plotly")
check("the plotly poster fills its frame at uniform ~2x density",
      pi is not None and density_ok(pi[0], pi[1], plotly_fw, plotly_fh) and pi[2] is not None and pi[2] > 0.1,
      str((pi, (plotly_fw, plotly_fh))))
def frame_of(path):
    """The frame index a frames.* poster shows (left half N mod 20, right half
    N div 20, as luma codes 12k+8 read back as grey), and its size."""
    b = open(path, "rb").read()
    w, h, bpp = int.from_bytes(b[16:20], "big"), int.from_bytes(b[20:24], "big"), {2: 3, 6: 4}[b[25]]
    row = png_rows(b, w, h, bpp)[h // 2]
    reds = [row[(w // 4) * bpp], row[(3 * w // 4) * bpp]]
    # Full or limited range: the one whose codes land closest to whole steps.
    ranges = [lambda v: (v - 8) / 12, lambda v: (v * 219 / 255 + 8) / 12]
    fit = lambda f: sum(abs(f(v) - round(f(v))) for v in reds)
    f = min(ranges, key=fit)
    return round(f(reds[0])) + 20 * round(f(reds[1])), (w, h)

for widget, want in [("vid-h264", 60), ("vid-gop", 100), ("vid-vp9", 30), ("vid-end", 119)]:
    got = frame_of(posters[widget]) if widget in posters and os.path.isfile(posters[widget]) else None
    check(f"{widget}: the poster is frame {want} at the video's own 96x54", got == (want, (96, 54)), str(got))
check("a table and a video with no at= get no auto-poster",
      "tab" not in posters and "vid-still" not in posters, str(sorted(posters)))

# --- the html gate -----------------------------------------------------------
REAL = os.path.realpath(ROOT)
DATA = os.environ["XDG_DATA_HOME"]
store_dir = os.path.join(DATA, "io.github.wahahayes.maleficium", "maleficium-widgets", "approvals",
                         hashlib.sha256(REAL.encode()).hexdigest()[:32])
LOG = os.path.join(DATA, "io.github.wahahayes.maleficium", "maleficium-log", "events.jsonl")
def asked(runtime):
    """The runtime.approval-required events the compiles logged for `runtime`."""
    events = [json.loads(x) for x in open(LOG)] if os.path.isfile(LOG) else []
    return [e["event"] for e in events if (e.get("event") or {}).get("action") == "runtime.approval-required"
            and e["event"].get("runtime") == runtime]
def approve(digest, runtime="html:widgets/probe"):
    """The decision the desktop's Approve writes (MCP and the poster child cannot)."""
    os.makedirs(store_dir, exist_ok=True)
    json.dump({"format": 2, "root": REAL, "autoApprove": False, "runtimes": {runtime: {
        "decision": "approved", "digest": digest, "license": "", "vendored": [], "origins": {}, "files": {},
        "decidedAt": 1}}}, open(os.path.join(store_dir, "store.json"), "w"))
MAGENTA = (255, 0, 255)

check("compile: the unapproved probe gets an approval_required line, not a render",
      any(l.startswith("poster html-probe: approval_required (never_approved)") for l in lines)
      and not any(l.startswith("poster html-probe: rendered") for l in lines), str(lines)[:400])
check("...and no map entry", "html-probe" not in posters)
first = asked("html:widgets/probe")
DIGEST = first[-1].get("digest", "") if first else ""
check("...and is logged for the app with the digest to approve",
      len(DIGEST) == 64 and first[-1].get("widgets") == ["html-probe"], str(first)[:300])

approve(DIGEST)
rec = compile_lines()
lines = poster_lines(rec)
check("compile: the approved probe is rendered",
      rec.get("status") == "success" and any(l.startswith("poster html-probe: rendered") for l in lines),
      str(lines)[:400])
probe = mapped().get("html-probe", "")
check("...mapped, its poster the probe's magenta snapshot",
      os.path.isfile(probe) and (png_info(probe) or [0] * 5)[4][:3] == MAGENTA, probe)

js = os.path.join(ROOT, "widgets/probe/probe.js")
orig = open(js).read()
open(js, "a").write("// edited after approval\n")
rec = compile_lines()
lines = poster_lines(rec)
check("compile: an edited probe gets an approval_required line, not a render",
      rec.get("status") == "success"
      and any(l.startswith("poster html-probe: approval_required (changed_since_approval)") for l in lines)
      and not any(l.startswith("poster html-probe: rendered") for l in lines), str(lines)[:400])
check("...and no map entry: its cached poster does not stand in for the approval", "html-probe" not in mapped())
check("...and the app is asked again, with the approved digest gone stale",
      any(e.get("cause") == "changed_since_approval" and e.get("digest") not in ("", DIGEST)
          for e in asked("html:widgets/probe")), str(asked("html:widgets/probe"))[-1:])
open(js, "w").write(orig)
mcp.p.kill()
after = {k: v for k, v in tree(ROOT).items() if not k.startswith(".maleficium/")}
check("the project is untouched outside .maleficium, explicit posters included",
      after == {k: v for k, v in before.items() if not k.startswith(".maleficium/")},
      str(set(after.items()) ^ set(before.items()))[:300])

# --- the poster child --------------------------------------------------------
WEBVIEW = os.path.join(os.environ["SCRATCH"], "webview")
APP_LOG = os.path.join(OUT, "app.log")
def child(env=None):
    return subprocess.Popen([os.environ["APP_BIN"], "--render-posters", "--webview-dir", WEBVIEW],
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=open(APP_LOG, "a"),
                            text=True, env=env)
def job(widget, document, moment=None, timeout_ms=20000):
    return {"widget": widget, "key": "0" * 64, "document": document,
            "init": {"type": "init", "protocol": 1, "widgetId": widget, "runtime": "test@1", "alt": "a",
                     "options": {}, "theme": {"mode": "light", "tokens": {}}, "sources": {}},
            "sources": [], "size": [64, 48], "exact": False, "moment": moment, "pair": None,
            "timeout_ms": timeout_ms}
def send(p, j, name=None):
    """One job line, its reply and how long it took; `name` keeps the PNG in OUT."""
    t0 = time.time()
    p.stdin.write(json.dumps(j) + "\n")
    p.stdin.flush()
    line = p.stdout.readline()
    r = json.loads(line) if line else {"widget": j["widget"], "error": "the child exited"}
    if name and r.get("png_base64"):
        open(os.path.join(OUT, name), "wb").write(base64.b64decode(r["png_base64"]))
    return r, time.time() - t0
def magenta(name):
    i = png_info(os.path.join(OUT, name)) if os.path.exists(os.path.join(OUT, name)) else None
    return i is not None and i[:2] == (64, 48) and i[4][:3] == MAGENTA

PROBE = ("<!doctype html><html><head><meta charset=\"utf-8\"></head><body>"
         "<canvas id=\"c\" width=\"64\" height=\"48\"></canvas><script>" + orig + "</script></body></html>")
HANG = open(os.path.join(os.environ["DEVROOT"], "src-tauri/core/testdata/runtimes/hang@1/index.html")).read()
app = child()
r, _ = send(app, job("probe", PROBE), "child-probe.png")
check("child: a job renders its document's snapshot", r.get("widget") == "probe" and magenta("child-probe.png"), str(r)[:300])
hang, took = send(app, job("hang", HANG, timeout_ms=3000))
check("child: the hang@1 runtime is stopped at its job's time limit",
      "within 3000 ms" in hang.get("error", "") and 2.9 <= took < 10, str((hang, round(took, 2))))
check("...and the error says it sent ready but never a status",
      "sent `ready` and got `init`, but never sent `status`" in hang.get("error", ""), str(hang)[:300])
left = web_processes_left(app.pid)
check("...and its web process is gone", not left, str(left))
r, _ = send(app, job("probe", PROBE), "child-again.png")
check("child: the next job still renders after a kill", magenta("child-again.png"), str(r)[:300])
r, _ = send(app, job("seek", PROBE, moment=1.0), "child-seek.png")
check("child: a job with a moment renders", magenta("child-seek.png"), str(r)[:300])

# The preconnect probe: markup asking the engine to preconnect to a loopback
# listener (static links, as a hostile widget would write them, plus one made
# by script). Only the child turning LinkPreconnect off stops that in WebKit;
# any TCP accept on the listener is the leak.
PC = f"""<!doctype html><html><head><meta charset="utf-8">
<link rel="preconnect" href="http://127.0.0.1:{PC_PORT}">
<link rel="preconnect" href="http://127.0.0.1:{PC_PORT}" crossorigin>
</head><body><link rel="preconnect" href="http://localhost:{PC_PORT}">
<canvas id="c" width="32" height="24"></canvas><script>
var l = document.createElement("link");
l.rel = "preconnect"; l.href = "http://127.0.0.1:{PC_PORT}/js"; document.head.appendChild(l);
var c = document.getElementById("c"), g = c.getContext("2d");
g.fillStyle = "#00ffff"; g.fillRect(0, 0, 32, 24);
addEventListener("message", function (e) {{
  if (e.source !== parent || !e.data || e.data.mfw !== 1) return;
  if (e.data.type === "init") setTimeout(function () {{ parent.postMessage({{ mfw: 1, type: "status", state: "loaded" }}, "*"); }}, 500);
  else if (e.data.type === "snapshot-request")
    parent.postMessage({{ mfw: 1, type: "snapshot", requestId: e.data.requestId, png: c.toDataURL("image/png") }}, "*");
}});
parent.postMessage({{ mfw: 1, type: "ready" }}, "*");
</script></body></html>"""
r, _ = send(app, job("pc", PC), "child-pc.png")
check("child: the preconnect probe renders (its script ran)",
      (png_info(os.path.join(OUT, "child-pc.png")) or [0] * 5)[4][:3] == (0, 255, 255), str(r)[:300])
time.sleep(2)
check("child: no preconnect is opened: LinkPreconnect is off in its webview",
      not pc_hits, f"{len(pc_hits)} TCP accepts on 127.0.0.1:{PC_PORT}")
pc_sock.close()
app.stdin.close()
try:
    code = app.wait(timeout=15)
except subprocess.TimeoutExpired:
    app.kill()
    code = None
check("child: it exits 0 at end of input", code == 0, str(code))
log_lines = open(APP_LOG).read().splitlines()
hw = [l for l in log_lines if l.startswith("hardware acceleration off in poster-")]
windows = [l for l in log_lines if l.startswith("speculative loading off in poster-")]
check("child: hardware acceleration is off in the moment job's window and no other",
      len(hw) == 1 and len(windows) == 5, str((len(hw), len(windows))))
check("child: every render window reports LinkPreconnect off",
      windows and all("LinkPreconnect," in l for l in windows), str(windows[:2]))

HEADLESS = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
bare = child(HEADLESS)
r, _ = send(bare, job("probe", PROBE))
check("child: with no display a job gets the desktop-session text",
      r.get("widget") == "probe" and all(p in r.get("error", "") for p in (
          "needs a desktop session", "xvfb-run", "validate still checks the runtime", "exports live",
          "ask the user to render or approve it")), str(r)[:400])
bare.stdin.close()
check("...and that child exits 0 at end of input", bare.wait(timeout=15) == 0)

# --- runtime_install over MCP -------------------------------------------------
# A draft in a folder outside the project validates in place and installs from
# there. Installing never approves, so the result asks the user; a folder that
# fails the scan is refused and nothing is written.
import shutil, tempfile
mcp = McpClient([os.environ["MCP_BIN"], "--mcp"], "runtime-install")
check("grant project root for install", call("session", {"root_id": "pp", "action": "grant", "root": ROOT})["ok"])
DRAFTS = tempfile.mkdtemp(prefix="mfw-drafts-")
SAMPLES = os.path.join(os.environ["DEVROOT"], "embed-runtime", "samples")
draft = os.path.join(DRAFTS, "series@1")
shutil.copytree(os.path.join(SAMPLES, "series@1"), draft)
v = call("runtime_read", {"action": "validate", "reference": "series@1", "from": draft})
check("install: the draft validates in its own folder", v["ok"] and v.get("valid") is True, str(v)[:300])
had_runtimes = os.path.isdir(os.path.join(ROOT, "runtimes"))
i = call("runtime_install", {"root_id": "pp", "from": draft, "reference": "series@1"})
check("install: runtime_install copies the folder into runtimes/ and asks the user to approve",
      i["ok"] and i.get("path") == "runtimes/series@1" and i.get("outcome") == "installed"
      and i.get("ask_user") is True and i.get("approved") is False, str(i)[:300])
check("...with the draft's files", tree(os.path.join(ROOT, "runtimes", "series@1")) == tree(draft))
bad = call("runtime_install", {"root_id": "pp", "from": os.path.join(SAMPLES, "bad-cdn@1"), "reference": "bad-cdn@1"})
check("install: a folder that fails the scan is refused",
      not bad["ok"] and "does not validate" in bad["error"]
      and not os.path.exists(os.path.join(ROOT, "runtimes", "bad-cdn@1")), str(bad)[:300])
shutil.rmtree(os.path.join(ROOT, "runtimes") if not had_runtimes else os.path.join(ROOT, "runtimes", "series@1"))
shutil.rmtree(DRAFTS)
mcp.p.kill()

# --- the two-pass compile ------------------------------------------------------
# maleficium-cli renders missing auto-posters through the app binary beside it;
# the probe is approved at its current (edited) digest.
mcp = McpClient([os.environ["MCP_BIN"], "--mcp"], "posters-compile")
check("grant project root again", call("session", {"root_id": "pp", "action": "grant", "root": ROOT})["ok"])
MAP = os.path.join(ROOT, ".maleficium", "posters", "posters.map")
def mapped():
    return os.path.isfile(MAP) and "\\mfw@postermap{html-probe}" in open(MAP).read()
rec = compile_lines()
lines = rec.get("lines") or []
check("compile: the approved probe is rendered before the engine runs",
      rec.get("status") == "success" and any(l.startswith("poster html-probe: rendered") for l in lines),
      str([l for l in lines if "poster" in l])[:400])
check("...and mapped", mapped())
pngs = [f for f in os.listdir(os.path.dirname(MAP)) if f.endswith(".png")] if os.path.isfile(MAP) else []
check("...its cached poster is the probe's magenta snapshot",
      len(pngs) == 1 and (png_info(os.path.join(os.path.dirname(MAP), pngs[0])) or [0] * 5)[4][:3] == MAGENTA, str(pngs))
open(js, "w").write(orig + "// edited again\n")
rec = compile_lines()
lines = rec.get("lines") or []
check("compile: an edited probe gets an approval_required line, not a render",
      rec.get("status") == "success"
      and any(l.startswith("poster html-probe: approval_required (changed_since_approval)") for l in lines)
      and not any(l.startswith("poster html-probe: rendered") for l in lines),
      str([l for l in lines if "poster" in l])[:400])
check("...and no map entry: its cached poster does not stand in for the approval", not mapped())
# An at= video with no poster=: the compile renders frame 100 into the cache
# through the subprocess renderer and maps it.
tex = os.path.join(ROOT, "posters.tex")
text = open(tex).read().replace(
    "\\interactiveruntime[runtime=table@1",
    "\\interactiveruntime[runtime=video@1, height=2cm, id=vid-auto, at=3.35, alt={An auto-poster}]{media/frames.mp4}\n\n\\interactiveruntime[runtime=table@1", 1)
open(tex, "w").write(text)
# With no display the poster renderer says what it needs and what to do instead.
HEADLESS = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
def no_display_text(text):
    return all(p in text for p in ("needs a desktop session", "xvfb-run", "validate still checks the runtime",
                                    "exports live", "ask the user to render or approve it"))
shown = mcp
mcp = McpClient([os.environ["MCP_BIN"], "--mcp"], "posters-compile-headless", env=HEADLESS)
check("grant project root, no display", call("session", {"root_id": "pp", "action": "grant", "root": ROOT})["ok"])
rec = compile_lines()
lines = rec.get("lines") or []
check("compile: with no display a missing poster gets the same desktop-session text",
      rec.get("status") == "success"
      and any(l.startswith("poster vid-auto: ") and no_display_text(l) for l in lines),
      str([l for l in lines if "vid-auto" in l])[:500])
mcp.p.kill()
mcp = shown
rec = compile_lines()
lines = rec.get("lines") or []
check("compile: an at= video with no poster= is rendered",
      rec.get("status") == "success" and any(l == "poster vid-auto: rendered 96x54" for l in lines),
      str([l for l in lines if "poster" in l])[:400])
entry = next((l for l in open(MAP).read().splitlines() if "{vid-auto}" in l), "") if os.path.isfile(MAP) else ""
key = re.search(r"[0-9a-f]{64}", entry)
png = os.path.join(os.path.dirname(MAP), key.group(0) + ".png") if key else ""
check("...mapped, with the frame asked for", bool(key) and os.path.isfile(png) and frame_of(png) == (100, (96, 54)),
      entry[:300])
# The finished compile also asked the app: a typed event in the log, which the
# window turns into its Approve | Skip prompt.
log = os.path.join(DATA, "io.github.wahahayes.maleficium", "maleficium-log", "events.jsonl")
asked = [l for l in (json.loads(x) for x in open(log)) if (l.get("event") or {}).get("action") == "runtime.approval-required"] if os.path.isfile(log) else []
check("compile: the unapproved html folder is logged as runtime.approval-required for the app",
      any(l["event"].get("runtime") == "html:widgets/probe" and l["event"].get("widgets") == ["html-probe"]
          and l["event"].get("cause") == "changed_since_approval"
          and l["event"].get("digest") and l["actor"] == "agent" for l in asked),
      str(asked)[:400])
mcp.p.kill()
sys.exit(1 if fails else 0)
EOF
echo ""
echo "POSTER PROOFS COMPLETE: headless renders green."
