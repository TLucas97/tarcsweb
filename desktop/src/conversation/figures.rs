use crate::{
    i18n::{tr, trf},
    live_frame,
    shell::Desktop,
    theme::{CODE_FONT, Palette},
};
use gpui::{
    AnyElement, App, AppContext as _, ElementId, Global, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderImage, Rgba, SharedString, StatefulInteractiveElement as _,
    Styled as _, WeakEntity, Window, canvas, div, img, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    text::{InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
        MarkdownPlugin, markdown_ast::Node},
};
use serde_json::json;
use std::{collections::HashMap, hash::{Hash, Hasher}, sync::Arc};

const MAX_ENTRIES: usize = 80;
const MAX_BYTES: usize = 48 * 1024 * 1024;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Kind {
    Diagram,
    DisplayMath,
    InlineMath,
}

impl Kind {
    fn language(self) -> &'static str {
        if self == Self::Diagram { "mermaid" } else { "math" }
    }

    fn error_message(self) -> &'static str {
        if self == Self::Diagram {
            "Could not draw the diagram: {error}"
        } else {
            "Could not draw the formula: {error}"
        }
    }
}

#[derive(Clone)]
struct Figure {
    kind: Kind,
    source: SharedString,
    hash: u64,
}

impl Figure {
    fn new(kind: Kind, source: &str) -> Self {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        source.hash(&mut hash);
        kind.hash(&mut hash);
        Self { kind, source: source.to_owned().into(), hash: hash.finish() }
    }
}

#[derive(Clone)]
struct Still {
    image: Arc<RenderImage>,
    width: u32,
    height: u32,
    baseline: f32,
}

#[derive(Clone)]
enum ResultState {
    Pending,
    Ready(Still),
    Failed(SharedString),
}

#[derive(Default)]
struct Figures {
    entries: HashMap<u64, (ResultState, u64)>,
    used: usize,
    clock: u64,
    // Every figure fills the same column, so a new one starts at the last measured width instead of jumping from 320px.
    last_width: Option<Pixels>,
}

impl Global for Figures {}

impl Figures {
    fn get(&mut self, key: u64) -> Option<ResultState> {
        self.clock += 1;
        let (value, touched) = self.entries.get_mut(&key)?;
        *touched = self.clock;
        Some(value.clone())
    }

    fn finish(cx: &mut App, key: u64, value: ResultState) {
        let cache = cx.default_global::<Self>();
        if let ResultState::Ready(still) = &value {
            cache.used += still.bytes();
        }
        cache.clock += 1;
        cache.entries.insert(key, (value, cache.clock));
        let mut evicted = Vec::new();
        while cache.entries.len() > MAX_ENTRIES || cache.used > MAX_BYTES {
            let oldest = cache.entries.iter()
                .filter(|(_, (value, _))| !matches!(value, ResultState::Pending))
                .min_by_key(|(_, (_, touched))| *touched)
                .map(|(key, _)| *key);
            let Some(oldest) = oldest else { break };
            if let Some((ResultState::Ready(still), _)) = cache.entries.remove(&oldest) {
                cache.used -= still.bytes();
                evicted.push(still.image);
            }
        }
        for image in evicted {
            cx.drop_image(image, None);
        }
    }
}

impl Still {
    fn bytes(&self) -> usize {
        // Captures store 4 bytes per pixel at twice the logical density.
        self.width as usize * self.height as usize * 16
    }

    fn image(&self, width: Pixels) -> impl IntoElement {
        img(self.image.clone()).w(width).h(width * (self.height as f32 / self.width as f32))
    }
}

#[derive(Clone)]
struct Renderer {
    desktop: WeakEntity<Desktop>,
    row: (usize, SharedString),
    palette: Palette,
}

impl Renderer {
    fn prepare(&self, figure: &Figure, font: u32, cx: &mut App) -> (Job, Option<ResultState>) {
        let origin = live_frame::origin(&self.desktop, cx);
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        figure.hash.hash(&mut hash);
        (self.palette.appearance as u8).hash(&mut hash);
        origin.hash(&mut hash);
        font.hash(&mut hash);
        let key = hash.finish();
        let found = cx.default_global::<Figures>().get(key);
        let job = Job {
            key, figure: figure.clone(), origin, font, renderer: self.clone(),
        };
        (job, found)
    }

    fn refresh(&self, cx: &mut App) {
        let (index, row) = &self.row;
        let _ = self.desktop.update(cx, |app, cx| {
            if *index < app.list.item_count()
                && app.store.active.transcript.rows.get(*index).is_some_and(|item| &item.id == row)
            {
                app.list.remeasure_items(*index..*index + 1);
            }
            cx.notify();
        });
        cx.refresh_windows();
    }

