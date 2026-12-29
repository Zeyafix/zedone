#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

    pub const fn to_argb(self) -> u32 {
        ((self.a as u32) << 24) | ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    pub const fn to_colorref(self) -> u32 {
        (self.r as u32) | ((self.g as u32) << 8) | ((self.b as u32) << 16)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

impl Theme {
    pub const fn toggle(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Light => "Светлая тема",
            Self::Dark => "Тёмная тема",
        }
    }

    pub const fn toggle_label(self) -> &'static str {
        match self {
            Self::Light => "Тёмная",
            Self::Dark => "Светлая",
        }
    }

    pub const fn palette(self) -> Palette {
        match self {
            Self::Light => Palette {
                canvas: Color::rgb(245, 247, 245),
                surface: Color::rgb(236, 241, 238),
                rail: Color::rgb(228, 235, 231),
                ink: Color::rgb(24, 34, 29),
                muted: Color::rgb(82, 97, 89),
                border: Color::rgb(179, 191, 184),
                accent: Color::rgb(28, 92, 74),
                accent_ink: Color::rgb(255, 255, 255),
                selected: Color::rgb(220, 235, 228),
                danger: Color::rgb(148, 41, 35),
                scrim: Color::rgba(16, 24, 20, 140),
            },
            Self::Dark => Palette {
                canvas: Color::rgb(18, 25, 22),
                surface: Color::rgb(26, 36, 32),
                rail: Color::rgb(21, 30, 26),
                ink: Color::rgb(233, 241, 236),
                muted: Color::rgb(154, 174, 164),
                border: Color::rgb(63, 82, 73),
                accent: Color::rgb(82, 178, 144),
                accent_ink: Color::rgb(15, 24, 20),
                selected: Color::rgb(35, 58, 49),
                danger: Color::rgb(234, 128, 120),
                scrim: Color::rgba(6, 10, 8, 185),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub canvas: Color,
    pub surface: Color,
    pub rail: Color,
    pub ink: Color,
    pub muted: Color,
    pub border: Color,
    pub accent: Color,
    pub accent_ink: Color,
    pub selected: Color,
    pub danger: Color,
    pub scrim: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
            Self::DisplayTitle => 18.0,
            Self::ColumnHeading => 15.0,
            Self::CardTitle => 14.0,
            Self::CardBody => 13.0,
            Self::Button => 13.0,
            Self::Caption => 11.5,
        }
    }

    pub fn scaled_font_size_dp(self, scale: f32) -> f32 {
        self.font_size_dp() * clamp_font_scale(scale)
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

pub fn clamp_font_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(0.85, 1.75)
    } else {
        1.0
    }
}

pub fn next_font_scale(current: f32) -> f32 {
    if current < 1.12 {
        1.25
    } else if current < 1.38 {
        1.5
    } else {
        1.0
    }
}

pub fn font_scale_label(scale: f32) -> String {
    let pct = (clamp_font_scale(scale) * 100.0).round() as u32;
    format!("{pct}%")
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePreference {
    pub const fn from_theme(theme: Theme) -> Self {
        match theme {
            Theme::Light => Self::Light,
            Theme::Dark => Self::Dark,
        }
    }

    pub const fn resolve(self, system: Theme) -> Theme {
        match self {
            Self::System => system,
            Self::Light => Theme::Light,
            Self::Dark => Theme::Dark,
        }
    }

    pub const fn next(self, system: Theme) -> Self {
        match self {
            Self::System => Self::from_theme(system.toggle()),
            Self::Light => match system {
                Theme::Light => Self::System,
                Theme::Dark => Self::Dark,
            },
            Self::Dark => match system {
                Theme::Dark => Self::System,
                Theme::Light => Self::Light,
            },
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub const fn button_label(self) -> &'static str {
        match self {
            Self::System => "Система",
            Self::Light => "Светлая",
            Self::Dark => "Тёмная",
        }
    }

    pub const fn accessible_target_label(self) -> &'static str {
        match self {
            Self::System => "Системная",
            Self::Light => "Светлая",
            Self::Dark => "Тёмная",
        }
    }

    pub const fn status_label(self, resolved: Theme) -> &'static str {
        match (self, resolved) {
            (Self::System, Theme::Light) => "Системная тема (светлая)",
            (Self::System, Theme::Dark) => "Системная тема (тёмная)",
            (Self::Light, _) => "Светлая тема",
            (Self::Dark, _) => "Тёмная тема",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Theme, ThemePreference};

    #[test]
    fn theme_preference_defaults_to_system_and_cycles_reversibly() {
        assert_eq!(ThemePreference::default(), ThemePreference::System);
        assert_eq!(ThemePreference::System.resolve(Theme::Light), Theme::Light);
        assert_eq!(ThemePreference::System.resolve(Theme::Dark), Theme::Dark);
        assert_eq!(ThemePreference::Light.resolve(Theme::Dark), Theme::Light);
        assert_eq!(ThemePreference::Dark.resolve(Theme::Light), Theme::Dark);

        let p1 = ThemePreference::System.next(Theme::Light);
        assert_eq!(p1, ThemePreference::Dark);
        let p2 = p1.next(Theme::Light);
        assert_eq!(p2, ThemePreference::Light);
        let p3 = p2.next(Theme::Light);
        assert_eq!(p3, ThemePreference::System);

        let d1 = ThemePreference::System.next(Theme::Dark);
        assert_eq!(d1, ThemePreference::Light);
        let d2 = d1.next(Theme::Dark);
        assert_eq!(d2, ThemePreference::Dark);
        let d3 = d2.next(Theme::Dark);
        assert_eq!(d3, ThemePreference::System);

        assert_eq!(
            ThemePreference::Dark.next(Theme::Dark),
            ThemePreference::System
        );
        assert_eq!(
            ThemePreference::Light.next(Theme::Dark),
            ThemePreference::Dark
        );
    }
}
