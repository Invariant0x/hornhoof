"""Build the files served at hornhoof.org/v2/ into a new directory."""
import gzip
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
from concurrent.futures import ThreadPoolExecutor

source = Path(__file__).resolve().parent
out = Path(sys.argv[1]).resolve()
subprocess.run(["node", "--experimental-strip-types", "prepare-worlds.mjs"], cwd=source, check=True)
out.mkdir()
files = out / "files"
files.mkdir()

stamp = hashlib.sha256()
for item in sorted([*source.glob("*.go"), *source.glob("go.*"), *source.joinpath("licenses").glob("*.txt"), *source.joinpath("internal").rglob("*.go"), *source.joinpath("ui").rglob("*"), *source.joinpath("worlds").rglob("*")]):
    if item.is_file() and not item.name.endswith("_test.go"):
        stamp.update(item.relative_to(source).as_posix().encode() + b"\0" + hashlib.sha256(item.read_bytes()).digest())
revision = stamp.hexdigest()[:16]

def compile_go(package, destination, system, arch, flags):
    env = dict(os.environ, GOOS=system, GOARCH=arch, CGO_ENABLED="0", GO111MODULE="on")
    subprocess.run(["go", "build", "-p=2", "-trimpath", "-buildvcs=false", "-ldflags=-s -w " + flags,
                    "-o", str(destination), "."], cwd=package, env=env, check=True)

def publish(file, extension):
    digest = hashlib.sha256(file.read_bytes()).hexdigest()
    file.rename(files / (digest + extension))
    return digest

def rootfs(arch):
    exe = out / ("server-" + arch)
    compile_go(source, exe, "linux", arch, "-X main.revision=" + revision)
    archive = out / (arch + ".tgz")
    with archive.open("wb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w|") as tar, exe.open("rb") as data:
            license_file = source / "licenses/littlefs.txt"
            notice = tarfile.TarInfo("littlefs-LICENSE.txt")
            notice.size, notice.mode = license_file.stat().st_size, 0o444
            with license_file.open("rb") as terms:
                tar.addfile(notice, terms)
            directory = tarfile.TarInfo("data/")
            directory.type, directory.mode = tarfile.DIRTYPE, 0o555
            tar.addfile(directory)
            disk = tarfile.TarInfo("data/project.disk")
            disk.uid = disk.gid = 65532
            disk.mode = 0o600
            tar.addfile(disk)
            info = tarfile.TarInfo("hornhoof")
            info.size, info.mode = exe.stat().st_size, 0o555
            tar.addfile(info, data)
    exe.unlink()
    return arch, publish(archive, ".tgz")

with ThreadPoolExecutor(max_workers=2) as pool:
    images = dict(pool.map(rootfs, ["arm64", "amd64"]))
    def manager(target):
        system, arch = target.split("-")
        exe = out / target
        flags = "-X main.armDigest=" + images["arm64"] + " -X main.amdDigest=" + images["amd64"]
        compile_go(source / "manager", exe, system, arch, flags)
        return target, publish(exe, ".bin")
    hosts = dict(pool.map(manager, [s + "-" + a for s in ("darwin","linux","windows") for a in ("arm64","amd64")]))

def section(text, start, end):
    return text[text.index(start):text.index(end, text.index(start))].rstrip()

# Reuse the shipped OS provisioning routines; project operations live entirely in the manager.
legacy = (source.parents[1] / "scripts/install.sh").read_text()
win = (source.parents[1] / "scripts/install.ps1").read_text()
banner = (source / "banner.txt").read_text().rstrip()
sh = (source / "install.sh.in").read_text().replace("@BANNER@", banner)
sh = sh.replace("@DOCKER_PINS@", section(legacy, "DOCKER_SCRIPT_URL=", "\n\nLABEL="))
sh = sh.replace("@DOCKER_SETUP@", section(legacy, "as_root() {", "# --- Nodes "))
sh = sh.replace("@COMPOSE_SETUP@", section(legacy, "COMPOSE=()\nfind_compose()", "new_secret() {"))
sh = sh.replace("@DIGESTS@", "\n".join(f"    {target}) digest={digest} ;;" for target,digest in hosts.items() if not target.startswith("windows-")))
(out / "install.sh").write_text(sh)
ps = (source / "install.ps1.in").read_text().replace("@BANNER@", banner)
helpers = section(win, "  function Test-Docker {", "  # Beside the run of install.sh")
helpers = helpers.replace('/v Hornhoof ', '/v HornhoofProjectManager ').replace('powershell -NoExit ', 'powershell ')
ps = ps.replace("@WINDOWS_HELPERS@", helpers)
ps = ps.replace("@WINDOWS_SETUP@", section(win, "  Say 'Checking Docker Desktop.'", '  Say "Getting the Hornhoof installer image'))
ps = ps.replace("@WINDOWS_AMD64@",hosts["windows-amd64"]).replace("@WINDOWS_ARM64@",hosts["windows-arm64"])
(out / "install.ps1").write_text(ps)

frame = (source / "frame.html").read_text()
(out / "index.html").write_text(frame.replace("<!-- CONTENT -->", (source / "install-page.html").read_text()))
(out / "OFL.txt").write_bytes((source / "OFL.txt").read_bytes())
shutil.copytree(source / "fonts", out / "fonts")
shutil.copyfile(source / "ui/favicon.svg", out / "favicon.svg")
