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
  1. shared_session, on Linux for the .deb and the AppImage: an agent, the app's
     --mcp, starts the app, which ends after the agent; it compiles a page with
     the bundled engine, the first one after installing the TeX files, and jumps
     from its text to the PDF and back, there and then in the open window's
     session; the first launch opens the
     welcome project; the app outlives a killed agent, a second launch leaves
     it to the open app, which outlives its window until the agent leaves; a
     launch opens the window of an app that an agent started, whose compile
     goes on when the window closes; that app, once updated, makes way for the
     new one; an engine in the middle of a compile ends with the server or the
     app that is killed
  2. every run was given a data dir, and none made the app's default folders
What it does NOT cover: how anything looks or behaves under input, and which
window has the focus after the second launch.

Usage: python3 e2e/package-smoke.py <artifact-dir> [--image IMAGE | --in-container]
Needs: python3 3.9+; Linux: docker. On macOS and Windows it installs the app
for the user who runs it, and fails where that user already has app data, so run
it there as a user made for it (CI runners are).
APT_MIRROR=<url> (an Ubuntu archive, e.g. http://azure.archive.ubuntu.com/ubuntu)
points the Linux containers' apt there instead of the image's own hosts; CI
sets it to the runner's mirror. Container apt retries a failed download and
gives up on an unresponsive mirror after 20 s.
"""
import argparse, atexit, contextlib, glob, os, platform, plistlib, shutil, signal, subprocess, sys, tempfile, threading, time

from mcp_client import McpClient

IDENT = "io.github.wahahayes.maleficium"
HERE = os.path.dirname(os.path.abspath(__file__))

# CI_SMOKE_LOGS=<dir> keeps what each scenario's processes print and the app's own log
# as session-*.log (default: a temp dir, removed on exit).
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


def expect(ok, what):
    if not ok:
        raise RuntimeError(what)


def tool(mcp, name, **args):
    ok, r = mcp.tool(name, args)
    expect(ok, "%s: %s" % (name, r))
    return r


def compile_page(mcp, paper):
    """session grant -> paper start -> paper poll -> sync forward -> sync inverse: the project's id."""
    root = tool(mcp, "session", action="grant", path=paper)["rootId"]
    job = tool(mcp, "paper", action="start", rootId=root, mainRel="main.tex")["job"]
    rec = {"outcome": None}
    while not rec["outcome"]:
        rec = tool(mcp, "paper", action="poll", job=job, tail=5, waitMs=30000)
    expect(rec["outcome"]["status"] == "success", "compile: %s" % rec)
    hit = tool(mcp, "sync", action="forward", rootId=root, mainRel="main.tex", texRel="main.tex", line=3)
    expect(hit.get("page") == 1, "sync forward: %s" % hit)
    # In points from the top left: on the page's one word.
    back = tool(mcp, "sync", action="inverse", rootId=root, mainRel="main.tex", page=1, x=150, y=130)
    expect(back == {"rel": "main.tex", "line": 3}, "sync inverse: %s" % back)
    return root


def processes():
    """What runs on this machine, whoever started it: {pid: (parent's pid, name or command)}."""
    if platform.system() == "Windows":
        row = "ForEach-Object { '{0} {1} R {2}' -f $_.ProcessId, $_.ParentProcessId, $_.Name }"
        cmd = ["powershell", "-NoProfile", "-Command", "Get-CimInstance Win32_Process | " + row]
    else:
        cmd = ["ps", "-Awwo", "pid=,ppid=,stat=,args="]
    rows = [l.split(None, 3) for l in run(cmd, capture_output=True, text=True, errors="replace").stdout.splitlines()]
    expect(os.getpid() in {int(r[0]) for r in rows}, "the list of processes lacks this one")
    return {int(r[0]): (int(r[1]), r[-1]) for r in rows if not r[2].startswith("Z")}


def engines():
    """The engines among them: {pid: parent's pid}."""
    return {pid: parent for pid, (parent, name) in processes().items() if "maleficium-engine" in name}


def start_loop(mcp, dir):
    """Start a compile in which TeX loops: its job, once TeX runs."""
    paper = tempfile.mkdtemp(prefix="loop-", dir=dir)
    with open(os.path.join(paper, "main.tex"), "w") as f:
        f.write("\\def\\loop{\\loop}\\loop\n")
    root = tool(mcp, "session", action="grant", path=paper)["rootId"]
    job = tool(mcp, "paper", action="start", rootId=root, mainRel="main.tex")["job"]
    rec = None
    while "Running TeX" not in str(rec):
        rec = tool(mcp, "paper", action="poll", job=job, tail=5, waitMs=500)
        expect(not rec["outcome"], "compile: %s" % rec)
    return job


def engine_ends_with(p, mcp, dir):
    """Kill `p`, whose session `mcp` is in, while TeX loops in a compile there: its
    engines, known by their parent before the kill, end within 10 s."""
    start_loop(mcp, dir)
    parent = tool(mcp, "session", action="info")["pid"]
    ours = {pid for pid, started_by in engines().items() if started_by == parent}
    expect(ours, "process %d runs no engine" % parent)
    stop(p)
    deadline = time.monotonic() + 10
    while left := ours & engines().keys():
        if time.monotonic() > deadline:
            for pid in left:
                with contextlib.suppress(OSError):  # it ended just now
                    os.kill(pid, signal.SIGTERM)
            raise RuntimeError("still running 10 s after the kill: engine %s" % left)
        time.sleep(0.2)


def stop(p):
    """Kill `p`, and on Linux and macOS what it started, but for engines, which lead
    groups of their own."""
    if p.poll() is not None:
        return
    if os.name == "posix":
        with contextlib.suppress(ProcessLookupError):  # it ended just now
            os.killpg(p.pid, signal.SIGKILL)
    else:
        p.kill()
    p.wait()


def close_window(app):
    """Close the window of the process `app` as a user would. macOS has no way in from
    outside without a permission, so there the app is told to end."""
    if platform.system() == "Linux":
        for _ in range(20):  # the window manager may not know a new one yet
            if subprocess.run(["wmctrl", "-c", "Maleficium"]).returncode == 0:
                return
            time.sleep(0.5)
        raise RuntimeError("no window to close")
    elif platform.system() == "Windows":
        import ctypes
        from ctypes import wintypes

        WM_CLOSE = 0x10
        user32 = ctypes.WinDLL("user32")
        user32.FindWindowW.restype = wintypes.HWND
        user32.FindWindowW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR]
        user32.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
        window = user32.FindWindowW(None, "Maleficium")
        expect(window, "no window to close")
        expect(user32.PostMessageW(window, WM_CLOSE, 0, 0), "the window took no request to close")
    else:
        app.terminate()


