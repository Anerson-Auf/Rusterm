#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod launch;
mod updates;
#[cfg(windows)]
mod window_icons;
mod workspace;
use gpui_kit::{component::TitleBar, *};

fn window_options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1140.), px(744.)),
            cx,
        ))),
        window_min_size: Some(size(px(580.), px(430.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Rusterm".into()),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    }
}

fn diagnostics() -> Option<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::{Layer, layer::SubscriberExt, util::SubscriberInitExt};
    let path = dirs::config_local_dir()?.join("Rusterm").join("logs");
    let writer = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("sessions")
        .filename_suffix("log")
        .max_log_files(5)
        .build(path)
        .ok()?;
    let (writer, guard) = tracing_appender::non_blocking(writer);
    let layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(writer)
        .with_filter(tracing_subscriber::filter::filter_fn(|m| {
            m.target() == "rusterm"
        }));
    tracing_subscriber::registry().with(layer).try_init().ok()?;
    Some(guard)
}

#[cfg(windows)]
fn configure_window(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DwmSetWindowAttribute,
    };

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let color = DWMWA_COLOR_NONE;
    let hwnd = handle.hwnd.get() as _;
    unsafe {
        window_icons::install(hwnd);
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            std::ptr::from_ref(&color).cast(),
            std::mem::size_of_val(&color) as u32,
        );
    }
}

fn main() -> anyhow::Result<()> {
    let arg = std::env::args_os().nth(1);
    if arg.as_deref() == Some(std::ffi::OsStr::new("--version")) {
        println!("Rusterm {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let request = launch::Request::parse(std::env::args_os().skip(1));
    #[cfg(windows)]
    let _instance = {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::{
            Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
            System::Threading::CreateMutexW,
        };
        if arg.as_deref() == Some(std::ffi::OsStr::new("--apply-update")) {
            workspace::language::Picker::legacy().resolve().activate();
            return Ok(updates::windows::run_update_helper()?);
        }
        let name: Vec<_> = "Local\\Rusterm.Desktop.A24C9673\0".encode_utf16().collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let existing = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let instance = unsafe { OwnedHandle::from_raw_handle(handle) };
        if existing {
            if let Some(request) = request.as_ref() {
                launch::pipe::forward(request)?;
            }
            return Ok(());
        }
        instance
    };
    let _logs = diagnostics();
    let started = std::time::Instant::now();
    let layout_path = dirs::config_local_dir().map(|d| d.join("Rusterm").join("file-layout.json"));
    let layout = layout_path
        .as_deref()
        .map(workspace::FileLayout::load)
        .unwrap_or_default();
    let original = (layout.split(), layout.collapsed());
    let file_layout = layout.clone();
    let profiles = if cfg!(windows) && arg.as_deref() == Some(std::ffi::OsStr::new("--updated")) {
        Ok(rusterm_session::Profiles::load_for_update()?)
    } else {
        rusterm_session::Profiles::load()
    };
    let settings = workspace::settings::load(&profiles);
    let language = workspace::language::Picker::new(settings.language);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()?;
    let handle = runtime.handle().clone();
    #[cfg(windows)]
    let launches = launch::pipe::listen(&handle)
        .inspect_err(|_| tracing::warn!(target: "rusterm", "launch_listener_unavailable"))
        .ok();
    application().with_assets(assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        crate::workspace::init_terminal(cx);
        workspace::settings::init(settings, cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = window_options(cx);
        gpui_kit::open_window(options, cx, move |window, cx| {
            #[cfg(windows)]
            configure_window(window);
            window.on_next_frame(move |_,_|tracing::info!(target:"rusterm",elapsed_ms=started.elapsed().as_millis() as u64,"first_frame"));
            cx.new(|cx| {
                let mut workspace = workspace::Workspace::with_profiles(handle, profiles, language, window, cx);
                workspace.file_layout = file_layout;
                #[cfg(windows)]
                if let Some(rx) = launches {
                    workspace.listen_for_launches(rx, cx);
                }
                if let Some(request) = request {
                    workspace.launch(request, window, cx);
                } else {
                    workspace.default_agent(window, cx);
                }
                workspace
            })
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    if let Some(path) = layout_path
        && original != (layout.split(), layout.collapsed())
        && layout.save(&path).is_err()
    {
        tracing::warn!(target: "rusterm", "file_layout_save_failed");
    }
    runtime.shutdown_timeout(std::time::Duration::from_secs(3));
    Ok(())
}