    fn showing_source(&self, key: &SharedString, cx: &App) -> bool {
        let (index, row) = &self.row;
        self.desktop.upgrade().and_then(|app| {
            app.read(cx).store.active.transcript.rows.get(*index)
                .filter(|item| &item.id == row)
                .map(|item| item.open.contains(key))
        }).unwrap_or(false)
    }

    fn toggle_source(&self, key: &SharedString, cx: &mut App) {
        let (index, row) = &self.row;
        let _ = self.desktop.update(cx, |app, cx| {
            let Some(item) = app.store.active.transcript.rows.get_mut(*index)
                .filter(|item| &item.id == row) else { return };
            if !item.open.remove(key) {
                item.open.insert(key.clone());
            }
            app.list.remeasure_items(*index..*index + 1);
            cx.notify();
        });
    }
}

struct Job {
    key: u64,
    figure: Figure,
    origin: Option<String>,
    font: u32,
    renderer: Renderer,
}

impl Job {
    fn start(self, cx: &mut App) {
        let Self { key, figure, origin, font, renderer } = self;
        let cache = cx.default_global::<Figures>();
        if cache.entries.contains_key(&key) {
            return;
        }
        let Some(origin) = origin else {
            Figures::finish(cx, key, ResultState::Failed(tr("the renderer did not load").into()));
            renderer.refresh(cx);
            return;
        };
        cache.entries.insert(key, (ResultState::Pending, cache.clock));
        let svg = cx.svg_renderer();
        let palette = renderer.palette;
        let task = cx.background_spawn(async move {
            draw(&svg, &figure, &origin, font, palette).await
        });
        cx.spawn(async move |cx| {
            let value = match task.await {
                Ok(still) => ResultState::Ready(still),
                Err(error) => ResultState::Failed(error.into()),
            };
            cx.update(|cx| {
                Figures::finish(cx, key, value);
                renderer.refresh(cx);
            });
        }).detach();
    }
}

pub(super) fn extensions(
    extensions: MarkdownExtensions,
    desktop: WeakEntity<Desktop>,
    row: (usize, SharedString),
    palette: Palette,
    multiplier: f32,
    live: bool,
) -> MarkdownExtensions {
    let renderer = Renderer { desktop, row, palette };
    let inline = renderer.clone();
    let extensions = extensions
        .block_parser(move |node, context| {
            let raw = context.node_source(node)?;
            let (kind, source) = match node {
                Node::Code(code) => {
                    if live && !super::fence_closed(raw) {
                        return None;
                    }
                    let kind = match code.lang.as_deref()? {
                        "mermaid" => Kind::Diagram,
                        "math" => Kind::DisplayMath,
                        _ => return None,
                    };
                    (kind, &code.value)
                }
                Node::Math(math) if !live || raw.trim_end().ends_with("$$") => {
                    (Kind::DisplayMath, &math.value)
                }
                Node::Paragraph(paragraph) => match paragraph.children.as_slice() {
                    [Node::InlineMath(math)] if raw.trim().starts_with("$$") => {
                        (Kind::DisplayMath, &math.value)
                    }
                    _ => return None,
                },
                _ => return None,
            };
            Some(MarkdownNode::new("tarcsweb-figure", Figure::new(kind, source))
                .text(source.clone()).markdown(raw.to_owned()))
        })
        .block_renderer("tarcsweb-figure", move |node, window, cx| {
            let Some(figure) = node.data::<Figure>() else { return div().into_any_element() };
            renderer.block(figure, node, multiplier, window, cx)
        });
    if live { extensions } else { extensions.plugin(InlineMath(inline)) }
}

