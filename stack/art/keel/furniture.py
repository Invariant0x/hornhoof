"""Movable furnishing tags and manifest export for Keel recipe globals.

Loaded by build.py via recipe("furniture.py") after groups is declared.
Alpha 255 marks static geometry; codes 1..63 mark movable Cabin/RoomXX items.
"""

from contextlib import contextmanager
import json
import math
import pathlib

_FURNISHING_STATIC = 255
_FURNISHING_MIN_CODE = 1
_FURNISHING_MAX_CODE = 63

_furnishings: list[dict] = []
_furnishing_codes: set[int] = set()
_furnishing_keys: set[str] = set()
_furnishing_seats: set[str] = set()
_furnishing_active = False


def _is_furnishing_group(name: str) -> bool:
    return name == "Cabin" or (
        len(name) == 6 and name.startswith("Room") and name[4:].isascii() and name[4:].isdigit()
    )


def _clean_float(value: float) -> float:
    return 0.0 if value == 0.0 else value


def _validate_pivot(pivot: tuple[float, float], key: str) -> list[float]:
    if isinstance(pivot, (str, bytes)):
        raise ValueError(f"Furnishing {key!r}: pivot must be a 2D coordinate pair")
    try:
        coords = tuple(pivot)
    except TypeError as exc:
        raise ValueError(f"Furnishing {key!r}: pivot must be a 2D coordinate pair") from exc
    if len(coords) != 2 or any(isinstance(v, bool) for v in coords):
        raise ValueError(f"Furnishing {key!r}: pivot must have two finite numbers")
    try:
        px, py = float(coords[0]), float(coords[1])
    except (TypeError, ValueError) as exc:
        raise ValueError(f"Furnishing {key!r}: pivot must have two finite numbers") from exc
    if not (math.isfinite(px) and math.isfinite(py)):
        raise ValueError(f"Furnishing {key!r}: pivot coordinates must be finite")
    return [_clean_float(px), _clean_float(py)]


def _validate_seats(seats: tuple[str, ...], key: str) -> list[str]:
    if isinstance(seats, (str, bytes)):
        raise ValueError(f"Furnishing {key!r}: seats must be a sequence of seat IDs")
    try:
        seat_list = list(seats)
    except TypeError as exc:
        raise ValueError(f"Furnishing {key!r}: seats must be a sequence of seat IDs") from exc
    seen: set[str] = set()
    for seat in seat_list:
        if not isinstance(seat, str) or not seat.strip():
            raise ValueError(f"Furnishing {key!r}: seat IDs must be non-empty strings")
        if seat in seen or seat in _furnishing_seats:
            raise ValueError(f"Furnishing {key!r}: duplicate seat ID {seat!r}")
        seen.add(seat)
    return seat_list


@contextmanager
def furnishing(code: int, key: str, pivot: tuple[float, float], seats: tuple[str, ...] = ()):
    global _furnishing_active
    if _furnishing_active:
        raise ValueError("Nested furnishing() contexts are not supported")
    if isinstance(code, bool) or not isinstance(code, int) or not (
        _FURNISHING_MIN_CODE <= code <= _FURNISHING_MAX_CODE
    ):
        raise ValueError(f"Furnishing code must be an integer in 1..63, got {code!r}")
    code = int(code)
    if code in _furnishing_codes:
        raise ValueError(f"Duplicate furnishing code {code}")
    if not isinstance(key, str) or not key.strip():
        raise ValueError(f"Furnishing key must be a non-empty string, got {key!r}")
    if key in _furnishing_keys:
        raise ValueError(f"Duplicate furnishing key {key!r}")

    pivot_xy = _validate_pivot(pivot, key)
    seat_list = _validate_seats(seats, key)
    starts = {name: len(group.verts) for name, group in groups.items() if _is_furnishing_group(name)}

    _furnishing_active = True
    try:
        yield
    finally:
        _furnishing_active = False

    ranges: list[tuple[str, object, int, int]] = []
    for name, group in groups.items():
        if not _is_furnishing_group(name):
            continue
        start = starts.get(name, 0)
        end = len(group.verts)
        if end < start:
            raise ValueError(f"Furnishing {key!r}: vertex count shrank in {name}")
        if end > start:
            if len(group.tags) != end:
                raise ValueError(f"Furnishing {key!r}: tags/verts length mismatch in {name}")
            ranges.append((name, group, start, end))

    if not ranges:
        raise ValueError(f"Furnishing {key!r} (code {code}) produced no Cabin/RoomXX vertices")

    found_room = None
    found_gate = None
    xmin = ymin = math.inf
    xmax = ymax = -math.inf

    for name, group, start, end in ranges:
        for i in range(start, end):
            owner, tag_gate, material, alpha = group.tags[i]
            if alpha != _FURNISHING_STATIC:
                raise ValueError(
                    f"Furnishing {key!r}: vertex {i} in {name} already has alpha {alpha}"
                )
            owner_id = int(owner)
            gate_id = int(tag_gate)
            if owner_id <= 0:
                raise ValueError(f"Furnishing {key!r}: invalid owner {owner_id} in {name}")
            if found_room is None:
                found_room = owner_id
            elif owner_id != found_room:
                raise ValueError(
                    f"Furnishing {key!r}: mixed owners {found_room} and {owner_id}"
                )
            if found_gate is None:
                found_gate = gate_id
            elif gate_id != found_gate:
                raise ValueError(
                    f"Furnishing {key!r}: mixed gates {found_gate} and {gate_id}"
                )
            v = group.verts[i]
            x, y = float(v[0]), float(v[1])
            if not (math.isfinite(x) and math.isfinite(y)):
                raise ValueError(f"Furnishing {key!r}: non-finite vertex XY in {name}")
            if len(v) > 2 and not math.isfinite(float(v[2])):
                raise ValueError(f"Furnishing {key!r}: non-finite vertex Z in {name}")
            if x < xmin:
                xmin = x
            if y < ymin:
                ymin = y
            if x > xmax:
                xmax = x
            if y > ymax:
                ymax = y

    bounds = [_clean_float(xmin), _clean_float(ymin), _clean_float(xmax), _clean_float(ymax)]
    if not all(math.isfinite(value) for value in bounds):
        raise ValueError(f"Furnishing {key!r}: bounds are not finite")

    for _, group, start, end in ranges:
        for i in range(start, end):
            owner, tag_gate, material, _ = group.tags[i]
            group.tags[i] = (owner, tag_gate, material, code)

    _furnishing_codes.add(code)
    _furnishing_keys.add(key)
    _furnishing_seats.update(seat_list)
    _furnishings.append(
        {
            "code": code,
            "key": key,
            "room": found_room,
            "gate": found_gate,
            "pivot": pivot_xy,
            "bounds": bounds,
            "seats": seat_list,
        }
    )


def write_furnishings(out):
    folder = pathlib.Path(out)
    folder.mkdir(parents=True, exist_ok=True)
    entries = sorted(_furnishings, key=lambda item: item["code"])
    path = folder / "furniture.json"
    path.write_text(
        json.dumps({"entries":entries}, indent=2, ensure_ascii=False, allow_nan=False) + "\n",
        encoding="utf-8",
    )
    return path
