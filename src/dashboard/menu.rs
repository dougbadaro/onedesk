use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::{
    DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_DISABLED, ODS_SELECTED,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy)]
pub(super) enum Action {
    Updates = 1,
    Revoke,
    Devices,
    Name,
    Help,
    About,
    Exit,
    ShowFavorites,
    ShowAll,
    AddFavorite,
    RemoveFavorite,
    LocalInfo,
    Grid,
    Compact,
    Rows,
}

const ITEMS: [(Action, &str, &str); 15] = [
    (Action::Updates, "⚙", "Atualizações"),
    (Action::LocalInfo, "ⓘ", "Este computador"),
    (Action::Revoke, "⚿", "Revogar convites anteriores…"),
    (Action::Devices, "▤", "Catálogo de endereços"),
    (Action::ShowFavorites, "☆", "Mostrar favoritos"),
    (Action::ShowAll, "▤", "Mostrar todas as sessões"),
    (Action::AddFavorite, "☆", "Favoritar computador"),
    (Action::RemoveFavorite, "★", "Remover dos favoritos"),
    (Action::Grid, "▦", "Ver em grade"),
    (Action::Compact, "⠿", "Ver em grade compacta"),
    (Action::Rows, "≡", "Ver em lista"),
    (Action::Name, "✎", "Nome para salvar…"),
    (Action::Help, "ⓘ", "Ajuda"),
    (Action::About, "ⓘ", "Sobre o OneDesk"),
    (Action::Exit, "×", "Finalizar"),
];

pub(super) fn choose(
    owner: HWND,
    anchor: HWND,
    can_revoke: bool,
    favorites_only: bool,
    favorite: Option<bool>,
) -> Option<Action> {
    let mut rect = RECT::default();
    unsafe {
        if GetWindowRect(anchor, &mut rect) == 0 {
            return None;
        }
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        let paper = CreateSolidBrush(super::style::menu_color(COLOR_MENU, 0x00252525));
        let appearance = MENUINFO {
            cbSize: size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND,
            hbrBack: paper,
            ..Default::default()
        };
        SetMenuInfo(menu, &appearance);
        for (action, _, text) in ITEMS {
            if match action {
                Action::ShowFavorites => favorites_only,
                Action::ShowAll => !favorites_only,
                Action::AddFavorite => favorite != Some(false),
                Action::RemoveFavorite => favorite != Some(true),
                _ => false,
            } {
                continue;
            }
            if matches!(action, Action::Exit) {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            }
            let mut text: Vec<_> = text.encode_utf16().chain([0]).collect();
            let item = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE | MIIM_ID | MIIM_STRING | MIIM_STATE,
                fType: MFT_OWNERDRAW,
                fState: if matches!(action, Action::Revoke) && !can_revoke {
                    MFS_DISABLED
                } else {
                    MFS_ENABLED
                },
                wID: action as u32,
                dwTypeData: text.as_mut_ptr(),
                ..Default::default()
            };
            InsertMenuItemW(menu, GetMenuItemCount(menu) as u32, 1, &item);
        }
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTALIGN | TPM_TOPALIGN | TPM_NONOTIFY,
            rect.right,
            rect.bottom,
            0,
            owner,
            std::ptr::null(),
        ) as u32;
        DestroyMenu(menu);
        DeleteObject(paper.cast());
        ITEMS
            .iter()
            .find(|(entry, _, _)| *entry as u32 == command)
            .map(|(entry, _, _)| *entry)
    }
}

pub(super) fn measure(owner: HWND, item: &mut MEASUREITEMSTRUCT) {
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96);
    item.itemWidth = 326 * dpi / 96;
    item.itemHeight = 30 * dpi / 96;
}

pub(super) fn draw(owner: HWND, item: &DRAWITEMSTRUCT) {
    let Some((_, icon, label)) = ITEMS
        .iter()
        .find(|(entry, _, _)| *entry as u32 == item.itemID)
    else {
        return;
    };
    let dc = item.hDC;
    let selected = item.itemState & ODS_SELECTED != 0;
    let disabled = item.itemState & ODS_DISABLED != 0;
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96) as i32;
    let pixels = |points| points * dpi / 96;
    unsafe {
        let saved = SaveDC(dc);
        if saved == 0 {
            return;
        }
        let background = if selected {
            super::style::menu_color(COLOR_HIGHLIGHT, 0x00404040)
        } else {
            super::style::menu_color(COLOR_MENU, 0x00252525)
        };
        let color = if disabled {
            super::style::menu_color(COLOR_GRAYTEXT, 0x00848484)
        } else if selected {
            super::style::menu_color(COLOR_HIGHLIGHTTEXT, 0x00ffffff)
        } else {
            super::style::menu_color(COLOR_MENUTEXT, 0x00f8f8f8)
        };
        SetDCBrushColor(dc, background);
        FillRect(dc, &item.rcItem, GetStockObject(DC_BRUSH).cast());
        SetTextColor(dc, color);
        SetBkMode(dc, TRANSPARENT as i32);
        let font = CreateFontW(
            -pixels(14),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            windows_sys::w!("Segoe UI"),
        );
        if !font.is_null() {
            SelectObject(dc, font.cast());
        }
        for (offset, text) in [(10, icon), (31, label)] {
            let mut rect = item.rcItem;
            rect.left += pixels(offset);
            rect.right -= pixels(10);
            let text: Vec<_> = text.encode_utf16().collect();
            DrawTextW(
                dc,
                text.as_ptr(),
                text.len() as i32,
                &mut rect,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        RestoreDC(dc, saved);
        if !font.is_null() {
            DeleteObject(font.cast());
        }
    }
}
