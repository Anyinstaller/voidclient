use std::sync::mpsc::{self, Receiver, Sender};

use rune::tok::motion;
use rune::{
    Align, Color, Cx, El, Image, ImageCache, Key, KeyEvent, ScrollSpec, Spring, SurfaceFit,
    TextEdit, TextStyle, Tx, Waker, col, el, row, text, text_input,
};

use crate::aip::{InstallOperation, InstallProgress, InstallState};
use crate::config::{Background, ClientConfig, color_is_dark};
use crate::folders::{
    DirectoryEntry, home_directory, list_directories, nearest_existing_directory,
};
use crate::worker::{self, BackendCommand, BackendEvent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    ZhCn,
    EnUs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Language,
    Setup,
    Installing,
    Finished,
    Fatal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct InstallResult {
    success: bool,
    error: String,
    operation: Option<InstallOperation>,
}

#[derive(Clone, Debug)]
struct FolderPicker {
    path: String,
    parent: String,
    entries: Vec<DirectoryEntry>,
    error: String,
}

pub struct State {
    config: ClientConfig,
    phase: Phase,
    language: Language,
    location: TextEdit,
    start_menu: bool,
    desktop_shortcut: bool,
    setup_error: String,
    connected: bool,
    fatal_message: String,
    progress: Option<InstallProgress>,
    install_state: Option<InstallState>,
    install_state_pending: bool,
    install_state_location: String,
    result: Option<InstallResult>,
    picker: Option<FolderPicker>,
    icon: Option<Image>,
    background: Option<Image>,
    commands: Sender<BackendCommand>,
    command_rx: Option<Receiver<BackendCommand>>,
    events: Receiver<BackendEvent>,
    events_tx: Sender<BackendEvent>,
    exit_requested: bool,
    quitting: bool,
}

impl State {
    pub fn new(config: ClientConfig) -> Self {
        let (commands, command_rx) = mpsc::channel();
        let (events_tx, events) = mpsc::channel();
        Self {
            language: default_language(),
            location: TextEdit::new(config.defaults.install_location.clone()),
            start_menu: config.defaults.create_start_menu_folder,
            desktop_shortcut: config.defaults.create_desktop_shortcut,
            config,
            phase: Phase::Language,
            setup_error: String::new(),
            connected: false,
            fatal_message: String::new(),
            progress: None,
            install_state: None,
            install_state_pending: false,
            install_state_location: String::new(),
            result: None,
            picker: None,
            icon: None,
            background: None,
            commands,
            command_rx: Some(command_rx),
            events,
            events_tx,
            exit_requested: false,
            quitting: false,
        }
    }

    fn tr(&self, zh: &'static str, en: &'static str) -> &'static str {
        match self.language {
            Language::ZhCn => zh,
            Language::EnUs => en,
        }
    }

    fn dark(&self, system_dark: bool) -> bool {
        match &self.config.background {
            Background::Color(value) => color_is_dark(value),
            Background::Effect(_) => system_dark,
            Background::Image(_) => true,
        }
    }

    fn query_install_state(&mut self) {
        if !self.connected {
            return;
        }
        let location = self.location.text.trim().to_owned();
        if location.is_empty() {
            self.install_state = None;
            self.install_state_pending = false;
            return;
        }
        if self
            .commands
            .send(BackendCommand::QueryInstallState {
                location: location.clone(),
            })
            .is_ok()
        {
            self.install_state_pending = true;
            self.install_state_location = location;
        }
    }

    fn current_install_state(&self) -> Option<&InstallState> {
        let location = self.location.text.trim();
        self.install_state
            .as_ref()
            .filter(|_| location == self.install_state_location)
    }

    fn operation(&self) -> InstallOperation {
        self.result
            .as_ref()
            .and_then(|result| result.operation)
            .or_else(|| self.current_install_state().map(|state| state.operation))
            .unwrap_or(InstallOperation::Install)
    }

    fn target_version(&self) -> Option<String> {
        self.current_install_state()
            .and_then(|state| state.version.clone())
            .or_else(|| self.config.version.clone())
            .or_else(|| self.config.version_code.map(|code| code.to_string()))
    }

    fn start_install(&mut self) {
        let location = self.location.text.trim().to_owned();
        if !self.connected {
            self.fatal_message = self
                .tr(
                    "安装服务尚未连接。",
                    "The installer service is not connected.",
                )
                .to_owned();
            self.phase = Phase::Fatal;
            return;
        }
        if location.is_empty() {
            self.setup_error = self
                .tr("请选择有效的安装位置。", "Choose a valid install location.")
                .to_owned();
            return;
        }
        if let Some(state) = self.current_install_state()
            && state.valid
            && !state.allowed
        {
            self.setup_error = state.reason.clone().unwrap_or_else(|| {
                self.tr("当前升级操作不被允许。", "This upgrade is not allowed.")
                    .to_owned()
            });
            return;
        }
        if self
            .commands
            .send(BackendCommand::StartInstall {
                location,
                start_menu: self.start_menu,
                desktop_shortcut: self.desktop_shortcut,
            })
            .is_err()
        {
            self.fatal_message = self
                .tr(
                    "安装服务连接已断开。",
                    "The installer service connection was lost.",
                )
                .to_owned();
            self.phase = Phase::Fatal;
            return;
        }
        self.setup_error.clear();
        self.progress = None;
        self.result = None;
        self.install_state_pending = false;
        self.phase = Phase::Installing;
    }

    fn finish(&mut self, tx: &mut Tx) {
        if self.exit_requested {
            return;
        }
        self.exit_requested = true;
        if self.connected && self.commands.send(BackendCommand::ReadyToExit).is_ok() {
            return;
        }
        self.quitting = true;
        tx.quit();
    }

    fn open_picker(&mut self) {
        let start = if self.location.text.trim().is_empty() {
            home_directory()
        } else {
            nearest_existing_directory(&self.location.text)
        };
        self.picker = Some(picker_for(&start.to_string_lossy()));
    }

    fn close_picker(&mut self) {
        self.picker = None;
    }

    fn choose_folder(&mut self) {
        let Some(path) = self.picker.as_ref().map(|picker| picker.path.clone()) else {
            return;
        };
        if path.is_empty() {
            return;
        }
        self.location = TextEdit::new(path);
        self.picker = None;
        self.query_install_state();
    }

    fn navigate_picker(&mut self, path: &str) {
        self.picker = Some(picker_for(path));
    }

    fn refresh_picker(&mut self) {
        if let Some(path) = self.picker.as_ref().map(|picker| picker.path.clone()) {
            self.picker = Some(picker_for(&path));
        }
    }
}

