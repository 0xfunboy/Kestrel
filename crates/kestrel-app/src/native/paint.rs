//! All layout is in physical pixels. Only pen widths, fonts and the lens
//! scale with DPI. The hotspot itself is never shifted to fit a display.

use super::Command;
use kestrel_protocol::{AvatarState, DisplayInfo, OverlayMark};
use std::f32::consts::FRAC_PI_2;
use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path,
    PathBuilder, Pixmap, PixmapPaint, Point, RadialGradient, Shader, SpreadMode, Stroke, Transform,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Screen {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    dpi: i32,
}

impl Screen {
    pub fn from_display(d: &DisplayInfo) -> Option<Self> {
        let w = i32::try_from(d.width).ok()?;
        let h = i32::try_from(d.height).ok()?;
        if w <= 0 || h <= 0 || !d.scale.is_finite() {
            return None;
        }
        d.origin_x.checked_add(w)?;
        d.origin_y.checked_add(h)?;
        Some(Self {
            x: d.origin_x,
            y: d.origin_y,
            w,
            h,
            dpi: (d.scale * 96.).round().clamp(72., 768.) as i32,
        })
    }

    fn scale(self) -> f32 {
        self.dpi as f32 / 96.
    }

    fn local(self, (x, y): (i32, i32)) -> Option<(i32, i32)> {
        let x = x.checked_sub(self.x)?;
        let y = y.checked_sub(self.y)?;
        ((0..self.w).contains(&x) && (0..self.h).contains(&y)).then_some((x, y))
    }
}