impl Renderer {
    fn block(&self, figure: &Figure, node: &MarkdownNode, scale: f32, window: &mut Window, cx: &mut App) -> AnyElement {
        let (job, found) = self.prepare(figure, (16. * scale).round() as u32, cx);
        let (key, offset) = (job.key, node.source_range().map_or(0, |range| range.start));
        let source_key: SharedString = format!("figure-{offset}-{:x}", figure.hash).into();
        let layout_id = ElementId::Name(source_key.clone());
        let layout = window.use_keyed_state(layout_id.clone(), cx, |_, _| None::<Pixels>);
        let showing_source = self.showing_source(&source_key, cx);
        let measured_width = *layout.read(cx);
        let width = measured_width.or_else(|| cx.try_global::<Figures>().and_then(|figures| figures.last_width));
        let ready =matches!(&found, Some(ResultState::Ready(_)));
        let retry = matches!(&found, Some(ResultState::Failed(_)));
        let controls = div().flex().items_center().justify_between().px_2()
            .text_size(px(12. * scale)).text_color(self.palette.muted)
            .child(figure.kind.language())
            .when(ready || retry, |bar| {
                let renderer = self.clone();
                bar.child(Button::new("figure-toggle").small().ghost().label(tr(if retry {
                    "Retry"
                } else if showing_source {
                    "Show diagram"
                } else {
                    "Show code"
                })).on_click(move |_, window, cx| {
                    if retry {
                        cx.default_global::<Figures>().entries.remove(&key);
                    } else {
                        renderer.toggle_source(&source_key, cx);
                    }
                    window.refresh();
                }))
            });
        let body = match found.as_ref() {
            Some(ResultState::Ready(still)) if !showing_source => {
                let available = width.unwrap_or(px(320.)) - px(24.);
                let width = px(still.width as f32).min(available.max(px(1.)));
                div().flex().justify_center().p(px(12.)).child(still.image(width)).into_any_element()
            }
            other => div().px_2().pb_2()
                .child(div().id("figure-source").overflow_x_scroll().whitespace_nowrap()
                    .font_family(CODE_FONT).text_size(px(13. * scale))
                    .children(figure.source.lines().map(|line| div().child(if line.is_empty() {
                        " ".to_owned()
                    } else {
                        line.to_owned()
                    }))))
                .when_some(other.and_then(|value| match value {
                    ResultState::Failed(error) => Some(error),
                    _ => None,
                }), |body, error| {
                    body.child(div().text_color(self.palette.muted).text_size(px(12. * scale))
                        .child(trf(figure.kind.error_message(), &[("error", error)])))
                }).into_any_element(),
        };
        div().id(layout_id).w_full().relative().min_w_0().flex().flex_col()
            .border_1().border_color(self.palette.line).rounded_md().bg(self.palette.surface)
            .child(controls).child(body)
            .child(canvas(move |bounds, window, cx| {
                let measured = bounds.size.width;
                if measured_width != Some(measured) {
                    window.defer(cx, move |window, cx| {
                        cx.default_global::<Figures>().last_width = Some(measured);
                        layout.update(cx, |state, cx| {
                            *state = Some(measured);
                            cx.notify();
                        });
                        window.refresh();
                    });
                }
                if found.is_none() && near(bounds, window) {
                    window.defer(cx, move |_, cx| job.start(cx));
                }
            }, |_, _, _, _| {}).absolute().inset_0())
            .into_any_element()
    }
}

struct InlineMath(Renderer);

struct PlainDollars;

impl MarkdownPlugin for InlineMath {
    fn name(&self) -> &str { "tarcsweb-inline-math" }

    fn parse(&self, node: &Node, context: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::InlineMath(math) = node else { return None };
        let raw = context.node_source(node)?;
        // Only $$ starts math, as on the web (Markdown.tsx): "$5 and $10" stays text.
        if !raw.starts_with("$$") {
            return Some(MarkdownNode::new(self.name(), PlainDollars).text(raw.to_owned()).markdown(raw.to_owned()));
        }
        Some(MarkdownNode::new(self.name(), Figure::new(Kind::InlineMath, &math.value))
            .text(raw.to_owned()).markdown(raw.to_owned()))
    }

    fn render_inline(&self, node: &MarkdownNode, context: &InlineRenderContext, _: &mut Window, cx: &mut App) -> Option<InlineElement> {
        if node.data::<PlainDollars>().is_some() {
            return Some(InlineElement::new(div().text_size(context.font_size()).child(node.as_text().to_owned())));
        }
        let figure = node.data::<Figure>()?;
        let (job, found) = self.0.prepare(figure, f32::from(context.font_size()).round() as u32, cx);
        let (key, offset) = (job.key, node.source_range().map_or(0, |range| range.start));
        let source_key: SharedString = format!("inline-math-{offset}-{:x}", figure.hash).into();
        let id = ElementId::Name(source_key.clone());
        let showing_source = self.0.showing_source(&source_key, cx);
        let mut baseline = None;
        let content = match found.as_ref() {
            Some(ResultState::Ready(still)) if !showing_source => {
                let width = px(still.width as f32).min(px(300.));
                baseline = Some(px(still.baseline) * (f32::from(width) / still.width as f32));
                still.image(width).into_any_element()
            }
            _ => div().whitespace_nowrap().font_family(CODE_FONT)
                .text_size(context.font_size()).child(node.as_text().to_owned()).into_any_element(),
        };
        let retry = matches!(&found, Some(ResultState::Failed(_)));
        let content = if matches!(&found, Some(ResultState::Ready(_))) {
            let label = tr(if showing_source { "Show diagram" } else { "Show code" });
            let renderer = self.0.clone();
            Button::new("inline-math-toggle").text().p_0().h_auto().min_h_0().cursor_pointer()
                .accessibility_label(label).tooltip(label).child(content)
                .on_click(move |_, _, cx| {
                    renderer.toggle_source(&source_key, cx);
                }).into_any_element()
        } else {
            content
        };
        let element = div().id(id).relative().flex().flex_row().items_baseline().child(content)
            .when(retry, |el| el.child(Button::new("inline-math-retry").small().ghost().label(tr("Retry"))
                .on_click(move |_, window, cx| {
                    cx.default_global::<Figures>().entries.remove(&key);
                    window.refresh();
                })))
            .when(found.is_none(), |el| el.child(canvas(move |bounds, window, cx| {
                if near(bounds, window) {
                    window.defer(cx, move |_, cx| job.start(cx));
                }
            }, |_, _, _, _| {}).absolute().inset_0()));
        let inline = InlineElement::new(element);
        Some(if let Some(baseline) = baseline { inline.with_baseline(baseline) } else { inline })
    }
}