fn picker_for(path: &str) -> FolderPicker {
    let listing = list_directories(path);
    FolderPicker {
        path: listing.path,
        parent: listing.parent,
        entries: listing.entries,
        error: listing.error,
    }
}

pub fn setup(state: &mut State, waker: Waker) {
    let cache = ImageCache::new(waker.clone());
    if let Some(path) = &state.config.icon_path {
        state.icon = Some(cache.file(path, 76.0, 2.0));
    }
    if let Background::Image(path) = &state.config.background {
        state.background = Some(cache.file(path, 860.0, 2.0));
    }

    if preview_mode() {
        state.connected = true;
        state.command_rx.take();
        return;
    }
    if let Some(command_rx) = state.command_rx.take() {
        worker::start(pipe_name(), command_rx, state.events_tx.clone(), waker);
    }
}

fn preview_mode() -> bool {
    rune::is_headless()
        || std::env::var_os("VOIDCLIENT_PREVIEW").is_some()
        || std::env::var_os("VOIDCLIENT_SNAPSHOT").is_some()
}

fn pipe_name() -> String {
    crate::INITIAL
        .get()
        .map(|initial| initial.pipe_name.clone())
        .unwrap_or_default()
}

pub fn poll(state: &mut State, _: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    loop {
        let event = match state.events.try_recv() {
            Ok(event) => event,
            Err(mpsc::TryRecvError::Empty) => break,
            Err(mpsc::TryRecvError::Disconnected) => break,
        };
        changed = true;
        match event {
            BackendEvent::Connected => {
                state.connected = true;
                if state.phase == Phase::Setup {
                    state.query_install_state();
                }
            }
            BackendEvent::ConnectionFailed(message) | BackendEvent::Fatal(message) => {
                state.connected = false;
                state.fatal_message = message;
                state.phase = Phase::Fatal;
            }
            BackendEvent::Progress(progress) => {
                if state.phase == Phase::Installing {
                    state.progress = Some(progress);
                }
            }
            BackendEvent::InstallState(install_state) => {
                state.install_state_pending = false;
                state.install_state = Some(install_state);
            }
            BackendEvent::InstallFinished {
                success,
                error,
                operation,
            } => {
                state.connected = true;
                state.install_state_pending = false;
                state.result = Some(InstallResult {
                    success,
                    error,
                    operation,
                });
                state.phase = Phase::Finished;
            }
            BackendEvent::ReadyToExitSent | BackendEvent::ReadyToExitFailed(_) => {
                state.quitting = true;
                tx.quit();
            }
        }
    }
    if changed {
        tx.instant();
    }
    changed
}

pub fn on_key(state: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.key == Key::Escape && state.picker.is_some() {
        state.close_picker();
        return true;
    }
    if event.key == Key::Command('q') {
        state.finish(tx);
        return true;
    }
    false
}

fn default_language() -> Language {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
        let language = unsafe { GetUserDefaultUILanguage() };
        if language & 0x03ff == 0x0004 {
            return Language::ZhCn;
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if std::env::var("LANG")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .contains("zh")
        {
            return Language::ZhCn;
        }
    }
    Language::EnUs
}

#[derive(Clone, Copy)]
struct Palette {
    dark: bool,
    bg: Color,
    panel: Color,
    card: Color,
    card_hover: Color,
    border: Color,
    text: Color,
    muted: Color,
    faint: Color,
    input: Color,
    control_off: Color,
    accent: Color,
    accent_hover: Color,
    accent_press: Color,
    accent_soft: Color,
    on_accent: Color,
    success: Color,
    danger: Color,
    shadow: Color,
}

fn hex(value: &str) -> Color {
    rune::color::hex(value).unwrap_or(Color::TRANSPARENT)
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            dark,
            bg: hex("#0B1017"),
            panel: hex("#121A24"),
            card: hex("#17212D"),
            card_hover: hex("#1D2937"),
            border: hex("#2A3748"),
            text: hex("#F4F7FB"),
            muted: hex("#A2AFC2"),
            faint: hex("#6E7D92"),
            input: hex("#0E1620"),
            control_off: hex("#334155"),
            accent: hex("#6E9BFF"),
            accent_hover: hex("#86ACFF"),
            accent_press: hex("#5687EE"),
            accent_soft: hex("#6E9BFF").alpha(0.16),
            on_accent: hex("#07101E"),
            success: hex("#5ED6A0"),
            danger: hex("#FF808A"),
            shadow: hex("#000000").alpha(0.36),
        }
    } else {
        Palette {
            dark,
            bg: hex("#F3F6FB"),
            panel: hex("#FFFFFF"),
            card: hex("#FFFFFF"),
            card_hover: hex("#F8FAFD"),
            border: hex("#DFE6F1"),
            text: hex("#111827"),
            muted: hex("#5F6F86"),
            faint: hex("#94A2B8"),
            input: hex("#F8FAFD"),
            control_off: hex("#E4EAF3"),
            accent: hex("#3F74F4"),
            accent_hover: hex("#5A89FF"),
            accent_press: hex("#315FD2"),
            accent_soft: hex("#3F74F4").alpha(0.10),
            on_accent: Color::WHITE,
            success: hex("#168B5B"),
            danger: hex("#D43D4E"),
            shadow: hex("#1B2A41").alpha(0.12),
        }
    }
}

