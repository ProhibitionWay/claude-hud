//! A picture of a window that is on no screen.

use image::{DynamicImage, RgbaImage};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GdiFlush, SelectObject,
    },
    Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
    UI::HiDpi::{GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext},
    UI::WindowsAndMessaging::{GetClientRect, GetWindowRect, PW_RENDERFULLCONTENT},
};

/// The part `of` (on the desktop) of a window. An error if Windows gives no picture of it.
pub fn shot(window: HWND, of: RECT) -> Result<DynamicImage, String> {
    // A program that knows nothing of high resolutions draws small, and Windows enlarges it only on a screen. So all is
    // measured as the window itself counts.
    let mut seen = RECT::default();
    // SAFETY: only asks; the setting of this thread is put back.
    let before = unsafe {
        let _ = GetWindowRect(window, &mut seen);
        SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(window))
    };
    let done = in_its_scale(window, seen, of);
    // SAFETY: as above.
    unsafe { SetThreadDpiAwarenessContext(before) };
    done
}

fn in_its_scale(window: HWND, seen: RECT, of: RECT) -> Result<DynamicImage, String> {
    let (mut frame, mut inside, mut corner) = (RECT::default(), RECT::default(), POINT::default());
    // SAFETY: plain questions about a window; a dead one only makes them fail.
    unsafe {
        GetWindowRect(window, &mut frame).map_err(|_| "the window is gone")?;
        GetClientRect(window, &mut inside).map_err(|_| "the window is gone")?;
        let _ = ClientToScreen(window, &mut corner);
    }
    let image = print(window, frame.right - frame.left, frame.bottom - frame.top)?;
    let cut = |l: i32, t: i32, r: i32, b: i32| {
        let (w, h) = (image.width() as i32, image.height() as i32);
        let (l, t) = ((l - frame.left).clamp(0, w), (t - frame.top).clamp(0, h));
        let (r, b) = ((r - frame.left).clamp(l, w), (b - frame.top).clamp(t, h));
        image::imageops::crop_imm(&image, l as u32, t as u32, (r - l) as u32, (b - t) as u32).to_image()
    };
    // The frame is drawn even if the program's own part is not.
    let content = cut(corner.x, corner.y, corner.x + inside.right, corner.y + inside.bottom);
    let mut pixels = content.pixels();
    let first = pixels.next();
    if pixels.all(|p| Some(p) == first) {
        return Err(
            "the picture is one single colour: the window is empty, or it draws with the graphics card (OpenGL), \
            which Windows does not show on a hidden desktop. Use window_read"
                .into(),
        );
    }
    let factor = f64::from(frame.right - frame.left) / f64::from((seen.right - seen.left).max(1));
    let scaled = |v: i32| (f64::from(v) * factor).round() as i32;
    let (x, y) = (frame.left + scaled(of.left - seen.left), frame.top + scaled(of.top - seen.top));
    // The size on its own: with both edges rounded, a control of 25 pixels got 26 on a screen at 150 %.
    let part = cut(x, y, x + scaled(of.right - of.left), y + scaled(of.bottom - of.top));
    if part.width() == 0 || part.height() == 0 {
        return Err("it is out of view: scroll to it, or look at the window".into());
    }
    Ok(part.into())
}

fn print(window: HWND, width: i32, height: i32) -> Result<RgbaImage, String> {
    if !(1..=16384).contains(&width) || !(1..=16384).contains(&height) {
        return Err("the window has no size".into());
    }
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        // Negative: the top row comes first.
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    let mut bits = std::ptr::null_mut();
    // SAFETY: the bitmap has width * height pixels of 4 bytes, is read before it is deleted, and all is deleted once.
    let mut bytes = unsafe {
        let dc = CreateCompatibleDC(None);
        let made = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        let Ok(bitmap) = made else {
            let _ = DeleteDC(dc);
            return Err("no memory for the picture".into());
        };
        let before = SelectObject(dc, bitmap.into());
        let ok = PrintWindow(window, dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool();
        let _ = GdiFlush();
        let bytes = std::slice::from_raw_parts(bits.cast::<u8>(), width as usize * height as usize * 4).to_vec();
        SelectObject(dc, before);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        if !ok {
            return Err("the window gives no picture".into());
        }
        bytes
    };
    for p in bytes.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        p[3] = 255;
    }
    Ok(RgbaImage::from_raw(width as u32, height as u32, bytes).expect("the size fits"))
}
