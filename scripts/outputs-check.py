"""The packaged outputs, checked from end to end: python scripts/outputs-check.py

Builds the release runtimes (scripts/fill-runtimes.sh; pass --linux to build the Linux
server and player in Docker too, --web for the browser client), then, from the saved Baseplate and a
project file under <target>/outputs-check:

1. builds every output with `placewright-cli build`;
2. lists the DLLs each Windows runtime loads, and fails on any that Windows does not
   ship, the Visual C++ runtime among them;
3. plays the single-player game from its folder, and from one exe with the pack
   attached and a made-up certificate table after it, as signing leaves it, each
   with a bare environment (PATH holding only Windows' own folders);
4. starts the server output's `placewright-server` with no arguments, as a
   double-click does, so it does what its server.toml says (saving in the output's
   own save folder) and says where players join; joins it with the client output, which finds where to join and the game key in
   its join file, and has a client of a second build, whose game has one more place,
   refused with the words for another version;
5. builds the server for many machines and runs it here over loopback: the packaged
   coordinator, and two packaged hosts (`agent`, each its own save folder) given a
   copy of the agents' secret the coordinator made; that build's client joins and is
   placed on a host, and a host given a wrong secret is refused;
6. with --web, opens the browser output's page in headless Chrome and checks it draws
   the start place from its own client pack (scripts/web-check.mjs); then starts the
   server output's own executable again over plain HTTP, has its browser output join
   it, and a browser output of the second build, from another origin, refused with
   the words for another version on its loading screen (the ignored test
   `a_packaged_server_lets_its_own_browser_in_and_refuses_another_builds` in
   crates/server/tests/browser.rs, given PLACEWRIGHT_OUTPUTS).

The start place has id 5, not 0, so the page's `placewright://places/start/view`
alias is what finds it.

Needs the Baseplate (BASEPLATE, or fixtures/places/01-baseplate/Baseplate.rbxlx in the main
checkout's places folder) and Windows. Every program it starts is stopped before it
exits; every file it writes is under <target>/outputs-check.
"""

import os
import shutil
import socket
import struct
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
WORK = TARGET / "outputs-check"
FRAMES = "150"

# DLLs every Windows 10 and 11 install carries in System32. Anything else a runtime
# loads would have to be installed by the player.
WINDOWS_DLLS = {
    "advapi32.dll", "bcrypt.dll", "bcryptprimitives.dll", "comctl32.dll", "comdlg32.dll",
    "crypt32.dll", "d3d11.dll", "d3d12.dll", "d3dcompiler_47.dll", "dwmapi.dll",
    "dxgi.dll", "gdi32.dll", "hid.dll", "imm32.dll", "kernel32.dll", "msvcrt.dll",
    "mmdevapi.dll", "ncrypt.dll", "ntdll.dll", "ole32.dll", "oleaut32.dll", "opengl32.dll",
    "powrprof.dll", "propsys.dll", "secur32.dll", "setupapi.dll", "shell32.dll",
    "shlwapi.dll", "user32.dll", "userenv.dll", "uxtheme.dll", "version.dll",
    "winmm.dll", "ws2_32.dll", "dbghelp.dll", "iphlpapi.dll", "mswsock.dll",
    "ntoskrnl.exe", "rpcrt4.dll", "sechost.dll", "wtsapi32.dll", "cfgmgr32.dll", "combase.dll",
}


def say(text):
    print(f"outputs-check: {text}", flush=True)


def fail(text):
    print(f"outputs-check: FAILED: {text}", file=sys.stderr, flush=True)
    sys.exit(1)


def baseplate():
    given = os.environ.get("BASEPLATE")
    for path in [given, ROOT / "fixtures/places/01-baseplate/Baseplate.rbxlx",
                 ROOT.parent.parent.parent / "fixtures/places/01-baseplate/Baseplate.rbxlx"]:
        if path and Path(path).is_file():
            return Path(path).resolve()
    fail("no Baseplate: set BASEPLATE to its path")


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def bare_env():
    """Only what Windows itself sets: no tool's folder on PATH."""
    windir = os.environ.get("SystemRoot", r"C:\Windows")
    keep = ["SystemRoot", "SystemDrive", "WINDIR", "TEMP", "TMP", "USERPROFILE",
            "APPDATA", "LOCALAPPDATA", "COMPUTERNAME", "USERNAME", "PROCESSOR_ARCHITECTURE",
            "NUMBER_OF_PROCESSORS", "OS", "ComSpec", "PATHEXT"]
    env = {name: os.environ[name] for name in keep if name in os.environ}
    env["PATH"] = f"{windir}\\System32;{windir};{windir}\\System32\\Wbem"
    return env


