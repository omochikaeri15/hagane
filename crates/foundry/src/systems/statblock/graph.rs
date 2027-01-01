use std::collections::HashMap;

use image::{Rgba, RgbaImage, imageops};
use codex::combat::range_of;

use crate::common::files::formats::SpriteSheet;
use crate::common::layout;
use crate::common::text::decimal::trimmed;
use crate::systems::combat::graph::Curve;
use crate::systems::combat::{AbilityItem, CustomIcon, TRAITS_PER_ROW};

use super::GraphData;
use super::board::*;
use super::draw::{custom_icons, get_icon_image};
use super::render::PageFonts;

const COLOR_LINE: Rgba<u8> = Rgba([72, 160, 240, 255]);
const COLOR_GRID: Rgba<u8> = Rgba([40, 40, 40, 255]);
const COLOR_FLOOR: Rgba<u8> = Rgba([71, 71, 71, 255]);
const FILL_ALPHA: f32 = 0.16;

const MIN_WIDTH: f32 = 442.0;
const TAG_LINES: usize = 2;
const CANVAS_ROWS: f32 = 800.0;
const PLOT_HEIGHT: f32 = 190.0;
const FRAME_PAD: f32 = 8.0;
const CAP_HEIGHT: f32 = 16.0;
const LABEL_SIZE: f32 = 10.0;
const LABEL_GAP: f32 = 6.0;
const FOOT_GAP: f32 = 4.0;
const TITLE_GAP: f32 = 2.0;
const NOTCH: f32 = 3.0;
const GRID: f32 = 1.0;
const STROKE: f32 = 2.0;
const DASH: f32 = 3.0;
const FINE: i32 = 3;

const ICON_SIZE: f32 = layout::ABILITY_ICON;
const ICON_GAP_X: f32 = layout::ABILITY_GAP;
const ICON_GAP_Y: f32 = 5.5;
const ROW_GAP: f32 = 7.0;
const SPLIT_GAP: f32 = 6.0;
const SPLIT_INSET: f32 = 4.0;

const RATE_STEPS: f64 = 5.0;
const RANGE_STEPS: f64 = 8.0;
const RANGE_SNAP: f64 = 50.0;
const RANGE_PAD: f64 = 50.0;
const RANGE_SHARE: f64 = 0.06;
const EMPTY_PEAK: f64 = 10.0;

const RATE_TITLE: &str = "DPS";
const RANGE_TITLE: &str = "Range";

#[derive(Clone, Copy, Debug, PartialEq)]
struct Axis {
    low: f64,
    high: f64,
    step: f64,
}

impl Axis {
    fn ticks(self) -> Vec<f64> {
        let first = (self.low / self.step).ceil() as i64;
        let last = (self.high / self.step).floor() as i64;

        (first..=last).map(|index| index as f64 * self.step).collect()
    }

    fn share(self, value: f64) -> f64 {
        (value - self.low) / (self.high - self.low)
    }

    fn label(self, value: f64) -> String {
        if self.step < 1.0 { trimmed(value) } else { (value.round() as i64).to_string() }
    }

    fn labels(self) -> Vec<String> {
        self.ticks().into_iter().map(|tick| self.label(tick)).collect()
    }
}

fn rounded(raw: f64) -> f64 {
    let scale = 10f64.powf(raw.max(f64::MIN_POSITIVE).log10().floor());

    [1.0, 2.0, 5.0, 10.0].into_iter().map(|step| step * scale).find(|step| *step >= raw).unwrap_or(10.0 * scale)
}

fn wider(step: f64) -> f64 {
    rounded(step * 1.5)
}

fn rates(peak: f64) -> Axis {
    let peak = if peak > 0.0 { peak } else { EMPTY_PEAK };
    let step = rounded(peak / RATE_STEPS);

    Axis { low: 0.0, high: (peak / step - 1e-9).ceil().max(1.0) * step, step }
}

