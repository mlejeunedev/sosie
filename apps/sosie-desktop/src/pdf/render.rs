//! Drawing the pages of a PDF, for the preview.
//!
//! Rendered by `hayro` (pure Rust, offline), not by the reader of
//! [`super`]: what is shown does not depend on how the text was read.

use std::panic::{AssertUnwindSafe, catch_unwind};

use anyhow::{Result, bail, ensure};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};

/// A rectangle as shares of the page (`0..=1`), from its top left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

/// Pixels, row after row, four bytes each: blue, green, red, alpha.
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

struct PageBox {
    width: f64,
    height: f64,
    /// From the coordinates of the page to its top left corner, rotation
    /// included.
    to_view: [f64; 6],
}

/// The pages of a PDF, ready to be drawn.
pub struct Pages {
    pdf: Pdf,
    boxes: Vec<PageBox>,
}

/// No page is drawn larger than this, whatever its proportions.
const MAX_PIXELS: f32 = 8000.;

impl Pages {
    pub fn open(bytes: &[u8]) -> Result<Pages> {
        catch_unwind(|| {
            let Ok(pdf) = Pdf::new(bytes.to_vec()) else {
                bail!("aperçu du PDF impossible");
            };
            let boxes = pdf
                .pages()
                .iter()
                .map(|page| {
                    let (width, height) = page.render_dimensions();
                    PageBox {
                        width: f64::from(width).max(1.),
                        height: f64::from(height).max(1.),
                        to_view: page.initial_transform(true).as_coeffs(),
                    }
                })
                .collect();
            Ok(Pages { pdf, boxes })
        })
        .unwrap_or_else(|_| bail!("aperçu du PDF impossible"))
    }

    pub fn len(&self) -> usize {
        self.boxes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.boxes.is_empty()
    }

    /// Width and height of a page, in points.
    pub fn size(&self, page: usize) -> (f32, f32) {
        self.boxes
            .get(page)
            .map_or((1., 1.), |b| (b.width as f32, b.height as f32))
    }

    /// Where a rectangle of a page (`x0, y0, x1, y1`) is seen.
    pub fn area(&self, page: usize, [x0, y0, x1, y1]: [f64; 4]) -> Option<Area> {
        let page = self.boxes.get(page)?;
        let [a, b, c, d, e, f] = page.to_view;
        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)]
            .map(|(x, y)| (a * x + c * y + e, b * x + d * y + f));
        let min = |v: [f64; 4]| v.into_iter().fold(f64::INFINITY, f64::min);
        let max = |v: [f64; 4]| v.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let (xs, ys) = (corners.map(|c| c.0), corners.map(|c| c.1));
        Some(Area {
            left: (min(xs) / page.width) as f32,
            top: (min(ys) / page.height) as f32,
            width: ((max(xs) - min(xs)) / page.width) as f32,
            height: ((max(ys) - min(ys)) / page.height) as f32,
        })
    }

    /// Draws a page `width` pixels wide.
    pub fn draw(&self, page: usize, width: f32) -> Result<Bitmap> {
        let (w, h) = self.size(page);
        let scale = (width / w).min(MAX_PIXELS / w).min(MAX_PIXELS / h);
        ensure!(w * scale >= 1. && h * scale >= 1., "page vide");
        let pixmap = catch_unwind(AssertUnwindSafe(|| {
            let page = self.pdf.pages().get(page)?;
            Some(render(
                page,
                &RenderCache::new(),
                &InterpreterSettings::default(),
                &RenderSettings::default(),
                &PixmapSettings {
                    x_scale: scale,
                    y_scale: scale,
                    bg_color: WHITE,
                },
            ))
        }));
        let Ok(Some(pixmap)) = pixmap else {
            bail!("cette page ne peut pas être affichée");
        };
        // Opaque background: premultiplied or not, the colors are the same.
        let mut bgra = pixmap.data_as_u8_slice().to_vec();
        let (pixels, _) = bgra.as_chunks_mut::<4>();
        pixels.iter_mut().for_each(|p| p.swap(0, 2));
        Ok(Bitmap {
            width: pixmap.width().into(),
            height: pixmap.height().into(),
            bgra,
        })
    }
}