def imports(path):
    """The DLLs a PE file names: its import and delay-load tables."""
    data = Path(path).read_bytes()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    sections_count = struct.unpack_from("<H", data, pe + 6)[0]
    optional_size = struct.unpack_from("<H", data, pe + 20)[0]
    optional = pe + 24
    magic = struct.unpack_from("<H", data, optional)[0]
    directories = optional + (112 if magic == 0x20B else 96)
    sections = []
    table = optional + optional_size
    for i in range(sections_count):
        at = table + 40 * i
        size, address, raw_size, raw = struct.unpack_from("<IIII", data, at + 8)
        sections.append((address, max(size, raw_size), raw))

    def offset(rva):
        for address, size, raw in sections:
            if address <= rva < address + size:
                return rva - address + raw
        raise ValueError(rva)

    def name(rva):
        at = offset(rva)
        return data[at:data.index(b"\0", at)].decode().lower()

    names = []
    rva = struct.unpack_from("<I", data, directories + 8)[0]
    if rva:
        at = offset(rva)
        while True:
            entry = struct.unpack_from("<IIIII", data, at)
            if entry == (0, 0, 0, 0, 0):
                break
            names.append(name(entry[3]))
            at += 20
    rva = struct.unpack_from("<I", data, directories + 13 * 8)[0]
    if rva:
        at = offset(rva)
        while True:
            entry = struct.unpack_from("<8I", data, at)
            if entry[1] == 0:
                break
            names.append(name(entry[1]) + " (delay-loaded)")
            at += 32
    return names


def add_certificate_table(exe):
    """Appends a made-up certificate table and points the security directory at it,
    as signing does: on an 8-byte boundary after everything in the file."""
    data = bytearray(Path(exe).read_bytes())
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    optional = pe + 24
    magic = struct.unpack_from("<H", data, optional)[0]
    security = optional + (112 if magic == 0x20B else 96) + 4 * 8
    while len(data) % 8:
        data.append(0)
    at = len(data)
    table = bytearray(2048)
    struct.pack_into("<IHH", table, 0, len(table), 0x0200, 0x0002)
    data += table
    struct.pack_into("<II", data, security, at, len(table))
    Path(exe).write_bytes(bytes(data))


def run(args, **kw):
    return subprocess.run([str(a) for a in args], capture_output=True, text=True, **kw)


def play(exe, save, env, more=()):
    done = run([exe, "--hidden", "--frames", FRAMES, "--save", save, *more], env=env,
               timeout=300)
    return done


def project_file(folder, place, port, extra_place=None, hosting=None):
    folder.mkdir(parents=True, exist_ok=True)
    text = (
        '[game]\nname = "Packed Baseplate"\n\n'
        f'[[places]]\nid = 5\nfile = "{place.as_posix()}"\nstart = true\n'
    )
    if extra_place:
        text += f'\n[[places]]\nid = 6\nfile = "{extra_place.as_posix()}"\n'
    text += (
        "\n[outputs]\nstandalone = true\nclient = true\nserver = true\n"
        f"browser = {'true' if '--web' in sys.argv else 'false'}\n"
        f'coordinator = "https://127.0.0.1:{port}"\n'
    )
    if hosting:
        text += f'hosting = "{hosting}"\n'
    # Every build is of one game, so they keep one key.
    text = text.replace("[game]\n", f'[game]\nkey = "{(WORK / "game-key").as_posix()}"\n', 1)
    path = folder / "placewright.toml"
    path.write_text(text)
    return path


def build(placewright, project, out, runtimes):
    done = run([placewright, "build", project, "--out", out, "--runtimes", runtimes])
    if done.returncode != 0:
        fail(f"build failed:\n{done.stdout}{done.stderr}")
    print(done.stdout, end="")
    return done.stdout


