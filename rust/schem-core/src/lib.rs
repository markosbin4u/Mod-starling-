//! Game-independent schematic engine for Starling Mods (Stage 1–2).
//!
//! Adapted from the MIT-licensed `core.rs` of the Litematica Horizon port /
//! Horizonmatica (see `LICENSE` and `NOTICE`). The auto-build `printer` planner is
//! intentionally omitted from this workshop crate: parsing, transforms, placements,
//! material lists, layer reports, and verification do not place blocks automatically.

#![forbid(unsafe_code)]

pub mod area {
    //! The area selection's corners: the block positions they may take, and the box's size and
    //! volume, computed wide and checked so no corner pair can overflow.

    /// The block positions Minecraft can address: a packed `BlockPos` holds x and z in 26 bits and
    /// y in 12 (the world border, at most 29,999,984 out, lies well inside).
    pub const MIN_XZ: i32 = -(1 << 25);
    pub const MAX_XZ: i32 = (1 << 25) - 1;
    pub const MIN_Y: i32 = -(1 << 11);
    pub const MAX_Y: i32 = (1 << 11) - 1;

    const MIN: [i32; 3] = [MIN_XZ, MIN_Y, MIN_XZ];
    const MAX: [i32; 3] = [MAX_XZ, MAX_Y, MAX_XZ];

    /// `Err` names the first coordinate of `c` outside the positions a world can have.
    pub fn check_corner(c: [i32; 3]) -> Result<[i32; 3], String> {
        for k in 0..3 {
            if !(MIN[k]..=MAX[k]).contains(&c[k]) {
                return Err(format!("{} must be {} to {}, not {}", ["x", "y", "z"][k], MIN[k], MAX[k], c[k]));
            }
        }
        Ok(c)
    }

    /// `c` moved into the positions a world can have (the selection tool's wheel stops at the edge).
    pub fn clamp_corner(c: [i32; 3]) -> [i32; 3] {
        [0, 1, 2].map(|k| c[k].clamp(MIN[k], MAX[k]))
    }

    /// `c` plus `d` along each axis, stopped at the edge of the positions a world can have.
    pub fn offset_corner(c: [i32; 3], d: [i32; 3]) -> [i32; 3] {
        clamp_corner([0, 1, 2].map(|k| c[k].saturating_add(d[k])))
    }

    /// The box from `a` to `b` (both included, either order) in blocks along each axis, or `None`
    /// when a side doesn't fit an `i32`.
    pub fn size(a: [i32; 3], b: [i32; 3]) -> Option<[i32; 3]> {
        let mut out = [0; 3];
        for k in 0..3 {
            let d = (i64::from(a[k]) - i64::from(b[k])).abs() + 1;
            out[k] = i32::try_from(d).ok()?;
        }
        Some(out)
    }

    /// The number of blocks in a box of `size`, or `None` when a side isn't positive or the
    /// product doesn't fit a `u64`.
    pub fn volume(size: [i32; 3]) -> Option<u64> {
        size.iter().try_fold(1u64, |v, &s| v.checked_mul(u64::try_from(s).ok().filter(|&s| s > 0)?))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn corners_inside_the_world_pass() {
            assert_eq!(check_corner([0, 64, 0]), Ok([0, 64, 0]));
            assert!(check_corner([MIN_XZ, MIN_Y, MIN_XZ]).is_ok());
            assert!(check_corner([MAX_XZ, MAX_Y, MAX_XZ]).is_ok());
            assert!(check_corner([29_999_984, -64, -29_999_984]).is_ok());
        }

        #[test]
        fn corners_outside_the_world_fail() {
            assert!(check_corner([i32::MIN, 0, 0]).unwrap_err().starts_with("x "));
            assert!(check_corner([i32::MAX, 0, 0]).is_err());
            assert!(check_corner([MAX_XZ + 1, 0, 0]).is_err());
            assert!(check_corner([MIN_XZ - 1, 0, 0]).is_err());
            assert!(check_corner([0, MAX_Y + 1, 0]).unwrap_err().starts_with("y "));
            assert!(check_corner([0, MIN_Y - 1, 0]).is_err());
            assert!(check_corner([0, 0, i32::MIN]).unwrap_err().starts_with("z "));
        }

        #[test]
        fn size_of_ordinary_boxes() {
            assert_eq!(size([0, 0, 0], [0, 0, 0]), Some([1, 1, 1]));
            assert_eq!(size([5, 70, -3], [-4, 60, 2]), Some([10, 11, 6]));
            assert_eq!(size([-4, 60, 2], [5, 70, -3]), Some([10, 11, 6]));
        }

        #[test]
        fn size_at_the_i32_extremes_does_not_overflow() {
            // The reported case: corner 1 at i32::MIN, corner 2 at i32::MAX.
            assert_eq!(size([i32::MIN, 0, 0], [i32::MAX, 0, 0]), None);
            assert_eq!(size([0, i32::MIN, 0], [0, i32::MAX, 0]), None);
            assert_eq!(size([0, 0, i32::MAX], [0, 0, i32::MIN]), None);
            // The widest that still fits: 2^31 - 1 blocks.
            assert_eq!(size([0, 0, 0], [i32::MAX - 1, 0, 0]), Some([i32::MAX, 1, 1]));
            assert_eq!(size([-1, 0, 0], [i32::MAX - 1, 0, 0]), None);
            assert_eq!(size([i32::MIN, 0, 0], [i32::MIN, 0, 0]), Some([1, 1, 1]));
        }

        #[test]
        fn size_across_the_whole_world_fits() {
            let s = size([MIN_XZ, MIN_Y, MIN_XZ], [MAX_XZ, MAX_Y, MAX_XZ]).unwrap();
            assert_eq!(s, [1 << 26, 1 << 12, 1 << 26]);
        }

        #[test]
        fn volume_is_checked() {
            assert_eq!(volume([1, 1, 1]), Some(1));
            assert_eq!(volume([10, 11, 6]), Some(660));
            assert_eq!(volume([i32::MAX, i32::MAX, 2]), Some(2 * (i32::MAX as u64).pow(2)));
            // 2^26 * 2^12 * 2^26 = 2^64: the whole world is one past u64.
            assert_eq!(volume([1 << 26, 1 << 12, 1 << 26]), None);
            assert_eq!(volume([i32::MAX, i32::MAX, i32::MAX]), None);
            assert_eq!(volume([0, 1, 1]), None);
            assert_eq!(volume([-1, 1, 1]), None);
        }

        #[test]
        fn offsets_stop_at_the_edge() {
            assert_eq!(offset_corner([1, 2, 3], [1, -1, 0]), [2, 1, 3]);
            assert_eq!(offset_corner([MAX_XZ, 0, 0], [5, 0, 0]), [MAX_XZ, 0, 0]);
            assert_eq!(offset_corner([0, MIN_Y, 0], [0, i32::MIN, 0]), [0, MIN_Y, 0]);
            assert_eq!(offset_corner([0, 0, i32::MAX], [0, 0, i32::MAX]), [0, 0, MAX_XZ]);
            assert_eq!(clamp_corner([i32::MIN, i32::MAX, 7]), [MIN_XZ, MAX_Y, 7]);
        }
    }
}
pub mod bitarray {
    //! `LitematicaBitArray`: fixed-width entries packed LSB-first into longs. Unlike vanilla's
    //! 1.16+ chunk storage, an entry may span two longs.

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct BitArray {
        longs: Vec<u64>,
        bits: u32,
        mask: u64,
        len: u64,
    }

    impl BitArray {
        /// Bits per entry for a palette of `palette_len` entries: `max(2, ceil(log2(n)))`.
        pub fn bits_for(palette_len: usize) -> u32 {
            let n = palette_len.max(1) as u32;
            (u32::BITS - (n - 1).leading_zeros()).max(2)
        }

        pub fn new(bits: u32, len: u64) -> Self {
            let bits = bits.clamp(1, 32);
            let longs = (len * u64::from(bits)).div_ceil(64).max(1) as usize;
            Self { longs: vec![0; longs], bits, mask: (1u64 << bits) - 1, len }
        }

        /// Wraps a file's long array; fails when it is too short for `len` entries.
        pub fn from_longs(longs: &[i64], bits: u32, len: u64) -> Result<Self, String> {
            let bits = bits.clamp(1, 32);
            let need = (len * u64::from(bits)).div_ceil(64) as usize;
            if longs.len() < need {
                return Err(format!("BlockStates holds {} longs, {need} needed", longs.len()));
            }
            Ok(Self {
                longs: longs.iter().map(|&v| v as u64).collect(),
                bits,
                mask: (1u64 << bits) - 1,
                len,
            })
        }

        /// Like `from_longs`, but keeps the file's array (no copy).
        pub fn from_vec(longs: Vec<i64>, bits: u32, len: u64) -> Result<Self, String> {
            let bits = bits.clamp(1, 32);
            let need = (len * u64::from(bits)).div_ceil(64) as usize;
            if longs.len() < need {
                return Err(format!("BlockStates holds {} longs, {need} needed", longs.len()));
            }
            // Same size and alignment: the collect reuses the allocation.
            let longs: Vec<u64> = longs.into_iter().map(|v| v as u64).collect();
            Ok(Self { longs, bits, mask: (1u64 << bits) - 1, len })
        }

        pub fn len(&self) -> u64 {
            self.len
        }
        pub fn is_empty(&self) -> bool {
            self.len == 0
        }
        pub fn bits(&self) -> u32 {
            self.bits
        }
        pub fn longs(&self) -> &[u64] {
            &self.longs
        }

        pub fn get(&self, index: u64) -> u32 {
            debug_assert!(index < self.len);
            let bits = u64::from(self.bits);
            let start = index * bits;
            let start_long = (start >> 6) as usize;
            let end_long = (((index + 1) * bits - 1) >> 6) as usize;
            let offset = (start & 63) as u32;
            if start_long == end_long {
                ((self.longs[start_long] >> offset) & self.mask) as u32
            } else {
                let end_offset = 64 - offset;
                (((self.longs[start_long] >> offset) | (self.longs[end_long] << end_offset)) & self.mask)
                    as u32
            }
        }

        /// Repacks every entry into `bits` bits each (more than now; fewer or the same does nothing).
        pub fn widen(&mut self, bits: u32) {
            let bits = bits.clamp(1, 32);
            if bits <= self.bits {
                return;
            }
            let mut wide = Self::new(bits, self.len);
            for i in 0..self.len {
                let v = self.get(i);
                if v != 0 {
                    wide.set(i, v);
                }
            }
            *self = wide;
        }

        pub fn set(&mut self, index: u64, value: u32) {
            debug_assert!(index < self.len);
            let value = u64::from(value) & self.mask;
            let bits = u64::from(self.bits);
            let start = index * bits;
            let start_long = (start >> 6) as usize;
            let end_long = (((index + 1) * bits - 1) >> 6) as usize;
            let offset = (start & 63) as u32;
            self.longs[start_long] = (self.longs[start_long] & !(self.mask << offset)) | (value << offset);
            if start_long != end_long {
                let end_offset = 64 - offset;
                let j = self.bits - end_offset;
                self.longs[end_long] = (self.longs[end_long] >> j << j) | (value >> end_offset);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn bits_per_entry() {
            assert_eq!(BitArray::bits_for(1), 2);
            assert_eq!(BitArray::bits_for(2), 2);
            assert_eq!(BitArray::bits_for(4), 2);
            assert_eq!(BitArray::bits_for(5), 3);
            assert_eq!(BitArray::bits_for(17), 5);
            assert_eq!(BitArray::bits_for(256), 8);
            assert_eq!(BitArray::bits_for(257), 9);
        }

        #[test]
        fn entries_spanning_two_longs_round_trip() {
            // 5 bits: entry 12 covers bits 60..65, across the first two longs.
            let mut a = BitArray::new(5, 100);
            for i in 0..100 {
                a.set(i, (i * 7 % 31) as u32);
            }
            for i in 0..100 {
                assert_eq!(a.get(i), (i * 7 % 31) as u32, "entry {i}");
            }
            let longs: Vec<i64> = a.longs().iter().map(|&v| v as i64).collect();
            let b = BitArray::from_longs(&longs, 5, 100).unwrap();
            assert_eq!(a, b);
        }

        #[test]
        fn widening_keeps_every_entry() {
            let mut a = BitArray::new(2, 1000);
            for i in 0..1000 {
                a.set(i, (i % 4) as u32);
            }
            a.widen(7);
            assert_eq!(a.bits(), 7);
            for i in 0..1000 {
                assert_eq!(a.get(i), (i % 4) as u32, "entry {i}");
            }
            a.set(999, 100);
            assert_eq!(a.get(999), 100);
            assert_eq!(a.get(998), 2);
            a.widen(3); // narrower: nothing changes
            assert_eq!(a.bits(), 7);
        }

        #[test]
        fn overwriting_keeps_neighbours() {
            let mut a = BitArray::new(3, 50);
            for i in 0..50 {
                a.set(i, 7);
            }
            a.set(21, 0); // bits 63..66, spanning
            assert_eq!(a.get(20), 7);
            assert_eq!(a.get(21), 0);
            assert_eq!(a.get(22), 7);
        }
    }
}
pub mod formats {
    //! The schematic formats besides `.litematic`, read into the same [`Schematic`]:
    //!
    //! - Sponge `.schem` v1–v3 (WorldEdit, FAWE, Amulet, Axiom): a palette of state strings and
    //!   varint indices.
    //! - Vanilla structure `.nbt` (structure blocks, datapacks): a palette and a list of blocks;
    //!   cells not listed are `structure_void` (left alone).
    //! - MCEdit / old WorldEdit `.schematic`: 1.12 numeric ids and data values, mapped to 1.13 states
    //!   with vanilla's flattening table, plus what the old format kept elsewhere (door halves, tall
    //!   plants, skull and bed types, banner colours, double chests, snowy grass).
    //!
    //! The states come out in the file's own Minecraft version ([`Schematic::data_version`]); the
    //! game side brings them up to date with Horizon's data fixer.

    use crate::nbt::{self, Tag};
    use crate::bitarray::BitArray;
    use crate::schematic::{BlockState, MAX_UNPACKED, MAX_VOLUME, Metadata, Region, Schematic, read_state, vec3};
    use std::collections::{BTreeMap, HashMap};
    use std::sync::OnceLock;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Format {
        Litematic,
        Sponge(u8),
        Structure,
        McEdit,
    }

    impl Format {
        pub fn name(self) -> String {
            match self {
                Format::Litematic => "Litematica".into(),
                Format::Sponge(v) => format!("Sponge v{v} (.schem)"),
                Format::Structure => "structure (.nbt)".into(),
                Format::McEdit => "MCEdit (.schematic, 1.12)".into(),
            }
        }
    }

    /// File endings the schematics folder is listed for.
    pub const EXTENSIONS: &[&str] = &[".litematic", ".schem", ".schematic", ".nbt"];

    /// The version the MCEdit table's states belong to: right at the flattening (1.13).
    pub const FLATTENED_DATA_VERSION: i64 = 1450;
    /// Sponge v1 has no DataVersion; it was written by WorldEdit for 1.13.
    const SPONGE_V1_DATA_VERSION: i64 = 1519;
    /// Structure files from before 1.9 had none either (their names are 1.12's).
    const OLD_STRUCTURE_DATA_VERSION: i64 = 1343;

    /// Reads any supported file, telling the format by its contents (not its name).
    pub fn load(bytes: &[u8]) -> Result<(Schematic, Format), String> {
        load_with_limit(bytes, MAX_UNPACKED)
    }

    /// [`load`], with a caller-chosen unpacked NBT cap (phones use tens of MiB, not GiB).
    pub fn load_with_limit(bytes: &[u8], max_unpacked: usize) -> Result<(Schematic, Format), String> {
        from_root(nbt::read_file_bytes(bytes, max_unpacked)?)
    }

    /// [`load_with_limit`], always through the dependency-free [`crate::inflate`] reader.
    pub fn load_pure(bytes: &[u8], max_unpacked: usize) -> Result<(Schematic, Format), String> {
        from_root(nbt::read_file_bytes_pure(bytes, max_unpacked)?)
    }

    /// Parses an already-decoded NBT root of any supported format and checks its extent.
    pub fn from_root(root: Tag) -> Result<(Schematic, Format), String> {
        let format = detect(&root).ok_or("not a schematic (unknown format)")?;
        let schematic = match format {
            Format::Litematic => Schematic::from_nbt(root)?,
            Format::Sponge(v) => sponge(sponge_root(&root), v)?,
            Format::Structure => structure(&root)?,
            Format::McEdit => mcedit(&root)?,
        };
        schematic.check_extent()?;
        Ok((schematic, format))
    }

    fn sponge_root(root: &Tag) -> &Tag {
        root.get("Schematic").filter(|t| t.compound().is_some()).unwrap_or(root)
    }

    /// What a file is, without keeping its blocks (shown before loading it).
    #[derive(Clone, Debug)]
    pub struct Summary {
        pub name: String,
        pub author: String,
        pub format: Format,
        pub size: [i32; 3],
        pub blocks: u64,
        pub regions: usize,
    }

    /// Reads what a file is. A `.litematic` tells it in its metadata, so its block arrays are
    /// skipped; other files (and a `.litematic` without a block count) are read in full.
    pub fn summary(bytes: &[u8]) -> Result<Summary, String> {
        let light = nbt::read_file_bytes_light(bytes, MAX_UNPACKED)?;
        if detect(&light) == Some(Format::Litematic) {
            let m = light.get("Metadata");
            let text = |k: &str| m.and_then(|m| m.get(k)).and_then(Tag::str).unwrap_or("").to_string();
            let blocks = m.and_then(|m| m.get("TotalBlocks")).and_then(Tag::int).unwrap_or(0);
            let regions = light.get("Regions").and_then(Tag::compound);
            if blocks > 0
                && let Some(regions) = regions
            {
                let mut lo = [i32::MAX; 3];
                let mut hi = [i32::MIN; 3];
                for r in regions.values() {
                    let (Some(p), Some(s)) = (vec3(r.get("Position")), vec3(r.get("Size"))) else { continue };
                    for i in 0..3 {
                        let end = p[i] + if s[i] >= 0 { s[i] - 1 } else { s[i] + 1 };
                        lo[i] = lo[i].min(p[i].min(end));
                        hi[i] = hi[i].max(p[i].max(end));
                    }
                }
                if lo[0] <= hi[0] {
                    return Ok(Summary {
                        name: text("Name"),
                        author: text("Author"),
                        format: Format::Litematic,
                        size: [0, 1, 2].map(|i| hi[i] - lo[i] + 1),
                        blocks: blocks as u64,
                        regions: regions.len(),
                    });
                }
            }
        }
        drop(light);
        let (s, format) = load(bytes)?;
        let (lo, hi) = s.bounds();
        Ok(Summary {
            name: s.metadata.name.clone(),
            author: s.metadata.author.clone(),
            format,
            size: [0, 1, 2].map(|i| hi[i] - lo[i] + 1),
            blocks: if s.metadata.total_blocks > 0 { s.metadata.total_blocks as u64 } else { s.block_count() },
            regions: s.regions.len(),
        })
    }

    pub fn detect(root: &Tag) -> Option<Format> {
        if root.get("Regions").is_some() {
            return Some(Format::Litematic);
        }
        let s = sponge_root(root);
        if s.get("Blocks").and_then(Tag::compound).is_some() && s.get("Width").is_some() {
            return Some(Format::Sponge(3));
        }
        if s.get("BlockData").is_some() && s.get("Palette").is_some() {
            let v = s.get("Version").and_then(Tag::int).unwrap_or(1);
            return Some(Format::Sponge(v.clamp(1, 2) as u8));
        }
        if matches!(root.get("Blocks"), Some(Tag::ByteArray(_))) {
            return Some(Format::McEdit);
        }
        if root.get("blocks").is_some() && root.get("size").is_some() {
            return Some(Format::Structure);
        }
        None
    }

    // ---------------------------------------------------------------- shared

    fn dims(t: &Tag) -> Result<[i32; 3], String> {
        // Shorts in the file, but unsigned.
        let d = |k: &str| {
            t.get(k)
                .and_then(Tag::int)
                .map(|v| if v < 0 { v + 65536 } else { v } as i32)
                .ok_or_else(|| format!("no {k}"))
        };
        let size = [d("Width")?, d("Height")?, d("Length")?];
        check_volume(size)?;
        Ok(size)
    }

    fn check_volume(size: [i32; 3]) -> Result<u64, String> {
        if size.iter().any(|&v| v <= 0) {
            return Err(format!("empty size {size:?}"));
        }
        match crate::area::volume(size) {
            Some(volume) if volume <= MAX_VOLUME => Ok(volume),
            _ => Err(format!("too large ({size:?})")),
        }
    }

    fn ints(t: Option<&Tag>) -> Option<Vec<i64>> {
        match t? {
            Tag::IntArray(v) => Some(v.iter().map(|&i| i.into()).collect()),
            Tag::List(items) => items.iter().map(Tag::int).collect(),
            _ => None,
        }
    }

    fn pos3(t: Option<&Tag>) -> Option<[i32; 3]> {
        let v = ints(t)?;
        (v.len() == 3).then(|| [v[0] as i32, v[1] as i32, v[2] as i32])
    }

    /// Litematica's cell order: x fastest, then z, then y (Sponge and MCEdit use the same).
    fn cell(size: [i32; 3], p: [i32; 3]) -> usize {
        ((p[1] * size[2] + p[2]) * size[0] + p[0]) as usize
    }

    fn finish(name: String, author: String, data_version: i64, region: Region) -> Schematic {
        let total_blocks = region.block_count() as i64;
        let metadata = Metadata {
            name,
            author,
            region_count: 1,
            total_volume: region.volume() as i64,
            total_blocks,
            enclosing_size: region.size,
            ..Metadata::default()
        };
        Schematic { version: 0, data_version, metadata, regions: vec![region] }
    }

    /// A palette built cell by cell, with air at 0.
    struct Palette {
        states: Vec<BlockState>,
        index: HashMap<BlockState, u32>,
    }

    impl Palette {
        fn new() -> Self {
            let air = BlockState::air();
            Self { states: vec![air.clone()], index: HashMap::from([(air, 0)]) }
        }
        fn id(&mut self, s: BlockState) -> u32 {
            if s.is_air() {
                return 0;
            }
            if let Some(&i) = self.index.get(&s) {
                return i;
            }
            let i = self.states.len() as u32;
            self.states.push(s.clone());
            self.index.insert(s, i);
            i
        }
    }

    // ---------------------------------------------------------------- Sponge

    fn sponge(s: &Tag, version: u8) -> Result<Schematic, String> {
        let size = dims(s)?;
        let volume = check_volume(size)? as usize;
        let (palette_tag, data_tag, entities_tag) = if version >= 3 {
            let b = s.get("Blocks").ok_or("no Blocks")?;
            (b.get("Palette"), b.get("Data"), b.get("BlockEntities"))
        } else {
            (s.get("Palette"), s.get("BlockData"), s.get("BlockEntities").or_else(|| s.get("TileEntities")))
        };
        let file_palette = palette_tag.and_then(Tag::compound).ok_or("no Palette")?;
        let mut palette = Palette::new();
        let mut remap: HashMap<i64, u32> = HashMap::new();
        for (text, idx) in file_palette {
            let idx = idx.int().ok_or("palette index is not a number")?;
            let state = BlockState::parse(text).ok_or_else(|| format!("bad palette entry {text}"))?;
            remap.insert(idx, palette.id(state));
        }
        let Some(Tag::ByteArray(data)) = data_tag else { return Err("no block data".into()) };
        // The palette is known up front: cells go straight into an array of its width.
        let mut blocks = BitArray::new(BitArray::bits_for(palette.states.len()), volume as u64);
        let mut bytes = data.iter().map(|&b| b as u8);
        for i in 0..volume as u64 {
            // Unsigned LEB128 varints.
            let mut value = 0i64;
            let mut shift = 0;
            loop {
                let b = bytes.next().ok_or("block data ends early")?;
                value |= i64::from(b & 0x7F) << shift;
                if b & 0x80 == 0 {
                    break;
                }
                shift += 7;
                if shift > 35 {
                    return Err("bad varint in block data".into());
                }
            }
            let id = *remap.get(&value).ok_or_else(|| format!("block data names palette entry {value}"))?;
            if id != 0 {
                blocks.set(i, id);
            }
        }
        let block_entities = entities_tag
            .and_then(Tag::list)
            .unwrap_or(&[])
            .iter()
            .filter_map(|t| Some((pos3(t.get("Pos"))?, t.clone())))
            .collect();
        let meta = s.get("Metadata");
        let text = |k: &str| meta.and_then(|m| m.get(k)).and_then(Tag::str).unwrap_or("").to_string();
        let data_version = s.get("DataVersion").and_then(Tag::int).unwrap_or(SPONGE_V1_DATA_VERSION);
        let region = Region::from_bits("Main", size, palette.states, blocks, block_entities);
        Ok(finish(text("Name"), text("Author"), data_version, region))
    }

    // ---------------------------------------------------------------- vanilla structure

    fn structure(root: &Tag) -> Result<Schematic, String> {
        let size = pos3(root.get("size")).ok_or("no size")?;
        let volume = check_volume(size)? as usize;
        let file_palette = match root.get("palette").and_then(Tag::list) {
            Some(p) => p,
            // Shipwrecks and the like keep several palettes to pick from: the first one.
            None => root
                .get("palettes")
                .and_then(Tag::list)
                .and_then(|p| p.first())
                .and_then(Tag::list)
                .ok_or("no palette")?,
        };
        let mut palette = Palette::new();
        let remap: Vec<u32> =
            file_palette.iter().map(|t| read_state(t).map(|s| palette.id(s))).collect::<Result<_, _>>()?;
        // Cells the file doesn't list are left alone when placed.
        let void = palette.id(BlockState::new("minecraft:structure_void", &[]));
        let mut indices = vec![void; volume];
        let mut block_entities = Vec::new();
        for b in root.get("blocks").and_then(Tag::list).unwrap_or(&[]) {
            let Some(p) = pos3(b.get("pos")) else { continue };
            if (0..3).any(|i| p[i] < 0 || p[i] >= size[i]) {
                continue;
            }
            let Some(&id) = b.get("state").and_then(Tag::int).and_then(|i| remap.get(i as usize)) else { continue };
            indices[cell(size, p)] = id;
            if let Some(nbt) = b.get("nbt") {
                block_entities.push((p, nbt.clone()));
            }
        }
        let data_version = root.get("DataVersion").and_then(Tag::int).unwrap_or(OLD_STRUCTURE_DATA_VERSION);
        let author = root.get("author").and_then(Tag::str).unwrap_or("").to_string();
        let region = Region::from_indices("Main", size, palette.states, &indices, block_entities);
        Ok(finish(String::new(), author, data_version, region))
    }

    // ---------------------------------------------------------------- MCEdit

    struct Legacy {
        exact: HashMap<u32, (String, BTreeMap<String, String>)>,
        /// A block id's first registered state: ids without their own line use it.
        first: HashMap<u32, u32>,
    }

    fn legacy() -> &'static Legacy {
        static TABLE: OnceLock<Legacy> = OnceLock::new();
        TABLE.get_or_init(|| {
            let mut exact = HashMap::new();
            let mut first = HashMap::new();
            for line in crate::legacy_blocks::TABLE.lines() {
                if line.starts_with('#') || line.is_empty() {
                    continue;
                }
                let mut f = line.split('\t');
                let (Some(id), Some(name)) = (f.next().and_then(|v| v.trim().parse::<u32>().ok()), f.next()) else { continue };
                let props = f
                    .next()
                    .unwrap_or("")
                    .split(';')
                    .filter_map(|kv| kv.split_once('='))
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect();
                first.entry(id >> 4).or_insert(id);
                exact.insert(id, (name.to_string(), props));
            }
            Legacy { exact, first }
        })
    }

    /// The 1.13 state of a 1.12 `blockId << 4 | data`.
    pub fn legacy_state(id: u32) -> BlockState {
        let t = legacy();
        match t.exact.get(&id).or_else(|| t.first.get(&(id >> 4)).and_then(|f| t.exact.get(f))) {
            Some((name, properties)) => BlockState { name: name.clone(), properties: properties.clone() },
            None => BlockState::air(),
        }
    }

    const COLORS: [&str; 16] = [
        "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan",
        "purple", "blue", "brown", "green", "red", "black",
    ];

    fn recolor(name: &str, color: &str) -> String {
        let rest = name.strip_prefix("minecraft:").unwrap_or(name);
        let rest = COLORS
            .iter()
            .filter(|c| rest.starts_with(&format!("{c}_")))
            .max_by_key(|c| c.len())
            .map_or(rest, |c| &rest[c.len() + 1..]);
        format!("minecraft:{color}_{rest}")
    }

    /// The skull from the old skull block (its kind and rotation were in the block entity).
    fn skull(state: &BlockState, be: Option<&Tag>) -> BlockState {
        const KINDS: [(&str, &str); 6] = [
            ("skeleton_skull", "skeleton_wall_skull"),
            ("wither_skeleton_skull", "wither_skeleton_wall_skull"),
            ("zombie_head", "zombie_wall_head"),
            ("player_head", "player_wall_head"),
            ("creeper_head", "creeper_wall_head"),
            ("dragon_head", "dragon_wall_head"),
        ];
        let kind = be.and_then(|t| t.get("SkullType")).and_then(Tag::int).unwrap_or(0).clamp(0, 5) as usize;
        match state.prop("facing") {
            Some(f @ ("north" | "south" | "west" | "east")) => {
                BlockState::new(&format!("minecraft:{}", KINDS[kind].1), &[("facing", f)])
            }
            _ => {
                let rot = be.and_then(|t| t.get("Rot")).and_then(Tag::int).unwrap_or(0).rem_euclid(16).to_string();
                BlockState::new(&format!("minecraft:{}", KINDS[kind].0), &[("rotation", &rot)])
            }
        }
    }

    const TALL_PLANTS: [&str; 6] = [
        "minecraft:sunflower",
        "minecraft:lilac",
        "minecraft:tall_grass",
        "minecraft:large_fern",
        "minecraft:rose_bush",
        "minecraft:peony",
    ];

    fn clockwise(facing: &str) -> Option<[i32; 3]> {
        Some(match facing {
            "north" => [1, 0, 0],
            "east" => [0, 0, 1],
            "south" => [-1, 0, 0],
            "west" => [0, 0, -1],
            _ => return None,
        })
    }