fn body_style() -> TextStyle {
    TextStyle::new(13.5, 430.0)
}

pub fn view(state: &State, cx: &mut Cx<State>) -> El {
    let p = palette(state.dark(cx.system_dark()));
    let root_fill = match &state.config.background {
        Background::Color(value) => hex(value),
        Background::Effect(_) => Color::TRANSPARENT,
        Background::Image(_) => p.bg,
    };
    let mut root = el().key("window").w_full().h_full().fill(root_fill);

    if let Some(background) = &state.background {
        root = root.child(
            el().key("background-image")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .pixels_fit(background.pixels(), SurfaceFit::Fill)
                .opacity(0.94),
        );
        root = root.child(
            el().key("background-scrim")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .linear_gradient(
                    180.0,
                    [
                        (0.0, hex("#050913").alpha(0.32)),
                        (0.58, hex("#050913").alpha(0.52)),
                        (1.0, hex("#050913").alpha(0.82)),
                    ],
                ),
        );
    } else if matches!(state.config.background, Background::Effect(_)) {
        root = root.child(
            el().key("backdrop-scrim")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(p.bg.alpha(if p.dark { 0.58 } else { 0.52 })),
        );
    }

    root = root.child(page_content(state, p));
    if let Some(picker) = &state.picker {
        root = root.child(folder_picker(state, picker, p));
    }
    root
}
fn page_content(state: &State, p: Palette) -> El {
    let page = match state.phase {
        Phase::Language => language_page(state, p),
        Phase::Setup => setup_page(state, p),
        Phase::Installing => installing_page(state, p),
        Phase::Finished => result_page(state, p),
        Phase::Fatal => fatal_page(state, p),
    };
    el().key("page").w_full().h_full().center().child(page)
}
fn app_icon(state: &State, size: f32, p: Palette) -> El {
    let initial = state
        .config
        .name
        .chars()
        .next()
        .unwrap_or('A')
        .to_uppercase()
        .to_string();
    let mut icon = el()
        .key("app-icon")
        .size(size, size)
        .radius(size * 0.22)
        .center()
        .linear_gradient(
            145.0,
            [
                (0.0, p.accent.alpha(0.95)),
                (1.0, p.accent_press.alpha(0.82)),
            ],
        )
        .shadow(8.0, 22.0, p.accent.alpha(0.22))
        .child(
            text(initial)
                .font(TextStyle::new(size * 0.38, 750.0))
                .color(p.on_accent),
        );
    if let Some(image) = &state.icon {
        icon = icon.child(
            el().absolute(0.0, 0.0)
                .size(size, size)
                .radius(size * 0.22)
                .pixels_fit(image.pixels(), SurfaceFit::Fit),
        );
    }
    icon
}

