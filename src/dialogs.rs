use std::ptr;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{
    SHBrowseForFolderW, SHGetPathFromIDListW, BIF_EDITBOX, BIF_NEWDIALOGSTYLE,
    BIF_RETURNONLYFSDIRS, BROWSEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, MB_ICONERROR, MB_OK, MB_SETFOREGROUND,
};

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 用系统原生的“浏览文件夹”对话框选择 Basalt 安装目录。
pub fn pick_folder(title: &str) -> Option<String> {
    let title_wide = wide(title);
    let mut display_name = [0u16; 260];
    let mut browse: BROWSEINFOW = unsafe { std::mem::zeroed() };
    browse.hwndOwner = ptr::null_mut();
    browse.pszDisplayName = display_name.as_mut_ptr();
    browse.lpszTitle = title_wide.as_ptr();
    browse.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX;
    browse.lParam = 0 as LPARAM;

    unsafe {
        let item = SHBrowseForFolderW(&browse);
        if item.is_null() {
            return None;
        }
        let mut path = [0u16; 32768];
        let ok = SHGetPathFromIDListW(item, path.as_mut_ptr()) != 0;
        CoTaskMemFree(item.cast());
        if !ok {
            return None;
        }
        let len = path
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(path.len());
        Some(String::from_utf16_lossy(&path[..len]))
    }
}

pub fn show_error(title: &str, message: &str) {
    show_message(title, message, MB_ICONERROR);
}

fn show_message(title: &str, message: &str, icon: u32) {
    let title_wide = wide(title);
    let message_wide = wide(message);
    unsafe {
        MessageBoxW(
            ptr::null_mut::<std::ffi::c_void>() as HWND,
            message_wide.as_ptr(),
            title_wide.as_ptr(),
            MB_OK | icon | MB_SETFOREGROUND,
        );
    }
}
