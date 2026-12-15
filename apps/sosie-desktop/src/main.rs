//! Sosie desktop: drop a document, review what was found, export an
//! anonymized copy. Fully offline: the NER model is read from disk (see
//! `model::locate`), nothing is sent anywhere.
//!
//! The look follows macOS conventions: unified toolbar, system font, light or
//! dark appearance (`look.rs`), the document as a page on a neutral canvas, and
//! an inspector on the right with grouped rows, switches and segmented controls.

// No console window behind the app on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod look;
mod preview;

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, Root, Sizable, TitleBar, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use sosie::text::redact::Mode;
use sosie::text::{Lang, PiiKind};
use sosie_desktop::document::{Document, Format};
use sosie_desktop::model;
use sosie_desktop::platform;
use sosie_desktop::session::{self, Segment, Session};
use sosie_desktop::settings::{Appearance, Settings};
use sosie_desktop::table::Table;
use sosie_ner::Ner;

use look::{Palette, badge, capsule, format_badge, grouped, note, section_title, segmented};
use preview::Preview;

/// Width of the panel on the right.
const INSPECTOR_WIDTH: f32 = 340.;
/// A macOS unified toolbar: room for the file name and its details.
const TOOLBAR_HEIGHT: f32 = 52.;
/// Where the toolbar's content starts on macOS, past the traffic lights.
const TOOLBAR_LEFT_INSET: f32 = 96.;

actions!(
    sosie,
    [Open, Export, Close, Quit, LookSystem, LookLight, LookDark]
);

/// The app icon, shown on the welcome screen.
static LOGO: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        include_bytes!("../packaging/icons/sosie.png").to_vec(),
    ))
});

/// Where the NER model stands.
enum ModelState {
    Loading,
    Ready(Arc<Ner>),
    /// No model on disk (or it failed to load): rules only.
    Missing(String),
}

enum Stage {
    Empty,
    Analyzing(PathBuf),
    Ready(Box<Session>),
    Failed(String),
}

struct App {
    model: ModelState,
    stage: Stage,
    /// The pages of an opened PDF.
    preview: Option<Preview>,
    /// Realistic fake names instead of labels.
    fakes: bool,
    label_lang: Lang,
    export_mapping: bool,
    /// Key of the realistic fakes, one per opened document.
    fake_key: Vec<u8>,
    add_input: Entity<InputState>,
    /// A document dropped while the model was still loading.
    pending: Option<PathBuf>,
    /// The last exported copy, for the "reveal" button.
    last_export: Option<PathBuf>,
    /// Bumped on each open/close: a late analysis of a closed document is dropped.
    generation: u64,
    settings: Settings,
    _appearance: Subscription,
}

// ---------------------------------------------------------------------------
// Kinds of data
// ---------------------------------------------------------------------------

fn kind_icon(kind: PiiKind) -> IconName {
    match kind {
        PiiKind::Person => IconName::User,
        PiiKind::Organization => IconName::Building2,
        PiiKind::Location | PiiKind::Address | PiiKind::Postcode => IconName::MapPin,
        PiiKind::Email => IconName::Mail,
        PiiKind::Phone => IconName::Phone,
        PiiKind::Iban | PiiKind::Bic => IconName::Landmark,
        PiiKind::Ip => IconName::Network,
        PiiKind::Siren | PiiKind::Siret | PiiKind::Vat => IconName::Receipt,
        PiiKind::Other => IconName::Tag,
    }
}

/// Plural group title in the inspector.
fn kind_title(kind: PiiKind) -> &'static str {
    match kind {
        PiiKind::Person => "Personnes",
        PiiKind::Organization => "Organisations",
        PiiKind::Location => "Lieux",
        PiiKind::Address => "Adresses",
        PiiKind::Postcode => "Codes postaux",
        PiiKind::Email => "E-mails",
        PiiKind::Phone => "Téléphones",
        PiiKind::Iban => "IBAN",
        PiiKind::Bic => "BIC",
        PiiKind::Ip => "Adresses IP",
        PiiKind::Siren => "SIREN",
        PiiKind::Siret => "SIRET",
        PiiKind::Vat => "N° de TVA",
        PiiKind::Other => "Autres",
    }
}

fn format_name(format: Format) -> &'static str {
    match format {
        Format::Text => "Texte",
        Format::Docx => "Word",
        Format::Csv => "Tableau CSV",
        Format::Pdf => "PDF",
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n > 1 { many } else { one })
}

/// What could not be read (scanned pages of a PDF…), above the document.
fn warning_box(warnings: &[String], p: &Palette) -> Option<Div> {
    if warnings.is_empty() {
        return None;
    }
    Some(
        h_flex()
            .w_full()
            .max_w(px(720.))
            .items_start()
            .gap_3()
            .px_4()
            .py_3()
            .rounded(px(10.))
            .bg(p.orange.opacity(if p.dark { 0.16 } else { 0.1 }))
            .border_1()
            .border_color(p.orange.opacity(0.3))
            .child(
                Icon::new(IconName::TriangleAlert)
                    .size(px(16.))
                    .flex_none()
                    .mt(px(1.))
                    .text_color(p.orange),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .text_size(px(12.5))
                    .text_color(p.text)
                    .children(warnings.iter().cloned()),
            ),
    )
}

