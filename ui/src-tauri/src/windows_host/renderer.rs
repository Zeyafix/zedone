#![allow(unsafe_code)]

use std::time::Instant;

use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct2D::{
                Common::{
                    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F,
                    D2D1_PIXEL_FORMAT,
                },
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED,
                D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
                D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE, D2D1CreateFactory, ID2D1Factory,
                ID2D1HwndRenderTarget, ID2D1SolidColorBrush,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_ALIGNMENT_CENTER,
                DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TRIMMING,
                DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
                DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
            },
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
        },
    },
    core::{HSTRING, Result},
};
use windows_numerics::Matrix3x2;
use zedone_ui::{Color, DrawCommand, Frame, Rect, TextRole};

pub struct Direct2dRenderer {
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    target: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    formats: [IDWriteTextFormat; 6],
    font_scale: f32,
    pub paint_count: u64,
    pub last_paint_us: u64,
}

fn color_f(color: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(color.r) / 255.0,
        g: f32::from(color.g) / 255.0,
        b: f32::from(color.b) / 255.0,
        a: f32::from(color.a) / 255.0,
    }
}

fn rect_f(rect: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: rect.x,
        top: rect.y,
        right: rect.right(),
        bottom: rect.bottom(),
    }
}

fn make_format(
    factory: &IDWriteFactory,
    role: TextRole,
    font_scale: f32,
) -> Result<IDWriteTextFormat> {
    let family = if role.is_serif() {
        HSTRING::from("Georgia")
    } else {
        HSTRING::from("Segoe UI")
    };
    let weight = match role {
        TextRole::DisplayTitle | TextRole::ColumnHeading => DWRITE_FONT_WEIGHT_BOLD,
        TextRole::CardTitle | TextRole::Button => DWRITE_FONT_WEIGHT_SEMI_BOLD,
        TextRole::CardBody | TextRole::Caption => DWRITE_FONT_WEIGHT_REGULAR,
    };
    let locale = HSTRING::from("ru-RU");
    let format = unsafe {
        factory.CreateTextFormat(
            &family,
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            role.scaled_font_size_dp(font_scale),
            &locale,
        )?
    };
    unsafe {
        if matches!(role, TextRole::Button) {
            let _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
        } else {
            let _ = format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
        }
        let _ = format.SetWordWrapping(if matches!(role, TextRole::CardBody) {
            DWRITE_WORD_WRAPPING_WRAP
        } else {
            DWRITE_WORD_WRAPPING_NO_WRAP
        });
        let ellipsis = factory.CreateEllipsisTrimmingSign(&format).ok();
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        let _ = format.SetTrimming(&trimming, ellipsis.as_ref());
    }
    Ok(format)
}

impl Direct2dRenderer {
    pub fn new() -> Result<Self> {
        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let formats = [
            make_format(&dwrite_factory, TextRole::DisplayTitle, 1.0)?,
            make_format(&dwrite_factory, TextRole::ColumnHeading, 1.0)?,
            make_format(&dwrite_factory, TextRole::CardTitle, 1.0)?,
            make_format(&dwrite_factory, TextRole::CardBody, 1.0)?,
            make_format(&dwrite_factory, TextRole::Button, 1.0)?,
            make_format(&dwrite_factory, TextRole::Caption, 1.0)?,
        ];
        Ok(Self {
            d2d_factory,
            dwrite_factory,
            target: None,
            brush: None,
            formats,
            font_scale: 1.0,
            paint_count: 0,
            last_paint_us: 0,
        })
    }

    fn ensure_font_scale(&mut self, scale: f32) -> Result<()> {
        if (self.font_scale - scale).abs() <= 0.005 {
            return Ok(());
        }
        self.formats = [
            make_format(&self.dwrite_factory, TextRole::DisplayTitle, scale)?,
            make_format(&self.dwrite_factory, TextRole::ColumnHeading, scale)?,
            make_format(&self.dwrite_factory, TextRole::CardTitle, scale)?,
            make_format(&self.dwrite_factory, TextRole::CardBody, scale)?,
            make_format(&self.dwrite_factory, TextRole::Button, scale)?,
            make_format(&self.dwrite_factory, TextRole::Caption, scale)?,
        ];
        self.font_scale = scale;
        Ok(())
    }

