#!/usr/bin/env python3
"""schem.py — stdlib-only schematic inspector, material list & .litematic converter.

Supports Litematica .litematic (v1-v7, including SubVersion 1 bit entries that
straddle u64 boundaries and negative region sizes), Sponge .schem (v1-v3),
vanilla structure .nbt, and legacy MCEdit .schematic (1.12 ID/data table).

Canonical `schem.report.v1` JSON is byte-for-byte identical to `schem-core` /
`schem-cli` in `rust/` (sorted keys, compact separators, UTF-8, integer counts).

Material logic is adapted from the MIT-licensed Horizonmatica / Litematica
Horizon port (`keksi2k` and contributors); see `rust/schem-core/NOTICE`.
Litematica design credit: masa (maruohon) & Sakura-Ryoko.
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import os
import shutil
import struct
import subprocess
import sys
import zlib
from collections import Counter
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Iterable, Iterator, Mapping, Sequence

TOOLS_DIR = Path(__file__).resolve().parent
REPO_ROOT = TOOLS_DIR.parent
LEGACY_TABLE_PATH = TOOLS_DIR / "data" / "legacy_blocks.tsv"
GOLDEN_MANSIN_PATH = TOOLS_DIR / "data" / "golden" / "mansin-medieval.golden.json"

REPORT_SCHEMA = "schem.report.v1"
DEFAULT_STACK_SIZE = 64
SHULKER_SLOTS = 27
DOUBLE_CHEST_SLOTS = 54
MAX_VOLUME = 1 << 31
MAX_REL = (1 << 30) - 1
MAX_UNPACKED = 8 << 30
FLATTENED_DATA_VERSION = 1450
SPONGE_V1_DATA_VERSION = 1519
OLD_STRUCTURE_DATA_VERSION = 1343

AIR_NAMES = frozenset({"minecraft:air", "minecraft:cave_air", "minecraft:void_air"})
FLUID_NAMES = frozenset({"minecraft:water", "minecraft:lava", "minecraft:bubble_column"})


class SchemError(ValueError):
    """A malformed, unsupported, or unsafe schematic / NBT input."""


# ---------------------------------------------------------------------------
# Typed NBT integers & arrays (preserve tag widths like `nbt::Tag` in Rust)
# ---------------------------------------------------------------------------


class TagByte(int):
    pass


class TagShort(int):
    pass


class TagInt(int):
    pass


class TagLong(int):
    pass


@dataclass
class ByteArray:
    data: bytes  # raw bytes; element i is signed byte `struct.unpack("b", ...)`


@dataclass
class IntArray:
    data: list[int]


@dataclass
class LongArray:
    data: list[int]


@dataclass
class TagList:
    item_type: int
    items: list[Any]


def tag_int(value: Any) -> int | None:
    if isinstance(value, (TagByte, TagShort, TagInt, TagLong)):
        return int(value)
    return None


def compound_int(comp: Any, key: str) -> int | None:
    if not isinstance(comp, dict):
        return None
    return tag_int(comp.get(key))


def compound_str(comp: Any, key: str, default: str = "") -> str:
    if not isinstance(comp, dict):
        return default
    val = comp.get(key)
    return val if isinstance(val, str) else default


def as_list(value: Any) -> list[Any] | None:
    if isinstance(value, TagList):
        return value.items
    if isinstance(value, list):
        return value
    return None


def _decode_mutf8(raw: bytes) -> str:
    # Java's DataInput.readUTF uses modified UTF-8: NUL may be C0 80 and
    # supplementary code points arrive as CESU-8 surrogate pairs.
    text = raw.replace(b"\xc0\x80", b"\x00").decode("utf-8", errors="surrogatepass")
    if any(0xD800 <= ord(ch) <= 0xDFFF for ch in text):
        text = text.encode("utf-16", errors="surrogatepass").decode("utf-16")
    return text


def _encode_utf8(text: str) -> bytes:
    return text.encode("utf-8")


class _NBTReader:
    def __init__(self, buf: bytes) -> None:
        self.buf = buf
        self.pos = 0

    def take(self, n: int) -> bytes:
        if n < 0 or self.pos + n > len(self.buf):
            raise SchemError("truncated NBT payload")
        out = self.buf[self.pos : self.pos + n]
        self.pos += n
        return out

    def unpack(self, fmt: str) -> Any:
        size = struct.calcsize(fmt)
        return struct.unpack(fmt, self.take(size))[0]

    def string(self) -> str:
        n = self.unpack(">H")
        return _decode_mutf8(self.take(n))

    def payload(self, tid: int, depth: int = 0) -> Any:
        if depth > 512:
            raise SchemError("NBT nesting exceeds 512 levels")
        if tid == 1:
            return TagByte(self.unpack(">b"))
        if tid == 2:
            return TagShort(self.unpack(">h"))
        if tid == 3:
            return TagInt(self.unpack(">i"))
        if tid == 4:
            return TagLong(self.unpack(">q"))
        if tid == 5:
            return self.unpack(">f")
        if tid == 6:
            return self.unpack(">d")
        if tid == 7:
            n = self.unpack(">i")
            if n < 0:
                raise SchemError("negative ByteArray length")
            return ByteArray(self.take(n))
        if tid == 8:
            return self.string()
        if tid == 9:
            item_type = self.unpack(">B")
            n = self.unpack(">i")
            if n < 0:
                raise SchemError("negative List length")
            if item_type == 0 and n > 0:
                raise SchemError("non-empty List with TAG_End item type")
            return TagList(item_type, [self.payload(item_type, depth + 1) for _ in range(n)])
        if tid == 10:
            out: dict[str, Any] = {}
            while True:
                child = self.unpack(">B")
                if child == 0:
                    return out
                name = self.string()
                out[name] = self.payload(child, depth + 1)
        if tid == 11:
            n = self.unpack(">i")
            if n < 0:
                raise SchemError("negative IntArray length")
            return IntArray(list(struct.unpack(f">{n}i", self.take(4 * n))))
        if tid == 12:
            n = self.unpack(">i")
            if n < 0:
                raise SchemError("negative LongArray length")
            return LongArray(list(struct.unpack(f">{n}q", self.take(8 * n))))
        raise SchemError(f"unknown NBT tag id {tid}")

    def root(self) -> dict[str, Any]:
        tid = self.unpack(">B")
        if tid != 10:
            raise SchemError(f"root NBT tag must be Compound (10), got {tid}")
        _name = self.string()
        value = self.payload(10)
        assert isinstance(value, dict)
        return value


def decompress_nbt(data: bytes) -> bytes:
    if not data:
        raise SchemError("empty file")
    if data[:2] == b"\x1f\x8b":
        raw = gzip.decompress(data)
    elif data[0] == 0x78 and len(data) >= 2 and ((data[0] << 8) | data[1]) % 31 == 0:
        try:
            raw = zlib.decompress(data)
        except zlib.error:
            raw = data
    else:
        raw = data
    if len(raw) > MAX_UNPACKED:
        raise SchemError(f"unpacked NBT is too large ({len(raw)} bytes)")
    return raw


def read_nbt(data: bytes) -> dict[str, Any]:
    return _NBTReader(decompress_nbt(data)).root()


def _tag_id(value: Any) -> int:
    if isinstance(value, TagByte):
        return 1
    if isinstance(value, TagShort):
        return 2
    if isinstance(value, TagInt):
        return 3
    if isinstance(value, TagLong):
        return 4
    if isinstance(value, float):
        return 6
    if isinstance(value, bool):
        return 1
    if isinstance(value, int):
        if -(1 << 31) <= value < (1 << 31):
            return 3
        if -(1 << 63) <= value < (1 << 63):
            return 4
        raise SchemError(f"integer out of NBT range: {value}")
    if isinstance(value, ByteArray):
        return 7
    if isinstance(value, str):
        return 8
    if isinstance(value, (TagList, list)):
        return 9
    if isinstance(value, dict):
        return 10
    if isinstance(value, IntArray):
        return 11
    if isinstance(value, LongArray):
        return 12
    raise SchemError(f"cannot encode NBT value of type {type(value).__name__}")


def _write_payload(out: bytearray, value: Any) -> None:
    tid = _tag_id(value)
    if tid == 1:
        out += struct.pack(">b", int(value))
    elif tid == 2:
        out += struct.pack(">h", int(value))
    elif tid == 3:
        out += struct.pack(">i", int(value))
    elif tid == 4:
        out += struct.pack(">q", int(value))
    elif tid == 6:
        out += struct.pack(">d", float(value))
    elif tid == 7:
        assert isinstance(value, ByteArray)
        out += struct.pack(">i", len(value.data)) + value.data
    elif tid == 8:
        assert isinstance(value, str)
        raw = _encode_utf8(value)
        if len(raw) > 65535:
            raise SchemError("NBT string exceeds 65535 UTF-8 bytes")
        out += struct.pack(">H", len(raw)) + raw
    elif tid == 9:
        items = value.items if isinstance(value, TagList) else value
        item_tid = value.item_type if isinstance(value, TagList) else (_tag_id(items[0]) if items else 0)
        out += struct.pack(">Bi", item_tid, len(items))
        for item in items:
            if _tag_id(item) != item_tid:
                raise SchemError("heterogeneous NBT List")
            _write_payload(out, item)
    elif tid == 10:
        assert isinstance(value, dict)
        for key in sorted(value):
            item = value[key]
            raw_key = _encode_utf8(key)
            out += struct.pack(">BH", _tag_id(item), len(raw_key)) + raw_key
            _write_payload(out, item)
        out.append(0)
    elif tid == 11:
        assert isinstance(value, IntArray)
        out += struct.pack(">i", len(value.data))
        if value.data:
            out += struct.pack(f">{len(value.data)}i", *value.data)
    elif tid == 12:
        assert isinstance(value, LongArray)
        out += struct.pack(">i", len(value.data))
        if value.data:
            out += struct.pack(f">{len(value.data)}q", *value.data)


def write_nbt(root: Mapping[str, Any], *, name: str = "", compress: bool = True) -> bytes:
    out = bytearray()
    raw_name = _encode_utf8(name)
    out += struct.pack(">BH", 10, len(raw_name)) + raw_name
    _write_payload(out, dict(root))
    raw = bytes(out)
    if not compress:
        return raw
    # mtime=0 keeps generated fixtures byte-for-byte reproducible.
    return gzip.compress(raw, compresslevel=6, mtime=0)


# ---------------------------------------------------------------------------
# Block states, straddling bit arrays, materials
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class BlockState:
    name: str
    props: tuple[tuple[str, str], ...] = ()

    @classmethod
    def make(cls, name: str, props: Mapping[str, str] | None = None) -> BlockState:
        if ":" not in name:
            name = f"minecraft:{name}"
        items = tuple(sorted((str(k), str(v)) for k, v in (props or {}).items()))
        return cls(name, items)

    @classmethod
    def air(cls) -> BlockState:
        return cls("minecraft:air")

    @classmethod
    def parse(cls, text: str) -> BlockState:
        text = text.strip()
        if "[" in text:
            name, rest = text.split("[", 1)
            if not rest.endswith("]"):
                raise SchemError(f"bad palette entry {text}")
            props: dict[str, str] = {}
            for pair in rest[:-1].split(","):
                if not pair:
                    continue
                if "=" not in pair:
                    raise SchemError(f"bad palette entry {text}")
                k, v = pair.split("=", 1)
                props[k.strip()] = v.strip()
        else:
            name, props = text, {}
        if not name:
            raise SchemError(f"bad palette entry {text}")
        return cls.make(name, props)

    @classmethod
    def from_nbt(cls, tag: Any) -> BlockState:
        if not isinstance(tag, dict) or not isinstance(tag.get("Name"), str):
            raise SchemError("palette entry without Name")
        raw_props = tag.get("Properties")
        props: dict[str, str] = {}
        if isinstance(raw_props, dict):
            for k, v in raw_props.items():
                if isinstance(v, str):
                    props[k] = v
        # Litematica NBT names are already namespaced in practice; preserve exact text.
        return cls(tag["Name"], tuple(sorted(props.items())))

    def is_air(self) -> bool:
        return self.name in AIR_NAMES

    def is_void(self) -> bool:
        return self.name == "minecraft:structure_void"

    def prop(self, key: str) -> str | None:
        for k, v in self.props:
            if k == key:
                return v
        return None

    def with_props(self, updates: Mapping[str, str], *, name: str | None = None) -> BlockState:
        merged = dict(self.props)
        merged.update(updates)
        return BlockState(name or self.name, tuple(sorted(merged.items())))

    def to_full(self) -> str:
        if not self.props:
            return self.name
        body = ",".join(f"{k}={v}" for k, v in self.props)
        return f"{self.name}[{body}]"


def bits_for(palette_len: int) -> int:
    n = max(1, palette_len)
    return max(2, (n - 1).bit_length())


def required_longs(volume: int, bits: int) -> int:
    return (volume * bits + 63) // 64


def unpack_indices(longs: Sequence[int], bits: int, volume: int) -> list[int]:
    """LSB-first packed entries that may straddle two u64 longs (Litematica)."""
    if volume < 0 or not 1 <= bits <= 32:
        raise SchemError(f"invalid bit array shape volume={volume} bits={bits}")
    need = required_longs(volume, bits)
    if len(longs) < need:
        raise SchemError(f"BlockStates holds {len(longs)} longs, {need} needed")
    words = [v & 0xFFFF_FFFF_FFFF_FFFF for v in longs[:need]]
    mask = (1 << bits) - 1
    out = [0] * volume
    for i in range(volume):
        start = i * bits
        word = start >> 6
        offset = start & 63
        if offset + bits <= 64:
            out[i] = (words[word] >> offset) & mask
        else:
            lo_bits = 64 - offset
            out[i] = ((words[word] >> offset) | (words[word + 1] << lo_bits)) & mask
    return out


def pack_indices(indices: Sequence[int], bits: int) -> list[int]:
    if not 1 <= bits <= 32:
        raise SchemError(f"invalid entry width {bits}")
    need = max(1, required_longs(len(indices), bits))
    words = [0] * need
    mask = (1 << bits) - 1
    word_mask = 0xFFFF_FFFF_FFFF_FFFF
    for i, value in enumerate(indices):
        v = value & mask
        start = i * bits
        word = start >> 6
        offset = start & 63
        words[word] = (words[word] | ((v << offset) & word_mask)) & word_mask
        if offset + bits > 64:
            words[word + 1] = (words[word + 1] | (v >> (64 - offset))) & word_mask
    return [w - (1 << 64) if w & (1 << 63) else w for w in words]


_ZERO_ITEM_BLOCKS = frozenset(
    {
        "minecraft:piston_head",
        "minecraft:moving_piston",
        "minecraft:nether_portal",
        "minecraft:end_portal",
        "minecraft:end_gateway",
        "minecraft:fire",
        "minecraft:soul_fire",
        "minecraft:bubble_column",
        "minecraft:frosted_ice",
    }
)

PLANTED_BY: dict[str, str] = {
    "minecraft:pumpkin_stem": "minecraft:pumpkin_seeds",
    "minecraft:attached_pumpkin_stem": "minecraft:pumpkin_seeds",
    "minecraft:melon_stem": "minecraft:melon_seeds",
    "minecraft:attached_melon_stem": "minecraft:melon_seeds",
    "minecraft:wheat": "minecraft:wheat_seeds",
    "minecraft:carrots": "minecraft:carrot",
    "minecraft:potatoes": "minecraft:potato",
    "minecraft:beetroots": "minecraft:beetroot_seeds",
    "minecraft:torchflower_crop": "minecraft:torchflower_seeds",
    "minecraft:bamboo_sapling": "minecraft:bamboo",
    "minecraft:sweet_berry_bush": "minecraft:sweet_berries",
    "minecraft:cave_vines": "minecraft:glow_berries",
    "minecraft:cave_vines_plant": "minecraft:glow_berries",
    "minecraft:big_dripleaf_stem": "minecraft:big_dripleaf",
    "minecraft:kelp_plant": "minecraft:kelp",
    "minecraft:twisting_vines_plant": "minecraft:twisting_vines",
    "minecraft:weeping_vines_plant": "minecraft:weeping_vines",
}


def _prop_num(state: BlockState, key: str) -> int:
    raw = state.prop(key)
    if raw is None or not raw.isdigit():
        return 1
    val = int(raw)
    return val if val < (1 << 32) else 1


def items_for_state(state: BlockState) -> int:
    if state.is_air() or state.is_void() or state.name in _ZERO_ITEM_BLOCKS:
        return 0
    name = state.name
    if name == "minecraft:snow":
        return _prop_num(state, "layers")
    if name == "minecraft:sea_pickle":
        return _prop_num(state, "pickles")
    if name in ("minecraft:turtle_egg", "minecraft:sniffer_egg"):
        return _prop_num(state, "eggs")
    if name in ("minecraft:pink_petals", "minecraft:wildflowers"):
        return _prop_num(state, "flower_amount")
    if name == "minecraft:leaf_litter":
        return _prop_num(state, "segment_amount")
    if name.endswith("candle") and state.prop("candles") is not None:
        return _prop_num(state, "candles")
    if state.prop("type") == "double" and name.endswith("_slab"):
        return 2
    if state.prop("half") == "upper":
        return 0
    if state.prop("part") == "head" and name.endswith("_bed"):
        return 0
    if name in ("minecraft:glow_lichen", "minecraft:sculk_vein", "minecraft:resin_clump"):
        faces = sum(1 for f in ("north", "east", "south", "west", "up", "down") if state.prop(f) == "true")
        return max(1, faces)
    return 1


def item_for_state(state: BlockState) -> tuple[str, int] | None:
    per = items_for_state(state)
    if per == 0:
        return None
    if state.name in ("minecraft:water", "minecraft:bubble_column"):
        return ("minecraft:water_bucket", per)
    if state.name == "minecraft:lava":
        return ("minecraft:lava_bucket", per)
    return (PLANTED_BY.get(state.name, state.name), per)


def container_counts(count: int, stack_size: int = DEFAULT_STACK_SIZE) -> dict[str, int]:
    if count < 0 or stack_size <= 0:
        raise SchemError("count must be >= 0 and stack_size > 0")
    shulker_cap = stack_size * SHULKER_SLOTS
    chest_cap = stack_size * DOUBLE_CHEST_SLOTS
    return {
        "count": count,
        "double_chests": (count + chest_cap - 1) // chest_cap,
        "remainder": count % stack_size,
        "shulker_boxes": (count + shulker_cap - 1) // shulker_cap,
        "stack_size": stack_size,
        "stacks": count // stack_size,
    }


# ---------------------------------------------------------------------------
# Legacy MCEdit table & neighbour fixups (ported from schem-core::formats)
# ---------------------------------------------------------------------------

COLORS = (
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
)

TALL_PLANTS = frozenset(
    {
        "minecraft:sunflower",
        "minecraft:lilac",
        "minecraft:tall_grass",
        "minecraft:large_fern",
        "minecraft:rose_bush",
        "minecraft:peony",
    }
)

_LEGACY_CACHE: tuple[dict[int, BlockState], dict[int, BlockState]] | None = None


def legacy_tables(path: Path = LEGACY_TABLE_PATH) -> tuple[dict[int, BlockState], dict[int, BlockState]]:
    global _LEGACY_CACHE
    if _LEGACY_CACHE is not None and path == LEGACY_TABLE_PATH:
        return _LEGACY_CACHE
    exact: dict[int, BlockState] = {}
    first: dict[int, BlockState] = {}
    for raw_line in path.read_text(encoding="utf-8").splitlines():
        if not raw_line or raw_line.startswith("#"):
            continue
        fields = raw_line.split("\t")
        try:
            packed = int(fields[0].strip())
        except (ValueError, IndexError) as exc:
            raise SchemError(f"invalid legacy table row: {raw_line!r}") from exc
        if len(fields) < 2:
            raise SchemError(f"invalid legacy table row: {raw_line!r}")
        props = {}
        if len(fields) > 2 and fields[2]:
            for kv in fields[2].split(";"):
                if "=" in kv:
                    k, v = kv.split("=", 1)
                    props[k] = v
        state = BlockState(fields[1], tuple(sorted(props.items())))
        first.setdefault(packed >> 4, state)
        exact[packed] = state
    tables = (exact, first)
    if path == LEGACY_TABLE_PATH:
        _LEGACY_CACHE = tables
    return tables


def legacy_state(packed: int) -> BlockState:
    exact, first = legacy_tables()
    return exact.get(packed) or first.get(packed >> 4) or BlockState.air()


def recolor(name: str, color: str) -> str:
    rest = name.removeprefix("minecraft:")
    matches = [c for c in COLORS if rest.startswith(f"{c}_")]
    if matches:
        longest = max(matches, key=len)
        rest = rest[len(longest) + 1 :]
    return f"minecraft:{color}_{rest}"


def _skull_state(state: BlockState, be: Mapping[str, Any] | None) -> BlockState:
    kinds = (
        ("skeleton_skull", "skeleton_wall_skull"),
        ("wither_skeleton_skull", "wither_skeleton_wall_skull"),
        ("zombie_head", "zombie_wall_head"),
        ("player_head", "player_wall_head"),
        ("creeper_head", "creeper_wall_head"),
        ("dragon_head", "dragon_wall_head"),
    )
    kind = min(5, max(0, compound_int(be, "SkullType") or 0))
    facing = state.prop("facing")
    if facing in ("north", "south", "west", "east"):
        return BlockState.make(f"minecraft:{kinds[kind][1]}", {"facing": facing})
    rot = (compound_int(be, "Rot") or 0) % 16
    return BlockState.make(f"minecraft:{kinds[kind][0]}", {"rotation": str(rot)})


# ---------------------------------------------------------------------------
# Schematic model & format readers
# ---------------------------------------------------------------------------


@dataclass
class Format:
    kind: str  # "litematic" | "sponge" | "structure" | "mcedit"
    version: int = 0

    def label(self) -> str:
        if self.kind == "litematic":
            return "Litematica"
        if self.kind == "sponge":
            return f"Sponge v{self.version} (.schem)"
        if self.kind == "structure":
            return "structure (.nbt)"
        return "MCEdit (.schematic, 1.12)"


@dataclass
class Region:
    name: str
    position: list[int]
    raw_size: list[int]
    min: list[int]
    size: list[int]
    palette: list[BlockState]
    indices: list[int]
    block_entities: list[tuple[list[int], Any]] = field(default_factory=list)
    entity_count: int = 0

    @property
    def volume(self) -> int:
        return self.size[0] * self.size[1] * self.size[2]

    def histogram(self) -> list[int]:
        hist = [0] * len(self.palette)
        n = len(self.palette)
        for idx in self.indices:
            hist[idx if 0 <= idx < n else 0] += 1
        return hist

    def state_at(self, x: int, y: int, z: int) -> BlockState:
        if not (0 <= x < self.size[0] and 0 <= y < self.size[1] and 0 <= z < self.size[2]):
            return self.palette[0]
        i = (y * self.size[2] + z) * self.size[0] + x
        idx = self.indices[i]
        return self.palette[idx if 0 <= idx < len(self.palette) else 0]


@dataclass
class Schematic:
    version: int
    data_version: int
    metadata: dict[str, Any]
    regions: list[Region]

    def bounds(self) -> tuple[list[int], list[int]]:
        if not self.regions:
            return ([0, 0, 0], [0, 0, 0])
        lo = [min(r.min[i] for r in self.regions) for i in range(3)]
        hi = [max(r.min[i] + r.size[i] - 1 for r in self.regions) for i in range(3)]
        return (lo, hi)

    def block_count(self) -> int:
        total = 0
        for r in self.regions:
            hist = r.histogram()
            total += sum(n for st, n in zip(r.palette, hist) if not st.is_air() and not st.is_void())
        return total


def check_volume(size: Sequence[int]) -> int:
    if any(v <= 0 for v in size):
        raise SchemError(f"empty size {list(size)}")
    vol = size[0] * size[1] * size[2]
    if vol > MAX_VOLUME:
        raise SchemError(f"too large ({list(size)})")
    return vol


def vec3(tag: Any) -> list[int] | None:
    if not isinstance(tag, dict):
        return None
    vals = [compound_int(tag, axis) for axis in ("x", "y", "z")]
    if any(v is None for v in vals):
        return None
    out = [int(v) for v in vals]  # type: ignore[arg-type]
    if any(v < -(1 << 31) or v >= (1 << 31) for v in out):
        return None
    return out


def ints_tag(tag: Any) -> list[int] | None:
    if isinstance(tag, IntArray):
        return list(tag.data)
    items = as_list(tag)
    if items is None:
        return None
    out: list[int] = []
    for item in items:
        v = tag_int(item)
        if v is None:
            return None
        out.append(v)
    return out


def pos3(tag: Any) -> list[int] | None:
    vals = ints_tag(tag)
    if vals is None or len(vals) != 3:
        return None
    return [((v + (1 << 31)) % (1 << 32)) - (1 << 31) for v in vals]


def cell_index(size: Sequence[int], p: Sequence[int]) -> int:
    return (p[1] * size[2] + p[2]) * size[0] + p[0]


def sponge_root(root: dict[str, Any]) -> dict[str, Any]:
    inner = root.get("Schematic")
    return inner if isinstance(inner, dict) else root


def detect_format(root: dict[str, Any]) -> Format | None:
    if "Regions" in root:
        return Format("litematic")
    s = sponge_root(root)
    if isinstance(s.get("Blocks"), dict) and "Width" in s:
        return Format("sponge", 3)
    if "BlockData" in s and "Palette" in s:
        v = compound_int(s, "Version") or 1
        return Format("sponge", min(2, max(1, v)))
    if isinstance(root.get("Blocks"), ByteArray):
        return Format("mcedit")
    if "blocks" in root and "size" in root:
        return Format("structure")
    return None


class _PaletteBuilder:
    def __init__(self) -> None:
        air = BlockState.air()
        self.states: list[BlockState] = [air]
        self.index: dict[BlockState, int] = {air: 0}

    def intern(self, state: BlockState) -> int:
        if state.is_air():
            return 0
        found = self.index.get(state)
        if found is not None:
            return found
        idx = len(self.states)
        self.states.append(state)
        self.index[state] = idx
        return idx


def _origin_region(
    name: str,
    size: Sequence[int],
    palette: list[BlockState],
    indices: list[int],
    block_entities: list[tuple[list[int], Any]] | None = None,
) -> Region:
    pal = palette or [BlockState.air()]
    return Region(
        name=name,
        position=[0, 0, 0],
        raw_size=list(size),
        min=[0, 0, 0],
        size=list(size),
        palette=pal,
        indices=indices,
        block_entities=block_entities or [],
        entity_count=0,
    )


def _finish_single(name: str, author: str, data_version: int, region: Region) -> Schematic:
    blocks = sum(n for st, n in zip(region.palette, region.histogram()) if not st.is_air() and not st.is_void())
    meta = {
        "name": name,
        "author": author,
        "description": "",
        "region_count": 1,
        "total_volume": region.volume,
        "total_blocks": blocks,
        "enclosing_size": list(region.size),
        "time_created": 0,
        "time_modified": 0,
    }
    return Schematic(version=0, data_version=data_version, metadata=meta, regions=[region])


def read_litematic(root: dict[str, Any]) -> Schematic:
    version = compound_int(root, "Version")
    if version is None:
        raise SchemError("not a .litematic file (no Version)")
    if not 1 <= version <= 7:
        raise SchemError(f"unsupported .litematic version {version}")
    data_version = compound_int(root, "MinecraftDataVersion") or 0
    m = root.get("Metadata")
    if not isinstance(m, dict):
        m = {}
    meta = {
        "name": compound_str(m, "Name"),
        "author": compound_str(m, "Author"),
        "description": compound_str(m, "Description"),
        "region_count": compound_int(m, "RegionCount") or 0,
        "total_volume": compound_int(m, "TotalVolume") or 0,
        "total_blocks": compound_int(m, "TotalBlocks") or 0,
        "enclosing_size": vec3(m.get("EnclosingSize")) or [0, 0, 0],
        "time_created": compound_int(m, "TimeCreated") or 0,
        "time_modified": compound_int(m, "TimeModified") or 0,
    }
    regions_tag = root.get("Regions")
    if not isinstance(regions_tag, dict):
        raise SchemError("no Regions")
    regions: list[Region] = []
    for name, r in regions_tag.items():
        if not isinstance(r, dict):
            raise SchemError(f"region {name}: not a compound")
        position = vec3(r.get("Position"))
        raw_size = vec3(r.get("Size"))
        if position is None:
            raise SchemError(f"region {name}: no Position")
        if raw_size is None:
            raise SchemError(f"region {name}: no Size")
        size = [abs(v) for v in raw_size]
        end = [position[i] + (raw_size[i] - 1 if raw_size[i] >= 0 else raw_size[i] + 1) for i in range(3)]
        lo = [min(position[i], end[i]) for i in range(3)]
        hi = [max(position[i], end[i]) for i in range(3)]
        if any(lo[i] < -MAX_REL or hi[i] > MAX_REL for i in range(3)):
            raise SchemError(f"region {name} lies too far out (Position {position}, Size {raw_size})")
        volume = check_volume(size)
        raw_palette = as_list(r.get("BlockStatePalette"))
        if raw_palette is None:
            raise SchemError(f"region {name}: no BlockStatePalette")
        palette = [BlockState.from_nbt(entry) for entry in raw_palette] or [BlockState.air()]
        bs = r.get("BlockStates")
        longs = bs.data if isinstance(bs, LongArray) else []
        bits = bits_for(len(palette))
        try:
            indices = unpack_indices(longs, bits, volume)
        except SchemError as exc:
            raise SchemError(f"region {name}: {exc}") from exc
        block_entities: list[tuple[list[int], Any]] = []
        for te in as_list(r.get("TileEntities")) or []:
            if isinstance(te, dict):
                xyz = [compound_int(te, axis) for axis in ("x", "y", "z")]
                if all(v is not None for v in xyz):
                    block_entities.append(([int(v) for v in xyz], te))  # type: ignore[arg-type]
        entities = as_list(r.get("Entities"))
        regions.append(
            Region(
                name=name,
                position=position,
                raw_size=raw_size,
                min=lo,
                size=size,
                palette=palette,
                indices=indices,
                block_entities=block_entities,
                entity_count=len(entities) if entities is not None else 0,
            )
        )
    return Schematic(version=version, data_version=data_version, metadata=meta, regions=regions)


def _sponge_dims(tag: dict[str, Any]) -> list[int]:
    size: list[int] = []
    for key in ("Width", "Height", "Length"):
        v = compound_int(tag, key)
        if v is None:
            raise SchemError(f"no {key}")
        size.append(v + 65536 if v < 0 else v)
    check_volume(size)
    return size


def read_sponge(root: dict[str, Any], version: int) -> Schematic:
    s = sponge_root(root)
    size = _sponge_dims(s)
    volume = check_volume(size)
    if version >= 3:
        blocks_comp = s.get("Blocks")
        if not isinstance(blocks_comp, dict):
            raise SchemError("no Blocks")
        palette_tag = blocks_comp.get("Palette")
        data_tag = blocks_comp.get("Data")
        entities_tag = blocks_comp.get("BlockEntities") or s.get("BlockEntities")
    else:
        palette_tag = s.get("Palette")
        data_tag = s.get("BlockData")
        entities_tag = s.get("BlockEntities") or s.get("TileEntities")

    if not isinstance(palette_tag, dict):
        raise SchemError("no Palette")
    pal = _PaletteBuilder()
    remap: dict[int, int] = {}
    for text, idx_tag in palette_tag.items():
        idx = tag_int(idx_tag)
        if idx is None:
            raise SchemError("palette index is not a number")
        remap[idx] = pal.intern(BlockState.parse(text))

    if not isinstance(data_tag, ByteArray):
        raise SchemError("no block data")
    raw = data_tag.data
    cursor = 0
    indices = [0] * volume
    for i in range(volume):
        value = 0
        shift = 0
        while True:
            if cursor >= len(raw):
                raise SchemError("block data ends early")
            b = raw[cursor]
            cursor += 1
            value |= (b & 0x7F) << shift
            if b & 0x80 == 0:
                break
            shift += 7
            if shift > 35:
                raise SchemError("bad varint in block data")
        if value not in remap:
            raise SchemError(f"block data names palette entry {value}")
        indices[i] = remap[value]

    block_entities: list[tuple[list[int], Any]] = []
    for be in as_list(entities_tag) or []:
        if isinstance(be, dict):
            p = pos3(be.get("Pos"))
            if p is not None:
                block_entities.append((p, be))
    meta = s.get("Metadata") if isinstance(s.get("Metadata"), dict) else {}
    name = compound_str(meta, "Name")
    author = compound_str(meta, "Author")
    data_version = compound_int(s, "DataVersion")
    if data_version is None:
        data_version = SPONGE_V1_DATA_VERSION
    region = _origin_region("Main", size, pal.states, indices, block_entities)
    return _finish_single(name, author, data_version, region)


def read_structure(root: dict[str, Any]) -> Schematic:
    size = pos3(root.get("size"))
    if size is None:
        raise SchemError("no size")
    volume = check_volume(size)
    file_palette = as_list(root.get("palette"))
    if file_palette is None:
        palettes = as_list(root.get("palettes")) or []
        file_palette = as_list(palettes[0]) if palettes else None
    if file_palette is None:
        raise SchemError("no palette")
    pal = _PaletteBuilder()
    remap = [pal.intern(BlockState.from_nbt(entry)) for entry in file_palette]
    void = pal.intern(BlockState.make("minecraft:structure_void"))
    indices = [void] * volume
    block_entities: list[tuple[list[int], Any]] = []
    for b in as_list(root.get("blocks")) or []:
        if not isinstance(b, dict):
            continue
        p = pos3(b.get("pos"))
        if p is None or any(p[i] < 0 or p[i] >= size[i] for i in range(3)):
            continue
        state_id = compound_int(b, "state")
        if state_id is None or not 0 <= state_id < len(remap):
            continue
        indices[cell_index(size, p)] = remap[state_id]
        if "nbt" in b:
            block_entities.append((p, b["nbt"]))
    data_version = compound_int(root, "DataVersion")
    if data_version is None:
        data_version = OLD_STRUCTURE_DATA_VERSION
    author = compound_str(root, "author")
    region = _origin_region("Main", size, pal.states, indices, block_entities)
    return _finish_single("", author, data_version, region)


def _fix_legacy(size: Sequence[int], states: list[BlockState]) -> None:
    def at(p: Sequence[int]) -> int | None:
        if all(0 <= p[i] < size[i] for i in range(3)):
            return cell_index(size, p)
        return None

    cw_map = {"north": (1, 0, 0), "east": (0, 0, 1), "south": (-1, 0, 0), "west": (0, 0, -1)}
    changes: list[tuple[int, BlockState]] = []
    for y in range(size[1]):
        for z in range(size[2]):
            for x in range(size[0]):
                i = cell_index(size, (x, y, z))
                s = states[i]
                bi = at((x, y - 1, z))
                ai = at((x, y + 1, z))
                below = states[bi] if bi is not None else None
                above = states[ai] if ai is not None else None
                if s.name.endswith("_door") and s.prop("half") == "upper":
                    if below is not None and below.name == s.name and below.prop("half") == "lower":
                        up_updates = {k: below.prop(k) for k in ("facing", "open") if below.prop(k) is not None}
                        low_updates = {k: s.prop(k) for k in ("hinge", "powered") if s.prop(k) is not None}
                        changes.append((i, s.with_props(up_updates)))  # type: ignore[arg-type]
                        assert bi is not None
                        changes.append((bi, below.with_props(low_updates)))  # type: ignore[arg-type]
                elif s.name in TALL_PLANTS and s.prop("half") == "upper":
                    if below is not None and below.name in TALL_PLANTS:
                        changes.append((i, s.with_props({}, name=below.name)))
                elif s.name in ("minecraft:grass_block", "minecraft:podzol", "minecraft:mycelium"):
                    snowy = above is not None and above.name in ("minecraft:snow", "minecraft:snow_block")
                    changes.append((i, s.with_props({"snowy": "true" if snowy else "false"})))
                elif s.name in ("minecraft:chest", "minecraft:trapped_chest") and s.prop("facing") in cw_map:
                    facing = s.prop("facing")
                    assert facing is not None
                    cw = cw_map[facing]

                    def same(d: Sequence[int]) -> bool:
                        j = at((x + d[0], y, z + d[2]))
                        return j is not None and states[j].name == s.name and states[j].prop("facing") == facing

                    kind = "left" if same(cw) else ("right" if same((-cw[0], -cw[1], -cw[2])) else "single")
                    changes.append((i, s.with_props({"type": kind})))
    for idx, st in changes:
        states[idx] = st


def read_mcedit(root: dict[str, Any]) -> Schematic:
    size = _sponge_dims(root)
    volume = check_volume(size)
    blocks = root.get("Blocks")
    data = root.get("Data")
    if not isinstance(blocks, ByteArray):
        raise SchemError("no Blocks")
    if not isinstance(data, ByteArray):
        raise SchemError("no Data")
    if len(blocks.data) < volume or len(data.data) < volume:
        raise SchemError("Blocks or Data shorter than the size says")
    add_tag = root.get("AddBlocks")
    add = add_tag.data if isinstance(add_tag, ByteArray) else b""

    entities: dict[tuple[int, int, int], Any] = {}
    for t in as_list(root.get("TileEntities")) or []:
        if isinstance(t, dict):
            xyz = [compound_int(t, axis) for axis in ("x", "y", "z")]
            if all(v is not None for v in xyz):
                key = tuple((((int(v) + (1 << 31)) % (1 << 32)) - (1 << 31)) for v in xyz)  # type: ignore[arg-type]
                entities[key] = t

    states: list[BlockState] = []
    for y in range(size[1]):
        for z in range(size[2]):
            for x in range(size[0]):
                i = cell_index(size, (x, y, z))
                block_id = blocks.data[i]
                ai = i >> 1
                if ai < len(add):
                    nibble = add[ai] & 0x0F if i & 1 == 0 else add[ai] >> 4
                    block_id |= nibble << 8
                st = legacy_state((block_id << 4) | (data.data[i] & 0x0F))
                be = entities.get((x, y, z))
                if st.name == "%%FILTER_ME%%":
                    st = _skull_state(st, be)
                elif st.name.endswith("_bed") and compound_int(be, "color") is not None:
                    c = min(15, max(0, compound_int(be, "color") or 0))
                    st = st.with_props({}, name=recolor(st.name, COLORS[c]))
                elif st.name.endswith("_banner") and compound_int(be, "Base") is not None:
                    base = min(15, max(0, compound_int(be, "Base") or 0))
                    st = st.with_props({}, name=recolor(st.name, COLORS[15 - base]))
                states.append(st)

    _fix_legacy(size, states)
    pal = _PaletteBuilder()
    indices = [pal.intern(st) for st in states]
    block_entities = [([p[0], p[1], p[2]], te) for p, te in entities.items()]
    region = _origin_region("Main", size, pal.states, indices, block_entities)
    return _finish_single("", "", FLATTENED_DATA_VERSION, region)


def load_schematic(data: bytes) -> tuple[Schematic, Format]:
    root = read_nbt(data)
    fmt = detect_format(root)
    if fmt is None:
        raise SchemError("not a schematic (unknown format)")
    if fmt.kind == "litematic":
        return read_litematic(root), fmt
    if fmt.kind == "sponge":
        return read_sponge(root, fmt.version), fmt
    if fmt.kind == "structure":
        return read_structure(root), fmt
    return read_mcedit(root), fmt


def summarize(data: bytes) -> dict[str, Any]:
    schem, fmt = load_schematic(data)
    lo, hi = schem.bounds()
    size = [hi[i] - lo[i] + 1 for i in range(3)] if schem.regions else [0, 0, 0]
    return {
        "name": schem.metadata["name"],
        "author": schem.metadata["author"],
        "format": fmt.label(),
        "size": size,
        "blocks": schem.block_count(),
        "regions": len(schem.regions),
    }


# ---------------------------------------------------------------------------
# Canonical `schem.report.v1` report + Litematica v7 writer
# ---------------------------------------------------------------------------


def build_report(
    schem: Schematic,
    fmt: Format,
    *,
    include_fluids: bool = True,
    include_layers: bool = True,
) -> dict[str, Any]:
    lo, hi = schem.bounds()
    size = [hi[i] - lo[i] + 1 for i in range(3)] if schem.regions else [0, 0, 0]

    state_totals: Counter[str] = Counter()
    material_totals: Counter[str] = Counter()
    air_cells = 0
    void_cells = 0
    volume = 0
    blocks = 0
    block_entities = 0
    entities = 0
    layers: Counter[int] = Counter()
    regions_out: list[dict[str, Any]] = []

    for region in sorted(schem.regions, key=lambda r: r.name):
        hist = region.histogram()
        region_blocks = 0
        volume += region.volume
        block_entities += len(region.block_entities)
        entities += region.entity_count
        for st, n in zip(region.palette, hist):
            if n == 0:
                continue
            if st.is_air():
                air_cells += n
                continue
            if st.is_void():
                void_cells += n
                continue
            region_blocks += n
            state_totals[st.to_full()] += n
            mapped = item_for_state(st)
            if mapped is not None:
                item, per = mapped
                if include_fluids or st.name not in FLUID_NAMES:
                    material_totals[item] += n * per
        blocks += region_blocks

        if include_layers:
            solid = [not st.is_air() and not st.is_void() for st in region.palette]
            sx, sy, sz = region.size
            for y in range(sy):
                base = y * sx * sz
                row = 0
                for idx in region.indices[base : base + sx * sz]:
                    if 0 <= idx < len(solid) and solid[idx]:
                        row += 1
                if row:
                    layers[region.min[1] + y] += row

        regions_out.append(
            {
                "block_entities": len(region.block_entities),
                "blocks": region_blocks,
                "entities": region.entity_count,
                "min": list(region.min),
                "name": region.name,
                "palette_size": len(region.palette),
                "position": list(region.position),
                "raw_size": list(region.raw_size),
                "size": list(region.size),
                "volume": region.volume,
            }
        )

    state_json = [
        {"count": n, "state": st}
        for st, n in sorted(state_totals.items(), key=lambda kv: (-kv[1], kv[0]))
    ]
    material_json = [
        {"item": item, **container_counts(n)}
        for item, n in sorted(material_totals.items(), key=lambda kv: (-kv[1], kv[0]))
    ]
    layer_json = [{"blocks": n, "y": y} for y, n in sorted(layers.items())]
    m = schem.metadata
    format_version = schem.version if fmt.kind == "litematic" else fmt.version

    return {
        "air_cells": air_cells,
        "author": m["author"],
        "block_entities": block_entities,
        "blocks": blocks,
        "bounds_max": hi,
        "bounds_min": lo,
        "data_version": schem.data_version,
        "description": m["description"],
        "distinct_items": len(material_json),
        "distinct_states": len(state_json),
        "entities": entities,
        "format": fmt.kind,
        "format_label": fmt.label(),
        "format_version": format_version,
        "include_fluids": include_fluids,
        "layers": layer_json,
        "materials": material_json,
        "name": m["name"],
        "region_count": len(regions_out),
        "regions": regions_out,
        "schema": REPORT_SCHEMA,
        "size": size,
        "state_totals": state_json,
        "structure_void_cells": void_cells,
        "time_created_ms": m["time_created"],
        "time_modified_ms": m["time_modified"],
        "volume": volume,
    }


def canonical_json(report: Mapping[str, Any]) -> str:
    return json.dumps(report, sort_keys=True, separators=(",", ":"), ensure_ascii=False)


def analyze_bytes(
    data: bytes, *, include_fluids: bool = True, include_layers: bool = True
) -> tuple[dict[str, Any], str]:
    schem, fmt = load_schematic(data)
    report = build_report(schem, fmt, include_fluids=include_fluids, include_layers=include_layers)
    return report, canonical_json(report)


def render_markdown(report: Mapping[str, Any], *, top_states: int = 25) -> str:
    name = str(report["name"])
    sx, sy, sz = report["size"]
    out = [
        f"# Schematic report: {name or 'Unnamed'}",
        "",
        "| Field | Value |",
        "| --- | --- |",
    ]
    rows = [
        ("Name", name or "—"),
        ("Author", str(report["author"]) or "—"),
        ("Format", str(report["format_label"])),
        ("Data version", str(report["data_version"])),
        ("Size (X x Y x Z)", f"{sx} x {sy} x {sz}"),
        ("Non-air blocks", str(report["blocks"])),
        ("Volume (cells)", str(report["volume"])),
        ("Regions", str(report["region_count"])),
        ("Distinct items / states", f"{report['distinct_items']} / {report['distinct_states']}"),
        ("Block entities / entities", f"{report['block_entities']} / {report['entities']}"),
        ("Fluids as buckets", "included" if report["include_fluids"] else "excluded"),
    ]
    for label, value in rows:
        out.append(f"| **{label}** | {value.replace('|', chr(92) + '|')} |")

    out += [
        "",
        "## Materials (64-stack baseline)",
        "",
        "| # | Item | Count | Stacks + rest | Shulker boxes* | Double chests* |",
        "| ---: | --- | ---: | ---: | ---: | ---: |",
    ]
    for i, row in enumerate(report["materials"], start=1):
        out.append(
            f"| {i} | `{row['item']}` | {row['count']} | {row['stacks']} x 64 + {row['remainder']} "
            f"| {row['shulker_boxes']} | {row['double_chests']} |"
        )
    out += [
        "",
        "\\* Container equivalents use a 64-per-slot baseline; non-64 items (ender pearls, "
        "buckets, tools, etc.) take more slots in-game.",
    ]
    if report["layers"]:
        out += ["", "## Layers (schematic Y)", "", "| Y | Non-air blocks |", "| ---: | ---: |"]
        for row in report["layers"]:
            out.append(f"| {row['y']} | {row['blocks']} |")
    states = report["state_totals"]
    if top_states > 0:
        out += ["", "## Top block states", "", "| Block state | Cells |", "| --- | ---: |"]
        for row in states[:top_states]:
            out.append(f"| `{row['state']}` | {row['count']} |")
    out += [
        "",
        "_Generated by `schem-core` / `tools/schem.py` (`schem.report.v1`). Offline item mapping; "
        "live registry resolution and world verification are handled by the game-side stages._",
        "",
    ]
    return "\n".join(out)


def render_tsv(report: Mapping[str, Any]) -> str:
    lines = ["item_id\tcount\tstacks\tremainder\tshulker_boxes_27x64\tdouble_chests_54x64"]
    for row in report["materials"]:
        lines.append(
            f"{row['item']}\t{row['count']}\t{row['stacks']}\t{row['remainder']}"
            f"\t{row['shulker_boxes']}\t{row['double_chests']}"
        )
    return "\n".join(lines) + "\n"


def render_layers_tsv(report: Mapping[str, Any]) -> str:
    lines = ["y\tblocks"]
    for row in report["layers"]:
        lines.append(f"{row['y']}\t{row['blocks']}")
    return "\n".join(lines) + "\n"


def _v3(p: Sequence[int]) -> dict[str, TagInt]:
    return {"x": TagInt(p[0]), "y": TagInt(p[1]), "z": TagInt(p[2])}


def to_litematic_bytes(schem: Schematic) -> bytes:
    lo, hi = schem.bounds()
    enc = [hi[i] - lo[i] + 1 for i in range(3)] if schem.regions else [0, 0, 0]
    total_volume = sum(r.volume for r in schem.regions)
    total_blocks = schem.block_count()
    m = schem.metadata
    regions_comp: dict[str, Any] = {}
    for r in schem.regions:
        pal_list: list[dict[str, Any]] = []
        for st in r.palette:
            entry: dict[str, Any] = {"Name": st.name}
            if st.props:
                entry["Properties"] = {k: v for k, v in st.props}
            pal_list.append(entry)
        bits = bits_for(len(r.palette))
        longs = pack_indices(r.indices, bits)
        te_list = []
        for pos, te in r.block_entities:
            if isinstance(te, dict):
                merged = dict(te)
                merged.update({"x": TagInt(pos[0]), "y": TagInt(pos[1]), "z": TagInt(pos[2]), "id": te.get("id", "minecraft:chest")})
                te_list.append(merged)
        regions_comp[r.name] = {
            "Position": _v3(r.position),
            "Size": _v3(r.raw_size),
            "BlockStatePalette": TagList(10, pal_list),
            "BlockStates": LongArray(longs),
            "TileEntities": TagList(10, te_list),
            "Entities": TagList(10, []),
            "PendingBlockTicks": TagList(10, []),
        }
    root = {
        "Version": TagInt(7),
        "SubVersion": TagInt(1),
        "MinecraftDataVersion": TagInt(schem.data_version),
        "Metadata": {
            "Name": m["name"],
            "Author": m["author"],
            "Description": m["description"],
            "RegionCount": TagInt(len(schem.regions)),
            "TotalVolume": TagInt(total_volume),
            "TotalBlocks": TagInt(total_blocks),
            "EnclosingSize": _v3(enc),
            "TimeCreated": TagLong(m["time_created"]),
            "TimeModified": TagLong(m["time_modified"]),
        },
        "Regions": regions_comp,
    }
    return write_nbt(root)


# ---------------------------------------------------------------------------
# Synthetic cross-language fixtures & real-sample golden verification
# ---------------------------------------------------------------------------


def _varint(value: int) -> bytes:
    out = bytearray()
    while True:
        b = value & 0x7F
        value >>= 7
        if value:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def make_fixtures(out_dir: Path) -> dict[str, Any]:
    out_dir.mkdir(parents=True, exist_ok=True)
    manifest: dict[str, Any] = {"schema": "schem.fixtures.v1", "fixtures": []}

    def record(rel: str, data: bytes, note: str, expected: Mapping[str, Any]) -> None:
        path = out_dir / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        report, _ = analyze_bytes(data)
        for key, val in expected.items():
            if report[key] != val:
                raise SchemError(f"fixture {rel}: {key}={report[key]!r}, expected {val!r}")
        manifest["fixtures"].append(
            {
                "path": rel,
                "bytes": len(data),
                "sha256": hashlib.sha256(data).hexdigest(),
                "note": note,
                "expect": {k: report[k] for k in ("format", "format_version", "size", "blocks", "volume", "region_count")},
            }
        )

    # 1) 288-state palette -> 9-bit straddling entries, with special material rules.
    pal = [
        BlockState.air(),
        BlockState.make("minecraft:stone"),
        BlockState.make("minecraft:oak_slab", {"type": "double", "waterlogged": "false"}),
        BlockState.make(
            "minecraft:oak_door",
            {"facing": "north", "half": "upper", "hinge": "left", "open": "false", "powered": "false"},
        ),
        BlockState.make("minecraft:snow", {"layers": "4"}),
        BlockState.make("minecraft:water", {"level": "0"}),
        BlockState.make("minecraft:wheat", {"age": "7"}),
        BlockState.make("minecraft:structure_void"),
    ] + [BlockState.make(f"test:state_{k}", {"slot": str(k)}) for k in range(8, 288)]
    size = [9, 5, 3]
    picks = {0: 1, 7: 2, 14: 3, 21: 4, 28: 5, 35: 6, 42: 7}
    indices = [picks.get(i, 287 if i % 25 == 0 and i != 0 else 0) for i in range(135)]
    r1 = Region("wide", [0, 0, 0], list(size), [0, 0, 0], list(size), pal, indices)
    schem = Schematic(
        7,
        4671,
        {
            "name": 'Straddle "9-bit"\nFixture',
            "author": "Starling Mods",
            "description": "Synthetic straddling 9-bit regression",
            "region_count": 1,
            "total_volume": 135,
            "total_blocks": 11,
            "enclosing_size": list(size),
            "time_created": 0,
            "time_modified": 0,
        },
        [r1],
    )
    record(
        "straddle_v7.litematic",
        to_litematic_bytes(schem),
        "288-entry palette -> 9 bits/entry straddling u64 boundaries; special material multipliers",
        {"blocks": 11, "volume": 135, "format": "litematic", "format_version": 7},
    )

    # 2) v6 negative region Size + two regions sorted by name, unicode author.
    neg_pal = [
        BlockState.air(),
        BlockState.make("minecraft:stone"),
        BlockState.make("minecraft:oak_stairs", {"facing": "north", "half": "bottom"}),
    ]
    neg_idx = [1 if y == 0 else (2 if x == 0 and z == 0 else 0) for y in range(2) for z in range(4) for x in range(3)]
    r_neg = Region("zneg", [2, 0, 3], [-3, 2, -4], [0, 0, 0], [3, 2, 4], neg_pal, neg_idx)
    r_two = Region("alpha", [5, 1, 0], [2, 2, 2], [5, 1, 0], [2, 2, 2], neg_pal, [1, 0, 0, 0, 0, 0, 2, 0])
    schem_neg = Schematic(
        6,
        4000,
        {
            "name": "Negative & multi-region",
            "author": "مختبر",
            "description": "",
            "region_count": 2,
            "total_volume": 32,
            "total_blocks": 15,
            "enclosing_size": [7, 3, 4],
            "time_created": 100,
            "time_modified": 200,
        },
        [r_neg, r_two],
    )
    v6_root = read_nbt(to_litematic_bytes(schem_neg))
    v6_root["Version"] = TagInt(6)
    v6_root.pop("SubVersion", None)
    record(
        "negative_v6.litematic",
        write_nbt(v6_root),
        "v6 negative Size corner math + two regions + non-ASCII author",
        {"blocks": 15, "volume": 32, "format_version": 6, "bounds_min": [0, 0, 0], "bounds_max": [6, 2, 3], "size": [7, 3, 4]},
    )

    # 3) Sponge v2 (index 128 -> 2-byte LEB128 varint).
    sponge_pal = {
        "minecraft:stone": TagInt(0),
        "minecraft:air": TagInt(1),
        "minecraft:oak_stairs[facing=east,half=bottom]": TagInt(128),
    }
    sponge_data = b"".join(_varint(v) for v in (0, 1, 128, 0))
    v2 = {
        "Version": TagInt(2),
        "DataVersion": TagInt(3465),
        "Width": TagShort(2),
        "Height": TagShort(1),
        "Length": TagShort(2),
        "Palette": sponge_pal,
        "BlockData": ByteArray(sponge_data),
        "Metadata": {"Name": "Sponge Two", "Author": "Fixture"},
    }
    record(
        "sponge_v2.schem",
        write_nbt(v2),
        "Sponge v2 unsigned LEB128 varint with palette index 128",
        {"blocks": 3, "volume": 4, "format": "sponge", "format_version": 2},
    )

    # 4) Sponge v3 wrapped in `Schematic` with `Blocks.Palette` / `Blocks.Data`.
    v3_inner = {
        "Version": TagInt(3),
        "DataVersion": TagInt(4671),
        "Width": TagShort(2),
        "Height": TagShort(1),
        "Length": TagShort(2),
        "Blocks": {"Palette": sponge_pal, "Data": ByteArray(sponge_data)},
        "Metadata": {"Name": "Sponge Three", "Author": "Fixture"},
    }
    record(
        "sponge_v3.schem",
        write_nbt({"Schematic": v3_inner}),
        "Sponge v3 Schematic wrapper + Blocks.Palette / Blocks.Data",
        {"blocks": 3, "volume": 4, "format": "sponge", "format_version": 3},
    )

    # 5) Vanilla structure .nbt: unlisted cells are structure_void, `palettes[0]` fallback.
    structure = {
        "DataVersion": TagInt(4671),
        "author": "Fixture",
        "size": TagList(3, [TagInt(2), TagInt(2), TagInt(2)]),
        "palettes": [
            TagList(
                10,
                [
                    {"Name": "minecraft:stone"},
                    {"Name": "minecraft:oak_slab", "Properties": {"type": "double"}},
                ],
            )
        ],
        "blocks": TagList(
            10,
            [
                {"pos": TagList(3, [TagInt(0), TagInt(0), TagInt(0)]), "state": TagInt(0)},
                {"pos": TagList(3, [TagInt(1), TagInt(1), TagInt(1)]), "state": TagInt(1)},
            ],
        ),
    }
    record(
        "structure.nbt",
        write_nbt(structure),
        "Structure NBT with palettes[0] fallback; 6 unlisted cells stay structure_void",
        {"blocks": 2, "volume": 8, "structure_void_cells": 6, "air_cells": 0, "format": "structure"},
    )

    # 6) MCEdit 1.12: granite (1:1), birch planks (5:2), door pair, double chest pair,
    #    grass under snow, and a bed recolored from its TileEntity.
    #    Width=3, Height=2, Length=2 (x fastest, then z, then y).
    m_size = [3, 2, 2]
    ids = [0] * 12
    meta = [0] * 12
    def put(x: int, y: int, z: int, bid: int, dmg: int) -> None:
        i = cell_index(m_size, (x, y, z))
        ids[i] = bid
        meta[i] = dmg

    put(0, 0, 0, 1, 1)   # granite — would become air with the indented-table bug
    put(1, 0, 0, 5, 2)   # birch planks
    put(2, 0, 0, 3, 0)   # dirt under grass? keep dirt plain
    put(0, 0, 1, 2, 0)   # grass_block
    put(0, 1, 1, 78, 0)  # snow on top -> snowy=true
    put(1, 0, 1, 64, 3)  # oak door lower (facing south)
    put(1, 1, 1, 64, 8)  # oak door upper
    put(2, 0, 1, 54, 3)  # chest facing south; cw(south) = -x -> checks (1,0,1) no, +x out
    put(1, 1, 0, 26, 0)  # red bed foot, recolored by TileEntity color=3 (light_blue)
    put(2, 1, 0, 26, 8)  # bed head -> 0 items
    put(0, 1, 0, 0, 0)   # air above granite
    mcedit = {
        "Width": TagShort(3),
        "Height": TagShort(2),
        "Length": TagShort(2),
        "Blocks": ByteArray(bytes(ids)),
        "Data": ByteArray(bytes(meta)),
        "TileEntities": TagList(
            10,
            [{"id": "minecraft:bed", "x": TagInt(1), "y": TagInt(1), "z": TagInt(0), "color": TagInt(3)}],
        ),
    }
    record(
        "mcedit.schematic",
        write_nbt(mcedit),
        "MCEdit 1.12 ID/data table + door halves + snowy grass + TileEntity bed color",
        {"blocks": 10, "volume": 12, "format": "mcedit", "data_version": FLATTENED_DATA_VERSION},
    )

    # 7) Same Sponge v3 payload under RFC 1950 zlib (exercises `schem_core::inflate::unzlib`).
    record(
        "sponge_v3_zlib.schem",
        zlib.compress(write_nbt({"Schematic": v3_inner}, compress=False), level=6),
        "RFC 1950 zlib-wrapped Sponge v3 (pure inflate vs flate2 parity)",
        {"blocks": 3, "volume": 4, "format": "sponge", "format_version": 3},
    )

    # 8) Uncompressed structure NBT (raw-NBT fast path shared by every inflater backend).
    record(
        "structure_raw.nbt",
        write_nbt(structure, compress=False),
        "Uncompressed vanilla structure NBT",
        {"blocks": 2, "volume": 8, "structure_void_cells": 6, "air_cells": 0, "format": "structure"},
    )

    (out_dir / "manifest.json").write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return manifest


def default_sample_candidates() -> Iterator[Path]:
    env = os.environ.get("SCHEM_SAMPLE")
    if env:
        yield Path(env)
    yield REPO_ROOT / "google_drive" / "mansin-medieval-ub7ndx24.litematic"
    yield REPO_ROOT / "fixtures" / "local" / "mansin-medieval-ub7ndx24.litematic"


def verify_golden(path: Path, golden_path: Path = GOLDEN_MANSIN_PATH) -> list[str]:
    golden = json.loads(golden_path.read_text(encoding="utf-8"))
    data = path.read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    if "sha256" in golden and golden["sha256"] not in ("", None) and digest != golden["sha256"]:
        raise SchemError(f"sha256 mismatch: got {digest}, golden {golden['sha256']}")
    report, _ = analyze_bytes(data)
    problems: list[str] = []
    for key, expected in golden["report"].items():
        actual = report.get(key)
        if actual != expected:
            problems.append(f"{key}: got {actual!r}, expected {expected!r}")
    states = {row["state"]: row["count"] for row in report["state_totals"]}
    for st, expected in golden.get("top_states", {}).items():
        if states.get(st) != expected:
            problems.append(f"state {st}: got {states.get(st)!r}, expected {expected!r}")
    mats = {row["item"]: row for row in report["materials"]}
    for item, expected in golden.get("top_materials", {}).items():
        actual = mats.get(item)
        for field_name, exp in expected.items():
            got = actual.get(field_name) if actual else None
            if got != exp:
                problems.append(f"material {item}.{field_name}: got {got!r}, expected {exp!r}")
    if problems:
        raise SchemError("golden mismatch:\n  " + "\n  ".join(problems))
    return [
        f"OK: {path.name} matches golden ({report['blocks']:,} non-air blocks, "
        f"{report['size'][0]}x{report['size'][1]}x{report['size'][2]}, "
        f"author {report['author']!r}, sha256 {digest[:12]}…)"
    ]


def cross_check_with_cli(fixtures_dir: Path, cli: Path) -> list[str]:
    """Run `schem-cli` (default `flate2` and `--pure-inflate`) and `schem.py`; compare JSON bytes."""
    lines: list[str] = []
    manifest_path = fixtures_dir / "manifest.json"
    if not manifest_path.is_file():
        raise SchemError(f"missing {manifest_path}; run make-fixtures first")
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    for entry in manifest["fixtures"]:
        fpath = fixtures_dir / entry["path"]
        for extra in ([], ["--no-fluids"], ["--no-layers"]):
            outputs: dict[str, str] = {}
            for backend, flag in (("flate2", []), ("pure-inflate", ["--pure-inflate"])):
                proc = subprocess.run(
                    [str(cli), "report", str(fpath), "--json", *extra, *flag],
                    capture_output=True,
                    text=True,
                    check=False,
                )
                if proc.returncode != 0:
                    raise SchemError(
                        f"schem-cli ({backend}) failed on {fpath.name} {extra}: {proc.stderr.strip()}"
                    )
                outputs[backend] = proc.stdout.rstrip("\n")
            _, py_json = analyze_bytes(
                fpath.read_bytes(),
                include_fluids="--no-fluids" not in extra,
                include_layers="--no-layers" not in extra,
            )
            outputs["python"] = py_json
            if len(set(outputs.values())) != 1:
                summary = "\n".join(f"  {k}: {v[:400]}" for k, v in outputs.items())
                raise SchemError(f"cross-check mismatch on {fpath.name} {extra}:\n{summary}")
        lines.append(f"match: {entry['path']} (flate2 == pure-inflate == python; default / --no-fluids / --no-layers)")
    return lines


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------


def discover_rust_cli() -> Path | None:
    env = os.environ.get("SCHEM_CLI")
    if env:
        p = Path(env)
        return p if p.is_file() else None
    for profile in ("debug", "release"):
        p = REPO_ROOT / "rust" / "target" / profile / ("schem-cli.exe" if os.name == "nt" else "schem-cli")
        if p.is_file():
            return p
    found = shutil.which("schem-cli")
    return Path(found) if found else None


def _write_text(path: str | None, text: str) -> None:
    if not path or path == "-":
        sys.stdout.write(text if text.endswith("\n") else text + "\n")
        return
    dest = Path(path)
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_text(text if text.endswith("\n") else text + "\n", encoding="utf-8")


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="schem.py",
        description="Schematic material lists, per-Y layers & .litematic v7 conversion (stdlib only).",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    rep = sub.add_parser("report", help="Material list, container equivalents & per-Y breakdown")
    rep.add_argument("file", type=Path)
    fmt = rep.add_mutually_exclusive_group()
    fmt.add_argument("--json", action="store_true", help="Print canonical schem.report.v1 JSON to stdout")
    fmt.add_argument("--tsv", action="store_true", help="Print spreadsheet TSV to stdout")
    rep.add_argument("--out-json", metavar="PATH")
    rep.add_argument("--out-md", metavar="PATH")
    rep.add_argument("--out-tsv", metavar="PATH")
    rep.add_argument("--no-fluids", action="store_true", help="Exclude water/lava buckets from materials")
    rep.add_argument("--no-layers", action="store_true", help="Skip per-Y layer scan")
    rep.add_argument("--top", type=int, default=25, help="Top block states shown in Markdown (default 25; 0 hides)")

    ins = sub.add_parser("inspect", help="One-screen summary of a schematic")
    ins.add_argument("file", type=Path)

    lay = sub.add_parser("layers", help="Per-Y non-air block counts")
    lay.add_argument("file", type=Path)
    lay.add_argument("--json", action="store_true")

    rt = sub.add_parser("roundtrip", help="Convert any supported schematic to .litematic v7 (SubVersion 1)")
    rt.add_argument("input", type=Path)
    rt.add_argument("output", type=Path)

    mf = sub.add_parser("make-fixtures", help="Write deterministic cross-language test fixtures + manifest.json")
    mf.add_argument("out_dir", type=Path)

    vg = sub.add_parser("verify-golden", help="Verify a real schematic against a recorded golden expectation")
    vg.add_argument("file", type=Path, nargs="?", help="Defaults to $SCHEM_SAMPLE or google_drive/mansin-medieval-ub7ndx24.litematic")
    vg.add_argument("--golden", type=Path, default=GOLDEN_MANSIN_PATH)

    cc = sub.add_parser("cross-check", help="Compare schem-cli and schem.py canonical JSON byte-for-byte")
    cc.add_argument("fixtures_dir", type=Path)
    cc.add_argument("--cli", type=Path, default=None, help="Path to schem-cli (or $SCHEM_CLI)")

    return parser


def main(argv: Sequence[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        if args.command == "report":
            report, cjson = analyze_bytes(
                args.file.read_bytes(), include_fluids=not args.no_fluids, include_layers=not args.no_layers
            )
            md = f"<!-- Source: `{args.file}` -->\n\n" + render_markdown(report, top_states=args.top)
            tsv = render_tsv(report)
            if args.out_json:
                _write_text(args.out_json, cjson)
            if args.out_md:
                _write_text(args.out_md, md)
            if args.out_tsv:
                _write_text(args.out_tsv, tsv)
            if args.json:
                sys.stdout.write(cjson + "\n")
            elif args.tsv:
                sys.stdout.write(tsv)
            elif not (args.out_json or args.out_md or args.out_tsv):
                sys.stdout.write(md)
            return 0

        if args.command == "inspect":
            info = summarize(args.file.read_bytes())
            sx, sy, sz = info["size"]
            print(f"Name:    {info['name'] or 'Unnamed'}")
            print(f"Author:  {info['author'] or '—'}")
            print(f"Format:  {info['format']}")
            print(f"Size:    {sx} x {sy} x {sz}")
            print(f"Blocks:  {info['blocks']}")
            print(f"Regions: {info['regions']}")
            return 0

        if args.command == "layers":
            report, _ = analyze_bytes(args.file.read_bytes())
            if args.json:
                print(json.dumps(report["layers"], ensure_ascii=False))
            else:
                sys.stdout.write(render_layers_tsv(report))
            return 0

        if args.command == "roundtrip":
            schem, fmt = load_schematic(args.input.read_bytes())
            out = to_litematic_bytes(schem)
            args.output.parent.mkdir(parents=True, exist_ok=True)
            args.output.write_bytes(out)
            # Read back to guarantee the emitted v7 file is valid & lossless in block counts.
            back, back_fmt = load_schematic(out)
            if back.block_count() != schem.block_count() or back_fmt.kind != "litematic" or back.version != 7:
                raise SchemError("roundtrip verification failed")
            print(
                f"wrote {args.output} ({len(out)} bytes, from {fmt.label()}, "
                f"{schem.block_count()} non-air blocks, verified v7)"
            )
            return 0

        if args.command == "make-fixtures":
            manifest = make_fixtures(args.out_dir)
            print(f"wrote {len(manifest['fixtures'])} fixtures + manifest.json to {args.out_dir}")
            return 0

        if args.command == "verify-golden":
            target = args.file
            if target is None:
                target = next((p for p in default_sample_candidates() if p.is_file()), None)
                if target is None:
                    raise SchemError(
                        "no sample found; pass a path or set SCHEM_SAMPLE=/path/to/mansin-medieval-ub7ndx24.litematic"
                    )
            for line in verify_golden(target, args.golden):
                print(line)
            return 0

        if args.command == "cross-check":
            cli = args.cli or discover_rust_cli()
            if cli is None:
                raise SchemError("schem-cli not found; build `cargo build -p schem-cli` in rust/ or set SCHEM_CLI")
            for line in cross_check_with_cli(args.fixtures_dir, cli):
                print(line)
            return 0
    except (SchemError, OSError, gzip.BadGzipFile, zlib.error, struct.error, UnicodeError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
