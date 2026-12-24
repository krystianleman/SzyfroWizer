//! Czy okno jest faktycznie widoczne. Zasłonięte = animacje stoją i nie zużywają CPU.
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetAncestor, GetWindowRect, IsIconic, IsWindowVisible, WindowFromPoint, GA_ROOT};

/// Sprawdza siatkę 6 x 6 punktów okna: wystarczy, że jeden należy do niego.
pub fn widoczne(okno: isize) -> bool {
    let okno = okno as HWND;
    // SAFETY: zwykłe zapytania o okno; nieważny uchwyt daje zera, nie awarię
    unsafe {
        if IsWindowVisible(okno) == 0 || IsIconic(okno) != 0 {
            return false;
        }
        let mut ukryte = 0u32;
        DwmGetWindowAttribute(okno, DWMWA_CLOAKED as u32, &mut ukryte as *mut _ as *mut _, 4);
        if ukryte != 0 {
            return false; // inny pulpit wirtualny
        }
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(okno, &mut r) == 0 {
            return true;
        }
        let (sz, wy) = (r.right - r.left, r.bottom - r.top);
        (0..36).any(|i| {
            let p = POINT { x: r.left + sz * (2 * (i % 6) + 1) / 12, y: r.top + wy * (2 * (i / 6) + 1) / 12 };
            GetAncestor(WindowFromPoint(p), GA_ROOT) == okno
        })
    }
}
