use crate::platform::wide;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::{Gdi::*, GdiPlus as gp};
use windows_sys::core::w;

pub type Color = u32;
pub const BACKGROUND: Color = 0x101010;
pub const PANEL: Color = 0x1d1d1d;
pub const HOVER: Color = 0x292929;
pub const CAP: Color = 0x363636;
pub const EDGE: Color = 0x505050;
pub const TEXT: Color = 0xfafafa;
pub const MUTED: Color = 0xcecece;
pub const ACCENT: Color = 0xffdb4d;
pub const WARNING: Color = 0xffc2b9;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn inset(self, n: f32) -> Self {
        Self::new(
            self.x + n,
            self.y + n,
            self.width - 2. * n,
            self.height - 2. * n,
        )
    }

    pub fn pixels(self, scale: f32) -> RECT {
        RECT {
            left: (self.x * scale).round() as i32,
            top: (self.y * scale).round() as i32,
            right: ((self.x + self.width) * scale).round() as i32,
            bottom: ((self.y + self.height) * scale).round() as i32,
        }
    }
}

pub struct Graphics(usize);

impl Graphics {
    pub fn start() -> Result<Self, String> {
        let options = gp::GdiplusStartupInput {
            GdiplusVersion: 1,
            SuppressExternalCodecs: 1,
            ..Default::default()
        };
        let mut token = 0;
        if unsafe { gp::GdiplusStartup(&mut token, &options, null_mut()) } != gp::Ok {
            return Err("Не удалось запустить графику Windows.".into());
        }
        Ok(Self(token))
    }
}

impl Drop for Graphics {
    fn drop(&mut self) {
        unsafe {
            gp::GdiplusShutdown(self.0);
        }
    }
}

#[derive(Clone, Copy)]
pub enum Face {
    Small,
    Strong,
    Body,
    Section,
    Title,
}

pub struct Fonts {
    fonts: [HFONT; 5],
    scale: f32,
}

impl Fonts {
    pub fn new(scale: f32) -> Self {
        let fonts = [(14., 400), (14., 600), (16., 600), (20., 600), (28., 700)].map(
            |(height, weight)| unsafe {
                CreateFontW(
                    -(height * scale).round() as i32,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET.into(),
                    OUT_TT_PRECIS.into(),
                    CLIP_DEFAULT_PRECIS.into(),
                    CLEARTYPE_QUALITY.into(),
                    DEFAULT_PITCH.into(),
                    w!("Segoe UI"),
                )
            },
        );
        Self { fonts, scale }
    }

    pub fn width(&self, dc: HDC, face: Face, text: &str) -> f32 {
        let text = wide(text);
        let mut size = SIZE::default();
        unsafe {
            let old = SelectObject(dc, self.fonts[face as usize]);
            GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32 - 1, &mut size);
            SelectObject(dc, old);
        }
        (size.cx as f32 / self.scale).ceil()
    }

    pub fn height(&self, dc: HDC, text: &str, width: f32) -> f32 {
        if text.is_empty() {
            return 0.;
        }
        let mut rect = Area::new(0., 0., width, 0.).pixels(self.scale);
        let text = wide(text);
        unsafe {
            let old = SelectObject(dc, self.fonts[Face::Small as usize]);
            DrawTextW(
                dc,
                text.as_ptr(),
                -1,
                &mut rect,
                DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
            );
            SelectObject(dc, old);
        }
        (rect.bottom as f32 / self.scale).ceil() + 2.
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for font in self.fonts {
            unsafe {
                DeleteObject(font);
            }
        }
    }
}

pub struct Path(*mut gp::GpPath);

impl Path {
    pub fn new() -> Self {
        let mut path = null_mut();
        unsafe {
            gp::GdipCreatePath(gp::FillModeWinding, &mut path);
        }
        Self(path)
    }

    pub fn line(&self, a: (f32, f32), b: (f32, f32)) {
        unsafe {
            gp::GdipAddPathLine(self.0, a.0, a.1, b.0, b.1);
        }
    }

    pub fn curve(&self, a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32)) {
        unsafe {
            gp::GdipAddPathBezier(self.0, a.0, a.1, b.0, b.1, c.0, c.1, d.0, d.1);
        }
    }

    fn rounded(area: Area, r: f32) -> Self {
        let path = Self::new();
        let d = (2. * r).min(area.width).min(area.height);
        let (x, y) = (area.x, area.y);
        let (right, bottom) = (x + area.width - d, y + area.height - d);
        for (x, y, start) in [
            (x, y, 180.),
            (right, y, 270.),
            (right, bottom, 0.),
            (x, bottom, 90.),
        ] {
            unsafe {
                gp::GdipAddPathArc(path.0, x, y, d, d, start, 90.);
            }
        }
        unsafe {
            gp::GdipClosePathFigure(path.0);
        }
        path
    }
}

impl Drop for Path {
    fn drop(&mut self) {
        unsafe {
            gp::GdipDeletePath(self.0);
        }
    }
}

