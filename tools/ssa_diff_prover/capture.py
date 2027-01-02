"""Tequila render/pack.rs, ahead.rs and created.rs wire formats."""

from collections import Counter
from contextlib import contextmanager
from dataclasses import dataclass
from hashlib import sha256
import mmap
import re
from struct import Struct, unpack_from

STAGES = ("quad-mask-pixel", "vertex", "pixel", "compute", "mesh")
DXIL_STAGES = (0, 1, 0, 5, 13)
ENTRY = Struct("<QBBHIQ24xII")
RECORD = Struct("<IIQ")
MASK = (1 << 64) - 1


@dataclass(frozen=True, order=True)
class Key:
    hash: int
    stage: int
    form: int

    @property
    def name(self):
        return f"{self.hash:016x}.{STAGES[self.stage]}"


class Pack:
    def __init__(self, data):
        self.data = data
        if len(data) < 16 or data[:8] != b"HUSTLER2":
            raise ValueError("expected HUSTLER2 pack")
        count, reserved = unpack_from("<II", data, 8)
        end = 16 + count * ENTRY.size
        if reserved or end > len(data):
            raise ValueError("invalid pack header or truncated index")
        self.index = {}
        last = None
        for at in range(16, end, ENTRY.size):
            h, s, form, pad, length, offset, binds, tail = ENTRY.unpack_from(data, at)
            key = Key(h, s, form)
            start = offset + binds
            if (s >= len(STAGES) or pad or tail or offset < end or not length
                    or start + length > len(data) or (last and key <= last)):
                raise ValueError(f"invalid pack index at {at}")
            self.index[key] = (start, start + length)
            last = key

    def code(self, key):
        if key not in self.index:
            raise ValueError(f"missing {key.name} form {key.form} in pack")
        start, end = self.index[key]
        return self.data[start:end]


@contextmanager
def mapped(path):
    with path.open("rb") as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as data:
        yield Pack(data)


def checksum(data):
    # render/fast.rs Sum::write, including its zero-extended final partial word.
    value = 0x243F6A8885A308D3
    for i in range(0, len(data), 8):
        product = (value ^ int.from_bytes(data[i:i + 8], "little")) * 0x9E3779B97F4A7C15
        value = (product & MASK) ^ (product >> 64)
    return value


def drawn(data):
    if data[:8] != b"HPCDRAW1":
        raise ValueError("expected HPCDRAW1 capture")
    hot = Counter()
    pos = 8
    while pos < len(data):
        if len(data) - pos < RECORD.size:
            raise ValueError("truncated drawn record header")
        size, kind, expected = RECORD.unpack_from(data, pos)
        pos += RECORD.size
        words = data[pos:pos + size]
        pos += size
        if len(words) != size or checksum(words) != expected:
            raise ValueError(f"bad drawn record at {pos - size}")
        if kind == 2:
            if words[:16] != b"\xff" * 16 or size % 16:
                raise ValueError("bad drawn recency list")
            continue
        if kind > 1 or not words or not words[0] or size < 2 + words[0] * 9:
            raise ValueError("invalid pipeline description")
        stages = {0: 1, 1: 0 if kind else 2, 5: 3, 7: 4}
        for i in range(words[0]):
            stage, h = unpack_from("<BQ", words, 1 + 9 * i)
            if stage not in stages:
                raise ValueError("unknown or repeated pipeline stage")
            hot[h, stages.pop(stage)] += 1
        part = 2 + words[0] * 9
        while part < size:
            if part + 8 > size:
                raise ValueError("truncated pipeline subobject")
            part += 8 + unpack_from("<I", words, part + 4)[0]
        if part != size:
            raise ValueError("bad pipeline subobject length")
    return hot


def select(pack, hot, hashes, stages, form, limit):
    """Intersect filters. Never silently discard an explicitly named hash."""
    wanted = set()
    for token in hashes:
        if not re.fullmatch(r"(?:0[xX])?[0-9a-fA-F]{1,16}", token):
            raise ValueError(f"bad hash {token}")
        wanted.add(int(token, 16))
    if not wanted and hot is None:
        raise ValueError("supply --drawn or --hashes")
    if hot is None:
        keys = [k for k in pack.index if k.form == form and k.hash in wanted and k.stage in stages]
    else:
        keys = [Key(h, s, form) for h, s in hot if s in stages and (not wanted or h in wanted)]
        keys.sort(key=lambda k: (-hot[k.hash, k.stage], k))
    missing = wanted - {k.hash for k in keys}
    if missing:
        raise ValueError("no matching shader for " + ", ".join(f"{h:016x}" for h in sorted(missing)))
    if not keys:
        raise ValueError("empty selection")
    if limit is not None and (limit <= 0 or wanted):
        raise ValueError("--limit requires a positive count and a drawn-only selection")
    return keys[:limit]


def root_signature(data):
    """Bounds-check the container before handing it to DXC. RTS0 is optional."""
    if len(data) < 32 or data[:4] != b"DXBC":
        raise ValueError("expected DXBC container")
    length, n = unpack_from("<II", data, 24)
    end = 32 + n * 4
    if length != len(data) or end > length:
        raise ValueError("invalid DXBC length")
    parts = {}
    for offset in sorted(unpack_from("<I", data, i)[0] for i in range(32, end, 4)):
        if offset < end or offset + 8 > length:
            raise ValueError("overlapping or truncated DXBC part")
        tag, size = unpack_from("<4sI", data, offset)
        end = offset + 8 + size
        if end > length or tag in parts:
            raise ValueError("invalid or duplicate DXBC part")
        parts[tag] = (offset + 8, end)
    if b"DXIL" not in parts:
        raise ValueError("missing DXIL program")
    if b"RTS0" in parts:
        start, end = parts[b"RTS0"]
        return data[start:end]
    return None


def identity(data):
    root = root_signature(data)
    return {"sha256": sha256(data).hexdigest(),
            "root_signature_sha256": None if root is None else sha256(root).hexdigest()}