    fn mcedit(root: &Tag) -> Result<Schematic, String> {
        let size = dims(root)?;
        let volume = check_volume(size)? as usize;
        let Some(Tag::ByteArray(blocks)) = root.get("Blocks") else { return Err("no Blocks".into()) };
        let Some(Tag::ByteArray(data)) = root.get("Data") else { return Err("no Data".into()) };
        if blocks.len() < volume || data.len() < volume {
            return Err("Blocks or Data shorter than the size says".into());
        }
        let add = match root.get("AddBlocks") {
            Some(Tag::ByteArray(a)) => a.as_slice(),
            _ => &[],
        };
        let mut entities: HashMap<[i32; 3], Tag> = HashMap::new();
        for t in root.get("TileEntities").and_then(Tag::list).unwrap_or(&[]) {
            if let (Some(x), Some(y), Some(z)) =
                (t.get("x").and_then(Tag::int), t.get("y").and_then(Tag::int), t.get("z").and_then(Tag::int))
            {
                entities.insert([x as i32, y as i32, z as i32], t.clone());
            }
        }
        let mut states: Vec<BlockState> = Vec::with_capacity(volume);
        for y in 0..size[1] {
            for z in 0..size[2] {
                for x in 0..size[0] {
                    let i = cell(size, [x, y, z]);
                    let mut id = u32::from(blocks[i] as u8);
                    if let Some(&a) = add.get(i >> 1) {
                        let a = a as u8;
                        id |= u32::from(if i & 1 == 0 { a & 0x0F } else { a >> 4 }) << 8;
                    }
                    let mut s = legacy_state(id << 4 | u32::from(data[i] as u8 & 0x0F));
                    let be = entities.get(&[x, y, z]);
                    if s.name == "%%FILTER_ME%%" {
                        s = skull(&s, be);
                    } else if s.name.ends_with("_bed")
                        && let Some(c) = be.and_then(|t| t.get("color")).and_then(Tag::int)
                    {
                        s.name = recolor(&s.name, COLORS[c.clamp(0, 15) as usize]);
                    } else if s.name.ends_with("_banner")
                        && let Some(base) = be.and_then(|t| t.get("Base")).and_then(Tag::int)
                    {
                        // Dye damage: 0 is black, 15 white.
                        s.name = recolor(&s.name, COLORS[15 - base.clamp(0, 15) as usize]);
                    }
                    states.push(s);
                }
            }
        }
        fix_legacy(size, &mut states);
        let mut palette = Palette::new();
        let indices: Vec<u32> = states.into_iter().map(|s| palette.id(s)).collect();
        let block_entities = entities.into_iter().collect();
        let region = Region::from_indices("Main", size, palette.states, &indices, block_entities);
        Ok(finish(String::new(), String::new(), FLATTENED_DATA_VERSION, region))
    }

