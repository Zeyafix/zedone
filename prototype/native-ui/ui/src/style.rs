use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    Dark,
}

impl Theme {
    pub fn toggle(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "Светлая тема",
            Self::Dark => "Тёмная тема",
        }
    }

    pub fn toggle_label(self) -> &'static str {
        match self {
            Self::Light => "Тёмная",
            Self::Dark => "Светлая",
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            Self::Light => Palette {
                canvas: Color::rgb(0xe4, 0xe8, 0xe6),
                rail: Color::rgb(0xd9, 0xdf, 0xdc),
                surface: Color::rgb(0xf2, 0xf4, 0xf3),
                ink: Color::rgb(0x20, 0x2d, 0x28),
                muted: Color::rgb(0x4d, 0x60, 0x57),
                accent: Color::rgb(0x31, 0x5b, 0x50),
                border: Color::rgb(0xa6, 0xb5, 0xad),
                selected: Color::rgb(0xcb, 0xd9, 0xd1),
                error: Color::rgb(0x93, 0x41, 0x31),
                on_accent: Color::rgb(0xe4, 0xe8, 0xe6),
                scrim: Color::rgba(0x00, 0x00, 0x00, 0x88),
            },
            Self::Dark => Palette {
                canvas: Color::rgb(0x11, 0x15, 0x14),
                rail: Color::rgb(0x19, 0x1e, 0x1b),
                surface: Color::rgb(0x20, 0x28, 0x23),
                ink: Color::rgb(0xe0, 0xe8, 0xe3),
                muted: Color::rgb(0xa3, 0xb4, 0xa9),
                accent: Color::rgb(0x84, 0xb7, 0xa8),
                border: Color::rgb(0x45, 0x59, 0x4d),
                selected: Color::rgb(0x2a, 0x3c, 0x33),
                error: Color::rgb(0xf0, 0xa4, 0x92),
                on_accent: Color::rgb(0x11, 0x15, 0x14),
                scrim: Color::rgba(0x00, 0x00, 0x00, 0xa8),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn to_argb_u32(self) -> u32 {
        ((self.a as u32) << 24) | ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    pub const fn to_colorref(self) -> u32 {
        (self.r as u32) | ((self.g as u32) << 8) | ((self.b as u32) << 16)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Palette {
    pub canvas: Color,
    pub rail: Color,
    pub surface: Color,
    pub ink: Color,
    pub muted: Color,
    pub accent: Color,
    pub border: Color,
    pub selected: Color,
    pub error: Color,
    pub on_accent: Color,
    pub scrim: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum TextRole {
    DisplayTitle = 0,
    ColumnHeading = 1,
    CardTitle = 2,
    CardBody = 3,
    Button = 4,
    Caption = 5,
}

impl TextRole {
    pub const fn font_size_dp(self) -> f32 {
        match self {
            Self::DisplayTitle => 20.0,
            Self::ColumnHeading => 16.0,
            Self::CardTitle => 14.5,
            Self::CardBody => 13.0,
            Self::Button => 14.0,
            Self::Caption => 12.0,
        }
    }

    pub const fn is_bold(self) -> bool {
        matches!(
            self,
            Self::DisplayTitle | Self::ColumnHeading | Self::CardTitle | Self::Button
        )
    }

    pub const fn is_serif(self) -> bool {
        matches!(self, Self::DisplayTitle)
    }
}
