"""Build the files served at hornhoof.org/v2/ into a new directory."""
import hashlib
import os
from pathlib import Path
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

source = Path(__file__).resolve().parent
out = Path(sys.argv[1]).resolve()
out.mkdir()
files = out / "files"
files.mkdir()

def build(target):
    system, arch = target.split("-")
    exe = files / target
    env = dict(os.environ, GOOS=system, GOARCH=arch, CGO_ENABLED="0", GO111MODULE="off")
    subprocess.run(["go", "build", "-p=2", "-trimpath", "-buildvcs=false", "-ldflags=-s -w", "-o", str(exe), "."],
                   cwd=source, env=env, check=True)
    digest = hashlib.sha256(exe.read_bytes()).hexdigest()
    exe.rename(files / (digest + ".bin"))
    return f"    {target}) digest={digest} ;;"

with ThreadPoolExecutor(max_workers=2) as pool:
    cases = list(pool.map(build, ["darwin-arm64", "darwin-amd64", "linux-arm64", "linux-amd64"]))
script = (source / "install.sh.in").read_text().replace("@DIGESTS@", "\n".join(cases))
(out / "install.sh").write_text(script)
frame = (source / "frame.html").read_text()
(out / "index.html").write_text(frame.replace("<!-- CONTENT -->", (source / "install-page.html").read_text()))
(out / "OFL.txt").write_bytes((source / "OFL.txt").read_bytes())
