"""package-smoke.py — install this host's release packages and prove they work.

The one smoke path for every OS. Only installing is per OS:
  Linux:   the .deb into a clean Ubuntu container (so its Depends are what
           make it run, not a build host's -dev packages); payload checks
           (binaries, desktop entry, dumps resource); the AppImage carries
           no libwayland and ships the dumps resource; every binary needs
           only the C library and what the .deb's Depends install (the
           AppImage: what it bundles)
  macOS:   mount the .dmg, copy the .app out, verify its signature, check
           every binary is built for this machine, and that every Mach-O in
           the bundle links only system libraries or ones inside the bundle;
           the probes below then run with Homebrew and the developer tools
           moved out of sight, as on a Mac that never had them
  Windows: silent NSIS install; check the installed binaries, that every exe
           and dll imports (or delay-loads) only system DLLs or ones in the
           install (no Visual C++ runtime), and run the probes with only
           System32 on PATH and the runner's Visual C++ runtime renamed aside
Then the same checks everywhere:
  1. the installed MCP server, as maleficium-mcp and as the app's --mcp,
     names itself, compiles a page with its bundled engine, and answers a
     SyncTeX lookup (sidecar lookup, the engine, app dirs, and native paths
     all work)
  2. the app's first launch opens the welcome project, read from its own
     event log: the webview ran the UI, IPC reached Rust, project files
     resolved through the fs scope; any error event fails
  3. the app is still running afterwards (plus the AppImage on Linux)
What it does NOT cover: how anything looks or behaves under input.

Usage: python3 e2e/package-smoke.py <artifact-dir> [--image IMAGE | --in-container]
Needs: python3 3.9+; Linux: docker. A first launch needs no recent
projects, so macOS and Windows expect a fresh user (CI runners are).
APT_MIRROR=<url> (an Ubuntu archive, e.g. http://azure.archive.ubuntu.com/ubuntu)
points the Linux containers' apt there instead of the image's own hosts; CI
sets it to the runner's mirror. Container apt retries a failed download and
gives up on an unresponsive mirror after 20 s.
"""
import argparse, atexit, contextlib, glob, json, os, platform, plistlib, shutil, signal, subprocess, sys, tempfile, time

from mcp_client import McpClient

IDENT = "io.github.wahahayes.maleficium"
REQUIRED = ["log.open", "template.welcome", "project.open", "index.open", "file.open"]
EVENTS_WAIT = 60  # seconds for the first launch to log REQUIRED
ALIVE = 20  # seconds a launch must survive
HERE = os.path.dirname(os.path.abspath(__file__))

# CI_SMOKE_LOGS=<dir> keeps each probe's full output as <target>.log (default: a
# temp dir, removed on exit); failures still print only the tail, like ci-e2e.sh.
SMOKE_LOGS = os.environ.get("CI_SMOKE_LOGS")
if SMOKE_LOGS:
    os.makedirs(SMOKE_LOGS, exist_ok=True)
else:
    SMOKE_LOGS = tempfile.mkdtemp(prefix="smoke-logs-")
    atexit.register(lambda: shutil.rmtree(SMOKE_LOGS, ignore_errors=True))


def say(msg):
    print("smoke: " + msg, flush=True)


def fail(msg):
    sys.exit("smoke: FAIL " + msg)


def run(cmd, **kw):
    return subprocess.run(cmd, check=True, **kw)


def one(dir, pattern):
    found = glob.glob(os.path.join(dir, pattern))
    if len(found) != 1:
        fail("need exactly one %s in %s, found %s" % (pattern, dir, found))
    return found[0]


# ---- shared checks ---------------------------------------------------------