fn ranges(curve: &Curve) -> Axis {
    let (near, far) = curve.reach();
    let (near, far) = (f64::from(near).min(0.0), f64::from(far).max(f64::from(curve.standing as f32)));
    let pad = ((far - near) * RANGE_SHARE).max(RANGE_PAD);
    let low = ((near - pad) / RANGE_SNAP).floor() * RANGE_SNAP;
    let high = ((far + pad) / RANGE_SNAP).ceil() * RANGE_SNAP;

    Axis { low, high, step: rounded((high - low) / RANGE_STEPS).max(RANGE_SNAP) }
}

fn spaced(kind: &Type<'_, '_>, axis: Axis, wide: f32) -> Axis {
    let mut axis = axis;

    loop {
        let room = (axis.step / (axis.high - axis.low)) as f32 * wide;
        let widest = axis.labels().iter().map(|label| kind.width(Weight::Regular, LABEL_SIZE, label)).fold(0.0, f32::max);

        if widest + LABEL_GAP <= room || axis.step >= axis.high - axis.low {
            return axis;
        }

        axis.step = wider(axis.step);
    }
}

struct Trace {
    wide: i32,
    tall: i32,
    floor: i32,
    low: Vec<f32>,
    high: Vec<f32>,
}

impl Trace {
    fn of(curve: &Curve, across: Axis, up: Axis, (wide, tall): (i32, i32), margin: i32) -> Self {
        let (wide, field, margin) = (wide * FINE, tall * FINE, margin * FINE);
        let spot = |column: i32| -> i32 {
            let range = across.low + (across.high - across.low) * f64::from(column) / f64::from(wide);

            (range * 4.0).floor() as i32
        };
        let height = |rate: f64| margin as f32 + ((1.0 - up.share(rate)) * f64::from(field - 1)) as f32;
        let mut low = Vec::with_capacity(wide as usize);
        let mut high = Vec::with_capacity(wide as usize);
        let mut last = curve.at(spot(0));

        for column in 0..wide {
            let (from, to) = (spot(column), spot(column + 1).max(spot(column) + 1));
            let (mut least, mut most) = (last, last);

            for position in from..to {
                last = curve.at(position);
                least = least.min(last);
                most = most.max(last);
            }

            low.push(height(least));
            high.push(height(most));
        }

        Self { wide, tall: field + margin * 2, floor: margin + field, low, high }
    }

    fn line(&self, reach: i32) -> Vec<u8> {
        let mut mask = vec![0u8; (self.wide * self.tall) as usize];

        for column in 0..self.wide {
            for shift in -reach..=reach {
                let near = column + shift;

                if near < 0 || near >= self.wide {
                    continue;
                }

                let lift = f64::from(reach * reach - shift * shift).sqrt() as f32;
                let top = (self.high[near as usize] - lift).round().max(0.0) as i32;
                let bottom = (self.low[near as usize] + lift).round().min((self.tall - 1) as f32) as i32;

                for row in top..=bottom {
                    mask[(row * self.wide + column) as usize] = 255;
                }
            }
        }

        mask
    }

    fn fill(&self) -> Vec<u8> {
        let mut mask = vec![0u8; (self.wide * self.tall) as usize];

        for column in 0..self.wide {
            for row in (self.high[column as usize].round().max(0.0) as i32)..self.floor {
                mask[(row * self.wide + column) as usize] = 255;
            }
        }

        mask
    }

    fn cover(&self, mask: &[u8], x: i32, y: i32) -> f32 {
        let mut held = 0u32;

        for row in 0..FINE {
            for column in 0..FINE {
                held += u32::from(mask[((y * FINE + row) * self.wide + x * FINE + column) as usize]);
            }
        }

        held as f32 / (255 * FINE * FINE) as f32
    }

    fn paint(&self, image: &mut RgbaImage, at: (i32, i32), reach: i32) {
        let (line, fill) = (self.line(reach), self.fill());

        for y in 0..self.tall / FINE {
            for x in 0..self.wide / FINE {
                let (left, top) = ((at.0 + x) as u32, (at.1 + y) as u32);

                if left >= image.width() || top >= image.height() {
                    continue;
                }

                let under = *image.get_pixel(left, top);
                let washed = mixed(COLOR_LINE, FILL_ALPHA * self.cover(&fill, x, y), under);

                image.put_pixel(left, top, mixed(COLOR_LINE, self.cover(&line, x, y), washed));
            }
        }
    }
}