def shared_session(name, app, env=None):
    """Agents and the window of the installed app, the command `app`, share one session
    on one new data dir. A step that is late has every process killed, so whatever it
    waits for ends and it fails."""
    dir = tempfile.mkdtemp(prefix="smoke-")
    data, paper = os.path.join(dir, "data"), os.path.join(dir, "paper")
    os.mkdir(paper)
    with open(os.path.join(paper, "main.tex"), "w") as f:
        f.write("\\documentclass{article}\n\\begin{document}\nSmoke.\n\\end{document}\n")
    app = app + ["--data-dir", data]
    output = open(os.path.join(SMOKE_LOGS, "session-%s.log" % name), "w")
    started, late = [], threading.Event()

    def start(cmd, **kw):
        kw.setdefault("stdout", output)
        kw["env"] = kw.get("env") or env
        kw.update(stderr=output, start_new_session=os.name == "posix")
        p = subprocess.Popen(cmd, **kw)
        started.append(p)
        if late.is_set():
            stop(p)
        return p

    def stop_all():
        for p in list(started):
            stop(p)

    def give_up():
        late.set()
        stop_all()

    @contextlib.contextmanager
    def step(n, what, seconds):
        timer = threading.Timer(seconds, give_up)
        timer.start()
        began = time.monotonic()
        try:
            yield
            expect(not late.is_set(), "late")
        except Exception as e:
            why = "not done after %d s" % seconds if late.is_set() else e
            with open(output.name, errors="replace") as f:
                print(f.read()[-3000:])
            fail("%s step %d, %s: %s: %s" % (name, n, what, type(e).__name__, why))
        finally:
            timer.cancel()
        say("%s step %d, %s: ok in %.1f s" % (name, n, what, time.monotonic() - began))

    def connect(env=None):
        mcp = McpClient(app + ["--mcp"], "smoke", env=env, popen=start)
        expect(mcp.server_info["name"] == "maleficium", "serverInfo is %s" % mcp.server_info)
        return mcp

    def session(mcp):
        return tool(mcp, "session", action="info")

    def log(mcp, **asked):
        """The session's log: each entry with what happened, as (kind, what)."""
        entries = tool(mcp, "session", action="log", **asked)["result"]
        return [((e["kind"]["type"], (e["kind"].get("what") or e["kind"]["op"])["type"]), e) for e in entries]

    def sessions():
        """How many sessions the data dir's log has the start of."""
        with contextlib.suppress(FileNotFoundError), open(os.path.join(data, "maleficium-log", "log.jsonl")) as f:
            return sum('"type":"session"' in l and '"type":"started"' in l for l in f)
        return 0

    def open_app():
        """Start the app, and give it and an agent in its session."""
        before = sessions()
        window = start(app)
        while sessions() == before:  # an agent that came before it would start another
            app_lives(window)
            time.sleep(0.2)
        agent = connect()
        expect(session(agent)["reason"] is None, session(agent))
        return window, agent

    def ends(pid):
        """Wait until the app `pid`, which may be no child of this process, is gone."""
        while pid in processes():
            expect(not late.is_set(), "the app still runs")
            time.sleep(0.5)

    def windows(mcp, wanted):
        """Wait until the session of `mcp` has `wanted` windows, and give its info."""
        while True:
            now = session(mcp)
            if sum(c["kind"] == "window" for c in now["clients"]) == wanted:
                return now
            time.sleep(0.5)

    def kept(info):
        """Whether an agent could start no app since Windows keeps it in a job, as a
        CI runner does with all it starts."""
        return platform.system() == "Windows" and "its job keeps it" in (info["reason"] or "")

    def start_by_agent():
        """An agent that finds no app open and starts one, and its session's info. Where
        a job keeps it, the app is started for it."""
        agent = connect()
        info = session(agent)
        if kept(info):
            say("a job keeps the agent's app, so it is started here")
            agent.close()
            before = sessions()
            background = start(app + ["--background"])
            while sessions() == before:
                app_lives(background)
                time.sleep(0.2)
            agent = connect()
            info = session(agent)
        expect(info["reason"] is None and [c["kind"] for c in info["clients"]] == ["agent"], info)
        return agent, info

    def app_lives(window):
        expect(window.poll() is None, "the app ended with code %s" % window.returncode)

    try:
        with step(1, "an agent starts the app, which ends after it", 240):
            agent, info = start_by_agent()
            compile_page(agent, paper)
            agent.close()
            ends(info["pid"])

        with step(2, "the first launch opens the welcome project", 60):
            window, agent = open_app()
            first = {("session", "started"), ("file", "created"), ("session", "projectOpened"), ("session", "viewing")}
            while not first <= {what for what, _ in log(agent)}:
                app_lives(window)
                time.sleep(0.5)
            errors = log(agent, minLevel="error")
            expect(not errors, errors)
            web = os.path.join(data, "webview")
            if platform.system() != "Darwin":
                expect(os.path.isdir(web) and os.listdir(web), "no window storage in %s" % web)

        with step(3, "an agent compiles in the window's session", 60):
            info = session(agent)
            # The AppImage runs the app as a child, in the same process group.
            leader = os.getpgid(info["pid"]) if os.name == "posix" else info["pid"]
            expect(leader == window.pid and os.path.samefile(info["dataDir"], data), info)
            root = compile_page(agent, paper)
            while not any(
                what == ("compile", "finished") and e["actor"] == "agent" and e["rootId"] == root for what, e in log(agent)
            ):
                time.sleep(0.5)

        with step(4, "the app and its projects outlive a killed agent", 30):
            stop(agent.p)
            agent = connect()
            now = session(agent)
            expect(now["pid"] == info["pid"] and root in [p["rootId"] for p in now["projects"]], now)

        with step(5, "a second launch leaves it to the open app", 30):
            code = start(app).wait()
            expect(code == 0, "exit code %s" % code)
            app_lives(window)
            expect(session(agent)["pid"] == info["pid"], session(agent))

        with step(6, "the app outlives its window until the agent leaves", 60):
            app_lives(window)
            close_window(window)
            if platform.system() == "Darwin":  # which told it to end
                code = window.wait()
                expect(code == -signal.SIGTERM, "the app ended with code %s" % code)
            else:
                now = windows(agent, 0)
                expect(now["pid"] == info["pid"], now)
            agent.close()
            if platform.system() != "Darwin":
                code = window.wait()
                expect(code == 0, "the app ended with code %s" % code)

        with step(7, "a launch opens the window of an app that an agent started", 60):
            agent, info = start_by_agent()
            job = start_loop(agent, dir)
            code = start(app).wait()
            expect(code == 0, "exit code %s" % code)
            now = windows(agent, 1)
            expect(now["pid"] == info["pid"], now)
            if platform.system() != "Darwin":
                close_window(None)
                now = windows(agent, 0)
                expect(now["pid"] == info["pid"], now)
            rec = tool(agent, "paper", action="poll", job=job, waitMs=0)
            expect(not rec["outcome"], "the agent's compile ended with the window: %s" % rec)

        with step(8, "an updated app with no window makes way once its jobs end", 90):
            if platform.system() == "Darwin":  # where the window is still open
                os.kill(info["pid"], signal.SIGTERM)
                ends(info["pid"])
                agent.close()
                agent, info = start_by_agent()
                job = start_loop(agent, dir)
            old = app[0] + ".old"  # an agent's --mcp still runs from it
            os.rename(app[0], old)
            shutil.copyfile(old, app[0])
            shutil.copymode(old, app[0])
            time.sleep(7)  # longer than it takes the app to notice
            expect(info["pid"] in processes(), "the app ended under a running compile")
            tool(agent, "paper", action="cancel", job=job)
            ends(info["pid"])
            now = session(agent)
            expect(now["pid"] != info["pid"] and (now["reason"] is None or kept(now)), now)
            info = now
            agent.close()

        if platform.system() == "Linux":  # where a variable takes the display away
            with step(9, "a killed private session takes its engine along", 60):
                ends(info["pid"])
                agent = connect(dict(env or os.environ, DISPLAY="", WAYLAND_DISPLAY=""))
                expect(session(agent)["reason"], session(agent))
                engine_ends_with(agent.p, agent, dir)

        with step(10, "a killed app takes its engine along", 60):
            ends(info["pid"])
            window, agent = open_app()
            engine_ends_with(window, agent, dir)
    finally:
        stop_all()
        output.close()
        events = os.path.join(data, "maleficium-log", "log.jsonl")
        if os.path.isfile(events):
            shutil.copyfile(events, os.path.join(SMOKE_LOGS, "session-%s-events.log" % name))


