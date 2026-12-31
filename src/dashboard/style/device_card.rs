use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::{ACCENT, ChromeIcon, TEXT, rgb};

pub(super) fn paint(draw: &NMCUSTOMDRAW) -> Option<isize> {
    let list = draw.hdr.hwndFrom;
    let dpi = unsafe { GetDpiForWindow(list) }.max(96) as i32;
    let pixels = |size| (size * dpi + 48) / 96;
    if unsafe { GetWindowLongPtrW(list, GWL_STYLE) } as u32 & LVS_TYPEMASK != LVS_ICON {
        return None;
    }
    if draw.dwDrawStage == CDDS_PREPAINT {
        return Some(CDRF_NOTIFYITEMDRAW as isize);
    }
    if draw.dwDrawStage != CDDS_ITEMPREPAINT {
        return None;
    }
    let index = draw.dwItemSpec;
    let mut icon = RECT {
        left: LVIR_ICON as i32,
        ..Default::default()
    };
    let mut title = [0u16; 192];
    let mut item = LVITEMW {
        pszText: title.as_mut_ptr(),
        cchTextMax: title.len() as i32,
        ..Default::default()
    };
    unsafe {
        if SendMessageW(
            list,
            LVM_GETITEMRECT,
            index,
            &mut icon as *mut RECT as isize,
        ) == 0
        {
            return None;
        }
        let images = SendMessageW(list, LVM_GETIMAGELIST, LVSIL_NORMAL as usize, 0);
        if images == 0 {
            return None;
        }
        let mut width = 0;
        let mut height = 0;
        if ImageList_GetIconSize(images as HIMAGELIST, &mut width, &mut height) != 0 {
            icon.right = icon.left + width;
            icon.bottom = icon.top + height;
        }
        let length = SendMessageW(
            list,
            LVM_GETITEMTEXTW,
            index,
            &mut item as *mut LVITEMW as isize,
        );
        let selected = draw.uItemState & CDIS_SELECTED != 0;
        let focused = draw.uItemState & CDIS_FOCUS != 0;
        let dc = draw.hdc;
        let saved = SaveDC(dc);
        if saved == 0 {
            return None;
        }
        ImageList_Draw(images as HIMAGELIST, 0, dc, icon.left, icon.top, ILD_NORMAL);
        let brush = GetStockObject(DC_BRUSH).cast();
        let mut caption = RECT {
            top: icon.bottom - pixels(32),
            ..icon
        };
        SetDCBrushColor(dc, rgb(20, 20, 20));
        FillRect(dc, &caption, brush);
        SetDCBrushColor(dc, if selected { ACCENT } else { rgb(105, 113, 121) });
        let line = RECT {
            top: icon.bottom - pixels(2),
            ..icon
        };
        FillRect(dc, &line, brush);
        if selected || focused {
            FrameRect(dc, &icon, brush);
        }
        let font = CreateFontW(
            -pixels(14),
            0,
            0,
            0,
            600,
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
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, TEXT);
        ChromeIcon::Monitor.draw(
            dc,
            caption.left + pixels(18),
            caption.top + pixels(16),
            dpi,
            TEXT,
            false,
        );
        caption.left += pixels(37);
        caption.right -= pixels(8);
        let offset = if title.starts_with(&[0x2605, 32]) {
            let mut star = RECT {
                left: icon.right - pixels(31),
                top: icon.top + pixels(10),
                right: icon.right - pixels(8),
                bottom: icon.top + pixels(32),
            };
            DrawTextW(
                dc,
                windows_sys::w!("★"),
                1,
                &mut star,
                DT_CENTER | DT_SINGLELINE,
            );
            2
        } else {
            0
        };
        DrawTextW(
            dc,
            title[offset..].as_ptr(),
            (length as i32 - offset as i32).max(0),
            &mut caption,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        RestoreDC(dc, saved);
        if !font.is_null() {
            DeleteObject(font.cast());
        }
        Some(CDRF_SKIPDEFAULT as isize)
    }
}
