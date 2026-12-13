//! Both the desktop and Web shells register these same two faces.
use fission::theme::{PackagedFont, PackagedFontStyle};

pub const FAMILY: &str = "DejaVu Serif";

const BOOK: PackagedFont = PackagedFont {
    family: FAMILY,
    weight: 400,
    style: PackagedFontStyle::Normal,
    format: "truetype",
    data: include_bytes!("DejaVuSerif.ttf"),
    axes: &[],
};

pub const FONTS: &[PackagedFont] = &[
    BOOK,
    PackagedFont {
        weight: 700,
        data: include_bytes!("DejaVuSerif-Bold.ttf"),
        ..BOOK
    },
];
