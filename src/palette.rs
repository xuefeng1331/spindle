//! The colourways and their colours, from the spec's table.
use iced::Color;
use serde::{Deserialize, Serialize};

/// The colours of one colourway. Gradients run top-left to bottom-right (160°).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub body: [Color; 3],
    pub wheel: [Color; 2],
    pub hub: [Color; 2],
    /// Wheel symbols and strobe dots.
    pub ink: Color,
    /// Progress bar, list selection, printed labels.
    pub accent: Color,
    pub label: Color,
    pub label_ink: Color,
}

/// The screen is the same light LCD on every colourway.
pub const SCREEN_BEZEL: Color = hex(0x181B20);
pub const SCREEN_TOP: Color = hex(0xE8ECEF);
pub const SCREEN_BOTTOM: Color = hex(0xD6DCE1);
pub const SCREEN_TEXT: Color = hex(0x18202C);

const fn hex(rgb: u32) -> Color {
    Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Colourway {
    #[default]
    QuartzWhite,
    SteelBlue,
    TitaniumBlack,
    CrimsonRed,
    JadeGreen,
    ChampagneGold,
    LotusPink,
    SaffronOrange,
}

impl Colourway {
    pub const ALL: [Colourway; 8] = [
        Colourway::QuartzWhite,
        Colourway::SteelBlue,
        Colourway::TitaniumBlack,
        Colourway::CrimsonRed,
        Colourway::JadeGreen,
        Colourway::ChampagneGold,
        Colourway::LotusPink,
        Colourway::SaffronOrange,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Colourway::QuartzWhite => "Quartz White",
            Colourway::SteelBlue => "Steel Blue",
            Colourway::TitaniumBlack => "Titanium Black",
            Colourway::CrimsonRed => "Crimson Red",
            Colourway::JadeGreen => "Jade Green",
            Colourway::ChampagneGold => "Champagne Gold",
            Colourway::LotusPink => "Lotus Pink",
            Colourway::SaffronOrange => "Saffron Orange",
        }
    }

    pub fn palette(self) -> Palette {
        use Colourway::*;
        let (body, wheel, hub, ink, accent) = match self {
            QuartzWhite => ([0xF8F8F5, 0xECECE8, 0xDCDCD7], [0xE6E6E2, 0xD2D2CD], [0xFBFBF9, 0xE4E4E0], 0x3A3D44, 0x2C2F35),
            SteelBlue => ([0xA3AEBC, 0x8592A3, 0x727F90], [0x7C899A, 0x66727F], [0xAEB8C5, 0x8C98A8], 0xEEF2F6, 0x2E5B88),
            TitaniumBlack => ([0x4C4E53, 0x36383C, 0x27282B], [0x25262A, 0x1A1B1E], [0x5A5C61, 0x3D3F43], 0xC9CCD1, 0x3A3D44),
            CrimsonRed => ([0xBD3443, 0x9C1F2F, 0x7C1523], [0x86202D, 0x691621], [0xC84958, 0x992431], 0xFCE4E7, 0xA01E2F),
            JadeGreen => ([0x56A28D, 0x358270, 0x256655], [0x2D7060, 0x205545], [0x62AD98, 0x3A8572], 0xE2F4EE, 0x2A7462),
            ChampagneGold => ([0xDDCAA6, 0xC7AF87, 0xB0966E], [0xB49B74, 0x98805C], [0xE6D5B6, 0xC4AC85], 0xFFF8EA, 0x8A6C3E),
            LotusPink => ([0xEFB8C6, 0xDC97AB, 0xC77C93], [0xCA869B, 0xB26B81], [0xF4C8D3, 0xDA9CAF], 0xFFF2F6, 0xB0526E),
            SaffronOrange => ([0xF19A4F, 0xDE7731, 0xC35E22], [0xCB692B, 0xAA5320], [0xF6A866, 0xDB7A38], 0xFFF1E3, 0xB5521A),
        };
        // printed labels take the accent with white type, except on Quartz White
        let (label, label_ink) = if self == QuartzWhite { (0xF4F3EF, 0x1A1C20) } else { (accent, 0xFFFFFF) };
        Palette {
            body: body.map(hex),
            wheel: wheel.map(hex),
            hub: hub.map(hex),
            ink: hex(ink),
            accent: hex(accent),
            label: hex(label),
            label_ink: hex(label_ink),
        }
    }

    /// Light bodies take dark brush lines; the others take light ones.
    pub fn is_light(self) -> bool {
        self == Colourway::QuartzWhite
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(c: Color) -> String {
        let [r, g, b, _] = c.into_rgba8();
        format!("#{r:02X}{g:02X}{b:02X}")
    }

    #[test]
    fn eight_colourways() {
        assert_eq!(Colourway::ALL.len(), 8);
        let accents: std::collections::HashSet<String> = Colourway::ALL.iter().map(|c| hex(c.palette().accent)).collect();
        assert_eq!(accents.len(), 8);
    }

    #[test]
    fn quartz_label_is_white_with_black_ink() {
        let p = Colourway::QuartzWhite.palette();
        assert_eq!((hex(p.label), hex(p.label_ink)), ("#F4F3EF".into(), "#1A1C20".into()));
    }

    #[test]
    fn crimson_label_is_accent_with_white_ink() {
        let p = Colourway::CrimsonRed.palette();
        assert_eq!((hex(p.label), hex(p.label_ink)), ("#A01E2F".into(), "#FFFFFF".into()));
    }

    #[test]
    fn steel_blue_hexes_match_spec() {
        let p = Colourway::SteelBlue.palette();
        let all: Vec<String> = p.body.iter().chain(&p.wheel).chain(&p.hub).chain([&p.ink, &p.accent]).map(|c| hex(*c)).collect();
        assert_eq!(all, ["#A3AEBC", "#8592A3", "#727F90", "#7C899A", "#66727F", "#AEB8C5", "#8C98A8", "#EEF2F6", "#2E5B88"]);
        assert_eq!((hex(p.label), hex(p.label_ink)), ("#2E5B88".into(), "#FFFFFF".into()));
    }
}
