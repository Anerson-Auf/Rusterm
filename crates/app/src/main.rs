#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod updates;
mod workspace;
use gpui_kit::{
    component::{Theme, ThemeMode},
    *,
};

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
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()?;
    let handle = runtime.handle().clone();
    application().with_assets(assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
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
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| workspace::Workspace::new(handle, window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    runtime.shutdown_timeout(std::time::Duration::from_secs(3));
    Ok(())
}