    /// What 1.12 worked out from neighbours when it read a block: the upper half of a door has
    /// the lower half's facing (and the lower the upper's hinge), a tall plant's upper half is the
    /// lower's plant, grass under snow is snowy, and two chests side by side are one double chest.
    fn fix_legacy(size: [i32; 3], states: &mut [BlockState]) {
        let at = |p: [i32; 3]| (0..3).all(|i| p[i] >= 0 && p[i] < size[i]).then(|| cell(size, p));
        let mut changes: Vec<(usize, BlockState)> = Vec::new();
        for y in 0..size[1] {
            for z in 0..size[2] {
                for x in 0..size[0] {
                    let i = cell(size, [x, y, z]);
                    let s = &states[i];
                    let below = at([x, y - 1, z]).map(|j| &states[j]);
                    let above = at([x, y + 1, z]).map(|j| &states[j]);
                    if s.name.ends_with("_door") && s.prop("half") == Some("upper") {
                        if let Some(lower) = below.filter(|b| b.name == s.name && b.prop("half") == Some("lower")) {
                            let mut up = s.clone();
                            let mut low = lower.clone();
                            for k in ["facing", "open"] {
                                if let Some(v) = lower.prop(k) {
                                    up.properties.insert(k.into(), v.into());
                                }
                            }
                            for k in ["hinge", "powered"] {
                                if let Some(v) = s.prop(k) {
                                    low.properties.insert(k.into(), v.into());
                                }
                            }
                            changes.push((i, up));
                            changes.push((cell(size, [x, y - 1, z]), low));
                        }
                    } else if TALL_PLANTS.contains(&s.name.as_str()) && s.prop("half") == Some("upper") {
                        if let Some(lower) = below.filter(|b| TALL_PLANTS.contains(&b.name.as_str())) {
                            let mut up = s.clone();
                            up.name = lower.name.clone();
                            changes.push((i, up));
                        }
                    } else if matches!(s.name.as_str(), "minecraft:grass_block" | "minecraft:podzol" | "minecraft:mycelium") {
                        let snowy = above.is_some_and(|a| matches!(a.name.as_str(), "minecraft:snow" | "minecraft:snow_block"));
                        let mut n = s.clone();
                        n.properties.insert("snowy".into(), snowy.to_string());
                        changes.push((i, n));
                    } else if matches!(s.name.as_str(), "minecraft:chest" | "minecraft:trapped_chest")
                        && let Some(facing) = s.prop("facing")
                        && let Some(cw) = clockwise(facing)
                    {
                        let same = |d: [i32; 3]| {
                            at([x + d[0], y, z + d[2]])
                                .is_some_and(|j| states[j].name == s.name && states[j].prop("facing") == Some(facing))
                        };
                        let t = if same(cw) {
                            "left"
                        } else if same(cw.map(|v| -v)) {
                            "right"
                        } else {
                            "single"
                        };
                        let mut n = s.clone();
                        n.properties.insert("type".into(), t.into());
                        changes.push((i, n));
                    }
                }
            }
        }
        for (i, s) in changes {
            states[i] = s;
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn compound(entries: Vec<(&str, Tag)>) -> Tag {
            Tag::Compound(entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
        }

        #[test]
        fn sponge_v2_and_v3() {
            // 2x1x2: stone, air / stairs, stone; index 128 needs a two-byte varint.
            let mut palette = vec![
                ("minecraft:stone", Tag::Int(0)),
                ("minecraft:air", Tag::Int(1)),
                ("minecraft:oak_stairs[facing=east,half=bottom]", Tag::Int(128)),
            ];
            let data = vec![0i8, 1, -128, 1, 0];
            let v2 = compound(vec![
                ("Version", Tag::Int(2)),
                ("DataVersion", Tag::Int(3465)),
                ("Width", Tag::Short(2)),
                ("Height", Tag::Short(1)),
                ("Length", Tag::Short(2)),
                ("Palette", compound(palette.clone())),
                ("BlockData", Tag::ByteArray(data.clone())),
            ]);
            let (s, f) = load(&nbt::write_gzip("Schematic", &v2)).unwrap();
            assert_eq!(f, Format::Sponge(2));
            assert_eq!(s.data_version, 3465);
            let r = &s.regions[0];
            assert_eq!(r.state([0, 0, 0]).name, "minecraft:stone");
            assert!(r.state([1, 0, 0]).is_air());
            assert_eq!(r.state([0, 0, 1]).prop("facing"), Some("east"));
            assert_eq!(r.state([1, 0, 1]).name, "minecraft:stone");
            assert_eq!(s.metadata.total_blocks, 3);

            palette.truncate(3);
            let v3 = compound(vec![(
                "Schematic",
                compound(vec![
                    ("Version", Tag::Int(3)),
                    ("DataVersion", Tag::Int(3700)),
                    ("Width", Tag::Short(2)),
                    ("Height", Tag::Short(1)),
                    ("Length", Tag::Short(2)),
                    ("Blocks", compound(vec![("Palette", compound(palette)), ("Data", Tag::ByteArray(data))])),
                ]),
            )]);
            let (s3, f3) = load(&nbt::write_gzip("", &v3)).unwrap();
            assert_eq!(f3, Format::Sponge(3));
            assert_eq!(s3.regions[0].state([0, 0, 1]), r.state([0, 0, 1]));
        }

        #[test]
        fn structure_nbt() {
            let state = |name: &str| compound(vec![("Name", Tag::String(name.into()))]);
            let block = |p: [i32; 3], s: i32| {
                compound(vec![("pos", Tag::List(p.iter().map(|&v| Tag::Int(v)).collect())), ("state", Tag::Int(s))])
            };
            let root = compound(vec![
                ("DataVersion", Tag::Int(3465)),
                ("size", Tag::List(vec![Tag::Int(2), Tag::Int(2), Tag::Int(1)])),
                ("palette", Tag::List(vec![state("minecraft:dirt"), state("minecraft:air")])),
                ("blocks", Tag::List(vec![block([0, 0, 0], 0), block([1, 1, 0], 1)])),
            ]);
            let (s, f) = load(&nbt::write_gzip("", &root)).unwrap();
            assert_eq!(f, Format::Structure);
            let r = &s.regions[0];
            assert_eq!(r.state([0, 0, 0]).name, "minecraft:dirt");
            assert!(r.state([1, 1, 0]).is_air());
            assert!(r.state([1, 0, 0]).is_void(), "unlisted cells are left alone");
            assert_eq!(s.metadata.total_blocks, 1);
        }

        #[test]
        fn mcedit_legacy() {
            // 2 wide, 2 high, 1 long: oak door (lower facing north + upper hinge right),
            // granite and a sunflower's upper half over its lower half.
            let blocks: Vec<i8> = vec![64, -81, 64, -81]; // 175 = double_plant, as i8
            let data: Vec<i8> = vec![3, 0, 9, 8];
            let root = compound(vec![
                ("Width", Tag::Short(2)),
                ("Height", Tag::Short(2)),
                ("Length", Tag::Short(1)),
                ("Materials", Tag::String("Alpha".into())),
                ("Blocks", Tag::ByteArray(blocks)),
                ("Data", Tag::ByteArray(data)),
            ]);
            let (s, f) = load(&nbt::write_gzip("Schematic", &root)).unwrap();
            assert_eq!(f, Format::McEdit);
            assert_eq!(s.data_version, FLATTENED_DATA_VERSION);
            let r = &s.regions[0];
            let lower = r.state([0, 0, 0]);
            let upper = r.state([0, 1, 0]);
            assert_eq!(lower.name, "minecraft:oak_door");
            assert_eq!(upper.prop("half"), Some("upper"));
            assert_eq!(upper.prop("facing"), lower.prop("facing"));
            assert_eq!(lower.prop("hinge"), Some("right"));
            assert_eq!(r.state([1, 0, 0]).name, "minecraft:sunflower");
            assert_eq!(r.state([1, 1, 0]).name, "minecraft:sunflower");
            assert_eq!(r.state([1, 1, 0]).prop("half"), Some("upper"));
            assert_eq!(legacy_state(1 << 4 | 1).name, "minecraft:granite");
            // An id without its own line: the block's first state.
            assert_eq!(legacy_state(1 << 4 | 15).name, "minecraft:stone");
        }

        #[test]
        fn mcedit_chests_and_colors() {
            assert_eq!(recolor("minecraft:red_bed", "light_blue"), "minecraft:light_blue_bed");
            assert_eq!(recolor("minecraft:light_gray_wall_banner", "black"), "minecraft:black_wall_banner");
            // Two chests facing south (data 3) side by side along x.
            let root = compound(vec![
                ("Width", Tag::Short(2)),
                ("Height", Tag::Short(1)),
                ("Length", Tag::Short(1)),
                ("Blocks", Tag::ByteArray(vec![54, 54])),
                ("Data", Tag::ByteArray(vec![3, 3])),
            ]);
            let (s, _) = load(&nbt::write_gzip("Schematic", &root)).unwrap();
            let r = &s.regions[0];
            assert_eq!(r.state([0, 0, 0]).prop("facing"), Some("south"));
            // Facing south, clockwise is west: the chest at x=1 has its partner at x=0 (left).
            assert_eq!(r.state([1, 0, 0]).prop("type"), Some("left"));
            assert_eq!(r.state([0, 0, 0]).prop("type"), Some("right"));
        }
    }
}
mod legacy_blocks {
    //! 1.12 block ids (`blockId << 4 | data`) to 1.13 states, for MCEdit `.schematic` files.
    //! Derived from Horizon's `block_state_data.txt` (generated from vanilla `BlockStateData`).
    //! One line per id: `ID<TAB>name<TAB>props` (props `k=v` joined by `;`). Do not edit.

    pub const TABLE: &str = r#"0	minecraft:air	
16	minecraft:stone	
17	minecraft:granite	
18	minecraft:polished_granite	
19	minecraft:diorite	
20	minecraft:polished_diorite	
21	minecraft:andesite	
22	minecraft:polished_andesite	
32	minecraft:grass_block	snowy=false
48	minecraft:dirt	
49	minecraft:coarse_dirt	
50	minecraft:podzol	snowy=false
64	minecraft:cobblestone	
80	minecraft:oak_planks	
81	minecraft:spruce_planks	
82	minecraft:birch_planks	
83	minecraft:jungle_planks	
84	minecraft:acacia_planks	
85	minecraft:dark_oak_planks	
96	minecraft:oak_sapling	stage=0
97	minecraft:spruce_sapling	stage=0
98	minecraft:birch_sapling	stage=0
99	minecraft:jungle_sapling	stage=0
100	minecraft:acacia_sapling	stage=0
101	minecraft:dark_oak_sapling	stage=0
104	minecraft:oak_sapling	stage=1
105	minecraft:spruce_sapling	stage=1
106	minecraft:birch_sapling	stage=1
107	minecraft:jungle_sapling	stage=1
108	minecraft:acacia_sapling	stage=1
109	minecraft:dark_oak_sapling	stage=1
112	minecraft:bedrock	
128	minecraft:water	level=0
129	minecraft:water	level=1
130	minecraft:water	level=2
131	minecraft:water	level=3
132	minecraft:water	level=4
133	minecraft:water	level=5
134	minecraft:water	level=6
135	minecraft:water	level=7
136	minecraft:water	level=8
137	minecraft:water	level=9
138	minecraft:water	level=10
139	minecraft:water	level=11
140	minecraft:water	level=12
141	minecraft:water	level=13
142	minecraft:water	level=14
143	minecraft:water	level=15
144	minecraft:water	level=0
145	minecraft:water	level=1
146	minecraft:water	level=2
147	minecraft:water	level=3
148	minecraft:water	level=4
149	minecraft:water	level=5
150	minecraft:water	level=6
151	minecraft:water	level=7
152	minecraft:water	level=8
153	minecraft:water	level=9
154	minecraft:water	level=10
155	minecraft:water	level=11
156	minecraft:water	level=12
157	minecraft:water	level=13
158	minecraft:water	level=14
159	minecraft:water	level=15
160	minecraft:lava	level=0
161	minecraft:lava	level=1
162	minecraft:lava	level=2
163	minecraft:lava	level=3
164	minecraft:lava	level=4
165	minecraft:lava	level=5
166	minecraft:lava	level=6
167	minecraft:lava	level=7
168	minecraft:lava	level=8
169	minecraft:lava	level=9
170	minecraft:lava	level=10
171	minecraft:lava	level=11
172	minecraft:lava	level=12
173	minecraft:lava	level=13
174	minecraft:lava	level=14
175	minecraft:lava	level=15
176	minecraft:lava	level=0
177	minecraft:lava	level=1
178	minecraft:lava	level=2
179	minecraft:lava	level=3
180	minecraft:lava	level=4
181	minecraft:lava	level=5
182	minecraft:lava	level=6
183	minecraft:lava	level=7
184	minecraft:lava	level=8
185	minecraft:lava	level=9
186	minecraft:lava	level=10
187	minecraft:lava	level=11
188	minecraft:lava	level=12
189	minecraft:lava	level=13
190	minecraft:lava	level=14
191	minecraft:lava	level=15
192	minecraft:sand	
193	minecraft:red_sand	
208	minecraft:gravel	
224	minecraft:gold_ore	
240	minecraft:iron_ore	
256	minecraft:coal_ore	
272	minecraft:oak_log	axis=y
273	minecraft:spruce_log	axis=y
274	minecraft:birch_log	axis=y
275	minecraft:jungle_log	axis=y
276	minecraft:oak_log	axis=x
277	minecraft:spruce_log	axis=x
278	minecraft:birch_log	axis=x
279	minecraft:jungle_log	axis=x
280	minecraft:oak_log	axis=z
281	minecraft:spruce_log	axis=z
282	minecraft:birch_log	axis=z
283	minecraft:jungle_log	axis=z
284	minecraft:oak_bark	
285	minecraft:spruce_bark	
286	minecraft:birch_bark	
287	minecraft:jungle_bark	
288	minecraft:oak_leaves	check_decay=false;decayable=true
289	minecraft:spruce_leaves	check_decay=false;decayable=true
290	minecraft:birch_leaves	check_decay=false;decayable=true
291	minecraft:jungle_leaves	check_decay=false;decayable=true
292	minecraft:oak_leaves	check_decay=false;decayable=false
293	minecraft:spruce_leaves	check_decay=false;decayable=false
294	minecraft:birch_leaves	check_decay=false;decayable=false
295	minecraft:jungle_leaves	check_decay=false;decayable=false
296	minecraft:oak_leaves	check_decay=true;decayable=true
297	minecraft:spruce_leaves	check_decay=true;decayable=true
298	minecraft:birch_leaves	check_decay=true;decayable=true
299	minecraft:jungle_leaves	check_decay=true;decayable=true
300	minecraft:oak_leaves	check_decay=true;decayable=false
301	minecraft:spruce_leaves	check_decay=true;decayable=false
302	minecraft:birch_leaves	check_decay=true;decayable=false
303	minecraft:jungle_leaves	check_decay=true;decayable=false
304	minecraft:sponge	
305	minecraft:wet_sponge	
320	minecraft:glass	
336	minecraft:lapis_ore	
352	minecraft:lapis_block	
368	minecraft:dispenser	facing=down;triggered=false
369	minecraft:dispenser	facing=up;triggered=false
370	minecraft:dispenser	facing=north;triggered=false
371	minecraft:dispenser	facing=south;triggered=false
372	minecraft:dispenser	facing=west;triggered=false
373	minecraft:dispenser	facing=east;triggered=false
376	minecraft:dispenser	facing=down;triggered=true
377	minecraft:dispenser	facing=up;triggered=true
378	minecraft:dispenser	facing=north;triggered=true
379	minecraft:dispenser	facing=south;triggered=true
380	minecraft:dispenser	facing=west;triggered=true
381	minecraft:dispenser	facing=east;triggered=true
384	minecraft:sandstone	
385	minecraft:chiseled_sandstone	
386	minecraft:cut_sandstone	
400	minecraft:note_block	
416	minecraft:red_bed	facing=south;occupied=false;part=foot
417	minecraft:red_bed	facing=west;occupied=false;part=foot
418	minecraft:red_bed	facing=north;occupied=false;part=foot
419	minecraft:red_bed	facing=east;occupied=false;part=foot
424	minecraft:red_bed	facing=south;occupied=false;part=head
425	minecraft:red_bed	facing=west;occupied=false;part=head
426	minecraft:red_bed	facing=north;occupied=false;part=head
427	minecraft:red_bed	facing=east;occupied=false;part=head
428	minecraft:red_bed	facing=south;occupied=true;part=head
429	minecraft:red_bed	facing=west;occupied=true;part=head
430	minecraft:red_bed	facing=north;occupied=true;part=head
431	minecraft:red_bed	facing=east;occupied=true;part=head
432	minecraft:powered_rail	powered=false;shape=north_south
433	minecraft:powered_rail	powered=false;shape=east_west
434	minecraft:powered_rail	powered=false;shape=ascending_east
435	minecraft:powered_rail	powered=false;shape=ascending_west
436	minecraft:powered_rail	powered=false;shape=ascending_north
437	minecraft:powered_rail	powered=false;shape=ascending_south
440	minecraft:powered_rail	powered=true;shape=north_south
441	minecraft:powered_rail	powered=true;shape=east_west
442	minecraft:powered_rail	powered=true;shape=ascending_east
443	minecraft:powered_rail	powered=true;shape=ascending_west
444	minecraft:powered_rail	powered=true;shape=ascending_north
445	minecraft:powered_rail	powered=true;shape=ascending_south
448	minecraft:detector_rail	powered=false;shape=north_south
449	minecraft:detector_rail	powered=false;shape=east_west
450	minecraft:detector_rail	powered=false;shape=ascending_east
451	minecraft:detector_rail	powered=false;shape=ascending_west
452	minecraft:detector_rail	powered=false;shape=ascending_north
453	minecraft:detector_rail	powered=false;shape=ascending_south
456	minecraft:detector_rail	powered=true;shape=north_south
457	minecraft:detector_rail	powered=true;shape=east_west
458	minecraft:detector_rail	powered=true;shape=ascending_east
459	minecraft:detector_rail	powered=true;shape=ascending_west
460	minecraft:detector_rail	powered=true;shape=ascending_north
461	minecraft:detector_rail	powered=true;shape=ascending_south
464	minecraft:sticky_piston	extended=false;facing=down
465	minecraft:sticky_piston	extended=false;facing=up
466	minecraft:sticky_piston	extended=false;facing=north
467	minecraft:sticky_piston	extended=false;facing=south
468	minecraft:sticky_piston	extended=false;facing=west
469	minecraft:sticky_piston	extended=false;facing=east
472	minecraft:sticky_piston	extended=true;facing=down
473	minecraft:sticky_piston	extended=true;facing=up
474	minecraft:sticky_piston	extended=true;facing=north
475	minecraft:sticky_piston	extended=true;facing=south
476	minecraft:sticky_piston	extended=true;facing=west
477	minecraft:sticky_piston	extended=true;facing=east
480	minecraft:cobweb	
496	minecraft:dead_bush	
497	minecraft:grass	
498	minecraft:fern	
512	minecraft:dead_bush	
528	minecraft:piston	extended=false;facing=down
529	minecraft:piston	extended=false;facing=up
530	minecraft:piston	extended=false;facing=north
531	minecraft:piston	extended=false;facing=south
532	minecraft:piston	extended=false;facing=west
533	minecraft:piston	extended=false;facing=east
536	minecraft:piston	extended=true;facing=down
537	minecraft:piston	extended=true;facing=up
538	minecraft:piston	extended=true;facing=north
539	minecraft:piston	extended=true;facing=south
540	minecraft:piston	extended=true;facing=west
541	minecraft:piston	extended=true;facing=east
544	minecraft:piston_head	facing=down;short=false;type=normal
545	minecraft:piston_head	facing=up;short=false;type=normal
546	minecraft:piston_head	facing=north;short=false;type=normal
547	minecraft:piston_head	facing=south;short=false;type=normal
548	minecraft:piston_head	facing=west;short=false;type=normal
549	minecraft:piston_head	facing=east;short=false;type=normal
552	minecraft:piston_head	facing=down;short=false;type=sticky
553	minecraft:piston_head	facing=up;short=false;type=sticky
554	minecraft:piston_head	facing=north;short=false;type=sticky
555	minecraft:piston_head	facing=south;short=false;type=sticky
556	minecraft:piston_head	facing=west;short=false;type=sticky
557	minecraft:piston_head	facing=east;short=false;type=sticky
560	minecraft:white_wool	
561	minecraft:orange_wool	
562	minecraft:magenta_wool	
563	minecraft:light_blue_wool	
564	minecraft:yellow_wool	
565	minecraft:lime_wool	
566	minecraft:pink_wool	
567	minecraft:gray_wool	
568	minecraft:light_gray_wool	
569	minecraft:cyan_wool	
570	minecraft:purple_wool	
571	minecraft:blue_wool	
572	minecraft:brown_wool	
573	minecraft:green_wool	
574	minecraft:red_wool	
575	minecraft:black_wool	
576	minecraft:moving_piston	facing=down;type=normal
577	minecraft:moving_piston	facing=up;type=normal
578	minecraft:moving_piston	facing=north;type=normal
579	minecraft:moving_piston	facing=south;type=normal
580	minecraft:moving_piston	facing=west;type=normal
581	minecraft:moving_piston	facing=east;type=normal
584	minecraft:moving_piston	facing=down;type=sticky
585	minecraft:moving_piston	facing=up;type=sticky
586	minecraft:moving_piston	facing=north;type=sticky
587	minecraft:moving_piston	facing=south;type=sticky
588	minecraft:moving_piston	facing=west;type=sticky
589	minecraft:moving_piston	facing=east;type=sticky
592	minecraft:dandelion	
608	minecraft:poppy	
609	minecraft:blue_orchid	
610	minecraft:allium	
611	minecraft:azure_bluet	
612	minecraft:red_tulip	
613	minecraft:orange_tulip	
614	minecraft:white_tulip	
615	minecraft:pink_tulip	
616	minecraft:oxeye_daisy	
624	minecraft:brown_mushroom	
640	minecraft:red_mushroom	
656	minecraft:gold_block	
672	minecraft:iron_block	
688	minecraft:stone_slab	type=double
689	minecraft:sandstone_slab	type=double
690	minecraft:petrified_oak_slab	type=double
691	minecraft:cobblestone_slab	type=double
692	minecraft:brick_slab	type=double
693	minecraft:stone_brick_slab	type=double
694	minecraft:nether_brick_slab	type=double
695	minecraft:quartz_slab	type=double
696	minecraft:smooth_stone	
697	minecraft:smooth_sandstone	
698	minecraft:petrified_oak_slab	type=double
699	minecraft:cobblestone_slab	type=double
700	minecraft:brick_slab	type=double
701	minecraft:stone_brick_slab	type=double
702	minecraft:nether_brick_slab	type=double
703	minecraft:smooth_quartz	
704	minecraft:stone_slab	type=bottom
705	minecraft:sandstone_slab	type=bottom
706	minecraft:petrified_oak_slab	type=bottom
707	minecraft:cobblestone_slab	type=bottom
708	minecraft:brick_slab	type=bottom
709	minecraft:stone_brick_slab	type=bottom
710	minecraft:nether_brick_slab	type=bottom
711	minecraft:quartz_slab	type=bottom
712	minecraft:stone_slab	type=top
713	minecraft:sandstone_slab	type=top
714	minecraft:petrified_oak_slab	type=top
715	minecraft:cobblestone_slab	type=top
716	minecraft:brick_slab	type=top
717	minecraft:stone_brick_slab	type=top
718	minecraft:nether_brick_slab	type=top
719	minecraft:quartz_slab	type=top
720	minecraft:bricks	
736	minecraft:tnt	unstable=false
737	minecraft:tnt	unstable=true
752	minecraft:bookshelf	
768	minecraft:mossy_cobblestone	
784	minecraft:obsidian	
801	minecraft:wall_torch	facing=east
802	minecraft:wall_torch	facing=west
803	minecraft:wall_torch	facing=south
804	minecraft:wall_torch	facing=north
805	minecraft:torch	
816	minecraft:fire	age=0;east=false;north=false;south=false;up=false;west=false
817	minecraft:fire	age=1;east=false;north=false;south=false;up=false;west=false
818	minecraft:fire	age=2;east=false;north=false;south=false;up=false;west=false
819	minecraft:fire	age=3;east=false;north=false;south=false;up=false;west=false
820	minecraft:fire	age=4;east=false;north=false;south=false;up=false;west=false
821	minecraft:fire	age=5;east=false;north=false;south=false;up=false;west=false
822	minecraft:fire	age=6;east=false;north=false;south=false;up=false;west=false
823	minecraft:fire	age=7;east=false;north=false;south=false;up=false;west=false
824	minecraft:fire	age=8;east=false;north=false;south=false;up=false;west=false
825	minecraft:fire	age=9;east=false;north=false;south=false;up=false;west=false
826	minecraft:fire	age=10;east=false;north=false;south=false;up=false;west=false
827	minecraft:fire	age=11;east=false;north=false;south=false;up=false;west=false
828	minecraft:fire	age=12;east=false;north=false;south=false;up=false;west=false
829	minecraft:fire	age=13;east=false;north=false;south=false;up=false;west=false
830	minecraft:fire	age=14;east=false;north=false;south=false;up=false;west=false
831	minecraft:fire	age=15;east=false;north=false;south=false;up=false;west=false
832	minecraft:mob_spawner	
848	minecraft:oak_stairs	facing=east;half=bottom;shape=straight
849	minecraft:oak_stairs	facing=west;half=bottom;shape=straight
850	minecraft:oak_stairs	facing=south;half=bottom;shape=straight
851	minecraft:oak_stairs	facing=north;half=bottom;shape=straight
852	minecraft:oak_stairs	facing=east;half=top;shape=straight
853	minecraft:oak_stairs	facing=west;half=top;shape=straight
854	minecraft:oak_stairs	facing=south;half=top;shape=straight
855	minecraft:oak_stairs	facing=north;half=top;shape=straight
866	minecraft:chest	facing=north;type=single
867	minecraft:chest	facing=south;type=single
868	minecraft:chest	facing=west;type=single
869	minecraft:chest	facing=east;type=single
880	minecraft:redstone_wire	east=none;north=none;power=0;south=none;west=none
881	minecraft:redstone_wire	east=none;north=none;power=1;south=none;west=none
882	minecraft:redstone_wire	east=none;north=none;power=2;south=none;west=none
883	minecraft:redstone_wire	east=none;north=none;power=3;south=none;west=none
884	minecraft:redstone_wire	east=none;north=none;power=4;south=none;west=none
885	minecraft:redstone_wire	east=none;north=none;power=5;south=none;west=none
886	minecraft:redstone_wire	east=none;north=none;power=6;south=none;west=none
887	minecraft:redstone_wire	east=none;north=none;power=7;south=none;west=none
888	minecraft:redstone_wire	east=none;north=none;power=8;south=none;west=none
889	minecraft:redstone_wire	east=none;north=none;power=9;south=none;west=none
890	minecraft:redstone_wire	east=none;north=none;power=10;south=none;west=none
891	minecraft:redstone_wire	east=none;north=none;power=11;south=none;west=none
892	minecraft:redstone_wire	east=none;north=none;power=12;south=none;west=none
893	minecraft:redstone_wire	east=none;north=none;power=13;south=none;west=none
894	minecraft:redstone_wire	east=none;north=none;power=14;south=none;west=none
895	minecraft:redstone_wire	east=none;north=none;power=15;south=none;west=none
896	minecraft:diamond_ore	
912	minecraft:diamond_block	
928	minecraft:crafting_table	
944	minecraft:wheat	age=0
945	minecraft:wheat	age=1
946	minecraft:wheat	age=2
947	minecraft:wheat	age=3
948	minecraft:wheat	age=4
949	minecraft:wheat	age=5
950	minecraft:wheat	age=6
951	minecraft:wheat	age=7
960	minecraft:farmland	moisture=0
961	minecraft:farmland	moisture=1
962	minecraft:farmland	moisture=2
963	minecraft:farmland	moisture=3
964	minecraft:farmland	moisture=4
965	minecraft:farmland	moisture=5
966	minecraft:farmland	moisture=6
967	minecraft:farmland	moisture=7
978	minecraft:furnace	facing=north;lit=false
979	minecraft:furnace	facing=south;lit=false
980	minecraft:furnace	facing=west;lit=false
981	minecraft:furnace	facing=east;lit=false
994	minecraft:furnace	facing=north;lit=true
995	minecraft:furnace	facing=south;lit=true
996	minecraft:furnace	facing=west;lit=true
997	minecraft:furnace	facing=east;lit=true
1008	minecraft:sign	rotation=0
1009	minecraft:sign	rotation=1
1010	minecraft:sign	rotation=2
1011	minecraft:sign	rotation=3
1012	minecraft:sign	rotation=4
1013	minecraft:sign	rotation=5
1014	minecraft:sign	rotation=6
1015	minecraft:sign	rotation=7
1016	minecraft:sign	rotation=8
1017	minecraft:sign	rotation=9
1018	minecraft:sign	rotation=10
1019	minecraft:sign	rotation=11
1020	minecraft:sign	rotation=12
1021	minecraft:sign	rotation=13
1022	minecraft:sign	rotation=14
1023	minecraft:sign	rotation=15
1024	minecraft:oak_door	facing=east;half=lower;hinge=right;open=false;powered=false
1025	minecraft:oak_door	facing=south;half=lower;hinge=right;open=false;powered=false
1026	minecraft:oak_door	facing=west;half=lower;hinge=right;open=false;powered=false
1027	minecraft:oak_door	facing=north;half=lower;hinge=right;open=false;powered=false
1028	minecraft:oak_door	facing=east;half=lower;hinge=right;open=true;powered=false
1029	minecraft:oak_door	facing=south;half=lower;hinge=right;open=true;powered=false
1030	minecraft:oak_door	facing=west;half=lower;hinge=right;open=true;powered=false
1031	minecraft:oak_door	facing=north;half=lower;hinge=right;open=true;powered=false
1032	minecraft:oak_door	facing=east;half=upper;hinge=left;open=false;powered=false
1033	minecraft:oak_door	facing=east;half=upper;hinge=right;open=false;powered=false
1034	minecraft:oak_door	facing=east;half=upper;hinge=left;open=false;powered=true
1035	minecraft:oak_door	facing=east;half=upper;hinge=right;open=false;powered=true
1036	minecraft:oak_door	facing=east;half=upper;hinge=left;open=true;powered=false
1037	minecraft:oak_door	facing=south;half=upper;hinge=left;open=true;powered=false
1038	minecraft:oak_door	facing=west;half=upper;hinge=left;open=true;powered=false
1039	minecraft:oak_door	facing=north;half=upper;hinge=left;open=true;powered=false
1042	minecraft:ladder	facing=north
1043	minecraft:ladder	facing=south
1044	minecraft:ladder	facing=west
1045	minecraft:ladder	facing=east
1056	minecraft:rail	shape=north_south
1057	minecraft:rail	shape=east_west
1058	minecraft:rail	shape=ascending_east
1059	minecraft:rail	shape=ascending_west
1060	minecraft:rail	shape=ascending_north
1061	minecraft:rail	shape=ascending_south
1062	minecraft:rail	shape=south_east
1063	minecraft:rail	shape=south_west
1064	minecraft:rail	shape=north_west
1065	minecraft:rail	shape=north_east
1072	minecraft:cobblestone_stairs	facing=east;half=bottom;shape=straight
1073	minecraft:cobblestone_stairs	facing=west;half=bottom;shape=straight
1074	minecraft:cobblestone_stairs	facing=south;half=bottom;shape=straight
1075	minecraft:cobblestone_stairs	facing=north;half=bottom;shape=straight
1076	minecraft:cobblestone_stairs	facing=east;half=top;shape=straight
1077	minecraft:cobblestone_stairs	facing=west;half=top;shape=straight
1078	minecraft:cobblestone_stairs	facing=south;half=top;shape=straight
1079	minecraft:cobblestone_stairs	facing=north;half=top;shape=straight
1090	minecraft:wall_sign	facing=north
1091	minecraft:wall_sign	facing=south
1092	minecraft:wall_sign	facing=west
1093	minecraft:wall_sign	facing=east
1104	minecraft:lever	face=ceiling;facing=west;powered=false
1105	minecraft:lever	face=wall;facing=east;powered=false
1106	minecraft:lever	face=wall;facing=west;powered=false
1107	minecraft:lever	face=wall;facing=south;powered=false
1108	minecraft:lever	face=wall;facing=north;powered=false
1109	minecraft:lever	face=floor;facing=north;powered=false
1110	minecraft:lever	face=floor;facing=west;powered=false
1111	minecraft:lever	face=ceiling;facing=north;powered=false
1112	minecraft:lever	face=ceiling;facing=west;powered=true
1113	minecraft:lever	face=wall;facing=east;powered=true
1114	minecraft:lever	face=wall;facing=west;powered=true
1115	minecraft:lever	face=wall;facing=south;powered=true
1116	minecraft:lever	face=wall;facing=north;powered=true
1117	minecraft:lever	face=floor;facing=north;powered=true
1118	minecraft:lever	face=floor;facing=west;powered=true
1119	minecraft:lever	face=ceiling;facing=north;powered=true
1120	minecraft:stone_pressure_plate	powered=false
1121	minecraft:stone_pressure_plate	powered=true
1136	minecraft:iron_door	facing=east;half=lower;hinge=right;open=false;powered=false
1137	minecraft:iron_door	facing=south;half=lower;hinge=right;open=false;powered=false
1138	minecraft:iron_door	facing=west;half=lower;hinge=right;open=false;powered=false
1139	minecraft:iron_door	facing=north;half=lower;hinge=right;open=false;powered=false
1140	minecraft:iron_door	facing=east;half=lower;hinge=right;open=true;powered=false
1141	minecraft:iron_door	facing=south;half=lower;hinge=right;open=true;powered=false
1142	minecraft:iron_door	facing=west;half=lower;hinge=right;open=true;powered=false
1143	minecraft:iron_door	facing=north;half=lower;hinge=right;open=true;powered=false
1144	minecraft:iron_door	facing=east;half=upper;hinge=left;open=false;powered=false
1145	minecraft:iron_door	facing=east;half=upper;hinge=right;open=false;powered=false
1146	minecraft:iron_door	facing=east;half=upper;hinge=left;open=false;powered=true
1147	minecraft:iron_door	facing=east;half=upper;hinge=right;open=false;powered=true
1148	minecraft:iron_door	facing=east;half=upper;hinge=left;open=true;powered=false
1149	minecraft:iron_door	facing=south;half=upper;hinge=left;open=true;powered=false
1150	minecraft:iron_door	facing=west;half=upper;hinge=left;open=true;powered=false
1151	minecraft:iron_door	facing=north;half=upper;hinge=left;open=true;powered=false
1152	minecraft:oak_pressure_plate	powered=false
1153	minecraft:oak_pressure_plate	powered=true
1168	minecraft:redstone_ore	lit=false
1184	minecraft:redstone_ore	lit=true
1201	minecraft:redstone_wall_torch	facing=east;lit=false
1202	minecraft:redstone_wall_torch	facing=west;lit=false
1203	minecraft:redstone_wall_torch	facing=south;lit=false
1204	minecraft:redstone_wall_torch	facing=north;lit=false
1205	minecraft:redstone_torch	lit=false
1217	minecraft:redstone_wall_torch	facing=east;lit=true
1218	minecraft:redstone_wall_torch	facing=west;lit=true
1219	minecraft:redstone_wall_torch	facing=south;lit=true
1220	minecraft:redstone_wall_torch	facing=north;lit=true
1221	minecraft:redstone_torch	lit=true
1232	minecraft:stone_button	face=ceiling;facing=north;powered=false
1233	minecraft:stone_button	face=wall;facing=east;powered=false
1234	minecraft:stone_button	face=wall;facing=west;powered=false
1235	minecraft:stone_button	face=wall;facing=south;powered=false
1236	minecraft:stone_button	face=wall;facing=north;powered=false
1237	minecraft:stone_button	face=floor;facing=north;powered=false
1240	minecraft:stone_button	face=ceiling;facing=north;powered=true
1241	minecraft:stone_button	face=wall;facing=east;powered=true
1242	minecraft:stone_button	face=wall;facing=west;powered=true
1243	minecraft:stone_button	face=wall;facing=south;powered=true
1244	minecraft:stone_button	face=wall;facing=north;powered=true
1245	minecraft:stone_button	face=floor;facing=north;powered=true
1248	minecraft:snow	layers=1
1249	minecraft:snow	layers=2
1250	minecraft:snow	layers=3
1251	minecraft:snow	layers=4
1252	minecraft:snow	layers=5
1253	minecraft:snow	layers=6
1254	minecraft:snow	layers=7
1255	minecraft:snow	layers=8
1264	minecraft:ice	
1280	minecraft:snow_block	
1296	minecraft:cactus	age=0
1297	minecraft:cactus	age=1
1298	minecraft:cactus	age=2
1299	minecraft:cactus	age=3
1300	minecraft:cactus	age=4
1301	minecraft:cactus	age=5
1302	minecraft:cactus	age=6
1303	minecraft:cactus	age=7
1304	minecraft:cactus	age=8
1305	minecraft:cactus	age=9
1306	minecraft:cactus	age=10
1307	minecraft:cactus	age=11
1308	minecraft:cactus	age=12
1309	minecraft:cactus	age=13
1310	minecraft:cactus	age=14
1311	minecraft:cactus	age=15
1312	minecraft:clay	
1328	minecraft:sugar_cane	age=0
1329	minecraft:sugar_cane	age=1
1330	minecraft:sugar_cane	age=2
1331	minecraft:sugar_cane	age=3
1332	minecraft:sugar_cane	age=4
1333	minecraft:sugar_cane	age=5
1334	minecraft:sugar_cane	age=6
1335	minecraft:sugar_cane	age=7
1336	minecraft:sugar_cane	age=8
1337	minecraft:sugar_cane	age=9
1338	minecraft:sugar_cane	age=10
1339	minecraft:sugar_cane	age=11
1340	minecraft:sugar_cane	age=12
1341	minecraft:sugar_cane	age=13
1342	minecraft:sugar_cane	age=14
1343	minecraft:sugar_cane	age=15
1344	minecraft:jukebox	has_record=false
1345	minecraft:jukebox	has_record=true
1360	minecraft:oak_fence	east=false;north=false;south=false;west=false
1376	minecraft:carved_pumpkin	facing=south
1377	minecraft:carved_pumpkin	facing=west
1378	minecraft:carved_pumpkin	facing=north
1379	minecraft:carved_pumpkin	facing=east
1392	minecraft:netherrack	
1408	minecraft:soul_sand	
1424	minecraft:glowstone	
1441	minecraft:portal	axis=x
1442	minecraft:portal	axis=z
1456	minecraft:jack_o_lantern	facing=south
1457	minecraft:jack_o_lantern	facing=west
1458	minecraft:jack_o_lantern	facing=north
1459	minecraft:jack_o_lantern	facing=east
1472	minecraft:cake	bites=0
1473	minecraft:cake	bites=1
1474	minecraft:cake	bites=2
1475	minecraft:cake	bites=3
1476	minecraft:cake	bites=4
1477	minecraft:cake	bites=5
1478	minecraft:cake	bites=6
1488	minecraft:repeater	delay=1;facing=south;locked=false;powered=false
1489	minecraft:repeater	delay=1;facing=west;locked=false;powered=false
1490	minecraft:repeater	delay=1;facing=north;locked=false;powered=false
1491	minecraft:repeater	delay=1;facing=east;locked=false;powered=false
1492	minecraft:repeater	delay=2;facing=south;locked=false;powered=false
1493	minecraft:repeater	delay=2;facing=west;locked=false;powered=false
1494	minecraft:repeater	delay=2;facing=north;locked=false;powered=false
1495	minecraft:repeater	delay=2;facing=east;locked=false;powered=false
1496	minecraft:repeater	delay=3;facing=south;locked=false;powered=false
1497	minecraft:repeater	delay=3;facing=west;locked=false;powered=false
1498	minecraft:repeater	delay=3;facing=north;locked=false;powered=false
1499	minecraft:repeater	delay=3;facing=east;locked=false;powered=false
1500	minecraft:repeater	delay=4;facing=south;locked=false;powered=false
1501	minecraft:repeater	delay=4;facing=west;locked=false;powered=false
1502	minecraft:repeater	delay=4;facing=north;locked=false;powered=false
1503	minecraft:repeater	delay=4;facing=east;locked=false;powered=false
1504	minecraft:repeater	delay=1;facing=south;locked=false;powered=true
1505	minecraft:repeater	delay=1;facing=west;locked=false;powered=true
1506	minecraft:repeater	delay=1;facing=north;locked=false;powered=true
1507	minecraft:repeater	delay=1;facing=east;locked=false;powered=true
1508	minecraft:repeater	delay=2;facing=south;locked=false;powered=true
1509	minecraft:repeater	delay=2;facing=west;locked=false;powered=true
1510	minecraft:repeater	delay=2;facing=north;locked=false;powered=true
1511	minecraft:repeater	delay=2;facing=east;locked=false;powered=true
1512	minecraft:repeater	delay=3;facing=south;locked=false;powered=true
1513	minecraft:repeater	delay=3;facing=west;locked=false;powered=true
1514	minecraft:repeater	delay=3;facing=north;locked=false;powered=true
1515	minecraft:repeater	delay=3;facing=east;locked=false;powered=true
1516	minecraft:repeater	delay=4;facing=south;locked=false;powered=true
1517	minecraft:repeater	delay=4;facing=west;locked=false;powered=true
1518	minecraft:repeater	delay=4;facing=north;locked=false;powered=true
1519	minecraft:repeater	delay=4;facing=east;locked=false;powered=true
1520	minecraft:white_stained_glass	
1521	minecraft:orange_stained_glass	
1522	minecraft:magenta_stained_glass	
1523	minecraft:light_blue_stained_glass	
1524	minecraft:yellow_stained_glass	
1525	minecraft:lime_stained_glass	
1526	minecraft:pink_stained_glass	
1527	minecraft:gray_stained_glass	
1528	minecraft:light_gray_stained_glass	
1529	minecraft:cyan_stained_glass	
1530	minecraft:purple_stained_glass	
1531	minecraft:blue_stained_glass	
1532	minecraft:brown_stained_glass	
1533	minecraft:green_stained_glass	
1534	minecraft:red_stained_glass	
1535	minecraft:black_stained_glass	
1536	minecraft:oak_trapdoor	facing=north;half=bottom;open=false
1537	minecraft:oak_trapdoor	facing=south;half=bottom;open=false
1538	minecraft:oak_trapdoor	facing=west;half=bottom;open=false
1539	minecraft:oak_trapdoor	facing=east;half=bottom;open=false
1540	minecraft:oak_trapdoor	facing=north;half=bottom;open=true
1541	minecraft:oak_trapdoor	facing=south;half=bottom;open=true
1542	minecraft:oak_trapdoor	facing=west;half=bottom;open=true
1543	minecraft:oak_trapdoor	facing=east;half=bottom;open=true
1544	minecraft:oak_trapdoor	facing=north;half=top;open=false
1545	minecraft:oak_trapdoor	facing=south;half=top;open=false
1546	minecraft:oak_trapdoor	facing=west;half=top;open=false
1547	minecraft:oak_trapdoor	facing=east;half=top;open=false
1548	minecraft:oak_trapdoor	facing=north;half=top;open=true
1549	minecraft:oak_trapdoor	facing=south;half=top;open=true
1550	minecraft:oak_trapdoor	facing=west;half=top;open=true
1551	minecraft:oak_trapdoor	facing=east;half=top;open=true
1552	minecraft:infested_stone	
1553	minecraft:infested_cobblestone	
1554	minecraft:infested_stone_bricks	
1555	minecraft:infested_mossy_stone_bricks	
1556	minecraft:infested_cracked_stone_bricks	
1557	minecraft:infested_chiseled_stone_bricks	
1568	minecraft:stone_bricks	
1569	minecraft:mossy_stone_bricks	
1570	minecraft:cracked_stone_bricks	
1571	minecraft:chiseled_stone_bricks	
1584	minecraft:brown_mushroom_block	down=false;east=false;north=false;south=false;up=false;west=false
1585	minecraft:brown_mushroom_block	down=false;east=false;north=true;south=false;up=true;west=true
1586	minecraft:brown_mushroom_block	down=false;east=false;north=true;south=false;up=true;west=false
1587	minecraft:brown_mushroom_block	down=false;east=true;north=true;south=false;up=true;west=false
1588	minecraft:brown_mushroom_block	down=false;east=false;north=false;south=false;up=true;west=true
1589	minecraft:brown_mushroom_block	down=false;east=false;north=false;south=false;up=true;west=false
1590	minecraft:brown_mushroom_block	down=false;east=true;north=false;south=false;up=true;west=false
1591	minecraft:brown_mushroom_block	down=false;east=false;north=false;south=true;up=true;west=true
1592	minecraft:brown_mushroom_block	down=false;east=false;north=false;south=true;up=true;west=false
1593	minecraft:brown_mushroom_block	down=false;east=true;north=false;south=true;up=true;west=false
1594	minecraft:mushroom_stem	down=false;east=true;north=true;south=true;up=false;west=true
1595	minecraft:brown_mushroom_block	down=false;east=false;north=false;south=false;up=false;west=false
1596	minecraft:brown_mushroom_block	down=false;east=false;north=false;south=false;up=false;west=false
1597	minecraft:brown_mushroom_block	down=false;east=false;north=false;south=false;up=false;west=false
1598	minecraft:brown_mushroom_block	down=true;east=true;north=true;south=true;up=true;west=true
1599	minecraft:mushroom_stem	down=true;east=true;north=true;south=true;up=true;west=true
1600	minecraft:red_mushroom_block	down=false;east=false;north=false;south=false;up=false;west=false
1601	minecraft:red_mushroom_block	down=false;east=false;north=true;south=false;up=true;west=true
1602	minecraft:red_mushroom_block	down=false;east=false;north=true;south=false;up=true;west=false
1603	minecraft:red_mushroom_block	down=false;east=true;north=true;south=false;up=true;west=false
1604	minecraft:red_mushroom_block	down=false;east=false;north=false;south=false;up=true;west=true
1605	minecraft:red_mushroom_block	down=false;east=false;north=false;south=false;up=true;west=false
1606	minecraft:red_mushroom_block	down=false;east=true;north=false;south=false;up=true;west=false
1607	minecraft:red_mushroom_block	down=false;east=false;north=false;south=true;up=true;west=true
1608	minecraft:red_mushroom_block	down=false;east=false;north=false;south=true;up=true;west=false
1609	minecraft:red_mushroom_block	down=false;east=true;north=false;south=true;up=true;west=false
1610	minecraft:mushroom_stem	down=false;east=true;north=true;south=true;up=false;west=true
1611	minecraft:red_mushroom_block	down=false;east=false;north=false;south=false;up=false;west=false
1612	minecraft:red_mushroom_block	down=false;east=false;north=false;south=false;up=false;west=false
1613	minecraft:red_mushroom_block	down=false;east=false;north=false;south=false;up=false;west=false
1614	minecraft:red_mushroom_block	down=true;east=true;north=true;south=true;up=true;west=true
1615	minecraft:mushroom_stem	down=true;east=true;north=true;south=true;up=true;west=true
1616	minecraft:iron_bars	east=false;north=false;south=false;west=false
1632	minecraft:glass_pane	east=false;north=false;south=false;west=false
1648	minecraft:melon_block	
1664	minecraft:pumpkin_stem	age=0
1665	minecraft:pumpkin_stem	age=1
1666	minecraft:pumpkin_stem	age=2
1667	minecraft:pumpkin_stem	age=3
1668	minecraft:pumpkin_stem	age=4
1669	minecraft:pumpkin_stem	age=5
1670	minecraft:pumpkin_stem	age=6
1671	minecraft:pumpkin_stem	age=7
1680	minecraft:melon_stem	age=0
1681	minecraft:melon_stem	age=1
1682	minecraft:melon_stem	age=2
1683	minecraft:melon_stem	age=3
1684	minecraft:melon_stem	age=4
1685	minecraft:melon_stem	age=5
1686	minecraft:melon_stem	age=6
1687	minecraft:melon_stem	age=7
1696	minecraft:vine	east=false;north=false;south=false;up=true;west=false
1697	minecraft:vine	east=false;north=false;south=true;up=true;west=false
1698	minecraft:vine	east=false;north=false;south=false;up=true;west=true
1699	minecraft:vine	east=false;north=false;south=true;up=true;west=true
1700	minecraft:vine	east=false;north=true;south=false;up=true;west=false
1701	minecraft:vine	east=false;north=true;south=true;up=true;west=false
1702	minecraft:vine	east=false;north=true;south=false;up=true;west=true
1703	minecraft:vine	east=false;north=true;south=true;up=true;west=true
1704	minecraft:vine	east=true;north=false;south=false;up=true;west=false
1705	minecraft:vine	east=true;north=false;south=true;up=true;west=false
1706	minecraft:vine	east=true;north=false;south=false;up=true;west=true
1707	minecraft:vine	east=true;north=false;south=true;up=true;west=true
1708	minecraft:vine	east=true;north=true;south=false;up=true;west=false
1709	minecraft:vine	east=true;north=true;south=true;up=true;west=false
1710	minecraft:vine	east=true;north=true;south=false;up=true;west=true
1711	minecraft:vine	east=true;north=true;south=true;up=true;west=true
1712	minecraft:oak_fence_gate	facing=south;in_wall=false;open=false;powered=false
1713	minecraft:oak_fence_gate	facing=west;in_wall=false;open=false;powered=false
1714	minecraft:oak_fence_gate	facing=north;in_wall=false;open=false;powered=false
1715	minecraft:oak_fence_gate	facing=east;in_wall=false;open=false;powered=false
1716	minecraft:oak_fence_gate	facing=south;in_wall=false;open=true;powered=false
1717	minecraft:oak_fence_gate	facing=west;in_wall=false;open=true;powered=false
1718	minecraft:oak_fence_gate	facing=north;in_wall=false;open=true;powered=false
1719	minecraft:oak_fence_gate	facing=east;in_wall=false;open=true;powered=false
1720	minecraft:oak_fence_gate	facing=south;in_wall=false;open=false;powered=true
1721	minecraft:oak_fence_gate	facing=west;in_wall=false;open=false;powered=true
1722	minecraft:oak_fence_gate	facing=north;in_wall=false;open=false;powered=true
1723	minecraft:oak_fence_gate	facing=east;in_wall=false;open=false;powered=true
1724	minecraft:oak_fence_gate	facing=south;in_wall=false;open=true;powered=true
1725	minecraft:oak_fence_gate	facing=west;in_wall=false;open=true;powered=true
1726	minecraft:oak_fence_gate	facing=north;in_wall=false;open=true;powered=true
1727	minecraft:oak_fence_gate	facing=east;in_wall=false;open=true;powered=true
1728	minecraft:brick_stairs	facing=east;half=bottom;shape=straight
1729	minecraft:brick_stairs	facing=west;half=bottom;shape=straight
1730	minecraft:brick_stairs	facing=south;half=bottom;shape=straight
1731	minecraft:brick_stairs	facing=north;half=bottom;shape=straight
1732	minecraft:brick_stairs	facing=east;half=top;shape=straight
1733	minecraft:brick_stairs	facing=west;half=top;shape=straight
1734	minecraft:brick_stairs	facing=south;half=top;shape=straight
1735	minecraft:brick_stairs	facing=north;half=top;shape=straight
1744	minecraft:stone_brick_stairs	facing=east;half=bottom;shape=straight
1745	minecraft:stone_brick_stairs	facing=west;half=bottom;shape=straight
1746	minecraft:stone_brick_stairs	facing=south;half=bottom;shape=straight
1747	minecraft:stone_brick_stairs	facing=north;half=bottom;shape=straight
1748	minecraft:stone_brick_stairs	facing=east;half=top;shape=straight
1749	minecraft:stone_brick_stairs	facing=west;half=top;shape=straight
1750	minecraft:stone_brick_stairs	facing=south;half=top;shape=straight
1751	minecraft:stone_brick_stairs	facing=north;half=top;shape=straight
1760	minecraft:mycelium	snowy=false
1776	minecraft:lily_pad	
1792	minecraft:nether_bricks	
1808	minecraft:nether_brick_fence	east=false;north=false;south=false;west=false
1824	minecraft:nether_brick_stairs	facing=east;half=bottom;shape=straight
1825	minecraft:nether_brick_stairs	facing=west;half=bottom;shape=straight
1826	minecraft:nether_brick_stairs	facing=south;half=bottom;shape=straight
1827	minecraft:nether_brick_stairs	facing=north;half=bottom;shape=straight
1828	minecraft:nether_brick_stairs	facing=east;half=top;shape=straight
1829	minecraft:nether_brick_stairs	facing=west;half=top;shape=straight
1830	minecraft:nether_brick_stairs	facing=south;half=top;shape=straight
1831	minecraft:nether_brick_stairs	facing=north;half=top;shape=straight
1840	minecraft:nether_wart	age=0
1841	minecraft:nether_wart	age=1
1842	minecraft:nether_wart	age=2
1843	minecraft:nether_wart	age=3
1856	minecraft:enchanting_table	
1872	minecraft:brewing_stand	has_bottle_0=false;has_bottle_1=false;has_bottle_2=false
1873	minecraft:brewing_stand	has_bottle_0=true;has_bottle_1=false;has_bottle_2=false
1874	minecraft:brewing_stand	has_bottle_0=false;has_bottle_1=true;has_bottle_2=false
1875	minecraft:brewing_stand	has_bottle_0=true;has_bottle_1=true;has_bottle_2=false
1876	minecraft:brewing_stand	has_bottle_0=false;has_bottle_1=false;has_bottle_2=true
1877	minecraft:brewing_stand	has_bottle_0=true;has_bottle_1=false;has_bottle_2=true
1878	minecraft:brewing_stand	has_bottle_0=false;has_bottle_1=true;has_bottle_2=true
1879	minecraft:brewing_stand	has_bottle_0=true;has_bottle_1=true;has_bottle_2=true
1888	minecraft:cauldron	level=0
1889	minecraft:cauldron	level=1
1890	minecraft:cauldron	level=2
1891	minecraft:cauldron	level=3
1904	minecraft:end_portal	
1920	minecraft:end_portal_frame	eye=false;facing=south
1921	minecraft:end_portal_frame	eye=false;facing=west
1922	minecraft:end_portal_frame	eye=false;facing=north
1923	minecraft:end_portal_frame	eye=false;facing=east
1924	minecraft:end_portal_frame	eye=true;facing=south
1925	minecraft:end_portal_frame	eye=true;facing=west
1926	minecraft:end_portal_frame	eye=true;facing=north
1927	minecraft:end_portal_frame	eye=true;facing=east
1936	minecraft:end_stone	
1952	minecraft:dragon_egg	
1968	minecraft:redstone_lamp	lit=false
1984	minecraft:redstone_lamp	lit=true
2000	minecraft:oak_slab	type=double
2001	minecraft:spruce_slab	type=double
2002	minecraft:birch_slab	type=double
2003	minecraft:jungle_slab	type=double
2004	minecraft:acacia_slab	type=double
2005	minecraft:dark_oak_slab	type=double
2016	minecraft:oak_slab	type=bottom
2017	minecraft:spruce_slab	type=bottom
2018	minecraft:birch_slab	type=bottom
2019	minecraft:jungle_slab	type=bottom
2020	minecraft:acacia_slab	type=bottom
2021	minecraft:dark_oak_slab	type=bottom
2024	minecraft:oak_slab	type=top
2025	minecraft:spruce_slab	type=top
2026	minecraft:birch_slab	type=top
2027	minecraft:jungle_slab	type=top
2028	minecraft:acacia_slab	type=top
2029	minecraft:dark_oak_slab	type=top
2032	minecraft:cocoa	age=0;facing=south
2033	minecraft:cocoa	age=0;facing=west
2034	minecraft:cocoa	age=0;facing=north
2035	minecraft:cocoa	age=0;facing=east
2036	minecraft:cocoa	age=1;facing=south
2037	minecraft:cocoa	age=1;facing=west
2038	minecraft:cocoa	age=1;facing=north
2039	minecraft:cocoa	age=1;facing=east
2040	minecraft:cocoa	age=2;facing=south
2041	minecraft:cocoa	age=2;facing=west
2042	minecraft:cocoa	age=2;facing=north
2043	minecraft:cocoa	age=2;facing=east
2048	minecraft:sandstone_stairs	facing=east;half=bottom;shape=straight
2049	minecraft:sandstone_stairs	facing=west;half=bottom;shape=straight
2050	minecraft:sandstone_stairs	facing=south;half=bottom;shape=straight
2051	minecraft:sandstone_stairs	facing=north;half=bottom;shape=straight
2052	minecraft:sandstone_stairs	facing=east;half=top;shape=straight
2053	minecraft:sandstone_stairs	facing=west;half=top;shape=straight
2054	minecraft:sandstone_stairs	facing=south;half=top;shape=straight
2055	minecraft:sandstone_stairs	facing=north;half=top;shape=straight
2064	minecraft:emerald_ore	
2082	minecraft:ender_chest	facing=north
2083	minecraft:ender_chest	facing=south
2084	minecraft:ender_chest	facing=west
2085	minecraft:ender_chest	facing=east
2096	minecraft:tripwire_hook	attached=false;facing=south;powered=false
2097	minecraft:tripwire_hook	attached=false;facing=west;powered=false
2098	minecraft:tripwire_hook	attached=false;facing=north;powered=false
2099	minecraft:tripwire_hook	attached=false;facing=east;powered=false
2100	minecraft:tripwire_hook	attached=true;facing=south;powered=false
2101	minecraft:tripwire_hook	attached=true;facing=west;powered=false
2102	minecraft:tripwire_hook	attached=true;facing=north;powered=false
2103	minecraft:tripwire_hook	attached=true;facing=east;powered=false
2104	minecraft:tripwire_hook	attached=false;facing=south;powered=true
2105	minecraft:tripwire_hook	attached=false;facing=west;powered=true
2106	minecraft:tripwire_hook	attached=false;facing=north;powered=true
2107	minecraft:tripwire_hook	attached=false;facing=east;powered=true
2108	minecraft:tripwire_hook	attached=true;facing=south;powered=true
2109	minecraft:tripwire_hook	attached=true;facing=west;powered=true
2110	minecraft:tripwire_hook	attached=true;facing=north;powered=true
2111	minecraft:tripwire_hook	attached=true;facing=east;powered=true
2112	minecraft:tripwire	attached=false;disarmed=false;east=false;north=false;powered=false;south=false;west=false
2113	minecraft:tripwire	attached=false;disarmed=false;east=false;north=false;powered=true;south=false;west=false
2114	minecraft:tripwire	attached=false;disarmed=false;east=false;north=false;powered=false;south=false;west=false
2115	minecraft:tripwire	attached=false;disarmed=false;east=false;north=false;powered=true;south=false;west=false
2116	minecraft:tripwire	attached=true;disarmed=false;east=false;north=false;powered=false;south=false;west=false
2117	minecraft:tripwire	attached=true;disarmed=false;east=false;north=false;powered=true;south=false;west=false
2118	minecraft:tripwire	attached=true;disarmed=false;east=false;north=false;powered=false;south=false;west=false
2119	minecraft:tripwire	attached=true;disarmed=false;east=false;north=false;powered=true;south=false;west=false
2120	minecraft:tripwire	attached=false;disarmed=true;east=false;north=false;powered=false;south=false;west=false
2121	minecraft:tripwire	attached=false;disarmed=true;east=false;north=false;powered=true;south=false;west=false
2122	minecraft:tripwire	attached=false;disarmed=true;east=false;north=false;powered=false;south=false;west=false
2123	minecraft:tripwire	attached=false;disarmed=true;east=false;north=false;powered=true;south=false;west=false
2124	minecraft:tripwire	attached=true;disarmed=true;east=false;north=false;powered=false;south=false;west=false
2125	minecraft:tripwire	attached=true;disarmed=true;east=false;north=false;powered=true;south=false;west=false
2126	minecraft:tripwire	attached=true;disarmed=true;east=false;north=false;powered=false;south=false;west=false
2128	minecraft:emerald_block	
2144	minecraft:spruce_stairs	facing=east;half=bottom;shape=straight
2145	minecraft:spruce_stairs	facing=west;half=bottom;shape=straight
2146	minecraft:spruce_stairs	facing=south;half=bottom;shape=straight
2147	minecraft:spruce_stairs	facing=north;half=bottom;shape=straight
2148	minecraft:spruce_stairs	facing=east;half=top;shape=straight
2149	minecraft:spruce_stairs	facing=west;half=top;shape=straight
2150	minecraft:spruce_stairs	facing=south;half=top;shape=straight
2151	minecraft:spruce_stairs	facing=north;half=top;shape=straight
2160	minecraft:birch_stairs	facing=east;half=bottom;shape=straight
2161	minecraft:birch_stairs	facing=west;half=bottom;shape=straight
2162	minecraft:birch_stairs	facing=south;half=bottom;shape=straight
2163	minecraft:birch_stairs	facing=north;half=bottom;shape=straight
2164	minecraft:birch_stairs	facing=east;half=top;shape=straight
2165	minecraft:birch_stairs	facing=west;half=top;shape=straight
2166	minecraft:birch_stairs	facing=south;half=top;shape=straight
2167	minecraft:birch_stairs	facing=north;half=top;shape=straight
2176	minecraft:jungle_stairs	facing=east;half=bottom;shape=straight
2177	minecraft:jungle_stairs	facing=west;half=bottom;shape=straight
2178	minecraft:jungle_stairs	facing=south;half=bottom;shape=straight
2179	minecraft:jungle_stairs	facing=north;half=bottom;shape=straight
2180	minecraft:jungle_stairs	facing=east;half=top;shape=straight
2181	minecraft:jungle_stairs	facing=west;half=top;shape=straight
2182	minecraft:jungle_stairs	facing=south;half=top;shape=straight
2183	minecraft:jungle_stairs	facing=north;half=top;shape=straight
2192	minecraft:command_block	conditional=false;facing=down
2193	minecraft:command_block	conditional=false;facing=up
2194	minecraft:command_block	conditional=false;facing=north
2195	minecraft:command_block	conditional=false;facing=south
2196	minecraft:command_block	conditional=false;facing=west
2197	minecraft:command_block	conditional=false;facing=east
2200	minecraft:command_block	conditional=true;facing=down
2201	minecraft:command_block	conditional=true;facing=up
2202	minecraft:command_block	conditional=true;facing=north
2203	minecraft:command_block	conditional=true;facing=south
2204	minecraft:command_block	conditional=true;facing=west
2205	minecraft:command_block	conditional=true;facing=east
2208	minecraft:beacon	
2224	minecraft:cobblestone_wall	east=false;north=false;south=false;up=false;west=false
2225	minecraft:mossy_cobblestone_wall	east=false;north=false;south=false;up=false;west=false
2240	minecraft:potted_cactus	
2241	minecraft:potted_cactus	
2242	minecraft:potted_cactus	
2243	minecraft:potted_cactus	
2244	minecraft:potted_cactus	
2245	minecraft:potted_cactus	
2246	minecraft:potted_cactus	
2247	minecraft:potted_cactus	
2248	minecraft:potted_cactus	
2249	minecraft:potted_cactus	
2250	minecraft:potted_cactus	
2251	minecraft:potted_cactus	
2252	minecraft:potted_cactus	
2253	minecraft:potted_cactus	
2254	minecraft:potted_cactus	
2255	minecraft:potted_cactus	
2256	minecraft:carrots	age=0
2257	minecraft:carrots	age=1
2258	minecraft:carrots	age=2
2259	minecraft:carrots	age=3
2260	minecraft:carrots	age=4
2261	minecraft:carrots	age=5
2262	minecraft:carrots	age=6
2263	minecraft:carrots	age=7
2272	minecraft:potatoes	age=0
2273	minecraft:potatoes	age=1
2274	minecraft:potatoes	age=2
2275	minecraft:potatoes	age=3
2276	minecraft:potatoes	age=4
2277	minecraft:potatoes	age=5
2278	minecraft:potatoes	age=6
2279	minecraft:potatoes	age=7
2288	minecraft:oak_button	face=ceiling;facing=north;powered=false
2289	minecraft:oak_button	face=wall;facing=east;powered=false
2290	minecraft:oak_button	face=wall;facing=west;powered=false
2291	minecraft:oak_button	face=wall;facing=south;powered=false
2292	minecraft:oak_button	face=wall;facing=north;powered=false
2293	minecraft:oak_button	face=floor;facing=north;powered=false
2296	minecraft:oak_button	face=ceiling;facing=north;powered=true
2297	minecraft:oak_button	face=wall;facing=east;powered=true
2298	minecraft:oak_button	face=wall;facing=west;powered=true
2299	minecraft:oak_button	face=wall;facing=south;powered=true
2300	minecraft:oak_button	face=wall;facing=north;powered=true
2301	minecraft:oak_button	face=floor;facing=north;powered=true
2304	%%FILTER_ME%%	facing=down;nodrop=false
2305	%%FILTER_ME%%	facing=up;nodrop=false
2306	%%FILTER_ME%%	facing=north;nodrop=false
2307	%%FILTER_ME%%	facing=south;nodrop=false
2308	%%FILTER_ME%%	facing=west;nodrop=false
2309	%%FILTER_ME%%	facing=east;nodrop=false
2312	%%FILTER_ME%%	facing=down;nodrop=true
2313	%%FILTER_ME%%	facing=up;nodrop=true
2314	%%FILTER_ME%%	facing=north;nodrop=true
2315	%%FILTER_ME%%	facing=south;nodrop=true
2316	%%FILTER_ME%%	facing=west;nodrop=true
2317	%%FILTER_ME%%	facing=east;nodrop=true
2320	minecraft:anvil	facing=south
2321	minecraft:anvil	facing=west
2322	minecraft:anvil	facing=north
2323	minecraft:anvil	facing=east
2324	minecraft:chipped_anvil	facing=south
2325	minecraft:chipped_anvil	facing=west
2326	minecraft:chipped_anvil	facing=north
2327	minecraft:chipped_anvil	facing=east
2328	minecraft:damaged_anvil	facing=south
2329	minecraft:damaged_anvil	facing=west
2330	minecraft:damaged_anvil	facing=north
2331	minecraft:damaged_anvil	facing=east
2338	minecraft:trapped_chest	facing=north;type=single
2339	minecraft:trapped_chest	facing=south;type=single
2340	minecraft:trapped_chest	facing=west;type=single
2341	minecraft:trapped_chest	facing=east;type=single
2352	minecraft:light_weighted_pressure_plate	power=0
2353	minecraft:light_weighted_pressure_plate	power=1
2354	minecraft:light_weighted_pressure_plate	power=2
2355	minecraft:light_weighted_pressure_plate	power=3
2356	minecraft:light_weighted_pressure_plate	power=4
2357	minecraft:light_weighted_pressure_plate	power=5
2358	minecraft:light_weighted_pressure_plate	power=6
2359	minecraft:light_weighted_pressure_plate	power=7
2360	minecraft:light_weighted_pressure_plate	power=8
2361	minecraft:light_weighted_pressure_plate	power=9
2362	minecraft:light_weighted_pressure_plate	power=10
2363	minecraft:light_weighted_pressure_plate	power=11
2364	minecraft:light_weighted_pressure_plate	power=12
2365	minecraft:light_weighted_pressure_plate	power=13
2366	minecraft:light_weighted_pressure_plate	power=14
2367	minecraft:light_weighted_pressure_plate	power=15
2368	minecraft:heavy_weighted_pressure_plate	power=0
2369	minecraft:heavy_weighted_pressure_plate	power=1
2370	minecraft:heavy_weighted_pressure_plate	power=2
2371	minecraft:heavy_weighted_pressure_plate	power=3
2372	minecraft:heavy_weighted_pressure_plate	power=4
2373	minecraft:heavy_weighted_pressure_plate	power=5
2374	minecraft:heavy_weighted_pressure_plate	power=6
2375	minecraft:heavy_weighted_pressure_plate	power=7
2376	minecraft:heavy_weighted_pressure_plate	power=8
2377	minecraft:heavy_weighted_pressure_plate	power=9
2378	minecraft:heavy_weighted_pressure_plate	power=10
2379	minecraft:heavy_weighted_pressure_plate	power=11
2380	minecraft:heavy_weighted_pressure_plate	power=12
2381	minecraft:heavy_weighted_pressure_plate	power=13
2382	minecraft:heavy_weighted_pressure_plate	power=14
2383	minecraft:heavy_weighted_pressure_plate	power=15
2384	minecraft:comparator	facing=south;mode=compare;powered=false
2385	minecraft:comparator	facing=west;mode=compare;powered=false
2386	minecraft:comparator	facing=north;mode=compare;powered=false
2387	minecraft:comparator	facing=east;mode=compare;powered=false
2388	minecraft:comparator	facing=south;mode=subtract;powered=false
2389	minecraft:comparator	facing=west;mode=subtract;powered=false
2390	minecraft:comparator	facing=north;mode=subtract;powered=false
2391	minecraft:comparator	facing=east;mode=subtract;powered=false
2392	minecraft:comparator	facing=south;mode=compare;powered=true
2393	minecraft:comparator	facing=west;mode=compare;powered=true
2394	minecraft:comparator	facing=north;mode=compare;powered=true
2395	minecraft:comparator	facing=east;mode=compare;powered=true
2396	minecraft:comparator	facing=south;mode=subtract;powered=true
2397	minecraft:comparator	facing=west;mode=subtract;powered=true
2398	minecraft:comparator	facing=north;mode=subtract;powered=true
2399	minecraft:comparator	facing=east;mode=subtract;powered=true
2400	minecraft:comparator	facing=south;mode=compare;powered=false
2401	minecraft:comparator	facing=west;mode=compare;powered=false
2402	minecraft:comparator	facing=north;mode=compare;powered=false
2403	minecraft:comparator	facing=east;mode=compare;powered=false
2404	minecraft:comparator	facing=south;mode=subtract;powered=false
2405	minecraft:comparator	facing=west;mode=subtract;powered=false
2406	minecraft:comparator	facing=north;mode=subtract;powered=false
2407	minecraft:comparator	facing=east;mode=subtract;powered=false
2408	minecraft:comparator	facing=south;mode=compare;powered=true
2409	minecraft:comparator	facing=west;mode=compare;powered=true
2410	minecraft:comparator	facing=north;mode=compare;powered=true
2411	minecraft:comparator	facing=east;mode=compare;powered=true
2412	minecraft:comparator	facing=south;mode=subtract;powered=true
2413	minecraft:comparator	facing=west;mode=subtract;powered=true
2414	minecraft:comparator	facing=north;mode=subtract;powered=true
2415	minecraft:comparator	facing=east;mode=subtract;powered=true
2416	minecraft:daylight_detector	inverted=false;power=0
2417	minecraft:daylight_detector	inverted=false;power=1
2418	minecraft:daylight_detector	inverted=false;power=2
2419	minecraft:daylight_detector	inverted=false;power=3
2420	minecraft:daylight_detector	inverted=false;power=4
2421	minecraft:daylight_detector	inverted=false;power=5
2422	minecraft:daylight_detector	inverted=false;power=6
2423	minecraft:daylight_detector	inverted=false;power=7
2424	minecraft:daylight_detector	inverted=false;power=8
2425	minecraft:daylight_detector	inverted=false;power=9
2426	minecraft:daylight_detector	inverted=false;power=10
2427	minecraft:daylight_detector	inverted=false;power=11
2428	minecraft:daylight_detector	inverted=false;power=12
2429	minecraft:daylight_detector	inverted=false;power=13
2430	minecraft:daylight_detector	inverted=false;power=14
2431	minecraft:daylight_detector	inverted=false;power=15
2432	minecraft:redstone_block	
2448	minecraft:nether_quartz_ore	
2464	minecraft:hopper	enabled=true;facing=down
2466	minecraft:hopper	enabled=true;facing=north
2467	minecraft:hopper	enabled=true;facing=south
2468	minecraft:hopper	enabled=true;facing=west
2469	minecraft:hopper	enabled=true;facing=east
2472	minecraft:hopper	enabled=false;facing=down
2474	minecraft:hopper	enabled=false;facing=north
2475	minecraft:hopper	enabled=false;facing=south
2476	minecraft:hopper	enabled=false;facing=west
2477	minecraft:hopper	enabled=false;facing=east
2480	minecraft:quartz_block	
2481	minecraft:chiseled_quartz_block	
2482	minecraft:quartz_pillar	axis=y
2483	minecraft:quartz_pillar	axis=x
2484	minecraft:quartz_pillar	axis=z
2496	minecraft:quartz_stairs	facing=east;half=bottom;shape=straight
2497	minecraft:quartz_stairs	facing=west;half=bottom;shape=straight
2498	minecraft:quartz_stairs	facing=south;half=bottom;shape=straight
2499	minecraft:quartz_stairs	facing=north;half=bottom;shape=straight
2500	minecraft:quartz_stairs	facing=east;half=top;shape=straight
2501	minecraft:quartz_stairs	facing=west;half=top;shape=straight
2502	minecraft:quartz_stairs	facing=south;half=top;shape=straight
2503	minecraft:quartz_stairs	facing=north;half=top;shape=straight
2512	minecraft:activator_rail	powered=false;shape=north_south
2513	minecraft:activator_rail	powered=false;shape=east_west
2514	minecraft:activator_rail	powered=false;shape=ascending_east
2515	minecraft:activator_rail	powered=false;shape=ascending_west
2516	minecraft:activator_rail	powered=false;shape=ascending_north
2517	minecraft:activator_rail	powered=false;shape=ascending_south
2520	minecraft:activator_rail	powered=true;shape=north_south
2521	minecraft:activator_rail	powered=true;shape=east_west
2522	minecraft:activator_rail	powered=true;shape=ascending_east
2523	minecraft:activator_rail	powered=true;shape=ascending_west
2524	minecraft:activator_rail	powered=true;shape=ascending_north
2525	minecraft:activator_rail	powered=true;shape=ascending_south
2528	minecraft:dropper	facing=down;triggered=false
2529	minecraft:dropper	facing=up;triggered=false
2530	minecraft:dropper	facing=north;triggered=false
2531	minecraft:dropper	facing=south;triggered=false
2532	minecraft:dropper	facing=west;triggered=false
2533	minecraft:dropper	facing=east;triggered=false
2536	minecraft:dropper	facing=down;triggered=true
2537	minecraft:dropper	facing=up;triggered=true
2538	minecraft:dropper	facing=north;triggered=true
2539	minecraft:dropper	facing=south;triggered=true
2540	minecraft:dropper	facing=west;triggered=true
2541	minecraft:dropper	facing=east;triggered=true
2544	minecraft:white_terracotta	
2545	minecraft:orange_terracotta	
2546	minecraft:magenta_terracotta	
2547	minecraft:light_blue_terracotta	
2548	minecraft:yellow_terracotta	
2549	minecraft:lime_terracotta	
2550	minecraft:pink_terracotta	
2551	minecraft:gray_terracotta	
2552	minecraft:light_gray_terracotta	
2553	minecraft:cyan_terracotta	
2554	minecraft:purple_terracotta	
2555	minecraft:blue_terracotta	
2556	minecraft:brown_terracotta	
2557	minecraft:green_terracotta	
2558	minecraft:red_terracotta	
2559	minecraft:black_terracotta	
2560	minecraft:white_stained_glass_pane	east=false;north=false;south=false;west=false
2561	minecraft:orange_stained_glass_pane	east=false;north=false;south=false;west=false
2562	minecraft:magenta_stained_glass_pane	east=false;north=false;south=false;west=false
2563	minecraft:light_blue_stained_glass_pane	east=false;north=false;south=false;west=false
2564	minecraft:yellow_stained_glass_pane	east=false;north=false;south=false;west=false
2565	minecraft:lime_stained_glass_pane	east=false;north=false;south=false;west=false
2566	minecraft:pink_stained_glass_pane	east=false;north=false;south=false;west=false
2567	minecraft:gray_stained_glass_pane	east=false;north=false;south=false;west=false
2568	minecraft:light_gray_stained_glass_pane	east=false;north=false;south=false;west=false
2569	minecraft:cyan_stained_glass_pane	east=false;north=false;south=false;west=false
2570	minecraft:purple_stained_glass_pane	east=false;north=false;south=false;west=false
2571	minecraft:blue_stained_glass_pane	east=false;north=false;south=false;west=false
2572	minecraft:brown_stained_glass_pane	east=false;north=false;south=false;west=false
2573	minecraft:green_stained_glass_pane	east=false;north=false;south=false;west=false
2574	minecraft:red_stained_glass_pane	east=false;north=false;south=false;west=false
2575	minecraft:black_stained_glass_pane	east=false;north=false;south=false;west=false
2576	minecraft:acacia_leaves	check_decay=false;decayable=true
2577	minecraft:dark_oak_leaves	check_decay=false;decayable=true
2580	minecraft:acacia_leaves	check_decay=false;decayable=false
2581	minecraft:dark_oak_leaves	check_decay=false;decayable=false
2584	minecraft:acacia_leaves	check_decay=true;decayable=true
2585	minecraft:dark_oak_leaves	check_decay=true;decayable=true
2588	minecraft:acacia_leaves	check_decay=true;decayable=false
2589	minecraft:dark_oak_leaves	check_decay=true;decayable=false
2592	minecraft:acacia_log	axis=y
2593	minecraft:dark_oak_log	axis=y
2596	minecraft:acacia_log	axis=x
2597	minecraft:dark_oak_log	axis=x
2600	minecraft:acacia_log	axis=z
2601	minecraft:dark_oak_log	axis=z
2604	minecraft:acacia_bark	
2605	minecraft:dark_oak_bark	
2608	minecraft:acacia_stairs	facing=east;half=bottom;shape=straight
2609	minecraft:acacia_stairs	facing=west;half=bottom;shape=straight
2610	minecraft:acacia_stairs	facing=south;half=bottom;shape=straight
2611	minecraft:acacia_stairs	facing=north;half=bottom;shape=straight
2612	minecraft:acacia_stairs	facing=east;half=top;shape=straight
2613	minecraft:acacia_stairs	facing=west;half=top;shape=straight
2614	minecraft:acacia_stairs	facing=south;half=top;shape=straight
2615	minecraft:acacia_stairs	facing=north;half=top;shape=straight
2624	minecraft:dark_oak_stairs	facing=east;half=bottom;shape=straight
2625	minecraft:dark_oak_stairs	facing=west;half=bottom;shape=straight
2626	minecraft:dark_oak_stairs	facing=south;half=bottom;shape=straight
2627	minecraft:dark_oak_stairs	facing=north;half=bottom;shape=straight
2628	minecraft:dark_oak_stairs	facing=east;half=top;shape=straight
2629	minecraft:dark_oak_stairs	facing=west;half=top;shape=straight
2630	minecraft:dark_oak_stairs	facing=south;half=top;shape=straight
2631	minecraft:dark_oak_stairs	facing=north;half=top;shape=straight
2640	minecraft:slime_block	
2656	minecraft:barrier	
2672	minecraft:iron_trapdoor	facing=north;half=bottom;open=false
2673	minecraft:iron_trapdoor	facing=south;half=bottom;open=false
2674	minecraft:iron_trapdoor	facing=west;half=bottom;open=false
2675	minecraft:iron_trapdoor	facing=east;half=bottom;open=false
2676	minecraft:iron_trapdoor	facing=north;half=bottom;open=true
2677	minecraft:iron_trapdoor	facing=south;half=bottom;open=true
2678	minecraft:iron_trapdoor	facing=west;half=bottom;open=true
2679	minecraft:iron_trapdoor	facing=east;half=bottom;open=true
2680	minecraft:iron_trapdoor	facing=north;half=top;open=false
2681	minecraft:iron_trapdoor	facing=south;half=top;open=false
2682	minecraft:iron_trapdoor	facing=west;half=top;open=false
2683	minecraft:iron_trapdoor	facing=east;half=top;open=false
2684	minecraft:iron_trapdoor	facing=north;half=top;open=true
2685	minecraft:iron_trapdoor	facing=south;half=top;open=true
2686	minecraft:iron_trapdoor	facing=west;half=top;open=true
2687	minecraft:iron_trapdoor	facing=east;half=top;open=true
2688	minecraft:prismarine	
2689	minecraft:prismarine_bricks	
2690	minecraft:dark_prismarine	
2704	minecraft:sea_lantern	
2720	minecraft:hay_block	axis=y
2724	minecraft:hay_block	axis=x
2728	minecraft:hay_block	axis=z
2736	minecraft:white_carpet	
2737	minecraft:orange_carpet	
2738	minecraft:magenta_carpet	
2739	minecraft:light_blue_carpet	
2740	minecraft:yellow_carpet	
2741	minecraft:lime_carpet	
2742	minecraft:pink_carpet	
2743	minecraft:gray_carpet	
2744	minecraft:light_gray_carpet	
2745	minecraft:cyan_carpet	
2746	minecraft:purple_carpet	
2747	minecraft:blue_carpet	
2748	minecraft:brown_carpet	
2749	minecraft:green_carpet	
2750	minecraft:red_carpet	
2751	minecraft:black_carpet	
2752	minecraft:terracotta	
2768	minecraft:coal_block	
2784	minecraft:packed_ice	
2800	minecraft:sunflower	half=lower
2801	minecraft:lilac	half=lower
2802	minecraft:tall_grass	half=lower
2803	minecraft:large_fern	half=lower
2804	minecraft:rose_bush	half=lower
2805	minecraft:peony	half=lower
2808	minecraft:peony	half=upper
2809	minecraft:peony	half=upper
2810	minecraft:peony	half=upper
2811	minecraft:peony	half=upper
2816	minecraft:white_banner	rotation=0
2817	minecraft:white_banner	rotation=1
2818	minecraft:white_banner	rotation=2
2819	minecraft:white_banner	rotation=3
2820	minecraft:white_banner	rotation=4
2821	minecraft:white_banner	rotation=5
2822	minecraft:white_banner	rotation=6
2823	minecraft:white_banner	rotation=7
2824	minecraft:white_banner	rotation=8
2825	minecraft:white_banner	rotation=9
2826	minecraft:white_banner	rotation=10
2827	minecraft:white_banner	rotation=11
2828	minecraft:white_banner	rotation=12
2829	minecraft:white_banner	rotation=13
2830	minecraft:white_banner	rotation=14
2831	minecraft:white_banner	rotation=15
2834	minecraft:white_wall_banner	facing=north
2835	minecraft:white_wall_banner	facing=south
2836	minecraft:white_wall_banner	facing=west
2837	minecraft:white_wall_banner	facing=east
2848	minecraft:daylight_detector	inverted=true;power=0
2849	minecraft:daylight_detector	inverted=true;power=1
2850	minecraft:daylight_detector	inverted=true;power=2
2851	minecraft:daylight_detector	inverted=true;power=3
2852	minecraft:daylight_detector	inverted=true;power=4
2853	minecraft:daylight_detector	inverted=true;power=5
2854	minecraft:daylight_detector	inverted=true;power=6
2855	minecraft:daylight_detector	inverted=true;power=7
2856	minecraft:daylight_detector	inverted=true;power=8
2857	minecraft:daylight_detector	inverted=true;power=9
2858	minecraft:daylight_detector	inverted=true;power=10
2859	minecraft:daylight_detector	inverted=true;power=11
2860	minecraft:daylight_detector	inverted=true;power=12
2861	minecraft:daylight_detector	inverted=true;power=13
2862	minecraft:daylight_detector	inverted=true;power=14
2863	minecraft:daylight_detector	inverted=true;power=15
2864	minecraft:red_sandstone	
2865	minecraft:chiseled_red_sandstone	
2866	minecraft:cut_red_sandstone	
2880	minecraft:red_sandstone_stairs	facing=east;half=bottom;shape=straight
2881	minecraft:red_sandstone_stairs	facing=west;half=bottom;shape=straight
2882	minecraft:red_sandstone_stairs	facing=south;half=bottom;shape=straight
2883	minecraft:red_sandstone_stairs	facing=north;half=bottom;shape=straight
2884	minecraft:red_sandstone_stairs	facing=east;half=top;shape=straight
2885	minecraft:red_sandstone_stairs	facing=west;half=top;shape=straight
2886	minecraft:red_sandstone_stairs	facing=south;half=top;shape=straight
2887	minecraft:red_sandstone_stairs	facing=north;half=top;shape=straight
2896	minecraft:red_sandstone_slab	type=double
2904	minecraft:smooth_red_sandstone	
2912	minecraft:red_sandstone_slab	type=bottom
2920	minecraft:red_sandstone_slab	type=top
2928	minecraft:spruce_fence_gate	facing=south;in_wall=false;open=false;powered=false
2929	minecraft:spruce_fence_gate	facing=west;in_wall=false;open=false;powered=false
2930	minecraft:spruce_fence_gate	facing=north;in_wall=false;open=false;powered=false
2931	minecraft:spruce_fence_gate	facing=east;in_wall=false;open=false;powered=false
2932	minecraft:spruce_fence_gate	facing=south;in_wall=false;open=true;powered=false
2933	minecraft:spruce_fence_gate	facing=west;in_wall=false;open=true;powered=false
2934	minecraft:spruce_fence_gate	facing=north;in_wall=false;open=true;powered=false
2935	minecraft:spruce_fence_gate	facing=east;in_wall=false;open=true;powered=false
2936	minecraft:spruce_fence_gate	facing=south;in_wall=false;open=false;powered=true
2937	minecraft:spruce_fence_gate	facing=west;in_wall=false;open=false;powered=true
2938	minecraft:spruce_fence_gate	facing=north;in_wall=false;open=false;powered=true
2939	minecraft:spruce_fence_gate	facing=east;in_wall=false;open=false;powered=true
2940	minecraft:spruce_fence_gate	facing=south;in_wall=false;open=true;powered=true
2941	minecraft:spruce_fence_gate	facing=west;in_wall=false;open=true;powered=true
2942	minecraft:spruce_fence_gate	facing=north;in_wall=false;open=true;powered=true
2943	minecraft:spruce_fence_gate	facing=east;in_wall=false;open=true;powered=true
2944	minecraft:birch_fence_gate	facing=south;in_wall=false;open=false;powered=false
2945	minecraft:birch_fence_gate	facing=west;in_wall=false;open=false;powered=false
2946	minecraft:birch_fence_gate	facing=north;in_wall=false;open=false;powered=false
2947	minecraft:birch_fence_gate	facing=east;in_wall=false;open=false;powered=false
2948	minecraft:birch_fence_gate	facing=south;in_wall=false;open=true;powered=false
2949	minecraft:birch_fence_gate	facing=west;in_wall=false;open=true;powered=false
2950	minecraft:birch_fence_gate	facing=north;in_wall=false;open=true;powered=false
2951	minecraft:birch_fence_gate	facing=east;in_wall=false;open=true;powered=false
2952	minecraft:birch_fence_gate	facing=south;in_wall=false;open=false;powered=true
2953	minecraft:birch_fence_gate	facing=west;in_wall=false;open=false;powered=true
2954	minecraft:birch_fence_gate	facing=north;in_wall=false;open=false;powered=true
2955	minecraft:birch_fence_gate	facing=east;in_wall=false;open=false;powered=true
2956	minecraft:birch_fence_gate	facing=south;in_wall=false;open=true;powered=true
2957	minecraft:birch_fence_gate	facing=west;in_wall=false;open=true;powered=true
2958	minecraft:birch_fence_gate	facing=north;in_wall=false;open=true;powered=true
2959	minecraft:birch_fence_gate	facing=east;in_wall=false;open=true;powered=true
2960	minecraft:jungle_fence_gate	facing=south;in_wall=false;open=false;powered=false
2961	minecraft:jungle_fence_gate	facing=west;in_wall=false;open=false;powered=false
2962	minecraft:jungle_fence_gate	facing=north;in_wall=false;open=false;powered=false
2963	minecraft:jungle_fence_gate	facing=east;in_wall=false;open=false;powered=false
2964	minecraft:jungle_fence_gate	facing=south;in_wall=false;open=true;powered=false
2965	minecraft:jungle_fence_gate	facing=west;in_wall=false;open=true;powered=false
2966	minecraft:jungle_fence_gate	facing=north;in_wall=false;open=true;powered=false
2967	minecraft:jungle_fence_gate	facing=east;in_wall=false;open=true;powered=false
2968	minecraft:jungle_fence_gate	facing=south;in_wall=false;open=false;powered=true
2969	minecraft:jungle_fence_gate	facing=west;in_wall=false;open=false;powered=true
2970	minecraft:jungle_fence_gate	facing=north;in_wall=false;open=false;powered=true
2971	minecraft:jungle_fence_gate	facing=east;in_wall=false;open=false;powered=true
2972	minecraft:jungle_fence_gate	facing=south;in_wall=false;open=true;powered=true
2973	minecraft:jungle_fence_gate	facing=west;in_wall=false;open=true;powered=true
2974	minecraft:jungle_fence_gate	facing=north;in_wall=false;open=true;powered=true
2975	minecraft:jungle_fence_gate	facing=east;in_wall=false;open=true;powered=true
2976	minecraft:dark_oak_fence_gate	facing=south;in_wall=false;open=false;powered=false
2977	minecraft:dark_oak_fence_gate	facing=west;in_wall=false;open=false;powered=false
2978	minecraft:dark_oak_fence_gate	facing=north;in_wall=false;open=false;powered=false
2979	minecraft:dark_oak_fence_gate	facing=east;in_wall=false;open=false;powered=false
2980	minecraft:dark_oak_fence_gate	facing=south;in_wall=false;open=true;powered=false
2981	minecraft:dark_oak_fence_gate	facing=west;in_wall=false;open=true;powered=false
2982	minecraft:dark_oak_fence_gate	facing=north;in_wall=false;open=true;powered=false
2983	minecraft:dark_oak_fence_gate	facing=east;in_wall=false;open=true;powered=false
2984	minecraft:dark_oak_fence_gate	facing=south;in_wall=false;open=false;powered=true
2985	minecraft:dark_oak_fence_gate	facing=west;in_wall=false;open=false;powered=true
2986	minecraft:dark_oak_fence_gate	facing=north;in_wall=false;open=false;powered=true
2987	minecraft:dark_oak_fence_gate	facing=east;in_wall=false;open=false;powered=true
2988	minecraft:dark_oak_fence_gate	facing=south;in_wall=false;open=true;powered=true
2989	minecraft:dark_oak_fence_gate	facing=west;in_wall=false;open=true;powered=true
2990	minecraft:dark_oak_fence_gate	facing=north;in_wall=false;open=true;powered=true
2991	minecraft:dark_oak_fence_gate	facing=east;in_wall=false;open=true;powered=true
2992	minecraft:acacia_fence_gate	facing=south;in_wall=false;open=false;powered=false
2993	minecraft:acacia_fence_gate	facing=west;in_wall=false;open=false;powered=false
2994	minecraft:acacia_fence_gate	facing=north;in_wall=false;open=false;powered=false
2995	minecraft:acacia_fence_gate	facing=east;in_wall=false;open=false;powered=false
2996	minecraft:acacia_fence_gate	facing=south;in_wall=false;open=true;powered=false
2997	minecraft:acacia_fence_gate	facing=west;in_wall=false;open=true;powered=false
2998	minecraft:acacia_fence_gate	facing=north;in_wall=false;open=true;powered=false
2999	minecraft:acacia_fence_gate	facing=east;in_wall=false;open=true;powered=false
3000	minecraft:acacia_fence_gate	facing=south;in_wall=false;open=false;powered=true
3001	minecraft:acacia_fence_gate	facing=west;in_wall=false;open=false;powered=true
3002	minecraft:acacia_fence_gate	facing=north;in_wall=false;open=false;powered=true
3003	minecraft:acacia_fence_gate	facing=east;in_wall=false;open=false;powered=true
3004	minecraft:acacia_fence_gate	facing=south;in_wall=false;open=true;powered=true
3005	minecraft:acacia_fence_gate	facing=west;in_wall=false;open=true;powered=true
3006	minecraft:acacia_fence_gate	facing=north;in_wall=false;open=true;powered=true
3007	minecraft:acacia_fence_gate	facing=east;in_wall=false;open=true;powered=true
3008	minecraft:spruce_fence	east=false;north=false;south=false;west=false
3024	minecraft:birch_fence	east=false;north=false;south=false;west=false
3040	minecraft:jungle_fence	east=false;north=false;south=false;west=false
3056	minecraft:dark_oak_fence	east=false;north=false;south=false;west=false
3072	minecraft:acacia_fence	east=false;north=false;south=false;west=false
3088	minecraft:spruce_door	facing=east;half=lower;hinge=right;open=false;powered=false
3089	minecraft:spruce_door	facing=south;half=lower;hinge=right;open=false;powered=false
3090	minecraft:spruce_door	facing=west;half=lower;hinge=right;open=false;powered=false
3091	minecraft:spruce_door	facing=north;half=lower;hinge=right;open=false;powered=false
3092	minecraft:spruce_door	facing=east;half=lower;hinge=right;open=true;powered=false
3093	minecraft:spruce_door	facing=south;half=lower;hinge=right;open=true;powered=false
3094	minecraft:spruce_door	facing=west;half=lower;hinge=right;open=true;powered=false
3095	minecraft:spruce_door	facing=north;half=lower;hinge=right;open=true;powered=false
3096	minecraft:spruce_door	facing=east;half=upper;hinge=left;open=false;powered=false
3097	minecraft:spruce_door	facing=east;half=upper;hinge=right;open=false;powered=false
3098	minecraft:spruce_door	facing=east;half=upper;hinge=left;open=false;powered=true
3099	minecraft:spruce_door	facing=east;half=upper;hinge=right;open=false;powered=true
3104	minecraft:birch_door	facing=east;half=lower;hinge=right;open=false;powered=false
3105	minecraft:birch_door	facing=south;half=lower;hinge=right;open=false;powered=false
3106	minecraft:birch_door	facing=west;half=lower;hinge=right;open=false;powered=false
3107	minecraft:birch_door	facing=north;half=lower;hinge=right;open=false;powered=false
3108	minecraft:birch_door	facing=east;half=lower;hinge=right;open=true;powered=false
3109	minecraft:birch_door	facing=south;half=lower;hinge=right;open=true;powered=false
3110	minecraft:birch_door	facing=west;half=lower;hinge=right;open=true;powered=false
3111	minecraft:birch_door	facing=north;half=lower;hinge=right;open=true;powered=false
3112	minecraft:birch_door	facing=east;half=upper;hinge=left;open=false;powered=false
3113	minecraft:birch_door	facing=east;half=upper;hinge=right;open=false;powered=false
3114	minecraft:birch_door	facing=east;half=upper;hinge=left;open=false;powered=true
3115	minecraft:birch_door	facing=east;half=upper;hinge=right;open=false;powered=true
3120	minecraft:jungle_door	facing=east;half=lower;hinge=right;open=false;powered=false
3121	minecraft:jungle_door	facing=south;half=lower;hinge=right;open=false;powered=false
3122	minecraft:jungle_door	facing=west;half=lower;hinge=right;open=false;powered=false
3123	minecraft:jungle_door	facing=north;half=lower;hinge=right;open=false;powered=false
3124	minecraft:jungle_door	facing=east;half=lower;hinge=right;open=true;powered=false
3125	minecraft:jungle_door	facing=south;half=lower;hinge=right;open=true;powered=false
3126	minecraft:jungle_door	facing=west;half=lower;hinge=right;open=true;powered=false
3127	minecraft:jungle_door	facing=north;half=lower;hinge=right;open=true;powered=false
3128	minecraft:jungle_door	facing=east;half=upper;hinge=left;open=false;powered=false
3129	minecraft:jungle_door	facing=east;half=upper;hinge=right;open=false;powered=false
3130	minecraft:jungle_door	facing=east;half=upper;hinge=left;open=false;powered=true
3131	minecraft:jungle_door	facing=east;half=upper;hinge=right;open=false;powered=true
3136	minecraft:acacia_door	facing=east;half=lower;hinge=right;open=false;powered=false
3137	minecraft:acacia_door	facing=south;half=lower;hinge=right;open=false;powered=false
3138	minecraft:acacia_door	facing=west;half=lower;hinge=right;open=false;powered=false
3139	minecraft:acacia_door	facing=north;half=lower;hinge=right;open=false;powered=false
3140	minecraft:acacia_door	facing=east;half=lower;hinge=right;open=true;powered=false
3141	minecraft:acacia_door	facing=south;half=lower;hinge=right;open=true;powered=false
3142	minecraft:acacia_door	facing=west;half=lower;hinge=right;open=true;powered=false
3143	minecraft:acacia_door	facing=north;half=lower;hinge=right;open=true;powered=false
3144	minecraft:acacia_door	facing=east;half=upper;hinge=left;open=false;powered=false
3145	minecraft:acacia_door	facing=east;half=upper;hinge=right;open=false;powered=false
3146	minecraft:acacia_door	facing=east;half=upper;hinge=left;open=false;powered=true
3147	minecraft:acacia_door	facing=east;half=upper;hinge=right;open=false;powered=true
3152	minecraft:dark_oak_door	facing=east;half=lower;hinge=right;open=false;powered=false
3153	minecraft:dark_oak_door	facing=south;half=lower;hinge=right;open=false;powered=false
3154	minecraft:dark_oak_door	facing=west;half=lower;hinge=right;open=false;powered=false
3155	minecraft:dark_oak_door	facing=north;half=lower;hinge=right;open=false;powered=false
3156	minecraft:dark_oak_door	facing=east;half=lower;hinge=right;open=true;powered=false
3157	minecraft:dark_oak_door	facing=south;half=lower;hinge=right;open=true;powered=false
3158	minecraft:dark_oak_door	facing=west;half=lower;hinge=right;open=true;powered=false
3159	minecraft:dark_oak_door	facing=north;half=lower;hinge=right;open=true;powered=false
3160	minecraft:dark_oak_door	facing=east;half=upper;hinge=left;open=false;powered=false
3161	minecraft:dark_oak_door	facing=east;half=upper;hinge=right;open=false;powered=false
3162	minecraft:dark_oak_door	facing=east;half=upper;hinge=left;open=false;powered=true
3163	minecraft:dark_oak_door	facing=east;half=upper;hinge=right;open=false;powered=true
3168	minecraft:end_rod	facing=down
3169	minecraft:end_rod	facing=up
3170	minecraft:end_rod	facing=north
3171	minecraft:end_rod	facing=south
3172	minecraft:end_rod	facing=west
3173	minecraft:end_rod	facing=east
3184	minecraft:chorus_plant	down=false;east=false;north=false;south=false;up=false;west=false
3200	minecraft:chorus_flower	age=0
3201	minecraft:chorus_flower	age=1
3202	minecraft:chorus_flower	age=2
3203	minecraft:chorus_flower	age=3
3204	minecraft:chorus_flower	age=4
3205	minecraft:chorus_flower	age=5
3216	minecraft:purpur_block	
3232	minecraft:purpur_pillar	axis=y
3236	minecraft:purpur_pillar	axis=x
3240	minecraft:purpur_pillar	axis=z
3248	minecraft:purpur_stairs	facing=east;half=bottom;shape=straight
3249	minecraft:purpur_stairs	facing=west;half=bottom;shape=straight
3250	minecraft:purpur_stairs	facing=south;half=bottom;shape=straight
3251	minecraft:purpur_stairs	facing=north;half=bottom;shape=straight
3252	minecraft:purpur_stairs	facing=east;half=top;shape=straight
3253	minecraft:purpur_stairs	facing=west;half=top;shape=straight
3254	minecraft:purpur_stairs	facing=south;half=top;shape=straight
3255	minecraft:purpur_stairs	facing=north;half=top;shape=straight
3264	minecraft:purpur_slab	type=double
3280	minecraft:purpur_slab	type=bottom
3288	minecraft:purpur_slab	type=top
3296	minecraft:end_stone_bricks	
3312	minecraft:beetroots	age=0
3313	minecraft:beetroots	age=1
3314	minecraft:beetroots	age=2
3315	minecraft:beetroots	age=3
3328	minecraft:grass_path	
3344	minecraft:end_gateway	
3360	minecraft:repeating_command_block	conditional=false;facing=down
3361	minecraft:repeating_command_block	conditional=false;facing=up
3362	minecraft:repeating_command_block	conditional=false;facing=north
3363	minecraft:repeating_command_block	conditional=false;facing=south
3364	minecraft:repeating_command_block	conditional=false;facing=west
3365	minecraft:repeating_command_block	conditional=false;facing=east
3368	minecraft:repeating_command_block	conditional=true;facing=down
3369	minecraft:repeating_command_block	conditional=true;facing=up
3370	minecraft:repeating_command_block	conditional=true;facing=north
3371	minecraft:repeating_command_block	conditional=true;facing=south
3372	minecraft:repeating_command_block	conditional=true;facing=west
3373	minecraft:repeating_command_block	conditional=true;facing=east
3376	minecraft:chain_command_block	conditional=false;facing=down
3377	minecraft:chain_command_block	conditional=false;facing=up
3378	minecraft:chain_command_block	conditional=false;facing=north
3379	minecraft:chain_command_block	conditional=false;facing=south
3380	minecraft:chain_command_block	conditional=false;facing=west
3381	minecraft:chain_command_block	conditional=false;facing=east
3384	minecraft:chain_command_block	conditional=true;facing=down
3385	minecraft:chain_command_block	conditional=true;facing=up
3386	minecraft:chain_command_block	conditional=true;facing=north
3387	minecraft:chain_command_block	conditional=true;facing=south
3388	minecraft:chain_command_block	conditional=true;facing=west
3389	minecraft:chain_command_block	conditional=true;facing=east
3392	minecraft:frosted_ice	age=0
3393	minecraft:frosted_ice	age=1
3394	minecraft:frosted_ice	age=2
3395	minecraft:frosted_ice	age=3
3408	minecraft:magma_block	
3424	minecraft:nether_wart_block	
3440	minecraft:red_nether_bricks	
3456	minecraft:bone_block	axis=y
3460	minecraft:bone_block	axis=x
3464	minecraft:bone_block	axis=z
3472	minecraft:structure_void	
3488	minecraft:observer	facing=down;powered=false
3489	minecraft:observer	facing=up;powered=false
3490	minecraft:observer	facing=north;powered=false
3491	minecraft:observer	facing=south;powered=false
3492	minecraft:observer	facing=west;powered=false
3493	minecraft:observer	facing=east;powered=false
3496	minecraft:observer	facing=down;powered=true
3497	minecraft:observer	facing=up;powered=true
3498	minecraft:observer	facing=north;powered=true
3499	minecraft:observer	facing=south;powered=true
3500	minecraft:observer	facing=west;powered=true
3501	minecraft:observer	facing=east;powered=true
3504	minecraft:white_shulker_box	facing=down
3505	minecraft:white_shulker_box	facing=up
3506	minecraft:white_shulker_box	facing=north
3507	minecraft:white_shulker_box	facing=south
3508	minecraft:white_shulker_box	facing=west
3509	minecraft:white_shulker_box	facing=east
3520	minecraft:orange_shulker_box	facing=down
3521	minecraft:orange_shulker_box	facing=up
3522	minecraft:orange_shulker_box	facing=north
3523	minecraft:orange_shulker_box	facing=south
3524	minecraft:orange_shulker_box	facing=west
3525	minecraft:orange_shulker_box	facing=east
3536	minecraft:magenta_shulker_box	facing=down
3537	minecraft:magenta_shulker_box	facing=up
3538	minecraft:magenta_shulker_box	facing=north
3539	minecraft:magenta_shulker_box	facing=south
3540	minecraft:magenta_shulker_box	facing=west
3541	minecraft:magenta_shulker_box	facing=east
3552	minecraft:light_blue_shulker_box	facing=down
3553	minecraft:light_blue_shulker_box	facing=up
3554	minecraft:light_blue_shulker_box	facing=north
3555	minecraft:light_blue_shulker_box	facing=south
3556	minecraft:light_blue_shulker_box	facing=west
3557	minecraft:light_blue_shulker_box	facing=east
3568	minecraft:yellow_shulker_box	facing=down
3569	minecraft:yellow_shulker_box	facing=up
3570	minecraft:yellow_shulker_box	facing=north
3571	minecraft:yellow_shulker_box	facing=south
3572	minecraft:yellow_shulker_box	facing=west
3573	minecraft:yellow_shulker_box	facing=east
3584	minecraft:lime_shulker_box	facing=down
3585	minecraft:lime_shulker_box	facing=up
3586	minecraft:lime_shulker_box	facing=north
3587	minecraft:lime_shulker_box	facing=south
3588	minecraft:lime_shulker_box	facing=west
3589	minecraft:lime_shulker_box	facing=east
3600	minecraft:pink_shulker_box	facing=down
3601	minecraft:pink_shulker_box	facing=up
3602	minecraft:pink_shulker_box	facing=north
3603	minecraft:pink_shulker_box	facing=south
3604	minecraft:pink_shulker_box	facing=west
3605	minecraft:pink_shulker_box	facing=east
3616	minecraft:gray_shulker_box	facing=down
3617	minecraft:gray_shulker_box	facing=up
3618	minecraft:gray_shulker_box	facing=north
3619	minecraft:gray_shulker_box	facing=south
3620	minecraft:gray_shulker_box	facing=west
3621	minecraft:gray_shulker_box	facing=east
3632	minecraft:light_gray_shulker_box	facing=down
3633	minecraft:light_gray_shulker_box	facing=up
3634	minecraft:light_gray_shulker_box	facing=north
3635	minecraft:light_gray_shulker_box	facing=south
3636	minecraft:light_gray_shulker_box	facing=west
3637	minecraft:light_gray_shulker_box	facing=east
3648	minecraft:cyan_shulker_box	facing=down
3649	minecraft:cyan_shulker_box	facing=up
3650	minecraft:cyan_shulker_box	facing=north
3651	minecraft:cyan_shulker_box	facing=south
3652	minecraft:cyan_shulker_box	facing=west
3653	minecraft:cyan_shulker_box	facing=east
3664	minecraft:purple_shulker_box	facing=down
3665	minecraft:purple_shulker_box	facing=up
3666	minecraft:purple_shulker_box	facing=north
3667	minecraft:purple_shulker_box	facing=south
3668	minecraft:purple_shulker_box	facing=west
3669	minecraft:purple_shulker_box	facing=east
3680	minecraft:blue_shulker_box	facing=down
3681	minecraft:blue_shulker_box	facing=up
3682	minecraft:blue_shulker_box	facing=north
3683	minecraft:blue_shulker_box	facing=south
3684	minecraft:blue_shulker_box	facing=west
3685	minecraft:blue_shulker_box	facing=east
3696	minecraft:brown_shulker_box	facing=down
3697	minecraft:brown_shulker_box	facing=up
3698	minecraft:brown_shulker_box	facing=north
3699	minecraft:brown_shulker_box	facing=south
3700	minecraft:brown_shulker_box	facing=west
3701	minecraft:brown_shulker_box	facing=east
3712	minecraft:green_shulker_box	facing=down
3713	minecraft:green_shulker_box	facing=up
3714	minecraft:green_shulker_box	facing=north
3715	minecraft:green_shulker_box	facing=south
3716	minecraft:green_shulker_box	facing=west
3717	minecraft:green_shulker_box	facing=east
3728	minecraft:red_shulker_box	facing=down
3729	minecraft:red_shulker_box	facing=up
3730	minecraft:red_shulker_box	facing=north
3731	minecraft:red_shulker_box	facing=south
3732	minecraft:red_shulker_box	facing=west
3733	minecraft:red_shulker_box	facing=east
3744	minecraft:black_shulker_box	facing=down
3745	minecraft:black_shulker_box	facing=up
3746	minecraft:black_shulker_box	facing=north
3747	minecraft:black_shulker_box	facing=south
3748	minecraft:black_shulker_box	facing=west
3749	minecraft:black_shulker_box	facing=east
3760	minecraft:white_glazed_terracotta	facing=south
3761	minecraft:white_glazed_terracotta	facing=west
3762	minecraft:white_glazed_terracotta	facing=north
3763	minecraft:white_glazed_terracotta	facing=east
3776	minecraft:orange_glazed_terracotta	facing=south
3777	minecraft:orange_glazed_terracotta	facing=west
3778	minecraft:orange_glazed_terracotta	facing=north
3779	minecraft:orange_glazed_terracotta	facing=east
3792	minecraft:magenta_glazed_terracotta	facing=south
3793	minecraft:magenta_glazed_terracotta	facing=west
3794	minecraft:magenta_glazed_terracotta	facing=north
3795	minecraft:magenta_glazed_terracotta	facing=east
3808	minecraft:light_blue_glazed_terracotta	facing=south
3809	minecraft:light_blue_glazed_terracotta	facing=west
3810	minecraft:light_blue_glazed_terracotta	facing=north
3811	minecraft:light_blue_glazed_terracotta	facing=east
3824	minecraft:yellow_glazed_terracotta	facing=south
3825	minecraft:yellow_glazed_terracotta	facing=west
3826	minecraft:yellow_glazed_terracotta	facing=north
3827	minecraft:yellow_glazed_terracotta	facing=east
3840	minecraft:lime_glazed_terracotta	facing=south
3841	minecraft:lime_glazed_terracotta	facing=west
3842	minecraft:lime_glazed_terracotta	facing=north
3843	minecraft:lime_glazed_terracotta	facing=east
3856	minecraft:pink_glazed_terracotta	facing=south
3857	minecraft:pink_glazed_terracotta	facing=west
3858	minecraft:pink_glazed_terracotta	facing=north
3859	minecraft:pink_glazed_terracotta	facing=east
3872	minecraft:gray_glazed_terracotta	facing=south
3873	minecraft:gray_glazed_terracotta	facing=west
3874	minecraft:gray_glazed_terracotta	facing=north
3875	minecraft:gray_glazed_terracotta	facing=east
3888	minecraft:light_gray_glazed_terracotta	facing=south
3889	minecraft:light_gray_glazed_terracotta	facing=west
3890	minecraft:light_gray_glazed_terracotta	facing=north
3891	minecraft:light_gray_glazed_terracotta	facing=east
3904	minecraft:cyan_glazed_terracotta	facing=south
3905	minecraft:cyan_glazed_terracotta	facing=west
3906	minecraft:cyan_glazed_terracotta	facing=north
3907	minecraft:cyan_glazed_terracotta	facing=east
3920	minecraft:purple_glazed_terracotta	facing=south
3921	minecraft:purple_glazed_terracotta	facing=west
3922	minecraft:purple_glazed_terracotta	facing=north
3923	minecraft:purple_glazed_terracotta	facing=east
3936	minecraft:blue_glazed_terracotta	facing=south
3937	minecraft:blue_glazed_terracotta	facing=west
3938	minecraft:blue_glazed_terracotta	facing=north
3939	minecraft:blue_glazed_terracotta	facing=east
3952	minecraft:brown_glazed_terracotta	facing=south
3953	minecraft:brown_glazed_terracotta	facing=west
3954	minecraft:brown_glazed_terracotta	facing=north
3955	minecraft:brown_glazed_terracotta	facing=east
3968	minecraft:green_glazed_terracotta	facing=south
3969	minecraft:green_glazed_terracotta	facing=west
3970	minecraft:green_glazed_terracotta	facing=north
3971	minecraft:green_glazed_terracotta	facing=east
3984	minecraft:red_glazed_terracotta	facing=south
3985	minecraft:red_glazed_terracotta	facing=west
3986	minecraft:red_glazed_terracotta	facing=north
3987	minecraft:red_glazed_terracotta	facing=east
4000	minecraft:black_glazed_terracotta	facing=south
4001	minecraft:black_glazed_terracotta	facing=west
4002	minecraft:black_glazed_terracotta	facing=north
4003	minecraft:black_glazed_terracotta	facing=east
4016	minecraft:white_concrete	
4017	minecraft:orange_concrete	
4018	minecraft:magenta_concrete	
4019	minecraft:light_blue_concrete	
4020	minecraft:yellow_concrete	
4021	minecraft:lime_concrete	
4022	minecraft:pink_concrete	
4023	minecraft:gray_concrete	
4024	minecraft:light_gray_concrete	
4025	minecraft:cyan_concrete	
4026	minecraft:purple_concrete	
4027	minecraft:blue_concrete	
4028	minecraft:brown_concrete	
4029	minecraft:green_concrete	
4030	minecraft:red_concrete	
4031	minecraft:black_concrete	
4032	minecraft:white_concrete_powder	
4033	minecraft:orange_concrete_powder	
4034	minecraft:magenta_concrete_powder	
4035	minecraft:light_blue_concrete_powder	
4036	minecraft:yellow_concrete_powder	
4037	minecraft:lime_concrete_powder	
4038	minecraft:pink_concrete_powder	
4039	minecraft:gray_concrete_powder	
4040	minecraft:light_gray_concrete_powder	
4041	minecraft:cyan_concrete_powder	
4042	minecraft:purple_concrete_powder	
4043	minecraft:blue_concrete_powder	
4044	minecraft:brown_concrete_powder	
4045	minecraft:green_concrete_powder	
4046	minecraft:red_concrete_powder	
4047	minecraft:black_concrete_powder	
4080	minecraft:structure_block	mode=save
4081	minecraft:structure_block	mode=load
4082	minecraft:structure_block	mode=corner
4083	minecraft:structure_block	mode=data
"#;
}
pub mod materials {
    //! The material list: how many of which item a schematic needs (`MaterialListUtils`).

    use crate::schematic::BlockState;
    use std::collections::BTreeMap;

    /// How many items of the block's item one cell of `state` takes (`MaterialCache` and
    /// `overrideStackSize`): 0 for parts placed with another (a door's top, a bed's head), the
    /// count of slabs, snow layers, candles, pickles, eggs, petals and multiface faces.
    pub fn items_for_state(state: &BlockState) -> u32 {
        if state.is_air() || state.is_void() {
            return 0;
        }
        let name = state.name.as_str();
        let p = |k: &str| state.prop(k);
        let num = |k: &str| p(k).and_then(|v| v.parse::<u32>().ok()).unwrap_or(1);
        match name {
            "minecraft:piston_head" | "minecraft:moving_piston" | "minecraft:nether_portal" | "minecraft:end_portal" | "minecraft:end_gateway" | "minecraft:fire" | "minecraft:soul_fire" | "minecraft:bubble_column" | "minecraft:frosted_ice" => return 0,
            "minecraft:snow" => return num("layers"),
            "minecraft:sea_pickle" => return num("pickles"),
            "minecraft:turtle_egg" | "minecraft:sniffer_egg" => return num("eggs"),
            "minecraft:pink_petals" | "minecraft:wildflowers" => return num("flower_amount"),
            "minecraft:leaf_litter" => return num("segment_amount"),
            _ => {}
        }
        if name.ends_with("candle") && p("candles").is_some() {
            return num("candles");
        }
        if p("type") == Some("double") && name.ends_with("_slab") {
            return 2;
        }
        if p("half") == Some("upper") {
            // Doors, tall flowers, tall grass, small dripleaf: the lower half places both
            // (stairs and trapdoors use top/bottom, not upper/lower).
            return 0;
        }
        if p("part") == Some("head") && name.ends_with("_bed") {
            return 0;
        }
        if matches!(name, "minecraft:glow_lichen" | "minecraft:sculk_vein" | "minecraft:resin_clump") {
            let faces = ["north", "east", "south", "west", "up", "down"]
                .iter()
                .filter(|f| p(f) == Some("true"))
                .count() as u32;
            return faces.max(1);
        }
        1
    }

    /// The item of a block with none of its own, which is what placed it (`getCloneItemStack`).
    pub fn planted_by(block: &str) -> Option<&'static str> {
        Some(match block {
            "minecraft:pumpkin_stem" | "minecraft:attached_pumpkin_stem" => "minecraft:pumpkin_seeds",
            "minecraft:melon_stem" | "minecraft:attached_melon_stem" => "minecraft:melon_seeds",
            "minecraft:wheat" => "minecraft:wheat_seeds",
            "minecraft:carrots" => "minecraft:carrot",
            "minecraft:potatoes" => "minecraft:potato",
            "minecraft:beetroots" => "minecraft:beetroot_seeds",
            "minecraft:torchflower_crop" => "minecraft:torchflower_seeds",
            "minecraft:bamboo_sapling" => "minecraft:bamboo",
            "minecraft:sweet_berry_bush" => "minecraft:sweet_berries",
            "minecraft:cave_vines" | "minecraft:cave_vines_plant" => "minecraft:glow_berries",
            "minecraft:big_dripleaf_stem" => "minecraft:big_dripleaf",
            "minecraft:kelp_plant" => "minecraft:kelp",
            "minecraft:twisting_vines_plant" => "minecraft:twisting_vines",
            "minecraft:weeping_vines_plant" => "minecraft:weeping_vines",
            _ => return None,
        })
    }

    /// One line of the list.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Material {
        pub item: String,
        pub total: u64,
        pub missing: u64,
        pub available: u64,
    }

