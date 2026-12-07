//! Dependency-free, safe-Rust RFC 1950 (zlib), RFC 1951 (DEFLATE) and RFC 1952
//! (gzip) reader used when `schem-core` is built without `flate2` (the native
//! `.smod` build, so Compile v2 needs zero crates.io dependencies).
//!
//! When the `flate2-backend` feature is enabled (CLI and desktop tests), the
//! exact same entry points are differential-tested against `flate2` and exposed
//! through `schem-cli --pure-inflate` for byte-parity checks against `tools/schem.py`.

use std::sync::OnceLock;

const MAX_BITS: usize = 15;
const FAST_BITS: u32 = 9;
const MAX_WINDOW: usize = 32_768;

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049,
    3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13,
];
const CLEN_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

const CRC_TABLE: [u32; 256] = make_crc_table();

const fn make_crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut n = 0usize;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
}

/// IEEE CRC-32 (gzip `CRC32` and `FHCRC`).
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in bytes {
        c = CRC_TABLE[((c ^ u32::from(b)) & 0xff) as usize] ^ (c >> 8);
    }
    !c
}

/// Adler-32 (zlib trailer, RFC 1950).
pub fn adler32(bytes: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    const NMAX: usize = 5_552;
    let mut a = 1u32;
    let mut b = 0u32;
    for chunk in bytes.chunks(NMAX) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

/// Absolute bit cursor: byte alignment (`stored` blocks and stream trailers) can
/// never drift from buffered look-ahead because look-ahead never advances it.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read(&mut self, n: u32) -> Result<u32, String> {
        debug_assert!(n <= 16);
        if n == 0 {
            return Ok(0);
        }
        let total = self.data.len().saturating_mul(8);
        if self.pos > total || (n as usize) > total - self.pos {
            return Err("deflate: unexpected end of input".into());
        }
        let byte = self.pos >> 3;
        let shift = self.pos & 7;
        let mut word = u32::from(self.data[byte]);
        if let Some(&b) = self.data.get(byte + 1) {
            word |= u32::from(b) << 8;
        }
        if shift + (n as usize) > 16
            && let Some(&b) = self.data.get(byte + 2)
        {
            word |= u32::from(b) << 16;
        }
        self.pos += n as usize;
        Ok((word >> shift) & ((1u32 << n) - 1))
    }

    /// Up to `FAST_BITS` bits without consuming; zero-padded past the last byte,
    /// paired with how many real bits remain so end-of-stream codes stay exact.
    fn peek_fast(&self) -> (usize, u32) {
        let total = self.data.len().saturating_mul(8);
        let have = total.saturating_sub(self.pos).min(FAST_BITS as usize) as u32;
        let byte = self.pos >> 3;
        let shift = self.pos & 7;
        let mut word = 0u32;
        for (k, slot) in [0u32, 8, 16].into_iter().enumerate() {
            if let Some(&b) = self.data.get(byte + k) {
                word |= u32::from(b) << slot;
            }
        }
        (((word >> shift) & ((1u32 << FAST_BITS) - 1)) as usize, have)
    }

    fn align_byte(&mut self) {
        self.pos = self.pos.saturating_add(7) & !7;
    }

    fn byte_pos(&self) -> usize {
        self.pos.div_ceil(8)
    }
}

/// Canonical Huffman decoder: a `1 << min(max_len, 9)` reversed-bit lookup table
/// (`(len << 12) | symbol`, `0` = miss) plus the per-length `count`/`symbols`
/// fallback for codes longer than 9 bits (or with fewer than `len` bits left).
struct Huffman {
    count: [u16; MAX_BITS + 1],
    symbols: Vec<u16>,
    max_len: u32,
    fast_bits: u32,
    fast: Vec<u16>,
    nonzero: usize,
}

