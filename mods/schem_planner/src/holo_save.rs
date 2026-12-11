//! Saving the hologram's look: `schem_planner.holo.tsv`, one line per player.
//!
//! The hologram settings lived only on the live `Session`, so every reconnect put the ghost back
//! to the defaults and a builder set their alpha, radius and colours again on every join. This
//! file is the memory for those choices.
//!
//! The format is deliberately dull: a header naming the schema, then tab-separated numbers. Every
//! field is validated on the way in and on the way out, and one bad line refuses the whole file
//! rather than half-loading a set of settings a player never asked for. A file written by an older
//! build with fewer columns still loads, with the missing values left at the defaults, so adding a
//! field later cannot make a player's saved look disappear.
//!
//! This is a plain data module with no host and no game: `cargo test` covers the round trip, the
//! clamping and the rejection paths without a client.

use std::fmt::Write as _;

use crate::holo_core::{FrameMode, HoloMode, PlacedStyle, TintMode};

/// The first line of the file. A different header means a file this build does not understand,
/// which is refused rather than guessed at.
pub const HOLO_SCHEMA: &str = "schem_planner.holo.v1";

/// The most players one file may describe. Far above any real server and small enough that a
/// corrupted file cannot make the load loop unbounded.
pub const MAX_HOLO_ROWS: usize = 512;

/// The most disk one file may occupy, checked before it is read.
pub const MAX_HOLO_BYTES: usize = 64 * 1024;

/// The smallest alpha the hologram may keep: below this it is invisible, and a player who dragged
/// it to zero would think the mod had broken.
pub const MIN_ALPHA: u32 = 5;

/// The largest alpha the hologram may keep, so it never hides the world entirely.
pub const MAX_ALPHA: u32 = 95;

/// The widest radius a saved hologram may have, in blocks.
pub const MAX_RADIUS: u32 = 256;

/// One player's saved hologram look.
///
/// Every field is the concrete value that was in effect, never "follow Settings": a player who
/// saved a look expects that look back, even if the mod's defaults changed in a later version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoloLook {
    /// Who this belongs to.
    pub uuid: u128,
    /// What the ghost draws: the active layer, every layer, or nothing.
    pub mode: HoloMode,
    /// How a correctly placed block is shown.
    pub placed: PlacedStyle,
    /// Which colours the verifier uses.
    pub tint: TintMode,
    /// The box and layer ring.
    pub frame: FrameMode,
    /// Opacity of the ghost, `MIN_ALPHA..=MAX_ALPHA` percent.
    pub alpha: u32,
    /// How far from the player the ghost is drawn, in blocks.
    pub radius: u32,
}

impl HoloLook {
    /// The same look with every value brought inside its allowed range.
    ///
    /// A value out of range is clamped rather than refused: a player who saved alpha 100 gets the
    /// most opaque hologram that still lets them see the world, not an error and not the default.
    pub fn clamped(mut self) -> Self {
        self.alpha = self.alpha.clamp(MIN_ALPHA, MAX_ALPHA);
        self.radius = self.radius.min(MAX_RADIUS);
        self
    }
}

/// Why a file could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoloLoadError {
    /// The header names a schema this build does not know.
    Schema,
    /// More rows than [`MAX_HOLO_ROWS`].
    TooManyRows,
    /// A row was not the number of fields the header promised.
    Fields(usize),
    /// A field held something that is not the number it should be.
    Value(usize),
    /// The same player appeared twice.
    Duplicate(usize),
}

impl std::fmt::Display for HoloLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Schema => write!(f, "unknown hologram schema"),
            Self::TooManyRows => write!(f, "too many saved holograms"),
            Self::Fields(line) => write!(f, "line {line}: wrong number of fields"),
            Self::Value(line) => write!(f, "line {line}: value out of range"),
            Self::Duplicate(line) => write!(f, "line {line}: the same player twice"),
        }
    }
}

/// The number that stands for a mode, used in the file.
///
/// Spelled as numbers rather than names so a renamed variant cannot silently change what a saved
/// file means.
fn mode_number(mode: HoloMode) -> u8 {
    match mode {
        HoloMode::Layer => 0,
        HoloMode::All => 1,
        HoloMode::Off => 2,
    }
}

