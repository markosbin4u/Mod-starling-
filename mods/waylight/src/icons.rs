//! One palette, one index order, one source of pixel geometry.

pub const COUNT: usize = 12;
pub const SPRITES: [&str; COUNT] = [
    "waylight:icon_pin",
    "waylight:icon_home",
    "waylight:icon_flag",
    "waylight:icon_gem",
    "waylight:icon_loot",
    "waylight:icon_skull",
    "waylight:icon_cross",
    "waylight:icon_mine",
    "waylight:icon_portal",
    "waylight:icon_bed",
    "waylight:icon_sword",
    "waylight:icon_tree",
];
pub const LABELS: [(&str, &str); COUNT] = [
    ("symbol_diamond", "Pin"),
    ("symbol_home", "Home"),
    ("symbol_flag", "Flag"),
    ("symbol_gem", "Gem"),
    ("symbol_chest", "Loot"),
    ("symbol_skull", "Skull"),
    ("symbol_cross", "Cross"),
    ("symbol_mine", "Mine"),
    ("symbol_portal", "Portal"),
    ("symbol_bed", "Bed"),
    ("symbol_sword", "Battle"),
    ("symbol_tree", "Forest"),
];
pub const PIXELS: [[&str; 16]; COUNT] = [
    [ // pin
        "................",
        ".....OOOOOO.....",
        "...OOOHHHHOOO...",
        "...OHHWWWWHSOO..",
        "..OOHWWWWWWSSOO.",
        "..OHWWOOOOWWSSO.",
        "..OHWWO..OWWSSO.",
        "..OHWWOOOOWWSSO.",
        "..OOWWWWWWWSSOO.",
        "...OSWWWWWWSSO..",
        "...OOSWWWWSSOO..",
        "....OOWWWSSOO...",
        ".....OOSSOOO....",
        "......OSOO......",
        "......OOO.......",
        "................",
    ],
    [ // home
        "................",
        "......OOOO......",
        ".....OOHHOO.....",
        "....OOHHHHOO....",
        "...OOHHWWSSOO...",
        "..OOHHWWWWSSOO..",
        ".OOHWWWWWWWSSOO.",
        ".OHWSSSSSSSSSSO.",
        ".OOWWWWWWWWWOOO.",
        "..OWHHWWWSSWO...",
        "..OWWWWOOWSWO...",
        "..OWWWWOOWSWO...",
        "..OSSSSOOSSSO...",
        "..OOOOOOOOOOO...",
        "................",
        "................",
    ],
    [ // flag
        "................",
        "...OOOO.........",
        "...OHHOOOOOOOO..",
        "...OHHHHHHHHHO..",
        "...OHWWHHWWSSO..",
        "...OHWWWWWWSSO..",
        "...OHWWWWSSSOO..",
        "...OHWWSSOOOO...",
        "...OHSSOOO......",
        "...OHWOO........",
        "...OHWO.........",
        "...OHWO.........",
        "...OHSO.........",
        "...OHSO.........",
        "...OOOO.........",
        "................",
    ],
    [ // gem
        "................",
        "................",
        "...OOOOOOOOOO...",
        "..OOHHHHHHHHOO..",
        ".OOHWWWHHHWSSOO.",
        ".OHWWWWWWWWWSSO.",
        ".OSSSSHHHWSSSSO.",
        ".OOWWHWWWWWSSOO.",
        "..OOWHWWWWSSOO..",
        "...OOHWWWSSOO...",
        "....OOWWSWOO....",
        ".....OOSSOO.....",
        "......OSOO......",
        "......OOO.......",
        "................",
        "................",
    ],
    [ // loot
        "................",
        "................",
        "..OOOOOOOOOOOO..",
        ".OOHHHHHHHHHHOO.",
        ".OHWWWWWWWWWWSO.",
        ".OHWWWWWWWWWWSO.",
        ".OSSSSWHWSSSSSO.",
        ".OWWWWWHWWWWWSO.",
        ".OSWWWWWWWWWWSO.",
        ".OSWWWWWWWWWWSO.",
        ".OSWWWWWWWWWWSO.",
        ".OSSSSSSSSSSSSO.",
        ".OOOOOOOOOOOOOO.",
        "................",
        "................",
        "................",
    ],
    [ // skull
        "................",
        "................",
        "....OOOOOOOO....",
        "...OOHHHHHHOOO..",
        "..OOHWWWWWWHSOO.",
        "..OHWWWWWWWWWSO.",
        "..OHWWWWWWWWWSO.",
        "..OHWOOWWOOWWSO.",
        "..OHWOOWWOOWWSO.",
        "..OOWWWOOWWWWOO.",
        "...OOWWSSWWOOO..",
        "....OWWSWWWO....",
        "....OSSSSSSO....",
        "....OOOOOOOO....",
        "................",
        "................",
    ],
    [ // cross
        "................",
        ".OOOO......OOOO.",
        ".OHHOO....OOHHO.",
        ".OHHWOO..OOWHSO.",
        ".OOWWWOOOOWWSSO.",
        "..OOWWWOOWWSSOO.",
        "...OOWWWWWSSOO..",
        "....OOWWWSWOO...",
        "....OOWHWWWOO...",
        "...OOWHWSWWWOO..",
        "..OOWHWSSOWWWO..",
        ".OOWHWSSOOWWWOO.",
        ".OHHWSSOOOOWWSO.",
        ".OHSSOOO..OOSSO.",
        ".OOOOO.....OOOO.",
        "................",
    ],
    [ // mine
        "................",
        "...OOOOOOOOO....",
        "..OOHHHHHHHOOO..",
        ".OOHWWWWWWWSSOO.",
        ".OHHHWWWWWWWWSO.",
        ".OOOSSSSWWWWSSO.",
        "...OOOOOWWSSSOO.",
        ".....OOWWOOSSO..",
        "....OOWWOOOOSO..",
        "...OOWWOO..OOO..",
        "..OOWWOO........",
        ".OOWWOO.........",
        ".OHSOO..........",
        ".OSSO...........",
        ".OOOO...........",
        "................",
    ],
    [ // portal
        "................",
        "....OOOOOOOO....",
        "...OOHHHHHHOO...",
        "..OOHWWWWWWSOO..",
        "..OHWWSSSWWWSO..",
        "..OHWOOOOOWWSO..",
        "..OHWOHHHOWWSO..",
        "..OHWOHOWOWWSO..",
        "..OHWOWWSOWWSO..",
        "..OHWOOSSOWWSO..",
        "..OHWOOOOOWWSO..",
        "..OHWWWWWWWSSO..",
        "..OOSSSSSSSSOO..",
        "...OOOOOOOOOO...",
        "................",
        "................",
    ],
    [ // bed
        "................",
        "................",
        "................",
        ".OOOOOOO........",
        ".OHHHHHO........",
        ".OHWWWSOOOOOOOO.",
        ".OHWWWSHHHHHHHO.",
        ".OHWWWWWWWWWWSO.",
        ".OHWWWWWWWWWWSO.",
        ".OSSSSSSSSSSSSO.",
        ".OWWOOOOOOOOWSO.",
        ".OWSO......OSSO.",
        ".OOOO......OOOO.",
        "................",
        "................",
        "................",
    ],
    [ // sword
        "................",
        ".........OOOOOO.",
        ".........OHHHHO.",
        "........OOHWWSO.",
        ".......OOHWWSSO.",
        "...OOOOOHWWSSOO.",
        "...OHOOHWWSSOO..",
        "...OHWHWWSSOO...",
        "...OOHWWSSOO....",
        "....OOWWSOO.....",
        "...OOWHWWOO.....",
        "..OOWHSOSSO.....",
        "..OWHSOOOSO.....",
        "..OSSOO.OOO.....",
        "..OOOO..........",
        "................",
    ],
    [ // tree
        "................",
        "......OOOO......",
        ".....OOHHOO.....",
        "....OOHHHWOO....",
        "....OHHHWSSO....",
        "...OOOHWWSOOO...",
        "..OOHHWWWWSSOO..",
        "..OHHWWWWWWSSO..",
        "..OOOWWWWWSOOO..",
        ".OOHHWWWWWWSSOO.",
        ".OHWWWWWWWWSSSO.",
        ".OOOOOWWWWOOOOO.",
        ".....OWWSSO.....",
        ".....OWSSSO.....",
        ".....OOOOOO.....",
        "................",
    ],
];

