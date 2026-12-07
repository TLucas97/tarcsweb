use crate::i18n::tr;
use crate::{
    protocol::{ClientMessage, UiNode},
    shell::Desktop,
    theme::{CODE_FONT, TypeRole},
};
use gpui::{
    AnyElement, App, Context, FocusHandle, FontWeight, Image, ImageFormat, InteractiveElement,
    IntoElement, ParentElement, Role, StatefulInteractiveElement, Styled, Window, div, img,
    prelude::FluentBuilder, px, relative, rgb, rgba,
};
use gpui_component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    text::TextView,
};
use serde_json::Value;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct PluginFocus {
    target: Option<(String, Vec<f64>, String, Option<String>)>,
    handle: Option<FocusHandle>,
}

struct PluginAction {
    parent: Vec<f64>,
    index: usize,
    element: Option<AnyElement>,
}

impl Desktop {
    pub(crate) fn plugin_notice_button(
        &self,
        id: impl Into<gpui::ElementId>,
        label: impl Into<gpui::SharedString>,
        primary: bool,
        quiet: bool,
        cx: &App,
    ) -> Button {
        let p = self.palette;
        let track = p.appearance.color("--track").unwrap_or(p.hover);
        // Stronger than the web's --soft, which is ~1.1:1 on --surface; quiet buttons keep only the ring.
        let (background, foreground, hover, ring) = if quiet {
            (p.surface.opacity(0.), p.muted, track, p.line2)
        } else if primary {
            (p.fill, p.on_fill, p.fill, p.fill)
        } else {
            (track, p.ink, p.line2, p.line2)
        };
        Button::new(id).cursor_pointer()
            .label(label)
            .custom(ButtonCustomVariant::new(cx)
                .color(background)
                .foreground(foreground)
                .hover(hover)
                .active(hover))
            // The custom variant paints only 20% of its colour, so the fill is set here.
            .bg(background)
            .text_color(foreground)
            .small()
            .flex_none()
            .h_auto()
            .px(px(9.))
            .py(px(2.))
            .rounded(px(7.))
            .border_1()
            .border_color(ring)
            .text_size(self.text_scale.size(TypeRole::Meta))
            .line_height(self.text_scale.size(TypeRole::Meta) * 1.5)
            .font_weight(FontWeight::NORMAL)
    }