fn language_selector(state: &State, p: Palette) -> El {
    let segment = |key: &'static str, language: Language, label: &'static str, selected: bool| {
        el().key(key)
            .grow(1.0)
            .h_full()
            .center()
            .radius(8.0)
            .fill(if selected {
                p.accent
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(if selected {
                p.accent_hover
            } else {
                p.card_hover
            })
            .press_fill(if selected {
                p.accent_press
            } else {
                p.accent_soft
            })
            .role("radio")
            .label(label)
            .checked(selected)
            .focusable(true)
            .press_on_return()
            .on_press(move |state: &mut State| state.language = language)
            .child(
                text(label)
                    .font(TextStyle::new(12.0, if selected { 650.0 } else { 500.0 }))
                    .color(if selected { p.on_accent } else { p.muted }),
            )
    };

    el().key("language-selector")
        .w(320.0)
        .h(40.0)
        .padding(3.0)
        .radius(10.0)
        .fill(p.card)
        .border(1.0, p.border)
        .child(
            row()
                .w_full()
                .h_full()
                .gap(3.0)
                .child(segment(
                    "language-zh",
                    Language::ZhCn,
                    state.tr("简体中文", "简体中文"),
                    state.language == Language::ZhCn,
                ))
                .child(segment(
                    "language-en",
                    Language::EnUs,
                    "English",
                    state.language == Language::EnUs,
                )),
        )
}

fn language_page(state: &State, p: Palette) -> El {
    col()
        .key("language-page")
        .w(560.0)
        .gap(18.0)
        .child(
            row()
                .w_full()
                .justify_center()
                .child(app_icon(state, 76.0, p)),
        )
        .child(
            text(state.tr("选择语言", "Choose language"))
                .key("language-title")
                .w_full()
                .align(Align::Center)
                .font(TextStyle::new(26.0, 700.0))
                .color(p.text),
        )
        .child(
            text(state.tr(
                "请选择安装界面语言。",
                "Select the language used by the installer.",
            ))
            .w_full()
            .align(Align::Center)
            .wrap()
            .font(body_style())
            .color(p.muted),
        )
        .child(
            row()
                .w_full()
                .justify_center()
                .child(language_selector(state, p)),
        )
        .child(row().w_full().justify_center().child(primary_button(
            "continue",
            state.tr("继续", "Continue"),
            true,
            p,
            |state| {
                state.phase = Phase::Setup;
                state.query_install_state();
            },
        )))
}

fn setup_page(state: &State, p: Palette) -> El {
    let input = text_input(&state.location, TextStyle::new(13.0, 450.0))
        .key("install-location")
        .single_line()
        .label(state.tr("安装位置", "Install location"))
        .color(p.text)
        .grow(1.0)
        .h_full()
        .align_y(Align::Center)
        .on_edit(|state: &mut State| &mut state.location);

    let location_field = el()
        .key("location-field")
        .w(360.0)
        .h(40.0)
        .px(12.0)
        .radius(10.0)
        .fill(p.input)
        .border(1.0, p.border)
        .child(input);

    let location_control = row()
        .w(438.0)
        .gap(8.0)
        .center_y()
        .child(location_field)
        .child(secondary_button(
            "browse",
            state.tr("浏览", "Browse"),
            true,
            p,
            |state| state.open_picker(),
        ));

    let start_switch = switch_control(
        "start-menu-switch",
        state.start_menu,
        state.tr("创建开始菜单文件夹", "Create Start Menu folder"),
        p,
        |state| state.start_menu = !state.start_menu,
    );
    let desktop_switch = switch_control(
        "desktop-switch",
        state.desktop_shortcut,
        state.tr("创建桌面快捷方式", "Create desktop shortcut"),
        p,
        |state| state.desktop_shortcut = !state.desktop_shortcut,
    );

    col()
        .key("setup-page")
        .w_full()
        .h_full()
        .padding(38.0)
        .gap(14.0)
        .child(
            row()
                .key("setup-header")
                .w_full()
                .h(52.0)
                .gap(16.0)
                .center_y()
                .child(app_icon(state, 52.0, p))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(state.config.name.clone())
                                .key("app-name")
                                .w_full()
                                .truncate()
                                .font(TextStyle::new(17.0, 650.0))
                                .color(p.text),
                        )
                        .child(
                            text(state.tr(
                                "确认安装位置和快捷方式选项。",
                                "Confirm the install location and shortcut options.",
                            ))
                            .w_full()
                            .wrap()
                            .max_lines(2)
                            .font(TextStyle::new(11.5, 440.0))
                            .color(p.muted),
                        ),
                ),
        )
        .child(version_card(state, p))
        .child(setting_card(
            "location-setting",
            "⌂",
            state.tr("安装位置", "Install location"),
            state.tr(
                "应用将被安装到这个文件夹。",
                "The application will be installed into this folder.",
            ),
            location_control,
            p,
        ))
        .child(setting_card(
            "start-menu-setting",
            "▦",
            state.tr("创建开始菜单文件夹", "Create a Start Menu folder"),
            state.tr(
                "在当前用户的开始菜单中创建应用文件夹和快捷方式。",
                "Create an application folder and shortcut in the current user's Start Menu.",
            ),
            start_switch,
            p,
        ))
        .child(setting_card(
            "desktop-setting",
            "▣",
            state.tr("创建桌面快捷方式", "Create a desktop shortcut"),
            state.tr(
                "在当前用户的桌面创建应用快捷方式。",
                "Create an application shortcut on the current user's desktop.",
            ),
            desktop_switch,
            p,
        ))
        .child(
            text(state.setup_error.clone())
                .w_full()
                .wrap()
                .font(TextStyle::new(11.0, 500.0))
                .color(p.danger)
                .opacity(if state.setup_error.is_empty() {
                    0.0
                } else {
                    1.0
                }),
        )
        .child(el().grow(1.0).min_h(0.0))
        .child(
            row()
                .key("setup-actions")
                .w_full()
                .justify_end()
                .gap(8.0)
                .child(secondary_button(
                    "back-language",
                    state.tr("返回", "Back"),
                    true,
                    p,
                    |state| state.phase = Phase::Language,
                ))
                .child(primary_button(
                    "install",
                    match state.operation() {
                        InstallOperation::Upgrade => state.tr("开始升级", "Upgrade"),
                        InstallOperation::Reinstall => state.tr("重新安装", "Reinstall"),
                        InstallOperation::Downgrade => state.tr("开始降级", "Downgrade"),
                        InstallOperation::Install => state.tr("开始安装", "Install"),
                    },
                    state.connected
                        && !state.location.text.trim().is_empty()
                        && state.current_install_state().is_none_or(|install_state| {
                            !install_state.valid || install_state.allowed
                        }),
                    p,
                    State::start_install,
                )),
        )
}

fn version_card(state: &State, p: Palette) -> El {
    let (detail, danger) = if state.install_state_pending {
        (
            state
                .tr(
                    "正在读取已安装版本和升级策略...",
                    "Reading the installed version and upgrade policy...",
                )
                .to_owned(),
            false,
        )
    } else if state.current_install_state().is_none()
        && !state.install_state_location.is_empty()
        && state.install_state_location != state.location.text.trim()
    {
        (
            state
                .tr(
                    "安装位置已更改，请重新检测版本。",
                    "The install location changed. Check the version again.",
                )
                .to_owned(),
            false,
        )
    } else if let Some(install_state) = state.current_install_state() {
        let current = install_state
            .current_version
            .clone()
            .or_else(|| {
                install_state
                    .current_version_code
                    .map(|code| code.to_string())
            })
            .unwrap_or_else(|| state.tr("未知版本", "unknown version").to_owned());
        let next = install_state
            .version
            .clone()
            .or_else(|| install_state.version_code.map(|code| code.to_string()))
            .unwrap_or_else(|| state.tr("未知版本", "unknown version").to_owned());
        if !install_state.valid {
            (
                install_state.reason.clone().unwrap_or_else(|| {
                    state
                        .tr("无法检查安装状态。", "Cannot inspect the install state.")
                        .to_owned()
                }),
                true,
            )
        } else if !install_state.allowed {
            (
                install_state.reason.clone().unwrap_or_else(|| {
                    state
                        .tr("当前升级操作不被允许。", "This upgrade is not allowed.")
                        .to_owned()
                }),
                true,
            )
        } else if !install_state.installed {
            (
                state
                    .tr(
                        "将进行全新安装，目标版本：",
                        "Fresh install, target version: ",
                    )
                    .to_owned()
                    + &next,
                false,
            )
        } else {
            let prefix = match install_state.operation {
                InstallOperation::Upgrade => state.tr("将升级：", "Upgrade: "),
                InstallOperation::Reinstall => state.tr("将重新安装：", "Reinstall: "),
                InstallOperation::Downgrade => state.tr("将降级：", "Downgrade: "),
                InstallOperation::Install => state.tr("将安装：", "Install: "),
            };
            (format!("{prefix}{current} → {next}"), false)
        }
    } else {
        (
            state
                .tr(
                    "尚未获取版本信息。",
                    "Version information has not been loaded yet.",
                )
                .to_owned(),
            false,
        )
    };

    row()
        .key("version-status")
        .w_full()
        .min_h(74.0)
        .padding(16.0)
        .gap(12.0)
        .center_y()
        .radius(12.0)
        .fill(p.card)
        .border(1.0, p.border)
        .child(
            el().size(30.0, 30.0)
                .radius(8.0)
                .center()
                .fill(if danger {
                    p.danger.alpha(0.16)
                } else {
                    p.accent_soft
                })
                .child(
                    text(if danger { "!" } else { "↻" })
                        .font(TextStyle::new(15.0, 650.0))
                        .color(if danger { p.danger } else { p.accent }),
                ),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(state.tr("版本与升级", "Version and upgrade"))
                        .font(TextStyle::new(12.5, 620.0))
                        .color(p.text),
                )
                .child(
                    text(detail)
                        .w_full()
                        .wrap()
                        .max_lines(2)
                        .font(TextStyle::new(10.8, 450.0))
                        .color(if danger { p.danger } else { p.muted }),
                ),
        )
        .child(secondary_button(
            "refresh-version",
            state.tr("重新检测", "Check again"),
            state.connected && !state.install_state_pending,
            p,
            |state| state.query_install_state(),
        ))
}