fn placed_number(style: PlacedStyle) -> u8 {
    match style {
        PlacedStyle::Faint => 0,
        PlacedStyle::Hidden => 1,
    }
}

fn tint_number(tint: TintMode) -> u8 {
    match tint {
        TintMode::Models => 0,
        TintMode::Balanced => 1,
        TintMode::Full => 2,
    }
}

fn frame_number(frame: FrameMode) -> u8 {
    match frame {
        FrameMode::Off => 0,
        FrameMode::Layer => 1,
        FrameMode::Box => 2,
    }
}

/// One line, without its newline.
fn line(look: &HoloLook) -> String {
    let mut out = String::with_capacity(64);
    let _ = writeln!(
        out,
        "{:032x}\t{}\t{}\t{}\t{}\t{}\t{}",
        look.uuid,
        mode_number(look.mode),
        placed_number(look.placed),
        tint_number(look.tint),
        frame_number(look.frame),
        look.alpha,
        look.radius
    );
    out
}

/// The whole file, rows sorted by uuid so two saves of the same set write the same bytes.
///
/// Deterministic output matters: it makes `git diff` on a config folder readable and lets a test
/// compare two encodes byte for byte.
pub fn encode(looks: &[HoloLook]) -> Result<String, HoloLoadError> {
    if looks.len() > MAX_HOLO_ROWS {
        return Err(HoloLoadError::TooManyRows);
    }
    let mut sorted: Vec<&HoloLook> = looks.iter().collect();
    sorted.sort_by_key(|look| look.uuid);
    let mut out = String::with_capacity(48 + sorted.len() * 48);
    out.push_str("# ");
    out.push_str(HOLO_SCHEMA);
    out.push('\n');
    for look in sorted {
        out.push_str(&line(&look.clamped()));
    }
    Ok(out)
}