impl Huffman {
    /// `Ok((tree, left))`: `left < 0` is rejected here (over-subscribed); `left > 0`
    /// means incomplete, which callers admit only for a single length-1 symbol
    /// (matching zlib / puff), or for an absent distance tree (`nonzero == 0`).
    fn build(lengths: &[u8], fast_cap: u32) -> Result<(Self, i32), String> {
        let mut count = [0u16; MAX_BITS + 1];
        for &len in lengths {
            let l = usize::from(len);
            if l > MAX_BITS {
                return Err("deflate: code length above 15".into());
            }
            count[l] += 1;
        }
        let nonzero = lengths.len() - usize::from(count[0]);
        let max_len = (1..=MAX_BITS).rev().find(|&l| count[l] > 0).unwrap_or(0) as u32;
        let mut left = 1i32;
        for &c in &count[1..] {
            left = (left << 1) - i32::from(c);
            if left < 0 {
                return Err("deflate: over-subscribed Huffman code".into());
            }
        }
        let mut next_code = [0u32; MAX_BITS + 2];
        let mut code = 0u32;
        for (l, slot) in next_code.iter_mut().enumerate().take(MAX_BITS + 1).skip(1) {
            code = (code + u32::from(count[l - 1])) << 1;
            *slot = code;
        }
        let mut offsets = [0usize; MAX_BITS + 1];
        let mut sum = 0usize;
        for (off, &c) in offsets.iter_mut().zip(count.iter()).skip(1) {
            *off = sum;
            sum += usize::from(c);
        }
        let mut symbols = vec![0u16; nonzero];
        let fast_bits = max_len.min(fast_cap);
        let mut fast = vec![0u16; if fast_bits == 0 { 0 } else { 1 << fast_bits }];
        for (sym, &len) in lengths.iter().enumerate() {
            let l = usize::from(len);
            if l == 0 {
                continue;
            }
            symbols[offsets[l]] = sym as u16;
            offsets[l] += 1;
            let c = next_code[l];
            next_code[l] += 1;
            if u32::from(len) <= fast_bits {
                let rev = c.reverse_bits() >> (32 - u32::from(len));
                let entry = (u16::from(len) << 12) | (sym as u16);
                let step = 1usize << len;
                let mut i = rev as usize;
                while i < fast.len() {
                    fast[i] = entry;
                    i += step;
                }
            }
        }
        Ok((
            Self { count, symbols, max_len, fast_bits, fast, nonzero },
            left,
        ))
    }

    fn check_tree(&self, left: i32, what: &str, allow_empty: bool) -> Result<(), String> {
        if self.nonzero == 0 {
            return if allow_empty {
                Ok(())
            } else {
                Err(format!("deflate: empty {what} code"))
            };
        }
        if left > 0 && !(self.nonzero == 1 && self.count[1] == 1) {
            return Err(format!("deflate: incomplete {what} code"));
        }
        Ok(())
    }