fn setting_card(
    key: &'static str,
    glyph: &'static str,
    title: &'static str,
    hint: &'static str,
    control: El,
    p: Palette,
) -> El {
    row()
        .key(key)
        .w_full()
        .min_h(76.0)
        .padding(16.0)
        .gap(12.0)
        .center_y()
        .radius(12.0)
        .fill(p.card)
        .border(1.0, p.border)
        .child(
            el().size(30.0, 30.0)
                .radius(8.0)
                .center()
                .fill(p.accent_soft)
                .child(
                    text(glyph)
                        .font(TextStyle::new(15.0, 650.0))
                        .color(p.accent),
                ),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(
                    text(title)
                        .w_full()
                        .truncate()
                        .font(TextStyle::new(12.5, 600.0))
                        .color(p.text),
                )
                .child(
                    text(hint)
                        .w_full()
                        .wrap()
                        .max_lines(2)
                        .font(TextStyle::new(10.8, 430.0))
                        .color(p.muted),
                ),
        )
        .child(control)
}

fn switch_control(
    key: &'static str,
    checked: bool,
    label: &'static str,
    p: Palette,
    toggle: impl Fn(&mut State) + 'static,
) -> El {
    let knob = el()
        .key("knob")
        .absolute(if checked { 23.0 } else { 3.0 }, 3.0)
        .size(18.0, 18.0)
        .radius(9.0)
        .fill(if checked { p.on_accent } else { p.panel })
        .shadow(1.0, 3.0, p.shadow);
    el().key(key)
        .role("switch")
        .label(label)
        .checked(checked)
        .focusable(true)
        .press_on_return()
        .size(44.0, 24.0)
        .radius(12.0)
        .fill(if checked { p.accent } else { p.control_off })
        .hover_fill(if checked { p.accent_hover } else { p.border })
        .press_fill(p.accent_press)
        .motion(motion::SNAPPY)
        .on_press(move |state: &mut State| toggle(state))
        .child(knob)
}

fn primary_button(
    key: &'static str,
    label: &'static str,
    enabled: bool,
    p: Palette,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let fill = if enabled { p.accent } else { p.control_off };
    el().key(key)
        .role("button")
        .label(label)
        .focusable(enabled)
        .press_on_return()
        .disabled(!enabled)
        .h(40.0)
        .px(20.0)
        .center()
        .radius(10.0)
        .fill(fill)
        .hover_fill(if enabled { p.accent_hover } else { fill })
        .press_fill(if enabled { p.accent_press } else { fill })
        .press_scale(if enabled { 0.975 } else { 1.0 })
        .motion(motion::SNAPPY)
        .opacity(if enabled { 1.0 } else { 0.62 })
        .on_press(move |state: &mut State| action(state))
        .child(
            text(label)
                .font(TextStyle::new(12.0, 650.0))
                .color(if enabled { p.on_accent } else { p.faint }),
        )
}