struct Rack<'a> {
    targets: &'a [AbilityItem],
    groups: Vec<&'a [AbilityItem]>,
}

impl<'a> Rack<'a> {
    fn of(data: &'a GraphData) -> Self {
        Self { targets: &data.rows.targets, groups: data.rows.groups() }
    }

    fn run(held: usize) -> f32 {
        held as f32 * (ICON_SIZE + ICON_GAP_X) - ICON_GAP_X
    }

    fn width(&self) -> f32 {
        let icons: usize = self.groups.iter().map(|group| group.len()).sum();
        let split = self.groups.len().saturating_sub(1) as f32 * (SPLIT_GAP * 2.0 + RULE_THICKNESS - ICON_GAP_X);
        let widest = Self::run(icons.max(self.targets.len()).min(TRAITS_PER_ROW)).max(if icons > 0 { Self::run(icons) + split } else { 0.0 });

        if widest > 0.0 { CONTENT_PADDING * 2.0 + widest.min(Self::run(TRAITS_PER_ROW)) } else { 0.0 }
    }

    fn lines(&self, span: f32) -> Vec<Vec<(f32, Option<&'a AbilityItem>)>> {
        let mut lines: Vec<Vec<(f32, Option<&'a AbilityItem>)>> = self.targets.chunks(TRAITS_PER_ROW).map(|chunk| chunk.iter().enumerate().map(|(seat, item)| (seat as f32 * (ICON_SIZE + ICON_GAP_X), Some(item))).collect()).collect();
        let mut line: Vec<(f32, Option<&'a AbilityItem>)> = Vec::new();
        let mut at = 0.0;

        for group in &self.groups {
            let lead = SPLIT_GAP * 2.0 + RULE_THICKNESS - ICON_GAP_X;

            if !line.is_empty() && at + lead + Self::run(group.len()) > span + 0.5 {
                lines.push(std::mem::take(&mut line));
                at = 0.0;
            } else if !line.is_empty() {
                line.push((at - ICON_GAP_X + SPLIT_GAP, None));
                at += lead;
            }

            for item in *group {
                if at + ICON_SIZE > span + 0.5 && !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                    at = 0.0;
                }

                line.push((at, Some(item)));
                at += ICON_SIZE + ICON_GAP_X;
            }
        }

        if !line.is_empty() {
            lines.push(line);
        }

        lines
    }

    fn draw(&self, board: &mut Board, layers: &[SpriteSheet]) {
        let custom: HashMap<CustomIcon, RgbaImage> = custom_icons();
        let trait_lines = self.targets.chunks(TRAITS_PER_ROW).count();

        for (index, line) in self.lines(board.span()).into_iter().enumerate() {
            if index > 0 {
                board.advance(if index == trait_lines { ROW_GAP } else { ICON_GAP_Y });
            }

            for (at, held) in line {
                if let Some(item) = held {
                    board.stamp(&get_icon_image(item, layers, &custom, px(ICON_SIZE) as u32), (CONTENT_PADDING + at, board.top(), ICON_SIZE, ICON_SIZE));
                } else {
                    board.fill((CONTENT_PADDING + at, board.top() + SPLIT_INSET, RULE_THICKNESS, ICON_SIZE - SPLIT_INSET * 2.0), 0.0, COLOR_RULE);
                }
            }

            board.advance(ICON_SIZE);
        }
    }
}

fn upright(kind: &Type<'_, '_>, label: &str) -> RgbaImage {
    let (wide, tall) = (kind.width(Weight::Regular, LABEL_SIZE, label), Type::line(LABEL_SIZE));
    let mut patch = Board::bare(wide, tall);

    patch.fill((0.0, 0.0, wide, tall), 0.0, COLOR_INPUT);
    patch.write(kind, (0.0, 0.0), Weight::Regular, LABEL_SIZE, COLOR_TEXT_WEAK, label);

    imageops::rotate270(&imageops::crop_imm(&patch.image, 0, 0, px(wide).max(1) as u32, px(tall).max(1) as u32).to_image())
}

fn plot(board: &mut Board, kind: &Type<'_, '_>, curve: &Curve) {
    let (left, top, wide) = (CONTENT_PADDING, board.top(), board.span());
    let up = rates(curve.peak());
    let line = Type::line(LABEL_SIZE);
    let gutter = line + LABEL_GAP + up.labels().iter().map(|label| kind.width(Weight::Regular, LABEL_SIZE, label)).fold(0.0, f32::max) + LABEL_GAP;
    let foot = FOOT_GAP + line + TITLE_GAP + line;
    let tall = FRAME_PAD + CAP_HEIGHT + PLOT_HEIGHT + foot + FRAME_PAD;
    let field = (left + FRAME_PAD + gutter, top + FRAME_PAD + CAP_HEIGHT, wide - FRAME_PAD * 2.0 - gutter - LABEL_GAP, PLOT_HEIGHT);
    let across = spaced(kind, ranges(curve), field.2);
    let label_right = field.0 - LABEL_GAP;
    let written = |board: &mut Board, right: f32, band: (f32, f32), color: Rgba<u8>, label: &str| {
        board.middle(kind, (right - kind.width(Weight::Regular, LABEL_SIZE, label), band.0, band.1), Weight::Regular, LABEL_SIZE, color, label);
    };

    board.outline((left, top, wide, tall), RADIUS_MD, BORDER_WIDTH, COLOR_INPUT, COLOR_INPUT_BORDER);

    for tick in up.ticks() {
        let level = field.1 + field.3 * (1.0 - up.share(tick) as f32);
        let color = if tick == 0.0 { COLOR_FLOOR } else { COLOR_GRID };

        board.fill((field.0, level - GRID / 2.0, field.2, GRID), 0.0, color);
        written(board, label_right, (level - line / 2.0, line), COLOR_SUPERSCRIPT, &up.label(tick));
    }

    for tick in across.ticks() {
        let post = field.0 + field.2 * across.share(tick) as f32;
        let label = across.label(tick);
        let half = kind.width(Weight::Regular, LABEL_SIZE, &label) / 2.0;

        board.fill((post - GRID / 2.0, field.1, GRID, field.3 + NOTCH), 0.0, COLOR_GRID);
        written(board, (post + half).clamp(field.0 + half * 2.0, field.0 + field.2), (field.1 + field.3 + FOOT_GAP, line), COLOR_SUPERSCRIPT, &label);
    }

    board.stamp(&upright(kind, RATE_TITLE), (left + FRAME_PAD, field.1, line, field.3));
    written(board, field.0 + (field.2 + kind.width(Weight::Regular, LABEL_SIZE, RANGE_TITLE)) / 2.0, (field.1 + field.3 + FOOT_GAP + line + TITLE_GAP, line), COLOR_TEXT_WEAK, RANGE_TITLE);

    let stand = f64::from(range_of(curve.standing.saturating_mul(4)));
    let post = field.0 + field.2 * across.share(stand) as f32;
    let mut dash = field.1;

    while dash < field.1 + field.3 {
        board.fill((post - GRID / 2.0, dash, GRID, DASH.min(field.1 + field.3 - dash)), 0.0, COLOR_TEXT_WEAK);
        dash += DASH * 2.0;
    }

    let stood = curve.standing.to_string();
    let half = kind.width(Weight::Regular, LABEL_SIZE, &stood) / 2.0;

    written(board, (post + half).clamp(field.0 + half * 2.0, field.0 + field.2), (top + FRAME_PAD, CAP_HEIGHT - LABEL_GAP), COLOR_TEXT, &stood);

    let size = (px(field.0 + field.2) - px(field.0), px(field.1 + field.3) - px(field.1));
    let margin = px(STROKE);

    Trace::of(curve, across, up, size, margin).paint(&mut board.image, (px(field.0), px(field.1) - margin), px(STROKE) * FINE / 2);
    board.advance(tall);
}

pub fn build_graph_image(priority: &[String], layers: &[SpriteSheet], data: &GraphData, fonts: &PageFonts<'_>) -> Result<RgbaImage, String> {
    let faces = Faces::load(&fonts.text)?;
    let strong = Faces::strong(&fonts.text)?;
    let lettered = strong.as_ref().unwrap_or(&faces);
    let bold = Glyphs::bold(fonts.bold)?;
    let font = faces.named(priority, &data.head.name);
    let kind = Type::of(&faces, strong.as_ref(), font, &bold);
    let head = Head::load(data.head.icon.as_ref());
    let rack = Rack::of(data);
    let tagged = faces.worded(font, &data.tag);
    let width = MIN_WIDTH.max(head.width() + tag_width(tagged, &data.tag)).max(rack.width());
    let title = Title { faces: lettered, spoken: lettered.named(priority, &data.head.name), words: &faces, name: &data.head.name, id: &data.head.id_str, top: data.head.top.as_ref().map(|(label, value)| (label.as_str(), value.as_str())) };
    let mut board = Board::open(width, CANVAS_ROWS, &head, font, &title);
    let room = board.tag(tagged, &data.tag, TAG_LINES);

    board.orbs(&data.orbs, room);
    plot(&mut board, &kind, &data.curve);

    if rack.width() > 0.0 {
        board.advance(SECTION_GAP);
        rack.draw(&mut board, layers);
    }

    Ok(board.close())
}

#[cfg(test)]
mod tests {
    use codex::combat::Identity;

