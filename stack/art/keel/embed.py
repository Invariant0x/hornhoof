"""Embed the original Cycles JPEGs without the exporter's second lossy encode."""

import json
from pathlib import Path
from struct import pack, unpack_from
import sys


def embed(folder):
    dst = Path(folder) / "keel.glb"
    raw = dst.read_bytes()
    n = unpack_from("<I", raw, 12)[0]
    glb = json.loads(raw[20 : 20 + n])
    blob = bytearray(raw[28 + n :])
    expected = {"keel.jpg", "lid.jpg", "fixtures.jpg", "refit.jpg"}
    expected.update(f"room{idx:02d}.jpg" for idx in range(2, 27))
    for image in glb["images"]:
        uri = image.pop("uri", None)
        if not uri:
            view = glb["bufferViews"][image["bufferView"]]
            if view["byteLength"] < 10000:
                raise ValueError("Unresolved embedded image")
            continue
        if uri not in expected:
            raise ValueError("Unexpected external asset " + uri)
        data = (Path(folder) / uri).read_bytes()
        if not data.startswith(b"\xff\xd8") or len(data) < 10000:
            raise ValueError("Missing bake " + uri)
        if "bufferView" not in image:
            image["bufferView"] = len(glb["bufferViews"])
            glb["bufferViews"].append({})
        view = glb["bufferViews"][image["bufferView"]]
        view.update(buffer=0, byteOffset=len(blob), byteLength=len(data))
        blob.extend(data)
        blob.extend(b"\x00" * (-len(blob) % 4))
    glb["buffers"][0]["byteLength"] = len(blob)
    header = json.dumps(glb, ensure_ascii=False, separators=(",", ":")).encode()
    header += b" " * (-len(header) % 4)
    temp = dst.with_suffix(".tmp")
    with temp.open("wb") as f:
        f.write(pack("<4sIII4s", b"glTF", 2, 28 + len(header) + len(blob), len(header), b"JSON"))
        f.write(header)
        f.write(pack("<I4s", len(blob), b"BIN\x00"))
        f.write(blob)
    temp.replace(dst)


if __name__ == "__main__" and "out" not in globals():
    embed(sys.argv[1])
