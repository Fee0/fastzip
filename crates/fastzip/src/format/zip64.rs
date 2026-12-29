pub(super) const VERSION_ZIP64: u16 = 45;
pub(super) const ZIP64_EXTRA_ID: u16 = 0x0001;
const ESCAPED_U32: u32 = u32::MAX;
const ESCAPED_U16: u16 = u16::MAX;

pub(super) enum ZipField32 {
    Fits(u32),
    MovedToZip64(u64),
}

impl ZipField32 {
    pub(super) fn new(value: u64) -> Self {
        match u32::try_from(value) {
            Ok(fitting) if fitting != ESCAPED_U32 => Self::Fits(fitting),
            _ => Self::MovedToZip64(value),
        }
    }

    pub(super) fn field(&self) -> u32 {
        match self {
            Self::Fits(value) => *value,
            Self::MovedToZip64(_) => ESCAPED_U32,
        }
    }

    pub(super) fn moved(&self) -> Option<u64> {
        match self {
            Self::Fits(_) => None,
            Self::MovedToZip64(value) => Some(*value),
        }
    }
}

pub(super) fn entry_count_field(count: u64) -> u16 {
    u16::try_from(count).unwrap_or(ESCAPED_U16)
}

pub(super) fn is_escaped_u32(field: u32) -> bool {
    field == ESCAPED_U32
}

pub(super) fn is_escaped_u16(field: u16) -> bool {
    field == ESCAPED_U16
}
