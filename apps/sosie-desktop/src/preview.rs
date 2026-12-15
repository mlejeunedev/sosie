//! The preview of a PDF: its real pages, either the original with the detected
//! values tinted and clickable, or the redacted copy as it will be saved.
//!
//! Pages are drawn in the background when they come into view, and forgotten
//! when they are far from it.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use anyhow::Result;
use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use sosie_desktop::pdf::render::Pages;
use sosie_desktop::session::Session;

use crate::look::{Palette, capsule, segmented};
use crate::{App, INSPECTOR_WIDTH, Stage, warning_box};

/// Pages are at most this wide on screen.
const PAGE_WIDTH: f32 = 860.;
/// Pages kept on each side of the one last shown.
const KEPT_AROUND: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Original,
    Redacted,
}

/// A drawn page.
#[derive(Default)]
struct Slot {
    image: Option<Arc<RenderImage>>,
    /// The version of the document it shows.
    version: u64,
    loading: bool,
    failed: bool,
}

/// One document and its drawn pages.
#[derive(Default)]
struct Sheet {
    pages: Option<Arc<Pages>>,
    /// Bumped when `pages` changes. The former images stay until the new ones
    /// are drawn: no flicker.
    version: u64,
    slots: HashMap<usize, Slot>,
}

impl Sheet {
    fn set(&mut self, pages: Arc<Pages>) {
        self.pages = Some(pages);
        self.version += 1;
    }

    fn images(&mut self) -> impl Iterator<Item = Arc<RenderImage>> {
        self.slots.drain().filter_map(|(_, slot)| slot.image)
    }
}

pub struct Preview {
    /// Tells a late drawing that its document was closed.
    id: u64,
    side: Side,
    original: Sheet,
    redacted: Sheet,
    /// What `redacted` was asked for: decisions and kind of replacement.
    wanted: Option<u64>,
    /// Why there is no redacted copy to show.
    error: Option<String>,
    list: ListState,
}

impl Preview {
    pub fn new(id: u64, pages: Pages) -> Preview {
        let list = ListState::new(pages.len() + 1, ListAlignment::Top, px(400.));
        let mut original = Sheet::default();
        original.set(Arc::new(pages));
        Preview {
            id,
            side: Side::Original,
            original,
            redacted: Sheet::default(),
            wanted: None,
            error: None,
            list,
        }
    }

    fn sheet(&mut self, side: Side) -> &mut Sheet {
        match side {
            Side::Original => &mut self.original,
            Side::Redacted => &mut self.redacted,
        }
    }

    /// Frees the images on the graphics card.
    pub fn release(mut self, cx: &mut gpui_kit::App) {
        let images: Vec<_> = self
            .original
            .images()
            .chain(self.redacted.images())
            .collect();
        for image in images {
            cx.drop_image(image, None);
        }
    }
}