    pub(crate) fn render_plugin_band(
        &self,
        in_panel: bool,
        tag: Option<&str>,
        action: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let band = self
            .store
            .current
            .as_deref()
            .and_then(|id| self.store.plugin_bands.get(id).map(|tree| (id, tree)));
        let mut focus = self.panel_ui.plugin_focus.borrow_mut();
        let Some((id, tree)) = band else {
            *focus = PluginFocus::default();
            return None;
        };
        let target = self
            .can_write()
            .then(|| autofocus(tree, &mut Vec::new()))
            .flatten()
            .map(|(path, plugin, key)| (id.to_owned(), path, plugin, key));
        if focus.target != target {
            focus.handle = target.as_ref().map(|_| cx.focus_handle());
            focus.target = target;
            if let Some(handle) = focus.handle.clone()
                && !crate::shell::modal_open(window, cx)
            {
                window.defer(cx, move |window, cx| {
                    if !crate::shell::modal_open(window, cx) {
                        handle.focus(window, cx);
                    }
                });
            }
        }
        let button_focus = focus
            .target
            .as_ref()
            .zip(focus.handle.as_ref())
            .map(|((_, path, _, _), handle)| (path.as_slice(), handle));
        let stripped = tag.map(|tag| {
            let mut tree = tree.clone();
            strip_tag(&mut tree, &mut Some(tag));
            drop_star_indent(&mut tree);
            tree
        });
        let tree = stripped.as_ref().unwrap_or(tree);
        let mut action = action_slot(tree, &mut Vec::new(), &mut Vec::new()).map(|(parent, index)| {
            PluginAction { parent, index, element: Some(action) }
        });
        let body_size = self.text_scale.shell(15.);
        Some(
            div()
                .id("plugin-band")
                .role(Role::Region)
                .aria_label(tr("Plugin notice"))
                .w_full()
                .min_w_0()
                .when(in_panel, |el| el.pt(px(4.)).pb(px(2.)).px(px(12.)))
                .when(!in_panel, |el| el
                    .max_h(px(440.).min(window.viewport_size().height * 0.46))
                    .overflow_y_scroll()
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(12.))
                    .shadow(vec![gpui::BoxShadow {
                        color: self.palette.line,
                        blur_radius: px(0.),
                        spread_radius: px(1.),
                        offset: gpui::point(px(0.), px(0.)),
                        inset: false,
                    }])
                    .bg(self.palette.surface))
                .text_size(body_size)
                .line_height(body_size * 1.5)
                .child(self.render_plugin_node(id, tree, &[], button_focus, &mut action, false, cx))
                .into_any_element(),
        )
    }

    fn render_plugin_node(
        &self,
        session: &str,
        node: &UiNode,
        path: &[f64],
        focus: Option<(&[f64], &FocusHandle)>,
        action: &mut Option<PluginAction>,
        inline_buttons: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let element = match node {
            // min_w_0 lets a run beside other inline nodes shrink and wrap instead of overflowing.
            UiNode::Text(text) => return div().min_w_0().child(text.clone()).into_any_element(),
            UiNode::Element(element) => element,
            _ => return div().into_any_element(),
        };
        let prop = |key: &str| element.props.as_ref()?.get(key);
        let string = |key| prop(key).and_then(Value::as_str);
        let number = |key| prop(key).and_then(Value::as_f64).map(|value| value as f32);
        let flag = |key| prop(key).and_then(Value::as_bool).unwrap_or(false);
        let column = matches!(string("flexDirection"), Some("column" | "column-reverse"));
        let nodes = element.children.as_deref().unwrap_or_default();
        let inline = !column && (inline_buttons || nodes.iter().any(|node| matches!(
            node, UiNode::Element(child) if matches!(child.r#type.as_str(), "Text" | "span" | "b" | "Markdown")
        )));
        let mut children = || {
            let extra_index = action.as_ref().filter(|extra| extra.parent == path).map(|extra| extra.index);
            // The app's action takes the right margin of the plugin's button wrapper beside it, like the web.
            let extra_gap = extra_index
                .and_then(|index| nodes.get(index).or_else(|| nodes.get(index.checked_sub(1)?)))
                .and_then(|node| match node {
                    UiNode::Element(like) if like.r#type != "Button" => like.props.as_ref(),
                    _ => None,
                })
                .and_then(|props| props.get("marginRight").or_else(|| props.get("marginX"))?.as_f64())
                .map(|cells| px(cells as f32 * 3.));
            let mut children = Vec::new();
            for (index, node) in nodes.iter().enumerate() {
                if extra_index == Some(index)
                    && let Some(extra) = action.as_mut().and_then(|extra| extra.element.take())
                {
                    children.push(div().flex().when(!inline, |el| el.mt(px(12.))).when_some(extra_gap, |el, gap| el.mr(gap)).child(extra).into_any_element());
                }
                if matches!(node, UiNode::Text(text) if text.is_empty()) {
                    continue;
                }
                let mut child_path = path.to_vec();
                child_path.push(index as f64);
                children.push(self.render_plugin_node(session, node, &child_path, focus, action, inline, cx));
            }
            if extra_index == Some(nodes.len())
                && let Some(extra) = action.as_mut().and_then(|extra| extra.element.take())
            {
                children.push(div().flex().when(!inline, |el| el.mt(px(12.))).when_some(extra_gap, |el, gap| el.mr(gap)).child(extra).into_any_element());
            }
            children
        };
        let palette = self.palette;
        match element.r#type.as_str() {
            "Box" | "div" => {
                let margin = number("margin");
                let pad = number("padding");
                let edge = |key, axis, default, unit| {
                    number(key)
                        .or_else(|| number(axis))
                        .map(|n| n * unit)
                        .or(default)
                        .map(px)
                };
                let mut node = div()
                    .flex()
                    .min_w_0()
                    .when_some(number("gap"), |node, gap| node.gap(px(gap * 3.)))
                    .when_some(number("flexGrow"), |node, grow| node.flex_grow(grow))
                    .when_some(number("flexShrink"), |node, shrink| {
                        node.flex_shrink(shrink)
                    })
                    .when(string("flexWrap") == Some("wrap"), |node| node.flex_wrap())
                    .when_some(
                        edge("marginTop", "marginY", margin.map(|n| n * 6.), 6.)
                            .filter(|_| !matches!(path, [] | [0.])),
                        |node, value| node.mt(value),
                    )
                    .when_some(
                        edge("marginBottom", "marginY", margin.map(|n| n * 6.), 6.),
                        |node, value| node.mb(value),
                    )
                    .when_some(
                        edge("marginLeft", "marginX", margin.map(|n| n * 6.), 3.),
                        |node, value| node.ml(value),
                    )
                    .when_some(
                        edge("marginRight", "marginX", margin.map(|n| n * 6.), 3.),
                        |node, value| node.mr(value),
                    )
                    .when_some(
                        edge("paddingTop", "paddingY", pad.map(|n| n * 3.), 6.),
                        |node, value| node.pt(value),
                    )
                    .when_some(
                        edge("paddingBottom", "paddingY", pad.map(|n| n * 3.), 6.),
                        |node, value| node.pb(value),
                    )
                    .when_some(
                        edge("paddingLeft", "paddingX", pad.map(|n| n * 3.), 3.),
                        |node, value| node.pl(value),
                    )
                    .when_some(
                        edge("paddingRight", "paddingX", pad.map(|n| n * 3.), 3.),
                        |node, value| node.pr(value),
                    )
                    .when(
                        string("borderStyle").is_some_and(|style| !style.is_empty()),
                        |node| node.rounded(px(8.)).border_1().border_color(palette.line),
                    );
                if let Some(width) = string("width") {
                    if let Some(value) = width.strip_suffix('%').and_then(|n| n.parse::<f32>().ok())
                    {
                        node = node.w(relative(value / 100.));
                    } else if let Some(value) =
                        width.strip_suffix("px").and_then(|n| n.parse::<f32>().ok())
                    {
                        node = node.w(px(value));
                    }
                }
                node = match string("flexDirection") {
                    Some("column") => node.flex_col(),
                    Some("column-reverse") => node.flex_col_reverse(),
                    Some("row-reverse") => node.flex_row_reverse(),
                    _ => node,
                };
                node = match string("alignItems") {
                    Some("center") => node.items_center(),
                    Some("flex-end") => node.items_end(),
                    Some("flex-start") => node.items_start(),
                    Some("baseline") => node.items_baseline(),
                    _ if !column => node.items_center(),
                    _ => node.items_stretch(),
                };
                node = match string("justifyContent") {
                    Some("center") => node.justify_center(),
                    Some("flex-end") => node.justify_end(),
                    Some("space-between") => node.justify_between(),
                    Some("space-around") => node.justify_around(),
                    Some("space-evenly") => node.justify_evenly(),
                    _ => node.justify_start(),
                };
                node.children(children()).into_any_element()
            }
            "Text" | "span" | "b" => {
                let color = if flag("dimColor") {
                    Some(palette.muted)
                } else {
                    string("color").and_then(|color| match color {
                        "subtle" | "inactive" | "secondaryText" => Some(palette.muted),
                        "text" => Some(palette.ink),
                        "claude" | "suggestion" | "permission" => Some(palette.accent),
                        "success" => palette.appearance.color("--green"),
                        "error" => Some(palette.red),
                        "warning" => Some(palette.amber),
                        hex if hex.starts_with('#') => {
                            let value = u32::from_str_radix(&hex[1..], 16).ok()?;
                            match hex.len() {
                                4 => Some(
                                    rgb(((value & 0xf00) << 8
                                        | (value & 0x0f0) << 4
                                        | (value & 0x00f))
                                        * 17)
                                    .into(),
                                ),
                                7 => Some(rgb(value).into()),
                                9 => Some(rgba(value).into()),
                                _ => None,
                            }
                        }
                        _ => None,
                    })
                };
                let plain = nodes.iter().map(|node| match node {
                    UiNode::Text(text) => Some(text.as_str()),
                    _ => None,
                }).collect::<Option<String>>();
                let text = div()
                    .min_w_0()
                    .when_some(color, |node, color| node.text_color(color))
                    .when(flag("bold") || element.r#type == "b", |node| {
                        node.font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(flag("italic"), |node| node.italic())
                    .when(flag("underline"), |node| node.underline())
                    .when(!flag("underline") && flag("strikethrough"), |node| {
                        node.line_through()
                    })
                    .when(
                        matches!(string("wrap"), Some("truncate" | "truncate-end")),
                        |node| node.line_clamp(1),
                    );
                match plain {
                    Some(plain) => text.child(plain),
                    None => text.flex().children(children()),
                }.into_any_element()
            }
            "Button" => {
                let path_id = path
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(".");
                let key = string("key").map(str::to_owned);
                let dim = flag("dimColor") || string("role") == Some("dismiss");
                let mut button = self.plugin_notice_button(
                    format!("plugin-button-{path_id}"),
                    if nodes.is_empty() { string("label").unwrap_or_default().to_owned() } else { String::new() },
                    string("variant") == Some("primary"),
                    dim,
                    cx,
                )
                    .when(!inline_buttons, |button| button.mt(px(12.)))
                    .when_some(
                        focus.filter(|(target, _)| *target == path),
                        |button, (_, handle)| button.track_focus(handle),
                    )
                    .disabled(element.press.is_none() || !self.can_write())
                    .children(children());
                if let Some(press) = &element.press {
                    let message = ClientMessage::UiPress {
                        session_id: session.into(),
                        key,
                        plugin: press.plugin.clone(),
                        path: path.to_vec(),
                        href: None,
                    };
                    button = button.on_click(cx.listener(move |app, _, _, cx| {
                        if app.can_write() {
                            app.request(message.clone());
                            cx.notify();
                        }
                    }));
                }
                button.into_any_element()
            }
            "Link" => {
                let href = string("href").unwrap_or_default();
                let label = string("label").unwrap_or(href).to_owned();
                if href.starts_with("https://") || href.starts_with("http://") {
                    let href = href.to_owned();
                    let desktop = cx.weak_entity();
                    Button::new(format!("plugin-link-{path:?}")).cursor_pointer()
                        .link()
                        .small()
                        .label(label)
                        .on_click(move |_, window, cx| {
                            if !crate::conversation::open_app_link(&href, &desktop, window, cx) {
                                cx.open_url(&href);
                            }
                        })
                        .into_any_element()
                } else {
                    div().child(label).into_any_element()
                }
            }
            "Markdown" => div()
                .when(flag("dimColor"), |node| node.text_color(palette.muted))
                .child(
                    TextView::markdown(
                        format!("plugin-md-{path:?}"),
                        string("text").unwrap_or_default().to_owned(),
                    )
                    .image_source(|_| gpui::ImageSource::Custom(Arc::new(|_, _| None)))
                    .on_link_click({
                        let desktop = cx.weak_entity();
                        move |url, event, window, cx| {
                            if !event.is_right_click()
                                && !crate::conversation::open_app_link(url, &desktop, window, cx)
                                && (url.starts_with("https://") || url.starts_with("http://"))
                            {
                                cx.open_url(url);
                            }
                        }
                    }),
                )
                .into_any_element(),
            "Code" => div()
                .font_family(CODE_FONT)
                .rounded(px(6.))
                .bg(palette.soft)
                .p(px(6.))
                .child(string("source").unwrap_or_default().to_owned())
                .into_any_element(),
            "Svg" => {
                let source = string("source").unwrap_or_default();
                div()
                    .id(format!("plugin-svg-{path:?}"))
                    .role(Role::Image)
                    .aria_label(string("alt").unwrap_or_default().to_owned())
                    .child(
                        img(Arc::new(Image::from_bytes(
                            ImageFormat::Svg,
                            source.as_bytes().to_vec(),
                        )))
                        .max_w_full()
                        .when_some(number("width"), |image, width| image.w(px(width)))
                        .when_some(number("height"), |image, height| image.h(px(height))),
                    )
                    .into_any_element()
            }
            _ => div().into_any_element(),
        }
    }
}

