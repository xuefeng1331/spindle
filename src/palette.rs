//! The colourways. Task 15 adds their colours.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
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
}