def no_default_folders():
    """Every run above named a data dir, so the app's own folders must not exist."""
    home = os.path.expanduser("~")
    bases = {
        "Linux": [os.path.join(home, ".local/share"), os.path.join(home, ".cache")],
        "Darwin": [os.path.join(home, "Library/Application Support"), os.path.join(home, "Library/Caches")],
        "Windows": [os.environ.get("APPDATA", ""), os.environ.get("LOCALAPPDATA", "")],
    }[platform.system()]
    made = [p for p in (os.path.join(b, IDENT) for b in bases) if os.path.lexists(p)]
    if made:
        fail("the app's default folders exist: %s" % made)
    say("no default folders ok")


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
    """Run `probes` (a function), then fail on `leaks` or on default folders. A leak is the likely cause of
    a probe failure, so say so; and when the probes pass, still fail on the leak."""
    try:
        probes()
    except SystemExit:
        if leaks:
            say("dependencies: " + leaks)
        raise
    if leaks:
        fail(leaks)
    no_default_folders()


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
    """docker run argv for a clean `image` with the artifacts at /pkg, the logs at /logs and
    APT_MIRROR passed in."""
    argv = ["docker", "run", "--rm", "-e", "APT_MIRROR", "-v", "%s:/pkg:ro" % os.path.abspath(dir)]
    argv += ["-e", "CI_SMOKE_LOGS=/logs", "-v", "%s:/logs" % os.path.abspath(SMOKE_LOGS)]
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