fn centered(content: impl IntoElement) -> Div {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p_8()
        .child(content)
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The app menus; the appearance items carry a check mark.
fn menus(appearance: Appearance) -> Vec<Menu> {
    vec![
        Menu {
            name: "Sosie".into(),
            items: vec![MenuItem::action("Quitter Sosie", Quit)],
            disabled: false,
        },
        Menu {
            name: "Fichier".into(),
            items: vec![
                MenuItem::action("Ouvrir…", Open),
                MenuItem::action("Fermer le document", Close),
                MenuItem::separator(),
                MenuItem::action("Exporter une copie anonymisée…", Export),
            ],
            disabled: false,
        },
        Menu {
            name: "Présentation".into(),
            items: vec![MenuItem::submenu(Menu {
                name: "Apparence".into(),
                items: vec![
                    MenuItem::action("Automatique", LookSystem)
                        .checked(appearance == Appearance::System),
                    MenuItem::action("Clair", LookLight).checked(appearance == Appearance::Light),
                    MenuItem::action("Sombre", LookDark).checked(appearance == Appearance::Dark),
                ],
                disabled: false,
            })],
            disabled: false,
        },
    ]
}

// ---------------------------------------------------------------------------
// Behavior
// ---------------------------------------------------------------------------

impl App {
    fn new(settings: Settings, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let add_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Nom, projet, référence…"));
        let _appearance = cx.observe_window_appearance(window, |app, window, cx| {
            if app.settings.appearance == Appearance::System {
                look::apply(Appearance::System, Some(window), cx);
            }
        });
        let app = App {
            model: ModelState::Loading,
            stage: Stage::Empty,
            preview: None,
            fakes: false,
            label_lang: Lang::Fr,
            export_mapping: false,
            fake_key: session::random_key(),
            add_input,
            pending: None,
            last_export: None,
            generation: 0,
            settings,
            _appearance,
        };
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_spawn(async move {
                    match model::locate() {
                        Some(dir) => Ner::load(&dir)
                            .map(Arc::new)
                            .map_err(|e| format!("modèle illisible ({}) : {e:#}", dir.display())),
                        None => Err(format!(
                            "aucun modèle trouvé (dossier ner-model/ ou variable {})",
                            model::ENV
                        )),
                    }
                })
                .await;
            this.update(cx, |app, cx| {
                app.model = match loaded {
                    Ok(ner) => ModelState::Ready(ner),
                    Err(why) => ModelState::Missing(why),
                };
                if let Some(path) = app.pending.take() {
                    app.open(path, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        app
    }

    /// Light, dark or the system's; remembered for the next launch.
    fn set_appearance(&mut self, appearance: Appearance, cx: &mut Context<Self>) {
        self.settings.appearance = appearance;
        self.settings.save().ok();
        look::apply(appearance, None, cx);
        cx.set_menus(menus(appearance));
        cx.refresh_windows();
    }

    /// Back to the welcome screen (the original file is never touched).
    fn close(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.pending = None;
        self.last_export = None;
        self.stage = Stage::Empty;
        self.drop_preview(cx);
        cx.notify();
    }

    fn drop_preview(&mut self, cx: &mut Context<Self>) {
        if let Some(preview) = self.preview.take() {
            preview.release(cx);
        }
    }

    fn open(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.last_export = None;
        self.drop_preview(cx);
        if matches!(self.model, ModelState::Loading) {
            self.pending = Some(path.clone());
            self.stage = Stage::Analyzing(path);
            cx.notify();
            return;
        }
        let ner = match &self.model {
            ModelState::Ready(ner) => Some(ner.clone()),
            _ => None,
        };
        self.stage = Stage::Analyzing(path.clone());
        self.fake_key = session::random_key();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let document = Document::open(&path)?;
                    let model = ner.as_deref().map(|n| n as &dyn sosie::text::EntityModel);
                    // Without its pages, a PDF is shown as text.
                    let pages = document.pdf().and_then(|pdf| pdf.pages().ok());
                    Ok::<_, anyhow::Error>((Session::analyze(document, model)?, pages))
                })
                .await;
            this.update(cx, |app, cx| {
                if app.generation != generation {
                    return;
                }
                app.stage = match result {
                    Ok((session, pages)) => {
                        app.preview = pages.map(|pages| Preview::new(generation, pages));
                        Stage::Ready(Box::new(session))
                    }
                    Err(e) => Stage::Failed(format!("{e:#}")),
                };
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn choose_file(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Anonymiser".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(mut paths))) = paths.await
                && let Some(path) = paths.pop()
            {
                this.update(cx, |app, cx| app.open(path, cx)).ok();
            }
        })
        .detach();
    }

    fn mode(&self) -> Mode {
        if self.fakes {
            Mode::Fake {
                key: self.fake_key.clone(),
                lang: self.label_lang,
            }
        } else {
            session::labels(self.label_lang)
        }
    }

    fn export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Ready(session) = &self.stage else {
            return;
        };
        let suggested = session.document.default_output();
        let dir = suggested
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let name = suggested
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        let target = cx.prompt_for_new_path(&dir, name.as_deref());
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(out))) = target.await else {
                return;
            };
            this.update(cx, |app, cx| {
                let Stage::Ready(session) = &app.stage else {
                    return;
                };
                let mapping = app
                    .export_mapping
                    .then(|| out.with_extension("correspondance.csv"));
                let note = match session.export(app.mode(), &out, mapping.as_deref()) {
                    Ok(summary) => {
                        app.last_export = Some(out.clone());
                        Notification::success(format!(
                            "Copie enregistrée : {}, {}.",
                            plural(summary.replaced, "remplacement", "remplacements"),
                            plural(summary.values, "valeur", "valeurs"),
                        ))
                    }
                    Err(e) => Notification::error(format!("Export impossible : {e:#}")),
                };
                cx.notify();
                handle
                    .update(cx, |_, window, cx| window.push_notification(note, cx))
                    .ok();
            })
            .ok();
        })
        .detach();
    }

    fn add_manual(&mut self, kind: PiiKind, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.add_input.read(cx).value().to_string();
        let Stage::Ready(session) = &mut self.stage else {
            return;
        };
        if value.trim().is_empty() {
            return;
        }
        if session.add_manual(&value, kind) == 0 {
            window.push_notification(
                Notification::warning(format!(
                    "« {} » n'apparaît pas dans le document, ou est déjà masqué.",
                    value.trim()
                )),
                cx,
            );
        }
        self.add_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn toggle(&mut self, id: usize, enabled: bool, cx: &mut Context<Self>) {
        if let Stage::Ready(session) = &mut self.stage {
            session.set_enabled(id, enabled);
            cx.notify();
        }
    }
}