    fn decode(&self, bits: &mut Bits<'_>) -> Result<u16, String> {
        if self.nonzero == 0 {
            return Err("deflate: length code used with an empty distance tree".into());
        }
        if self.fast_bits > 0 {
            let (idx, have) = bits.peek_fast();
            // `peek_fast` returns FAST_BITS look-ahead bits, while short dynamic trees
            // allocate only `1 << fast_bits` slots (replicated every `1 << code_len`).
            let entry = self.fast[idx & (self.fast.len() - 1)];
            if entry != 0 {
                let len = u32::from(entry >> 12);
                if len <= have {
                    bits.pos += len as usize;
                    return Ok(entry & 0x0fff);
                }
            }
        }
        // Canonical MSB-first code read one LSB-packed bit at a time (RFC 1951 §3.1.1).
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        for &raw_count in self.count.iter().take(self.max_len as usize + 1).skip(1) {
            code |= bits.read(1)? as i32;
            let count = i32::from(raw_count);
            if code - first < count {
                let slot = (index + (code - first)) as usize;
                return self
                    .symbols
                    .get(slot)
                    .copied()
                    .ok_or_else(|| "deflate: invalid Huffman symbol".into());
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("deflate: invalid Huffman code".into())
    }
}

struct Fixed {
    lit: Huffman,
    dist: Huffman,
}

fn fixed_tables() -> &'static Fixed {
    static FIXED: OnceLock<Fixed> = OnceLock::new();
    FIXED.get_or_init(|| build_fixed(FAST_BITS))
}

fn build_fixed(fast_cap: u32) -> Fixed {
    let mut lit = [0u8; 288];
    lit[..144].fill(8);
    lit[144..256].fill(9);
    lit[256..280].fill(7);
    lit[280..].fill(8);
    let dist = [5u8; 32];
    Fixed {
        lit: Huffman::build(&lit, fast_cap).expect("RFC 1951 fixed lit/len").0,
        dist: Huffman::build(&dist, fast_cap).expect("RFC 1951 fixed dist").0,
    }
}

fn dynamic_tables(bits: &mut Bits<'_>, fast_cap: u32) -> Result<(Huffman, Huffman), String> {
    let hlit = bits.read(5)? as usize + 257;
    let hdist = bits.read(5)? as usize + 1;
    let hclen = bits.read(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err("deflate: too many length or distance symbols".into());
    }
    let mut clen = [0u8; 19];
    for &slot in &CLEN_ORDER[..hclen] {
        clen[slot] = bits.read(3)? as u8;
    }
    let (ctree, cleft) = Huffman::build(&clen, fast_cap)?;
    if cleft != 0 {
        return Err("deflate: incomplete code-length code".into());
    }
    let total = hlit + hdist;
    let mut lengths = vec![0u8; total];
    let mut i = 0usize;
    while i < total {
        let sym = ctree.decode(bits)?;
        match sym {
            0..=15 => {
                lengths[i] = sym as u8;
                i += 1;
            }
            16 => {
                if i == 0 {
                    return Err("deflate: repeat with no previous code length".into());
                }
                let prev = lengths[i - 1];
                let n = bits.read(2)? as usize + 3;
                if n > total - i {
                    return Err("deflate: code-length repeat overflows header".into());
                }
                lengths[i..i + n].fill(prev);
                i += n;
            }
            17 | 18 => {
                let n = if sym == 17 {
                    bits.read(3)? as usize + 3
                } else {
                    bits.read(7)? as usize + 11
                };
                if n > total - i {
                    return Err("deflate: zero repeat overflows header".into());
                }
                i += n;
            }
            _ => return Err("deflate: invalid code-length symbol".into()),
        }
    }
    if lengths[256] == 0 {
        return Err("deflate: literal/length tree has no end-of-block code".into());
    }
    let (lit, lleft) = Huffman::build(&lengths[..hlit], fast_cap)?;
    lit.check_tree(lleft, "literal/length", false)?;
    let (dist, dleft) = Huffman::build(&lengths[hlit..], fast_cap)?;
    dist.check_tree(dleft, "distance", true)?;
    Ok((lit, dist))
}

fn decode_compressed(
    bits: &mut Bits<'_>,
    lit: &Huffman,
    dist: &Huffman,
    out: &mut Vec<u8>,
    window_start: usize,
    max_out: usize,
) -> Result<(), String> {
    loop {
        let sym = lit.decode(bits)?;
        match sym {
            0..=255 => {
                if out.len() >= max_out {
                    return Err(too_large());
                }
                out.push(sym as u8);
            }
            256 => return Ok(()),
            257..=285 => {
                let li = usize::from(sym - 257);
                let len = usize::from(LENGTH_BASE[li]) + bits.read(u32::from(LENGTH_EXTRA[li]))? as usize;
                let dsym = usize::from(dist.decode(bits)?);
                if dsym >= 30 {
                    return Err("deflate: reserved distance symbol".into());
                }
                let d = usize::from(DIST_BASE[dsym]) + bits.read(u32::from(DIST_EXTRA[dsym]))? as usize;
                let available = out.len() - window_start;
                if d == 0 || d > available || d > MAX_WINDOW {
                    return Err("deflate: distance too far back".into());
                }
                if len > max_out.saturating_sub(out.len()) {
                    return Err(too_large());
                }
                out.reserve(len);
                for _ in 0..len {
                    let b = out[out.len() - d];
                    out.push(b);
                }
            }
            _ => return Err("deflate: reserved literal/length symbol".into()),
        }
    }
}

fn too_large() -> String {
    "file too large once unpacked".into()
}

/// Raw DEFLATE stream appended to `out`; matches may not reach before `window_start`.
/// Returns the byte offset just past the final block (after byte rounding).
fn inflate_raw_into(
    data: &[u8],
    out: &mut Vec<u8>,
    window_start: usize,
    max_out: usize,
    fast_cap: u32,
) -> Result<usize, String> {
    let mut bits = Bits::new(data);
    loop {
        let final_block = bits.read(1)? != 0;
        match bits.read(2)? {
            0 => {
                bits.align_byte();
                let at = bits.byte_pos();
                let head = data
                    .get(at..at + 4)
                    .ok_or("deflate: truncated stored block header")?;
                let len = u16::from_le_bytes([head[0], head[1]]);
                let nlen = u16::from_le_bytes([head[2], head[3]]);
                if nlen != !len {
                    return Err("deflate: stored block LEN/NLEN mismatch".into());
                }
                let len = usize::from(len);
                let start = at + 4;
                let end = start
                    .checked_add(len)
                    .filter(|&end| end <= data.len())
                    .ok_or("deflate: truncated stored block")?;
                if len > max_out.saturating_sub(out.len()) {
                    return Err(too_large());
                }
                out.extend_from_slice(&data[start..end]);
                bits.pos = end * 8;
            }
            1 if fast_cap == FAST_BITS => {
                let fixed = fixed_tables();
                decode_compressed(&mut bits, &fixed.lit, &fixed.dist, out, window_start, max_out)?;
            }
            1 => {
                let fixed = build_fixed(fast_cap);
                decode_compressed(&mut bits, &fixed.lit, &fixed.dist, out, window_start, max_out)?;
            }
            2 => {
                let (lit, dist) = dynamic_tables(&mut bits, fast_cap)?;
                decode_compressed(&mut bits, &lit, &dist, out, window_start, max_out)?;
            }
            _ => return Err("deflate: reserved block type".into()),
        }
        if final_block {
            return Ok(bits.byte_pos());
        }
    }
}

/// Decompresses one raw RFC 1951 stream, returning `(bytes, consumed_input_bytes)`.
pub fn inflate_raw(data: &[u8], max_out: usize) -> Result<(Vec<u8>, usize), String> {
    let mut out = Vec::new();
    let used = inflate_raw_into(data, &mut out, 0, max_out, FAST_BITS)?;
    Ok((out, used))
}

/// Decompresses an RFC 1950 zlib stream (no preset dictionary, Adler-32 verified).
pub fn unzlib(data: &[u8], max_out: usize) -> Result<Vec<u8>, String> {
    unzlib_with(data, max_out, FAST_BITS)
}

fn unzlib_with(data: &[u8], max_out: usize, fast_cap: u32) -> Result<Vec<u8>, String> {
    let head = data.get(..2).ok_or("zlib: truncated header")?;
    let (cmf, flg) = (head[0], head[1]);
    if cmf & 0x0f != 8 || cmf >> 4 > 7 {
        return Err("zlib: unsupported compression method or window".into());
    }
    if !(u16::from(cmf) * 256 + u16::from(flg)).is_multiple_of(31) {
        return Err("zlib: header check failed".into());
    }
    if flg & 0x20 != 0 {
        return Err("zlib: preset dictionaries are not supported".into());
    }
    let mut out = Vec::new();
    let used = inflate_raw_into(&data[2..], &mut out, 0, max_out, fast_cap)?;
    let trailer_at = 2 + used;
    let trailer = data
        .get(trailer_at..trailer_at + 4)
        .ok_or("zlib: missing Adler-32 trailer")?;
    if trailer_at + 4 != data.len() {
        return Err("zlib: trailing bytes after stream".into());
    }
    let want = u32::from_be_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    if adler32(&out) != want {
        return Err("zlib: Adler-32 mismatch".into());
    }
    Ok(out)
}

fn take_cstring(data: &[u8], at: &mut usize) -> Result<(), String> {
    let rest = data.get(*at..).ok_or("gzip: truncated header")?;
    let nul = rest
        .iter()
        .position(|&b| b == 0)
        .ok_or("gzip: unterminated header string")?;
    *at += nul + 1;
    Ok(())
}

/// Decompresses an RFC 1952 gzip stream, including concatenated members and
/// optional `FEXTRA` / `FNAME` / `FCOMMENT` / `FHCRC` headers. Every member's CRC-32,
/// `ISIZE`, dictionary window and the shared `max_out` cap are enforced.
pub fn gunzip(data: &[u8], max_out: usize) -> Result<Vec<u8>, String> {
    gunzip_with(data, max_out, FAST_BITS)
}

fn gunzip_with(data: &[u8], max_out: usize, fast_cap: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut at = 0usize;
    loop {
        let member_start = at;
        let head = data.get(at..at + 10).ok_or("gzip: truncated header")?;
        if head[0] != 0x1f || head[1] != 0x8b || head[2] != 8 {
            return Err("gzip: bad magic or compression method".into());
        }
        let flg = head[3];
        if flg & 0xe0 != 0 {
            return Err("gzip: reserved header flags set".into());
        }
        at += 10;
        if flg & 0x04 != 0 {
            let xlen_bytes = data.get(at..at + 2).ok_or("gzip: truncated FEXTRA length")?;
            let xlen = usize::from(u16::from_le_bytes([xlen_bytes[0], xlen_bytes[1]]));
            at = at
                .checked_add(2 + xlen)
                .filter(|&end| end <= data.len())
                .ok_or("gzip: truncated FEXTRA")?;
        }
        if flg & 0x08 != 0 {
            take_cstring(data, &mut at)?;
        }
        if flg & 0x10 != 0 {
            take_cstring(data, &mut at)?;
        }
        if flg & 0x02 != 0 {
            let crc_bytes = data.get(at..at + 2).ok_or("gzip: truncated FHCRC")?;
            let want = u16::from_le_bytes([crc_bytes[0], crc_bytes[1]]);
            let head = data.get(member_start..at).ok_or("gzip: truncated header")?;
            if (crc32(head) & 0xffff) != u32::from(want) {
                return Err("gzip: header CRC16 mismatch".into());
            }
            at += 2;
        }
        let window_start = out.len();
        let body = data.get(at..).ok_or("gzip: truncated deflate stream")?;
        let used = inflate_raw_into(body, &mut out, window_start, max_out, fast_cap)?;
        at += used;
        let trailer = data.get(at..at + 8).ok_or("gzip: truncated trailer")?;
        let want_crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
        let want_len = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
        let member = &out[window_start..];
        if crc32(member) != want_crc {
            return Err("gzip: CRC-32 mismatch".into());
        }
        if (member.len() as u32) != want_len {
            return Err("gzip: unpacked size (ISIZE) mismatch".into());
        }
        at += 8;
        if at == data.len() || data[at..].iter().all(|&b| b == 0) {
            return Ok(out);
        }
        if data.get(at..at + 2) != Some(&[0x1f, 0x8b][..]) {
            return Err("gzip: trailing garbage after member".into());
        }
    }
}

fn put_stored_deflate(out: &mut Vec<u8>, payload: &[u8]) {
    if payload.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xff, 0xff]);
        return;
    }
    let mut at = 0usize;
    while at < payload.len() {
        let n = (payload.len() - at).min(usize::from(u16::MAX));
        let last = at + n == payload.len();
        let len = n as u16;
        out.push(u8::from(last)); // BTYPE=00, BFINAL on the last block; already byte-aligned.
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(&payload[at..at + n]);
        at += n;
    }
}