    impl Material {
        /// Still to fetch: what's missing in the world beyond what the player carries.
        pub fn to_fetch(&self) -> u64 {
            self.missing.saturating_sub(self.available)
        }
    }

    /// Builds the list from (item, count total, count missing) triples and the inventory's counts.
    pub fn build_list(
        totals: &BTreeMap<String, u64>,
        missing: &BTreeMap<String, u64>,
        inventory: &BTreeMap<String, u64>,
    ) -> Vec<Material> {
        let mut list: Vec<Material> = totals
            .iter()
            .map(|(item, &total)| Material {
                item: item.clone(),
                total,
                missing: missing.get(item).copied().unwrap_or(0),
                available: inventory.get(item).copied().unwrap_or(0),
            })
            .collect();
        // Most missing first, then most needed, then by name: what to fetch on top.
        list.sort_by(|a, b| {
            b.to_fetch()
                .cmp(&a.to_fetch())
                .then(b.missing.cmp(&a.missing))
                .then(b.total.cmp(&a.total))
                .then(a.item.cmp(&b.item))
        });
        list
    }

    /// `64 x 3 + 5` style counts, as Litematica's list shows them.
    pub fn stacks(count: u64, stack: u64) -> String {
        let stack = stack.max(1);
        if count < stack {
            return count.to_string();
        }
        let (s, r) = (count / stack, count % stack);
        if r == 0 { format!("{count} ({s}x{stack})") } else { format!("{count} ({s}x{stack}+{r})") }
    }