def compile_probe(cmd, scratch, env=None):
    """initialize -> session grant -> paper start -> paper poll -> sync_view forward over
    the stdio of an installed MCP server, started as `cmd` (a list)."""
    os.makedirs(scratch, exist_ok=True)
    with open(os.path.join(scratch, "main.tex"), "w") as f:
        f.write("\\documentclass{article}\n\\begin{document}\nSmoke.\n\\end{document}\n")
    mcp = McpClient(cmd, "smoke", env=env)

    def call(name, args):
        ok, r = mcp.tool(name, args)
        if not ok:
            fail("%s: %s" % (name, r))
        return r

    who = mcp.server_info
    if who["name"] != "maleficium":
        fail("%s: serverInfo is %s" % (" ".join(cmd), who))
    call("session", {"root_id": "smoke", "action": "grant", "root": scratch})
    job = call("paper", {"action": "start", "root_id": "smoke", "main_rel": "main.tex"})["job_id"]
    deadline = time.time() + 300
    rec = {"status": "running"}
    while rec["status"] == "running" and time.time() < deadline:
        rec = call("paper", {"action": "poll", "job_id": job, "tail_lines": 5, "wait_ms": 30000})
    if rec["status"] != "success":
        path = os.path.join(SMOKE_LOGS, "compile-%s.log" % os.path.basename(cmd[0]))
        with open(path, "w") as f:
            f.write(str(rec))
        fail("compile %s: %s (log %s)" % (rec["status"], str(rec)[:300], path))
    hit = call("sync_view", {"root_id": "smoke", "action": "forward", "main_rel": "main.tex", "tex_rel": "main.tex", "line": 3})
    mcp.close()
    if hit.get("page") != 1:
        fail("sync_view forward: %s" % hit)
    say("%s: %s %s, compile + sync ok" % (" ".join([os.path.basename(cmd[0])] + cmd[1:]), who["name"], who["version"]))


def read_events(path):
    try:
        with open(path, encoding="utf-8") as f:
            lines = [l for l in f.read().splitlines() if l.strip()]
    except FileNotFoundError:
        return []
    out = []
    for l in lines:
        try:
            out.append(json.loads(l))
        except ValueError:
            pass  # a line mid-write; the next poll sees it whole
    return out


def wait_for_welcome(path):
    """None when the first launch logged REQUIRED and no error, else why not."""
    deadline = time.time() + EVENTS_WAIT
    while True:
        events = read_events(path)
        actions = [e["event"].get("action") for e in events if isinstance(e.get("event"), dict)]
        errors = [e.get("message", "") for e in events if e.get("kind") == "error"]
        missing = [a for a in REQUIRED if a not in actions]
        if errors or not missing or time.time() > deadline:
            break
        time.sleep(1)
    for e in events:
        if e.get("kind") == "warn":
            say("app warn: %s" % e.get("message", "")[:200])
    if not events:
        return "no event log at %s (the UI never started recording)" % path
    if errors:
        path = os.path.join(SMOKE_LOGS, "welcome-errors.log")
        with open(path, "w") as f:
            f.write("\n".join(errors))
        return "error events: %s (log %s)" % ("; ".join(m[:200] for m in errors), path)
    if missing:
        return "event log lacks %s (has %s)" % (missing, sorted(set(actions)))
    say("launch events ok: %d events, %s" % (len(events), ",".join(REQUIRED)))
    return None


def stop(p):
    if p.poll() is not None:
        return
    if os.name == "posix":
        os.killpg(p.pid, signal.SIGKILL)
    else:
        p.kill()
    p.wait()


def launch(name, cmd, events=None, env=None):
    """Start the app; check its first-launch events (if given), still alive."""
    log = tempfile.TemporaryFile()
    p = subprocess.Popen(cmd, stdout=log, stderr=subprocess.STDOUT, env=env, start_new_session=os.name == "posix")
    try:
        why = wait_for_welcome(events) if events else None
        time.sleep(5 if events else ALIVE)
        alive = p.poll() is None
    finally:
        stop(p)
    log.seek(0)
    data = log.read().decode(errors="replace")
    path = os.path.join(SMOKE_LOGS, "launch-%s.log" % name)
    with open(path, "w") as f:
        f.write(data)
    if why or not alive:
        print(data[-3000:])
        fail("%s: %s (log %s)" % (name, why or "exited early (code %s)" % p.returncode, path))
    say("%s launch ok (log %s)" % (name, path))


# ---- object files ----------------------------------------------------------


MACHO_MAGIC = (b"\xcf\xfa\xed\xfe", b"\xce\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\xca\xfe\xba\xbf")
ELF_MAGIC = (b"\x7fELF",)
PE_MAGIC = (b"MZ",)


def object_files(root, magics, suffixes=None):
    """Every regular file under `root` that starts with one of `magics`: the
    executables and libraries of one object format. `suffixes` narrows by name."""
    for dirpath, _, files in os.walk(root):
        for f in files:
            path = os.path.join(dirpath, f)
            if os.path.islink(path) or not os.path.isfile(path):
                continue
            if suffixes and not f.lower().endswith(suffixes):
                continue
            with open(path, "rb") as fh:
                if fh.read(4).startswith(magics):
                    yield path