    use crate::systems::combat::Mark;

    use super::*;

    // An axis ends on a round number at or past what it holds, so the line is never cut off.
    #[test]
    fn axes_round_up_to_whole_steps() {
        assert_eq!(rates(4321.0), Axis { low: 0.0, high: 5000.0, step: 1000.0 });
        assert_eq!(rates(5000.0), Axis { low: 0.0, high: 5000.0, step: 1000.0 });
        assert_eq!(rates(123_456.0), Axis { low: 0.0, high: 150_000.0, step: 50_000.0 });
        assert_eq!(rates(0.15).labels(), ["0", "0.05", "0.1", "0.15"]);
        assert_eq!(rates(0.0).high, 10.0);
        assert_eq!(rates(4321.0).labels(), ["0", "1000", "2000", "3000", "4000", "5000"]);
    }

    // Groups share a line with a rule between them, and a group that does not fit moves down whole.
    #[test]
    fn a_group_that_does_not_fit_wraps_whole() {
        let item = AbilityItem { identity: Identity::CriticalHit, icon_id: None, text: String::new(), columns: None, custom_icon: CustomIcon::None, border_id: None, mark: Mark::None, dimmed: false, switchable: false };
        let (short, long) = (vec![item.clone(); 3], vec![item.clone(); 6]);
        let read = |rack: &Rack<'_>| rack.lines(Rack::run(TRAITS_PER_ROW)).iter().map(|line| (line.iter().filter(|(_, held)| held.is_some()).count(), line.iter().filter(|(_, held)| held.is_none()).count())).collect::<Vec<_>>();

        assert_eq!(read(&Rack { targets: &[], groups: vec![&short, &short, &short] }), [(9, 2)]);
        assert_eq!(read(&Rack { targets: &[], groups: vec![&short, &long, &short, &long] }), [(9, 1), (9, 1)]);
        assert_eq!(read(&Rack { targets: &long, groups: vec![&long, &long] }), [(6, 0), (6, 0), (6, 0)]);
        assert!(Rack { targets: &[], groups: vec![&short, &short] }.width() <= CONTENT_PADDING * 2.0 + Rack::run(TRAITS_PER_ROW));
    }

    // The range axis runs 50 to 100 past both ends of what the unit reaches, on multiples of 50.
    #[test]
    fn the_range_axis_pads_both_ends() {
        let melee = Curve { start: 0, rates: vec![1.0; 561], standing: 140 };
        let wave = Curve { start: -269, rates: vec![1.0; 2400], standing: 150 };

        assert_eq!(ranges(&melee), Axis { low: -50.0, high: 200.0, step: 50.0 });
        assert_eq!(ranges(&wave), Axis { low: -150.0, high: 600.0, step: 100.0 });
        assert_eq!(ranges(&wave).ticks(), [-100.0, 0.0, 100.0, 200.0, 300.0, 400.0, 500.0, 600.0]);
    }
}