// ---------------------------------------------------------------------------
// Window and toolbar
// ---------------------------------------------------------------------------

impl Render for App {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_preview(cx);
        let p = Palette::of(cx);

        let body: AnyElement = match &self.stage {
            Stage::Empty => self.welcome(cx).into_any_element(),
            Stage::Analyzing(path) => self.analyzing(path, &p).into_any_element(),
            Stage::Failed(why) => self.failed(why, &p, cx).into_any_element(),
            Stage::Ready(session) => self.review(session, window, cx).into_any_element(),
        };

        div()
            .id("root")
            .size_full()
            .flex()
            .flex_col()
            .bg(p.chrome)
            .text_color(p.text)
            .font_family(".SystemUIFont")
            .relative()
            .on_action(cx.listener(|app, _: &Open, _, cx| app.choose_file(cx)))
            .on_action(cx.listener(|app, _: &Close, _, cx| app.close(cx)))
            .on_action(cx.listener(|app, _: &Export, window, cx| app.export(window, cx)))
            .on_drop(cx.listener(|app, paths: &ExternalPaths, _, cx| {
                if let Some(path) = paths.paths().first() {
                    app.open(path.clone(), cx);
                }
            }))
            .child(self.toolbar(&p, cx))
            .child(div().flex_1().min_h_0().child(body))
            // While a file is dragged over the window, from any screen.
            .when(cx.has_active_drag(), |root| {
                root.child(
                    div()
                        .absolute()
                        .inset_0()
                        .p_5()
                        .bg(p.chrome.opacity(0.9))
                        .child(
                            v_flex()
                                .size_full()
                                .items_center()
                                .justify_center()
                                .gap_3()
                                .rounded(px(18.))
                                .border_2()
                                .border_dashed()
                                .border_color(p.accent)
                                .bg(p.accent.opacity(0.07))
                                .child(badge(IconName::FileDown, p.accent, px(64.)))
                                .child(
                                    div()
                                        .text_size(px(20.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("Déposez pour analyser"),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .text_color(p.secondary)
                                        .child("PDF, Word, CSV, texte ou Markdown"),
                                ),
                        ),
                )
            })
    }
}

impl App {
    fn toolbar(&self, p: &Palette, cx: &mut Context<Self>) -> TitleBar {
        let ready = matches!(self.stage, Stage::Ready(_));

        // The document: its format, its name, and what was found.
        let identity = match &self.stage {
            Stage::Ready(s) => Some((
                file_name(&s.document.path),
                format!(
                    "{} · {}",
                    format_name(s.document.format),
                    plural(
                        s.entries.iter().filter(|e| e.enabled).count(),
                        "donnée masquée",
                        "données masquées"
                    )
                ),
            )),
            Stage::Analyzing(path) => Some((file_name(path), "Analyse en cours…".to_string())),
            _ => None,
        };

        let appearance = self.settings.appearance;
        let look_icon = match appearance {
            Appearance::System => IconName::SunMoon,
            Appearance::Light => IconName::Sun,
            Appearance::Dark => IconName::Moon,
        };
        let look_menu = Button::new("appearance")
            .ghost()
            .icon(Icon::new(look_icon))
            .tooltip("Apparence")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                menu.menu_with_check(
                    "Automatique",
                    appearance == Appearance::System,
                    Box::new(LookSystem),
                )
                .menu_with_check(
                    "Clair",
                    appearance == Appearance::Light,
                    Box::new(LookLight),
                )
                .menu_with_check(
                    "Sombre",
                    appearance == Appearance::Dark,
                    Box::new(LookDark),
                )
            });

        TitleBar::new()
            .h(px(TOOLBAR_HEIGHT))
            // Clear room after the traffic lights (they end near 76 px).
            .when(cfg!(target_os = "macos"), |t| t.pl(px(TOOLBAR_LEFT_INSET)))
            .child(
                h_flex()
                    .w_full()
                    .h_full()
                    .pr_3()
                    .gap_3()
                    .justify_between()
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap_2p5()
                            .when(!matches!(self.stage, Stage::Empty), |t| {
                                t.child(
                                    Button::new("back")
                                        .ghost()
                                        .icon(Icon::new(IconName::ChevronLeft))
                                        .tooltip(format!(
                                            "Revenir à l'accueil ({})",
                                            platform::shortcut('W')
                                        ))
                                        .on_click(cx.listener(|app, _, _, cx| app.close(cx))),
                                )
                            })
                            .map(|t| match identity {
                                Some((name, subtitle)) => {
                                    t.child(format_badge(&name, p, px(22.))).child(
                                        v_flex()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(13.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(name),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(11.))
                                                    .text_color(p.secondary)
                                                    .child(subtitle),
                                            ),
                                    )
                                }
                                None => t.child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("Sosie"),
                                ),
                            }),
                    )
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_1p5()
                            .child(look_menu)
                            .when(ready, |t| {
                                t.child(
                                    Button::new("open")
                                        .ghost()
                                        .icon(Icon::new(IconName::FolderOpen))
                                        .tooltip(format!(
                                            "Ouvrir un autre document ({})",
                                            platform::shortcut('O')
                                        ))
                                        .on_click(cx.listener(|app, _, _, cx| app.choose_file(cx))),
                                )
                                .child(div().w_1())
                                .child(
                                    Button::new("export")
                                        .primary()
                                        .icon(Icon::new(IconName::Download))
                                        .label("Exporter")
                                        .tooltip(format!(
                                            "Enregistrer une copie anonymisée ({})",
                                            platform::shortcut('E')
                                        ))
                                        .on_click(
                                            cx.listener(|app, _, window, cx| {
                                                app.export(window, cx)
                                            }),
                                        ),
                                )
                            }),
                    ),
            )
    }
}

