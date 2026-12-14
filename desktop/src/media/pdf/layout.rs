use super::worker::{Rect, SIDE, Tile};
use gpui::{Bounds, Pixels, Point, Size, point, px, size};
use std::ops::Range;

const GAP: f32 = 12.;

#[derive(Default)]
pub(super) struct Layout {
    pages: Vec<Bounds<Pixels>>,
    content: Size<Pixels>,
}

impl Layout {
    pub fn new(pages: &[(f32, f32)], viewport: Size<Pixels>, fit_width: bool, zoom: f32) -> Self {
        let available = (viewport.width - px(GAP * 2.)).max(px(1.));
        let mut y = px(GAP);
        let mut width = viewport.width;
        let mut sheets = Vec::with_capacity(pages.len());
        for &(w, h) in pages {
            let mut scale = f32::from(available) / w;
            if !fit_width {
                scale = scale.min(f32::from((viewport.height - px(GAP * 2.)).max(px(1.))) / h);
            }
            let sheet = size(px(w * scale * zoom), px(h * scale * zoom));
            width = width.max(sheet.width + px(GAP * 2.));
            sheets.push(Bounds::new(point(px(0.), y), sheet));
            y += sheet.height + px(GAP);
        }
        for sheet in &mut sheets {
            sheet.origin.x = (width - sheet.size.width) / 2.;
        }
        Self {
            pages: sheets,
            content: size(width, y),
        }
    }

    pub fn page(&self, page: usize) -> Bounds<Pixels> {
        self.pages[page]
    }

    pub fn limit(&self, viewport: Size<Pixels>) -> Point<Pixels> {
        point(
            (self.content.width - viewport.width).max(px(0.)),
            (self.content.height - viewport.height).max(px(0.)),
        )
    }

    pub fn visible(&self, top: Pixels, height: Pixels) -> Range<usize> {
        let start = self.pages.partition_point(|sheet| sheet.bottom() <= top);
        let end = self
            .pages
            .partition_point(|sheet| sheet.top() < top + height);
        start..end
    }

    pub fn current(&self, top: Pixels) -> usize {
        self.pages
            .partition_point(|sheet| sheet.bottom() <= top)
            .min(self.pages.len().saturating_sub(1))
    }

    pub fn nearby(&self, visible: Range<usize>) -> impl Iterator<Item = usize> {
        let before = visible.start.checked_sub(1);
        let after = (visible.end < self.pages.len()).then_some(visible.end);
        visible.chain(after).chain(before)
    }

    pub fn tiles(&self, page: usize, view: Bounds<Pixels>, scale: f32) -> Vec<Tile> {
        let sheet = self.page(page);
        let width = (f32::from(sheet.size.width) * scale).ceil().max(1.) as i32;
        let height = (f32::from(sheet.size.height) * scale).ceil().max(1.) as i32;
        let clip = |pixel: Pixels, origin, extent| {
            ((f32::from(pixel - origin) * scale) as i32).clamp(0, extent - 1)
        };
        let x0 = clip(view.left(), sheet.left(), width) / SIDE * SIDE;
        let x1 = clip(view.right(), sheet.left(), width) / SIDE * SIDE;
        let y0 = clip(view.top(), sheet.top(), height) / SIDE * SIDE;
        let y1 = clip(view.bottom(), sheet.top(), height) / SIDE * SIDE;
        let mut tiles = Vec::new();
        for y in (y0..=y1).step_by(SIDE as usize) {
            for x in (x0..=x1).step_by(SIDE as usize) {
                tiles.push(Tile {
                    page,
                    width,
                    height,
                    x,
                    y,
                });
            }
        }
        tiles
    }
}

pub(super) fn project(sheet: Bounds<Pixels>, [x0, y0, x1, y1]: Rect) -> Bounds<Pixels> {
    Bounds::new(
        sheet.origin + point(sheet.size.width * x0, sheet.size.height * y0),
        size(sheet.size.width * (x1 - x0), sheet.size.height * (y1 - y0)),
    )
}