def dependency_report(found, checked, allowed):
    """The one dependency-leak report, for every object format. `found` maps each
    checked file to the dependencies it has that a clean machine lacks. Prints one
    `smoke:   <file> links <dep>` line per leak and returns the failure message
    (None when clean), so a caller can run its probes before failing."""
    if not found:
        say("dependencies ok (%d files link only %s)" % (checked, allowed))
        return None
    for f, deps in sorted(found.items()):
        for d in deps:
            print("smoke:   %s links %s" % (f, d), flush=True)
    return "%d of %d files link something outside %s (listed above)" % (len(found), checked, allowed)


def probes_then_leaks(leaks, probes):
    """Run `probes` (a function), then fail on `leaks`. A leak is the likely cause of
    a probe failure, so say so; and when the probes pass, still fail on the leak."""
    try:
        probes()
    except SystemExit:
        if leaks:
            say("dependencies: " + leaks)
        raise
    if leaks:
        fail(leaks)


# ---- per OS ----------------------------------------------------------------


# Prepares apt in a clean container before its first update: retries, a 20 s
# connect/read timeout, and APT_MIRROR (passed through by docker -e) in place
# of the archive and security hosts the image names.
APT_PREP = (
    "export DEBIAN_FRONTEND=noninteractive; "
    "printf 'Acquire::Retries \"5\";\\nAcquire::http::Timeout \"20\";\\n' >/etc/apt/apt.conf.d/80-retries; "
    'if [ -n "${APT_MIRROR:-}" ]; then '
    "for f in /etc/apt/sources.list /etc/apt/sources.list.d/*.sources; do "
    '[ -f "$f" ] && sed -i -E "s#https?://(archive|security)\\.ubuntu\\.com/ubuntu/?#${APT_MIRROR%/}/#g" "$f"; '
    "done; "
    'echo "apt mirror: $APT_MIRROR"; '
    "fi; "
)


def container(dir, image, *mounts):
    """docker run argv for a clean `image` with the artifacts at /pkg and APT_MIRROR passed in."""
    argv = ["docker", "run", "--rm", "-e", "APT_MIRROR", "-v", "%s:/pkg:ro" % os.path.abspath(dir)]
    for m in mounts:
        argv += ["-v", m]
    return argv + [image]


def linux_in_container(dir, image):
    """Re-run this script inside a clean `image` against the same artifacts."""
    run(container(dir, image, "%s:/e2e:ro" % HERE) + [
        "bash", "-c", APT_PREP + "apt-get update -qq && apt-get install -y -qq python3 >/dev/null"
        " && python3 /e2e/package-smoke.py /pkg --in-container"])


# Releases whose apt must be able to resolve the .deb's Depends (the main run installs it on --image).
LINUX_RESOLVE_ON = ["ubuntu:26.04"]


def linux_resolves_on(dir, image):
    """Dry-run the .deb install on `image`: its Depends exist there, by name."""
    run(container(dir, image) + [
        "bash", "-c", APT_PREP + "apt-get update -qq && apt-get install -s -y /pkg/Maleficium_*_amd64.deb >/dev/null"])
    say("deb resolves its Depends on %s" % image)


LINUX_SCREEN = "1280x800x24"  # xvfb-run's default is 640x480x8


LINUX_HOST = {  # the C library family: part of every Linux a user could run this on
    "libc.so.6", "libm.so.6", "libdl.so.2", "libpthread.so.0", "librt.so.1", "libutil.so.1", "libresolv.so.2",
    "ld-linux-x86-64.so.2", "ld-linux-aarch64.so.1",
}


# What an AppImage leaves to the host by convention: the AppImageCommunity excludelist
# (libraries tied to the host's graphics and system stack), plus libwayland-*, which
# the smoke requires an AppImage not to bundle. Exactly what this AppImage needs from
# the list today; a new one fails until someone checks it is on the list.
LINUX_APPIMAGE_HOST = {
    "libX11.so.6", "libX11-xcb.so.1", "libxcb.so.1", "libGL.so.1", "libEGL.so.1", "libgbm.so.1", "libdrm.so.2",
    "libz.so.1", "libgcc_s.so.1", "libstdc++.so.6", "libfontconfig.so.1", "libfreetype.so.6", "libharfbuzz.so.0",
    "libfribidi.so.0", "libexpat.so.1", "libgpg-error.so.0", "libgmp.so.10", "libcom_err.so.2",
}


