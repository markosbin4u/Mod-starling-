pub struct Setting {
    pub id: &'static str,
    pub label: &'static str,
    pub tooltip: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

pub const SETTINGS: [Setting; 5] = [
    Setting { id: "max_structure_size", label: "colossus.settings.size", tooltip: "colossus.settings.size.tooltip", min: 48.0, max: 512.0, default: 128.0 },
    Setting { id: "render_distance", label: "colossus.settings.render", tooltip: "colossus.settings.render.tooltip", min: 96.0, max: 512.0, default: 256.0 },
    // Zero is the persisted sentinel for following max_structure_size dynamically.
    Setting { id: "corner_search_radius", label: "colossus.settings.corner", tooltip: "colossus.settings.corner.tooltip", min: 0.0, max: 512.0, default: 0.0 },
    Setting { id: "big_save_warning", label: "colossus.settings.warn", tooltip: "colossus.settings.warn.tooltip", min: 1.0, max: 16_000_000.0, default: 4_000_000.0 },
    Setting { id: "hard_volume_cap", label: "colossus.settings.cap", tooltip: "colossus.settings.cap.tooltip", min: 1.0, max: 16_000_000.0, default: 16_000_000.0 },
];

// Kept pure and compiled by unit tests until the host exposes an operation gate.
#[cfg(test)]
pub(crate) mod policy {
    use super::{SETTINGS, Setting};

    fn value(setting: &Setting, raw: f64) -> u64 {
        let valid = if raw.is_finite() { raw } else { setting.default };
        valid.round().clamp(setting.min, setting.max) as u64
    }

    pub(super) struct Limits {
        pub size: i32,
        pub distance: u64,
        pub radius: i32,
        pub warning: u64,
        pub cap: u64,
    }

    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum Decision {
        Invalid,
        Allow(u64),
        Warn(u64),
        Refuse(u64),
    }

    impl Limits {
        pub fn read(raw: [f64; 5]) -> Self {
            let [size, distance, radius, warning, cap] = std::array::from_fn(|i| value(&SETTINGS[i], raw[i]));
            Self { size: size as i32, distance, radius: if radius == 0 { size } else { radius } as i32, warning: warning.min(cap), cap }
        }

        pub fn geometry(&self, size: [i32; 3], offset: [i32; 3]) -> ([i32; 3], [i32; 3]) {
            (size.map(|axis| axis.clamp(0, self.size)), offset.map(|axis| axis.clamp(-self.size, self.size)))
        }

        pub fn assess(&self, size: [i32; 3]) -> Decision {
            if size.iter().any(|&axis| axis <= 0 || axis > self.size) {
                return Decision::Invalid;
            }
            let volume = size.into_iter().map(|axis| axis as u64).product();
            if volume > self.cap { Decision::Refuse(volume) }
            else if volume > self.warning { Decision::Warn(volume) }
            else { Decision::Allow(volume) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::policy::{Decision, Limits};

    #[test]
    fn defaults_and_invalid_numbers() {
        let l = Limits::read([f64::NAN; 5]);
        assert_eq!((l.size, l.radius, l.distance, l.warning, l.cap), (128, 128, 256, 4_000_000, 16_000_000));
        assert_eq!(l.assess([48; 3]), Decision::Allow(110_592));
    }

    #[test]
    fn signed_offsets_and_thresholds() {
        let l = Limits::read([999.0, 0.0, 80.0, 4_000_000.0, 16_000_000.0]);
        assert_eq!(l.geometry([-1, 48, 999], [i32::MIN, 0, i32::MAX]), ([0, 48, 512], [-512, 0, 512]));
        assert_eq!((l.radius, l.distance), (80, 96));
        assert_eq!(l.assess([200, 200, 100]), Decision::Allow(4_000_000));
        assert_eq!(l.assess([400, 400, 100]), Decision::Warn(16_000_000));
        assert_eq!(l.assess([512; 3]), Decision::Refuse(134_217_728));
        assert_eq!(l.assess([i32::MAX; 3]), Decision::Invalid);
        assert_eq!(Limits::read([48.0, 96.0, 0.0, 1000.0, 10.0]).assess([3; 3]), Decision::Refuse(27));
    }
}