    /// The list as a table for a spreadsheet: tab-separated with a header row, which Excel and others
    /// split into columns when pasted. `name` gives an item's readable name.
    pub fn table(list: &[Material], name: impl Fn(&str) -> String) -> String {
        let mut out = String::from("Item\tMissing\tTotal\tCarried\tTo fetch\tItem ID\r\n");
        for m in list {
            out += &format!("{}\t{}\t{}\t{}\t{}\t{}\r\n", name(&m.item), m.missing, m.total, m.available, m.to_fetch(), m.item);
        }
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn special_counts() {
            let st = |n: &str, p: &[(&str, &str)]| BlockState::new(n, p);
            assert_eq!(items_for_state(&st("minecraft:stone", &[])), 1);
            assert_eq!(items_for_state(&st("minecraft:oak_slab", &[("type", "double")])), 2);
            assert_eq!(items_for_state(&st("minecraft:oak_slab", &[("type", "top")])), 1);
            assert_eq!(items_for_state(&st("minecraft:snow", &[("layers", "5")])), 5);
            assert_eq!(items_for_state(&st("minecraft:oak_door", &[("half", "upper"), ("facing", "north")])), 0);
            assert_eq!(items_for_state(&st("minecraft:oak_door", &[("half", "lower"), ("facing", "north")])), 1);
            assert_eq!(items_for_state(&st("minecraft:tall_grass", &[("half", "upper")])), 0);
            assert_eq!(items_for_state(&st("minecraft:oak_stairs", &[("half", "top"), ("facing", "north")])), 1);
            assert_eq!(items_for_state(&st("minecraft:red_bed", &[("part", "head")])), 0);
            assert_eq!(items_for_state(&st("minecraft:white_candle", &[("candles", "3")])), 3);
            assert_eq!(items_for_state(&st("minecraft:glow_lichen", &[("north", "true"), ("up", "true"), ("south", "false")])), 2);
            assert_eq!(items_for_state(&BlockState::air()), 0);
        }

        #[test]
        fn list_order_and_stacks() {
            let totals = BTreeMap::from([("a".to_string(), 10), ("b".to_string(), 100)]);
            let missing = BTreeMap::from([("a".to_string(), 10), ("b".to_string(), 5)]);
            let inv = BTreeMap::from([("b".to_string(), 64)]);
            let list = build_list(&totals, &missing, &inv);
            assert_eq!(list[0].item, "a");
            assert_eq!(list[1].to_fetch(), 0);
            assert_eq!(stacks(200, 64), "200 (3x64+8)");
            assert_eq!(stacks(12, 64), "12");
        }

        #[test]
        fn table_has_a_header_and_a_row_per_item() {
            let list = [Material { item: "minecraft:stone".into(), total: 10, missing: 7, available: 3 }];
            let text = table(&list, |_| "Stone".to_string());
            assert_eq!(text, "Item\tMissing\tTotal\tCarried\tTo fetch\tItem ID\r\nStone\t7\t10\t3\t4\tminecraft:stone\r\n");
        }
    }
}
pub mod nbt {
    //! A small reader for Java Edition's binary NBT (big endian), enough for `.litematic` files.

    use std::collections::BTreeMap;

    #[derive(Clone, Debug, PartialEq)]
    pub enum Tag {
        Byte(i8),
        Short(i16),
        Int(i32),
        Long(i64),
        Float(f32),
        Double(f64),
        ByteArray(Vec<i8>),
        String(String),
        List(Vec<Tag>),
        Compound(BTreeMap<String, Tag>),
        IntArray(Vec<i32>),
        LongArray(Vec<i64>),
    }