pub fn glyph(index: usize) -> char { char::from_u32(0xe000 + index as u32).unwrap_or('◆') }

pub fn rgba(pixel: u8) -> [u8; 4] {
    match pixel {
        b'O' => [16,20,28,255], b'H' => [255,255,255,255],
        b'W' => [214,220,228,255], b'S' => [150,160,175,255], _ => [0,0,0,0],
    }
}

#[derive(Clone, Copy)]
pub struct Tile { pub x: u8, pub y: u8, pub w: u8, pub h: u8, pub rgb: [u8; 4] }

/// Merge equal pixels into disjoint rectangles, used for translucent world stamps.
pub fn tiles(index: usize) -> Vec<Tile> {
    let mut grid: [[u8; 16]; 16] = std::array::from_fn(|y| std::array::from_fn(|x| PIXELS[index][y].as_bytes()[x]));
    let mut out = Vec::new();
    for y in 0..16 { for x in 0..16 {
        let c = grid[y][x];
        if c == b'.' { continue; }
        let w = grid[y][x..].iter().take_while(|&&p| p == c).count();
        let h = grid[y..].iter().take_while(|row| row[x..x+w].iter().all(|&p| p == c)).count();
        for row in &mut grid[y..y+h] { row[x..x+w].fill(b'.'); }
        out.push(Tile { x:x as u8, y:y as u8, w:w as u8, h:h as u8, rgb:rgba(c) });
    }}
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backing_and_glyphs_match_asset_pixels() {
        let crc = [0x143d594f, 0xeb9fd864, 0xf142954c, 0x79901ac, 0x586b3676, 0x172043e5, 0x93f97414, 0x4f898e1e, 0x11b77ed2, 0x8f0e4c41, 0xe85e10d6, 0x66cf2f10];
        for (i, rows) in PIXELS.iter().enumerate() {
            let mut hash = !0u32;
            let mut reconstructed = [[[0u8; 4];16];16];
            for t in tiles(i) {
                for row in &mut reconstructed[t.y as usize..(t.y+t.h) as usize] {
                    for p in &mut row[t.x as usize..(t.x+t.w) as usize] { assert_eq!(*p,[0;4]); *p = t.rgb; }
                }
            }
            for (y,row) in rows.iter().enumerate() {
                assert_eq!(row.len(), 16);
                let mut bytes = vec![0];
                for (x,c) in row.bytes().enumerate() {
                    assert!(b".OHWS".contains(&c));
                    if b"HWS".contains(&c) {
                        assert!((1..15).contains(&x) && (1..15).contains(&y));
                        for (xx,yy) in [(x-1,y),(x+1,y),(x,y-1),(x,y+1)] { assert_ne!(rows[yy].as_bytes()[xx],b'.'); }
                    }
                    assert_eq!(reconstructed[y][x],rgba(c));
                    bytes.extend(rgba(c));
                }
                for b in bytes { hash ^= u32::from(b); for _ in 0..8 { hash = (hash >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(hash & 1)); } }
            }
            assert_eq!(!hash,crc[i]);
        }
    }
}