fn pixel(x: f64, y: f64) -> Option<(i32, i32)> {
    (x.is_finite() && y.is_finite()).then_some((x.round() as i32, y.round() as i32))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Blue,
    Gold,
    Aqua,
    Violet,
    Rose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Lens {
    tone: Tone,
    fixed: bool,
    guide: bool,
    level: u8,
}

impl Lens {
    fn target(confirm: bool) -> Self {
        Self {
            tone: if confirm { Tone::Gold } else { Tone::Blue },
            fixed: true,
            guide: false,
            level: 0,
        }
    }

    fn cursor(phase: AvatarState, voice: u8) -> Self {
        let tone = match phase {
            AvatarState::Listening | AvatarState::Done => Tone::Aqua,
            AvatarState::Thinking => Tone::Violet,
            AvatarState::Error => Tone::Rose,
            _ => Tone::Blue,
        };
        Self {
            tone,
            fixed: false,
            guide: false,
            level: if phase == AvatarState::Listening {
                voice
            } else {
                0
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Frame {
    #[default]
    Hidden,
    Reticle(Screen, Lens, i32, i32),
    Guide(Screen, u64),
}

#[derive(Default)]
pub(super) struct Scene {
    screen: Option<Screen>,
    phase: AvatarState,
    cursor: Option<(i32, i32)>,
    target: Option<(i32, i32)>,
    level: u8,
    pub marks: Vec<OverlayMark>,
    revision: u64,
}

impl Scene {
    pub fn update(&mut self, command: Command) {
        match command {
            Command::Display(display) => {
                let screen = Screen::from_display(&display);
                if self.screen != screen {
                    self.target = None;
                    self.marks.clear();
                    self.screen = screen;
                }
            }
            Command::Avatar(phase) => {
                self.phase = phase;
                if phase != AvatarState::Listening {
                    self.level = 0;
                }
                if !matches!(phase, AvatarState::Working | AvatarState::WaitingConfirm) {
                    self.target = None;
                }
            }
            Command::Cursor(p) => self.cursor = p,
            Command::Target(x, y) => self.target = pixel(x, y),
            Command::Mic(level) if level.is_finite() && self.phase == AvatarState::Listening => {
                self.level = (level.clamp(0., 1.) * 3.).round() as u8;
            }
            Command::Mark(mark) => {
                self.revision = self.revision.wrapping_add(1);
                match &mark {
                    OverlayMark::Clear => {
                        self.marks.clear();
                        return;
                    }
                    OverlayMark::Circle { r, .. } if !r.is_finite() || *r <= 0. => return,
                    OverlayMark::Point { x, y, .. }
                        if self.phase != AvatarState::WaitingConfirm
                            && self.target == pixel(*x, *y) =>
                    {
                        self.target = None
                    }
                    _ => {}
                }
                if self.marks.len() == 24 {
                    self.marks.remove(0);
                }
                self.marks.push(mark);
            }
            _ => {}
        }
    }

    pub fn frame(&self) -> Frame {
        let Some(screen) = self.screen else {
            return Frame::Hidden;
        };
        let waiting = self.phase == AvatarState::WaitingConfirm;
        let (position, lens) = if waiting || self.target.is_some() {
            (self.target, Lens::target(waiting))
        } else if !self.marks.is_empty() {
            return Frame::Guide(screen, self.revision);
        } else {
            (self.cursor, Lens::cursor(self.phase, self.level))
        };
        match position.and_then(|p| screen.local(p)) {
            Some((x, y)) => Frame::Reticle(screen, lens, x, y),
            None => Frame::Hidden,
        }
    }
}

fn rgb(color: u32, alpha: u8) -> Color {
    let [_, r, g, b] = color.to_be_bytes();
    Color::from_rgba8(r, g, b, alpha)
}

fn paint(shader: Shader<'static>) -> Paint<'static> {
    Paint {
        shader,
        anti_alias: true,
        ..Paint::default()
    }
}

fn solid(color: u32, alpha: u8) -> Paint<'static> {
    paint(Shader::SolidColor(rgb(color, alpha)))
}

fn stroke(canvas: &mut Pixmap, path: &Path, width: f32, ink: &Paint<'_>, transform: Transform) {
    let line = Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    canvas.stroke_path(path, ink, &line, transform, None);
}

fn arc(radius: f32, start: f32, end: f32) -> Path {
    let mut path = PathBuilder::new();
    path.move_to(radius * start.cos(), radius * start.sin());
    for step in 1..=16 {
        let t = start + (end - start) * step as f32 / 16.;
        path.line_to(radius * t.cos(), radius * t.sin());
    }
    path.finish().unwrap()
}

pub(super) fn lens(screen: Screen, style: Lens) -> Pixmap {
    let [light, deep, shine, edge] = match style.tone {
        Tone::Blue => [0x36cdff, 0x2375fa, 0xb8ffff, 0x042751],
        Tone::Gold => [0xffbf35, 0xe67512, 0xfff4af, 0x572400],
        Tone::Aqua => [0x43f1cb, 0x0292be, 0xc5fffa, 0x004248],
        Tone::Violet => [0xae96ff, 0x5262e4, 0xe1ddff, 0x271850],
        Tone::Rose => [0xff8199, 0xcb3565, 0xffe4ea, 0x51122a],
    };
    let scale = screen.scale();
    let half = (29. * scale).round();
    let size = half as u32 * 2 + 1;
    let mut image = Pixmap::new(size, size).unwrap();
    let center = half + 0.5;
    let transform = Transform::from_row(scale, 0., 0., scale, center, center);
    let radius = if style.fixed { 15. } else { 11. };
    let outer = radius + 14.;
    let origin = Point::from_xy(0., 0.);
    let halo = RadialGradient::new(
        origin,
        origin,
        outer,
        vec![
            GradientStop::new(6. / outer, rgb(light, 0)),
            GradientStop::new(radius / outer, rgb(light, 168)),
            GradientStop::new((radius + 3.5) / outer, rgb(light, 72 + 26 * style.level)),
            GradientStop::new((radius + 7.) / outer, rgb(deep, 30 + 20 * style.level)),
            GradientStop::new(1., rgb(deep, 0)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap();
    let circle = |r| PathBuilder::from_circle(0., 0., r).unwrap();
    image.fill_path(
        &circle(outer),
        &paint(halo),
        FillRule::Winding,
        transform,
        None,
    );
    let glass = LinearGradient::new(
        Point::from_xy(-5., -radius),
        Point::from_xy(5., radius),
        [
            (0., 0xffffff),
            (0.19, shine),
            (0.42, light),
            (0.70, deep),
            (0.95, light),
            (1., shine),
        ]
        .into_iter()
        .map(|(stop, c)| GradientStop::new(stop, rgb(c, 255)))
        .collect(),
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap();
    let mut line = |p: &Path, w, ink: Paint<'static>| stroke(&mut image, p, w, &ink, transform);
    let ring = circle(radius);
    line(&ring, 4., solid(edge, 204));
    line(&ring, 2.6, paint(glass));
    line(&circle(radius + 1.), 0.7, solid(shine, 217));
    line(&arc(radius + 0.1, 3.64, 4.35), 1.2, solid(0xffffff, 255));
    line(&arc(radius - 0.55, 0.48, 1.22), 0.9, solid(shine, 223));
    for side in 0..4 {
        let a = side as f32 * FRAC_PI_2;
        if style.fixed && !style.guide {
            let segment = arc(radius + 4.5, a + 0.46, a + 1.11);
            line(&segment, 2.7, solid(edge, 176));
            line(&segment, 1.5, solid(shine, 255));
        }
        let (from, to) = if style.fixed { (8.5, 21.) } else { (7.5, 16.) };
        let tick = |end: f32| {
            let mut p = PathBuilder::new();
            p.move_to(from * a.cos(), from * a.sin());
            p.line_to(end * a.cos(), end * a.sin());
            p.finish().unwrap()
        };
        let bar = tick(to);
        line(&bar, 3.2, solid(edge, 235));
        line(&bar, 1.65, solid(light, 255));
        line(&tick(12.), 1.05, solid(0xffffff, 255));
    }
    image
}

fn rounded(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    if w <= 0. || h <= 0. {
        return None;
    }
    let r = radius.min(w / 2.).min(h / 2.);
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(x + w - r, y);
    p.quad_to(x + w, y, x + w, y + r);
    p.line_to(x + w, y + h - r);
    p.quad_to(x + w, y + h, x + w - r, y + h);
    p.line_to(x + r, y + h);
    p.quad_to(x, y + h, x, y + h - r);
    p.line_to(x, y + r);
    p.quad_to(x, y, x + r, y);
    p.close();
    p.finish()
}

fn shape(screen: Screen, mark: &OverlayMark) -> Option<Path> {
    let px = |x: f64| (x.round() - screen.x as f64) as f32 + 0.5;
    let py = |y: f64| (y.round() - screen.y as f64) as f32 + 0.5;
    match *mark {
        OverlayMark::Circle { x, y, r } => PathBuilder::from_circle(px(x), py(y), r as f32),
        OverlayMark::Highlight { x, y, w, h } => rounded(
            (x - screen.x as f64) as f32,
            (y - screen.y as f64) as f32,
            w as f32,
            h as f32,
            8. * screen.scale(),
        ),
        OverlayMark::Arrow { x1, y1, x2, y2 } => {
            let mut p = PathBuilder::new();
            let (x, y) = (px(x2), py(y2));
            let a = (y2 - y1).atan2(x2 - x1) as f32;
            let size = 16. * screen.scale();
            p.move_to(px(x1), py(y1));
            p.line_to(x, y);
            for delta in [-0.45, 0.45] {
                p.move_to(x, y);
                p.line_to(x - size * (a + delta).cos(), y - size * (a + delta).sin());
            }
            p.finish()
        }
        _ => None,
    }
}

fn label(screen: Screen, x: i32, y: i32, text: &str) -> Option<(i32, i32, Pixmap)> {
    let extent = |n: f32| (n * screen.scale()).round() as i32;
    let pad = extent(10.);
    let gap = extent(30.);
    let height = extent(28.);
    let right = x < screen.w / 2;
    let available = (if right { screen.w - x } else { x }) - gap - 2 * pad - extent(4.);
    if available < extent(8.) {
        return None;
    }
    let glyphs = super::layer::glyphs(text, extent(13.), available.min(extent(420.)), height)?;
    let width = glyphs.width() as i32 + 2 * pad;
    let mut img = Pixmap::new(width as u32, height as u32)?;
    let back = rounded(
        0.5,
        0.5,
        width as f32 - 1.,
        height as f32 - 1.,
        7. * screen.scale(),
    )?;
    let gradient = LinearGradient::new(
        Point::from_xy(0., 0.),
        Point::from_xy(0., height as f32),
        vec![
            GradientStop::new(0., rgb(0x224867, 238)),
            GradientStop::new(1., rgb(0x101c2f, 245)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )?;
    img.fill_path(
        &back,
        &paint(gradient),
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    stroke(
        &mut img,
        &back,
        screen.scale(),
        &solid(0x85e0ff, 173),
        Transform::identity(),
    );
    img.draw_pixmap(
        pad,
        0,
        glyphs.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    let left = if right { x + gap } else { x - gap - width };
    Some((
        left,
        (y - height / 2).clamp(0, (screen.h - height).max(0)),
        img,
    ))
}

/// Bound the static guide to the union of the visible marks and labels.
/// Coordinates stay display-relative until the final integer translation.
pub(super) fn guide(screen: Screen, marks: &[OverlayMark]) -> Option<(i32, i32, Pixmap)> {
    let scale = screen.scale();
    let half = (29. * scale).round() as i32;
    let mut paths = Vec::new();
    let mut points = Vec::<(i32, i32)>::new();
    let mut labels = Vec::new();
    let (mut left, mut top, mut right, mut bottom) = (screen.w, screen.h, 0, 0);
    let mut include = |x: i32, y: i32, r: i32, b: i32| {
        if x < screen.w && y < screen.h && r > 0 && b > 0 {
            left = left.min(x.max(0));
            top = top.min(y.max(0));
            right = right.max(r.min(screen.w));
            bottom = bottom.max(b.min(screen.h));
        }
    };
    for mark in marks {
        if let Some(path) = shape(screen, mark) {
            let b = path.bounds();
            let pad = 4. * scale;
            include(
                (b.left() - pad).floor() as i32,
                (b.top() - pad).floor() as i32,
                (b.right() + pad).ceil() as i32,
                (b.bottom() + pad).ceil() as i32,
            );
            paths.push((path, matches!(mark, OverlayMark::Highlight { .. })));
        }
    }
    for mark in marks.iter().rev() {
        let OverlayMark::Point { x, y, label: text } = mark else {
            continue;
        };
        let Some((x, y)) = pixel(*x, *y).and_then(|p| screen.local(p)) else {
            continue;
        };
        if points
            .iter()
            .any(|&(a, b)| ((a - x) as f32).hypot((b - y) as f32) < 58. * scale)
        {
            continue;
        }
        points.push((x, y));
        include(x - half, y - half, x + half + 1, y + half + 1);
        if let Some((x, y, sprite)) = text.as_deref().and_then(|s| label(screen, x, y, s)) {
            include(x, y, x + sprite.width() as i32, y + sprite.height() as i32);
            labels.push((x, y, sprite));
        }
    }
    let (w, h) = (right - left, bottom - top);
    if w <= 0 || h <= 0 || i64::from(w) * i64::from(h) > 64 * 1024 * 1024 {
        return None;
    }
    let mut image = Pixmap::new(w as u32, h as u32)?;
    let shift = Transform::from_translate(-left as f32, -top as f32);
    for (path, fill) in paths {
        if fill {
            image.fill_path(&path, &solid(0x38bdf8, 38), FillRule::Winding, shift, None);
        }
        stroke(&mut image, &path, 5. * scale, &solid(0x071827, 255), shift);
        stroke(&mut image, &path, 2.5 * scale, &solid(0x48d2ff, 255), shift);
    }
    for (x, y, sprite) in labels {
        image.draw_pixmap(
            x - left,
            y - top,
            sprite.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    if !points.is_empty() {
        // Source replaces underlying annotations, including the transparent aperture.
        let sprite = lens(
            screen,
            Lens {
                guide: true,
                ..Lens::target(false)
            },
        );
        let replace = PixmapPaint {
            blend_mode: BlendMode::Source,
            ..PixmapPaint::default()
        };
        for (x, y) in points {
            image.draw_pixmap(
                x - half - left,
                y - half - top,
                sprite.as_ref(),
                &replace,
                Transform::identity(),
                None,
            );
        }
    }
    Some((left, top, image))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(scale: f64) -> DisplayInfo {
        DisplayInfo {
            id: 2,
            primary: false,
            origin_x: -1920,
            origin_y: -240,
            width: 1920,
            height: 1080,
            scale,
        }
    }

    #[test]
    #[ignore = "regenerates docs/assets/overlay.png using synthetic backgrounds and native sprites"]
    fn render_documentation_gallery() {
        let screen = Screen::from_display(&display(2.)).unwrap();
        let mut gallery = Pixmap::new(1282, 674).unwrap();
        gallery.fill(Color::WHITE);
        gallery.fill_rect(
            tiny_skia::Rect::from_xywh(0., 370., 1282., 304.).unwrap(),
            &solid(0x101827, 255),
            Transform::identity(),
            None,
        );
        let states = [
            ("Cursor", Lens::cursor(AvatarState::Idle, 0)),
            ("Listening", Lens::cursor(AvatarState::Listening, 3)),
            ("Target", Lens::target(false)),
            ("Confirmation", Lens::target(true)),
        ];
        for (index, (heading, style)) in states.into_iter().enumerate() {
            let x = 161 + 320 * index as i32;
            let mut draw = |y: i32, pixels: &Pixmap| {
                gallery.draw_pixmap(
                    x - pixels.width() as i32 / 2,
                    y - pixels.height() as i32 / 2,
                    pixels.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            };
            let mut text = super::super::layer::glyphs(heading, 28, 300, 58).unwrap();
            for [r, g, b, a] in text.data_mut().as_chunks_mut::<4>().0 {
                let channel = |value: u16| (u16::from(*a) * value / 255) as u8;
                (*r, *g, *b) = (channel(9), channel(35), channel(61));
            }
            draw(58, &text);
            let reticle = lens(screen, style);
            draw(218, &reticle);
            draw(522, &reticle);
        }
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/assets/overlay.png");
        image::save_buffer(
            path,
            gallery.data(),
            gallery.width(),
            gallery.height(),
            image::ColorType::Rgba8,
        )
        .unwrap();
    }

    #[test]
    fn transparent_aperture_is_pixel_centered_for_every_tone_and_dpi() {
        for dpi in [1., 1.25, 1.5, 1.75, 2., 2.5] {
            let screen = Screen::from_display(&display(dpi)).unwrap();
            for kind in [
                Lens::target(false),
                Lens::target(true),
                Lens::cursor(AvatarState::Idle, 0),
                Lens::cursor(AvatarState::Listening, 3),
                Lens::cursor(AvatarState::Thinking, 0),
                Lens::cursor(AvatarState::Error, 0),
            ] {
                let sprite = lens(screen, kind);
                let half = sprite.width() / 2;
                let delta = (dpi * 12.).round() as u32;
                assert_eq!(sprite.width(), 2 * half + 1);
                assert_eq!(sprite.pixel(half, half).unwrap().alpha(), 0);
                for (x, y) in [
                    (half - delta, half),
                    (half + delta, half),
                    (half, half + delta),
                    (half, half - delta),
                ] {
                    assert!(sprite.pixel(x, y).unwrap().alpha() > 160);
                }
            }
        }
    }

    #[test]
    fn keyboard_prompts_hide_cursor_and_point_uses_negative_half_pixel_rounding() {
        let mut scene = Scene::default();
        let d = display(1.25);
        let screen = Screen::from_display(&d).unwrap();
        scene.update(Command::Display(d));
        scene.update(Command::Cursor(Some((-1, 839))));
        assert!(matches!(scene.frame(), Frame::Reticle(_, _, 1919, 1079)));
        scene.update(Command::Avatar(AvatarState::WaitingConfirm));
        assert_eq!(scene.frame(), Frame::Hidden);
        scene.update(Command::Target(-1919.5, -239.5));
        assert_eq!(
            scene.frame(),
            Frame::Reticle(screen, Lens::target(true), 0, 0)
        );
        scene.update(Command::Avatar(AvatarState::Idle));
        scene.update(Command::Cursor(Some((0, 839))));
        assert_eq!(scene.frame(), Frame::Hidden);
    }

    #[test]
    fn guide_overrides_shapes_at_hotspot_without_repainting_on_motion() {
        let mut scene = Scene::default();
        scene.update(Command::Display(display(1.5)));
        for mark in [
            OverlayMark::Highlight {
                x: -1720.,
                y: -190.,
                w: 240.,
                h: 120.,
            },
            OverlayMark::Circle {
                x: -1600.,
                y: -120.,
                r: 35.,
            },
            OverlayMark::Arrow {
                x1: -1700.,
                y1: -120.,
                x2: -1600.,
                y2: -120.,
            },
            OverlayMark::Point {
                x: -1600.,
                y: -120.,
                label: Some("Vérifica · Save & Close".into()),
            },
        ] {
            scene.update(Command::Mark(mark));
        }
        let frame = scene.frame();
        let Frame::Guide(screen, _) = frame else {
            panic!()
        };
        scene.update(Command::Cursor(Some((-1400, 320))));
        assert_eq!(scene.frame(), frame);
        let (x, y, img) = guide(screen, &scene.marks).unwrap();
        assert_eq!(
            img.pixel((320 - x) as u32, (120 - y) as u32)
                .unwrap()
                .alpha(),
            0
        );
        assert!(img.width() < 720 && img.height() < 200);
        assert!(
            img.pixel((420 - x) as u32, (120 - y) as u32)
                .unwrap()
                .alpha()
                > 200
        );
        scene.update(Command::Mark(OverlayMark::Clear));
        assert!(matches!(scene.frame(), Frame::Reticle(_, _, 520, 560)));
    }
}
