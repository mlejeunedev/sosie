//! The look: an Apple-like palette in light and dark, the colour of each kind of
//! data, and the small building blocks shared by every screen.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Theme, ThemeMode, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use sosie::text::PiiKind;
use sosie_desktop::settings::Appearance;

/// The colours of one appearance. Every screen reads them from here, so the
/// light and dark looks cannot drift apart.
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// Toolbar and inspector.
    pub chrome: Hsla,
    /// Behind the document.
    pub canvas: Hsla,
    /// The document page (text, Word, CSV).
    pub page: Hsla,
    /// Grouped rows, cards, popovers.
    pub card: Hsla,
    /// Track of a segmented control, chips, quiet fills.
    pub fill: Hsla,
    /// The selected segment.
    pub raised: Hsla,
    pub separator: Hsla,
    pub text: Hsla,
    pub secondary: Hsla,
    pub tertiary: Hsla,
    pub accent: Hsla,
    pub green: Hsla,
    pub orange: Hsla,
}

fn hex(c: u32) -> Hsla {
    rgb(c).into()
}

fn hex_a(c: u32, alpha: f32) -> Hsla {
    hex(c).opacity(alpha)
}

impl Palette {
    pub fn new(dark: bool) -> Palette {
        if dark {
            Palette::dark()
        } else {
            Palette::light()
        }
    }

    fn light() -> Palette {
        Palette {
            dark: false,
            chrome: hex(0xf6f6f7),
            canvas: hex(0xe8e8ea),
            page: hex(0xffffff),
            card: hex(0xffffff),
            fill: hex_a(0x767680, 0.12),
            raised: hex(0xffffff),
            separator: hex_a(0x000000, 0.1),
            text: hex(0x1d1d1f),
            secondary: hex(0x6e6e73),
            tertiary: hex(0xa1a1a6),
            accent: hex(0x007aff),
            green: hex(0x28a745),
            orange: hex(0xff9500),
        }
    }

    fn dark() -> Palette {
        Palette {
            dark: true,
            chrome: hex(0x232325),
            canvas: hex(0x161617),
            page: hex(0x1f1f21),
            card: hex(0x2c2c2e),
            fill: hex_a(0x767680, 0.24),
            raised: hex(0x636366),
            separator: hex_a(0xffffff, 0.1),
            text: hex(0xf5f5f7),
            secondary: hex(0x98989d),
            tertiary: hex(0x6c6c70),
            accent: hex(0x0a84ff),
            green: hex(0x30d158),
            orange: hex(0xff9f0a),
        }
    }

    /// The palette in use.
    pub fn of(cx: &gpui_kit::App) -> Palette {
        Palette::new(Theme::global(cx).mode.is_dark())
    }

    /// Apple system colour of a kind of data, brighter in dark mode.
    pub fn kind(&self, kind: PiiKind) -> Hsla {
        let (light, dark) = match kind {
            PiiKind::Person => (0xff3b30, 0xff453a),
            PiiKind::Organization => (0x5856d6, 0x5e5ce6),
            PiiKind::Location | PiiKind::Address | PiiKind::Postcode => (0x34c759, 0x30d158),
            PiiKind::Email | PiiKind::Phone => (0xff9500, 0xff9f0a),
            PiiKind::Iban | PiiKind::Bic => (0x30b0c7, 0x40c8e0),
            PiiKind::Ip | PiiKind::Siren | PiiKind::Siret | PiiKind::Vat => (0xaf52de, 0xbf5af2),
            PiiKind::Other => (0x8e8e93, 0x98989d),
        };
        hex(if self.dark { dark } else { light })
    }

    /// Tint behind a highlighted value: stronger on a dark page.
    pub fn tint(&self, color: Hsla) -> Hsla {
        color.opacity(if self.dark { 0.3 } else { 0.16 })
    }
}

