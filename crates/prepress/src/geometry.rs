#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropStyle {
    None,
    Outside,
    Inside,
}

#[derive(Debug, Clone, Copy)]
pub struct GutterInput {
    pub crop: CropStyle,
    pub crop_offset: f64,
    pub crop_length: f64,
    pub bleed: f64,
    pub bleed_outside_only: bool,
}

/// Automatic gutter = max(crop term, bleed term).
/// Crop term = 2*(offset+length), dropped for None/Outside crop marks.
/// Bleed term = 2*bleed, dropped when bleed is outside-only.
pub fn auto_gutter(g: GutterInput) -> f64 {
    let crop = match g.crop {
        CropStyle::Inside => 2.0 * (g.crop_offset + g.crop_length),
        _ => 0.0,
    };
    let bleed = if g.bleed_outside_only { 0.0 } else { 2.0 * g.bleed };
    crop.max(bleed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gutter_rules() {
        let base = GutterInput { crop: CropStyle::Inside, crop_offset: 5.0, crop_length: 2.0, bleed: 3.0, bleed_outside_only: false };
        assert_eq!(auto_gutter(base), 14.0);
        assert_eq!(auto_gutter(GutterInput { crop: CropStyle::Outside, ..base }), 6.0);
        assert_eq!(auto_gutter(GutterInput { crop: CropStyle::None, bleed_outside_only: true, ..base }), 0.0);
    }
}