def elf_needed(path):
    """The sonames a 64-bit little-endian ELF file lists as DT_NEEDED."""
    import struct

    with open(path, "rb") as f:
        data = f.read()
    if data[:5] != b"\x7fELF\x02" or data[5] != 1:
        fail("%s is not a 64-bit little-endian ELF file" % path)
    phoff = struct.unpack_from("<Q", data, 32)[0]
    phentsize, phnum = struct.unpack_from("<HH", data, 54)
    loads, dynamic = [], None
    for i in range(phnum):
        kind, _, offset, vaddr, _, filesz, _, _ = struct.unpack_from("<IIQQQQQQ", data, phoff + i * phentsize)
        if kind == 1:
            loads.append((vaddr, offset, filesz))
        elif kind == 2:
            dynamic = (offset, filesz)
    if not dynamic:
        return []  # statically linked

    def offset(vaddr):
        for va, off, size in loads:
            if va <= vaddr < va + size:
                return off + vaddr - va
        fail("%s: address %#x is in no segment" % (path, vaddr))

    needed, strtab = [], None
    for at in range(dynamic[0], dynamic[0] + dynamic[1], 16):
        tag, val = struct.unpack_from("<qQ", data, at)
        if tag == 0:
            break
        if tag == 1:
            needed.append(val)
        elif tag == 5:
            strtab = offset(val)
    return [data[strtab + n : data.index(b"\0", strtab + n)].decode() for n in needed]


def dpkg_owner(path):
    """The package that owns `path` (or the same file under /usr, for the merged-usr aliases)."""
    for candidate in dict.fromkeys([path, os.path.realpath(path), "/usr" + path]):
        r = subprocess.run(["dpkg", "-S", candidate], capture_output=True, text=True)
        if r.returncode == 0:
            return r.stdout.split(":")[0].split(",")[0].strip()
    return None


def linux_deb_dependencies(files):
    """Every library an installed .deb binary needs must come from a package in the
    closure of the .deb's Depends (so apt installs it), or be the C library. Run
    before any test tooling is installed, so a library the image happens to have
    but the Depends omit is caught."""
    tree = run(["apt-cache", "depends", "--recurse", "--no-recommends", "--no-suggests", "--no-conflicts", "--no-breaks",
                "--no-replaces", "--no-enhances", "maleficium"], capture_output=True, text=True).stdout
    closure = {l.split(":")[0] for l in tree.splitlines() if l and not l.startswith((" ", "<"))}
    cache = {}
    for line in run(["ldconfig", "-p"], capture_output=True, text=True).stdout.splitlines()[1:]:
        if "x86-64" in line or "AArch64" in line:
            cache.setdefault(line.split()[0], line.rsplit("=> ", 1)[-1])
    elfs = [f for f in files if os.path.isfile(f) and not os.path.islink(f) and open(f, "rb").read(4) in ELF_MAGIC]
    found = {}
    for f in elfs:
        bad = []
        for need in elf_needed(f):
            if need in LINUX_HOST:
                continue
            owner = dpkg_owner(cache[need]) if need in cache else None
            if owner is None:
                bad.append("%s (not installed)" % need)
            elif owner not in closure:
                bad.append("%s (from %s, not a dependency)" % (need, owner))
        if bad:
            found[f] = bad
    return dependency_report(found, len(elfs), "the C library or the .deb's Depends")


def linux_appimage_dependencies(root):
    """Every library an AppImage binary needs must be inside the AppImage, the C library,
    or one an AppImage leaves to the host."""
    bundled = {f for _, _, fs in os.walk(root) for f in fs}
    elfs = list(object_files(root, ELF_MAGIC))
    found = {}
    for f in elfs:
        bad = [
            n for n in elf_needed(f)
            if n not in bundled and n not in LINUX_HOST and n not in LINUX_APPIMAGE_HOST and not n.startswith("libwayland-")
        ]
        if bad:
            found[os.path.relpath(f, root)] = bad
    return dependency_report(found, len(elfs), "the C library, the host libraries AppImages assume, or libraries inside the AppImage")