/// Applies the chosen appearance (the system's for `System`) and dresses the
/// component library in the palette.
pub fn apply(appearance: Appearance, window: Option<&mut Window>, cx: &mut gpui_kit::App) {
    match appearance {
        Appearance::System => Theme::sync_system_appearance(window, cx),
        Appearance::Light => Theme::change(ThemeMode::Light, window, cx),
        Appearance::Dark => Theme::change(ThemeMode::Dark, window, cx),
    }
    let p = Palette::of(cx);
    Theme::update(cx, |theme| {
        theme.font_family = ".SystemUIFont".into();
        theme.font_size = px(13.);
        theme.radius = px(6.);
        theme.radius_lg = px(10.);
        let c = &mut theme.colors;
        c.background = p.chrome;
        c.foreground = p.text;
        c.muted = p.fill;
        c.muted_foreground = p.secondary;
        c.border = p.separator;
        c.input = p.separator;
        c.ring = p.accent.opacity(0.45);
        c.selection = p.accent.opacity(0.28);
        c.caret = p.accent;
        c.primary = p.accent;
        c.primary_hover = p.accent.opacity(0.88);
        c.primary_active = p.accent.opacity(0.78);
        c.primary_foreground = white();
        c.button_primary = p.accent;
        c.button_primary_hover = p.accent.opacity(0.88);
        c.button_primary_active = p.accent.opacity(0.78);
        c.button_primary_foreground = white();
        c.secondary = p.card;
        c.secondary_hover = p.fill;
        c.secondary_active = p.fill;
        c.secondary_foreground = p.text;
        c.accent = p.fill;
        c.accent_foreground = p.text;
        c.popover = p.card;
        c.popover_foreground = p.text;
        c.sidebar = p.chrome;
        c.sidebar_border = p.separator;
        c.sidebar_foreground = p.text;
        c.title_bar = p.chrome;
        c.title_bar_border = p.separator;
        c.switch = if p.dark { hex(0x39393d) } else { hex(0xe3e3e8) };
        c.switch_thumb = white();
        c.link = p.accent;
        c.list_hover = p.fill;
        c.list_active = p.accent.opacity(0.18);
        c.overlay = black().opacity(if p.dark { 0.5 } else { 0.25 });
        c.scrollbar = transparent_black();
        c.window_border = p.separator;
    });
}

// ---------------------------------------------------------------------------
// Building blocks
// ---------------------------------------------------------------------------

/// A white glyph in a tinted rounded square, like the icons of macOS settings.
pub fn badge(icon: IconName, color: Hsla, size: Pixels) -> Div {
    div()
        .flex_none()
        .size(size)
        .rounded(size * 0.26)
        .bg(color)
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(icon).size(size * 0.6).text_color(white()))
}

/// A small rounded label: counts, states, formats.
pub fn capsule(text: impl Into<SharedString>, fg: Hsla, bg: Hsla) -> Div {
    div()
        .flex_none()
        .px(px(7.))
        .py(px(1.))
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

/// Title of an inspector section.
pub fn section_title(text: impl Into<SharedString>, p: &Palette) -> Div {
    div()
        .px_1()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.secondary)
        .child(text.into())
}

/// Rows in a rounded card with hairlines between them, like a macOS inset list.
pub fn grouped(rows: Vec<AnyElement>, p: &Palette) -> Div {
    let last = rows.len().saturating_sub(1);
    let line = p.separator;
    v_flex()
        .rounded(px(10.))
        .bg(p.card)
        .border_1()
        .border_color(line)
        .overflow_hidden()
        .children(rows.into_iter().enumerate().map(move |(i, row)| {
            div()
                .when(i < last, |d| d.border_b_1().border_color(line))
                .child(row)
        }))
}

/// A segmented control: the selected segment is raised on a quiet track.
/// `on_select` receives the index of the clicked segment.
pub fn segmented(
    id: &'static str,
    labels: &[&'static str],
    selected: usize,
    small: bool,
    p: &Palette,
    on_select: impl Fn(usize, &mut Window, &mut gpui_kit::App) + 'static,
) -> Stateful<Div> {
    let on_select = std::rc::Rc::new(on_select);
    let height = if small { px(22.) } else { px(28.) };
    h_flex()
        .id(id)
        .h(height)
        .p(px(2.))
        .gap(px(2.))
        .rounded(px(8.))
        .bg(p.fill)
        .children(labels.iter().enumerate().map(|(i, label)| {
            let on_select = on_select.clone();
            let chosen = i == selected;
            div()
                .id((id, i))
                .flex_1()
                .h_full()
                .px(if small { px(8.) } else { px(12.) })
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .text_size(if small { px(11.) } else { px(12.5) })
                .font_weight(if chosen {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if chosen { p.text } else { p.secondary })
                .cursor_pointer()
                .when(chosen, |d| d.bg(p.raised).shadow_xs())
                .when(!chosen, |d| d.hover(|d| d.text_color(p.text)))
                .on_click(move |_, window, cx| on_select(i, window, cx))
                .child(*label)
        }))
}

/// A line with an icon in front, quiet: status lines, hints.
pub fn note(icon: IconName, text: impl Into<SharedString>, color: Hsla) -> Div {
    h_flex()
        .gap_1p5()
        .text_size(px(12.))
        .text_color(color)
        .child(Icon::new(icon).size(px(13.)).text_color(color))
        .child(text.into())
}

/// A file's format as a coloured badge, like a document icon.
pub fn format_badge(name: &str, p: &Palette, size: Pixels) -> Div {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let (icon, color) = match ext.as_str() {
        "pdf" => (IconName::FileText, p.kind(PiiKind::Person)),
        "docx" => (IconName::FileText, p.accent),
        "csv" => (IconName::Sheet, p.green),
        _ => (IconName::FileText, p.kind(PiiKind::Other)),
    };
    badge(icon, color, size)
}
