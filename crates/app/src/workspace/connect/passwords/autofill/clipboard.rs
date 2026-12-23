use super::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HWND},
    System::{
        DataExchange::{
            CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard,
            RegisterClipboardFormatW, SetClipboardData,
        },
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
    },
};

struct Clipboard;

impl Clipboard {
    fn open(owner: HWND) -> Option<Self> {
        (unsafe { OpenClipboard(owner) } != 0).then(|| Self)
    }

    fn put(&self, format: u32, text: &str) -> bool {
        let chars = text.encode_utf16().count() + 1;
        unsafe {
            let block = GlobalAlloc(GMEM_MOVEABLE, chars * size_of::<u16>());
            if block.is_null() {
                return false;
            }
            let dst = GlobalLock(block).cast::<u16>();
            if !dst.is_null() {
                for (i, c) in text.encode_utf16().chain([0]).enumerate() {
                    dst.add(i).write(c);
                }
                GlobalUnlock(block);
                if !SetClipboardData(format, block).is_null() {
                    return true;
                }
            }
            GlobalFree(block);
            false
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

pub(super) fn copy(window: &Window, cx: &mut Context<Workspace>, password: &str) -> bool {
    const CF_UNICODETEXT: u32 = 13;
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return false;
    };
    let exclude = unsafe {
        RegisterClipboardFormatW(windows_sys::w!(
            "ExcludeClipboardContentFromMonitorProcessing"
        ))
    };
    if exclude == 0 || password.contains('\0') {
        return false;
    }
    let Some(clipboard) = Clipboard::open(handle.hwnd.get() as _) else {
        return false;
    };
    if unsafe { EmptyClipboard() } == 0
        || !clipboard.put(exclude, "1")
        || !clipboard.put(CF_UNICODETEXT, password)
    {
        return false;
    }
    let sequence = unsafe { GetClipboardSequenceNumber() };
    drop(clipboard);
    cx.spawn(async move |_, cx| {
        cx.background_executor()
            .timer(Duration::from_secs(45))
            .await;
        for _ in 0..5 {
            if let Some(_clipboard) = Clipboard::open(std::ptr::null_mut()) {
                if sequence != 0 && unsafe { GetClipboardSequenceNumber() } == sequence {
                    unsafe { EmptyClipboard() };
                }
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
        }
    })
    .detach();
    true
}