def linux(dir):
    deb = one(dir, "Maleficium_*_amd64.deb")
    img = deb[: -len(".deb")] + ".AppImage"
    if not os.path.isfile(img):
        fail("missing %s" % img)
    fields = run(["dpkg-deb", "-f", deb, "Package", "Version", "Depends"], capture_output=True, text=True).stdout
    say("control: " + " ".join(fields.split()))
    apt = dict(os.environ, DEBIAN_FRONTEND="noninteractive")
    run(["apt-get", "install", "-y", "-qq", os.path.abspath(deb)], stdout=subprocess.DEVNULL, env=apt)
    files = run(["dpkg", "-L", "maleficium"], capture_output=True, text=True).stdout.splitlines()
    for want in ["/usr/bin/maleficium", "/usr/bin/maleficium-mcp", "/usr/bin/maleficium-engine"]:
        if want not in files:
            fail("package lacks %s" % want)
    if not any(f.endswith("Maleficium.desktop") for f in files):
        fail("package lacks its desktop entry")
    dumps = [f for f in files if f.startswith("/usr/lib/Maleficium/resources/dumps/")]
    if not any(os.path.basename(f).startswith("latex.") and f.endswith(".dump.txt") for f in dumps):
        fail("package lacks the latexml format dumps under /usr/lib/Maleficium/resources/dumps")
    say("install ok (%d dumps resource files)" % len(dumps))
    deb_leaks = linux_deb_dependencies(files)  # before the test tooling below is installed
    run(["apt-get", "install", "-y", "-qq", "xvfb", "matchbox-window-manager"], stdout=subprocess.DEVNULL, env=apt)
    with tempfile.TemporaryDirectory() as t:
        run([os.path.abspath(img), "--appimage-extract"], cwd=t, stdout=subprocess.DEVNULL)
        bundled = glob.glob(os.path.join(t, "squashfs-root/usr/lib/libwayland-*"))
        if bundled:
            fail("AppImage bundles %s (clashes with newer host Mesa)" % os.path.basename(bundled[0]))
        dumps = glob.glob(os.path.join(t, "squashfs-root/usr/lib/Maleficium/resources/dumps/latex.*.dump.txt"))
        if not dumps:
            fail("AppImage lacks the latexml format dumps (usr/lib/Maleficium/resources/dumps)")
        app_leaks = linux_appimage_dependencies(os.path.join(t, "squashfs-root"))
    say("AppImage bundles no libwayland, dumps resource ok")
    home = tempfile.mkdtemp(prefix="smoke-home-")
    env = {k: v for k, v in os.environ.items() if not k.startswith("XDG_")}
    env["HOME"] = home
    events = os.path.join(home, ".local/share", IDENT, "maleficium-log/events.jsonl")
    # matchbox maximizes the window to the whole screen, as a desktop session would
    session = "matchbox-window-manager -use_titlebar no & exec maleficium"
    appimage_env = dict(env, APPIMAGE_EXTRACT_AND_RUN="1")

    def probes():
        compile_probe(["/usr/bin/maleficium-mcp"], os.path.join(home, "doc"), env)
        compile_probe(["/usr/bin/maleficium", "--mcp"], os.path.join(home, "doc-app"), env)
        compile_probe([os.path.abspath(img), "--mcp"], os.path.join(home, "doc-appimage"), appimage_env)
        launch("deb", ["xvfb-run", "-a", "-s", "-screen 0 " + LINUX_SCREEN, "sh", "-c", session], events=events, env=env)
        launch("AppImage", ["xvfb-run", "-a", os.path.abspath(img)], env=appimage_env)

    probes_then_leaks("; ".join(l for l in (deb_leaks, app_leaks) if l) or None, probes)


def macho_offenders(app, path):
    """The dependencies of one Mach-O that a clean Mac would not have: anything but
    /usr/lib, /System/Library, or an @executable_path/@loader_path/@rpath path that
    lands inside the bundle (Homebrew's /opt/homebrew, /usr/local/... are absent)."""
    out = lambda *a: run(["otool", *a, path], capture_output=True, text=True).stdout
    own = set(out("-D").splitlines()[1:])  # a dylib's own install name is not a dependency
    rpaths = [l.split()[1] for l in out("-l").splitlines() if l.strip().startswith("path ") and "(offset" in l]
    exe_dir = os.path.join(app, "Contents/MacOS")
    here = os.path.dirname(path)
    inside = lambda p: os.path.exists(p) and os.path.realpath(p).startswith(os.path.realpath(app) + os.sep)
    bad = []
    for line in out("-L").splitlines()[1:]:
        dep = line.strip().split(" (compatibility")[0]
        if not dep or dep in own:
            continue
        if dep.startswith(("/usr/lib/", "/System/Library/")):
            continue
        base = {"@executable_path": exe_dir, "@loader_path": here}
        head, _, rest = dep.partition("/")
        if head in base:
            ok = inside(os.path.join(base[head], rest))
        elif head == "@rpath":
            ok = any(
                inside(os.path.join(base.get(r.partition("/")[0], ""), r.partition("/")[2], rest))
                for r in rpaths
                if r.partition("/")[0] in base
            )
        else:
            ok = False
        if not ok:
            bad.append(dep)
    return bad