fn near(bounds: gpui::Bounds<Pixels>, window: &Window) -> bool {
    window.is_visible() && !bounds.intersect(&window.content_mask().bounds.dilate(px(120.))).is_empty()
}

async fn draw(renderer: &gpui::SvgRenderer, figure: &Figure, origin: &str, font: u32, palette: Palette) -> Result<Still, String> {
    let assets = format!("{origin}/figure-assets/");
    let color = |value| {
        let Rgba { r, g, b, .. } = Rgba::from(value);
        format!("rgb({} {} {})", (r * 255.).round(), (g * 255.).round(), (b * 255.).round())
    };
    let document = format!(
        r#"<!doctype html><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src {assets}; style-src 'unsafe-inline' {assets}; font-src {assets}">
<style>
body {{ margin: 0; color: {}; font: {font}px system-ui; }}
#figure {{ display: inline-block; padding: 2px; white-space: nowrap;
  --pele-bg: {}; --pele-fg: {}; --pele-muted: {}; --pele-line: {}; --pele-surface: {};
  --pele-surface-alt: {}; --pele-border: {}; --pele-accent: {};
}}
#figure > svg {{ display: block; }}
#figure .katex-display {{ margin: 0; }}
</style>
<div id="figure"></div>"#,
        color(palette.ink), color(palette.surface), color(palette.ink), color(palette.muted),
        color(palette.muted), color(palette.soft), color(palette.line), color(palette.line2), color(palette.accent_text),
    );
    let arguments = json!([assets, figure.source.as_ref(), figure.kind == Kind::Diagram, figure.kind == Kind::DisplayMath]);
    let expression = format!("({DRAW})(...{arguments})");
    let (image, width, height, baseline) = live_frame::capture_still(renderer, document, expression).await?;
    Ok(Still { image, width, height, baseline })
}

const DRAW: &str = r#"async (assets, source, diagram, display) => {
    const figure = document.querySelector('#figure');
    let marker;
    try {
        if (diagram) {
            const [{render}, {default: purify}] = await Promise.all([
                import(assets + 'pele.mjs'), import(assets + 'purify.mjs')
            ]);
            const {svg, width, height} = render(source, {
                fontFamily: 'system-ui, sans-serif', images: false, links: false
            });
            figure.innerHTML = purify.sanitize(svg, {USE_PROFILES: {svg: true}});
            const el = figure.querySelector('svg');
            el.style.width = width + 'px';
            el.style.height = height + 'px';
        } else {
            const css = document.createElement('link');
            css.rel = 'stylesheet';
            css.href = assets + 'katex.min.css';
            const loaded = new Promise((resolve, reject) => {
                css.onload = resolve;
                css.onerror = reject;
            });
            document.head.append(css);
            const [{default: katex}] = await Promise.all([import(assets + 'katex.mjs'), loaded]);
            katex.render(source, figure, {
                displayMode: display, output: 'html', throwOnError: true,
                trust: false, strict: 'ignore', maxSize: 20, maxExpand: 1000
            });
            if (!display) {
                marker = document.createElement('span');
                marker.style.display = 'inline-block';
                figure.append(marker);
            }
        }
        figure.getBoundingClientRect();
        await document.fonts.ready;
        let {width, height} = figure.getBoundingClientRect();
        figure.style.zoom = Math.min(1, 1023 / width, 1023 / height);
        ({width, height} = figure.getBoundingClientRect());
        return {
            width: Math.ceil(width),
            height: Math.ceil(height),
            baseline: marker?.getBoundingClientRect().top ?? height
        };
    } catch (err) {
        return {error: err instanceof Error ? err.message.split('\n')[0].slice(0, 200) : ''};
    }
}"#;
