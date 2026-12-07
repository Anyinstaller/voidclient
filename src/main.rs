#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod aip;
mod config;
mod folders;
mod transport;
mod ui;
mod worker;

use std::path::PathBuf;
use std::sync::OnceLock;

use rune::{App, AppSpec, ColorScheme, WindowBackdrop, WindowOptions};

use crate::config::{Background, ClientConfig};

pub(crate) struct InitialData {
    pub(crate) config: ClientConfig,
    pub(crate) pipe_name: String,
}

pub(crate) static INITIAL: OnceLock<InitialData> = OnceLock::new();

fn main() {
    if let Err(error) = harden_dll_search() {
        show_error(&error);
        std::process::exit(1);
    }

    let arguments: Vec<String> = std::env::args().collect();
    let snapshot = snapshot_mode(&arguments);
    let pipe_name = match aip::parse_pipe_argument(&arguments) {
        Ok(pipe_name) => pipe_name,
        Err(error) if snapshot => {
            eprintln!("preview mode: {error}");
            "aip-0123456789abcdef0123456789abcdef-client".to_owned()
        }
        Err(error) => {
            show_error(&error.to_string());
            std::process::exit(1);
        }
    };

    let package_root = if cfg!(debug_assertions) {
        std::env::var_os("VOIDCLIENT_PACKAGE_ROOT").map(PathBuf::from)
    } else {
        None
    }
    .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let config = match config::read_config(&package_root) {
        Ok(config) => config,
        Err(error) => {
            show_error(&error.to_string());
            std::process::exit(1);
        }
    };

    let title: &'static str = Box::leak(config.name.clone().into_boxed_str());
    if let Some(icon_path) = &config.icon_path
        && let Ok(bytes) = std::fs::read(icon_path)
    {
        let _ = rune::set_app_icon(bytes);
    }
    rune::set_app_id("com.anyinstaller.voidclient");

    let window_options = match &config.background {
        Background::Effect(_) => WindowOptions {
            transparent: true,
            ..WindowOptions::default()
        },
        _ => WindowOptions::default(),
    };
    let backdrop = match &config.background {
        Background::Effect(effect) if effect == "acrylic" => WindowBackdrop::Acrylic,
        Background::Effect(effect) if effect == "mica" => WindowBackdrop::Mica,
        _ => WindowBackdrop::None,
    };
    let color_scheme = match &config.background {
        Background::Color(value) if config::color_is_dark(value) => ColorScheme::Dark,
        Background::Color(_) => ColorScheme::Light,
        Background::Image(_) => ColorScheme::Dark,
        Background::Effect(_) => ColorScheme::System,
    };

    let _ = INITIAL.set(InitialData { config, pipe_name });

    let spec = AppSpec {
        title,
        min_size: Some((780.0, 620.0)),
        scenes: ui::SCENES,
        setup: Some(ui::setup),
        poll: Some(ui::poll),
        on_key: Some(ui::on_key),
        ..AppSpec::new(title, (860.0, 660.0), app_state, ui::view)
    };

    App::new(spec)
        .color_scheme(color_scheme)
        .window_options(window_options)
        .window_backdrop(backdrop)
        .tab_visits_controls(true)
        .run();
}

fn app_state() -> ui::State {
    ui::State::new(
        INITIAL
            .get()
            .expect("initial data is set before Rune starts")
            .config
            .clone(),
    )
}

fn snapshot_mode(arguments: &[String]) -> bool {
    cfg!(debug_assertions)
        && (std::env::var_os("VOIDCLIENT_PREVIEW").is_some()
            || std::env::var_os("VOIDCLIENT_SNAPSHOT").is_some()
            || arguments
                .iter()
                .any(|argument| matches!(argument.as_str(), "--snap" | "--tree" | "--scene")))
}

#[cfg(target_os = "windows")]
fn harden_dll_search() -> Result<(), String> {
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };

    let ok = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if ok == 0 {
        Err(format!(
            "SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) failed: {}",
            std::io::Error::last_os_error()
        ))
    } else {
        Ok(())
    }
}

#[cfg(not(target_os = "windows"))]
fn harden_dll_search() -> Result<(), String> {
    Ok(())
}

#[cfg(target_os = "windows")]
fn show_error(message: &str) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

    let text: Vec<u16> = std::ffi::OsStr::new(message)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let title: Vec<u16> = std::ffi::OsStr::new("Anyinstaller")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn show_error(message: &str) {
    eprintln!("Anyinstaller: {message}");
}
