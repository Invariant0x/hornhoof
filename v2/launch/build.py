"""Build the files served at hornhoof.org/v2/ into a new directory."""
import re
import gzip
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
from concurrent.futures import ThreadPoolExecutor

from workspace.terminal_files import add_terminal_files

source = Path(__file__).resolve().parent
out = Path(sys.argv[1]).resolve()
subprocess.run(["node", "--import", "tsx", "prepare-worlds.mjs"], cwd=source, check=True)
out.mkdir()
files = out / "files"
files.mkdir()

def compile_go(package, destination, system, arch):
    env = dict(os.environ, GOOS=system, GOARCH=arch, CGO_ENABLED="0", GO111MODULE="on")
    subprocess.run(["go", "build", "-p=2", "-trimpath", "-buildvcs=false", "-ldflags=-s -w",
                    "-o", str(destination), "."], cwd=package, env=env, check=True)

def publish(file, extension):
    digest = hashlib.sha256(file.read_bytes()).hexdigest()
    file.rename(files / (digest + extension))
    return digest

def export(image, arch, target):
    subprocess.run(["go", "run", "github.com/google/go-containerregistry/cmd/crane@v0.22.1",
                    "export", "--platform", "linux/" + arch, image, str(target)], check=True)

def add_link_client(tar, arch):
    reference = re.search(r"COPY --from=(fatedier/frpc:[^ ]+@sha256:[a-f0-9]{64}) ", (source.parents[1] / "Dockerfile").read_text())[1]
    archive = out / ("frpc-" + arch + ".tar")
    export(reference, arch, archive)
    with tarfile.open(archive) as image:
        entry = image.getmember("usr/bin/frpc")
        data = image.extractfile(entry)
        entry.name, entry.mode = "usr/local/bin/frpc", 0o555
        tar.addfile(entry, data)
    archive.unlink()

def rootfs(arch):
    exe = out / ("server-" + arch)
    compile_go(source, exe, "linux", arch)
    # The base supplies TLS roots and the shared libraries of official Linux clients.
    base = out / ("base-" + arch + ".tar")
    image = "gcr.io/distroless/cc-debian12@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f"
    export(image, arch, base)
    archive = out / (arch + ".tgz")
    with archive.open("wb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w|") as tar, exe.open("rb") as data:
            with tarfile.open(base) as support:
                for entry in sorted(support, key=lambda e: (e.islnk(), e.name)):
                    tar.addfile(entry, support.extractfile(entry) if entry.isfile() else None)
            add_link_client(tar, arch)
            add_terminal_files(tar, arch, out)
            for license_file in sorted((source / "licenses").glob("*.txt")):
                notice = tarfile.TarInfo(license_file.stem + "-LICENSE.txt")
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
    base.unlink()
    return arch, publish(archive, ".tgz")

with ThreadPoolExecutor(max_workers=2) as pool:
    images = dict(pool.map(rootfs, ["arm64", "amd64"]))
    def manager(target):
        system, arch = target.split("-")
        exe = out / target
        compile_go(source / "manager", exe, system, arch)
        return target, publish(exe, ".bin")
    hosts = dict(pool.map(manager, [s + "-" + a for s in ("darwin","linux","windows") for a in ("arm64","amd64")]))

def section(text, start, end):
    return text[text.index(start):text.index(end, text.index(start))].rstrip()

# Reuse the shipped OS provisioning routines; project operations live entirely in the manager.
legacy = (source.parents[1] / "scripts/install.sh").read_text()
win = (source.parents[1] / "scripts/install.ps1").read_text()
banner = (source / "banner.txt").read_text().rstrip()
sh = (source / "install.sh.in").read_text().replace("@BANNER@", banner)
image_pins = images["arm64"] + " " + images["amd64"]
sh = sh.replace("@IMAGE_PINS@", image_pins)
sh = sh.replace("@DOCKER_PINS@", section(legacy, "DOCKER_SCRIPT_URL=", "\n\nLABEL="))
sh = sh.replace("@DOCKER_SETUP@", section(legacy, "as_root() {", "# --- Nodes "))
sh = sh.replace("@COMPOSE_SETUP@", section(legacy, "COMPOSE=()\nfind_compose()", "new_secret() {"))
sh = sh.replace("@DIGESTS@", "\n".join(f"    {target}) digest={digest} ;;" for target,digest in hosts.items() if not target.startswith("windows-")))
(out / "install.sh").write_text(sh)
ps = (source / "install.ps1.in").read_text().replace("@BANNER@", banner)
helpers = section(win, "  function Test-Docker {", "  # Beside the run of install.sh")
helpers = helpers.replace('/v Hornhoof ', '/v HornhoofProjectManager ').replace('powershell -NoExit ', 'powershell ')
ps = ps.replace("@IMAGE_PINS@", image_pins)
ps = ps.replace("@WINDOWS_HELPERS@", helpers)
ps = ps.replace("@WINDOWS_SETUP@", section(win, "  Say 'Checking Docker Desktop.'", '  Say "Getting the Hornhoof installer image'))
ps = ps.replace("@WINDOWS_AMD64@",hosts["windows-amd64"]).replace("@WINDOWS_ARM64@",hosts["windows-arm64"])
(out / "install.ps1").write_text(ps)

frame = (source / "frame.html").read_text()
(out / "index.html").write_text(frame.replace("<!-- CONTENT -->", (source / "install-page.html").read_text()))
(out / "OFL.txt").write_bytes((source / "OFL.txt").read_bytes())
shutil.copytree(source / "fonts", out / "fonts")
shutil.copyfile(source / "ui/favicon.svg", out / "favicon.svg")