def macos_dependencies(app):
    files = list(object_files(app, MACHO_MAGIC))
    found = {os.path.relpath(f, app): macho_offenders(app, f) for f in files}
    found = {f: d for f, d in found.items() if d}
    return dependency_report(found, len(files), "system libraries or ones inside the bundle")


@contextlib.contextmanager
def macos_hidden_tooling():
    """Yield an env for the probes, with what a clean Mac lacks moved aside: Homebrew
    (/opt/homebrew on Apple silicon; its libraries under /usr/local on both), every
    Xcode in /Applications and the Command Line Tools, so `xcode-select -p` fails as
    it does on a Mac that never had them. CI runners have all of it, so a binary that
    leans on any of it passes there and fails for users. The paths come back in the
    finally."""
    paths = ["/opt/homebrew"] + ["/usr/local/" + d for d in ("lib", "opt", "Cellar")]
    paths += sorted(glob.glob("/Applications/Xcode*.app")) + ["/Library/Developer/CommandLineTools"]
    moved = []
    try:
        for p in paths:
            if os.path.lexists(p):
                run(["sudo", "mv", p, p + ".smoke-hidden"])
                moved.append(p)
        still = [p for p in paths if os.path.lexists(p)]
        if still:
            fail("could not hide %s" % still)
        env = dict(os.environ)
        env.pop("DEVELOPER_DIR", None)
        env["PATH"] = ":".join(d for d in env["PATH"].split(":") if not d.startswith(("/opt/homebrew", "/usr/local")))
        dev = subprocess.run(["xcode-select", "-p"], capture_output=True, text=True, env=env)
        if dev.returncode == 0:
            fail("developer tools still found at %s" % dev.stdout.strip())
        say("hid %s; xcode-select -p fails" % (", ".join(moved) or "nothing (none present)"))
        yield env
    finally:
        for p in moved:
            run(["sudo", "mv", p + ".smoke-hidden", p])


def macos(dir):
    dmg = one(dir, "Maleficium_*.dmg")
    t = tempfile.mkdtemp(prefix="smoke-")
    mnt = os.path.join(t, "dmg")
    run(["hdiutil", "attach", "-nobrowse", "-readonly", "-mountpoint", mnt, dmg], stdout=subprocess.DEVNULL)
    try:
        run(["cp", "-R", os.path.join(mnt, "Maleficium.app"), t])
    finally:
        run(["hdiutil", "detach", mnt], stdout=subprocess.DEVNULL)
    app = os.path.join(t, "Maleficium.app")
    run(["codesign", "--verify", "--deep", "--strict", app])
    say("signature ok")
    bin = os.path.join(app, "Contents/MacOS")
    arch = platform.machine()  # arm64 or x86_64, as lipo names them
    for b in ["maleficium-mcp", "maleficium-engine"]:
        path = os.path.join(bin, b)
        if not os.access(path, os.X_OK):
            fail("bundle lacks %s" % b)
        archs = run(["lipo", "-archs", path], capture_output=True, text=True).stdout.split()
        if arch not in archs:
            fail("%s is %s, not %s" % (b, archs, arch))
    say("bundle ok (%s)" % arch)
    deps = macos_dependencies(app)  # needs otool, so before the tools are hidden; fails below
    with open(os.path.join(app, "Contents/Info.plist"), "rb") as f:
        main = plistlib.load(f)["CFBundleExecutable"]
    events = os.path.expanduser("~/Library/Application Support/%s/maleficium-log/events.jsonl" % IDENT)
    with macos_hidden_tooling() as env:

        def probes():
            compile_probe([os.path.join(bin, "maleficium-mcp")], os.path.join(t, "doc"), env=env)
            compile_probe([os.path.join(bin, main), "--mcp"], os.path.join(t, "doc-app"), env=env)
            launch("app", [os.path.join(bin, main)], events=events, env=env)

        probes_then_leaks(deps, probes)


