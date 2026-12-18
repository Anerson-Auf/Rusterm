use std::ptr;
use windows_sys::Win32::{
    Foundation::HWND,
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{
        DestroyIcon, GetSystemMetrics, HICON, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR,
        LoadImageW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SYSTEM_METRICS_INDEX,
        SendMessageW, WM_SETICON,
    },
};

struct Icon(HICON);

impl Icon {
    fn load(width: SYSTEM_METRICS_INDEX, height: SYSTEM_METRICS_INDEX) -> Self {
        // Resource 1 is the icon group in rusterm.rc. Shared loads can reuse the wrong size.
        unsafe {
            let module = GetModuleHandleW(ptr::null());
            if module.is_null() {
                return Self(ptr::null_mut());
            }
            Self(LoadImageW(
                module,
                1usize as *const u16,
                IMAGE_ICON,
                GetSystemMetrics(width),
                GetSystemMetrics(height),
                LR_DEFAULTCOLOR,
            ))
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DestroyIcon(self.0) };
        }
    }
}

// WM_SETICON borrows the handles. Keep both alive across all windows on the UI thread.
thread_local! {
    static ICONS: [Icon; 2] = [
        Icon::load(SM_CXSMICON, SM_CYSMICON),
        Icon::load(SM_CXICON, SM_CYICON),
    ];
}

pub(super) unsafe fn install(hwnd: HWND) {
    ICONS.with(|icons| {
        for (kind, icon) in [ICON_SMALL, ICON_BIG].into_iter().zip(icons) {
            if !icon.0.is_null() {
                unsafe { SendMessageW(hwnd, WM_SETICON, kind as usize, icon.0 as isize) };
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::{
        Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GetIconInfo, HWND_MESSAGE, ICONINFO, WM_GETICON,
        },
    };

    #[test]
    fn both_icon_sizes_are_available_on_each_window() {
        for _ in 0..2 {
            // A message-only window has no screen surface or taskbar button.
            unsafe {
                let hwnd = CreateWindowExW(
                    0,
                    windows_sys::w!("STATIC"),
                    ptr::null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null(),
                );
                assert!(!hwnd.is_null());
                install(hwnd);
                let handles = [ICON_SMALL, ICON_BIG]
                    .map(|kind| SendMessageW(hwnd, WM_GETICON, kind as usize, 0) as HICON);
                assert_ne!(DestroyWindow(hwnd), 0);
                for (handle, width, height) in [
                    (handles[0], SM_CXSMICON, SM_CYSMICON),
                    (handles[1], SM_CXICON, SM_CYICON),
                ] {
                    assert!(!handle.is_null());
                    let mut info = ICONINFO::default();
                    assert_ne!(GetIconInfo(handle, &mut info), 0);
                    let mut bitmap = BITMAP::default();
                    let read = GetObjectW(
                        info.hbmColor,
                        size_of::<BITMAP>() as i32,
                        ptr::from_mut(&mut bitmap).cast(),
                    );
                    DeleteObject(info.hbmMask);
                    DeleteObject(info.hbmColor);
                    assert_ne!(read, 0);
                    assert_eq!(bitmap.bmWidth, GetSystemMetrics(width));
                    assert_eq!(bitmap.bmHeight, GetSystemMetrics(height));
                }
            }
        }
    }
}