fn action_slot(
    node: &UiNode,
    path: &mut Vec<f64>,
    counts: &mut Vec<usize>,
) -> Option<(Vec<f64>, usize)> {
    let UiNode::Element(element) = node else { return None };
    if element.r#type == "Button" && !counts.is_empty() {
        let mut parent = counts.len() - 1;
        while parent > 0 && counts[parent] == 1 {
            parent -= 1;
        }
        let dismiss = element.props.as_ref().and_then(|props| props.get("role"))
            .and_then(Value::as_str) == Some("dismiss");
        return Some((path[..parent].to_vec(), path[parent] as usize + usize::from(!dismiss)));
    }
    let children = element.children.as_deref().unwrap_or_default();
    counts.push(children.len());
    let slot = children.iter().enumerate().rev().find_map(|(index, child)| {
        path.push(index as f64);
        let slot = action_slot(child, path, counts);
        path.pop();
        slot
    });
    counts.pop();
    slot
}

// The CLI indents its button row two cells to sit under the text after "✦ "; with the star gone, so is the indent.
fn drop_star_indent(node: &mut UiNode) {
    let UiNode::Element(element) = node else { return };
    if let Some(props) = &mut element.props
        && props.get("marginLeft").and_then(Value::as_f64) == Some(2.)
    {
        props.remove("marginLeft");
    }
    for child in element.children.iter_mut().flatten() {
        drop_star_indent(child);
    }
}