fn secondary_button(
    key: &'static str,
    label: &'static str,
    enabled: bool,
    p: Palette,
    action: impl Fn(&mut State) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .focusable(enabled)
        .press_on_return()
        .disabled(!enabled)
        .h(40.0)
        .px(16.0)
        .center()
        .radius(10.0)
        .fill(p.card)
        .border(1.0, p.border)
        .hover_fill(p.card_hover)
        .hover_border(p.accent.alpha(0.65))
        .press_fill(p.accent_soft)
        .press_scale(0.975)
        .motion(motion::SNAPPY)
        .opacity(if enabled { 1.0 } else { 0.5 })
        .on_press(move |state: &mut State| action(state))
        .child(text(label).font(TextStyle::new(12.0, 590.0)).color(p.text))
}
fn installing_page(state: &State, p: Palette) -> El {
    let percent = state
        .progress
        .as_ref()
        .map_or(0, |progress| progress.percent);
    let fraction = percent as f32 / 100.0;
    let stage = state.progress.as_ref().map_or_else(
        || state.tr("正在处理", "Working").to_owned(),
        |progress| stage_label(state, &progress.stage),
    );
    let bar = if state.progress.is_some() {
        el().key("progress-fill")
            .h_full()
            .w_frac(fraction.max(0.015))
            .radius(4.0)
            .fill(p.accent)
            .motion(Spring::new(0.34, 0.12))
    } else {
        el().key("progress-fill")
            .h_full()
            .w_frac(0.24)
            .radius(4.0)
            .fill(p.accent.alpha(0.72))
            .motion(Spring::new(0.34, 0.12))
    };

    col()
        .key("installing-page")
        .w(620.0)
        .gap(18.0)
        .child(
            row()
                .w_full()
                .justify_center()
                .child(text("↓").font(TextStyle::new(48.0, 550.0)).color(p.accent)),
        )
        .child(
            text(match state.operation() {
                InstallOperation::Upgrade => state.tr("正在升级", "Upgrading"),
                InstallOperation::Reinstall => state.tr("正在重新安装", "Reinstalling"),
                InstallOperation::Downgrade => state.tr("正在降级", "Downgrading"),
                InstallOperation::Install => state.tr("正在安装", "Installing"),
            })
            .w_full()
            .align(Align::Center)
            .font(TextStyle::new(26.0, 700.0))
            .color(p.text),
        )
        .child(
            text(match state.operation() {
                InstallOperation::Upgrade => state.tr(
                    "升级器正在准备新版本文件，现有用户数据会保留。",
                    "The updater is preparing the new version and preserving existing user data.",
                ),
                InstallOperation::Reinstall => state.tr(
                    "安装器正在重新写入应用文件。",
                    "The installer is rewriting the application files.",
                ),
                InstallOperation::Downgrade => state.tr(
                    "安装器正在恢复较早的应用版本。",
                    "The installer is restoring an earlier application version.",
                ),
                InstallOperation::Install => state.tr(
                    "安装器正在准备文件，请稍候。",
                    "The installer is preparing files. Please wait.",
                ),
            })
            .w_full()
            .align(Align::Center)
            .wrap()
            .font(body_style())
            .color(p.muted),
        )
        .child(
            col()
                .key("progress-card")
                .w_full()
                .h(126.0)
                .padding(18.0)
                .gap(12.0)
                .radius(12.0)
                .fill(p.card)
                .border(1.0, p.border)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(
                            text(stage)
                                .key("progress-stage")
                                .font(TextStyle::new(12.5, 520.0))
                                .color(p.text),
                        )
                        .child(
                            text(if state.progress.is_some() {
                                format!("{percent}%")
                            } else {
                                "—".to_owned()
                            })
                            .font(TextStyle::new(12.5, 450.0))
                            .color(p.muted),
                        ),
                )
                .child(
                    el().key("progress-track")
                        .w_full()
                        .h(8.0)
                        .radius(4.0)
                        .fill(p.control_off)
                        .child(bar),
                )
                .child(
                    text(state.config.name.clone())
                        .w_full()
                        .truncate()
                        .font(TextStyle::new(10.8, 430.0))
                        .color(p.muted),
                ),
        )
}

fn result_page(state: &State, p: Palette) -> El {
    let result = state.result.clone().unwrap_or(InstallResult {
        success: false,
        error: state
            .tr(
                "安装未能完成，请查看下方信息。",
                "The installation could not be completed. See the details below.",
            )
            .to_owned(),
        operation: None,
    });
    let accent = if result.success { p.success } else { p.danger };
    let title = if result.success {
        match state.operation() {
            InstallOperation::Upgrade => state.tr("升级完成", "Upgrade complete"),
            InstallOperation::Reinstall => state.tr("重新安装完成", "Reinstall complete"),
            InstallOperation::Downgrade => state.tr("降级完成", "Downgrade complete"),
            InstallOperation::Install => state.tr("安装完成", "Installation complete"),
        }
    } else {
        state.tr("安装失败", "Installation failed")
    };
    let description = if result.success {
        match (state.operation(), state.target_version()) {
            (InstallOperation::Upgrade, Some(version)) => {
                state
                    .tr(
                        "应用已成功升级到版本 ",
                        "The application was upgraded to version ",
                    )
                    .to_owned()
                    + &version
                    + "。"
            }
            (InstallOperation::Reinstall, Some(version)) => {
                state.tr("应用版本 ", "The application version ").to_owned()
                    + &version
                    + state.tr(" 已重新安装。", " was reinstalled.")
            }
            (InstallOperation::Downgrade, Some(version)) => {
                state
                    .tr(
                        "应用已成功降级到版本 ",
                        "The application was downgraded to version ",
                    )
                    .to_owned()
                    + &version
                    + "。"
            }
            _ => state
                .tr(
                    "应用已经成功安装。",
                    "The application was installed successfully.",
                )
                .to_owned(),
        }
    } else if result.error.is_empty() {
        state
            .tr(
                "安装未能完成，请查看下方信息。",
                "The installation could not be completed. See the details below.",
            )
            .to_owned()
    } else {
        result.error
    };

    col()
        .key("result-page")
        .w(600.0)
        .gap(18.0)
        .child(
            row().w_full().justify_center().child(
                text(if result.success { "✓" } else { "!" })
                    .font(TextStyle::new(54.0, 700.0))
                    .color(accent),
            ),
        )
        .child(
            text(title)
                .w_full()
                .align(Align::Center)
                .font(TextStyle::new(26.0, 700.0))
                .color(p.text),
        )
        .child(
            text(description)
                .w_full()
                .align(Align::Center)
                .wrap()
                .font(body_style())
                .color(p.muted),
        )
        .child(row().w_full().justify_center().child(primary_button_tx(
            "finish",
            state.tr("完成", "Finish"),
            true,
            p,
            State::finish,
        )))
}