/// Valid gzip stream made of stored DEFLATE blocks: used by `nbt::write_gzip`
/// (tests and converters) when `flate2` is not linked. Readers always accept
/// stored, fixed and dynamic blocks alike.
pub fn gzip_store(payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    put_stored_deflate(&mut out, payload);
    out.extend_from_slice(&crc32(payload).to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out
}

/// Valid zlib stream made of stored DEFLATE blocks (test / fixture helper).
pub fn zlib_store(payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    put_stored_deflate(&mut out, payload);
    out.extend_from_slice(&adler32(payload).to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(s.len().is_multiple_of(2));
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex pair"))
            .collect()
    }

    fn fill_dist_32768() -> Vec<u8> {
        let mut v = b"TAG!".to_vec();
        v.extend((0..32_764usize).map(|i| ((i * 73 + (i >> 8) * 19) & 0xff) as u8));
        v.extend_from_slice(b"TAG!");
        v
    }

    fn part_one() -> Vec<u8> {
        let mut v = b"first member: ".to_vec();
        v.extend_from_slice(&b"abc".repeat(50));
        v
    }

    fn zlib_vectors() -> Vec<(&'static str, Vec<u8>, Vec<u8>)> {
        let mut skew = b"alpha beta gamma delta epsilon zeta eta theta iota kappa lambda ".repeat(25);
        for _ in 0..3 {
            skew.extend(32u8..127);
        }
        skew.extend_from_slice(&b"alpha ".repeat(80));
        let mut rle = b"Q".repeat(600);
        rle.extend_from_slice(&b"R".repeat(300));
        rle.extend_from_slice(&b"Q".repeat(20));
        let mut single = b"ab".to_vec();
        single.extend_from_slice(&b"b".repeat(5_000));
        single.extend_from_slice(&b"c".repeat(4_000));
        vec![
            ("empty", Vec::new(), unhex("789c030000000001")),
            ("one_byte", b"A".to_vec(), unhex("789c73040000420042")),
            ("fixed_hello", b"hello hello hello!".repeat(2), unhex("7801cb48cdc9c957c840908a19182200f8a20d3b")),
            (
                "stored_260",
                (0u16..=255).map(|x| x as u8).chain([0, 1, 2, 3]).collect(),
                unhex(concat!(
                    "7801010401fbfe000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728",
                    "292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758",
                    "595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788",
                    "898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8",
                    "b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8",
                    "e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff00010203ac227f87",
                )),
            ),
            (
                "dynamic_text",
                b"the quick brown fox jumps over the lazy dog. ".repeat(40),
                unhex(concat!(
                    "789c2bc94855282ccd4cce56482aca2fcf5348cbaf50c82acd2d2856c82f4b2d5228014ae72456552aa4e4a7eb8179a3",
                    "8a47158f2a1e553caa7854f130520c008d988b37",
                )),
            ),
            ("rle_258", rle, unhex("78010b1c05a38006206814100d02b100008ac62454")),
            ("dist_32768", fill_dist_32768(), unhex(concat!(
                    "789ccdd103b710060040e16c2ffbc5652eeba597f9e2b2b56cdbb66dbb96ad2dbb2ddb367fc6bdffe03be70b0e0c0a08",
                    "517ae27fa9fedafab3d4846b29db6cf91134fe6a8ad69bbf971c7725a0d5a66f25c65e4ede72e3d7e2632e256bb1e14b",
                    "b1d11793365fffb9e8a80b499aadfb1438f27ce2a66b3f1619712e5193351f0a0f3f9bb0f1eaf785869d49d068d5bb82",
                    "434fc76fb8f26d8121a7e23558f126ffe09371eb2f7f9d6fd0bf71ea2d7b9577e03fb1eb2e7d9967c089dfea2c7991bb",
                    "fff1587f2e7e9eabdfb198b5173dfba3efd118b5163ecdd9e748f49a0b9ee4e87d385a8df98fb3f73a14b5fabc47d97a",
                    "1e8c526deec3ac3d0e440e9ef3204bf7fd91aacebe9fb9dbbe885566ddcbd4756f84ca33ef66ecb2277ca519773274de",
                    "1daee2f4dbe93bed0a5b61daad741d7786293ff5e6ef1d76842e37e546daf67f872a3bf97a9a76db439699f47feab6db",
                    "140830418100131408304181001314083041810013140830418100131408304181001314083041810013140830418100",
                    "131408304181001314083041810013140830418100131408304181001314083041810013140830418100131408304181",
                    "001314083041810013140830418100131408304181001314083041810013140830418100131408304181001314083041",
                    "810013140830418100131408304181001314083041810013140830418100131408304181001314083041810013140830",
                    "418100131408304181001314083041810013140830418100131408304181001314083041810013140830418100131408",
                    "304181001314083041810013140830418100131408304181001314083041810013140830418100131408304181001314",
                    "083041810013140830418100131408304181001314083041810013140830418100131408304181001314083041810013",
                    "140830418100131408304181001314083041810013140830418100131408304181001314083041810013140830418100",
                    "131408304181001314083041810013140830418100131408304181001314083041810013140830418100131408304181",
                    "00131408304181001314082821383028e0170835c3d2",
                ))),
            (
                "huffman_only",
                (0..400).map(|i| (i % 7) as u8).collect(),
                unhex(concat!(
                    "780105c105010000000220fbff640194d381723a504e07cae940391d28a703e574a09c0e94d381723a504e07cae94039",
                    "1d28a703e574a09c0e94d381723a504e07cae940391d28a703e574a09c0e94d381723a504e07cae940391d28a703e574",
                    "a09c0e94d381723a504e07cae940391d28a703e574a09c0e94d381723a504e07cae940391d28a703e574a09c0e94d381",
                    "723a504e07cae940391d28a703e574a09c0e94d3e1a75604ae",
                )),
            ),
            ("single_dist", single, unhex("789cedc1411100000803a0accefe1d4ce1ed034c00000000807f0b000000d41dc8f38677")),
            ("dynamic_skew", skew, unhex(concat!(
                    "78da4bcc29c84854484a2d4954484fcccd4d544849cd01b2530b8a3373f2f314aa4012205c92012233f3814476624141",
                    "a2424e626e524aa242e2a8fe51fda3fa47f58fea1f91fa151495945554d5d43534b5b47574f5f40d0c8d8c4d4ccdcc2d",
                    "2cadac6d6cedec1d1c9d9c5d5cdddc3d3cbdbc7d7cfdfc030283824342c3c22322a3a26362e3e2131293925352d3d233",
                    "32b3b27372f3f20b0a8b8a4b4acbca2b2aabaa6b6aeb86b6f190c01d25872b0900317546e9",
                ))),
        ]
    }

    #[test]
    fn python_zlib_vectors_match_both_fast_and_canonical_paths() {
        for (name, plain, z) in zlib_vectors() {
            for cap in [FAST_BITS, 0] {
                let got = unzlib_with(&z, 1 << 20, cap)
                    .unwrap_or_else(|e| panic!("{name} cap={cap}: {e}"));
                assert_eq!(got, plain, "{name} cap={cap}");
            }
            if !plain.is_empty() {
                assert_eq!(unzlib(&z, plain.len() - 1).unwrap_err(), too_large(), "{name} cap");
            }
            // Re-wrap the raw DEFLATE payload (bytes 2..len-4) as gzip.
            let mut gz = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
            gz.extend_from_slice(&z[2..z.len() - 4]);
            gz.extend_from_slice(&crc32(&plain).to_le_bytes());
            gz.extend_from_slice(&(plain.len() as u32).to_le_bytes());
            assert_eq!(gunzip(&gz, 1 << 20).unwrap(), plain, "{name} as gzip");
        }
    }

    #[test]
    fn stored_encoders_roundtrip_over_block_boundaries() {
        for len in [0usize, 1, 65_535, 65_536, 131_123] {
            let plain: Vec<u8> = (0..len).map(|i| (i.wrapping_mul(31) & 0xff) as u8).collect();
            assert_eq!(gunzip(&gzip_store(&plain), len + 1).unwrap(), plain);
            assert_eq!(unzlib(&zlib_store(&plain), len + 1).unwrap(), plain);
            if len > 0 {
                assert_eq!(gunzip(&gzip_store(&plain), len - 1).unwrap_err(), too_large());
            }
        }
    }

    #[test]
    fn multi_member_gzip_and_all_optional_headers() {
        let mut two = part_one();
        two.extend_from_slice(b"second member: ");
        two.extend(0u8..100);
        let multi = unhex(concat!(
                    "1f8b08000000000002034bcb2c2a2e51c84dcd4d4a2db252484c4a1e840800c29d79a5a40000001f8b08000000000002",
                    "032b4e4dcecf4b51c84dcd4d4a2db2526060646266616563e7e0e4e2e6e1e5e317101412161115139790949296919593",
                    "5750545256515553d7d0d4d2d6d1d5d33730343236313533b7b0b4b2b6b1b5b37770747276717573f7f0f4f2f6f1f5f3",
                    "0f080c0a0e090d0b8f888c8a8e898d8b4f484c4a0600c650db9573000000",
                ));
        assert_eq!(gunzip(&multi, 1 << 20).unwrap(), two);
        let mut padded = multi.clone();
        padded.extend_from_slice(&[0, 0, 0]);
        assert_eq!(gunzip(&padded, 1 << 20).unwrap(), two);
        assert_eq!(gunzip(&multi, two.len() - 1).unwrap_err(), too_large());
        let fancy = unhex(concat!(
                    "1f8b081e0000000000ff040045583432686f7573652e6e6274006d6164652062792074657374003cd34bcb2c2a2e51c8",
                    "4dcd4d4a2db252484c4a1e840800c29d79a5a4000000",
                ));
        assert_eq!(gunzip(&fancy, 1 << 20).unwrap(), part_one());
        // Flip one byte inside FNAME before FHCRC; header CRC16 must catch it.
        let mut bad_hcrc = fancy.clone();
        bad_hcrc[16] ^= 1;
        assert!(gunzip(&bad_hcrc, 1 << 20).is_err());
    }

    #[test]
    fn checksums_match_known_rfc_values() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        assert_eq!(adler32(b""), 1);
    }

    #[test]
    fn corrupt_headers_trailers_and_limits_are_refused() {
        let plain = fill_dist_32768();
        let gz = gzip_store(&plain);
        let mut bad_crc = gz.clone();
        let n = bad_crc.len();
        bad_crc[n - 8] ^= 0x80;
        assert!(gunzip(&bad_crc, 1 << 20).unwrap_err().contains("CRC-32"));
        let mut bad_size = gz.clone();
        bad_size[n - 4] ^= 1;
        assert!(gunzip(&bad_size, 1 << 20).unwrap_err().contains("ISIZE"));
        let mut bad_nlen = gz.clone();
        bad_nlen[13] ^= 0xff;
        assert!(gunzip(&bad_nlen, 1 << 20).unwrap_err().contains("NLEN"));
        assert_eq!(gunzip(&gz, plain.len() - 1).unwrap_err(), too_large());
        let mut trailing = gz.clone();
        trailing.push(1);
        assert!(gunzip(&trailing, 1 << 20).is_err());

        let (_, _, z) = zlib_vectors().remove(7);
        let mut bad_adler = z.clone();
        let m = bad_adler.len();
        bad_adler[m - 1] ^= 1;
        assert!(unzlib(&bad_adler, 1 << 20).unwrap_err().contains("Adler-32"));
        let mut fdict = vec![0x78, 0x20];
        let rem = (u16::from(fdict[0]) * 256 + u16::from(fdict[1])) % 31;
        fdict[1] += (31 - rem as u8) % 31;
        assert!(unzlib(&fdict, 1 << 20).unwrap_err().contains("dictionaries"));
        assert!(inflate_raw(&[0x07], 64).unwrap_err().contains("reserved block type"));
        let mut bits = Bits::new(&[0xff; 2]);
        assert_eq!(bits.read(8).unwrap(), 0xff);
        assert!(bits.read(9).is_err());
        assert_eq!(bits.read(8).unwrap(), 0xff);
        assert!(bits.read(1).is_err());
    }

    #[test]
    fn over_subscribed_and_incomplete_trees_are_refused() {
        // Three length-1 codes need 1.5 bits of space: over-subscribed.
        assert!(Huffman::build(&[1, 1, 1], FAST_BITS).is_err());
        // Two codes of length 2 leave half the space unused (not a single length-1 code).
        let (tree, left) = Huffman::build(&[2, 2], FAST_BITS).unwrap();
        assert!(left > 0);
        assert!(tree.check_tree(left, "literal/length", false).is_err());
        // One length-1 code is admitted for lit/dist (zlib / puff), never for CLEN.
        let (one, one_left) = Huffman::build(&[1], FAST_BITS).unwrap();
        assert!(one_left > 0);
        assert!(one.check_tree(one_left, "distance", true).is_ok());
        // Empty distance tree is allowed, empty literal tree is not.
        let (empty, eleft) = Huffman::build(&[0, 0], FAST_BITS).unwrap();
        assert!(empty.check_tree(eleft, "distance", true).is_ok());
        assert!(empty.check_tree(eleft, "literal/length", false).is_err());
    }

    #[derive(Default)]
    struct BitPack {
        acc: u32,
        nbits: u32,
        bytes: Vec<u8>,
    }

    impl BitPack {
        fn bit(&mut self, bit: u32) {
            self.acc |= (bit & 1) << self.nbits;
            self.nbits += 1;
            if self.nbits == 8 {
                self.bytes.push(self.acc as u8);
                self.acc = 0;
                self.nbits = 0;
            }
        }
        fn lsb(&mut self, v: u32, len: u32) {
            for k in 0..len {
                self.bit((v >> k) & 1);
            }
        }
        fn msb(&mut self, v: u32, len: u32) {
            for k in (0..len).rev() {
                self.bit((v >> k) & 1);
            }
        }
        fn finish(mut self) -> Vec<u8> {
            if self.nbits > 0 {
                self.bytes.push(self.acc as u8);
            }
            self.bytes
        }
    }

    fn hand_fixed_stream(dist_code: u32) -> Vec<u8> {
        // Fixed block: literal 'a' (sym 0x61 -> code 0x30+0x61=0x91, 8 bits MSB-first),
        // length=3 (sym 257 -> 7-bit code 0000001), `dist_code` (5 bits MSB-first),
        // then EOB (sym 256 -> 0000000). Header fields pack LSB-first; Huffman codes MSB-first.
        let mut pack = BitPack::default();
        pack.lsb(1, 1); // BFINAL=1
        pack.lsb(1, 2); // BTYPE=01 (fixed)
        pack.msb(0x91, 8); // 'a'
        pack.msb(0x01, 7); // length 3
        pack.msb(dist_code, 5);
        pack.msb(0x00, 7); // EOB
        pack.finish()
    }

    #[test]
    fn fixed_stream_distance_too_far_back_is_refused() {
        let bytes = hand_fixed_stream(1); // distance 2 > 1 byte written
        assert_eq!(bytes, [0x4b, 0x04, 0x42, 0x00]);
        for cap in [FAST_BITS, 0] {
            let mut out = Vec::new();
            assert!(inflate_raw_into(&bytes, &mut out, 0, 64, cap)
                .unwrap_err()
                .contains("distance too far back"));
        }
    }

    #[test]
    fn fixed_stream_overlapping_copy_distance_one_decodes_on_both_paths() {
        let bytes = hand_fixed_stream(0); // 'a' + copy(len=3, dist=1) -> "aaaa"
        assert_eq!(bytes, [0x4b, 0x04, 0x02, 0x00]);
        for cap in [FAST_BITS, 0] {
            let mut out = Vec::new();
            let used = inflate_raw_into(&bytes, &mut out, 0, 64, cap).unwrap();
            assert_eq!(used, bytes.len());
            assert_eq!(out, b"aaaa", "cap={cap}");
            assert!(inflate_raw_into(&bytes, &mut Vec::new(), 0, 3, cap).is_err());
        }
    }

    #[test]
    fn truncations_and_bit_flips_never_panic() {
        let (_, plain, z) = zlib_vectors().remove(6);
        let gz = gzip_store(&plain[..1_024]);
        for cut in 0..z.len() {
            let _ = unzlib_with(&z[..cut], 1 << 16, FAST_BITS);
            let _ = unzlib_with(&z[..cut], 1 << 16, 0);
        }
        for cut in 0..gz.len() {
            let _ = gunzip(&gz[..cut], 1 << 16);
        }
        let mut seed = 0x9e37_79b9u32;
        for i in 0..400u32 {
            let mut m = z.clone();
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let idx = (seed as usize) % m.len();
            m[idx] ^= 1u8 << (i % 8);
            let _ = unzlib_with(&m, 65_536, FAST_BITS);
            let _ = inflate_raw(&m[2..], 65_536);
        }
    }

    #[cfg(feature = "flate2-backend")]
    #[test]
    fn differential_against_flate2_across_levels_and_payloads() {
        use std::io::{Read as _, Write};
        let mut rng = 0x1234_5678u32;
        let mut rand_bytes = Vec::new();
        for _ in 0..70_000 {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rand_bytes.push(rng as u8);
        }
        let mut mixed = Vec::new();
        for i in 0..2_000usize {
            if i.is_multiple_of(3) {
                mixed.extend_from_slice(&rand_bytes[i * 17..i * 17 + 64]);
            } else {
                mixed.extend_from_slice(&[b'x'; 258]);
                mixed.push((i & 0xff) as u8);
            }
        }
        let payloads = [
            Vec::new(),
            b"a".to_vec(),
            vec![0u8; 100_000],
            b"litematica blocks palette long array ".repeat(2_000),
            rand_bytes,
            mixed,
            fill_dist_32768(),
        ];
        for (pi, plain) in payloads.iter().enumerate() {
            for level in [0, 1, 6, 9] {
                let c = flate2::Compression::new(level);
                let mut ze = flate2::write::ZlibEncoder::new(Vec::new(), c);
                ze.write_all(plain).unwrap();
                let zb = ze.finish().unwrap();
                let mut fl = Vec::new();
                flate2::read::ZlibDecoder::new(&zb[..]).read_to_end(&mut fl).unwrap();
                assert_eq!(&fl, plain, "reference sanity {pi}/{level}");
                for cap in [FAST_BITS, 0] {
                    assert_eq!(
                        &unzlib_with(&zb, 1 << 20, cap).unwrap(),
                        plain,
                        "zlib {pi}/{level} cap={cap}"
                    );
                }
                let mut ge = flate2::write::GzEncoder::new(Vec::new(), c);
                ge.write_all(plain).unwrap();
                let gb = ge.finish().unwrap();
                assert_eq!(&gunzip(&gb, 1 << 20).unwrap(), plain, "gzip {pi}/{level}");
                let mut de = flate2::write::DeflateEncoder::new(Vec::new(), c);
                de.write_all(plain).unwrap();
                let db = de.finish().unwrap();
                assert_eq!(&inflate_raw(&db, 1 << 20).unwrap().0, plain, "raw {pi}/{level}");
                let mut ref_gz = Vec::new();
                flate2::read::GzDecoder::new(&gzip_store(plain)[..])
                    .read_to_end(&mut ref_gz)
                    .unwrap();
                assert_eq!(&ref_gz, plain);
            }
        }
    }
}
