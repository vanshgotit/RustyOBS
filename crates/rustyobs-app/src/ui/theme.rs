//! OBS Studio (Yami-inspired) dark theme palette for rustyOBS.

pub(crate) const BG_APP: u32 = 0x1e2028;
pub(crate) const BG_DOCK: u32 = 0x262934;
pub(crate) const BG_DOCK_HEADER: u32 = 0x2b2e3b;
pub(crate) const BG_INSET: u32 = 0x1a1c23;
pub(crate) const BG_BUTTON: u32 = 0x353947;
pub(crate) const BG_PREVIEW_STAGE: u32 = 0x14151a;
pub(crate) const BG_PREVIEW_CANVAS: u32 = 0x090a0d;

pub(crate) const BORDER_SUBTLE: u32 = 0x323644;
pub(crate) const BORDER_ACTIVE: u32 = 0x2d5af0;

pub(crate) const TEXT_PRIMARY: u32 = 0xebedf2;
pub(crate) const TEXT_SECONDARY: u32 = 0xa7adba;
pub(crate) const TEXT_MUTED: u32 = 0x737988;

pub(crate) const OBS_BLUE: u32 = 0x2d5af0;
pub(crate) const OBS_BLUE_SELECTED: u32 = 0x244ec9;
pub(crate) const OBS_SLIDER_TRACK: u32 = 0x3a64e8;

pub(crate) const STATUS_RECORDING: u32 = 0xdc2626;
pub(crate) const STATUS_LIVE: u32 = 0x16a34a;
pub(crate) const STATUS_MUTED_RED: u32 = 0xb91c1c;

pub(crate) const METER_GREEN: u32 = 0x22c55e;
pub(crate) const METER_YELLOW: u32 = 0xeab308;
pub(crate) const METER_RED: u32 = 0xef4444;

/// Built-in OBS Studio style variants.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum ThemeVariant {
    #[default]
    Yami,
    Dark,
    Grey,
    Rachni,
}

impl ThemeVariant {
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Yami => "Yami",
            Self::Dark => "Dark",
            Self::Grey => "Grey",
            Self::Rachni => "Rachni",
        }
    }

    #[must_use]
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Yami => Self::Dark,
            Self::Dark => Self::Grey,
            Self::Grey => Self::Rachni,
            Self::Rachni => Self::Yami,
        }
    }

    #[must_use]
    pub(crate) const fn bg_app(self) -> u32 {
        match self {
            Self::Yami => BG_APP,
            Self::Dark => 0x16161a,
            Self::Grey => 0x2a2d34,
            Self::Rachni => 0x23262e,
        }
    }
}
