use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    CMF_NORMAL, CMINVOKECOMMANDINFO, DefSubclassProc, IContextMenu, IContextMenu3, IShellFolder, RemoveWindowSubclass,
    SHBindToParent, SHDoDragDrop, SHParseDisplayName, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetCursorPos, SW_SHOWNORMAL, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx,
    WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM, WM_MENUCHAR,
};
use windows::core::{HSTRING, Interface, PCSTR, Result};

const FIRST_COMMAND: u32 = 1;
const SUBCLASS_ID: usize = 0x5155_494B;

thread_local! {
    static OPEN_MENU: RefCell<Option<IContextMenu3>> = const { RefCell::new(None) };
}

fn ui_object<T: Interface>(hwnd: HWND, path: &str) -> Result<T> {
    unsafe {
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        SHParseDisplayName(&HSTRING::from(path), None, &mut pidl, 0, None)?;
        let mut child: *mut ITEMIDLIST = std::ptr::null_mut();
        let object = SHBindToParent::<IShellFolder>(pidl, Some(&mut child))
            .and_then(|folder| folder.GetUIObjectOf(hwnd, &[child as *const ITEMIDLIST], None));
        CoTaskMemFree(Some(pidl as _));
        object
    }
}

pub fn drag_out(hwnd: HWND, path: &str) -> Result<()> {
    let data: IDataObject = ui_object(hwnd, path)?;
    unsafe { SHDoDragDrop(Some(hwnd), &data, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK) }.map(drop)
}

pub fn context_menu(hwnd: HWND, path: &str) -> Result<()> {
    let menu: IContextMenu = ui_object(hwnd, path)?;
    unsafe {
        let popup = CreatePopupMenu()?;
        menu.QueryContextMenu(popup, 0, FIRST_COMMAND, 0x7FFF, CMF_NORMAL).ok()?;
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor)?;

        OPEN_MENU.set(menu.cast().ok());
        let _ = SetWindowSubclass(hwnd, Some(forward_menu_messages), SUBCLASS_ID, 0);
        let chosen = TrackPopupMenuEx(popup, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, cursor.x, cursor.y, hwnd, None);
        let _ = RemoveWindowSubclass(hwnd, Some(forward_menu_messages), SUBCLASS_ID);
        OPEN_MENU.set(None);

        let result = match u32::try_from(chosen.0) {
            Ok(id) if id >= FIRST_COMMAND => menu.InvokeCommand(&CMINVOKECOMMANDINFO {
                cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                hwnd,
                lpVerb: PCSTR((id - FIRST_COMMAND) as usize as *const u8),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            }),
            _ => Ok(()),
        };
        let _ = DestroyMenu(popup);
        result
    }
}

unsafe extern "system" fn forward_menu_messages(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        if matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR)
            && let Some(menu) = OPEN_MENU.with_borrow(Clone::clone)
        {
            let mut handled = LRESULT(0);
            if menu.HandleMenuMsg2(msg, wparam, lparam, Some(&mut handled)).is_ok() {
                return handled;
            }
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }
}