# DLLs a fresh Windows 10+ has in System32, plus the API sets (api-ms-win-*, which
# includes the UCRT). This is exactly what the three exes import today (the smoke
# logs it); a new import fails here until someone checks it ships with Windows and
# adds it. Anything else must be a file in the install itself. The Visual C++
# runtime (msvcp140.dll, vcruntime140.dll, ...) is on CI runners but not on a fresh
# Windows, so it fails here (it would start with 0xC0000135).
WINDOWS_SYSTEM = {
    "advapi32.dll", "bcrypt.dll", "bcryptprimitives.dll", "combase.dll", "comctl32.dll", "crypt32.dll",
    "dwmapi.dll", "gdi32.dll", "imm32.dll", "kernel32.dll", "msimg32.dll", "ntdll.dll", "ole32.dll", "oleaut32.dll",
    "shell32.dll", "shlwapi.dll", "user32.dll", "userenv.dll", "ws2_32.dll",
}


def pe_imports(path):
    """The DLL names a PE file imports, lowercased, from its import table and its
    delay-load table (a delay-loaded DLL missing on a clean machine fails only when
    first called, so a launch probe can miss it)."""
    import struct

    with open(path, "rb") as f:
        data = f.read()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe : pe + 4] != b"PE\0\0":
        fail("%s is not a PE file" % path)
    _, nsections, _, _, _, optsize = struct.unpack_from("<HHIIIH", data, pe + 4)
    opt = pe + 24
    magic = struct.unpack_from("<H", data, opt)[0]
    if magic not in (0x10B, 0x20B):  # PE32 (the NSIS uninstaller) or PE32+
        fail("%s is not a PE file" % path)
    dirs = 96 if magic == 0x10B else 112  # offset of the data directories
    import_rva = struct.unpack_from("<I", data, opt + dirs + 8)[0]  # data directory 1: imports
    delay_rva = struct.unpack_from("<I", data, opt + dirs + 13 * 8)[0]  # 13: delay-load imports
    image_base = struct.unpack_from("<I", data, opt + 28)[0] if magic == 0x10B else struct.unpack_from("<Q", data, opt + 24)[0]
    sections = [struct.unpack_from("<IIII", data, opt + optsize + i * 40 + 8) for i in range(nsections)]

    def offset(rva):
        for vsize, vaddr, rawsize, rawptr in sections:
            if vaddr <= rva < vaddr + max(vsize, rawsize):
                return rawptr + rva - vaddr
        fail("%s: rva %#x is in no section" % (path, rva))

    def table(rva, size, name_at):
        """The DLL names in a table of `size`-byte descriptors ending in an all-zero one."""
        at = offset(rva) if rva else None
        while at is not None:
            entry = struct.unpack_from("<%dI" % (size // 4), data, at)
            if not any(entry):
                return
            name_rva = entry[name_at]
            if size == 32 and not entry[0] & 1:  # an old-style delay descriptor holds VAs
                name_rva -= image_base
            name = offset(name_rva)
            yield data[name : data.index(b"\0", name)].decode("ascii").lower()
            at += size

    return set(table(import_rva, 20, 3)) | set(table(delay_rva, 32, 1))


def windows_dependencies(dest):
    shipped = list(object_files(dest, PE_MAGIC, (".exe", ".dll")))
    local = {os.path.basename(f).lower() for f in shipped}
    found, seen = {}, set()
    for f in shipped:
        imports = pe_imports(f)
        seen |= imports - local
        bad = sorted(
            d for d in imports
            if d not in WINDOWS_SYSTEM and d not in local and not d.startswith(("api-ms-win-", "ext-ms-win-"))
        )
        if bad:
            found[os.path.relpath(f, dest)] = bad
    say("system DLLs imported (and delay-loaded): " + " ".join(sorted(d for d in seen if not d.startswith("api-ms-win-"))))
    return dependency_report(found, len(shipped), "Windows system DLLs or ones in the install")


# The Visual C++ runtime's DLL names (all versions 14.x share the 140 suffix). The
# *_clr0400.dll copies are the .NET Framework's own, part of every Windows: kept.
VC_RUNTIME = ["vcruntime140*.dll", "msvcp140*.dll", "concrt140*.dll", "vccorlib140*.dll", "vcomp140*.dll", "vcamp140*.dll", "mfc140*.dll"]


@contextlib.contextmanager
def windows_hidden_runtime():
    """Rename the Visual C++ runtime in System32 and SysWOW64 aside for the probes. A
    fresh Windows has none of it; CI runners do, so a binary that loads it at run time
    (not through its import table) passes there and fails for users. The files are
    TrustedInstaller's: take them over, then give back their owner and ACL in the
    finally (owner first, while the grant still allows it). A DLL already loaded can
    still be renamed."""
    root = os.environ.get("SystemRoot", r"C:\Windows")
    dirs = [os.path.join(root, d) for d in ("System32", "SysWOW64")]
    found = lambda: sorted(
        f for d in dirs for g in VC_RUNTIME for f in glob.glob(os.path.join(d, g)) if not f.lower().endswith("_clr0400.dll")
    )
    acls = tempfile.mkdtemp(prefix="smoke-acl-")
    moved = []
    try:
        for f in found():
            acl = os.path.join(acls, "%d.acl" % len(moved))
            run(["icacls", f, "/save", acl], stdout=subprocess.DEVNULL)
            run(["takeown", "/f", f, "/a"], stdout=subprocess.DEVNULL)
            run(["icacls", f, "/grant", "*S-1-5-32-544:F"], stdout=subprocess.DEVNULL)  # Administrators
            os.rename(f, f + ".smoke-hidden")
            moved.append((f, acl))
        if found():
            fail("could not hide %s" % found())
        say("hid the Visual C++ runtime: %s" % (" ".join(os.path.relpath(f, root) for f, _ in moved) or "nothing (none present)"))
        yield
    finally:
        unrestored = []
        for f, acl in moved:
            try:
                os.rename(f + ".smoke-hidden", f)
                run(["icacls", f, "/setowner", "NT SERVICE\\TrustedInstaller"], stdout=subprocess.DEVNULL)
                run(["icacls", os.path.dirname(f), "/restore", acl], stdout=subprocess.DEVNULL)
            except (OSError, subprocess.CalledProcessError) as e:
                unrestored.append("%s (%s)" % (f, e))
        if unrestored:
            fail("could not restore %s" % "; ".join(unrestored))


def windows(dir):
    setup = one(dir, "Maleficium_*-setup.exe")
    dest = tempfile.mkdtemp(prefix="smoke-")
    # NSIS takes /D= last and unquoted, so pass a raw command line.
    run('"%s" /S /D=%s' % (setup, dest))
    for b in ["Maleficium.exe", "maleficium-mcp.exe", "maleficium-engine.exe"]:
        if not os.path.isfile(os.path.join(dest, b)):
            fail("install lacks %s" % b)
    deps = windows_dependencies(dest)
    # A fresh Windows has none of the runner's toolchains on PATH (vcpkg, MSYS, cargo, ...).
    root = os.environ.get("SystemRoot", r"C:\Windows")
    env = dict(os.environ, PATH=";".join([root + r"\System32", root, root + r"\System32\Wbem"]))
    events = os.path.join(os.environ["APPDATA"], IDENT, "maleficium-log", "events.jsonl")

    def probes():
        compile_probe([os.path.join(dest, "maleficium-mcp.exe")], os.path.join(dest, "..", "smoke-doc"), env=env)
        compile_probe([os.path.join(dest, "Maleficium.exe"), "--mcp"], os.path.join(dest, "..", "smoke-doc-app"), env=env)
        launch("app", [os.path.join(dest, "Maleficium.exe")], events=events, env=env)

    with windows_hidden_runtime():
        probes_then_leaks(deps, probes)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("dir", help="directory holding this host's packages (scripts/package.sh --out)")
    ap.add_argument("--image", default="ubuntu:24.04", help="Linux: clean image to install into")
    ap.add_argument("--in-container", action="store_true", help=argparse.SUPPRESS)
    a = ap.parse_args()
    system = platform.system()
    if system == "Linux":
        if a.in_container:
            linux(a.dir)
        else:
            linux_in_container(a.dir, a.image)
            for image in LINUX_RESOLVE_ON:
                linux_resolves_on(a.dir, image)
    elif system == "Darwin":
        macos(a.dir)
    elif system == "Windows":
        windows(a.dir)
    else:
        fail("unsupported host: %s" % system)
    if not a.in_container:
        say("ALL GREEN")


if __name__ == "__main__":
    main()
