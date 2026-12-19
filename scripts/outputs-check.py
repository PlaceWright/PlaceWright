"""The packaged outputs, checked from end to end: python scripts/outputs-check.py

Builds the release runtimes (scripts/fill-runtimes.sh; pass --linux to build the Linux
server in WSL too, --web for the browser client), then, from the saved Baseplate and a
project file under <target>/outputs-check:

1. builds every output with `placewright build`;
2. lists the DLLs each Windows runtime loads, and fails on any that Windows does not
   ship, the Visual C++ runtime among them;
3. plays the single-player game from its folder, and from one exe with the pack
   attached and a made-up certificate table after it, as signing leaves it, each
   with a bare environment (PATH holding only Windows' own folders);
4. starts the server output with `placewright-server run` and nothing but --save,
   joins it with the client output, which finds where to join and the game key in
   its join file, and has a client of a second build, whose game has one more place,
   refused with the words for another version;
5. with --web, opens the browser output's page in headless Chrome and checks it draws
   the start place from its own client pack (scripts/web-check.mjs); then starts the
   server output's own executable again over plain HTTP, has its browser output join
   it, and a browser output of the second build, from another origin, refused with
   the words for another version on its loading screen (the ignored test
   `a_packaged_server_lets_its_own_browser_in_and_refuses_another_builds` in
   crates/server/tests/browser.rs, given PLACEWRIGHT_OUTPUTS).

The start place has id 5, not 0, so the page's `placewright://places/start/view`
alias is what finds it.

Needs the Baseplate (BASEPLATE, or places/01-baseplate/Baseplate.rbxl in the main
checkout's places folder) and Windows. Every program it starts is stopped before it
exits; every file it writes is under <target>/outputs-check.
"""

import os
import shutil
import socket
import struct
import subprocess
import sys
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
    "ncrypt.dll", "ntdll.dll", "ole32.dll", "oleaut32.dll", "opengl32.dll",
    "powrprof.dll", "propsys.dll", "secur32.dll", "setupapi.dll", "shell32.dll",
    "shlwapi.dll", "user32.dll", "userenv.dll", "uxtheme.dll", "version.dll",
    "winmm.dll", "ws2_32.dll", "dbghelp.dll", "iphlpapi.dll", "mswsock.dll",
    "ntoskrnl.exe", "rpcrt4.dll", "sechost.dll", "wtsapi32.dll", "cfgmgr32.dll",
}


def say(text):
    print(f"outputs-check: {text}", flush=True)


def fail(text):
    print(f"outputs-check: FAILED: {text}", file=sys.stderr, flush=True)
    sys.exit(1)


def baseplate():
    given = os.environ.get("BASEPLATE")
    for path in [given, ROOT / "places/01-baseplate/Baseplate.rbxl",
                 ROOT.parent.parent.parent / "places/01-baseplate/Baseplate.rbxl"]:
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


def project_file(folder, place, port, extra_place=None):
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
        # Both builds are of one game, so they keep one key.
        f'\n'
    )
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


def main():
    if os.name != "nt":
        fail("this check runs on Windows")
    fill = ["bash", "scripts/fill-runtimes.sh"] + [a for a in sys.argv[1:] if a in ("--linux", "--web")]
    if subprocess.run(fill, cwd=ROOT).returncode != 0:
        fail("the runtimes did not build")
    runtimes = TARGET / "release" / "runtimes"
    placewright = TARGET / "release" / "placewright.exe"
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
                runtimes / "windows-x86_64" / "placewright-server.exe"]:
        names = imports(exe)
        say(f"{exe.name} loads: {', '.join(sorted(names))}")
        foreign = [n for n in names if n.split(" ")[0] not in WINDOWS_DLLS
                   and not n.startswith("api-ms-win-core") and not n.startswith("api-ms-win-shcore")]
        if foreign:
            fail(f"{exe.name} loads DLLs Windows does not ship: {foreign}")
    say("each runtime loads only what Windows ships; the C runtime is linked in")

    env = bare_env()
    # 3. The single-player game: beside, then attached with a signature after it.
    game = first / "Packed Baseplate" / "Packed Baseplate.exe"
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
    exe = attached / "Packed Baseplate" / "Packed Baseplate.exe"
    add_certificate_table(exe)
    done = play(exe, WORK / "save-attached", env)
    if done.returncode != 0:
        fail(f"the attached game with a certificate table did not play:\n{done.stderr}")
    say("the single-player game played with its pack attached and a certificate table after it")

    # The server's zip, as a Linux host unpacks it: the program keeps its mode.
    tar = Path(os.environ.get("SystemRoot", r"C:\Windows")) / "System32" / "tar.exe"
    listing = run([tar, "-tvf", first / "Packed Baseplate server.zip"]).stdout
    say("the server's zip holds:\n" + listing.rstrip())
    linux = [l for l in listing.splitlines() if l.rstrip().endswith("/placewright-server")]
    if linux and not linux[0].startswith("-rwxr-xr-x"):
        fail(f"the Linux server in the zip is not runnable: {linux[0]}")
    if not run([tar, "-tf", first / "Packed Baseplate client.zip"]).stdout.strip():
        fail("the client's zip is empty")

    # 4. The server output, and the client outputs of both builds.
    server_exe = first / "server" / "placewright-server.exe"
    server = subprocess.Popen([str(server_exe), "run", "--save", str(WORK / "save-server")],
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, text=True, env=env)
    try:
        line = server.stdout.readline().strip()
        if not line.startswith("coordinator "):
            fail(f"the server output did not start: {line}\n{server.stderr.read()}")
        say(f"the server output serves: {line}")
        client = first / "client" / "Packed Baseplate.exe"
        done = play(client, WORK / "save-client", env)
        if done.returncode != 0:
            fail(f"the client output did not join:\n{done.stderr}")
        say("the client output joined the server output from its join file")
        other = second / "client" / "Packed Baseplate.exe"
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

    # 5. The browser output draws its start place from its own pack.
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