    impl Tag {
        pub fn get(&self, key: &str) -> Option<&Tag> {
            match self {
                Tag::Compound(map) => map.get(key),
                _ => None,
            }
        }
        pub fn compound(&self) -> Option<&BTreeMap<String, Tag>> {
            match self {
                Tag::Compound(map) => Some(map),
                _ => None,
            }
        }
        pub fn list(&self) -> Option<&[Tag]> {
            match self {
                Tag::List(items) => Some(items),
                _ => None,
            }
        }
        pub fn str(&self) -> Option<&str> {
            match self {
                Tag::String(s) => Some(s),
                _ => None,
            }
        }
        /// Any integer tag as i64.
        pub fn int(&self) -> Option<i64> {
            match *self {
                Tag::Byte(v) => Some(v.into()),
                Tag::Short(v) => Some(v.into()),
                Tag::Int(v) => Some(v.into()),
                Tag::Long(v) => Some(v),
                _ => None,
            }
        }
        pub fn longs(&self) -> Option<&[i64]> {
            match self {
                Tag::LongArray(v) => Some(v),
                _ => None,
            }
        }
        /// Takes `key` out of a compound (to keep a large array without copying it).
        pub fn remove(&mut self, key: &str) -> Option<Tag> {
            match self {
                Tag::Compound(map) => map.remove(key),
                _ => None,
            }
        }
    }

    /// Limits that keep a hostile file from exhausting memory or the stack. Arrays are only as
    /// long as NBT allows (an i32 length); an array is allocated once its bytes are known to be there.
    const MAX_DEPTH: usize = 512;

    struct Reader<'a> {
        data: &'a [u8],
        at: usize,
        /// Long arrays are skipped (read as empty): enough to look at a file's metadata and sizes.
        skip_longs: bool,
    }

    type R<T> = Result<T, String>;

