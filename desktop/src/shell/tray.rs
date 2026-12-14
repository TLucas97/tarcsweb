use super::{Desktop, attention};
use crate::{
    i18n::{tr, trf},
    protocol::{
        ClientMessage, ContentJob, ContentJobState, ContentKind, DockState, OpenMode, SeqEvent,
        ServerEvent, ShellInfoKind,
    },
};
use async_channel::Sender;
use gpui::{Context, Task, Window};
#[cfg(all(unix, not(target_os = "macos")))]
use ksni::{
    Icon, Status, ToolTip, Tray, TrayMethods,
    menu::{MenuItem, StandardItem, SubMenu},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::LazyLock,
    time::Duration,
};

#[derive(Clone, PartialEq, Eq)]
struct Approval {
    session: String,
    row: String,
    tool: String,
    text: String,
    can_answer: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct Entry {
    label: String,
    approval: Approval,
}

#[derive(Clone)]
enum Command {
    Show,
    Quit,
    Open(Approval),
    Answer(Approval, bool),
    Surface(OpenMode),
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Activity {
    #[default]
    Idle,
    Working,
    NeedsYou,
}

#[derive(Default)]
pub(super) struct Approvals {
    permission: HashMap<String, BTreeMap<String, Approval>>,
    content: HashMap<String, Approval>,
    sent: Option<Snapshot>,
    quitting: bool,
    snapshots: Option<Sender<Snapshot>>,
    _task: Option<Task<()>>,
}

#[derive(Clone, PartialEq)]
struct Snapshot {
    entries: Vec<Entry>,
    activity: Activity,
    summary: String,
    // Other views this tarcsweb can open now, with their labels.
    surfaces: Vec<(OpenMode, &'static str)>,
    show: &'static str,
    open: &'static str,
    approve: &'static str,
    deny: &'static str,
    open_in: &'static str,
    quit: &'static str,
}

impl Snapshot {
    fn new(
        entries: Vec<Entry>,
        activity: Activity,
        summary: String,
        surfaces: Vec<(OpenMode, &'static str)>,
    ) -> Self {
        Self {
            entries,
            activity,
            summary,
            surfaces,
            show: tr("Show window"),
            open: tr("Open##verb"),
            approve: tr("Approve"),
            deny: tr("Deny"),
            open_in: tr("Open in"),
            quit: tr("Quit tarcsweb"),
        }
    }
}

impl Approvals {
    pub(super) fn start(window: &Window, cx: &Context<Desktop>) -> Self {
        let (snapshots, updates) = async_channel::bounded::<Snapshot>(1);
        let (actions, commands) = async_channel::bounded(16);
        let snapshot = Snapshot::new(Vec::new(), Activity::Idle, String::new(), Vec::new());
        let task = cx.spawn_in(window, async move |weak, cx| {
            // Plasma may still be starting. ksni also re-registers when the watcher returns.
            #[cfg(all(unix, not(target_os = "macos")))]
            let result = (ApprovalTray { actions, snapshot })
                .assume_sni_available(true)
                .spawn()
                .await;
            #[cfg(any(windows, target_os = "macos"))]
            let result = NativeTray::new(actions, &snapshot);
            super::platform::record(
                "tray",
                result.as_ref().map(|_| ()).map_err(ToString::to_string),
            );
            let Ok(handle) = result else { return };
            #[cfg(any(windows, target_os = "macos"))]
            let mut handle = handle;
            loop {
                use futures_lite::future::race;
                let changed = race(async { updates.recv().await.ok().map(Ok) }, async {
                    commands.recv().await.ok().map(Err)
                })
                .await;
                match changed {
                    Some(Ok(snapshot)) => {
                        #[cfg(any(windows, target_os = "macos"))]
                        if let Err(error) = handle.update(&snapshot) {
                            super::platform::record("tray", Err(error.to_string()));
                        }
                        #[cfg(all(unix, not(target_os = "macos")))]
                        if handle
                            .update(|tray| tray.snapshot = snapshot)
                            .await
                            .is_none()
                        {
                            break;
                        }
                    }
                    Some(Err(event)) => {
                        #[cfg(all(unix, not(target_os = "macos")))]
                        let (command, token) = event;
                        #[cfg(any(windows, target_os = "macos"))]
                        let (command, token) = match event {
                            Some(id) => {
                                let Some(command) = handle.commands.get(&id) else {
                                    continue;
                                };
                                (command.clone(), None)
                            }
                            None => (Command::Show, None),
                        };
                        if weak
                            .update_in(cx, |app, window, cx| {
                                app.on_tray_command(command, token, window, cx)
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    None => break,
                }
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            handle.shutdown().await;
        });
        Self {
            snapshots: Some(snapshots),
            _task: Some(task),
            ..Self::default()
        }
    }

    pub(super) fn retain_sessions(&mut self, keep: impl Fn(&str) -> bool) {
        self.permission.retain(|session, _| keep(session));
    }

    pub(super) fn disconnect(&mut self) {
        self.permission.clear();
        self.content.clear();
    }

    pub(super) fn observe_events(&mut self, session: &str, events: &[SeqEvent], replace: bool) {
        if replace {
            self.permission.remove(session);
        }
        for event in events {
            match &event.body {
                ServerEvent::Permission {
                    id,
                    tool,
                    title,
                    summary,
                    questions,
                    plan,
                    ..
                } => {
                    self.permission
                        .entry(session.to_owned())
                        .or_default()
                        .insert(
                            id.clone(),
                            Approval {
                                session: session.to_owned(),
                                row: id.clone(),
                                tool: tool.rsplit("__").next().unwrap_or(tool).to_owned(),
                                text: short_text(title.as_deref().unwrap_or(summary)),
                                can_answer: questions.is_none() && plan.is_none(),
                            },
                        );
                }
                ServerEvent::PermissionResolved { id, .. } | ServerEvent::ToolResult { id, .. } => {
                    if let Some(pending) = self.permission.get_mut(session) {
                        pending.remove(id);
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn observe_content(&mut self, job: &ContentJob) {
        if job.state != ContentJobState::AwaitingApproval {
            self.content.remove(&job.id);
            return;
        }
        let tool = match job.kind {
            ContentKind::Video => "Video",
            ContentKind::Image => "Image",
            ContentKind::Voice => "Voice",
            ContentKind::Sfx => "Sound effect",
            ContentKind::Music => "Music",
            ContentKind::Transcript => "Transcription",
            ContentKind::Unknown(_) => "Content job",
        };
        self.content.insert(
            job.id.clone(),
            Approval {
                session: job.session_id.clone().unwrap_or_default(),
                row: job
                    .tool_use_id
                    .as_ref()
                    .map_or_else(String::new, |id| format!("content:{id}")),
                tool: tr(tool).to_owned(),
                text: short_text(&job.title),
                can_answer: false,
            },
        );
    }
}

fn short_text(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = text.chars();
    let mut short: String = chars.by_ref().take(80).collect();
    if chars.next().is_some() {
        short.push('…');
    }
    short
}

impl Desktop {
    pub(super) fn sync_tray(&mut self) {
        let Some(snapshots) = &self.tray.snapshots else {
            return;
        };
        if snapshots.is_closed() {
            return;
        }
        let mut entries: Vec<_> = self
            .tray
            .permission
            .values()
            .flat_map(BTreeMap::values)
            .chain(self.tray.content.values())
            .map(|approval| {
                let name = self
                    .store
                    .roster
                    .iter()
                    .find(|session| session.id == approval.session)
                    .map_or("tarcsweb", |session| session.name.as_str());
                let mut approval = approval.clone();
                approval.can_answer &= self.can_write();
                Entry {
                    label: format!("{name} · {} · {}", approval.tool, approval.text),
                    approval,
                }
            })
            .collect();
        entries.sort_by(|a, b| {
            (&a.label, &a.approval.session, &a.approval.row).cmp(&(
                &b.label,
                &b.approval.session,
                &b.approval.row,
            ))
        });
        let connected = self.store.connected();
        let roster = if connected { self.store.roster.as_slice() } else { &[] };
        let waiting: BTreeSet<&str> = roster
            .iter()
            .filter(|session| session.needs_you)
            .map(|session| session.id.as_str())
            .chain(entries.iter().map(|entry| entry.approval.session.as_str()))
            .collect();
        let working = roster
            .iter()
            .filter(|session| {
                session.state == DockState::Working && !waiting.contains(session.id.as_str())
            })
            .count();
        let activity = match (waiting.len(), working) {
            (0, 0) => Activity::Idle,
            (0, _) => Activity::Working,
            _ => Activity::NeedsYou,
        };
        let count = |n: usize, one: &'static str, many: &'static str| {
            (n > 0).then(|| trf(if n == 1 { one } else { many }, &[("n", &n)]))
        };
        let summary = [
            count(waiting.len(), "{n} needs you", "{n} need you"),
            count(working, "{n} working", "{n} working"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        // The server opens these only when the desktop app hosts it.
        let settings = self.store.settings.as_ref().filter(|_| connected);
        let surfaces = settings
            .filter(|s| s.shell.as_ref().is_some_and(|shell| shell.kind == ShellInfoKind::Tauri))
            .and_then(|s| s.engines.as_ref())
            .into_iter()
            .flatten()
            .filter(|engine| {
                engine.available && matches!(engine.mode, OpenMode::Desktop | OpenMode::ChromeApp)
            })
            .map(|engine| (engine.mode.clone(), crate::engine::label(&engine.mode)))
            .collect();
        let snapshot = Snapshot::new(entries, activity, summary, surfaces);
        if self.tray.sent.as_ref() != Some(&snapshot) {
            self.tray.sent = Some(snapshot.clone());
            let _ = snapshots.force_send(snapshot);
        }
    }

    // The server confirmed a tray quit and is shutting down.
    pub(super) fn tray_quit_confirmed(&mut self, cx: &mut Context<Self>) {
        if self.tray.quitting {
            Self::quit_all(cx);
        }
    }

    // Exit code 5 tells the desktop app that started this client to quit too.
    fn quit_all(cx: &mut Context<Self>) {
        crate::EXIT_CODE.store(crate::EXIT_QUIT_ALL, std::sync::atomic::Ordering::Release);
        cx.quit();
    }

    fn on_tray_command(
        &mut self,
        command: Command,
        token: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            Command::Quit => {
                if self.tray.quitting {
                    return;
                }
                if !(self.store.connected() && self.request(ClientMessage::Quit)) {
                    return Self::quit_all(cx);
                }
                self.tray.quitting = true;
                // A server that never answers must not keep the client open.
                cx.spawn(async move |_, cx| {
                    cx.background_executor().timer(Duration::from_secs(5)).await;
                    let _ = cx.update(|cx| {
                        crate::EXIT_CODE
                            .store(crate::EXIT_QUIT_ALL, std::sync::atomic::Ordering::Release);
                        cx.quit();
                    });
                })
                .detach();
            }
            Command::Show => attention::raise(window, cx, token),
            Command::Open(approval) => {
                attention::raise(window, cx, token);
                self.open_shell_target(approval.session, approval.row, window, cx);
            }
            Command::Answer(approval, allow) => {
                if self
                    .tray
                    .permission
                    .get(&approval.session)
                    .and_then(|entries| entries.get(&approval.row))
                    .is_some_and(|pending| pending == &approval && pending.can_answer)
                {
                    self.send_permission_answer(
                        ClientMessage::PermissionAnswer {
                            session_id: approval.session,
                            id: approval.row,
                            allow,
                            reply: None,
                        },
                        cx,
                    );
                    self.sync_tray();
                }
            }
            Command::Surface(mode) => {
                let id = format!("gpui-tray-{:016x}", rand::random::<u64>());
                self.request(ClientMessage::OpenSurface {
                    id,
                    mode,
                    path: None,
                });
            }
        }
        cx.notify();
    }
}

#[cfg(any(windows, target_os = "macos"))]
type Icon = image::RgbaImage;

#[cfg(any(windows, target_os = "macos"))]
struct NativeTray {
    icon: tray_icon::TrayIcon,
    commands: HashMap<tray_icon::menu::MenuId, Command>,
}

#[cfg(any(windows, target_os = "macos"))]
impl NativeTray {
    fn new(
        actions: Sender<Option<tray_icon::menu::MenuId>>,
        snapshot: &Snapshot,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        use tray_icon::{
            MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent, menu::MenuEvent,
        };

        // GPUI pumps Win32 and AppKit on this foreground task's thread.
        let icon = TrayIconBuilder::new()
            .with_icon(Self::image(snapshot.activity)?)
            .with_menu_on_left_click(false)
            .with_tooltip("tarcsweb")
            .build()?;
        let mut tray = Self {
            icon,
            commands: HashMap::new(),
        };
        tray.update(snapshot)?;
        let menu = actions.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let _ = menu.try_send(Some(event.id));
        }));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                let _ = actions.try_send(None);
            }
        }));
        Ok(tray)
    }

    fn image(activity: Activity) -> Result<tray_icon::Icon, Box<dyn std::error::Error>> {
        let image = ICONS[activity as usize]
            .last()
            .ok_or("missing tray image")?;
        Ok(tray_icon::Icon::from_rgba(
            image.as_raw().clone(),
            image.width(),
            image.height(),
        )?)
    }

    fn update(&mut self, snapshot: &Snapshot) -> Result<(), Box<dyn std::error::Error>> {
        use tray_icon::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};

        let menu = Menu::new();
        let mut commands = HashMap::new();
        let mut item = |label: &str, command| {
            let item = MenuItem::new(label.replace('&', "&&"), true, None);
            commands.insert(item.id().clone(), command);
            item
        };
        menu.append(&item(snapshot.show, Command::Show))?;
        if !snapshot.entries.is_empty() {
            menu.append(&PredefinedMenuItem::separator())?;
        }
        for entry in &snapshot.entries {
            let approval = &entry.approval;
            let open = Command::Open(approval.clone());
            if approval.can_answer {
                let submenu = Submenu::new(entry.label.replace('&', "&&"), true);
                submenu.append(&item(
                    snapshot.approve,
                    Command::Answer(approval.clone(), true),
                ))?;
                submenu.append(&item(
                    snapshot.deny,
                    Command::Answer(approval.clone(), false),
                ))?;
                submenu.append(&PredefinedMenuItem::separator())?;
                submenu.append(&item(snapshot.open, open))?;
                menu.append(&submenu)?;
            } else {
                menu.append(&item(&entry.label, open))?;
            }
        }
        if !snapshot.surfaces.is_empty() {
            menu.append(&PredefinedMenuItem::separator())?;
            let submenu = Submenu::new(snapshot.open_in, true);
            for (mode, label) in &snapshot.surfaces {
                submenu.append(&item(label, Command::Surface(mode.clone())))?;
            }
            menu.append(&submenu)?;
        }
        menu.append(&PredefinedMenuItem::separator())?;
        menu.append(&item(snapshot.quit, Command::Quit))?;
        self.icon.set_menu(Some(Box::new(menu)));
        self.commands = commands;
        self.icon.set_icon(Some(Self::image(snapshot.activity)?))?;
        let tooltip = if snapshot.summary.is_empty() {
            "tarcsweb".to_owned()
        } else {
            format!("tarcsweb · {}", snapshot.summary)
        };
        self.icon.set_tooltip(Some(tooltip))?;
        Ok(())
    }
}

// The app icon with a status dot: amber when someone needs you, green while sessions work.
static ICONS: LazyLock<[Vec<Icon>; 3]> = LazyLock::new(|| {
    const SOURCES: [&[u8]; 2] = [
        attention::ICON,
        include_bytes!("../../../src-tauri/icons/64x64.png"),
    ];
    let variant = |dot: Option<[u8; 3]>| -> Vec<Icon> {
        SOURCES
            .iter()
            .filter_map(|bytes| image::load_from_memory(bytes).ok())
            .map(|icon| {
                let mut rgba = icon.into_rgba8();
                let size = rgba.width().min(rgba.height()) as f32;
                if let Some(color) = dot {
                    let radius = size * 0.22;
                    let center = size - radius - size * 0.02;
                    for (x, y, px) in rgba.enumerate_pixels_mut() {
                        let distance = ((x as f32 + 0.5 - center).powi(2)
                            + (y as f32 + 0.5 - center).powi(2))
                        .sqrt();
                        // A dark ring keeps the dot readable on light and dark panels.
                        let fill = if distance <= radius - size * 0.06 {
                            color
                        } else if distance <= radius {
                            [30, 29, 26]
                        } else {
                            continue;
                        };
                        *px = image::Rgba([fill[0], fill[1], fill[2], 255]);
                    }
                }
                #[cfg(any(windows, target_os = "macos"))]
                {
                    rgba
                }
                #[cfg(all(unix, not(target_os = "macos")))]
                Icon {
                    width: rgba.width() as i32,
                    height: rgba.height() as i32,
                    data: rgba
                        .chunks_exact(4)
                        .flat_map(|px| [px[3], px[0], px[1], px[2]])
                        .collect(),
                }
            })
            .collect()
    };
    [
        variant(None),
        variant(Some([116, 194, 154])),
        variant(Some([232, 182, 76])),
    ]
});

#[cfg(all(unix, not(target_os = "macos")))]
struct ApprovalTray {
    actions: Sender<(Command, Option<String>)>,
    snapshot: Snapshot,
}

#[cfg(all(unix, not(target_os = "macos")))]
impl Tray for ApprovalTray {
    fn id(&self) -> String {
        crate::APP_ID.to_owned()
    }

    fn title(&self) -> String {
        "tarcsweb".to_owned()
    }

    fn status(&self) -> Status {
        match self.snapshot.activity {
            Activity::NeedsYou => Status::NeedsAttention,
            Activity::Idle | Activity::Working => Status::Active,
        }
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        ICONS[match self.snapshot.activity {
            Activity::Idle => 0,
            Activity::Working => 1,
            Activity::NeedsYou => 2,
        }]
        .clone()
    }

    fn attention_icon_pixmap(&self) -> Vec<Icon> {
        self.icon_pixmap()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: "tarcsweb".to_owned(),
            description: self.snapshot.summary.clone(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _: i32, _: i32) {
        let _ = self
            .actions
            .try_send((Command::Show, ksni::current_xdg_activation_token()));
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let snapshot = &self.snapshot;
        let item = |label: &str, command: Command| -> MenuItem<Self> {
            StandardItem {
                label: label.replace('_', "__"),
                activate: Box::new(move |tray: &mut Self| {
                    let _ = tray
                        .actions
                        .try_send((command.clone(), ksni::current_xdg_activation_token()));
                }),
                ..Default::default()
            }
            .into()
        };
        let submenu = |label: &str, submenu: Vec<MenuItem<Self>>| -> MenuItem<Self> {
            SubMenu {
                label: label.replace('_', "__"),
                submenu,
                ..Default::default()
            }
            .into()
        };
        let mut menu = vec![item(snapshot.show, Command::Show)];
        if !snapshot.entries.is_empty() {
            menu.push(MenuItem::Separator);
        }
        // Approvals the tray can answer get their actions beside Open; the rest open their row.
        menu.extend(snapshot.entries.iter().map(|entry| {
            let open = Command::Open(entry.approval.clone());
            if entry.approval.can_answer {
                submenu(
                    &entry.label,
                    vec![
                        item(snapshot.approve, Command::Answer(entry.approval.clone(), true)),
                        item(snapshot.deny, Command::Answer(entry.approval.clone(), false)),
                        MenuItem::Separator,
                        item(snapshot.open, open),
                    ],
                )
            } else {
                item(&entry.label, open)
            }
        }));
        if !snapshot.surfaces.is_empty() {
            menu.push(MenuItem::Separator);
            menu.push(submenu(
                snapshot.open_in,
                snapshot
                    .surfaces
                    .iter()
                    .map(|(mode, label)| item(label, Command::Surface(mode.clone())))
                    .collect(),
            ));
        }
        menu.push(MenuItem::Separator);
        menu.push(item(snapshot.quit, Command::Quit));
        menu
    }
}