// ---------------------------------------------------------------------------
// Welcome, progress, failure
// ---------------------------------------------------------------------------

impl App {
    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::of(cx);

        let (status_color, status) = match &self.model {
            ModelState::Ready(_) => (p.green, "IA locale prête".to_string()),
            ModelState::Loading => (p.orange, "Préparation de l'IA locale…".to_string()),
            ModelState::Missing(why) => (p.tertiary, format!("Règles seules : {why}")),
        };

        let formats = ["PDF", "Word", "CSV", "Texte", "Markdown"];
        let drop_zone = v_flex()
            .id("drop-zone")
            .w_full()
            .items_center()
            .gap_3()
            .px_8()
            .py_10()
            .rounded(px(16.))
            .bg(p.card)
            .border_2()
            .border_dashed()
            .border_color(p.separator)
            .cursor_pointer()
            .hover(|d| {
                d.border_color(p.accent.opacity(0.7))
                    .bg(p.accent.opacity(0.04))
            })
            .on_click(cx.listener(|app, _, _, cx| app.choose_file(cx)))
            .child(
                div()
                    .size(px(52.))
                    .rounded_full()
                    .bg(p.accent.opacity(0.12))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::FileUp)
                            .size(px(24.))
                            .text_color(p.accent),
                    ),
            )
            .child(
                v_flex()
                    .items_center()
                    .gap_0p5()
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Déposez un document ici"),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(p.secondary)
                            .child(format!(
                                "ou cliquez pour choisir un fichier ({})",
                                platform::shortcut('O')
                            )),
                    ),
            )
            .child(
                h_flex()
                    .mt_1()
                    .gap_1p5()
                    .children(formats.map(|f| capsule(f, p.secondary, p.fill))),
            );

        let promise = |icon: IconName, color: Hsla, title: &'static str, text: String| {
            h_flex()
                .flex_1()
                .min_w_0()
                .items_start()
                .gap_2p5()
                .child(badge(icon, color, px(26.)))
                .child(
                    v_flex()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.secondary)
                                .line_height(relative(1.4))
                                .child(text),
                        ),
                )
        };

        div().id("welcome").size_full().overflow_y_scroll().child(
            v_flex()
                .min_h_full()
                .items_center()
                .justify_center()
                .px_8()
                .py_10()
                .child(
                    v_flex()
                        .w_full()
                        .max_w(px(580.))
                        .items_center()
                        .gap_6()
                        .child(
                            v_flex()
                                .items_center()
                                .gap_3()
                                .child(img(LOGO.clone()).size(px(84.)).rounded(px(19.)).shadow_md())
                                .child(
                                    div()
                                        .text_size(px(26.))
                                        .font_weight(FontWeight::BOLD)
                                        .child("Anonymisez un document"),
                                )
                                .child(
                                    div()
                                        .max_w(px(460.))
                                        .text_center()
                                        .text_size(px(14.))
                                        .line_height(relative(1.45))
                                        .text_color(p.secondary)
                                        .child(
                                            "Sosie repère les noms, adresses, e-mails, téléphones \
                                             et IBAN, puis les remplace dans une copie. \
                                             L'original reste intact.",
                                        ),
                                ),
                        )
                        .child(drop_zone)
                        .child(
                            h_flex()
                                .w_full()
                                .items_start()
                                .gap_5()
                                .child(promise(
                                    IconName::WifiOff,
                                    p.accent,
                                    "Hors ligne",
                                    format!("Rien ne quitte {}.", platform::DEVICE),
                                ))
                                .child(promise(
                                    IconName::Sparkles,
                                    p.kind(PiiKind::Organization),
                                    "IA locale",
                                    "Reconnaît les noms dans le texte libre.".into(),
                                ))
                                .child(promise(
                                    IconName::ShieldCheck,
                                    p.green,
                                    "Vous décidez",
                                    "Chaque donnée se vérifie avant l'export.".into(),
                                )),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .text_size(px(12.))
                                .text_color(p.secondary)
                                .child(div().size(px(7.)).rounded_full().bg(status_color))
                                .child(status),
                        ),
                ),
        )
    }

    fn analyzing(&self, path: &Path, p: &Palette) -> impl IntoElement {
        let name = file_name(path);
        centered(
            v_flex()
                .items_center()
                .gap_4()
                .max_w(px(420.))
                .child(format_badge(&name, p, px(60.)).shadow_md())
                .child(
                    v_flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_center()
                                .child(name),
                        )
                        .child(div().text_size(px(13.)).text_color(p.secondary).child(
                            match self.model {
                                ModelState::Loading => "Préparation de l'IA locale…",
                                _ => "Recherche des données personnelles…",
                            },
                        )),
                )
                .child(Spinner::new().color(p.secondary))
                .child(note(
                    IconName::Lock,
                    format!("Tout se passe sur {}.", platform::DEVICE),
                    p.tertiary,
                )),
        )
    }

    fn failed(&self, why: &str, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        centered(
            v_flex()
                .items_center()
                .gap_3()
                .max_w(px(460.))
                .child(badge(IconName::TriangleAlert, p.orange, px(56.)))
                .child(
                    div()
                        .text_size(px(17.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Ce document ne peut pas être ouvert"),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .text_center()
                        .line_height(relative(1.45))
                        .text_color(p.secondary)
                        .child(format!(
                            "{why}. Formats acceptés : PDF avec texte, Word (.docx), CSV, \
                             texte et Markdown."
                        )),
                )
                .child(
                    Button::new("retry")
                        .primary()
                        .label("Choisir un autre fichier…")
                        .mt_2()
                        .on_click(cx.listener(|app, _, _, cx| app.choose_file(cx))),
                ),
        )
    }
}

// ---------------------------------------------------------------------------
// The document
// ---------------------------------------------------------------------------

/// A paragraph or cell with its detected values highlighted and clickable.
/// `None` when it is blank.
fn rich_text(
    id: impl Into<ElementId>,
    session: &Session,
    segs: &[Segment],
    p: &Palette,
    this: WeakEntity<App>,
) -> Option<InteractiveText> {
    let mut text = String::new();
    let mut highlights = Vec::new();
    let mut clickable = Vec::new();
    let mut targets = Vec::new();
    for seg in segs {
        let start = text.len();
        text.push_str(&seg.text);
        let Some(id) = seg.entry else { continue };
        let entry = &session.entries[id];
        let range = start..text.len();
        let color = p.kind(entry.kind);
        let style = if entry.enabled {
            HighlightStyle {
                background_color: Some(p.tint(color)),
                underline: Some(UnderlineStyle {
                    thickness: px(1.5),
                    color: Some(color.opacity(0.85)),
                    wavy: false,
                }),
                ..Default::default()
            }
        } else {
            // Kept as it is: only a quiet dotted reminder.
            HighlightStyle {
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(p.tertiary),
                    wavy: true,
                }),
                ..Default::default()
            }
        };
        highlights.push((range.clone(), style));
        clickable.push(range);
        targets.push(id);
    }
    if text.trim().is_empty() {
        return None;
    }
    Some(
        InteractiveText::new(id, StyledText::new(text).with_highlights(highlights)).on_click(
            clickable,
            move |i, _, cx| {
                let id = targets[i];
                this.update(cx, |app, cx| {
                    if let Stage::Ready(s) = &app.stage {
                        let enabled = s.entries[id].enabled;
                        app.toggle(id, !enabled, cx);
                    }
                })
                .ok();
            },
        ),
    )
}