def linux_display():
    """Start an X display and a window manager for the rest of the run: its name."""
    read, write = os.pipe()
    subprocess.Popen(["Xvfb", "-displayfd", str(write), "-screen", "0", "1280x800x24"], pass_fds=[write])
    os.close(write)
    with os.fdopen(read) as f:
        display = ":" + f.readline().strip()
    # matchbox maximizes the window to the whole screen, as a desktop session would
    subprocess.Popen(["matchbox-window-manager", "-use_titlebar", "no", "-display", display])
    return display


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
    for want in ["/usr/bin/maleficium", "/usr/bin/maleficium-engine"]:
        if want not in files:
            fail("package lacks %s" % want)
    if not any(f.endswith("Maleficium.desktop") for f in files):
        fail("package lacks its desktop entry")
    dumps = [f for f in files if f.startswith("/usr/lib/Maleficium/resources/dumps/")]
    if not any(os.path.basename(f).startswith("latex.") and f.endswith(".dump.txt") for f in dumps):
        fail("package lacks the latexml format dumps under /usr/lib/Maleficium/resources/dumps")
    say("install ok (%d dumps resource files)" % len(dumps))
    deb_leaks = linux_deb_dependencies(files)  # before the test tooling below is installed
    run(["apt-get", "install", "-y", "-qq", "xvfb", "matchbox-window-manager", "wmctrl"], stdout=subprocess.DEVNULL, env=apt)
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
    os.environ.pop("WAYLAND_DISPLAY", None)
    os.environ.update(GDK_BACKEND="x11", DISPLAY=linux_display())

    def probes():
        shared_session("deb", ["/usr/bin/maleficium"])
        # A copy, which the session replaces as an update does.
        own = shutil.copy2(img, tempfile.mkdtemp(prefix="appimage-"))
        shared_session("AppImage", [own], env=dict(os.environ, APPIMAGE_EXTRACT_AND_RUN="1"))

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
    for b in ["maleficium-engine"]:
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
    with macos_hidden_tooling() as env:
        probes_then_leaks(deps, lambda: shared_session("app", [os.path.join(bin, main)], env=env))


# DLLs a fresh Windows 10+ has in System32, plus the API sets (api-ms-win-*, which
# includes the UCRT). This is exactly what the two exes import today (the smoke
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
    for b in ["Maleficium.exe", "maleficium-engine.exe"]:
        if not os.path.isfile(os.path.join(dest, b)):
            fail("install lacks %s" % b)
    deps = windows_dependencies(dest)
    # A fresh Windows has none of the runner's toolchains on PATH (vcpkg, MSYS, cargo, ...).
    root = os.environ.get("SystemRoot", r"C:\Windows")
    env = dict(os.environ, PATH=";".join([root + r"\System32", root, root + r"\System32\Wbem"]))
    exe = os.path.join(dest, "Maleficium.exe")
    with windows_hidden_runtime():
        probes_then_leaks(deps, lambda: shared_session("app", [exe], env=env))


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