pub struct Canvas<'a> {
    graphics: *mut gp::GpGraphics,
    brush: *mut gp::GpSolidFill,
    fonts: &'a Fonts,
}

impl Canvas<'_> {
    pub fn render(target: HDC, w: i32, h: i32, fonts: &Fonts, draw: impl FnOnce(&Canvas<'_>)) {
        if target.is_null() || w <= 0 || h <= 0 {
            return;
        }
        unsafe {
            let dc = CreateCompatibleDC(target);
            let bitmap = CreateCompatibleBitmap(target, w, h);
            if !dc.is_null() && !bitmap.is_null() {
                let old = SelectObject(dc, bitmap);
                let mut graphics = null_mut();
                let mut brush = null_mut();
                if gp::GdipCreateFromHDC(dc, &mut graphics) == gp::Ok {
                    gp::GdipCreateSolidFill(0, &mut brush);
                    gp::GdipSetPageUnit(graphics, gp::UnitPixel);
                    gp::GdipSetSmoothingMode(graphics, gp::SmoothingModeAntiAlias);
                    gp::GdipSetPixelOffsetMode(graphics, gp::PixelOffsetModeHalf);
                    gp::GdipScaleWorldTransform(
                        graphics,
                        fonts.scale,
                        fonts.scale,
                        gp::MatrixOrderAppend,
                    );
                    draw(&Canvas {
                        graphics,
                        brush,
                        fonts,
                    });
                    gp::GdipDeleteBrush(brush.cast());
                    gp::GdipDeleteGraphics(graphics);
                    BitBlt(target, 0, 0, w, h, dc, 0, 0, SRCCOPY);
                }
                SelectObject(dc, old);
            }
            DeleteObject(bitmap);
            DeleteDC(dc);
        }
    }

    pub fn clear(&self, color: Color) {
        unsafe {
            gp::GdipGraphicsClear(self.graphics, 0xff000000 | color);
        }
    }

    fn brush(&self, color: Color) -> *mut gp::GpBrush {
        unsafe {
            gp::GdipSetSolidFillColor(self.brush, 0xff000000 | color);
        }
        self.brush.cast()
    }

    pub fn fill(&self, path: &Path, color: Color) {
        unsafe {
            gp::GdipFillPath(self.graphics, self.brush(color), path.0);
        }
    }

    pub fn rect(&self, area: Area, r: f32, color: Color) {
        if r > 0. {
            self.fill(&Path::rounded(area, r), color);
        } else {
            unsafe {
                gp::GdipFillRectangle(
                    self.graphics,
                    self.brush(color),
                    area.x,
                    area.y,
                    area.width,
                    area.height,
                );
            }
        }
    }

    pub fn circle(&self, x: f32, y: f32, d: f32, color: Color) {
        unsafe {
            gp::GdipFillEllipse(self.graphics, self.brush(color), x, y, d, d);
        }
    }

    fn stroke(&self, color: Color, width: f32, draw: impl FnOnce(*mut gp::GpPen)) {
        let mut pen = null_mut();
        unsafe {
            if gp::GdipCreatePen1(
                0xff000000 | color,
                width * self.fonts.scale,
                gp::UnitPixel,
                &mut pen,
            ) != gp::Ok
            {
                return;
            }
            gp::GdipSetPenLineCap197819(pen, gp::LineCapRound, gp::LineCapRound, gp::DashCapRound);
            gp::GdipSetPenLineJoin(pen, gp::LineJoinRound);
            draw(pen);
            gp::GdipDeletePen(pen);
        }
    }

    pub fn outline(&self, area: Area, r: f32, color: Color, width: f32) {
        let path = Path::rounded(area, r);
        self.stroke(color, width, |pen| unsafe {
            gp::GdipDrawPath(self.graphics, pen, path.0);
        });
    }

    pub fn line<const N: usize>(&self, points: [(f32, f32); N], color: Color, width: f32) {
        let points = points.map(|(x, y)| gp::PointF { X: x, Y: y });
        self.stroke(color, width, |pen| unsafe {
            gp::GdipDrawLines(self.graphics, pen, points.as_ptr(), N as i32);
        });
    }

    pub fn text(&self, text: &str, area: Area, face: Face, color: Color, align: u32) {
        let mut dc = null_mut();
        let mut rect = area.pixels(self.fonts.scale);
        let value = wide(text);
        let flags = align
            | DT_NOPREFIX
            | if align & DT_WORDBREAK == 0 {
                DT_SINGLELINE | DT_VCENTER
            } else {
                0
            };
        unsafe {
            if gp::GdipGetDC(self.graphics, &mut dc) != gp::Ok {
                return;
            }
            let old = SelectObject(dc, self.fonts.fonts[face as usize]);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, color.swap_bytes() >> 8);
            DrawTextW(dc, value.as_ptr(), -1, &mut rect, flags);
            SelectObject(dc, old);
            gp::GdipReleaseDC(self.graphics, dc);
        }
    }
}