/// The line above the document: how to keep a value.
fn hint(text: &'static str, p: &Palette) -> Div {
    h_flex()
        .gap_1p5()
        .px_3()
        .py_1()
        .rounded_full()
        .bg(p.fill)
        .text_size(px(12.))
        .text_color(p.secondary)
        .child(
            Icon::new(IconName::MousePointerClick)
                .size(px(13.))
                .text_color(p.secondary),
        )
        .child(text)
}

/// Rows shown in the CSV preview; the export covers them all.
const PREVIEW_ROWS: usize = 200;
const CELL_WIDTH: f32 = 190.;

impl App {
    fn table_view(
        &self,
        session: &Session,
        table: &Table,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let column_entry = |c: usize| session.entries.iter().position(|e| e.column == Some(c));
        let line = p.separator;

        // Header: a masked column is tinted with its kind and toggles on click.
        let header = h_flex()
            .bg(p.chrome)
            .border_b_1()
            .border_color(line)
            .children((0..table.columns).map(|c| {
                let name = table
                    .cell(0, c)
                    .map(|i| session.document.paragraphs[i].clone())
                    .unwrap_or_default();
                let mut cell = div()
                    .id(("head", c))
                    .w(px(CELL_WIDTH))
                    .flex_none()
                    .px_3()
                    .py_2()
                    .border_r_1()
                    .border_color(line)
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD);
                let row = h_flex().gap_1p5().min_w_0();
                match column_entry(c) {
                    Some(id) => {
                        let entry = &session.entries[id];
                        let color = p.kind(entry.kind);
                        cell = cell
                            .cursor_pointer()
                            .when(entry.enabled, |d| d.bg(p.tint(color)))
                            .hover(|d| d.bg(p.fill))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if let Stage::Ready(s) = &app.stage {
                                    let enabled = s.entries[id].enabled;
                                    app.toggle(id, !enabled, cx);
                                }
                            }));
                        cell.child(
                            row.child(
                                Icon::new(if entry.enabled {
                                    kind_icon(entry.kind)
                                } else {
                                    IconName::EyeOff
                                })
                                .size(px(12.))
                                .text_color(if entry.enabled { color } else { p.tertiary }),
                            )
                            .child(div().truncate().child(name)),
                        )
                    }
                    None => cell.child(row.child(div().truncate().child(name))),
                }
            }));

        let rows = (1..table.rows.len().min(PREVIEW_ROWS + 1)).map(|r| {
            h_flex()
                .items_start()
                .border_b_1()
                .border_color(line)
                .when(r % 2 == 0, |d| d.bg(p.fill.opacity(0.35)))
                .children((0..table.columns).map(|c| {
                    let cell = div()
                        .w(px(CELL_WIDTH))
                        .flex_none()
                        .px_3()
                        .py_1p5()
                        .border_r_1()
                        .border_color(line)
                        .text_size(px(13.))
                        // One line per row, like a spreadsheet.
                        .truncate();
                    match table.cell(r, c).and_then(|i| {
                        rich_text(
                            ("cell", i),
                            session,
                            &session.segments_of(i),
                            p,
                            this.clone(),
                        )
                    }) {
                        Some(text) => cell.child(text),
                        None => cell,
                    }
                }))
        });
        let hidden = table.rows.len().saturating_sub(PREVIEW_ROWS + 1);

        v_flex()
            .w_full()
            .gap_2()
            .child(
                div()
                    .id("table")
                    .w_full()
                    .overflow_x_scroll()
                    .bg(p.page)
                    .rounded(px(10.))
                    .shadow_sm()
                    .border_1()
                    .border_color(line)
                    .child(v_flex().child(header).children(rows)),
            )
            .when(hidden > 0, |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.secondary)
                        .child(format!(
                            "Aperçu des {PREVIEW_ROWS} premières lignes : les {hidden} suivantes \
                             seront traitées de la même façon à l'export."
                        )),
                )
            })
    }

    fn review(
        &self,
        session: &Session,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if let Some(preview) = &self.preview {
            return h_flex()
                .size_full()
                .child(self.pdf_view(preview, cx))
                .child(self.inspector(session, cx));
        }
        let p = Palette::of(cx);

        // The document, as a page (or a table for CSV): detected values tinted
        // by kind; a click keeps a value as it is (a second click masks it again).
        let this = cx.entity().downgrade();
        let content: AnyElement = match session.document.table() {
            Some(table) => self.table_view(session, table, &p, cx).into_any_element(),
            None => {
                let paragraphs = session.segments().into_iter().enumerate().map(|(i, segs)| {
                    match rich_text(("para", i), session, &segs, &p, this.clone()) {
                        Some(text) => div()
                            .line_height(relative(1.7))
                            .child(text)
                            .into_any_element(),
                        None => div().h_3().into_any_element(),
                    }
                });
                v_flex()
                    .w_full()
                    .max_w(px(760.))
                    .bg(p.page)
                    .rounded(px(6.))
                    .shadow_md()
                    .border_1()
                    .border_color(p.separator)
                    .px(px(64.))
                    .py(px(56.))
                    .gap_3()
                    .text_size(px(15.))
                    .children(paragraphs)
                    .into_any_element()
            }
        };

        let document = div()
            .id("document")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .bg(p.canvas)
            .child(
                v_flex()
                    .items_center()
                    .pt_5()
                    .pb_10()
                    .px_8()
                    .gap_4()
                    .child(hint(
                        if session.document.table().is_some() {
                            "Cliquez un en-tête ou une valeur surlignée pour la garder telle quelle"
                        } else {
                            "Cliquez une donnée surlignée pour la garder telle quelle"
                        },
                        &p,
                    ))
                    .children(warning_box(&session.document.warnings, &p))
                    .child(content),
            );

        h_flex()
            .size_full()
            .child(document)
            .child(self.inspector(session, cx))
    }
}

