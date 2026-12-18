#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod updates;
mod workspace;
use gpui_kit::{
    component::{Theme, ThemeMode, TitleBar},
    *,
};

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

fn graphite(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    let colors = &mut Theme::global_mut(cx).colors;
    colors.background = rgb(0x111111).into();
    colors.title_bar = rgb(0x191919).into();
    colors.title_bar_border = colors.title_bar;
    colors.foreground = rgb(0xececea).into();
    colors.border = rgb(0x343434).into();
    colors.input = rgb(0x414141).into();
    colors.muted = rgb(0x252525).into();
    colors.muted_foreground = rgb(0xa4a4a1).into();
    colors.accent = rgb(0x303030).into();
    colors.primary = rgb(0xdabc89).into();
    colors.primary_foreground = colors.background;
    colors.ring = colors.primary;
    colors.button_primary = colors.primary;
    colors.button_primary_foreground = colors.background;
    colors.button_primary_hover = rgb(0xe8cfa5).into();
    colors.button_primary_active = rgb(0xbba073).into();
    colors.button = rgb(0x282828).into();
    colors.button_hover = rgb(0x353535).into();
    colors.button_active = rgb(0x404040).into();
    colors.button_foreground = colors.foreground;
    colors.button_secondary = rgb(0x282828).into();
    colors.button_secondary_hover = rgb(0x343434).into();
    colors.button_secondary_active = rgb(0x414141).into();
}

fn main() -> anyhow::Result<()> {
    let arg = std::env::args_os().nth(1);
    if arg.as_deref() == Some(std::ffi::OsStr::new("--version")) {
        println!("Rusterm {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    #[cfg(windows)]
    let _instance = {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::{
            Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
            System::Threading::CreateMutexW,
        };
        if arg.as_deref() == Some(std::ffi::OsStr::new("--apply-update")) {
            return Ok(updates::windows::run_update_helper()?);
        }
        let name: Vec<_> = "Local\\Rusterm.Desktop.A24C9673\0".encode_utf16().collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        unsafe { OwnedHandle::from_raw_handle(handle) }
    };
    let _logs = diagnostics();
    let started = std::time::Instant::now();
    let profiles = rusterm_session::Profiles::load();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()?;
    let handle = runtime.handle().clone();
    application().with_assets(assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        graphite(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let options = WindowOptions {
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
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            window.on_next_frame(move |_,_|tracing::info!(target:"rusterm",elapsed_ms=started.elapsed().as_millis() as u64,"first_frame"));
            cx.new(|cx| workspace::Workspace::with_profiles(handle,profiles, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    runtime.shutdown_timeout(std::time::Duration::from_secs(3));
    Ok(())
}
