use crate::i18n::{tr, trf};
use crate::{
    protocol::{ClientMessage, ServerMessageTree, TreeFile},
    shell::Desktop,
    theme::{CODE_FONT, dialog as kit},
};
use gpui::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, Role,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
};
use gpui_kit_assets::IconName;

#[derive(Default)]
pub(super) struct FileBrowse {
    session: String,
    path: String,
    file: Option<String>,
    tree: Option<ServerMessageTree>,
    preview: Option<TreeFile>,
}

impl FileBrowse {
    pub fn show_tree(&mut self, session: &str, path: &str, tree: &ServerMessageTree) {
        if self.session == session && self.path == path {
            self.tree = Some(tree.clone());
        }
    }

    pub fn show_file(&mut self, session: &str, path: &str, file: TreeFile) {
        if self.session == session && self.file.as_deref() == Some(path) {
            self.preview = Some(file);
        }
    }
}

struct TreeView {
    desktop: Entity<Desktop>,
}

impl Desktop {
    pub(super) fn open_file_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.store.current.clone() else {
            return;
        };
        self.panel_ui.file_browse = Some(FileBrowse {
            session,
            ..FileBrowse::default()
        });
        self.browse_dir(String::new(), cx);
        let desktop = cx.entity();
        let view = cx.new(|cx: &mut Context<TreeView>| {
            cx.observe(&desktop, |_, _, cx| cx.notify()).detach();
            TreeView { desktop }
        });
        let desktop = cx.weak_entity();
        let p = self.palette;
        window.open_dialog(cx, move |dialog, window, cx| {
            let desktop = desktop.clone();
            kit::compact_frame(dialog, 680., p, window, cx)
                .child(kit::titled_body(tr("Browse files"), p).child(view.clone()))
                .on_close(move |_, _, cx| {
                    let _ = desktop.update(cx, |app, cx| {
                        app.panel_ui.file_browse = None;
                        cx.notify();
                    });
                })
        });
    }

    fn browse_dir(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(browse) = &mut self.panel_ui.file_browse else {
            return;
        };
        let session_id = browse.session.clone();
        browse.path.clone_from(&path);
        browse.file = None;
        browse.preview = None;
        browse.tree = None;
        self.request(ClientMessage::TreeList { session_id, path });
        cx.notify();
    }

    fn browse_file(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(browse) = &mut self.panel_ui.file_browse else {
            return;
        };
        let session_id = browse.session.clone();
        browse.file = Some(path.clone());
        browse.preview = None;
        self.request(ClientMessage::TreeRead { session_id, path });
        cx.notify();
    }
}

impl Render for TreeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.desktop.read(cx);
        let p = app.palette;
        let root = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .h(px(450.).min(window.viewport_size().height * 0.61));
        let Some(browse) = &app.panel_ui.file_browse else {
            return root;
        };
        let path = &browse.path;
        let parent = path
            .rsplit_once('/')
            .map_or("", |(parent, _)| parent)
            .to_owned();
        let contents = if browse.file.is_some() {
            let text = browse.preview.as_ref().map_or_else(
                || tr("Loading…").to_owned(),
                |preview| {
                    preview
                        .error
                        .clone()
                        .or_else(|| preview.text.clone())
                        .unwrap_or_else(|| {
                            if preview.binary {
                                tr("Binary file")
                            } else {
                                tr("File is too large to preview")
                            }
                            .to_owned()
                        })
                },
            );
            div()
                .font_family(CODE_FONT)
                .text_size(px(13.))
                .child(text)
                .into_any_element()
        } else {
            match &browse.tree {
                Some(ServerMessageTree::Case1 { entries, more, .. }) => div()
                    .flex()
                    .flex_col()
                    .when(entries.is_empty(), |rows| {
                        rows.child(tr("This folder is empty"))
                    })
                    .children(entries.iter().map(|entry| {
                        let folder = entry.dir;
                        let path = if path.is_empty() {
                            entry.name.clone()
                        } else {
                            format!("{path}/{}", entry.name)
                        };
                        Button::new(path.clone()).cursor_pointer()
                            .ghost()
                            .small()
                            .w_full()
                            .min_w_0()
                            .justify_start()
                            .icon(if folder {
                                IconName::Folder
                            } else {
                                IconName::File
                            })
                            .accessibility_label(entry.name.clone())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(entry.name.clone()),
                            )
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.desktop.update(cx, |app, cx| {
                                    if folder {
                                        app.browse_dir(path.clone(), cx);
                                    } else {
                                        app.browse_file(path.clone(), cx);
                                    }
                                });
                            }))
                    }))
                    .when(*more > 0., |rows| {
                        rows.child(
                            div()
                                .px(px(6.))
                                .text_color(p.muted)
                                .child(trf("{count} more entries", &[("count", &format!("{more:.0}"))])),
                        )
                    })
                    .into_any_element(),
                Some(ServerMessageTree::Error { error, .. }) => div()
                    .text_color(p.red)
                    .child(error.clone())
                    .into_any_element(),
                None => div()
                    .text_color(p.muted)
                    .child(tr("Loading…"))
                    .into_any_element(),
            }
        };
        root.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .when(browse.file.is_some() || !path.is_empty(), |line| {
                    line.child(
                        Button::new("up-directory").cursor_pointer()
                            .ghost()
                            .small()
                            .icon(IconName::ArrowLeft)
                            .accessibility_label(if browse.file.is_some() {
                                tr("Back to files")
                            } else {
                                tr("Parent folder")
                            })
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.desktop.update(cx, |app, cx| {
                                    if let Some(browse) = &mut app.panel_ui.file_browse
                                        && browse.file.take().is_some()
                                    {
                                        browse.preview = None;
                                        cx.notify();
                                    } else {
                                        app.browse_dir(parent.clone(), cx);
                                    }
                                });
                            })),
                    )
                })
                .child(
                    div()
                        .truncate()
                        .child(browse.file.as_ref().cloned().unwrap_or_else(|| {
                            if path.is_empty() {
                                tr("Project files").to_owned()
                            } else {
                                path.clone()
                            }
                        })),
                ),
        )
        .child(
            div()
                .id("folder-entries")
                .role(Role::Region)
                .aria_label(tr("Project files"))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(contents),
        )
    }
}