class Started:
    """A program started with its output read on threads, so neither pipe fills."""

    def __init__(self, name, args, env):
        self.name = name
        self.process = subprocess.Popen([str(a) for a in args], stdin=subprocess.PIPE,
                                        stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                        text=True, env=env)
        self.out = []
        self.err = []
        self.lock = threading.Lock()
        for stream, lines in [(self.process.stdout, self.out), (self.process.stderr, self.err)]:
            threading.Thread(target=self._read, args=(stream, lines), daemon=True).start()

    def _read(self, stream, lines):
        for line in stream:
            with self.lock:
                lines.append(line.rstrip("\n"))

    def log(self):
        with self.lock:
            return "\n".join(self.out + self.err)

    def wait_for(self, words, seconds=120):
        """The first line holding `words`, waiting for it; fails if the program ends
        or the time runs out first."""
        end = time.time() + seconds
        while time.time() < end:
            with self.lock:
                for line in self.out + self.err:
                    if words in line:
                        return line
            if self.process.poll() is not None:
                time.sleep(0.5)
                with self.lock:
                    found = [l for l in self.out + self.err if words in l]
                if found:
                    return found[0]
                fail(f"{self.name} ended before `{words}`:\n{self.log()}")
            time.sleep(0.1)
        fail(f"{self.name} did not say `{words}` in {seconds} s:\n{self.log()}")

    def stop(self):
        try:
            self.process.stdin.write("stop\n")
            self.process.stdin.close()
        except OSError:
            pass
        try:
            self.process.wait(timeout=30)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()


def many_machines(placewright, place, runtimes, env):
    """The server for many machines, run here: its coordinator, two hosts and a host
    with a wrong secret, and its client joining."""
    port = free_port()
    many = WORK / "many"
    build(placewright, project_file(WORK / "project-many", place, port, hosting="agents"),
          many, runtimes)
    coordinator_folder = many / "server" / "coordinator"
    host_folder = many / "server" / "host"
    if (host_folder / "game-key" / "game-key.pem").exists():
        fail("the host's folder holds the game key's private half")
    if (host_folder / "agent-secret").exists() or (coordinator_folder / "agent-secret").exists():
        fail("the build made an agents' secret; the coordinator makes it")
    tar = Path(os.environ.get("SystemRoot", r"C:\Windows")) / "System32" / "tar.exe"
    listing = run([tar, "-tf", many / "Packed-Baseplate-host.zip"]).stdout
    if "game-key.pem" in listing or "game-key.pub" not in listing:
        fail(f"the host's zip should hold the game key's public half alone:\n{listing}")

    started = []
    try:
        coordinator = Started("the coordinator", [
            coordinator_folder / "placewright-server.exe", "coordinator",
            "--save", WORK / "save-coordinator"], env)
        started.append(coordinator)
        line = coordinator.wait_for("coordinator http")
        say(f"the many-machines coordinator serves: {line}")
        secret = WORK / "save-coordinator" / "agent-secret"
        if not secret.is_file():
            fail(f"the coordinator made no agents' secret in its save folder:\n{coordinator.log()}")
        # The developer copies the secret into the host's folder, beside its config.
        shutil.copyfile(secret, host_folder / "agent-secret")
        hosts = []
        for n in (1, 2):
            host = Started(f"host {n}", [host_folder / "placewright-server.exe", "agent",
                                         "--save", WORK / f"save-host-{n}"], env)
            started.append(host)
            hosts.append(host)
            say(f"host {n}: {host.wait_for('joined the coordinator as agent')}")

        wrong = WORK / "wrong-secret"
        wrong.write_text("ab" * 32 + "\n")
        done = run([host_folder / "placewright-server.exe", "agent", "--agent-secret", wrong,
                    "--save", WORK / "save-host-wrong"], env=env, timeout=120)
        refusal = "does not hold this coordinator's agents' secret"
        if done.returncode == 0 or refusal not in done.stderr:
            fail(f"a host with a wrong secret was not refused:\n{done.stderr}")
        say("a host with a wrong secret was refused: "
            + [l for l in done.stderr.splitlines() if refusal in l][0])

        client = many / "client" / "Packed-Baseplate.exe"
        done = play(client, WORK / "save-client-many", env)
        if done.returncode != 0:
            fail(f"the many-machines client did not join:\n{done.stderr}")
        ticket = coordinator.wait_for("given a ticket to game server", seconds=10)
        placed = [h.name for h in hosts if any("started game server" in l for l in h.log().splitlines())]
        if not placed:
            fail("no host started a game server for the client:\n"
                 + "\n".join(h.log() for h in hosts))
        say(f"the client joined the coordinator and was placed on {placed[0]}: {ticket}")
    finally:
        for program in reversed(started):
            program.stop()
        (host_folder / "agent-secret").unlink(missing_ok=True)