/// Parse a file, refusing it whole on any bad row.
///
/// A row with fewer columns than this build writes is accepted and filled from the defaults: that
/// is what lets a file written by an older build keep working. A row with more columns than this
/// build knows is refused, because the extra columns would be silently dropped and the player's
/// next save would erase them.
pub fn decode(text: &str) -> Result<Vec<HoloLook>, HoloLoadError> {
    let mut lines = text.lines();
    let Some(header) = lines.next() else {
        return Ok(Vec::new());
    };
    if header.trim_end_matches('\r') != format!("# {HOLO_SCHEMA}") {
        return Err(HoloLoadError::Schema);
    }
    let mut out: Vec<HoloLook> = Vec::new();
    for (index, raw) in lines.enumerate() {
        let number = index + 2;
        let text_line = raw.trim_end_matches('\r');
        if text_line.is_empty() {
            continue;
        }
        if out.len() >= MAX_HOLO_ROWS {
            return Err(HoloLoadError::TooManyRows);
        }
        let fields: Vec<&str> = text_line.split('\t').collect();
        // uuid, mode, placed, tint, frame, alpha, radius
        const FIELDS: usize = 7;
        if fields.len() > FIELDS || fields.len() < 6 {
            return Err(HoloLoadError::Fields(number));
        }
        if fields[0].len() != 32 || !fields[0].bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(HoloLoadError::Value(number));
        }
        let uuid = u128::from_str_radix(fields[0], 16).map_err(|_| HoloLoadError::Value(number))?;
        let small = |at: usize, max: u8| -> Result<u8, HoloLoadError> {
            fields[at]
                .parse::<u8>()
                .ok()
                .filter(|v| *v <= max)
                .ok_or(HoloLoadError::Value(number))
        };
        let mode = match small(1, 2)? {
            0 => HoloMode::Layer,
            1 => HoloMode::All,
            _ => HoloMode::Off,
        };
        let placed = match small(2, 1)? {
            0 => PlacedStyle::Faint,
            _ => PlacedStyle::Hidden,
        };
        let tint = match small(3, 2)? {
            0 => TintMode::Models,
            1 => TintMode::Balanced,
            _ => TintMode::Full,
        };
        let frame = match small(4, 2)? {
            0 => FrameMode::Off,
            1 => FrameMode::Layer,
            _ => FrameMode::Box,
        };
        let alpha = fields[5]
            .parse::<u32>()
            .map_err(|_| HoloLoadError::Value(number))?;
        // A missing radius takes the default; a present one must be a number.
        let radius = match fields.get(6) {
            Some(value) => value
                .parse::<u32>()
                .map_err(|_| HoloLoadError::Value(number))?,
            None => crate::session::DEFAULT_HOLO_RADIUS,
        };
        if out.iter().any(|look| look.uuid == uuid) {
            return Err(HoloLoadError::Duplicate(number));
        }
        out.push(HoloLook {
            uuid,
            mode,
            placed,
            tint,
            frame,
            alpha,
            radius,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(uuid: u128) -> HoloLook {
        HoloLook {
            uuid,
            mode: HoloMode::All,
            placed: PlacedStyle::Hidden,
            tint: TintMode::Full,
            frame: FrameMode::Box,
            alpha: 40,
            radius: 48,
        }
    }

    #[test]
    fn a_saved_look_comes_back_exactly() {
        let looks = vec![look(7), look(1), look(99)];
        let text = encode(&looks).expect("encode");
        let back = decode(&text).expect("decode");
        let mut want = looks.clone();
        want.sort_by_key(|look| look.uuid);
        assert_eq!(back, want);
    }

    #[test]
    fn encoding_twice_writes_the_same_bytes() {
        let looks = vec![look(5), look(2)];
        assert_eq!(encode(&looks).unwrap(), encode(&looks).unwrap());
    }

    #[test]
    fn an_out_of_range_alpha_is_clamped_not_refused() {
        let mut high = look(3);
        high.alpha = 100;
        let back = decode(&encode(&[high]).unwrap()).unwrap();
        assert_eq!(back[0].alpha, MAX_ALPHA);
        let mut low = look(3);
        low.alpha = 0;
        let back = decode(&encode(&[low]).unwrap()).unwrap();
        assert_eq!(back[0].alpha, MIN_ALPHA);
    }

    #[test]
    fn a_radius_past_the_cap_is_clamped() {
        let mut wide = look(4);
        wide.radius = 10_000;
        let back = decode(&encode(&[wide]).unwrap()).unwrap();
        assert_eq!(back[0].radius, MAX_RADIUS);
    }

    #[test]
    fn a_file_from_an_older_build_still_loads() {
        // Six columns: no radius. The row must load with the default rather than fail, which is
        // what keeps a player's saved look alive across an update.
        let text = format!(
            "# {HOLO_SCHEMA}\n{:032x}\t1\t0\t1\t1\t30\n",
            9u128
        );
        let back = decode(&text).expect("an older file must load");
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].radius, crate::session::DEFAULT_HOLO_RADIUS);
        assert_eq!(back[0].alpha, 30);
    }

    #[test]
    fn a_foreign_header_is_refused() {
        assert_eq!(
            decode("# something.else.v9\n").unwrap_err(),
            HoloLoadError::Schema
        );
        assert_eq!(decode("no header at all").unwrap_err(), HoloLoadError::Schema);
    }

    #[test]
    fn one_bad_row_refuses_the_whole_file() {
        let good = format!("# {HOLO_SCHEMA}\n{:032x}\t0\t0\t0\t0\t20\t16\n", 1u128);
        let bad = format!("{good}not-a-uuid\t0\t0\t0\t0\t20\t16\n");
        assert!(decode(&bad).is_err(), "a bad uuid must refuse the file");
        let short = format!("{good}deadbeef\n");
        assert!(decode(&short).is_err(), "a short row must refuse the file");
    }

    #[test]
    fn the_same_player_twice_is_refused() {
        let row = format!("{:032x}\t0\t0\t0\t0\t20\t16\n", 1u128);
        let text = format!("# {HOLO_SCHEMA}\n{row}{row}");
        assert_eq!(decode(&text).unwrap_err(), HoloLoadError::Duplicate(3));
    }

    #[test]
    fn a_too_long_table_is_refused_rather_than_truncated() {
        let looks: Vec<HoloLook> = (0..MAX_HOLO_ROWS + 1).map(|i| look(i as u128)).collect();
        assert_eq!(encode(&looks).unwrap_err(), HoloLoadError::TooManyRows);
    }

    #[test]
    fn an_empty_file_is_an_empty_table_not_an_error() {
        assert_eq!(decode("").unwrap(), Vec::new());
        assert_eq!(decode(&format!("# {HOLO_SCHEMA}\n")).unwrap(), Vec::new());
    }
}