    impl<'a> Reader<'a> {
        fn take(&mut self, n: usize) -> R<&'a [u8]> {
            let end = self.at.checked_add(n).ok_or("NBT: length overflow")?;
            if end > self.data.len() {
                return Err("NBT: unexpected end of data".into());
            }
            let s = &self.data[self.at..end];
            self.at = end;
            Ok(s)
        }
        fn u8(&mut self) -> R<u8> {
            Ok(self.take(1)?[0])
        }
        fn i16(&mut self) -> R<i16> {
            Ok(i16::from_be_bytes(self.take(2)?.try_into().unwrap()))
        }
        fn u16(&mut self) -> R<u16> {
            Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
        }
        fn i32(&mut self) -> R<i32> {
            Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
        }
        fn i64(&mut self) -> R<i64> {
            Ok(i64::from_be_bytes(self.take(8)?.try_into().unwrap()))
        }
        fn len(&mut self) -> R<usize> {
            let n = self.i32()?;
            if n < 0 {
                return Ok(0);
            }
            Ok(n as usize)
        }
        fn string(&mut self) -> R<String> {
            let n = self.u16()? as usize;
            let bytes = self.take(n)?;
            // Modified UTF-8: fine as lossy UTF-8 for block and region names.
            Ok(String::from_utf8_lossy(bytes).into_owned())
        }
        // Keep the adapted upstream reader's portable `chunks_exact` idiom rather than
        // raising the toolchain floor for nightly-era `slice::as_chunks` suggestions.
        #[allow(clippy::chunks_exact_to_as_chunks)]
        fn payload(&mut self, kind: u8, depth: usize) -> R<Tag> {
            if depth > MAX_DEPTH {
                return Err("NBT: nested too deeply".into());
            }
            Ok(match kind {
                1 => Tag::Byte(self.u8()? as i8),
                2 => Tag::Short(self.i16()?),
                3 => Tag::Int(self.i32()?),
                4 => Tag::Long(self.i64()?),
                5 => Tag::Float(f32::from_bits(self.i32()? as u32)),
                6 => Tag::Double(f64::from_bits(self.i64()? as u64)),
                7 => {
                    let n = self.len()?;
                    Tag::ByteArray(self.take(n)?.iter().map(|&b| b as i8).collect())
                }
                8 => Tag::String(self.string()?),
                9 => {
                    let inner = self.u8()?;
                    let n = self.len()?;
                    let mut items = Vec::with_capacity(n.min(4096));
                    for _ in 0..n {
                        items.push(self.payload(inner, depth + 1)?);
                    }
                    Tag::List(items)
                }
                10 => {
                    let mut map = BTreeMap::new();
                    loop {
                        let kind = self.u8()?;
                        if kind == 0 {
                            break;
                        }
                        let name = self.string()?;
                        map.insert(name, self.payload(kind, depth + 1)?);
                    }
                    Tag::Compound(map)
                }
                11 => {
                    let n = self.len()?;
                    let bytes = self.take(n * 4)?;
                    Tag::IntArray(bytes.chunks_exact(4).map(|c| i32::from_be_bytes(c.try_into().unwrap())).collect())
                }
                12 => {
                    let n = self.len()?;
                    let bytes = self.take(n * 8)?;
                    if self.skip_longs {
                        Tag::LongArray(Vec::new())
                    } else {
                        Tag::LongArray(bytes.chunks_exact(8).map(|c| i64::from_be_bytes(c.try_into().unwrap())).collect())
                    }
                }
                k => return Err(format!("NBT: unknown tag type {k}")),
            })
        }
    }

    /// Reads an uncompressed named root tag; returns its name and value.
    pub fn read(data: &[u8]) -> R<(String, Tag)> {
        read_with(data, false)
    }

    fn read_with(data: &[u8], skip_longs: bool) -> R<(String, Tag)> {
        let mut r = Reader { data, at: 0, skip_longs };
        let kind = r.u8()?;
        if kind == 0 {
            return Err("NBT: empty root".into());
        }
        let name = r.string()?;
        let tag = r.payload(kind, 0)?;
        Ok((name, tag))
    }

    /// Reads a gzip- or zlib-compressed (or uncompressed) NBT file with the default backend:
    /// `flate2` when `flate2-backend` is enabled, otherwise [`crate::inflate`].
    pub fn read_file_bytes(bytes: &[u8], max_unpacked: usize) -> R<Tag> {
        read_file_default(bytes, max_unpacked, false)
    }

    /// Like `read_file_bytes`, but every long array comes back empty: a large `.litematic`'s
    /// metadata and region sizes without holding its blocks.
    pub fn read_file_bytes_light(bytes: &[u8], max_unpacked: usize) -> R<Tag> {
        read_file_default(bytes, max_unpacked, true)
    }

    /// Reads compressed or raw NBT through the dependency-free [`crate::inflate`] backend even
    /// when `flate2` is linked (used by `schem-cli --pure-inflate` and backend parity tests).
    pub fn read_file_bytes_pure(bytes: &[u8], max_unpacked: usize) -> R<Tag> {
        read_file_pure(bytes, max_unpacked, false)
    }

    #[cfg(feature = "flate2-backend")]
    fn read_file_default(bytes: &[u8], max_unpacked: usize, skip_longs: bool) -> R<Tag> {
        read_file_flate2(bytes, max_unpacked, skip_longs)
    }

    #[cfg(not(feature = "flate2-backend"))]
    fn read_file_default(bytes: &[u8], max_unpacked: usize, skip_longs: bool) -> R<Tag> {
        read_file_pure(bytes, max_unpacked, skip_longs)
    }

    fn is_zlib(bytes: &[u8]) -> bool {
        bytes.len() >= 2
            && bytes[0] & 0x0f == 8
            && bytes[0] >> 4 <= 7
            && (u16::from(bytes[0]) << 8 | u16::from(bytes[1])) % 31 == 0
    }

    fn read_file_pure(bytes: &[u8], max_unpacked: usize, skip_longs: bool) -> R<Tag> {
        if bytes.starts_with(&[0x1f, 0x8b]) {
            // Never pre-reserve from a possibly forged ISIZE trailer: `gunzip` grows only up to `max_unpacked`.
            let out = crate::inflate::gunzip(bytes, max_unpacked)?;
            Ok(read_with(&out, skip_longs)?.1)
        } else if is_zlib(bytes) {
            // Some Sponge / structure exporters wrap NBT in zlib (RFC 1950) instead of gzip;
            // raw NBT starting with 0x0a never looks like zlib, but keep the raw fallback.
            match crate::inflate::unzlib(bytes, max_unpacked) {
                Ok(out) => Ok(read_with(&out, skip_longs)?.1),
                Err(e) if e == "file too large once unpacked" => Err(e),
                Err(_) => Ok(read_with(bytes, skip_longs)?.1),
            }
        } else {
            Ok(read_with(bytes, skip_longs)?.1)
        }
    }

    #[cfg(feature = "flate2-backend")]
    fn read_file_flate2(bytes: &[u8], max_unpacked: usize, skip_longs: bool) -> R<Tag> {
        if bytes.starts_with(&[0x1f, 0x8b]) {
            use std::io::Read;
            // gzip ends with the unpacked size (mod 2^32): room for it at once, not by doubling.
            let hint = bytes.len().checked_sub(4).map_or(0, |at| u32::from_le_bytes(bytes[at..].try_into().unwrap()) as usize);
            let mut out = Vec::with_capacity(hint.min(max_unpacked));
            flate2::read::GzDecoder::new(bytes)
                .take(max_unpacked as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|e| format!("gzip: {e}"))?;
            if out.len() > max_unpacked {
                return Err("file too large once unpacked".into());
            }
            Ok(read_with(&out, skip_longs)?.1)
        } else if is_zlib(bytes) {
            use std::io::Read;
            // Some Sponge / structure exporters wrap NBT in zlib (RFC 1950) instead of gzip.
            let mut out = Vec::new();
            let read = flate2::read::ZlibDecoder::new(bytes)
                .take(max_unpacked as u64 + 1)
                .read_to_end(&mut out);
            if read.is_ok() {
                if out.len() > max_unpacked {
                    return Err("file too large once unpacked".into());
                }
                return Ok(read_with(&out, skip_longs)?.1);
            }
            Ok(read_with(bytes, skip_longs)?.1)
        } else {
            Ok(read_with(bytes, skip_longs)?.1)
        }
    }

    // ---- writer (used by tests to build files, and handy for exporting) ----

    fn put_str(out: &mut Vec<u8>, s: &str) {
        out.extend_from_slice(&(s.len() as u16).to_be_bytes());
        out.extend_from_slice(s.as_bytes());
    }

    fn kind(tag: &Tag) -> u8 {
        match tag {
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::ByteArray(_) => 7,
            Tag::String(_) => 8,
            Tag::List(_) => 9,
            Tag::Compound(_) => 10,
            Tag::IntArray(_) => 11,
            Tag::LongArray(_) => 12,
        }
    }

    fn put_payload(out: &mut Vec<u8>, tag: &Tag) {
        match tag {
            Tag::Byte(v) => out.push(*v as u8),
            Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
            Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
            Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
            Tag::Float(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
            Tag::Double(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
            Tag::ByteArray(v) => {
                out.extend_from_slice(&(v.len() as i32).to_be_bytes());
                out.extend(v.iter().map(|&b| b as u8));
            }
            Tag::String(s) => put_str(out, s),
            Tag::List(items) => {
                out.push(items.first().map_or(0, kind));
                out.extend_from_slice(&(items.len() as i32).to_be_bytes());
                for t in items {
                    put_payload(out, t);
                }
            }
            Tag::Compound(map) => {
                for (k, v) in map {
                    out.push(kind(v));
                    put_str(out, k);
                    put_payload(out, v);
                }
                out.push(0);
            }
            Tag::IntArray(v) => {
                out.extend_from_slice(&(v.len() as i32).to_be_bytes());
                for x in v {
                    out.extend_from_slice(&x.to_be_bytes());
                }
            }
            Tag::LongArray(v) => {
                out.extend_from_slice(&(v.len() as i32).to_be_bytes());
                for x in v {
                    out.extend_from_slice(&x.to_be_bytes());
                }
            }
        }
    }

    /// Writes a named root tag (uncompressed).
    pub fn write(name: &str, tag: &Tag) -> Vec<u8> {
        let mut out = vec![kind(tag)];
        put_str(&mut out, name);
        put_payload(&mut out, tag);
        out
    }

    /// Writes a gzip-compressed named root tag (`flate2` when enabled, stored DEFLATE otherwise).
    pub fn write_gzip(name: &str, tag: &Tag) -> Vec<u8> {
        #[cfg(feature = "flate2-backend")]
        {
            use std::io::Write;
            let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            enc.write_all(&write(name, tag)).unwrap();
            enc.finish().unwrap()
        }
        #[cfg(not(feature = "flate2-backend"))]
        {
            crate::inflate::gzip_store(&write(name, tag))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn round_trip() {
            let mut map = BTreeMap::new();
            map.insert("a".to_string(), Tag::Int(-5));
            map.insert("s".to_string(), Tag::String("hällo".into()));
            map.insert("l".to_string(), Tag::LongArray(vec![1, -1, i64::MAX]));
            map.insert("list".to_string(), Tag::List(vec![Tag::Short(1), Tag::Short(2)]));
            let tag = Tag::Compound(map);
            let bytes = write_gzip("root", &tag);
            assert_eq!(read_file_bytes(&bytes, 1 << 20).unwrap(), tag);
        }

        #[test]
        fn truncated_is_an_error() {
            let bytes = write("", &Tag::Compound(BTreeMap::from([("x".into(), Tag::Long(3))])));
            assert!(read(&bytes[..bytes.len() - 3]).is_err());
        }
    }
}
pub mod placement {
    //! A schematic placed in the world: origin, mirror and rotation, the transformed palettes, and
    //! the reverse lookup from a world position to the block the schematic wants there.

    use crate::schematic::{BlockState, Schematic};
    use crate::transform::{Mirror, Rotation, mirror_state, rotate_state, transform_pos};

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum LayerMode {
        #[default]
        All,
        /// Only the layer at `y`.
        Single(i32),
        /// `y` and everything above it.
        Above(i32),
        /// `y` and everything below it.
        Below(i32),
        /// From `min` to `max` inclusive.
        Range(i32, i32),
    }

    impl LayerMode {
        pub fn contains(self, y: i32) -> bool {
            match self {
                LayerMode::All => true,
                LayerMode::Single(l) => y == l,
                LayerMode::Above(l) => y >= l,
                LayerMode::Below(l) => y <= l,
                LayerMode::Range(a, b) => y >= a.min(b) && y <= a.max(b),
            }
        }
        /// Moves the layer(s) by `dy`.
        pub fn shifted(self, dy: i32) -> Self {
            match self {
                LayerMode::All => LayerMode::All,
                LayerMode::Single(l) => LayerMode::Single(l.saturating_add(dy)),
                LayerMode::Above(l) => LayerMode::Above(l.saturating_add(dy)),
                LayerMode::Below(l) => LayerMode::Below(l.saturating_add(dy)),
                LayerMode::Range(a, b) => LayerMode::Range(a.saturating_add(dy), b.saturating_add(dy)),
            }
        }
        pub fn describe(self) -> String {
            match self {
                LayerMode::All => "all".into(),
                LayerMode::Single(l) => format!("layer {l}"),
                LayerMode::Above(l) => format!("y >= {l}"),
                LayerMode::Below(l) => format!("y <= {l}"),
                LayerMode::Range(a, b) => format!("y {}..{}", a.min(b), a.max(b)),
            }
        }
    }

    /// A loaded schematic and where it stands in the world.
    pub struct Placement {
        pub file_name: String,
        pub schematic: Schematic,
        pub origin: [i32; 3],
        pub rotation: Rotation,
        pub mirror: Mirror,
        /// Per region, the palette after mirror and rotation.
        palettes: Vec<Vec<BlockState>>,
        /// World-space box (min, max inclusive), recomputed on every change.
        bounds: ([i32; 3], [i32; 3]),
        /// Bumped on every change so caches built from the placement know to rebuild.
        pub revision: u64,
    }

    /// The world box (min, max inclusive) of `schematic` placed at `origin`, mirrored and turned,
    /// computed wide. `Err` when it reaches outside the positions a world can have
    /// ([`crate::area`]): every box a placement has fits, so sizes and positions inside it never
    /// overflow an `i32`.
    fn world_box(schematic: &Schematic, origin: [i32; 3], mirror: Mirror, rotation: Rotation) -> Result<([i32; 3], [i32; 3]), String> {
        let (lo, hi) = schematic.bounds();
        let mut wlo = [i64::MAX; 3];
        let mut whi = [i64::MIN; 3];
        for x in [lo[0], hi[0]] {
            for y in [lo[1], hi[1]] {
                for z in [lo[2], hi[2]] {
                    // Within ±MAX_REL (checked on reading), so mirroring and turning can't overflow.
                    let t = transform_pos([x, y, z], mirror, rotation);
                    for i in 0..3 {
                        let w = i64::from(origin[i]) + i64::from(t[i]);
                        wlo[i] = wlo[i].min(w);
                        whi[i] = whi[i].max(w);
                    }
                }
            }
        }
        let fit = |c: [i64; 3]| -> Option<[i32; 3]> {
            let c = c.map(|v| i32::try_from(v).ok());
            crate::area::check_corner([c[0]?, c[1]?, c[2]?]).ok()
        };
        match (fit(wlo), fit(whi)) {
            (Some(a), Some(b)) => Ok((a, b)),
            _ => Err(format!(
                "the placement would reach outside the world (x and z {} to {}, y {} to {})",
                crate::area::MIN_XZ,
                crate::area::MAX_XZ,
                crate::area::MIN_Y,
                crate::area::MAX_Y
            )),
        }
    }

    impl Placement {
        /// `Err` when the placement would reach outside the world.
        pub fn new(file_name: String, schematic: Schematic, origin: [i32; 3]) -> Result<Self, String> {
            Self::placed(file_name, schematic, origin, Rotation::None, Mirror::None)
        }

        /// Like [`new`](Self::new), already mirrored and turned.
        pub fn placed(file_name: String, schematic: Schematic, origin: [i32; 3], rotation: Rotation, mirror: Mirror) -> Result<Self, String> {
            schematic.check_extent()?;
            let bounds = world_box(&schematic, origin, mirror, rotation)?;
            let mut p = Self { file_name, schematic, origin, rotation, mirror, palettes: Vec::new(), bounds, revision: 0 };
            p.update();
            Ok(p)
        }

        /// Moves, mirrors or turns the placement; or leaves it as it is and returns `Err` when it
        /// would reach outside the world.
        fn set(&mut self, origin: [i32; 3], mirror: Mirror, rotation: Rotation) -> Result<(), String> {
            let bounds = world_box(&self.schematic, origin, mirror, rotation)?;
            (self.origin, self.mirror, self.rotation, self.bounds) = (origin, mirror, rotation, bounds);
            self.update();
            Ok(())
        }

        /// The palettes after mirror and rotation, and a new revision.
        fn update(&mut self) {
            self.palettes = self
                .schematic
                .regions
                .iter()
                .map(|r| {
                    r.palette
                        .iter()
                        .map(|s| rotate_state(&mirror_state(s, self.mirror), self.rotation))
                        .collect()
                })
                .collect();
            self.revision += 1;
        }

        pub fn set_origin(&mut self, origin: [i32; 3]) -> Result<(), String> {
            self.set(origin, self.mirror, self.rotation)
        }
        /// Moves the placement by `d`; `Err` (and no move) past the edge of the world.
        pub fn nudge(&mut self, d: [i32; 3]) -> Result<(), String> {
            let [Some(x), Some(y), Some(z)] = [0, 1, 2].map(|i| self.origin[i].checked_add(d[i])) else {
                return Err("the placement would reach outside the world".into());
            };
            self.set([x, y, z], self.mirror, self.rotation)
        }
        pub fn set_rotation(&mut self, r: Rotation) -> Result<(), String> {
            self.set(self.origin, self.mirror, r)
        }

        /// Turn the placement about the middle of what it covers, keeping that middle where it is.
        ///
        /// `Rotation::apply` turns about the schematic's own zero corner, and that corner is a corner,
        /// not a centre: turning a 49-wide build 90 degrees swings its far side 48 blocks round and the
        /// ghost visibly walks away from where it was being built. A player who presses "Rotate 90"
        /// means "turn this thing where it stands", so the box's centre is held and `origin` is
        /// re-derived from it.
        pub fn set_rotation_about_centre(&mut self, r: Rotation) -> Result<(), String> {
            self.pivot_about_centre(|p| p.set(p.origin, p.mirror, r))
        }

        /// Turn the placement one quarter further, about the middle of what it covers.
        ///
        /// This is what a "rotate" button means. `set_rotation_about_centre` takes the rotation
        /// to end at, so calling it four times with `Clockwise90` set the same quarter turn once
        /// and never advanced — four presses left the build at 90 degrees.
        pub fn turn_about_centre(&mut self, step: Rotation) -> Result<(), String> {
            let next = self.rotation.then(step);
            self.set_rotation_about_centre(next)
        }

        /// Mirror about the middle of what the placement covers. See
        /// [`Self::set_rotation_about_centre`] for why the corner is the wrong pivot.
        pub fn set_mirror_about_centre(&mut self, m: Mirror) -> Result<(), String> {
            self.pivot_about_centre(|p| p.set(p.origin, m, p.rotation))
        }

        /// Turn, mirror or otherwise transform the placement while holding one fixed point.
        ///
        /// The old version moved the box by half the difference between its old and new centres.
        /// That is exact only when the difference is even on every axis: a 49-wide build turning
        /// 90 degrees leaves an odd difference on two axes, the half is rounded, and the rounding
        /// is applied to the *next* turn as well. Four turns therefore walked the build four
        /// blocks away from where it started, which is what a player saw as "rotate moves it".
        ///
        /// This version picks the anchor once — the doubled centre of the box as it stands — and
        /// then solves the origin from that anchor on every call. Nothing accumulates, so a turn
        /// can never drift, and four turns return the build to the exact block it started on.
        fn pivot_about_centre(&mut self, change: impl FnOnce(&mut Self) -> Result<(), String>) -> Result<(), String> {
            // Doubled, so a box with an even span has an exact whole-number centre.
            let (lo, hi) = self.bounds;
            let anchor = [0, 1, 2].map(|i| i64::from(lo[i]) + i64::from(hi[i]));
            let (before_mirror, before_rotation) = (self.mirror, self.rotation);
            change(self)?;
            // The turned shape, measured about the origin the placement still has: this is the
            // offset from the anchor that the origin has to absorb.
            let (nlo, nhi) = self.bounds;
            let turned = [0, 1, 2].map(|i| i64::from(nlo[i]) + i64::from(nhi[i]));
            let solved = [0, 1, 2].map(|i| {
                // `div_euclid` floors, so an odd difference on an odd-span box lands on the block
                // just below the true centre instead of drifting upward on each turn.
                let delta = (anchor[i] - turned[i]).div_euclid(2);
                self.origin[i] as i64 + delta
            });
            if solved.iter().any(|v| *v < i64::from(i32::MIN) || *v > i64::from(i32::MAX)) {
                // Put the placement back exactly as it was and refuse: a coordinate that does not
                // fit an i32 is outside the world, not a reason to leave the ghost somewhere else.
                let (m, r) = (before_mirror, before_rotation);
                self.set(self.origin, m, r)?;
                return Err("the placement would reach outside the world".into());
            }
            let moved = [0, 1, 2].map(|i| solved[i] as i32);
            let (mirror, rotation) = (self.mirror, self.rotation);
            if moved == self.origin {
                return Ok(());
            }
            self.set(moved, mirror, rotation)
        }
        pub fn set_mirror(&mut self, m: Mirror) -> Result<(), String> {
            self.set(self.origin, m, self.rotation)
        }

        /// Schematic-relative position → world position.
        pub fn to_world(&self, rel: [i32; 3]) -> [i32; 3] {
            let t = transform_pos(rel, self.mirror, self.rotation);
            [0, 1, 2].map(|i| self.origin[i] + t[i])
        }

        /// World position → schematic-relative position (the inverse of `to_world`).
        pub fn to_schematic(&self, world: [i32; 3]) -> [i32; 3] {
            let d = [0, 1, 2].map(|i| world[i] - self.origin[i]);
            let inverse = Rotation::from_quarter_turns(4 - self.rotation.quarter_turns());
            self.mirror.apply(inverse.apply(d))
        }

        pub fn bounds(&self) -> ([i32; 3], [i32; 3]) {
            self.bounds
        }

        pub fn in_bounds(&self, w: [i32; 3]) -> bool {
            let (lo, hi) = self.bounds;
            (0..3).all(|i| w[i] >= lo[i] && w[i] <= hi[i])
        }

        /// Where the schematic's block for world position `w` is: (region, index in its palette).
        /// None outside every region and on structure void (anything goes there). The game side
        /// keys its caches by this instead of hashing the state.
        pub fn wanted_ref(&self, w: [i32; 3]) -> Option<(usize, u32)> {
            if !self.in_bounds(w) {
                return None;
            }
            let rel = self.to_schematic(w);
            let mut found: Option<(usize, u32)> = None;
            for (ri, r) in self.schematic.regions.iter().enumerate() {
                let local = [0, 1, 2].map(|i| rel[i] - r.min[i]);
                if (0..3).all(|i| local[i] >= 0 && local[i] < r.size[i]) {
                    let pi = r.palette_index(local);
                    // A later region's air doesn't erase an earlier region's block.
                    if found.is_none() || !self.palettes[ri][pi as usize].is_air() {
                        found = Some((ri, pi));
                    }
                }
            }
            found.filter(|&(ri, pi)| !self.palettes[ri][pi as usize].is_void())
        }

        /// The (transformed) state at a [`wanted_ref`](Self::wanted_ref).
        pub fn palette_state(&self, (ri, pi): (usize, u32)) -> &BlockState {
            &self.palettes[ri][pi as usize]
        }

        /// The (transformed) state the schematic wants at world position `w`, or None outside every
        /// region. Air inside a region is `Some(air)`; structure void is None (anything goes).
        pub fn wanted(&self, w: [i32; 3]) -> Option<&BlockState> {
            self.wanted_ref(w).map(|r| self.palette_state(r))
        }

        /// Every non-air block of the placement whose world position satisfies `keep`, region by
        /// region: (world position, transformed state).
        pub fn for_each_block(&self, mut keep: impl FnMut([i32; 3]) -> bool, mut f: impl FnMut([i32; 3], &BlockState)) {
            for (ri, r) in self.schematic.regions.iter().enumerate() {
                let palette = &self.palettes[ri];
                let solid: Vec<bool> = palette.iter().map(|s| !s.is_air() && !s.is_void()).collect();
                for y in 0..r.size[1] {
                    for z in 0..r.size[2] {
                        for x in 0..r.size[0] {
                            let i = r.palette_index([x, y, z]) as usize;
                            if !solid[i] {
                                continue;
                            }
                            let w = self.to_world([r.min[0] + x, r.min[1] + y, r.min[2] + z]);
                            if keep(w) {
                                f(w, &palette[i]);
                            }
                        }
                    }
                }
            }
        }

        /// The transformed palettes (for counting materials without walking every cell).
        pub fn palettes(&self) -> &[Vec<BlockState>] {
            &self.palettes
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::schematic::{Metadata, Region};

        fn line() -> Placement {
            // Three blocks along +x: stone, dirt, a furnace facing north.
            let region = Region::from_fn("r", [0, 0, 0], [3, 1, 1], |[x, _, _]| match x {
                0 => BlockState::new("minecraft:stone", &[]),
                1 => BlockState::new("minecraft:dirt", &[]),
                _ => BlockState::new("minecraft:furnace", &[("facing", "north")]),
            });
            let s = Schematic { version: 6, data_version: 0, metadata: Metadata::default(), regions: vec![region] };
            Placement::new("line".into(), s, [10, 64, 10]).unwrap()
        }

        /// An `width+1` by 1 by 1 line of stone: the shape that drifted in the field.
        fn wide_line(width: i32) -> Placement {
            let region = Region::from_fn("r", [0, 0, 0], [width + 1, 1, 1], |_| {
                BlockState::new("minecraft:stone", &[])
            });
            let s = Schematic { version: 6, data_version: 0, metadata: Metadata::default(), regions: vec![region] };
            Placement::new("wide".into(), s, [10, 64, 10]).unwrap()
        }

        /// The bug the phone showed: pressing Rotate moved the build across the world, because
        /// the turn was about the schematic's corner. The box must keep its centre.
        #[test]
        fn turning_about_the_centre_keeps_the_centre() {
            let mut p = line();
            let (lo, hi) = p.bounds();
            let before = [0, 1, 2].map(|i| (lo[i] + hi[i]) as f32 / 2.0);
            p.set_rotation_about_centre(Rotation::Clockwise90).unwrap();
            let (lo, hi) = p.bounds();
            let after = [0, 1, 2].map(|i| (lo[i] + hi[i]) as f32 / 2.0);
            for axis in 0..3 {
                assert!(
                    (before[axis] - after[axis]).abs() <= 1.0,
                    "axis {axis} moved from {} to {}",
                    before[axis],
                    after[axis]
                );
            }
        }

        /// The halving must floor, not truncate: a negative centre difference truncated toward
        /// zero lands the build a block off, which is what a full cycle exposed.
        #[test]
        fn four_quarter_turns_survive_an_odd_span() {
            // A 3x3 footprint, so every axis has an odd span and the centre is a half block.
            let region = Region::from_fn("r", [0, 0, 0], [3, 1, 3], |_| {
                BlockState::new("minecraft:stone", &[])
            });
            let s = Schematic { version: 6, data_version: 0, metadata: Metadata::default(), regions: vec![region] };
            let mut p = Placement::new("odd".into(), s, [5, 70, 5]).unwrap();
            let start = p.bounds();
            for _ in 0..4 {
                p.turn_about_centre(Rotation::Clockwise90).unwrap();
            }
            assert_eq!(p.rotation, Rotation::None);
            assert_eq!(p.bounds(), start, "an odd footprint did not come home");
        }

        /// Four quarter turns must come home, checked on the covered box rather than the origin:
        /// a 3-long line turned 90 degrees is 1 wide, so the origin itself may sit differently
        /// while the build occupies the same ground.
        #[test]
        fn four_quarter_turns_about_the_centre_occupy_the_same_ground() {
            let mut p = line();
            let first = p.bounds();
            for _ in 0..4 {
                p.turn_about_centre(Rotation::Clockwise90).unwrap();
            }
            assert_eq!(p.rotation, Rotation::None);
            assert_eq!(p.bounds(), first, "four quarter turns did not come home");
        }

        /// The case a player hit: a build an odd number of blocks wide. Four turns used to walk it
        /// four blocks because the half-block rounding was applied again on every turn. The box
        /// must come back to the exact block, not merely to the same size.
        #[test]
        fn four_turns_of_an_odd_width_build_return_it_to_its_own_ground() {
            let mut p = line();
            // A three-wide, three-deep footprint: odd on both horizontal axes.
            p.set([5, 70, 5], Mirror::None, Rotation::None).unwrap();
            let start = p.bounds();
            let origin = p.origin;
            for _ in 0..4 {
                p.turn_about_centre(Rotation::Clockwise90).unwrap();
            }
            assert_eq!(p.rotation, Rotation::None, "four turns are not a full circle");
            assert_eq!(p.bounds(), start, "four turns moved the covered box");
            assert_eq!(p.origin, origin, "four turns moved the origin");
        }

        /// The build that failed in the field is 49 wide by 44 deep. It is reproduced here at
        /// that size because the drift only showed on odd spans.
        #[test]
        fn four_turns_of_a_forty_nine_wide_box_do_not_drift() {
            let mut p = wide_line(48);
            let start = p.bounds();
            let origin = p.origin;
            for _ in 0..4 {
                p.turn_about_centre(Rotation::Clockwise90).unwrap();
            }
            assert_eq!(p.rotation, Rotation::None);
            assert_eq!(p.bounds(), start, "the forty-nine wide box drifted four blocks");
            assert_eq!(p.origin, origin);
        }

        #[test]
        fn mirroring_about_the_centre_keeps_the_centre() {
            let mut p = line();
            let (lo, hi) = p.bounds();
            let before = [0, 1, 2].map(|i| (lo[i] + hi[i]) as f32 / 2.0);
            p.set_mirror_about_centre(Mirror::LeftRight).unwrap();
            let (lo, hi) = p.bounds();
            let after = [0, 1, 2].map(|i| (lo[i] + hi[i]) as f32 / 2.0);
            for axis in 0..3 {
                assert!(
                    (before[axis] - after[axis]).abs() <= 1.0,
                    "axis {axis} moved under a mirror"
                );
            }
        }

        #[test]
        fn world_lookup_follows_rotation() {
            let mut p = line();
            assert_eq!(p.wanted([12, 64, 10]).unwrap().name, "minecraft:furnace");
            p.set_rotation(Rotation::Clockwise90).unwrap();
            // +x becomes +z.
            let f = p.wanted([10, 64, 12]).unwrap();
            assert_eq!((f.name.as_str(), f.prop("facing")), ("minecraft:furnace", Some("east")));
            assert!(p.wanted([12, 64, 10]).is_none());
            assert_eq!(p.bounds(), ([10, 64, 10], [10, 64, 12]));
        }

        #[test]
        fn inverse_is_exact() {
            let mut p = line();
            for m in [Mirror::None, Mirror::LeftRight, Mirror::FrontBack] {
                for r in Rotation::ALL {
                    p.set_mirror(m).unwrap();
                    p.set_rotation(r).unwrap();
                    for rel in [[0, 0, 0], [2, 3, -4], [-5, 1, 7]] {
                        assert_eq!(p.to_schematic(p.to_world(rel)), rel, "{m:?} {r:?}");
                    }
                }
            }
        }

        #[test]
        fn iterates_blocks_in_world_space() {
            let mut p = line();
            p.set_mirror(Mirror::FrontBack).unwrap();
            let mut seen = Vec::new();
            p.for_each_block(|_| true, |w, s| seen.push((w, s.name.clone())));
            assert_eq!(seen.len(), 3);
            assert!(seen.contains(&([8, 64, 10], "minecraft:furnace".to_string())));
        }

        #[test]
        fn layers() {
            assert!(LayerMode::Range(5, 3).contains(4));
            assert!(!LayerMode::Single(4).contains(5));
            assert_eq!(LayerMode::Above(3).shifted(2), LayerMode::Above(5));
            assert_eq!(LayerMode::Single(i32::MAX).shifted(1), LayerMode::Single(i32::MAX));
            assert_eq!(LayerMode::Range(i32::MIN, 0).shifted(-1), LayerMode::Range(i32::MIN, -1));
        }

        #[test]
        fn origins_outside_the_world_are_refused() {
            use crate::area::{MAX_XZ, MAX_Y, MIN_XZ, MIN_Y};
            let s = line().schematic;
            for o in [[i32::MAX, 64, 0], [i32::MIN, 64, 0], [0, i32::MAX, 0], [0, 64, i32::MIN], [MAX_XZ - 1, 64, 0], [0, MAX_Y + 1, 0]] {
                assert!(Placement::new("line".into(), s.clone(), o).is_err(), "{o:?}");
            }
            // The last block may stand on the edge.
            let p = Placement::new("line".into(), s, [MAX_XZ - 2, MIN_Y, MIN_XZ]).unwrap();
            assert_eq!(p.bounds(), ([MAX_XZ - 2, MIN_Y, MIN_XZ], [MAX_XZ, MIN_Y, MIN_XZ]));
        }

        #[test]
        fn moves_and_turns_stop_at_the_edge() {
            use crate::area::MAX_XZ;
            let mut p = line();
            p.set_origin([MAX_XZ - 2, 64, 0]).unwrap();
            let before = (p.origin, p.bounds(), p.revision);
            // One block further east, or i32::MAX blocks, is too far; nothing changes.
            assert!(p.nudge([1, 0, 0]).is_err());
            assert!(p.nudge([i32::MAX, 0, 0]).is_err());
            assert!(p.set_origin([i32::MAX, 64, 0]).is_err());
            assert_eq!((p.origin, p.bounds(), p.revision), before);
            // Turned it fits (+x becomes +z), mirrored it points west.
            p.set_rotation(Rotation::Clockwise90).unwrap();
            assert_eq!(p.bounds(), ([MAX_XZ - 2, 64, 0], [MAX_XZ - 2, 64, 2]));
            p.set_rotation(Rotation::None).unwrap();
            p.set_mirror(Mirror::FrontBack).unwrap();
            assert_eq!(p.bounds(), ([MAX_XZ - 4, 64, 0], [MAX_XZ - 2, 64, 0]));
            let mut q = line();
            assert!(q.nudge([i32::MIN, 0, 0]).is_err());
            assert_eq!(q.origin, [10, 64, 10]);
        }

        #[test]
        fn regions_far_out_are_refused() {
            use crate::schematic::{MAX_REL, Metadata, Region};
            let far = |pos: [i32; 3], size: [i32; 3]| Schematic {
                version: 6,
                data_version: 0,
                metadata: Metadata::default(),
                regions: vec![Region::from_fn("r", pos, size, |_| BlockState::new("minecraft:stone", &[]))],
            };
            assert!(far([MAX_REL, 0, 0], [1, 1, 1]).check_extent().is_ok());
            assert!(far([MAX_REL, 0, 0], [2, 1, 1]).check_extent().is_err());
            assert!(far([-MAX_REL, 0, 0], [-2, 1, 1]).check_extent().is_err());
            assert!(Placement::new("far".into(), far([MAX_REL, 0, 0], [2, 1, 1]), [0; 3]).is_err());
            // Inside ±MAX_REL but far past the world from this origin.
            assert!(Placement::new("far".into(), far([MAX_REL, 0, 0], [1, 1, 1]), [0; 3]).is_err());
            assert!(Placement::new("far".into(), far([MAX_REL, 0, 0], [1, 1, 1]), [-MAX_REL, 64, 0]).is_ok());
        }
    }
}
pub mod schematic {
    //! The `.litematic` format: gzip NBT with `Metadata` and `Regions`, each region a palette and a
    //! packed `BlockStates` long array indexed `y * sizeX * sizeZ + z * sizeX + x` from the region's
    //! minimum corner.

    use crate::bitarray::BitArray;
    use crate::nbt::{self, Tag};
    use std::collections::BTreeMap;

    /// A block state as the file names it: `minecraft:oak_stairs` and its properties.
    #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct BlockState {
        pub name: String,
        pub properties: BTreeMap<String, String>,
    }

    impl BlockState {
        pub fn air() -> Self {
            Self { name: "minecraft:air".into(), properties: BTreeMap::new() }
        }
        pub fn new(name: &str, props: &[(&str, &str)]) -> Self {
            Self {
                name: name.into(),
                properties: props.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            }
        }
        pub fn is_air(&self) -> bool {
            matches!(
                self.name.as_str(),
                "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"
            )
        }
        /// `structure_void` cells are skipped when placing, as Litematica does.
        pub fn is_void(&self) -> bool {
            self.name == "minecraft:structure_void"
        }
        pub fn prop(&self, key: &str) -> Option<&str> {
            self.properties.get(key).map(String::as_str)
        }
        /// `minecraft:oak_stairs[facing=north,half=bottom]`.
        pub fn to_string_full(&self) -> String {
            if self.properties.is_empty() {
                return self.name.clone();
            }
            let props: Vec<String> = self.properties.iter().map(|(k, v)| format!("{k}={v}")).collect();
            format!("{}[{}]", self.name, props.join(","))
        }
        /// Parses `name[k=v,...]`, adding `minecraft:` when the namespace is missing.
        pub fn parse(text: &str) -> Option<Self> {
            let text = text.trim();
            let (name, rest) = match text.find('[') {
                Some(i) => (&text[..i], Some(&text[i + 1..])),
                None => (text, None),
            };
            if name.is_empty() {
                return None;
            }
            let name = if name.contains(':') { name.to_string() } else { format!("minecraft:{name}") };
            let mut properties = BTreeMap::new();
            if let Some(rest) = rest {
                let rest = rest.strip_suffix(']')?;
                for pair in rest.split(',').filter(|p| !p.is_empty()) {
                    let (k, v) = pair.split_once('=')?;
                    properties.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
            Some(Self { name, properties })
        }
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Metadata {
        pub name: String,
        pub author: String,
        pub description: String,
        pub region_count: i64,
        pub total_volume: i64,
        pub total_blocks: i64,
        pub enclosing_size: [i32; 3],
        pub time_created: i64,
        pub time_modified: i64,
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct Region {
        pub name: String,
        /// `Position` as written: one corner of the box, relative to the schematic's origin.
        pub position: [i32; 3],
        /// `Size` as written (components may be negative).
        pub raw_size: [i32; 3],
        /// The box's minimum corner relative to the schematic origin.
        pub min: [i32; 3],
        /// `abs(Size)`.
        pub size: [i32; 3],
        pub palette: Vec<BlockState>,
        blocks: BitArray,
        /// Block entity NBT by position relative to `min`.
        pub block_entities: Vec<([i32; 3], Tag)>,
        pub entity_count: usize,
    }

    /// Builds a region cell by cell straight into the packed array (no index per cell on the side):
    /// the array starts at 2 bits per entry and widens as the palette grows. Air is index 0, which
    /// every cell holds until it is set.
    #[derive(Clone, Debug)]
    pub struct RegionBuilder {
        size: [i32; 3],
        palette: Vec<BlockState>,
        index: std::collections::HashMap<BlockState, u32>,
        blocks: BitArray,
        non_air: u64,
    }

    impl RegionBuilder {
        pub fn new(size: [i32; 3]) -> Self {
            let size = size.map(|v| v.max(1));
            let volume = size.iter().map(|&v| v as u64).product();
            let air = BlockState::air();
            Self {
                size,
                palette: vec![air.clone()],
                index: [(air, 0)].into_iter().collect(),
                blocks: BitArray::new(2, volume),
                non_air: 0,
            }
        }
        /// The palette index of `state`, added when new (every kind of air is index 0).
        pub fn intern(&mut self, state: BlockState) -> u32 {
            if state.is_air() {
                return 0;
            }
            if let Some(&i) = self.index.get(&state) {
                return i;
            }
            let i = self.palette.len() as u32;
            self.palette.push(state.clone());
            self.index.insert(state, i);
            self.blocks.widen(BitArray::bits_for(self.palette.len()));
            i
        }
        /// Sets the cell at `local` (x fastest, then z, then y) to palette index `i` from `intern`.
        pub fn set(&mut self, local: [i32; 3], i: u32) {
            let [sx, _, sz] = self.size.map(|v| v as u64);
            let at = local[1] as u64 * sx * sz + local[2] as u64 * sx + local[0] as u64;
            let was = self.blocks.get(at);
            self.non_air = self.non_air + u64::from(i != 0) - u64::from(was != 0);
            self.blocks.set(at, i);
        }
        /// Cells that aren't air.
        pub fn non_air(&self) -> u64 {
            self.non_air
        }
        /// Palette entries without air.
        pub fn states(&self) -> usize {
            self.palette.len() - 1
        }
        pub fn finish(self, name: &str, block_entities: Vec<([i32; 3], Tag)>) -> Region {
            Region {
                name: name.into(),
                position: [0; 3],
                raw_size: self.size,
                min: [0; 3],
                size: self.size,
                palette: self.palette,
                blocks: self.blocks,
                block_entities,
                entity_count: 0,
            }
        }
    }

    impl Region {
        pub fn volume(&self) -> u64 {
            self.size.iter().map(|&v| v as u64).product()
        }
        fn index(&self, x: i32, y: i32, z: i32) -> u64 {
            let [sx, _, sz] = self.size.map(|v| v as u64);
            y as u64 * sx * sz + z as u64 * sx + x as u64
        }
        /// The palette index at `local` (relative to `min`), 0 (air) outside the box.
        pub fn palette_index(&self, local: [i32; 3]) -> u32 {
            let [x, y, z] = local;
            if x < 0 || y < 0 || z < 0 || x >= self.size[0] || y >= self.size[1] || z >= self.size[2] {
                return 0;
            }
            let i = self.blocks.get(self.index(x, y, z));
            if (i as usize) < self.palette.len() { i } else { 0 }
        }
        /// How many cells use each palette entry (one pass over the packed array).
        pub fn histogram(&self) -> Vec<u64> {
            let mut h = vec![0u64; self.palette.len()];
            for i in 0..self.volume() {
                let v = self.blocks.get(i) as usize;
                let n = h.len();
                h[if v < n { v } else { 0 }] += 1;
            }
            h
        }
        /// Cells that are neither air nor structure void.
        pub fn block_count(&self) -> u64 {
            let h = self.histogram();
            self.palette.iter().zip(h).filter(|(s, _)| !s.is_air() && !s.is_void()).map(|(_, n)| n).sum()
        }
        /// A region at the origin from a palette and its packed cells (Litematica's order).
        pub(crate) fn from_bits(
            name: &str,
            size: [i32; 3],
            palette: Vec<BlockState>,
            blocks: BitArray,
            block_entities: Vec<([i32; 3], Tag)>,
        ) -> Self {
            Self {
                name: name.into(),
                position: [0; 3],
                raw_size: size,
                min: [0; 3],
                size,
                palette,
                blocks,
                block_entities,
                entity_count: 0,
            }
        }
        pub fn state(&self, local: [i32; 3]) -> &BlockState {
            &self.palette[self.palette_index(local) as usize]
        }
        /// A region at the origin from a palette and one palette index per cell, in Litematica's
        /// order (x fastest, then z, then y). Used by the other file formats.
        pub fn from_indices(
            name: &str,
            size: [i32; 3],
            palette: Vec<BlockState>,
            indices: &[u32],
            block_entities: Vec<([i32; 3], Tag)>,
        ) -> Self {
            let palette = if palette.is_empty() { vec![BlockState::air()] } else { palette };
            let mut blocks = BitArray::new(BitArray::bits_for(palette.len()), indices.len() as u64);
            for (i, &v) in indices.iter().enumerate() {
                if v != 0 {
                    blocks.set(i as u64, v);
                }
            }
            Self {
                name: name.into(),
                position: [0; 3],
                raw_size: size,
                min: [0; 3],
                size,
                palette,
                blocks,
                block_entities,
                entity_count: 0,
            }
        }

        /// Builds a region in memory (tests).
        pub fn from_fn(
            name: &str,
            position: [i32; 3],
            size: [i32; 3],
            mut f: impl FnMut([i32; 3]) -> BlockState,
        ) -> Self {
            let abs = size.map(i32::abs);
            let end = [0, 1, 2].map(|i| position[i] + if size[i] >= 0 { size[i] - 1 } else { size[i] + 1 });
            let min = [0, 1, 2].map(|i| position[i].min(end[i]));
            let mut palette = vec![BlockState::air()];
            let mut indices = Vec::new();
            for y in 0..abs[1] {
                for z in 0..abs[2] {
                    for x in 0..abs[0] {
                        let s = f([x, y, z]);
                        let i = palette.iter().position(|p| *p == s).unwrap_or_else(|| {
                            palette.push(s);
                            palette.len() - 1
                        });
                        indices.push(i as u32);
                    }
                }
            }
            let mut blocks = BitArray::new(BitArray::bits_for(palette.len()), indices.len() as u64);
            for (i, v) in indices.into_iter().enumerate() {
                blocks.set(i as u64, v);
            }
            Self {
                name: name.into(),
                position,
                raw_size: size,
                min,
                size: abs,
                palette,
                blocks,
                block_entities: Vec::new(),
                entity_count: 0,
            }
        }
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct Schematic {
        pub version: i64,
        pub data_version: i64,
        pub metadata: Metadata,
        pub regions: Vec<Region>,
    }

    /// Upper bound on a file's unpacked size: a region of `MAX_VOLUME` cells at 32 bits each.
    pub const MAX_UNPACKED: usize = 8 << 30;
    /// Upper bound on a region's volume, the same for saving and loading: 2^31 cells, so an index
    /// fits the long array's i32 length at any width (memory is the real limit: a few bits a cell).
    pub const MAX_VOLUME: u64 = 1 << 31;
    /// Upper bound on a region's corners relative to the schematic's origin, either way: any box
    /// inside measures less than 2^31 a side, and turning or mirroring it can't overflow.
    pub const MAX_REL: i32 = (1 << 30) - 1;

    pub(crate) fn vec3(tag: Option<&Tag>) -> Option<[i32; 3]> {
        let t = tag?;
        Some([t.get("x")?.int()? as i32, t.get("y")?.int()? as i32, t.get("z")?.int()? as i32])
    }

    pub(crate) fn read_state(tag: &Tag) -> Result<BlockState, String> {
        let name = tag.get("Name").and_then(Tag::str).ok_or("palette entry without Name")?;
        let mut properties = BTreeMap::new();
        if let Some(props) = tag.get("Properties").and_then(Tag::compound) {
            for (k, v) in props {
                if let Some(v) = v.str() {
                    properties.insert(k.clone(), v.to_string());
                }
            }
        }
        Ok(BlockState { name: name.to_string(), properties })
    }

    impl Schematic {
        pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
            let root = nbt::read_file_bytes(bytes, MAX_UNPACKED)?;
            Self::from_nbt(root)
        }

        /// Takes the tree apart: each region's block array is kept, not copied.
        pub fn from_nbt(mut root: Tag) -> Result<Self, String> {
            let version = root.get("Version").and_then(Tag::int).ok_or("not a .litematic file (no Version)")?;
            if !(1..=7).contains(&version) {
                return Err(format!("unsupported .litematic version {version}"));
            }
            let data_version = root.get("MinecraftDataVersion").and_then(Tag::int).unwrap_or(0);
            let m = root.get("Metadata");
            let s = |k: &str| m.and_then(|m| m.get(k)).and_then(Tag::str).unwrap_or("").to_string();
            let i = |k: &str| m.and_then(|m| m.get(k)).and_then(Tag::int).unwrap_or(0);
            let metadata = Metadata {
                name: s("Name"),
                author: s("Author"),
                description: s("Description"),
                region_count: i("RegionCount"),
                total_volume: i("TotalVolume"),
                total_blocks: i("TotalBlocks"),
                enclosing_size: vec3(m.and_then(|m| m.get("EnclosingSize"))).unwrap_or([0; 3]),
                time_created: i("TimeCreated"),
                time_modified: i("TimeModified"),
            };
            let Some(Tag::Compound(regions_tag)) = root.remove("Regions") else { return Err("no Regions".into()) };
            let mut regions = Vec::new();
            for (name, mut r) in regions_tag {
                let position = vec3(r.get("Position")).ok_or_else(|| format!("region {name}: no Position"))?;
                let raw_size = vec3(r.get("Size")).ok_or_else(|| format!("region {name}: no Size"))?;
                // Wide, so no Position or Size in a file can overflow.
                let size = raw_size.map(|v| i64::from(v).abs());
                let end = [0, 1, 2].map(|i| {
                    let (p, s) = (i64::from(position[i]), i64::from(raw_size[i]));
                    p + if s >= 0 { s - 1 } else { s + 1 }
                });
                let min = [0, 1, 2].map(|i| i64::from(position[i]).min(end[i]));
                let max = [0, 1, 2].map(|i| i64::from(position[i]).max(end[i]));
                if (0..3).any(|i| min[i] < -i64::from(MAX_REL) || max[i] > i64::from(MAX_REL)) {
                    return Err(format!("region {name} lies too far out (Position {position:?}, Size {raw_size:?})"));
                }
                // Inside ±MAX_REL, both fit an i32 now.
                let size = size.map(|v| v as i32);
                let min = min.map(|v| v as i32);
                let volume = match crate::area::volume(size) {
                    Some(volume) if volume <= MAX_VOLUME => volume,
                    _ => return Err(format!("region {name} is too large ({size:?})")),
                };
                let palette: Vec<BlockState> = r
                    .get("BlockStatePalette")
                    .and_then(Tag::list)
                    .ok_or_else(|| format!("region {name}: no BlockStatePalette"))?
                    .iter()
                    .map(read_state)
                    .collect::<Result<_, _>>()?;
                let palette = if palette.is_empty() { vec![BlockState::air()] } else { palette };
                let longs = match r.remove("BlockStates") {
                    Some(Tag::LongArray(v)) => v,
                    _ => Vec::new(),
                };
                let bits = BitArray::bits_for(palette.len());
                let blocks = BitArray::from_vec(longs, bits, volume)
                    .map_err(|e| format!("region {name}: {e}"))?;
                let block_entities = r
                    .get("TileEntities")
                    .and_then(Tag::list)
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(|t| {
                        let p = [t.get("x")?.int()? as i32, t.get("y")?.int()? as i32, t.get("z")?.int()? as i32];
                        Some((p, t.clone()))
                    })
                    .collect();
                let entity_count = r.get("Entities").and_then(Tag::list).map_or(0, <[Tag]>::len);
                regions.push(Region {
                    name: name.clone(),
                    position,
                    raw_size,
                    min,
                    size,
                    palette,
                    blocks,
                    block_entities,
                    entity_count,
                });
            }
            Ok(Self { version, data_version, metadata, regions })
        }

        /// Writes the schematic as a `.litematic`: gzip NBT, version 7 (sub-version 1), as Litematica
        /// writes it since 1.20.5.
        pub fn to_bytes(&self) -> Vec<u8> {
            let v3 = |p: [i32; 3]| {
                Tag::Compound(BTreeMap::from([
                    ("x".into(), Tag::Int(p[0])),
                    ("y".into(), Tag::Int(p[1])),
                    ("z".into(), Tag::Int(p[2])),
                ]))
            };
            let mut regions = BTreeMap::new();
            for r in &self.regions {
                let palette = r
                    .palette
                    .iter()
                    .map(|s| {
                        let mut m = BTreeMap::from([("Name".to_string(), Tag::String(s.name.clone()))]);
                        if !s.properties.is_empty() {
                            m.insert(
                                "Properties".into(),
                                Tag::Compound(
                                    s.properties.iter().map(|(k, v)| (k.clone(), Tag::String(v.clone()))).collect(),
                                ),
                            );
                        }
                        Tag::Compound(m)
                    })
                    .collect();
                regions.insert(
                    r.name.clone(),
                    Tag::Compound(BTreeMap::from([
                        ("Position".into(), v3(r.position)),
                        ("Size".into(), v3(r.raw_size)),
                        ("BlockStatePalette".into(), Tag::List(palette)),
                        (
                            "BlockStates".into(),
                            Tag::LongArray(r.blocks.longs().iter().map(|&v| v as i64).collect()),
                        ),
                        ("TileEntities".into(), Tag::List(vec![])),
                        ("Entities".into(), Tag::List(vec![])),
                        ("PendingBlockTicks".into(), Tag::List(vec![])),
                    ])),
                );
            }
            let m = &self.metadata;
            let metadata = Tag::Compound(BTreeMap::from([
                ("Name".into(), Tag::String(m.name.clone())),
                ("Author".into(), Tag::String(m.author.clone())),
                ("Description".into(), Tag::String(m.description.clone())),
                ("RegionCount".into(), Tag::Int(self.regions.len() as i32)),
                ("TotalVolume".into(), Tag::Int(m.total_volume as i32)),
                ("TotalBlocks".into(), Tag::Int(m.total_blocks as i32)),
                ("TimeCreated".into(), Tag::Long(m.time_created)),
                ("TimeModified".into(), Tag::Long(m.time_modified)),
                ("EnclosingSize".into(), v3(m.enclosing_size)),
            ]));
            let root = Tag::Compound(BTreeMap::from([
                ("MinecraftDataVersion".into(), Tag::Int(self.data_version as i32)),
                ("Version".into(), Tag::Int(7)),
                ("SubVersion".into(), Tag::Int(1)),
                ("Metadata".into(), metadata),
                ("Regions".into(), Tag::Compound(regions)),
            ]));
            nbt::write_gzip("", &root)
        }

        /// The bounding box of all regions, relative to the origin: (min, max inclusive).
        /// `Err` when a region reaches past [`MAX_REL`] from the origin (every reader checks this).
        pub fn check_extent(&self) -> Result<(), String> {
            for r in &self.regions {
                for i in 0..3 {
                    let hi = i64::from(r.min[i]) + i64::from(r.size[i]) - 1;
                    if i64::from(r.min[i]) < -i64::from(MAX_REL) || hi > i64::from(MAX_REL) || r.size[i] <= 0 {
                        return Err(format!("region {} is too large or lies too far out", r.name));
                    }
                }
            }
            Ok(())
        }

        pub fn bounds(&self) -> ([i32; 3], [i32; 3]) {
            let mut lo = [i32::MAX; 3];
            let mut hi = [i32::MIN; 3];
            for r in &self.regions {
                for i in 0..3 {
                    lo[i] = lo[i].min(r.min[i]);
                    hi[i] = hi[i].max(r.min[i] + r.size[i] - 1);
                }
            }
            if self.regions.is_empty() {
                return ([0; 3], [0; 3]);
            }
            (lo, hi)
        }

        /// Non-air, non-void blocks in all regions.
        pub fn block_count(&self) -> u64 {
            self.regions.iter().map(Region::block_count).sum()
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn sample() -> Schematic {
            // A region whose Size is negative in x and z: it extends from Position towards -x/-z.
            let region = Region::from_fn("main", [2, 0, 3], [-3, 2, -4], |[x, y, z]| {
                if y == 0 {
                    BlockState::new("minecraft:stone", &[])
                } else if x == 0 && z == 0 {
                    BlockState::new("minecraft:oak_stairs", &[("facing", "north"), ("half", "bottom")])
                } else {
                    BlockState::air()
                }
            });
            Schematic {
                version: 6,
                data_version: 4000,
                metadata: Metadata { name: "Test".into(), author: "me".into(), ..Default::default() },
                regions: vec![region],
            }
        }

        #[test]
        fn negative_size_gives_min_corner() {
            let s = sample();
            let r = &s.regions[0];
            assert_eq!(r.min, [0, 0, 0]);
            assert_eq!(r.size, [3, 2, 4]);
            assert_eq!(s.bounds(), ([0, 0, 0], [2, 1, 3]));
        }

        /// `sample()` written out, with its region's Position and Size replaced, read back.
        fn read_with(position: [i32; 3], size: [i32; 3]) -> Result<Schematic, String> {
            let mut root = crate::nbt::read_file_bytes(&sample().to_bytes(), MAX_UNPACKED).unwrap();
            let xyz = |v: [i32; 3]| Tag::Compound([("x", v[0]), ("y", v[1]), ("z", v[2])].into_iter().map(|(k, v)| (k.to_string(), Tag::Int(v))).collect());
            let Tag::Compound(top) = &mut root else { panic!() };
            let Some(Tag::Compound(regions)) = top.get_mut("Regions") else { panic!() };
            let Some(Tag::Compound(region)) = regions.get_mut("main") else { panic!() };
            region.insert("Position".into(), xyz(position));
            region.insert("Size".into(), xyz(size));
            Schematic::from_nbt(root)
        }

        #[test]
        fn region_corners_from_a_file_are_checked() {
            // Overflowed when the far corner was computed in i32.
            assert!(read_with([i32::MAX, 0, 0], [3, 2, 4]).unwrap_err().contains("too far out"));
            assert!(read_with([i32::MIN, 0, 0], [-3, 2, -4]).unwrap_err().contains("too far out"));
            assert!(read_with([0, 0, 0], [i32::MIN, 2, 4]).is_err());
            assert!(read_with([MAX_REL + 1, 0, 0], [3, 2, 4]).is_err());
            // Sizes whose product overflows u64 (2^31 - 1 cubed) are too large, not wrapped.
            assert!(read_with([0, 0, 0], [MAX_REL, MAX_REL, MAX_REL]).unwrap_err().contains("too large"));
            // On the edge it still reads (the block array doesn't matter for this check).
            let s = read_with([MAX_REL - 2, 0, 0], [3, 2, 4]).unwrap();
            assert_eq!(s.bounds(), ([MAX_REL - 2, 0, 0], [MAX_REL, 1, 3]));
        }

        #[test]
        fn file_round_trip() {
            let s = sample();
            let back = Schematic::from_bytes(&s.to_bytes()).unwrap();
            let r = &back.regions[0];
            assert_eq!(back.metadata.name, "Test");
            assert_eq!(r.state([1, 0, 2]).name, "minecraft:stone");
            assert_eq!(r.state([0, 1, 0]).prop("facing"), Some("north"));
            assert!(r.state([1, 1, 1]).is_air());
            assert_eq!(back.block_count(), 3 * 4 + 1);
        }

        #[test]
        fn builder_widens_and_round_trips() {
            // 40 kinds of block: the array widens from 2 to 6 bits on the way.
            let size = [7, 5, 6];
            let mut b = RegionBuilder::new(size);
            let kind = |x: i32, y: i32, z: i32| (x + 7 * z + 3 * y) % 41;
            for y in 0..5 {
                for z in 0..6 {
                    for x in 0..7 {
                        let k = kind(x, y, z);
                        let state = if k == 0 { BlockState::new("minecraft:cave_air", &[]) } else { BlockState::new(&format!("test:b{k}"), &[]) };
                        let i = b.intern(state);
                        b.set([x, y, z], i);
                    }
                }
            }
            let air = (0..5).flat_map(|y| (0..6).flat_map(move |z| (0..7).map(move |x| (x, y, z)))).filter(|&(x, y, z)| kind(x, y, z) == 0).count() as u64;
            assert_eq!(b.non_air(), 7 * 5 * 6 - air);
            assert_eq!(b.states(), 40);
            let s = Schematic { version: 7, data_version: 4000, metadata: Metadata::default(), regions: vec![b.finish("r", Vec::new())] };
            let back = Schematic::from_bytes(&s.to_bytes()).unwrap();
            let r = &back.regions[0];
            assert_eq!(r.size, size);
            for y in 0..5 {
                for z in 0..6 {
                    for x in 0..7 {
                        let k = kind(x, y, z);
                        let name = if k == 0 { "minecraft:air".to_string() } else { format!("test:b{k}") };
                        assert_eq!(r.state([x, y, z]).name, name, "at {x} {y} {z}");
                    }
                }
            }

            // Counted in one pass; the light read (metadata, sizes) agrees with the full one.
            let h = r.histogram();
            assert_eq!(h.iter().sum::<u64>(), 7 * 5 * 6);
            assert_eq!(h[0], air);
            assert_eq!(r.block_count(), 7 * 5 * 6 - air);
            let mut s = s;
            s.metadata.total_blocks = (7 * 5 * 6 - air) as i64;
            s.metadata.name = "Builder".into();
            let info = crate::formats::summary(&s.to_bytes()).unwrap();
            assert_eq!((info.name.as_str(), info.size, info.blocks, info.regions), ("Builder", size, 7 * 5 * 6 - air, 1));
        }

        #[test]
        fn parse_state_strings() {
            let s = BlockState::parse("oak_stairs[facing=east,half=top]").unwrap();
            assert_eq!(s.name, "minecraft:oak_stairs");
            assert_eq!(s.prop("half"), Some("top"));
            assert_eq!(s.to_string_full(), "minecraft:oak_stairs[facing=east,half=top]");
            assert!(BlockState::parse("stone[facing").is_none());
        }

        #[test]
        fn rejects_garbage() {
            assert!(Schematic::from_bytes(b"not nbt").is_err());
        }
    }
}
pub mod transform {
    //! Rotation and mirroring of positions and block states, as vanilla's `Rotation`/`Mirror` and
    //! `BlockState.rotate`/`mirror` do (Litematica mirrors first, then rotates).

    use crate::schematic::BlockState;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Rotation {
        #[default]
        None,
        Clockwise90,
        Clockwise180,
        CounterClockwise90,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum Mirror {
        #[default]
        None,
        /// Flips z (vanilla `LEFT_RIGHT`).
        LeftRight,
        /// Flips x (vanilla `FRONT_BACK`).
        FrontBack,
    }

    impl Rotation {
        pub const ALL: [Rotation; 4] =
            [Rotation::None, Rotation::Clockwise90, Rotation::Clockwise180, Rotation::CounterClockwise90];
        pub fn quarter_turns(self) -> u8 {
            match self {
                Rotation::None => 0,
                Rotation::Clockwise90 => 1,
                Rotation::Clockwise180 => 2,
                Rotation::CounterClockwise90 => 3,
            }
        }
        pub fn from_quarter_turns(n: u8) -> Self {
            Self::ALL[(n % 4) as usize]
        }
        pub fn then(self, other: Rotation) -> Rotation {
            Self::from_quarter_turns(self.quarter_turns() + other.quarter_turns())
        }
        pub fn name(self) -> &'static str {
            match self {
                Rotation::None => "none",
                Rotation::Clockwise90 => "cw_90",
                Rotation::Clockwise180 => "180",
                Rotation::CounterClockwise90 => "ccw_90",
            }
        }
        pub fn parse(s: &str) -> Option<Self> {
            Some(match s {
                "none" | "0" => Rotation::None,
                "cw" | "cw_90" | "90" => Rotation::Clockwise90,
                "180" => Rotation::Clockwise180,
                "ccw" | "ccw_90" | "270" | "-90" => Rotation::CounterClockwise90,
                _ => return None,
            })
        }
        /// A horizontal offset rotated about the origin (`BlockPos.rotate`).
        pub fn apply(self, [x, y, z]: [i32; 3]) -> [i32; 3] {
            match self {
                Rotation::None => [x, y, z],
                Rotation::Clockwise90 => [-z, y, x],
                Rotation::Clockwise180 => [-x, y, -z],
                Rotation::CounterClockwise90 => [z, y, -x],
            }
        }
    }

    impl Mirror {
        pub fn name(self) -> &'static str {
            match self {
                Mirror::None => "none",
                Mirror::LeftRight => "left_right",
                Mirror::FrontBack => "front_back",
            }
        }
        pub fn parse(s: &str) -> Option<Self> {
            Some(match s {
                "none" => Mirror::None,
                "left_right" | "z" | "lr" => Mirror::LeftRight,
                "front_back" | "x" | "fb" => Mirror::FrontBack,
                _ => return None,
            })
        }
        pub fn apply(self, [x, y, z]: [i32; 3]) -> [i32; 3] {
            match self {
                Mirror::None => [x, y, z],
                Mirror::LeftRight => [x, y, -z],
                Mirror::FrontBack => [-x, y, z],
            }
        }
    }

    /// Horizontal and vertical directions by name.
    fn dir_rotate(d: &str, r: Rotation) -> &str {
        const RING: [&str; 4] = ["north", "east", "south", "west"];
        match RING.iter().position(|&n| n == d) {
            Some(i) => RING[(i + r.quarter_turns() as usize) % 4],
            None => d,
        }
    }

    fn dir_mirror(d: &str, m: Mirror) -> &str {
        match (m, d) {
            (Mirror::LeftRight, "north") => "south",
            (Mirror::LeftRight, "south") => "north",
            (Mirror::FrontBack, "east") => "west",
            (Mirror::FrontBack, "west") => "east",
            _ => d,
        }
    }

    fn dir_axis(d: &str) -> char {
        match d {
            "north" | "south" => 'z',
            "east" | "west" => 'x',
            _ => 'y',
        }
    }

    /// Maps each `_`-separated direction token of a value (`ascending_east`, `north_up`, `south_west`).
    fn map_tokens(v: &str, f: impl Fn(&str) -> String) -> String {
        v.split('_').map(f).collect::<Vec<_>>().join("_")
    }

    /// Rail shapes are written north-first (`north_east`, never `east_north`).
    fn normalize_rail(v: String) -> String {
        let parts: Vec<&str> = v.split('_').collect();
        if parts.len() == 2 && parts[0] != "ascending" {
            let order = |d: &str| ["north", "south", "east", "west"].iter().position(|&n| n == d).unwrap_or(9);
            let (a, b) = (parts[0], parts[1]);
            if order(a) > order(b) {
                return format!("{b}_{a}");
            }
            // north_south / east_west keep their order whatever the rotation.
            if (a == "south" && b == "north") || (a == "west" && b == "east") {
                return format!("{b}_{a}");
            }
        }
        v
    }

    fn rail_fix(v: String) -> String {
        match v.as_str() {
            "south_north" => "north_south".into(),
            "west_east" => "east_west".into(),
            _ => normalize_rail(v),
        }
    }

    /// Rotates a state's properties.
    pub fn rotate_state(state: &BlockState, r: Rotation) -> BlockState {
        if r == Rotation::None {
            return state.clone();
        }
        let mut out = state.clone();
        let turns = r.quarter_turns();
        let mut sides = Vec::new();
        for (k, v) in &state.properties {
            let new = match k.as_str() {
                "facing" | "horizontal_facing" | "vertical_direction" => dir_rotate(v, r).to_string(),
                "axis" if turns % 2 == 1 => match v.as_str() {
                    "x" => "z".into(),
                    "z" => "x".into(),
                    _ => v.clone(),
                },
                "rotation" => match v.parse::<u32>() {
                    Ok(n) => ((n + 4 * u32::from(turns)) % 16).to_string(),
                    Err(_) => v.clone(),
                },
                "shape" if v.contains("north") || v.contains("south") || v.contains("east") || v.contains("west") => {
                    rail_fix(map_tokens(v, |t| dir_rotate(t, r).to_string()))
                }
                "orientation" => map_tokens(v, |t| dir_rotate(t, r).to_string()),
                "north" | "east" | "south" | "west" => {
                    sides.push((dir_rotate(k, r).to_string(), v.clone()));
                    continue;
                }
                _ => continue,
            };
            out.properties.insert(k.clone(), new);
        }
        for (k, v) in sides {
            out.properties.insert(k, v);
        }
        out
    }

    /// Mirrors a state's properties.
    pub fn mirror_state(state: &BlockState, m: Mirror) -> BlockState {
        if m == Mirror::None {
            return state.clone();
        }
        let mut out = state.clone();
        let mirror_axis = if m == Mirror::LeftRight { 'z' } else { 'x' };
        let mut sides = Vec::new();
        let facing = state.prop("facing").unwrap_or("");
        let is_stairs = state.name.ends_with("_stairs");
        for (k, v) in &state.properties {
            let new = match k.as_str() {
                "facing" | "horizontal_facing" => {
                    if is_stairs && dir_axis(v) != mirror_axis {
                        // StairBlock.mirror leaves stairs facing across the mirror unchanged.
                        continue;
                    }
                    dir_mirror(v, m).to_string()
                }
                "rotation" => match v.parse::<i32>() {
                    Ok(r) => {
                        // Mirror.mirror(rotation, 16).
                        let j = if r > 8 { r - 16 } else { r };
                        let n = match m {
                            Mirror::LeftRight => (8 - j + 16) % 16,
                            Mirror::FrontBack => (16 - j) % 16,
                            Mirror::None => r,
                        };
                        n.to_string()
                    }
                    Err(_) => v.clone(),
                },
                "shape" if is_stairs => {
                    if dir_axis(facing) != mirror_axis {
                        continue;
                    }
                    match v.as_str() {
                        "inner_left" => "inner_right".into(),
                        "inner_right" => "inner_left".into(),
                        "outer_left" => "outer_right".into(),
                        "outer_right" => "outer_left".into(),
                        _ => continue,
                    }
                }
                "shape" if v.contains("north") || v.contains("south") || v.contains("east") || v.contains("west") => {
                    rail_fix(map_tokens(v, |t| dir_mirror(t, m).to_string()))
                }
                "orientation" => map_tokens(v, |t| dir_mirror(t, m).to_string()),
                "hinge" => match v.as_str() {
                    "left" => "right".into(),
                    "right" => "left".into(),
                    _ => continue,
                },
                "type" if state.name.ends_with("chest") => match v.as_str() {
                    "left" => "right".into(),
                    "right" => "left".into(),
                    _ => continue,
                },
                "north" | "east" | "south" | "west" => {
                    sides.push((dir_mirror(k, m).to_string(), v.clone()));
                    continue;
                }
                _ => continue,
            };
            out.properties.insert(k.clone(), new);
        }
        for (k, v) in sides {
            out.properties.insert(k, v);
        }
        out
    }

    /// Mirror, then rotation (Litematica's order).
    pub fn transform_state(state: &BlockState, m: Mirror, r: Rotation) -> BlockState {
        rotate_state(&mirror_state(state, m), r)
    }

    pub fn transform_pos(p: [i32; 3], m: Mirror, r: Rotation) -> [i32; 3] {
        r.apply(m.apply(p))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn st(name: &str, props: &[(&str, &str)]) -> BlockState {
            BlockState::new(name, props)
        }

        #[test]
        fn positions() {
            assert_eq!(Rotation::Clockwise90.apply([1, 5, 0]), [0, 5, 1]);
            assert_eq!(Rotation::Clockwise90.apply([0, 0, 1]), [-1, 0, 0]);
            assert_eq!(transform_pos([1, 0, 2], Mirror::LeftRight, Rotation::Clockwise180), [-1, 0, 2]);
            for r in Rotation::ALL {
                let p = [3, 1, -7];
                let mut q = p;
                for _ in 0..4 {
                    q = r.apply(q);
                }
                assert_eq!(p, q);
            }
        }

        #[test]
        fn facing_and_sides() {
            let s = st("minecraft:furnace", &[("facing", "north"), ("lit", "false")]);
            assert_eq!(rotate_state(&s, Rotation::Clockwise90).prop("facing"), Some("east"));
            assert_eq!(mirror_state(&s, Mirror::LeftRight).prop("facing"), Some("south"));
            assert_eq!(mirror_state(&s, Mirror::FrontBack).prop("facing"), Some("north"));
            let f = st("minecraft:oak_fence", &[("north", "true"), ("east", "false"), ("south", "false"), ("west", "false")]);
            let r = rotate_state(&f, Rotation::Clockwise90);
            assert_eq!(r.prop("east"), Some("true"));
            assert_eq!(r.prop("north"), Some("false"));
        }

        #[test]
        fn axis_rotation_and_rails() {
            let log = st("minecraft:oak_log", &[("axis", "x")]);
            assert_eq!(rotate_state(&log, Rotation::Clockwise90).prop("axis"), Some("z"));
            assert_eq!(rotate_state(&log, Rotation::Clockwise180).prop("axis"), Some("x"));
            let sign = st("minecraft:oak_sign", &[("rotation", "0")]);
            assert_eq!(rotate_state(&sign, Rotation::Clockwise90).prop("rotation"), Some("4"));
            assert_eq!(mirror_state(&sign, Mirror::LeftRight).prop("rotation"), Some("8"));
            assert_eq!(mirror_state(&st("minecraft:oak_sign", &[("rotation", "4")]), Mirror::FrontBack).prop("rotation"), Some("12"));
            let rail = st("minecraft:rail", &[("shape", "north_east")]);
            assert_eq!(rotate_state(&rail, Rotation::Clockwise90).prop("shape"), Some("south_east"));
            assert_eq!(rotate_state(&rail, Rotation::Clockwise180).prop("shape"), Some("south_west"));
            let straight = st("minecraft:rail", &[("shape", "north_south")]);
            assert_eq!(rotate_state(&straight, Rotation::Clockwise90).prop("shape"), Some("east_west"));
            let up = st("minecraft:rail", &[("shape", "ascending_north")]);
            assert_eq!(rotate_state(&up, Rotation::CounterClockwise90).prop("shape"), Some("ascending_west"));
        }

        #[test]
        fn stairs_doors_chests() {
            let s = st("minecraft:oak_stairs", &[("facing", "north"), ("shape", "inner_left"), ("half", "bottom")]);
            let m = mirror_state(&s, Mirror::LeftRight);
            assert_eq!(m.prop("facing"), Some("south"));
            assert_eq!(m.prop("shape"), Some("inner_right"));
            let across = mirror_state(&s, Mirror::FrontBack);
            assert_eq!(across, s);
            let door = st("minecraft:oak_door", &[("facing", "east"), ("hinge", "left")]);
            let d = mirror_state(&door, Mirror::FrontBack);
            assert_eq!((d.prop("facing"), d.prop("hinge")), (Some("west"), Some("right")));
            let chest = st("minecraft:chest", &[("facing", "north"), ("type", "left")]);
            assert_eq!(mirror_state(&chest, Mirror::LeftRight).prop("type"), Some("right"));
        }
    }
}
pub mod verify {
    //! The verifier's classification of a world block against the schematic's (`SchematicVerifier`),
    //! and Litematica's overlay colours.

    use crate::schematic::BlockState;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub enum Status {
        /// The world already holds the wanted block.
        Correct,
        /// The schematic wants a block; the world has air (or a replaceable plant, fluid).
        Missing,
        /// The schematic wants air; the world has a block.
        Extra,
        /// Another block.
        WrongBlock,
        /// The right block in another state (facing, half...).
        WrongState,
    }

    impl Status {
        /// `schematicOverlayColor*` defaults (ARGB).
        pub fn overlay_argb(self) -> u32 {
            match self {
                Status::Correct => 0x2011_FF11,
                Status::Missing => 0x2C33_B3E6,
                Status::Extra => 0x4CFF_4CE6,
                Status::WrongBlock => 0x4CFF_3333,
                Status::WrongState => 0x4CFF_9010,
            }
        }
        /// `MismatchType` text colours (RGB).
        pub fn text_rgb(self) -> u32 {
            match self {
                Status::Correct => 0x11FF11,
                Status::Missing => 0x00FFFF,
                Status::Extra => 0xFF00CF,
                Status::WrongBlock => 0xFF0000,
                Status::WrongState => 0xFFAF00,
            }
        }
        pub fn name(self) -> &'static str {
            match self {
                Status::Correct => "correct",
                Status::Missing => "missing",
                Status::Extra => "extra",
                Status::WrongBlock => "wrong block",
                Status::WrongState => "wrong state",
            }
        }
    }

    /// Properties that don't count as a wrong state: they follow neighbours or time, not the build.
    const IGNORED_PROPS: &[&str] = &["waterlogged", "distance", "persistent", "age", "leaves", "moisture", "stage", "honey_level", "occupied", "open", "has_book", "has_record", "bites", "level", "eye", "in_wall", "locked", "signal_fire", "unstable", "drag", "berries", "short", "attached", "disarmed", "hatch"];

    /// Redstone's on/off: wrong only when asked for (`power`), and never in the printer's way.
    const POWER_PROPS: &[&str] = &["power", "powered", "triggered", "lit", "extended", "enabled"];

    /// What a placed block is clicked to (a repeater's delay, a comparator's mode, a daylight
    /// detector's inversion, a note block's note): the printer sets them after placing.
    pub const CONFIG_PROPS: &[&str] = &["delay", "mode", "inverted", "note"];

    /// Blocks whose side properties are their connections to the neighbours.
    fn connects(name: &str) -> bool {
        name.ends_with("_fence")
            || name.ends_with("_pane")
            || (name.ends_with("_wall") && !name.contains("_wall_"))
            || matches!(name, "minecraft:iron_bars" | "minecraft:redstone_wire" | "minecraft:tripwire")
    }

    /// Properties placing works out from the neighbours (and old formats don't store).
    fn follows_neighbours(name: &str, key: &str) -> bool {
        (connects(name) && matches!(key, "north" | "east" | "south" | "west" | "up"))
            || (key == "shape" && name.ends_with("_stairs"))
    }

    /// Compares the world block `actual` with the schematic's `wanted` (`None`: outside the
    /// schematic, nothing to say). `actual_replaceable`: grass, snow, fluids — a missing block, not
    /// an extra one. `strict` compares every property.
    pub fn classify(
        wanted: Option<&BlockState>,
        actual: &BlockState,
        actual_replaceable: bool,
        strict: bool,
    ) -> Option<Status> {
        classify_power(wanted, actual, actual_replaceable, strict, false)
    }

    /// [`classify`], with redstone's on/off (`powered`, `lit`, `power`...) counted when `power`.
    pub fn classify_power(
        wanted: Option<&BlockState>,
        actual: &BlockState,
        actual_replaceable: bool,
        strict: bool,
        power: bool,
    ) -> Option<Status> {
        let wanted = wanted?;
        let actual_empty = actual.is_air() || actual_replaceable;
        Some(match (wanted.is_air(), actual_empty) {
            (true, true) => return None,
            (true, false) => Status::Extra,
            (false, true) => {
                if !actual.is_air() && same_block(wanted, actual) {
                    // A replaceable block that is the wanted one (snow layers, grass).
                    state_status(wanted, actual, strict, power)
                } else {
                    Status::Missing
                }
            }
            (false, false) => {
                if same_block(wanted, actual) {
                    state_status(wanted, actual, strict, power)
                } else {
                    Status::WrongBlock
                }
            }
        })
    }

    /// Whether two names are one block, or one plant at another stage of growing: a placed bamboo
    /// shoot becomes a stalk, and a kelp or vine's tip becomes body when the next one goes on.
    fn same_block(a: &BlockState, b: &BlockState) -> bool {
        a.name == b.name || plant_family(&a.name) == plant_family(&b.name)
    }

    fn plant_family(name: &str) -> &str {
        match name {
            "minecraft:bamboo_sapling" => "minecraft:bamboo",
            "minecraft:kelp_plant" => "minecraft:kelp",
            "minecraft:twisting_vines_plant" => "minecraft:twisting_vines",
            "minecraft:weeping_vines_plant" => "minecraft:weeping_vines",
            "minecraft:cave_vines_plant" => "minecraft:cave_vines",
            "minecraft:big_dripleaf_stem" => "minecraft:big_dripleaf",
            "minecraft:attached_pumpkin_stem" => "minecraft:pumpkin_stem",
            "minecraft:attached_melon_stem" => "minecraft:melon_stem",
            _ => name,
        }
    }

    fn state_status(wanted: &BlockState, actual: &BlockState, strict: bool, power: bool) -> Status {
        for (k, v) in &wanted.properties {
            if !strict
                && (IGNORED_PROPS.contains(&k.as_str())
                    || (!power && POWER_PROPS.contains(&k.as_str()))
                    || follows_neighbours(&wanted.name, k))
            {
                continue;
            }
            if let Some(a) = actual.properties.get(k)
                && a != v
            {
                return Status::WrongState;
            }
        }
        Status::Correct
    }

    /// Whether placing gave a block the printer can leave (or finish): the wanted block, with
    /// anything that comes later or doesn't count left out: redstone's on/off, the settings clicked
    /// after placing, connections, stair shapes, and a chest still waiting for its other half.
    pub fn placement_ok(wanted: &BlockState, got: &BlockState) -> bool {
        if !same_block(wanted, got) {
            return false;
        }
        for (k, v) in &wanted.properties {
            let Some(g) = got.properties.get(k) else { continue };
            if g == v
                || IGNORED_PROPS.contains(&k.as_str())
                || POWER_PROPS.contains(&k.as_str())
                || CONFIG_PROPS.contains(&k.as_str())
                || follows_neighbours(&wanted.name, k)
            {
                continue;
            }
            // A chest placed alone joins its other half when that one is placed.
            if k == "type" && is_chest(&wanted.name) && g == "single" {
                continue;
            }
            return false;
        }
        true
    }

    fn is_chest(name: &str) -> bool {
        matches!(name, "minecraft:chest" | "minecraft:trapped_chest") || name.ends_with("copper_chest")
    }

    /// How many clicks set a placed block to the wanted setting (`CONFIG_PROPS`), when that is all
    /// that is wrong with it.
    pub fn config_clicks(wanted: &BlockState, actual: &BlockState) -> Option<u32> {
        if wanted.name != actual.name {
            return None;
        }
        let mut clicks = None;
        for (k, v) in &wanted.properties {
            let Some(a) = actual.properties.get(k) else { continue };
            if a == v
                || IGNORED_PROPS.contains(&k.as_str())
                || POWER_PROPS.contains(&k.as_str())
                || follows_neighbours(&wanted.name, k)
            {
                continue;
            }
            let n = match k.as_str() {
                // Repeater: 1 -> 2 -> 3 -> 4 -> 1.
                "delay" => cycle(a, v, 4, 1)?,
                // Note block: 0..24, +1 a click.
                "note" => cycle(a, v, 25, 0)?,
                // Comparator compare/subtract, daylight detector inverted: one click flips.
                "mode" | "inverted" => 1,
                _ => return None,
            };
            if clicks.is_some() {
                return None;
            }
            clicks = Some(n);
        }
        clicks.filter(|&n| n > 0)
    }

    fn cycle(actual: &str, wanted: &str, n: u32, first: u32) -> Option<u32> {
        let a = actual.parse::<u32>().ok()?.checked_sub(first)?;
        let w = wanted.parse::<u32>().ok()?.checked_sub(first)?;
        Some((w + n - a % n) % n)
    }

    /// Whether clicking the block that is there with another of its item makes more of it: half a
    /// slab to a double slab, more candles, sea pickles, snow layers, turtle eggs, petals.
    pub fn upgradable(wanted: &BlockState, actual: &BlockState) -> bool {
        if wanted.name != actual.name {
            return false;
        }
        if wanted.name.ends_with("_slab") {
            return wanted.prop("type") == Some("double") && matches!(actual.prop("type"), Some("bottom" | "top"));
        }
        ["pickles", "candles", "layers", "eggs", "flower_amount", "segment_amount"].iter().any(|k| {
            let n = |s: &BlockState| s.prop(k).and_then(|v| v.parse::<u32>().ok());
            matches!((n(wanted), n(actual)), (Some(w), Some(a)) if w > a)
        })
    }

    /// Counts by status, for the HUD.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Tally {
        pub correct: u64,
        pub missing: u64,
        pub extra: u64,
        pub wrong_block: u64,
        pub wrong_state: u64,
    }

    impl Tally {
        pub fn add(&mut self, s: Status) {
            match s {
                Status::Correct => self.correct += 1,
                Status::Missing => self.missing += 1,
                Status::Extra => self.extra += 1,
                Status::WrongBlock => self.wrong_block += 1,
                Status::WrongState => self.wrong_state += 1,
            }
        }
        pub fn wanted(&self) -> u64 {
            self.correct + self.missing + self.wrong_block + self.wrong_state
        }
        pub fn percent(&self) -> f64 {
            let w = self.wanted();
            if w == 0 { 100.0 } else { self.correct as f64 * 100.0 / w as f64 }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn statuses() {
            let stone = BlockState::new("minecraft:stone", &[]);
            let air = BlockState::air();
            let n = BlockState::new("minecraft:furnace", &[("facing", "north"), ("lit", "false")]);
            let s = BlockState::new("minecraft:furnace", &[("facing", "south"), ("lit", "false")]);
            let lit = BlockState::new("minecraft:furnace", &[("facing", "north"), ("lit", "true")]);
            let grass = BlockState::new("minecraft:short_grass", &[]);
            assert_eq!(classify(Some(&stone), &air, false, false), Some(Status::Missing));
            assert_eq!(classify(Some(&stone), &grass, true, false), Some(Status::Missing));
            assert_eq!(classify(Some(&air), &stone, false, false), Some(Status::Extra));
            assert_eq!(classify(Some(&air), &grass, true, false), None);
            assert_eq!(classify(Some(&stone), &n, false, false), Some(Status::WrongBlock));
            assert_eq!(classify(Some(&n), &s, false, false), Some(Status::WrongState));
            assert_eq!(classify(Some(&n), &lit, false, false), Some(Status::Correct));
            assert_eq!(classify(Some(&n), &lit, false, true), Some(Status::WrongState));
            assert_eq!(classify(None, &stone, false, false), None);
        }

        #[test]
        fn connections_follow_neighbours() {
            let want = BlockState::new("minecraft:oak_fence", &[("north", "false"), ("east", "true")]);
            let got = BlockState::new("minecraft:oak_fence", &[("north", "true"), ("east", "false")]);
            assert_eq!(classify(Some(&want), &got, false, false), Some(Status::Correct));
            assert_eq!(classify(Some(&want), &got, false, true), Some(Status::WrongState));
        }

        fn st(name: &str, props: &[(&str, &str)]) -> BlockState {
            BlockState::new(name, props)
        }

        #[test]
        fn placing_leaves_power_settings_and_chest_halves() {
            let want = st("minecraft:repeater", &[("delay", "3"), ("facing", "north"), ("powered", "true")]);
            assert!(placement_ok(&want, &st("minecraft:repeater", &[("delay", "1"), ("facing", "north"), ("powered", "false")])));
            assert!(!placement_ok(&want, &st("minecraft:repeater", &[("delay", "3"), ("facing", "south"), ("powered", "true")])));
            let chest = st("minecraft:chest", &[("facing", "east"), ("type", "left")]);
            assert!(placement_ok(&chest, &st("minecraft:chest", &[("facing", "east"), ("type", "single")])));
            assert!(!placement_ok(&chest, &st("minecraft:chest", &[("facing", "east"), ("type", "right")])), "joined the wrong chest");
            let single = st("minecraft:chest", &[("facing", "east"), ("type", "single")]);
            assert!(!placement_ok(&single, &st("minecraft:chest", &[("facing", "east"), ("type", "left")])), "must stay single");
            let slab = st("minecraft:oak_slab", &[("type", "double")]);
            assert!(!placement_ok(&slab, &st("minecraft:oak_slab", &[("type", "bottom")])), "a half isn't a double");
        }

        #[test]
        fn plants_at_any_stage() {
            let bamboo = |age: &str, leaves: &str, stage: &str| st("minecraft:bamboo", &[("age", age), ("leaves", leaves), ("stage", stage)]);
            let shoot = st("minecraft:bamboo_sapling", &[]);
            for wanted in [bamboo("1", "large", "0"), bamboo("0", "none", "1"), bamboo("1", "small", "1")] {
                assert!(placement_ok(&wanted, &shoot), "a click on the ground gives a shoot");
                assert!(placement_ok(&wanted, &bamboo("0", "none", "0")));
                assert_eq!(classify(Some(&wanted), &shoot, false, false), Some(Status::Correct));
                assert_eq!(classify(Some(&wanted), &bamboo("0", "none", "0"), false, false), Some(Status::Correct));
            }
            assert_eq!(classify(Some(&shoot), &bamboo("1", "large", "0"), false, false), Some(Status::Correct), "it grew");
            let body = st("minecraft:kelp_plant", &[]);
            let tip = st("minecraft:kelp", &[("age", "3")]);
            assert!(placement_ok(&body, &tip));
            assert!(!placement_ok(&body, &shoot));
            assert_eq!(classify(Some(&body), &st("minecraft:stone", &[]), false, false), Some(Status::WrongBlock));
        }

        #[test]
        fn clicks_to_set_up() {
            let r = |d: &str| st("minecraft:repeater", &[("delay", d), ("facing", "north"), ("powered", "false")]);
            assert_eq!(config_clicks(&r("3"), &r("1")), Some(2));
            assert_eq!(config_clicks(&r("1"), &r("4")), Some(1), "4 wraps to 1");
            assert_eq!(config_clicks(&r("2"), &r("2")), None);
            let c = |m: &str| st("minecraft:comparator", &[("mode", m), ("facing", "west")]);
            assert_eq!(config_clicks(&c("subtract"), &c("compare")), Some(1));
            let n = |v: &str| st("minecraft:note_block", &[("note", v), ("instrument", "harp")]);
            assert_eq!(config_clicks(&n("1"), &n("24")), Some(2));
            let wrong_facing = st("minecraft:repeater", &[("delay", "1"), ("facing", "south"), ("powered", "false")]);
            assert_eq!(config_clicks(&r("3"), &wrong_facing), None, "turned the wrong way: clicking can't fix it");
        }

        #[test]
        fn stacking_more_of_a_block() {
            assert!(upgradable(&st("minecraft:oak_slab", &[("type", "double")]), &st("minecraft:oak_slab", &[("type", "bottom")])));
            assert!(!upgradable(&st("minecraft:oak_slab", &[("type", "top")]), &st("minecraft:oak_slab", &[("type", "bottom")])));
            assert!(upgradable(&st("minecraft:candle", &[("candles", "3")]), &st("minecraft:candle", &[("candles", "1")])));
            assert!(!upgradable(&st("minecraft:candle", &[("candles", "1")]), &st("minecraft:candle", &[("candles", "3")])));
        }

        #[test]
        fn power_counts_when_asked() {
            let want = st("minecraft:lever", &[("powered", "true"), ("face", "floor"), ("facing", "north")]);
            let got = st("minecraft:lever", &[("powered", "false"), ("face", "floor"), ("facing", "north")]);
            assert_eq!(classify_power(Some(&want), &got, false, false, false), Some(Status::Correct));
            assert_eq!(classify_power(Some(&want), &got, false, false, true), Some(Status::WrongState));
        }
    }
}

pub use placement::{LayerMode, Placement};
pub use schematic::{BlockState, Schematic};
pub use transform::{Mirror, Rotation};
pub use verify::{Status, Tally};

fn is_schematic(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    formats::EXTENSIONS.iter().any(|e| lower.ends_with(e))
}

/// `name` without its ending.
fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

/// Lists the schematic files in `dir` (all formats in [`formats::EXTENSIONS`], non-recursive,
/// sorted by name).
pub fn list_schematics(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            is_schematic(&name).then_some(name)
        })
        .collect();
    names.sort_by_key(|n| n.to_ascii_lowercase());
    names
}

/// Finds a schematic by exact file name, name without extension, or unique prefix.
pub fn find_schematic(dir: &std::path::Path, query: &str) -> Result<String, String> {
    let names = list_schematics(dir);
    let q = query.to_ascii_lowercase();
    if let Some(n) = names.iter().find(|n| n.to_ascii_lowercase() == q) {
        return Ok(n.clone());
    }
    // `house` for `house.schem`; with `house.litematic` next to it, the .litematic wins.
    let same: Vec<&String> = names.iter().filter(|n| stem(n).to_ascii_lowercase() == q).collect();
    if let Some(n) = same.iter().find(|n| n.to_ascii_lowercase().ends_with(".litematic")).or(same.first()) {
        return Ok((*n).clone());
    }
    let hits: Vec<&String> = names.iter().filter(|n| n.to_ascii_lowercase().starts_with(&q)).collect();
    match hits.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(format!("no schematic \"{query}\" in {}", dir.display())),
        many => Err(format!(
            "\"{query}\" matches {}: {}",
            many.len(),
            many.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        )),
    }
}

pub mod inflate;
pub mod plan;
pub mod report;

#[cfg(test)]
mod golden_tests;
