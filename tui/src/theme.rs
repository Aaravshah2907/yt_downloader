use ratatui::style::Color;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeId {
    Active,
    Sylphrena,
    Cosmere,
    Ansi16,
    TokyoNight,
    TokyoNightStorm,
    CatppuccinMocha,
    CatppuccinLatte,
    SolarizedDark,
    SolarizedLight,
    GruvboxDark,
    GruvboxLight,
    Nord,
    Dracula,
    RosePine,
    Kanagawa,
    Everforest,
    OneDark,
    MonokaiPro,
    AyuMirage,
    Mistborn,
}

impl ThemeId {
    pub const ALL: &'static [ThemeId] = &[
        ThemeId::Active,
        ThemeId::Sylphrena,
        ThemeId::Cosmere,
        ThemeId::Ansi16,
        ThemeId::TokyoNight,
        ThemeId::TokyoNightStorm,
        ThemeId::CatppuccinMocha,
        ThemeId::CatppuccinLatte,
        ThemeId::SolarizedDark,
        ThemeId::SolarizedLight,
        ThemeId::GruvboxDark,
        ThemeId::GruvboxLight,
        ThemeId::Nord,
        ThemeId::Dracula,
        ThemeId::RosePine,
        ThemeId::Kanagawa,
        ThemeId::Everforest,
        ThemeId::OneDark,
        ThemeId::MonokaiPro,
        ThemeId::AyuMirage,
        ThemeId::Mistborn,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Active => "Active (theme-format)",
            Self::Sylphrena => "Sylphrena & Kaladin",
            Self::Cosmere => "Cosmere (Stormlight/Scadrial)",
            Self::Ansi16 => "Standard 16-Color (ANSI)",
            Self::TokyoNight => "Tokyo Night",
            Self::TokyoNightStorm => "Tokyo Night Storm",
            Self::CatppuccinMocha => "Catppuccin Mocha",
            Self::CatppuccinLatte => "Catppuccin Latte",
            Self::SolarizedDark => "Solarized Dark",
            Self::SolarizedLight => "Solarized Light",
            Self::GruvboxDark => "Gruvbox Dark",
            Self::GruvboxLight => "Gruvbox Light",
            Self::Nord => "Nord",
            Self::Dracula => "Dracula",
            Self::RosePine => "Rose Pine",
            Self::Kanagawa => "Kanagawa",
            Self::Everforest => "Everforest",
            Self::OneDark => "One Dark",
            Self::MonokaiPro => "Monokai Pro",
            Self::AyuMirage => "Ayu Mirage",
            Self::Mistborn => "Mistborn (Scadrial)",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let key = name.trim().to_ascii_lowercase().replace('_', "-");
        Self::ALL.iter().copied().find(|id| {
            let slug = format!("{:?}", id).to_ascii_lowercase();
            let kebab = match id {
                Self::Active => "active",
                Self::Sylphrena => "sylphrena",
                Self::Cosmere => "cosmere",
                Self::Ansi16 => "ansi16",
                Self::TokyoNight => "tokyo-night",
                Self::TokyoNightStorm => "tokyo-night-storm",
                Self::CatppuccinMocha => "catppuccin-mocha",
                Self::CatppuccinLatte => "catppuccin-latte",
                Self::SolarizedDark => "solarized-dark",
                Self::SolarizedLight => "solarized-light",
                Self::GruvboxDark => "gruvbox-dark",
                Self::GruvboxLight => "gruvbox-light",
                Self::Nord => "nord",
                Self::Dracula => "dracula",
                Self::RosePine => "rose-pine",
                Self::Kanagawa => "kanagawa",
                Self::Everforest => "everforest",
                Self::OneDark => "one-dark",
                Self::MonokaiPro => "monokai-pro",
                Self::AyuMirage => "ayu-mirage",
                Self::Mistborn => "mistborn",
            };
            key == slug || key == kebab
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub id: ThemeId,
    pub bg_base: Color,
    pub bg_surface: Color,
    pub bg_highlight: Color,
    pub border: Color,
    pub border_focus: Color,
    pub text_primary: Color,
    pub text_muted: Color,
    pub accent: Color,
    pub secondary: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(r, g, b)
}

impl Theme {
    pub fn from_id(id: ThemeId) -> Self {
        match id {
            ThemeId::Active => Self::load_custom("active").unwrap_or_else(|| {
                let mut t = Self::from_id(ThemeId::Sylphrena);
                t.id = ThemeId::Active;
                t
            }),
            ThemeId::Sylphrena => Self {
                id,
                bg_base: rgb(0x08, 0x11, 0x1D),
                bg_surface: rgb(0x0E, 0x1B, 0x2B),
                bg_highlight: rgb(0x16, 0x28, 0x3E),
                border: rgb(0x2D, 0x4B, 0x6E),
                border_focus: rgb(0x33, 0xE6, 0xFF),
                text_primary: rgb(0xEC, 0xF6, 0xFF),
                text_muted: rgb(0x7E, 0x9B, 0xB8),
                accent: rgb(0x33, 0xE6, 0xFF),
                secondary: rgb(0x4F, 0x8C, 0xFF),
                success: rgb(0x34, 0xD3, 0x99),
                warning: rgb(0xFC, 0xD3, 0x4D),
                danger: rgb(0xF0, 0x64, 0x78),
            },
            ThemeId::Cosmere => Self {
                id,
                bg_base: rgb(0x04, 0x15, 0x27),
                bg_surface: rgb(0x09, 0x21, 0x38),
                bg_highlight: rgb(0x12, 0x30, 0x4D),
                border: rgb(0x2A, 0x58, 0x82),
                border_focus: rgb(0x38, 0xBD, 0xF8),
                text_primary: rgb(0xEA, 0xF4, 0xFA),
                text_muted: rgb(0x7A, 0x9C, 0xB5),
                accent: rgb(0x38, 0xBD, 0xF8),
                secondary: rgb(0xF5, 0xC5, 0x42),
                success: rgb(0x4A, 0xDE, 0x80),
                warning: rgb(0xFF, 0xD4, 0x3B),
                danger: rgb(0xF2, 0x79, 0x8F),
            },
            ThemeId::Ansi16 => Self {
                id,
                bg_base: Color::Reset,
                bg_surface: Color::Reset,
                bg_highlight: Color::DarkGray,
                border: Color::DarkGray,
                border_focus: Color::Cyan,
                text_primary: Color::Reset,
                text_muted: Color::Gray,
                accent: Color::Cyan,
                secondary: Color::Blue,
                success: Color::Green,
                warning: Color::Yellow,
                danger: Color::Red,
            },
            ThemeId::TokyoNight => Self {
                id,
                bg_base: rgb(0x1A, 0x1B, 0x26),
                bg_surface: rgb(0x24, 0x28, 0x3B),
                bg_highlight: rgb(0x29, 0x2E, 0x42),
                border: rgb(0x3B, 0x42, 0x61),
                border_focus: rgb(0x7A, 0xA2, 0xF7),
                text_primary: rgb(0xC0, 0xCA, 0xF5),
                text_muted: rgb(0x56, 0x5F, 0x89),
                accent: rgb(0x7A, 0xA2, 0xF7),
                secondary: rgb(0xBB, 0x9A, 0xF7),
                success: rgb(0x9E, 0xCE, 0x6A),
                warning: rgb(0xE0, 0xAF, 0x68),
                danger: rgb(0xF7, 0x76, 0x8E),
            },
            ThemeId::TokyoNightStorm => Self {
                id,
                bg_base: rgb(0x24, 0x28, 0x3B),
                bg_surface: rgb(0x1F, 0x23, 0x35),
                bg_highlight: rgb(0x29, 0x2E, 0x42),
                border: rgb(0x41, 0x48, 0x68),
                border_focus: rgb(0x7D, 0xCF, 0xFF),
                text_primary: rgb(0xC0, 0xCA, 0xF5),
                text_muted: rgb(0x73, 0x7A, 0xA2),
                accent: rgb(0x7D, 0xCF, 0xFF),
                secondary: rgb(0x7A, 0xA2, 0xF7),
                success: rgb(0x9E, 0xCE, 0x6A),
                warning: rgb(0xE0, 0xAF, 0x68),
                danger: rgb(0xF7, 0x76, 0x8E),
            },
            ThemeId::CatppuccinMocha => Self {
                id,
                bg_base: rgb(0x1E, 0x1E, 0x2E),
                bg_surface: rgb(0x18, 0x18, 0x25),
                bg_highlight: rgb(0x31, 0x32, 0x44),
                border: rgb(0x45, 0x47, 0x5A),
                border_focus: rgb(0x89, 0xB4, 0xFA),
                text_primary: rgb(0xCD, 0xD6, 0xF4),
                text_muted: rgb(0xA6, 0xAD, 0xC8),
                accent: rgb(0x89, 0xB4, 0xFA),
                secondary: rgb(0xCB, 0xA6, 0xF7),
                success: rgb(0xA6, 0xE3, 0xA1),
                warning: rgb(0xF9, 0xE2, 0xAF),
                danger: rgb(0xF3, 0x8B, 0xA8),
            },
            ThemeId::CatppuccinLatte => Self {
                id,
                bg_base: rgb(0xEF, 0xF1, 0xF5),
                bg_surface: rgb(0xE6, 0xE9, 0xEF),
                bg_highlight: rgb(0xCC, 0xD0, 0xDA),
                border: rgb(0xBC, 0xC0, 0xCC),
                border_focus: rgb(0x1E, 0x66, 0xF5),
                text_primary: rgb(0x4C, 0x4F, 0x69),
                text_muted: rgb(0x6C, 0x6F, 0x85),
                accent: rgb(0x1E, 0x66, 0xF5),
                secondary: rgb(0x88, 0x39, 0xEF),
                success: rgb(0x40, 0xA0, 0x2B),
                warning: rgb(0xDF, 0x8E, 0x1D),
                danger: rgb(0xD2, 0x0F, 0x39),
            },
            ThemeId::SolarizedDark => Self {
                id,
                bg_base: rgb(0x00, 0x2B, 0x36),
                bg_surface: rgb(0x07, 0x36, 0x42),
                bg_highlight: rgb(0x09, 0x43, 0x52),
                border: rgb(0x58, 0x6E, 0x75),
                border_focus: rgb(0x2A, 0xA1, 0x98),
                text_primary: rgb(0x83, 0x94, 0x96),
                text_muted: rgb(0x58, 0x6E, 0x75),
                accent: rgb(0x26, 0x8B, 0xD2),
                secondary: rgb(0x2A, 0xA1, 0x98),
                success: rgb(0x85, 0x99, 0x00),
                warning: rgb(0xB5, 0x89, 0x00),
                danger: rgb(0xDC, 0x32, 0x2F),
            },
            ThemeId::SolarizedLight => Self {
                id,
                bg_base: rgb(0xFD, 0xF6, 0xE3),
                bg_surface: rgb(0xEE, 0xE8, 0xD5),
                bg_highlight: rgb(0xDF, 0xD9, 0xC6),
                border: rgb(0x93, 0xA1, 0xA1),
                border_focus: rgb(0x26, 0x8B, 0xD2),
                text_primary: rgb(0x65, 0x7B, 0x83),
                text_muted: rgb(0x93, 0xA1, 0xA1),
                accent: rgb(0x26, 0x8B, 0xD2),
                secondary: rgb(0x2A, 0xA1, 0x98),
                success: rgb(0x85, 0x99, 0x00),
                warning: rgb(0xB5, 0x89, 0x00),
                danger: rgb(0xDC, 0x32, 0x2F),
            },
            ThemeId::GruvboxDark => Self {
                id,
                bg_base: rgb(0x28, 0x28, 0x28),
                bg_surface: rgb(0x3C, 0x38, 0x36),
                bg_highlight: rgb(0x50, 0x49, 0x45),
                border: rgb(0x66, 0x5C, 0x54),
                border_focus: rgb(0xFE, 0x80, 0x19),
                text_primary: rgb(0xEB, 0xDB, 0xB2),
                text_muted: rgb(0xA8, 0x99, 0x84),
                accent: rgb(0x83, 0xA5, 0x98),
                secondary: rgb(0xFA, 0xBD, 0x2F),
                success: rgb(0xB8, 0xBB, 0x26),
                warning: rgb(0xFE, 0x80, 0x19),
                danger: rgb(0xFB, 0x49, 0x34),
            },
            ThemeId::GruvboxLight => Self {
                id,
                bg_base: rgb(0xFB, 0xF1, 0xC7),
                bg_surface: rgb(0xEB, 0xDB, 0xB2),
                bg_highlight: rgb(0xD5, 0xC4, 0xA1),
                border: rgb(0xBD, 0xAE, 0x93),
                border_focus: rgb(0xAF, 0x3A, 0x03),
                text_primary: rgb(0x3C, 0x38, 0x36),
                text_muted: rgb(0x7C, 0x6F, 0x64),
                accent: rgb(0x07, 0x66, 0x78),
                secondary: rgb(0xB5, 0x76, 0x14),
                success: rgb(0x79, 0x74, 0x0E),
                warning: rgb(0xAF, 0x3A, 0x03),
                danger: rgb(0x9D, 0x00, 0x06),
            },
            ThemeId::Nord => Self {
                id,
                bg_base: rgb(0x2E, 0x34, 0x40),
                bg_surface: rgb(0x3B, 0x42, 0x52),
                bg_highlight: rgb(0x43, 0x4C, 0x5E),
                border: rgb(0x4C, 0x56, 0x6A),
                border_focus: rgb(0x88, 0xC0, 0xD0),
                text_primary: rgb(0xEC, 0xEF, 0xF4),
                text_muted: rgb(0xD8, 0xDE, 0xE9),
                accent: rgb(0x88, 0xC0, 0xD0),
                secondary: rgb(0x81, 0xA1, 0xC1),
                success: rgb(0xA3, 0xBE, 0x8C),
                warning: rgb(0xEB, 0xCB, 0x8B),
                danger: rgb(0xBF, 0x61, 0x6A),
            },
            ThemeId::Dracula => Self {
                id,
                bg_base: rgb(0x28, 0x2A, 0x36),
                bg_surface: rgb(0x21, 0x22, 0x2C),
                bg_highlight: rgb(0x44, 0x47, 0x5A),
                border: rgb(0x62, 0x72, 0xA4),
                border_focus: rgb(0xBD, 0x93, 0xF9),
                text_primary: rgb(0xF8, 0xF8, 0xF2),
                text_muted: rgb(0x62, 0x72, 0xA4),
                accent: rgb(0x8B, 0xE9, 0xFD),
                secondary: rgb(0xBD, 0x93, 0xF9),
                success: rgb(0x50, 0xFA, 0x7B),
                warning: rgb(0xFF, 0xB8, 0x6C),
                danger: rgb(0xFF, 0x55, 0x55),
            },
            ThemeId::RosePine => Self {
                id,
                bg_base: rgb(0x19, 0x17, 0x24),
                bg_surface: rgb(0x1F, 0x1D, 0x2E),
                bg_highlight: rgb(0x26, 0x23, 0x3A),
                border: rgb(0x40, 0x3D, 0x52),
                border_focus: rgb(0xEB, 0xBC, 0xBA),
                text_primary: rgb(0xE0, 0xDE, 0xF4),
                text_muted: rgb(0x90, 0x8C, 0xAA),
                accent: rgb(0x9C, 0xCF, 0xD8),
                secondary: rgb(0xC4, 0xA7, 0xE7),
                success: rgb(0x31, 0x74, 0x8F),
                warning: rgb(0xF6, 0xC1, 0x77),
                danger: rgb(0xEB, 0x6F, 0x92),
            },
            ThemeId::Kanagawa => Self {
                id,
                bg_base: rgb(0x1F, 0x1F, 0x28),
                bg_surface: rgb(0x2A, 0x2A, 0x37),
                bg_highlight: rgb(0x36, 0x36, 0x46),
                border: rgb(0x54, 0x54, 0x6D),
                border_focus: rgb(0x7E, 0x9C, 0xD8),
                text_primary: rgb(0xDC, 0xD7, 0xBA),
                text_muted: rgb(0x72, 0x71, 0x69),
                accent: rgb(0x7E, 0x9C, 0xD8),
                secondary: rgb(0x95, 0x7F, 0xB8),
                success: rgb(0x98, 0xBB, 0x6C),
                warning: rgb(0xFF, 0xA0, 0x66),
                danger: rgb(0xE8, 0x24, 0x24),
            },
            ThemeId::Everforest => Self {
                id,
                bg_base: rgb(0x27, 0x2E, 0x33),
                bg_surface: rgb(0x2E, 0x38, 0x3C),
                bg_highlight: rgb(0x37, 0x41, 0x45),
                border: rgb(0x4F, 0x5B, 0x58),
                border_focus: rgb(0xA7, 0xC0, 0x80),
                text_primary: rgb(0xD3, 0xC6, 0xAA),
                text_muted: rgb(0x85, 0x92, 0x89),
                accent: rgb(0xA7, 0xC0, 0x80),
                secondary: rgb(0x7F, 0xBB, 0xB3),
                success: rgb(0x83, 0xC0, 0x92),
                warning: rgb(0xDB, 0xBC, 0x7F),
                danger: rgb(0xE6, 0x7E, 0x80),
            },
            ThemeId::OneDark => Self {
                id,
                bg_base: rgb(0x28, 0x2C, 0x34),
                bg_surface: rgb(0x21, 0x25, 0x2B),
                bg_highlight: rgb(0x2C, 0x31, 0x3C),
                border: rgb(0x3E, 0x44, 0x51),
                border_focus: rgb(0x61, 0xAF, 0xEF),
                text_primary: rgb(0xAB, 0xB2, 0xBF),
                text_muted: rgb(0x5C, 0x63, 0x70),
                accent: rgb(0x61, 0xAF, 0xEF),
                secondary: rgb(0xC6, 0x78, 0xDD),
                success: rgb(0x98, 0xC3, 0x79),
                warning: rgb(0xE5, 0xC0, 0x7B),
                danger: rgb(0xE0, 0x6C, 0x75),
            },
            ThemeId::MonokaiPro => Self {
                id,
                bg_base: rgb(0x2D, 0x2A, 0x2E),
                bg_surface: rgb(0x22, 0x1F, 0x22),
                bg_highlight: rgb(0x40, 0x3E, 0x41),
                border: rgb(0x5B, 0x59, 0x5C),
                border_focus: rgb(0xFF, 0xD8, 0x66),
                text_primary: rgb(0xFC, 0xFC, 0xFA),
                text_muted: rgb(0x93, 0x92, 0x93),
                accent: rgb(0xFF, 0xD8, 0x66),
                secondary: rgb(0xAB, 0x9D, 0xF2),
                success: rgb(0xA9, 0xDC, 0x76),
                warning: rgb(0xFC, 0x98, 0x67),
                danger: rgb(0xFF, 0x61, 0x88),
            },
            ThemeId::AyuMirage => Self {
                id,
                bg_base: rgb(0x1F, 0x24, 0x30),
                bg_surface: rgb(0x23, 0x28, 0x34),
                bg_highlight: rgb(0x33, 0x41, 0x5E),
                border: rgb(0x40, 0x4B, 0x5C),
                border_focus: rgb(0xFF, 0xCC, 0x66),
                text_primary: rgb(0xCB, 0xCC, 0xC6),
                text_muted: rgb(0x70, 0x7A, 0x8C),
                accent: rgb(0x73, 0xD0, 0xFF),
                secondary: rgb(0xD4, 0xBF, 0xFF),
                success: rgb(0xBA, 0xE6, 0x7E),
                warning: rgb(0xFF, 0xAD, 0x66),
                danger: rgb(0xF2, 0x87, 0x79),
            },
            ThemeId::Mistborn => Self {
                id,
                bg_base: rgb(0x11, 0x12, 0x16),
                bg_surface: rgb(0x18, 0x1A, 0x21),
                bg_highlight: rgb(0x23, 0x26, 0x30),
                border: rgb(0x45, 0x4A, 0x5C),
                border_focus: rgb(0x6C, 0xB4, 0xD8),
                text_primary: rgb(0xE4, 0xE9, 0xEF),
                text_muted: rgb(0x85, 0x90, 0x9E),
                accent: rgb(0x6C, 0xB4, 0xD8),
                secondary: rgb(0xD9, 0xA7, 0x60),
                success: rgb(0x7F, 0xA8, 0x7C),
                warning: rgb(0xE3, 0xC8, 0x78),
                danger: rgb(0xD9, 0x64, 0x59),
            },
        }
    }

    pub fn active_theme_path() -> std::path::PathBuf {
        let home = crate::config::user_home_dir();
        let link = home.join(".config/ruytdl-tui/themes/active.toml");
        if link.is_file() {
            link
        } else {
            home.join(".local/share/theme-format/ruytdl.toml")
        }
    }

    pub fn parse_toml_str(raw: &str, id: ThemeId) -> Self {
        let mut t = Self::from_id(ThemeId::Sylphrena);
        t.id = id;
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let Some((k, v)) = trimmed.split_once('=') else {
                continue;
            };
            let hex = v.trim().trim_matches('"').trim_matches('\'').trim_start_matches('#');
            if hex.len() != 6 {
                continue;
            }
            let (Ok(r), Ok(g), Ok(b)) = (
                u8::from_str_radix(&hex[0..2], 16),
                u8::from_str_radix(&hex[2..4], 16),
                u8::from_str_radix(&hex[4..6], 16),
            ) else {
                continue;
            };
            let c = Color::Rgb(r, g, b);
            match k.trim() {
                "bg_base" => t.bg_base = c,
                "bg_surface" => t.bg_surface = c,
                "bg_highlight" => t.bg_highlight = c,
                "border" => t.border = c,
                "border_focus" => t.border_focus = c,
                "text_primary" => t.text_primary = c,
                "text_muted" => t.text_muted = c,
                "accent" => t.accent = c,
                "secondary" => t.secondary = c,
                "success" => t.success = c,
                "warning" => t.warning = c,
                "danger" => t.danger = c,
                _ => {}
            }
        }
        t
    }

    /// Load a custom theme from `~/.config/ruytdl-tui/themes/<name>.toml` (`key = "#RRGGBB"`).
    /// For `"active"`, falls back to `~/.local/share/theme-format/ruytdl.toml`.
    pub fn load_custom(name: &str) -> Option<Self> {
        let slug = name.trim().to_ascii_lowercase().replace(' ', "-");
        if slug.is_empty() {
            return None;
        }
        let home = crate::config::user_home_dir();
        let path = home.join(".config/ruytdl-tui/themes").join(format!("{slug}.toml"));
        let raw = std::fs::read_to_string(&path).or_else(|_| {
            if slug == "active" {
                std::fs::read_to_string(home.join(".local/share/theme-format/ruytdl.toml"))
            } else {
                Err(std::io::Error::from(std::io::ErrorKind::NotFound))
            }
        }).ok()?;
        let id = if slug == "active" { ThemeId::Active } else { ThemeId::Cosmere };
        Some(Self::parse_toml_str(&raw, id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_toml_handles_comments_invalid_hex_and_missing_keys() {
        let raw = r##"
# comment
bg_base = "#EFF7FC"
accent = "006A8E"
danger = "#NOTHEX"
unknown_key = "#112233"
text_primary = '#0C2136'
"##;
        let t = Theme::parse_toml_str(raw, ThemeId::Active);
        assert_eq!(t.id, ThemeId::Active);
        assert_eq!(t.bg_base, rgb(0xEF, 0xF7, 0xFC));
        assert_eq!(t.accent, rgb(0x00, 0x6A, 0x8E));
        assert_eq!(t.text_primary, rgb(0x0C, 0x21, 0x36));
        // Invalid hex falls back to Sylphrena default
        assert_eq!(t.danger, rgb(0xF0, 0x64, 0x78));
    }

    #[test]
    fn active_theme_id_roundtrips() {
        assert_eq!(ThemeId::from_name("active"), Some(ThemeId::Active));
        assert_eq!(ThemeId::Active.label(), "Active (theme-format)");
    }
}