fn strip_tag<'a>(node: &mut UiNode, phase: &mut Option<&'a str>) {
    let Some(tag) = *phase else { return };
    match node {
        UiNode::Text(text) => {
            let leaf = text.trim_start();
            if leaf.trim_end() == "✦" || leaf.is_empty() {
                text.clear();
                return;
            }
            if let Some(rest) = leaf.strip_prefix(tag) {
                let rest = rest.trim_start();
                *phase = rest.is_empty().then_some("");
                *text = rest.strip_prefix('·').unwrap_or(rest).trim_start().to_owned();
            } else {
                *phase = None;
            }
        }
        UiNode::Element(element) => {
            if let Some(children) = &mut element.children {
                for child in children {
                    strip_tag(child, phase);
                }
            } else {
                *phase = None;
            }
        }
        UiNode::Unknown(_) => *phase = None,
    }
}

fn autofocus(node: &UiNode, path: &mut Vec<f64>) -> Option<(Vec<f64>, String, Option<String>)> {
    let UiNode::Element(element) = node else {
        return None;
    };
    if element.r#type == "Button"
        && let Some(props) = &element.props
        && props.get("autoFocus").and_then(Value::as_bool) == Some(true)
        && let Some(press) = &element.press
    {
        let key = props.get("key").and_then(Value::as_str).map(str::to_owned);
        return Some((path.clone(), press.plugin.clone(), key));
    }
    for (index, child) in element.children.iter().flatten().enumerate() {
        path.push(index as f64);
        let found = autofocus(child, path);
        path.pop();
        if found.is_some() {
            return found;
        }
    }
    None
}