fn fatal_page(state: &State, p: Palette) -> El {
    let description = if state.fatal_message.is_empty() {
        state
            .tr(
                "安装未能完成，请查看下方信息。",
                "The installation could not be completed. See the details below.",
            )
            .to_owned()
    } else {
        state.fatal_message.clone()
    };

    col()
        .key("fatal-page")
        .w(600.0)
        .gap(18.0)
        .child(
            row()
                .w_full()
                .justify_center()
                .child(text("!").font(TextStyle::new(54.0, 700.0)).color(p.danger)),
        )
        .child(
            text(state.tr("安装失败", "Installation failed"))
                .w_full()
                .align(Align::Center)
                .font(TextStyle::new(26.0, 700.0))
                .color(p.text),
        )
        .child(
            text(description)
                .w_full()
                .align(Align::Center)
                .wrap()
                .font(body_style())
                .color(p.muted),
        )
        .child(row().w_full().justify_center().child(primary_button_tx(
            "close-fatal",
            state.tr("完成", "Finish"),
            true,
            p,
            State::finish,
        )))
}

fn primary_button_tx(
    key: &'static str,
    label: &'static str,
    enabled: bool,
    p: Palette,
    action: fn(&mut State, &mut Tx),
) -> El {
    let fill = if enabled { p.accent } else { p.control_off };
    el().key(key)
        .role("button")
        .label(label)
        .focusable(enabled)
        .press_on_return()
        .disabled(!enabled)
        .h(40.0)
        .px(20.0)
        .center()
        .radius(10.0)
        .fill(fill)
        .hover_fill(if enabled { p.accent_hover } else { fill })
        .press_fill(if enabled { p.accent_press } else { fill })
        .press_scale(if enabled { 0.975 } else { 1.0 })
        .motion(motion::SNAPPY)
        .opacity(if enabled { 1.0 } else { 0.62 })
        .on_press_tx(action)
        .child(
            text(label)
                .font(TextStyle::new(12.0, 650.0))
                .color(if enabled { p.on_accent } else { p.faint }),
        )
}