def main():
    if os.name != "nt":
        fail("this check runs on Windows")
    fill = ["bash", "scripts/fill-runtimes.sh"] + [a for a in sys.argv[1:] if a in ("--linux", "--web")]
    if subprocess.run(fill, cwd=ROOT).returncode != 0:
        fail("the runtimes did not build")
    runtimes = TARGET / "release" / "runtimes"
    placewright = TARGET / "release" / "placewright-cli.exe"
    shutil.rmtree(WORK, ignore_errors=True)
    WORK.mkdir(parents=True)
    place = baseplate()
    port = free_port()

    # 1. Every output, twice: the Baseplate, and the Baseplate with one more place.
    extra = WORK / "Extra.rbxlx"
    extra.write_text('<roblox version="4"><Item class="Workspace" referent="W">'
                     '<Properties><string name="Name">Workspace</string></Properties>'
                     '</Item></roblox>\n')
    first = WORK / "first"
    second = WORK / "second"
    build(placewright, project_file(WORK / "project-first", place, port), first, runtimes)
    build(placewright, project_file(WORK / "project-second", place, port, extra), second, runtimes)

    # 2. What each Windows runtime loads.
    for exe in [runtimes / "windows-x86_64" / "placewright-player.exe",
                runtimes / "windows-x86_64" / "placewright-server.exe",
                runtimes / "windows-x86_64" / "placewright-dev-player.exe"]:
        names = imports(exe)
        say(f"{exe.name} loads: {', '.join(sorted(names))}")
        foreign = [n for n in names if n.split(" ")[0] not in WINDOWS_DLLS
                   and not n.startswith("api-ms-win-core") and not n.startswith("api-ms-win-shcore")]
        if foreign:
            fail(f"{exe.name} loads DLLs Windows does not ship: {foreign}")
    say("each runtime loads only what Windows ships; the C runtime is linked in")

    env = bare_env()
    # 3. The single-player game: beside, then attached with a signature after it.
    game = first / "single-player" / "windows" / "Packed-Baseplate.exe"
    done = play(game, WORK / "save-single", env)
    if done.returncode != 0:
        fail(f"the single-player game did not play:\n{done.stderr}")
    say("the single-player game played from its folder")
    attached = WORK / "attached"
    attached_project = (WORK / "project-first" / "placewright.toml")
    text = attached_project.read_text().replace("standalone = true", "standalone = true\nattach = true")
    attached_project = WORK / "project-attached" / "placewright.toml"
    attached_project.parent.mkdir()
    attached_project.write_text(text)
    build(placewright, attached_project, attached, runtimes)
    exe = attached / "single-player" / "windows" / "Packed-Baseplate.exe"
    add_certificate_table(exe)
    done = play(exe, WORK / "save-attached", env)
    if done.returncode != 0:
        fail(f"the attached game with a certificate table did not play:\n{done.stderr}")
    say("the single-player game played with its pack attached and a certificate table after it")

    # The server's zip, as a Linux host unpacks it: the program keeps its mode.
    tar = Path(os.environ.get("SystemRoot", r"C:\Windows")) / "System32" / "tar.exe"
    listing = run([tar, "-tvf", first / "Packed-Baseplate-server.zip"]).stdout
    say("the server's zip holds:\n" + listing.rstrip())
    linux = [l for l in listing.splitlines() if l.rstrip().endswith("/placewright-server-linux")]
    if linux and not linux[0].startswith("-rwxr-xr-x"):
        fail(f"the Linux server in the zip is not runnable: {linux[0]}")
    # The players' zips: the Linux program, if there is a runtime for it, keeps its mode.
    linux_player = (runtimes / "linux-x86_64" / "placewright-player").is_file()
    if (first / "Packed-Baseplate-single-player-linux.zip").is_file() != linux_player:
        fail("the single-player game has a zip for Linux only if there is a runtime for it")
    zips = ["Packed-Baseplate-single-player-windows.zip", "Packed-Baseplate-client.zip"]
    if linux_player:
        zips.append("Packed-Baseplate-single-player-linux.zip")
    for zip_name in zips:
        listing = run([tar, "-tvf", first / zip_name]).stdout
        if not listing.strip():
            fail(f"{zip_name} is empty")
        linux = [l for l in listing.splitlines() if l.rstrip().endswith("/Packed-Baseplate-linux")]
        if bool(linux) != (linux_player and "windows" not in zip_name):
            fail(f"{zip_name} should hold the Linux player only if there is a runtime:\n{listing}")
        if linux and not linux[0].startswith("-rwxr-xr-x"):
            fail(f"the Linux player in {zip_name} is not runnable: {linux[0]}")

    # 4. The server output, and the client outputs of both builds.
    server_exe = first / "server" / "placewright-server.exe"
    # No arguments, as a double-click starts it: server.toml says the rest.
    server = subprocess.Popen([str(server_exe)], cwd=first / "server",
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, text=True, env=env)
    try:
        line = server.stdout.readline().strip()
        if not line.startswith("coordinator "):
            fail(f"the server output did not start: {line}\n{server.stderr.read()}")
        say(f"the server output serves: {line}")
        client = first / "client" / "Packed-Baseplate.exe"
        done = play(client, WORK / "save-client", env)
        if done.returncode != 0:
            fail(f"the client output did not join:\n{done.stderr}")
        say("the client output joined the server output from its join file")
        other = second / "client" / "Packed-Baseplate.exe"
        done = play(other, WORK / "save-other", env)
        if done.returncode == 0 or "different version" not in done.stderr:
            fail(f"a client of another build was not refused:\n{done.stderr}")
        refusal = [l for l in done.stderr.splitlines() if "different version" in l][0]
        say(f"a client of the second build was refused: {refusal}")
    finally:
        try:
            server.stdin.write("stop\n")
            server.stdin.close()
        except OSError:
            pass
        try:
            server.wait(timeout=30)
        except subprocess.TimeoutExpired:
            server.kill()
            server.wait()
    log = server.stderr.read()
    if "given a ticket" not in log:
        fail(f"the server output gave no ticket:\n{log}")
    if "Close this window or press Ctrl+C to stop" not in log:
        fail(f"the server output, started with no arguments, did not say how to stop it:\n{log}")
    say("the server output, started with no arguments, said:\n" + "\n".join(
        l for l in log.splitlines() if l.startswith("  ")))

    # 5. The server for many machines, on this machine over loopback.
    many_machines(placewright, place, runtimes, env)

    # 6. The browser output draws its start place from its own pack.
    if "--web" in sys.argv:
        chrome = os.environ.get("CHROME", r"C:\Program Files\Google\Chrome\Application\chrome.exe")
        web = first / "server" / "web"
        done = run(["node", ROOT / "scripts" / "web-check.mjs", web, WORK / "web-check", chrome,
                    web / "pack"], timeout=300)
        print(done.stdout, done.stderr, end="")
        if done.returncode != 0:
            fail("the browser output did not draw its pack")
        say("the browser output drew the start place from its client pack")
        env_test = dict(os.environ, PLACEWRIGHT_OUTPUTS=str(WORK))
        done = subprocess.run(
            ["cargo", "nextest", "run", "-p", "placewright-server", "--test", "browser",
             "--run-ignored", "only", "--no-capture", "-E",
             "test(a_packaged_server_lets_its_own_browser_in_and_refuses_another_builds)"],
            cwd=ROOT, env=env_test, capture_output=True, text=True, timeout=900)
        shown = [l for l in done.stderr.splitlines() if "second build's page showed" in l]
        if done.returncode != 0:
            print(done.stdout[-4000:], done.stderr[-8000:])
            fail("the browser output did not join the server output, or another build was let in")
        say("the browser output joined the server output")
        say(f"a browser output of the second build was refused: {shown[0] if shown else ''}")
    say("passed")


if __name__ == "__main__":
    main()