// ---------------------------------------------------------------------------
// The inspector
// ---------------------------------------------------------------------------

impl App {
    fn inspector(&self, session: &Session, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::of(cx);
        let masked = session.entries.iter().filter(|e| e.enabled).count();
        let kept = session.entries.len() - masked;

        // Summary: the count, its split by kind, how it was found.
        let split: Vec<(PiiKind, usize)> = PiiKind::ALL
            .into_iter()
            .map(|k| {
                let n = session
                    .entries
                    .iter()
                    .filter(|e| e.enabled && e.kind == k)
                    .count();
                (k, n)
            })
            .filter(|(_, n)| *n > 0)
            .collect();
        let bar = h_flex()
            .w_full()
            .h(px(6.))
            .rounded_full()
            .overflow_hidden()
            .bg(p.fill)
            .children(split.iter().enumerate().map(|(i, &(k, n))| {
                div()
                    .h_full()
                    .w(relative(n as f32 / masked.max(1) as f32))
                    .bg(p.kind(k))
                    .when(i + 1 < split.len(), |d| d.border_r_2().border_color(p.card))
            }));
        let legend = h_flex()
            .flex_wrap()
            .gap_x_3()
            .gap_y_1()
            .children(split.iter().map(|&(k, n)| {
                h_flex()
                    .gap_1()
                    .text_size(px(11.))
                    .text_color(p.secondary)
                    .child(div().size(px(7.)).rounded_full().bg(p.kind(k)))
                    .child(format!("{} {n}", kind_title(k)))
            }));
        let summary = v_flex()
            .gap_3()
            .p_4()
            .rounded(px(12.))
            .bg(p.card)
            .border_1()
            .border_color(p.separator)
            .child(
                h_flex()
                    .gap_3()
                    .items_end()
                    .child(
                        div()
                            .text_size(px(34.))
                            .line_height(px(36.))
                            .font_weight(FontWeight::BOLD)
                            .child(masked.to_string()),
                    )
                    .child(
                        v_flex()
                            .pb(px(3.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(if masked > 1 {
                                        "données masquées"
                                    } else {
                                        "donnée masquée"
                                    }),
                            )
                            .child(div().text_size(px(12.)).text_color(p.secondary).child(
                                if kept > 0 {
                                    format!(
                                        "{} telle{} quelle{}",
                                        plural(kept, "gardée", "gardées"),
                                        if kept > 1 { "s" } else { "" },
                                        if kept > 1 { "s" } else { "" },
                                    )
                                } else {
                                    "aucune gardée en clair".to_string()
                                },
                            )),
                    ),
            )
            .when(masked > 0, |d| d.child(bar).child(legend))
            .child(note(
                IconName::Sparkles,
                if session.with_model {
                    "Détection : règles + IA locale"
                } else {
                    "Détection : règles seules"
                },
                p.secondary,
            ));

        // Replacement: labels or fake names, then the label language.
        let fakes = self.fakes;
        let lang = self.label_lang;
        let example = match (fakes, lang) {
            (true, _) => "Marc Leroy",
            (false, Lang::Fr) => "[PERSONNE_1]",
            (false, Lang::En) => "[PERSON_1]",
        };
        let this = cx.entity().downgrade();
        let this2 = this.clone();
        let person = p.kind(PiiKind::Person);
        let replace = v_flex()
            .gap_2()
            .child(section_title("Remplacer par", &p))
            .child(segmented(
                "mode",
                &["Étiquettes", "Noms fictifs"],
                usize::from(fakes),
                false,
                &p,
                move |i, _, cx| {
                    this.update(cx, |app, cx| {
                        app.fakes = i == 1;
                        cx.notify();
                    })
                    .ok();
                },
            ))
            .child(
                h_flex()
                    .px_1()
                    .gap_2()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .text_size(px(12.))
                            .child(div().text_color(p.secondary).child("Jean Dupont"))
                            .child(
                                Icon::new(IconName::ArrowRight)
                                    .size(px(12.))
                                    .text_color(p.tertiary),
                            )
                            .child(
                                div()
                                    .px_1()
                                    .rounded(px(4.))
                                    .bg(p.tint(person))
                                    .child(example),
                            ),
                    )
                    .when(!fakes, |row| {
                        row.child(div().w(px(84.)).child(segmented(
                            "lang",
                            &["FR", "EN"],
                            usize::from(lang == Lang::En),
                            true,
                            &p,
                            move |i, _, cx| {
                                this2
                                    .update(cx, |app, cx| {
                                        app.label_lang = if i == 0 { Lang::Fr } else { Lang::En };
                                        cx.notify();
                                    })
                                    .ok();
                            },
                        )))
                    }),
            );

        // Values, grouped by kind.
        let mut groups = Vec::new();
        for kind in PiiKind::ALL {
            let ids: Vec<usize> = session
                .entries
                .iter()
                .enumerate()
                .filter(|(_, e)| e.kind == kind)
                .map(|(i, _)| i)
                .collect();
            if ids.is_empty() {
                continue;
            }
            let color = p.kind(kind);
            let rows: Vec<AnyElement> = ids
                .iter()
                .map(|&id| {
                    let entry = &session.entries[id];
                    h_flex()
                        .min_h(px(36.))
                        .px_3()
                        .py_1()
                        .gap_2()
                        .child(if entry.column.is_some() {
                            // A whole column of a table.
                            Icon::new(IconName::Columns3)
                                .size(px(13.))
                                .flex_none()
                                .text_color(if entry.enabled { color } else { p.tertiary })
                                .into_any_element()
                        } else {
                            div()
                                .flex_none()
                                .size(px(7.))
                                .rounded_full()
                                .bg(if entry.enabled { color } else { p.fill })
                                .into_any_element()
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .when(!entry.enabled, |d| d.text_color(p.secondary))
                                .child(entry.text.clone()),
                        )
                        .when(entry.to_check, |r| {
                            r.child(capsule(
                                "à vérifier",
                                p.orange,
                                p.orange.opacity(if p.dark { 0.2 } else { 0.14 }),
                            ))
                        })
                        .when(entry.column.is_some(), |r| {
                            r.child(capsule(
                                plural(entry.occurrences, "cellule", "cellules"),
                                p.secondary,
                                p.fill,
                            ))
                        })
                        .when(entry.column.is_none() && entry.occurrences > 1, |r| {
                            r.child(capsule(
                                format!("×{}", entry.occurrences),
                                p.secondary,
                                p.fill,
                            ))
                        })
                        .when(entry.manual, |r| {
                            r.child(
                                Button::new(("remove", id))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::X))
                                    .tooltip("Retirer cet ajout")
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        if let Stage::Ready(session) = &mut app.stage {
                                            session.remove_manual(id);
                                            cx.notify();
                                        }
                                    })),
                            )
                        })
                        .child(
                            Switch::new(("entry", id))
                                .small()
                                .checked(entry.enabled)
                                .on_click(cx.listener(move |app, checked: &bool, _, cx| {
                                    app.toggle(id, *checked, cx)
                                })),
                        )
                        .into_any_element()
                })
                .collect();
            groups.push(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .px_1()
                            .child(badge(kind_icon(kind), color, px(18.)))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(kind_title(kind)),
                            )
                            .child(capsule(ids.len().to_string(), p.secondary, p.fill)),
                    )
                    .child(grouped(rows, &p)),
            );
        }

        let nothing = session.entries.is_empty().then(|| {
            v_flex()
                .items_center()
                .gap_2()
                .p_5()
                .rounded(px(12.))
                .bg(p.card)
                .border_1()
                .border_color(p.separator)
                .child(badge(IconName::Check, p.green, px(32.)))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Aucune donnée personnelle trouvée"),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_center()
                        .text_color(p.secondary)
                        .child("Ajoutez ci-dessous ce qui doit quand même être masqué."),
                )
        });

        // Manual addition.
        let add_button = |id: &'static str, icon: IconName, label: &'static str, kind: PiiKind| {
            Button::new(id)
                .small()
                .flex_1()
                .icon(Icon::new(icon))
                .label(label)
                .on_click(cx.listener(move |app, _, window, cx| app.add_manual(kind, window, cx)))
        };
        let add = v_flex()
            .gap_2()
            .child(section_title("Ajouter une donnée oubliée", &p))
            .child(
                v_flex()
                    .gap_2()
                    .p_3()
                    .rounded(px(12.))
                    .bg(p.card)
                    .border_1()
                    .border_color(p.separator)
                    .child(Input::new(&self.add_input))
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(add_button(
                                "add-person",
                                IconName::User,
                                "Personne",
                                PiiKind::Person,
                            ))
                            .child(add_button(
                                "add-org",
                                IconName::Building2,
                                "Organisation",
                                PiiKind::Organization,
                            )),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(add_button(
                                "add-loc",
                                IconName::MapPin,
                                "Lieu",
                                PiiKind::Location,
                            ))
                            .child(add_button(
                                "add-other",
                                IconName::Tag,
                                "Autre",
                                PiiKind::Other,
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(relative(1.4))
                            .text_color(p.secondary)
                            .child(
                                "Toutes ses occurrences seront masquées. « Autre » : \
                                 n° de dossier, plaque, nom de projet…",
                            ),
                    ),
            );

        // Export options.
        let mut options = vec![
            h_flex()
                .px_3()
                .py_2p5()
                .gap_3()
                .child(
                    // The label toggles too, like a macOS settings row.
                    v_flex()
                        .id("mapping-label")
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .cursor_pointer()
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.export_mapping = !app.export_mapping;
                            cx.notify();
                        }))
                        .child(div().text_size(px(13.)).child("Table de correspondance"))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .line_height(relative(1.4))
                                .text_color(p.secondary)
                                .child(
                                    "Pour retrouver les valeurs d'origine. Fichier séparé, \
                                     à garder en lieu sûr.",
                                ),
                        ),
                )
                .child(
                    Switch::new("mapping")
                        .small()
                        .checked(self.export_mapping)
                        .on_click(cx.listener(|app, checked: &bool, _, cx| {
                            app.export_mapping = *checked;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        ];
        if session.document.format == Format::Pdf {
            let (icon, color, text) = match session.document.pdf_refusal() {
                Some(why) => (
                    IconName::TriangleAlert,
                    p.orange,
                    format!("Attention : {why}."),
                ),
                None => (
                    IconName::Info,
                    p.secondary,
                    "La copie PDF garde la mise en page, sans les données masquées. Pour le \
                     texte seul, terminez le nom par .docx, .md ou .txt."
                        .to_string(),
                ),
            };
            options.push(
                h_flex()
                    .px_3()
                    .py_2p5()
                    .gap_2()
                    .items_start()
                    .child(
                        Icon::new(icon)
                            .size(px(14.))
                            .flex_none()
                            .mt(px(1.))
                            .text_color(color),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .line_height(relative(1.4))
                            .text_color(p.secondary)
                            .child(text),
                    )
                    .into_any_element(),
            );
        }
        let export = v_flex()
            .gap_2()
            .child(section_title("Export", &p))
            .child(grouped(options, &p));

        // After an export: where it went.
        let exported = self.last_export.clone().map(|out| {
            h_flex()
                .gap_3()
                .px_3()
                .py_2p5()
                .rounded(px(12.))
                .bg(p.green.opacity(if p.dark { 0.16 } else { 0.1 }))
                .border_1()
                .border_color(p.green.opacity(0.3))
                .child(badge(IconName::Check, p.green, px(24.)))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Copie enregistrée"),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(p.secondary)
                                .truncate()
                                .child(file_name(&out)),
                        ),
                )
                .child(
                    Button::new("reveal")
                        .small()
                        .label("Afficher")
                        .tooltip(platform::REVEAL)
                        .on_click(move |_, _, cx| cx.reveal_path(&out)),
                )
        });

        v_flex()
            .id("inspector")
            .w(px(INSPECTOR_WIDTH))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .bg(p.chrome)
            .border_l_1()
            .border_color(p.separator)
            .px_4()
            .pt_4()
            .pb_8()
            .gap_6()
            .children(exported)
            .child(summary)
            .child(replace)
            .children(nothing)
            .children(groups)
            .child(add)
            .child(export)
    }
}