fn stage_label(state: &State, stage: &str) -> String {
    match stage {
        "validating" => state
            .tr("正在校验安装参数", "Validating installation settings")
            .to_owned(),
        "preparing" => state
            .tr("正在准备暂存目录", "Preparing staging storage")
            .to_owned(),
        "extracting" => state
            .tr("正在解压安装文件", "Extracting installation files")
            .to_owned(),
        "verifying" => state
            .tr("正在校验安装内容", "Verifying installed content")
            .to_owned(),
        "committing" => state
            .tr("正在提交安装目录", "Committing the install directory")
            .to_owned(),
        "creatingShortcuts" => state
            .tr("正在创建快捷方式", "Creating shortcuts")
            .to_owned(),
        "finishing" => state
            .tr("正在完成安装", "Finishing installation")
            .to_owned(),
        "" => state.tr("正在处理", "Working").to_owned(),
        other => other.to_owned(),
    }
}
fn folder_picker(state: &State, picker: &FolderPicker, p: Palette) -> El {
    let mut rows = col().key("folder-list").w_full().gap(2.0);
    for entry in &picker.entries {
        let path = entry.path.clone();
        rows = rows.child(
            row()
                .key(format!("folder:{}", entry.path))
                .w_full()
                .h(43.0)
                .px(10.0)
                .gap(11.0)
                .center_y()
                .radius(8.0)
                .fill(Color::TRANSPARENT)
                .hover_fill(if p.dark {
                    Color::WHITE.alpha(0.055)
                } else {
                    p.accent_soft
                })
                .press_fill(p.accent_soft)
                .focusable(true)
                .press_on_return()
                .on_press(move |state: &mut State| state.navigate_picker(&path))
                .child(text("▸").font(TextStyle::new(13.0, 650.0)).color(p.accent))
                .child(
                    text(entry.name.clone())
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate_middle()
                        .font(TextStyle::new(12.0, 470.0))
                        .color(p.text),
                )
                .child(text("›").font(TextStyle::new(15.0, 500.0)).color(p.faint)),
        );
    }

    let current = if picker.path.is_empty() {
        state.tr("此电脑", "This PC").to_owned()
    } else {
        picker.path.clone()
    };
    let empty = picker.entries.is_empty();

    el().key("folder-picker-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .fill(hex("#02050A").alpha(0.56))
        .on_background_press(|state: &mut State| state.close_picker())
        .child(
            col()
                .key("folder-picker")
                .w(600.0)
                .h(520.0)
                .padding(22.0)
                .gap(14.0)
                .radius(20.0)
                .fill(p.panel)
                .border(1.0, p.border)
                .shadow(24.0, 70.0, hex("#000000").alpha(0.34))
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(
                            col()
                                .gap(4.0)
                                .child(
                                    text(state.tr("选择安装文件夹", "Choose installation folder"))
                                        .font(TextStyle::new(20.0, 690.0))
                                        .color(p.text),
                                )
                                .child(
                                    text(state.tr(
                                        "浏览并选择一个已存在的文件夹。",
                                        "Browse and select an existing folder.",
                                    ))
                                    .font(TextStyle::new(11.3, 450.0))
                                    .color(p.muted),
                                ),
                        )
                        .child(
                            el().key("folder-close")
                                .role("button")
                                .label(state.tr("关闭", "Close"))
                                .size(32.0, 32.0)
                                .center()
                                .radius(9.0)
                                .fill(Color::TRANSPARENT)
                                .hover_fill(p.card_hover)
                                .press_fill(p.accent_soft)
                                .focusable(true)
                                .on_press(|state: &mut State| state.close_picker())
                                .child(text("×").font(TextStyle::new(19.0, 500.0)).color(p.muted)),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .h(43.0)
                        .gap(8.0)
                        .center_y()
                        .child(secondary_button(
                            "folder-computer",
                            state.tr("此电脑", "This PC"),
                            true,
                            p,
                            |state| state.navigate_picker(""),
                        ))
                        .child(secondary_button(
                            "folder-up",
                            state.tr("上一级", "Up"),
                            !picker.path.is_empty(),
                            p,
                            |state| {
                                let parent = state
                                    .picker
                                    .as_ref()
                                    .map(|picker| picker.parent.clone())
                                    .unwrap_or_default();
                                state.navigate_picker(&parent);
                            },
                        ))
                        .child(secondary_button(
                            "folder-refresh",
                            state.tr("刷新", "Refresh"),
                            true,
                            p,
                            State::refresh_picker,
                        ))
                        .child(el().grow(1.0))
                        .child(
                            text(current)
                                .key("folder-current")
                                .w(246.0)
                                .truncate_middle()
                                .font(TextStyle::new(10.7, 480.0))
                                .color(p.faint),
                        ),
                )
                .child(
                    el().key("folder-viewport")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .radius(12.0)
                        .fill(p.input)
                        .border(1.0, p.border)
                        .padding(8.0)
                        .scroll(ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(rows),
                )
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .child(
                            col()
                                .gap(4.0)
                                .child(
                                    text(if empty {
                                        state.tr("没有子文件夹", "No subfolders")
                                    } else {
                                        state.tr("单击文件夹进入", "Click a folder to open it")
                                    })
                                    .font(TextStyle::new(10.8, 450.0))
                                    .color(p.faint),
                                )
                                .child(
                                    text(if picker.error.is_empty() {
                                        String::new()
                                    } else {
                                        format!(
                                            "{} {}",
                                            state.tr(
                                                "无法读取此文件夹：",
                                                "Cannot read this folder:"
                                            ),
                                            picker.error
                                        )
                                    })
                                    .max_lines(2)
                                    .wrap()
                                    .font(TextStyle::new(10.5, 450.0))
                                    .color(p.danger),
                                ),
                        )
                        .child(
                            row()
                                .gap(9.0)
                                .child(secondary_button(
                                    "folder-cancel",
                                    state.tr("取消", "Cancel"),
                                    true,
                                    p,
                                    State::close_picker,
                                ))
                                .child(primary_button(
                                    "folder-select",
                                    state.tr("选择此文件夹", "Select this folder"),
                                    !picker.path.is_empty(),
                                    p,
                                    State::choose_folder,
                                )),
                        ),
                ),
        )
}

pub type Scene = (&'static str, fn(&mut State));

pub const SCENES: &[Scene] = &[
    ("language", scene_language),
    ("setup", scene_setup),
    ("upgrade", scene_upgrade),
    ("installing", scene_installing),
    ("success", scene_success),
    ("failure", scene_failure),
    ("fatal", scene_fatal),
    ("picker", scene_picker),
];

pub fn scene_language(_: &mut State) {}

pub fn scene_setup(state: &mut State) {
    state.phase = Phase::Setup;
    state.connected = true;
}

pub fn scene_upgrade(state: &mut State) {
    state.phase = Phase::Setup;
    state.connected = true;
    state.install_state = Some(InstallState {
        valid: true,
        installed: true,
        operation: InstallOperation::Upgrade,
        allowed: true,
        current_version: Some("1.0.0".to_owned()),
        current_version_code: Some(100),
        version: Some("1.1.0".to_owned()),
        version_code: Some(110),
        reason: None,
    });
    state.install_state_location = state.location.text.trim().to_owned();
}

pub fn scene_installing(state: &mut State) {
    state.phase = Phase::Installing;
    state.connected = true;
    state.progress = Some(InstallProgress {
        percent: 64,
        stage: "extracting".to_owned(),
        current: Some(412 * 1024 * 1024),
        total: Some(642 * 1024 * 1024),
    });
}

pub fn scene_success(state: &mut State) {
    state.phase = Phase::Finished;
    state.connected = true;
    state.result = Some(InstallResult {
        success: true,
        error: String::new(),
        operation: None,
    });
}

pub fn scene_failure(state: &mut State) {
    state.phase = Phase::Finished;
    state.connected = true;
    state.result = Some(InstallResult {
        success: false,
        error: "Access denied while creating C:\\Program Files\\Example\\app.exe".to_owned(),
        operation: None,
    });
}

pub fn scene_fatal(state: &mut State) {
    state.phase = Phase::Fatal;
    state.connected = false;
    state.fatal_message = "The installer service disconnected unexpectedly.".to_owned();
}

pub fn scene_picker(state: &mut State) {
    state.phase = Phase::Setup;
    state.connected = true;
    state.open_picker();
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_setup_and_folder_picker_are_interactive() {
        use rune::{Env, Runtime};

        let state = State::new(ClientConfig {
            name: "Example".to_owned(),
            app_id: Some("test.example".to_owned()),
            version: Some("1.0.0".to_owned()),
            version_code: Some(100),
            icon_path: None,
            background: Background::Color("#101820".to_owned()),
            defaults: crate::config::Defaults {
                install_location: r"C:\Apps\Example".to_owned(),
                create_start_menu_folder: true,
                create_desktop_shortcut: false,
            },
        });
        let mut runtime = Runtime::new(state, view, (860.0, 660.0), Env::new(true, 1.0));
        runtime.frame(0.0);

        let (x, y) = runtime.find("language-en").expect("English language card");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.language, Language::EnUs);

        let (x, y) = runtime.find("continue").expect("continue button");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert_eq!(runtime.state.phase, Phase::Setup);
        assert!(runtime.find("version-status").is_some());
        assert!(runtime.find("refresh-version").is_some());

        let (x, y) = runtime
            .find("start-menu-switch")
            .expect("Start Menu switch");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(!runtime.state.start_menu);

        let (x, y) = runtime.find("browse").expect("browse button");
        runtime.pointer_down(x, y);
        runtime.pointer_up(x, y);
        runtime.frame(0.0);
        assert!(runtime.state.picker.is_some());
    }
}
