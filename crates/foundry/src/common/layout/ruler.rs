pub const LEAD: f32 = 1.3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    ascent: f32,
    descent: f32,
    gap: f32,
    units: f32,
}

impl Face {
    pub const PLEX: Self = Self::new(1025.0, 275.0, 0.0, 1000.0);
    pub const NOTO: Self = Self::new(1160.0, 288.0, 0.0, 1000.0);

    pub const fn new(ascent: f32, descent: f32, gap: f32, units: f32) -> Self {
        Self { ascent, descent: descent.abs(), gap, units: if units > 0.0 { units } else { 1.0 } }
    }

    pub const fn rise(&self) -> f32 {
        (self.ascent + self.descent) / self.units
    }

    pub const fn natural(&self) -> f32 {
        (self.ascent + self.descent + self.gap) / self.units
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sizing {
    Em,
    Rise,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Leading {
    Fixed,
    Natural,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ruler {
    scale: f32,
    whole: bool,
    sizing: Sizing,
    leading: Leading,
}

impl Ruler {
    pub const DESKTOP: Self = Self { scale: 1.0, whole: false, sizing: Sizing::Em, leading: Leading::Fixed };

    pub const fn scaled(self, scale: f32) -> Self {
        Self { scale, ..self }
    }

    pub const fn whole(self) -> Self {
        Self { whole: true, ..self }
    }

    pub const fn sized(self, sizing: Sizing) -> Self {
        Self { sizing, ..self }
    }

    pub const fn led(self, leading: Leading) -> Self {
        Self { leading, ..self }
    }

    const fn land(&self, units: f32) -> f32 {
        if self.whole { units.round() } else { units }
    }

    pub const fn px(&self, value: f32) -> f32 {
        self.land(value * self.scale)
    }

    pub const fn exact(&self, value: f32) -> f32 {
        value * self.scale
    }

    pub const fn back(&self, units: f32) -> f32 {
        units / self.scale
    }

    pub const fn pt(&self, size: f32, face: Face) -> f32 {
        match self.sizing {
            Sizing::Em => size * self.scale,
            Sizing::Rise => size * self.scale * (face.ascent + face.descent) / face.units,
        }
    }

    pub const fn lead(&self, size: f32) -> f32 {
        self.px(size * LEAD)
    }

    pub const fn tall(&self, size: f32, face: Face, lines: f32) -> f32 {
        match self.leading {
            Leading::Fixed => self.px(size * LEAD * lines),
            Leading::Natural => self.px((size * face.natural() * lines).ceil()),
        }
    }

    pub const fn slack(&self, size: f32, face: Face, lines: f32) -> f32 {
        self.px(size * LEAD * lines) - self.tall(size, face, lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLINT: Ruler = Ruler::DESKTOP.led(Leading::Natural);
    const IMAGE: Ruler = Ruler::DESKTOP.scaled(2.0).whole().sized(Sizing::Rise);

    fn near(left: f32, right: f32) -> bool {
        (left - right).abs() < 0.01
    }

    #[test]
    fn desktop_is_the_base_and_changes_nothing() {
        assert_eq!(Ruler::DESKTOP.px(123.0), 123.0);
        assert_eq!(Ruler::DESKTOP.px(0.5), 0.5);
        assert_eq!(Ruler::DESKTOP.pt(22.0, Face::PLEX), 22.0);
        assert!(near(Ruler::DESKTOP.lead(22.0), 28.6));
        assert_eq!(Ruler::DESKTOP.slack(22.0, Face::PLEX, 2.0), 0.0);
    }

    // Measured on a real render: two wrapped lines of IBM Plex Sans at 22 are 57.2 tall
    // in iced and in a browser, and 58 in Slint, which gives a line the font's own height
    // and rounds the block up. One line at 11 is 15 there, one at 16 is 21. Plex's own
    // line is the 1.3 the other two use, so only the rounding is left between them.
    #[test]
    fn a_natural_line_is_the_fonts_own_height_rounded_up() {
        assert_eq!(SLINT.tall(22.0, Face::PLEX, 2.0), 58.0);
        assert_eq!(SLINT.tall(11.0, Face::PLEX, 1.0), 15.0);
        assert_eq!(SLINT.tall(16.0, Face::PLEX, 1.0), 21.0);
        assert!(near(SLINT.slack(22.0, Face::PLEX, 2.0), -0.8));
        assert_eq!(SLINT.px(123.0), 123.0);
        assert_eq!(SLINT.pt(22.0, Face::PLEX), 22.0);
    }

    // The image rasterizer takes a font size as ascent to descent, so the same glyphs
    // need 1.448 times the number for Noto Sans and 1.3 times for IBM Plex Sans.
    #[test]
    fn a_raster_doubles_lengths_and_sizes_type_by_its_rise() {
        assert_eq!(IMAGE.px(8.0), 16.0);
        assert_eq!(IMAGE.px(1.3), 3.0);
        assert_eq!(IMAGE.px(-1.5), -3.0);
        assert!(near(IMAGE.pt(11.0, Face::NOTO), 31.856));
        assert!(near(IMAGE.pt(22.0, Face::PLEX), 57.2));
        assert_eq!(IMAGE.lead(22.0), 57.0);
        assert_eq!(IMAGE.back(IMAGE.px(145.0)), 145.0);
        assert_eq!(IMAGE.exact(1.3), 2.6);
    }

    #[test]
    fn a_descent_reads_the_same_with_either_sign() {
        assert_eq!(Face::new(1160.0, -288.0, 0.0, 1000.0), Face::NOTO);
        assert!(near(Face::NOTO.rise(), 1.448));
        assert!(near(Face::PLEX.natural(), 1.3));
    }
}