fn to_image(pages: &Pages, page: usize, width: f32) -> Result<Arc<RenderImage>> {
    let bitmap = pages.draw(page, width)?;
    let buffer = image::RgbaImage::from_raw(bitmap.width, bitmap.height, bitmap.bgra)
        .ok_or_else(|| anyhow::anyhow!("image"))?;
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

/// What the redacted copy depends on.
fn fingerprint(session: &Session, fakes: bool, french: bool) -> u64 {
    let mut hasher = DefaultHasher::new();
    (fakes, french).hash(&mut hasher);
    for e in &session.entries {
        (e.kind, &e.text, e.occurrences, e.enabled).hash(&mut hasher);
    }
    hasher.finish()
}

impl App {
    /// Makes the redacted copy again when it is shown and a decision changed.
    pub fn sync_preview(&mut self, cx: &mut Context<Self>) {
        let mode = self.mode();
        let french = self.label_lang == sosie::text::Lang::Fr;
        let (Stage::Ready(session), Some(preview)) = (&self.stage, &mut self.preview) else {
            return;
        };
        let wanted = fingerprint(session, self.fakes, french);
        let Some(source) = session.document.pdf().cloned() else {
            return;
        };
        if preview.side != Side::Redacted || preview.wanted == Some(wanted) {
            return;
        }
        preview.wanted = Some(wanted);
        let id = preview.id;
        let (edits, _) = session.edits(mode);
        let paragraphs = session.document.paragraphs.clone();
        cx.spawn(async move |this, cx| {
            let made = cx
                .background_spawn(async move {
                    Pages::open(&source.redact(&paragraphs, &edits)?).map(Arc::new)
                })
                .await;
            this.update(cx, |app, cx| {
                let Some(preview) = app.preview.as_mut() else {
                    return;
                };
                // Another document, or another decision since.
                if preview.id != id || preview.wanted != Some(wanted) {
                    return;
                }
                match made {
                    Ok(pages) => {
                        preview.redacted.set(pages);
                        preview.error = None;
                    }
                    Err(e) => preview.error = Some(format!("{e:#}")),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The pages, under the choice of what they show.
    pub fn pdf_view(&self, preview: &Preview, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::of(cx);
        let side = preview.side;
        let refused = match &self.stage {
            Stage::Ready(session) => session.document.pdf_refusal().is_some(),
            _ => true,
        };
        let (icon, hint) = match side {
            Side::Original => (
                IconName::MousePointerClick,
                "Cliquez une donnée surlignée pour la garder telle quelle",
            ),
            Side::Redacted => (IconName::Eye, "Le PDF tel qu'il sera enregistré"),
        };
        let this = cx.entity().downgrade();
        let bar = h_flex()
            .flex_none()
            .w_full()
            .h(px(44.))
            .px_5()
            .gap_3()
            .justify_between()
            .border_b_1()
            .border_color(p.separator)
            .bg(p.chrome)
            .child(
                h_flex()
                    .min_w_0()
                    .gap_1p5()
                    .text_size(px(12.))
                    .text_color(p.secondary)
                    .child(Icon::new(icon).size(px(13.)).text_color(p.secondary))
                    .child(div().truncate().child(hint)),
            )
            .when(!refused, |d| {
                d.child(div().flex_none().w(px(220.)).child(segmented(
                    "side",
                    &["Original", "Anonymisé"],
                    usize::from(side == Side::Redacted),
                    false,
                    &p,
                    move |i, _, cx| {
                        this.update(cx, |app, cx| {
                            if let Some(preview) = &mut app.preview {
                                preview.side = if i == 0 {
                                    Side::Original
                                } else {
                                    Side::Redacted
                                };
                                cx.notify();
                            }
                        })
                        .ok();
                    },
                )))
            });
        let content = match (side, &preview.error) {
            (Side::Redacted, Some(why)) => centered_note(
                div()
                    .text_size(px(13.))
                    .text_color(p.secondary)
                    .child(format!("Pas de copie PDF : {why}.")),
            ),
            (Side::Redacted, None) if preview.redacted.pages.is_none() => {
                centered_note(Spinner::new().large().color(p.secondary))
            }
            _ => list(
                preview.list.clone(),
                cx.processor(|app, item, window, cx| app.pdf_item(item, window, cx)),
            )
            .size_full()
            .into_any_element(),
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.canvas)
            .child(bar)
            .child(div().flex_1().min_h_0().w_full().child(content))
            .into_any_element()
    }

    /// The warnings, then one item per page.
    fn pdf_item(&mut self, item: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::of(cx);
        let room = f32::from(window.viewport_size().width) - INSPECTOR_WIDTH - 48.;
        let room = room.clamp(200., PAGE_WIDTH);
        let Some(page) = item.checked_sub(1) else {
            let warnings = match &self.stage {
                Stage::Ready(session) => warning_box(&session.document.warnings, &p),
                _ => None,
            };
            return v_flex()
                .w_full()
                .items_center()
                .pt_5()
                .px_6()
                .children(warnings.map(|w| w.mb_5()))
                .into_any_element();
        };
        self.request_page(page, window, cx);
        let (Stage::Ready(session), Some(preview)) = (&self.stage, &self.preview) else {
            return div().into_any_element();
        };
        let sheet = match preview.side {
            Side::Original => &preview.original,
            Side::Redacted => &preview.redacted,
        };
        let Some(pages) = &sheet.pages else {
            return div().into_any_element();
        };
        let widest = (0..pages.len()).map(|p| pages.size(p).0).fold(1., f32::max);
        let (w, h) = pages.size(page);
        let (width, height) = (room * w / widest, room * h / widest);
        let slot = sheet.slots.get(&page);
        let image = slot.and_then(|s| s.image.clone());
        let failed = slot.is_some_and(|s| s.failed);

        let marks = if preview.side == Side::Original {
            session.highlights(page, pages)
        } else {
            Vec::new()
        };
        let marks = marks.into_iter().enumerate().map(|(i, (id, area))| {
            let entry = &session.entries[id];
            let color = p.kind(entry.kind);
            div()
                .id(("mark", page * 100_000 + i))
                .absolute()
                .left(px(area.left * width - 1.))
                .top(px(area.top * height - 1.))
                .w(px(area.width * width + 2.))
                .h(px(area.height * height + 2.))
                .rounded_sm()
                .cursor_pointer()
                .map(|d| {
                    if entry.enabled {
                        d.bg(color.opacity(0.2))
                            .border_b_2()
                            .border_color(color.opacity(0.85))
                            .hover(|d| d.bg(color.opacity(0.36)))
                    } else {
                        d.border_1()
                            .border_dashed()
                            .border_color(black().opacity(0.35))
                            .hover(|d| d.bg(black().opacity(0.06)))
                    }
                })
                .on_click(cx.listener(move |app, _, _, cx| {
                    if let Stage::Ready(s) = &app.stage {
                        let enabled = s.entries[id].enabled;
                        app.toggle(id, !enabled, cx);
                    }
                }))
        });

        v_flex()
            .w_full()
            .items_center()
            .gap_2()
            .pb_5()
            .child(
                // Paper stays white in dark mode.
                div()
                    .relative()
                    .flex_none()
                    .w(px(width))
                    .h(px(height))
                    .bg(white())
                    .rounded(px(2.))
                    .shadow_md()
                    .when_some(image, |d, image| {
                        d.child(img(ImageSource::Render(image)).w(px(width)).h(px(height)))
                    })
                    .when(failed, |d| {
                        d.flex().items_center().justify_center().child(
                            div()
                                .text_sm()
                                .text_color(black().opacity(0.5))
                                .child("Cette page ne peut pas être affichée."),
                        )
                    })
                    .children(marks),
            )
            .child(capsule(
                format!("{} / {}", page + 1, pages.len()),
                p.secondary,
                p.fill,
            ))
            .into_any_element()
    }

    /// Draws a page in the background unless it is there already.
    fn request_page(&mut self, page: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = &mut self.preview else {
            return;
        };
        let (id, side) = (preview.id, preview.side);
        let sheet = preview.sheet(side);
        let version = sheet.version;
        let Some(pages) = sheet.pages.clone() else {
            return;
        };
        let slot = sheet.slots.entry(page).or_default();
        if slot.loading || slot.version == version {
            return;
        }
        slot.loading = true;

        let far: Vec<usize> = sheet
            .slots
            .iter()
            .filter(|(p, slot)| p.abs_diff(page) > KEPT_AROUND && !slot.loading)
            .map(|(p, _)| *p)
            .collect();
        for p in far {
            if let Some(image) = sheet.slots.remove(&p).and_then(|s| s.image) {
                cx.drop_image(image, Some(window));
            }
        }

        let widest = (0..pages.len()).map(|p| pages.size(p).0).fold(1., f32::max);
        let width = PAGE_WIDTH * window.scale_factor() * pages.size(page).0 / widest;
        cx.spawn(async move |this, cx| {
            let drawn = cx
                .background_spawn(async move { to_image(&pages, page, width) })
                .await;
            this.update(cx, |app, cx| {
                let Some(preview) = app.preview.as_mut().filter(|p| p.id == id) else {
                    return;
                };
                let Some(slot) = preview.sheet(side).slots.get_mut(&page) else {
                    return;
                };
                // If the document changed meanwhile, the next frame asks again.
                slot.loading = false;
                slot.version = version;
                slot.failed = drawn.is_err();
                let former = std::mem::replace(&mut slot.image, drawn.ok());
                if let Some(image) = former {
                    cx.drop_image(image, None);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

fn centered_note(content: impl IntoElement) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p_8()
        .child(content)
        .into_any_element()
}