    fn ensure_target(&mut self, hwnd: HWND, width_px: u32, height_px: u32, dpi: f32) -> Result<()> {
        if self.target.is_some() {
            return Ok(());
        }
        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi,
            dpiY: dpi,
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U {
                width: width_px.max(1),
                height: height_px.max(1),
            },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        let target = unsafe {
            self.d2d_factory
                .CreateHwndRenderTarget(&rt_props, &hwnd_props)?
        };
        unsafe {
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
        }
        let brush = unsafe { target.CreateSolidColorBrush(&color_f(Color::rgb(0, 0, 0)), None)? };
        self.target = Some(target);
        self.brush = Some(brush);
        Ok(())
    }

    pub fn resize(&mut self, width_px: u32, height_px: u32, dpi: f32) {
        if let Some(target) = &self.target {
            unsafe {
                target.SetDpi(dpi, dpi);
                let _ = target.Resize(&D2D_SIZE_U {
                    width: width_px.max(1),
                    height: height_px.max(1),
                });
            }
        }
    }

    pub fn paint(
        &mut self,
        hwnd: HWND,
        width_px: u32,
        height_px: u32,
        dpi: f32,
        frame: &Frame,
    ) -> Result<u64> {
        let started = Instant::now();
        let _ = self.ensure_font_scale(frame.font_scale);
        self.ensure_target(hwnd, width_px, height_px, dpi)?;
        let Some(target) = self.target.as_ref() else {
            return Ok(0);
        };
        let Some(brush) = self.brush.as_ref() else {
            return Ok(0);
        };

        unsafe {
            target.SetDpi(dpi, dpi);
            target.BeginDraw();
            target.SetTransform(&Matrix3x2::identity());
            target.Clear(Some(&color_f(frame.palette.canvas)));
        }

        for cmd in &frame.commands {
            match cmd {
                DrawCommand::FillRect {
                    rect,
                    color,
                    radius,
                } => unsafe {
                    brush.SetColor(&color_f(*color));
                    let r = rect_f(*rect);
                    if *radius > 0.0 {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: r,
                            radiusX: *radius,
                            radiusY: *radius,
                        };
                        target.FillRoundedRectangle(&rr, brush);
                    } else {
                        target.FillRectangle(&r, brush);
                    }
                },
                DrawCommand::StrokeRect {
                    rect,
                    color,
                    width,
                    radius,
                } => unsafe {
                    brush.SetColor(&color_f(*color));
                    let r = rect_f(*rect);
                    if *radius > 0.0 {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: r,
                            radiusX: *radius,
                            radiusY: *radius,
                        };
                        target.DrawRoundedRectangle(&rr, brush, *width, None);
                    } else {
                        target.DrawRectangle(&r, brush, *width, None);
                    }
                },
                DrawCommand::Text {
                    rect,
                    text,
                    color,
                    role,
                    ..
                } => unsafe {
                    brush.SetColor(&color_f(*color));
                    let wide: Vec<u16> = text.encode_utf16().collect();
                    let fmt = &self.formats[*role as usize];
                    target.DrawText(
                        &wide,
                        fmt,
                        &rect_f(*rect),
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                },
                DrawCommand::PushClip(rect) => unsafe {
                    target.PushAxisAlignedClip(&rect_f(*rect), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                },
                DrawCommand::PopClip => unsafe {
                    target.PopAxisAlignedClip();
                },
            }
        }

        let end_res = unsafe { target.EndDraw(None, None) };
        if end_res.is_err() {
            self.target = None;
            self.brush = None;
        }
        let _ = &self.dwrite_factory;
        let elapsed_us = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.last_paint_us = elapsed_us;
        self.paint_count = self.paint_count.saturating_add(1);
        Ok(elapsed_us)
    }
}