fn main() {
    // Documents opened from the Finder or dropped on the Dock icon. macOS may send
    // them before the window exists, so they wait in a queue.
    let (opened, to_open) = async_channel::unbounded::<PathBuf>();
    let application = gpui_kit::application()
        // The default bundle holds ~100 icons only: map-pin, download… would draw blank.
        .with_assets(gpui_kit::assets::AllAssets);
    application.on_open_urls(move |urls| {
        // One document at a time: the last one wins.
        if let Some(path) = urls
            .iter()
            .filter_map(|u| platform::file_from_url(u))
            .next_back()
        {
            opened.try_send(path).ok();
        }
    });
    application.run(move |cx| {
        gpui_kit::init(cx);
        // A single window: closing it quits, on macOS too.
        cx.set_quit_mode(QuitMode::LastWindowClosed);
        let settings = Settings::load();
        look::apply(settings.appearance, None, cx);

        cx.bind_keys([
            KeyBinding::new(platform::keys::OPEN, Open, None),
            KeyBinding::new(platform::keys::CLOSE, Close, None),
            KeyBinding::new(platform::keys::EXPORT, Export, None),
            KeyBinding::new(platform::keys::QUIT, Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.set_menus(menus(settings.appearance));

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1200.), px(800.)), cx)),
            window_min_size: Some(size(px(900.), px(580.))),
            // Ties the window to `sosie-desktop.desktop` (icon, name) on Linux.
            app_id: Some("sosie-desktop".into()),
            titlebar: Some(TitlebarOptions {
                // Traffic lights centred in the taller toolbar.
                traffic_light_position: Some(point(px(20.), px(TOOLBAR_HEIGHT / 2. - 7.))),
                ..TitleBar::title_bar_options()
            }),
            ..TitleBar::window_options()
        };
        // `sosie-desktop file.docx` (or "Open with"): open it right away.
        let initial = std::env::args_os().nth(1).map(PathBuf::from);
        gpui_kit::open_window(options, cx, move |window, cx| {
            let view = cx.new(|cx| {
                let mut app = App::new(settings, window, cx);
                if let Some(path) = initial {
                    app.open(path, cx);
                }
                app
            });
            let weak = view.downgrade();
            cx.spawn(async move |cx| {
                while let Ok(path) = to_open.recv().await {
                    if weak.update(cx, |app, cx| app.open(path, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
            // Menu actions reach the view even when nothing has focus.
            let weak = view.downgrade();
            cx.on_action(move |_: &Open, cx| {
                weak.update(cx, |app, cx| app.choose_file(cx)).ok();
            });
            let weak = view.downgrade();
            cx.on_action(move |_: &Close, cx| {
                weak.update(cx, |app, cx| app.close(cx)).ok();
            });
            for (appearance, weak) in Appearance::ALL.into_iter().zip([
                view.downgrade(),
                view.downgrade(),
                view.downgrade(),
            ]) {
                let set = move |cx: &mut gpui_kit::App| {
                    weak.update(cx, |app, cx| app.set_appearance(appearance, cx))
                        .ok();
                };
                match appearance {
                    Appearance::System => cx.on_action(move |_: &LookSystem, cx| set(cx)),
                    Appearance::Light => cx.on_action(move |_: &LookLight, cx| set(cx)),
                    Appearance::Dark => cx.on_action(move |_: &LookDark, cx| set(cx)),
                };
            }
            let weak = view.downgrade();
            let handle = window.window_handle();
            cx.on_action(move |_: &Export, cx| {
                let weak = weak.clone();
                handle
                    .update(cx, |_, window, cx| {
                        weak.update(cx, |app, cx| app.export(window, cx)).ok();
                    })
                    .ok();
            });
            cx.new(|cx| Root::new(view, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
