"""Add the pinned tmux runtime used to mirror a project's actual agent terminal."""
import hashlib
import io
import json
from pathlib import Path
import subprocess
import tarfile
from urllib.request import urlopen


def add_terminal_files(tar, arch, scratch):
    manifest = json.loads(Path(__file__).with_name("terminal-packages.json").read_text())
    for name, (url, digest) in manifest[arch].items():
        package = scratch / (arch + "-" + name + ".deb")
        try:
            with urlopen("https://deb.debian.org/debian/" + url, timeout=90) as source:
                data = source.read()
            if hashlib.sha256(data).hexdigest() != digest:
                raise ValueError("Unexpected terminal package: " + name)
            package.write_bytes(data)
            member = next(x for x in subprocess.check_output(["ar", "t", package], text=True).splitlines() if x.startswith("data.tar"))
            archive = subprocess.check_output(["ar", "p", package, member])
            with tarfile.open(fileobj=io.BytesIO(archive)) as contents:
                for entry in contents:
                    path = entry.name.removeprefix("./")
                    if not (entry.isfile() or entry.issym()):
                        continue
                    if name == "libc-bin" and not path.startswith(("usr/lib/locale/C.utf8/", "usr/share/doc/libc-bin/copyright")):
                        continue
                    if not (path.startswith(("lib/", "usr/lib/", "etc/terminfo/", "usr/share/terminfo/")) or
                            path in ("usr/bin/tmux", "bin/dash", "bin/sh", "usr/share/doc/" + name + "/copyright")):
                        continue
                    entry.name = path
                    tar.addfile(entry, contents.extractfile(entry) if entry.isfile() else None)
        finally:
            package.unlink(missing_ok=True)
