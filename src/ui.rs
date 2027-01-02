/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
use crate::app::*;
use crate::lang::{self, Lang};
use crate::worker;
use std::fs;
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{COLORREF, GetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus::{
    GdipCreateBitmapFromStream, GdipCreateFromHDC, GdipDeleteGraphics, GdipDisposeImage,
    GdipDrawImageRectI, GdipSetInterpolationMode, GdipSetPixelOffsetMode, GdiplusStartup,
    GdiplusStartupInput, GpBitmap, GpGraphics, GpImage, InterpolationModeHighQualityBicubic,
    PixelOffsetModeHighQuality,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::Win32::System::Com::CoTaskMemFree;

const ID_TITLE: i32 = 101;
const ID_SUBTITLE: i32 = 102;
const ID_LIST: i32 = 103;
const ID_PATH_LABEL: i32 = 104;
const ID_EDIT_PATH: i32 = 105;
const ID_BTN_CHANGE: i32 = 106;
const ID_BTN_INSTALL: i32 = 107;
const ID_STATUS: i32 = 108;
const ID_PROGRESS: i32 = 109;
const ID_LANG: i32 = 110;
const ID_BTN_RETRY: i32 = 111;
const ID_SOURCE_LINK: i32 = 112;
const ID_BTN_STOP: i32 = 113;
const ID_LOGO: i32 = 114;
const ID_PROGRESS_FILE: i32 = 115;
const ID_PROGRESS_FILE_LABEL: i32 = 116;
const ID_BTN_LOG: i32 = 117;
const ID_BTN_CLEAR: i32 = 118;
const ID_BTN_SELECT_ALL: i32 = 119;
const ID_BTN_CHECK: i32 = 120;
const ID_BUNDLE_LABEL: i32 = 121;
const ID_BUNDLE: i32 = 122;
const ID_SELF_VERSION: i32 = 123;
const ID_PRIORITY: i32 = 124;
const ID_LOG_TITLE: i32 = 201;
const ID_LOG_HINT: i32 = 202;
const ID_LOG_TEXT: i32 = 203;
const ID_LOG_REFRESH: i32 = 204;
const LIST_TOP: i32 = 178;

const IDC_EDIT_MSG: u32 = 0x0143;
const IDC_SET_MSG: u32 = 0x014E;
const SS_NOPREFIX_V: i32 = 0x80;
static DPI: AtomicU32 = AtomicU32::new(96);
static TEST_DPI: AtomicU32 = AtomicU32::new(0);
static CAPTURE_PATH: OnceLock<String> = OnceLock::new();
static CAPTURE_DELAY_MS: AtomicU32 = AtomicU32::new(4000);
static CAPTURE_DONE: AtomicBool = AtomicBool::new(false);
static TOOLTIPS: OnceLock<isize> = OnceLock::new();
static SELF_VERSION_BRUSH: OnceLock<isize> = OnceLock::new();
static TOOLTIP_TEXTS: OnceLock<std::sync::Mutex<Vec<Vec<u16>>>> = OnceLock::new();
static UI_TEST: OnceLock<(String, Vec<String>)> = OnceLock::new();
static TEST_STARTED: AtomicBool = AtomicBool::new(false);
static AUTO_RESUME: OnceLock<(String, Vec<String>)> = OnceLock::new();
static RESUME_STARTED: AtomicBool = AtomicBool::new(false);
static UI_READY: AtomicBool = AtomicBool::new(false);
/// Канонический прозрачный логотип SiaGlobe с сайта siaplc.ru (assets SiaGlobeNew).
static LOGO_PNG: &[u8] = include_bytes!("../assets/sia-globe-logo.png");
static GDIPLUS_TOKEN: OnceLock<usize> = OnceLock::new();
static LOG_HWND: AtomicIsize = AtomicIsize::new(0);
const WM_APP_CAPTURE: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 4;
const WM_APP_CAPTURE_DONE: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 5;

#[link(name = "user32")]
extern "system" {
    fn PrintWindow(hwnd: HWND, hdc: HDC, flags: u32) -> i32;
}

pub fn schedule_capture(path: String, delay_ms: u32) {
    let _ = CAPTURE_PATH.set(path);
    CAPTURE_DELAY_MS.store(delay_ms.max(100), Ordering::Relaxed);
}

pub fn set_test_dpi(dpi: u32) { TEST_DPI.store(dpi.clamp(72, 240), Ordering::Relaxed); }

pub fn set_ui_test(base: String, ids: Vec<String>) { let _ = UI_TEST.set((base, ids)); }

pub fn set_resume_after_self_update(base: String, ids: Vec<String>) {
    let _ = AUTO_RESUME.set((base, ids));
    crate::shared().lock().unwrap_or_else(|e| e.into_inner()).resumed_after_self_update = true;
}

struct Gdi {
    title: isize,
    body: isize,
    small: isize,
    tiny: isize,
    /// Текст журнала — роль «Пояснения»: 17/20 от основного кегля (18 → 15 logical px).
    log: isize,
    bold: isize,
    bg: isize,
    white: isize,
    checks: isize,
    check_size: i32,
    logo: isize,
    logo_x: i32,
    logo_y: i32,
    logo_size: i32,
}
static GDI: OnceLock<Gdi> = OnceLock::new();
static CLASS_REGISTERED: OnceLock<()> = OnceLock::new();

fn wide(s: &str) -> Vec<u16> { OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect() }
fn px(v: i32) -> i32 { (v as f64 * DPI.load(Ordering::Relaxed) as f64 / 96.0).round() as i32 }
/// Шкала пояснений: при основном кегле 20 — 17, при 18 — 15. Размер
/// вычисляется из основного, а не задаётся отдельным несвязанным числом.
fn explanatory_px(base_px: i32) -> i32 { ((base_px as f32 * 17.0 / 20.0).round() as i32).max(1) }
fn rgb(r: u8, g: u8, b: u8) -> COLORREF { r as u32 | ((g as u32) << 8) | ((b as u32) << 16) }
fn accent() -> COLORREF { rgb(232, 93, 0) }
fn accent_hover() -> COLORREF { rgb(196, 78, 0) }
fn text_dark() -> COLORREF { rgb(36, 27, 20) }
/// Чистый белый холст формы. Тёплые линии и подсветки берём из LUMA-1:
/// белый фон, оранжевый акцент #E85D00, тёплая бумага #FFF8EE, линии #F0DFC4.
fn page_bg() -> COLORREF { rgb(255, 255, 255) }
fn self_version_text() -> COLORREF { rgb(19, 107, 58) }
fn self_version_bg() -> COLORREF { rgb(228, 245, 233) }
fn priority_text_color() -> COLORREF { rgb(104, 96, 88) }

fn set_text(hwnd: HWND, s: &str) {
    let w = wide(s);
    unsafe { SetWindowTextW(hwnd, w.as_ptr()); }
}

fn get_text(hwnd: HWND) -> String {
    unsafe {
        let n = GetWindowTextLengthW(hwnd);
        if n <= 0 { return String::new(); }
        let mut b = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(hwnd, b.as_mut_ptr(), b.len() as i32);
        String::from_utf16_lossy(&b[..got.max(0) as usize])
    }
}

fn ctrl(hwnd: HWND, id: i32) -> HWND { unsafe { GetDlgItem(hwnd, id) } }

fn gdi() -> &'static Gdi { GDI.get().expect("GDI initialized") }

fn make_state_checks(dpi: u32) -> Result<isize, String> {
    unsafe {
        let s = ((24.0 * dpi as f32 / 96.0).round() as i32).max(24);
        let list = ImageList_Create(s, s, ILC_COLOR32, 2, 2);
        if list == 0 { return Err("ImageList_Create не удался".to_string()); }
        let screen = GetDC(std::ptr::null_mut());
        let dc = CreateCompatibleDC(screen);
        let white = CreateSolidBrush(rgb(255, 255, 255));
        let soft = CreateSolidBrush(rgb(255, 240, 230));
        let orange = CreateSolidBrush(accent());
        let border = CreatePen(PS_SOLID, (s / 13).max(2), accent());
        let tick = CreatePen(PS_SOLID, (s / 9).max(3), rgb(255, 255, 255));
        for checked in [false, true] {
            let bmp = CreateCompatibleBitmap(screen, s, s);
            let old = SelectObject(dc, bmp as HGDIOBJ);
            let full = RECT { left: 0, top: 0, right: s, bottom: s };
            FillRect(dc, &full, white);
            let inset = (s as f32 * 0.08).round() as i32;
            let old_brush = SelectObject(dc, if checked { orange } else { soft } as HGDIOBJ);
            let old_pen = SelectObject(dc, if checked { orange } else { border } as HGDIOBJ);
            RoundRect(dc, inset, inset, s - inset, s - inset, s / 3, s / 3);
            if checked {
                SelectObject(dc, tick as HGDIOBJ);
                MoveToEx(dc, (s as f32 * 0.26) as i32, (s as f32 * 0.52) as i32, std::ptr::null_mut());
                LineTo(dc, (s as f32 * 0.43) as i32, (s as f32 * 0.69) as i32);
                LineTo(dc, (s as f32 * 0.76) as i32, (s as f32 * 0.31) as i32);
            }
            SelectObject(dc, old_pen); SelectObject(dc, old_brush);
            SelectObject(dc, old);
            ImageList_Add(list, bmp, std::ptr::null_mut());
            DeleteObject(bmp as HGDIOBJ);
        }
        DeleteObject(border as HGDIOBJ); DeleteObject(tick as HGDIOBJ);
        DeleteObject(orange as HGDIOBJ); DeleteObject(soft as HGDIOBJ); DeleteObject(white as HGDIOBJ);
        DeleteDC(dc); ReleaseDC(std::ptr::null_mut(), screen);
        Ok(list as isize)
    }
}

/// Растеризовать вшитый прозрачный PNG канонического логотипа средствами
/// GDI+ в небольшой HBITMAP под текущий DPI. Фирменное правило: логотип
/// SiaGlobe всегда на белом фоне, поэтому прозрачный эталон кладётся на
/// белую подложку (не на синий и не на цветной фон окна).
/// Возвращает HBITMAP и координаты/размер в физических пикселях.
fn make_logo_bitmap(dpi: u32) -> Result<(isize, i32, i32, i32), String> {
    unsafe {
        if GDIPLUS_TOKEN.get().is_none() {
            let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
            let mut token = 0usize;
            let st = GdiplusStartup(&mut token, &input, std::ptr::null_mut());
            if st != 0 { return Err(format!("GDI+ не запустился: status {st}")); }
            let _ = GDIPLUS_TOKEN.set(token);
        }
        // Исходник 512×512: сам знак занимает bbox (16,66)–(496,446), 480×380.
        // Видимый знак ~46 logical px по высоте, центр — на середине двух строк
        // заголовка (y≈50.5), левый край знака — на x=24 logical px, как шапка.
        let scale = dpi as f32 / 96.0;
        let side = ((46.0f32 * 512.0 / 380.0) * scale).round() as i32;
        let x = ((24.0 * scale) - (16.0 * side as f32 / 512.0)).round() as i32;
        let y = ((50.5 * scale) - (side as f32 / 2.0)).round() as i32;
        if side < 1 { return Err("недопустимый размер логотипа".to_string()); }

        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() { return Err("GetDC для логотипа не удался".to_string()); }
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, side, side);
        if mem.is_null() || bmp.is_null() {
            if !mem.is_null() { DeleteDC(mem); } ReleaseDC(std::ptr::null_mut(), screen);
            return Err("не создать HBITMAP для логотипа".to_string());
        }
        let old = SelectObject(mem, bmp as HGDIOBJ);
        let brush = CreateSolidBrush(rgb(255, 255, 255));
        let full = RECT { left: 0, top: 0, right: side, bottom: side };
        FillRect(mem, &full, brush);
        DeleteObject(brush as HGDIOBJ);

        let stream = SHCreateMemStream(LOGO_PNG.as_ptr(), LOGO_PNG.len() as u32);
        if stream.is_null() {
            SelectObject(mem, old); DeleteObject(bmp as HGDIOBJ); DeleteDC(mem); ReleaseDC(std::ptr::null_mut(), screen);
            return Err("не открыть вшитый PNG логотипа".to_string());
        }
        let mut image: *mut GpBitmap = std::ptr::null_mut();
        let st_image = GdipCreateBitmapFromStream(stream, &mut image);
        if st_image != 0 || image.is_null() {
            SelectObject(mem, old); DeleteObject(bmp as HGDIOBJ); DeleteDC(mem); ReleaseDC(std::ptr::null_mut(), screen);
            return Err(format!("GDI+ не декодировал PNG логотипа: status {st_image}"));
        }
        let mut graphics: *mut GpGraphics = std::ptr::null_mut();
        let mut st = GdipCreateFromHDC(mem, &mut graphics);
        if st == 0 {
            let _ = GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
            let _ = GdipSetPixelOffsetMode(graphics, PixelOffsetModeHighQuality);
            st = GdipDrawImageRectI(graphics, image as *mut GpImage, 0, 0, side, side);
            let _ = GdipDeleteGraphics(graphics);
        }
        let _ = GdipDisposeImage(image as *mut GpImage);
        SelectObject(mem, old); DeleteDC(mem); ReleaseDC(std::ptr::null_mut(), screen);
        if st != 0 {
            DeleteObject(bmp as HGDIOBJ);
            return Err(format!("GDI+ не нарисовал логотип: status {st}"));
        }
        Ok((bmp as isize, x, y, side))
    }
}

fn init_gdi(hwnd: HWND) -> Result<(), String> {
    let requested = TEST_DPI.load(Ordering::Relaxed);
    let dpi = if requested > 0 { requested } else { unsafe { GetDpiForWindow(hwnd) } };
    let dpi = if dpi == 0 { 96 } else { dpi };
    DPI.store(dpi, Ordering::Relaxed);
    let face = wide("Segoe UI");
    unsafe {
        let h = |logical_px: i32| -((logical_px as f32 * dpi as f32 / 96.0).round() as i32);
        let mk = |p: i32, weight: i32| -> Result<isize, String> {
            let f = CreateFontW(h(p), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr());
            if f.is_null() { Err("CreateFontW вернул NULL".to_string()) } else { Ok(f as isize) }
        };
        let checks = make_state_checks(dpi)?;
        let (logo, logo_x, logo_y, logo_size) = make_logo_bitmap(dpi)?;
        let body_px = 18;
        let g = Gdi { title: mk(29, 700)?, body: mk(body_px, 400)?, small: mk(15, 400)?, tiny: mk(12, 600)?, log: mk(explanatory_px(body_px), 400)?, bold: mk(19, 700)?, bg: CreateSolidBrush(page_bg()) as isize, white: CreateSolidBrush(rgb(255,255,255)) as isize, checks, check_size: ((24.0 * dpi as f32 / 96.0).round() as i32).max(24), logo, logo_x, logo_y, logo_size };
        if g.bg == 0 || g.white == 0 { return Err("не создать кисти GDI".to_string()); }
        let _ = GDI.set(g);
    }
    Ok(())
}

fn init_common_controls() {
    unsafe {
        let c = INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_LISTVIEW_CLASSES | ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES | ICC_WIN95_CLASSES };
        InitCommonControlsEx(&c);
    }
}

fn create_child(parent: HWND, class: &str, text: &str, style: u32, exstyle: u32, id: i32, font: isize, x: i32, y: i32, w: i32, h: i32) -> Result<HWND, String> {
    let c = wide(class); let tx = wide(text);
    let hc: HWND = unsafe { CreateWindowExW(exstyle, c.as_ptr(), tx.as_ptr(), style | WS_CHILD | WS_VISIBLE, x, y, w, h, parent, id as usize as *mut c_void, GetModuleHandleW(std::ptr::null()), std::ptr::null()) };
    if hc.is_null() { return Err(format!("не создать контрол {class} id {id}")); }
    unsafe { SendMessageW(hc, WM_SETFONT, font as usize, 1); }
    Ok(hc)
}

/// Заполнить выпадающий список наборов над таблицей программ.
fn fill_bundle_combo(hwnd: HWND, lang_now: Lang, profile: &str) {
    let combo = ctrl(hwnd, ID_BUNDLE);
    if combo.is_null() { return; }
    unsafe {
        SendMessageW(combo, 0x014B, 0, 0); // CB_RESETCONTENT
        let mut selected = 0usize;
        let mut prompt = wide(lang::t(lang_now).bundle_placeholder);
        SendMessageW(combo, 0x0143, 0, prompt.as_mut_ptr() as LPARAM); // стартовая строка выбора
        for (i, p) in crate::model::BUNDLE_PROFILES.iter().enumerate() {
            let mut text = wide(lang::bundle_title(lang_now, p));
            SendMessageW(combo, 0x0143, 0, text.as_mut_ptr() as LPARAM); // CB_ADDSTRING
            if *p == profile { selected = i + 1; }
        }
        SendMessageW(combo, 0x014E, selected, 0); // CB_SETCURSEL
    }
}

/// Полностью заново нарисовать строки активного набора: при смене набора
/// меняется и число программ, и зависимости, и их состояние установки.
fn fill_program_rows(hwnd: HWND, lang_now: Lang) {
    let (programs, installed) = {
        let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        (s.manifest.programs.clone(), s.installed.clone())
    };
    let list = ctrl(hwnd, ID_LIST);
    unsafe { SendMessageW(list, LVM_DELETEALLITEMS, 0, 0); }
    for (row, p) in programs.iter().enumerate() {
        let mut first = wide(&p.display_name());
        let mut item = LVITEMW { mask: LVIF_TEXT, iItem: row as i32, iSubItem: 0, pszText: first.as_mut_ptr(), cchTextMax: 0, ..Default::default() };
        unsafe { SendMessageW(list, LVM_INSERTITEMW, 0, &mut item as *mut LVITEMW as LPARAM); }
        set_subitem(list, row as i32, 1, &lang::summary(lang_now, &p.id, &p.summary));
        set_subitem(list, row as i32, 2, &p.stack);
        set_subitem(list, row as i32, 3, &p.snapshot.version);
        set_subitem(list, row as i32, 4, "…");
        set_subitem(list, row as i32, 5, "");
        let installed_text = installed.get(row).cloned().flatten().map(|v| worker::short_version(&v)).unwrap_or_else(|| "—".to_string());
        set_subitem(list, row as i32, 6, &installed_text);
        set_subitem(list, row as i32, 7, &lang::maturity(lang_now, &p.maturity));
    }
    // Системные runtime-компоненты — часть таблицы, но без отдельной галочки:
    // они ставятся автоматически по зависимостям отмеченных программ.
    let dep_count = { crate::shared().lock().unwrap_or_else(|e| e.into_inner()).manifest.dependencies.len() };
    if dep_count > 0 {
        let row = programs.len();
        let mut label = wide(lang::dependencies_label(lang_now));
        let mut item = LVITEMW { mask: LVIF_TEXT, iItem: row as i32, iSubItem: 0, pszText: label.as_mut_ptr(), cchTextMax: 0, ..Default::default() };
        unsafe { SendMessageW(list, LVM_INSERTITEMW, 0, &mut item as *mut LVITEMW as LPARAM); }
    }
    update_maturity_tooltips(hwnd, lang_now);
    unsafe { InvalidateRect(list, std::ptr::null(), 0); }
}

fn build_controls(hwnd: HWND) -> Result<(), String> {
    let (lang_now, bundle_dir, bundle_profile, priority_now) = {
        let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        (s.lang, s.install_dir.clone(), s.bundle_profile.clone(),
         lang::priority_label(s.lang, s.priority_checked, matches!(s.source_priority, SourcePriority::SiteFirst)))
    };
    let tr = lang::t(lang_now); let g = gdi();
    let w = px(1502);
    unsafe {
        let _ = SetWindowTextW(hwnd, wide(&lang::window_title(lang_now, &bundle_profile)).as_ptr());
        InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_LISTVIEW_CLASSES | ICC_PROGRESS_CLASS | ICC_WIN95_CLASSES });
    }
    // Логотип слева от двухстрочного блока. SS_BITMAP (0x0E): HBITMAP уже
    // растеризован GDI+ под DPI окна; STM_SETIMAGE (0x0172) отдаёт его STATIC.
    let logo = create_child(hwnd, "STATIC", "", WS_CHILD | WS_VISIBLE | 0x0000_000E, 0, ID_LOGO, g.body, g.logo_x, g.logo_y, g.logo_size, g.logo_size)?;
    unsafe { SendMessageW(logo, 0x0172, 0, g.logo as LPARAM); }
    let _ = create_child(hwnd, "STATIC", lang::bundle_title(lang_now, &bundle_profile), WS_CHILD | WS_VISIBLE, 0, ID_TITLE, g.title, px(96), px(16), px(1000), px(40))?;
    let _ = create_child(hwnd, "STATIC", tr.subtitle, WS_CHILD | WS_VISIBLE, 0, ID_SUBTITLE, g.body, px(98), px(57), px(900), px(28))?;
    let _ = create_child(hwnd, "COMBOBOX", "", WS_CHILD | WS_VISIBLE | WS_TABSTOP | CBS_DROPDOWNLIST as u32, 0, ID_LANG, g.body, w - px(196), px(22), px(166), px(300))?;
    // Иконка журнала в верхней панели: рисуется владельцем как белый лист
    // с оранжевыми строками; рядом остаётся штатный выбор языка.
    let _ = create_child(hwnd, "BUTTON", tr.log_button, WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32, 0, ID_BTN_LOG, g.body, w - px(196) - px(46), px(22), px(38), px(32))?;
    // Панель действий над списком.
    let _ = create_child(hwnd, "BUTTON", tr.deselect_all, WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32, 0, ID_BTN_CLEAR, g.body, px(24), px(92), px(184), px(32))?;
    let _ = create_child(hwnd, "BUTTON", tr.select_all, WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32, 0, ID_BTN_SELECT_ALL, g.body, px(216), px(92), px(144), px(32))?;
    let _ = create_child(hwnd, "BUTTON", tr.check_updates, WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32, 0, ID_BTN_CHECK, g.body, px(368), px(92), px(368), px(32))?;
    // Рядом с кнопкой обновления всегда видна установленная версия SiaSetup.
    // Цветную плашку рисует сама форма в WM_CTLCOLORSTATIC.
    let _ = create_child(hwnd, "STATIC", &lang::self_version_label(lang_now), WS_CHILD | WS_VISIBLE | 0x0000_0001 | 0x0000_0200 | SS_NOPREFIX_V as u32, 0, ID_SELF_VERSION, g.bold, px(752), px(92), px(384), px(32))?;
    // Тихий серый приоритет источника рядом с версией: фон не выделяем.
    let _ = create_child(hwnd, "STATIC", priority_now, WS_CHILD | WS_VISIBLE | 0x0000_0200 | SS_NOPREFIX_V as u32, 0, ID_PRIORITY, g.small, px(1144), px(92), px(158), px(32))?;
    // Над списком программ — собственный список наборов одного SiaSetup.exe.
    let _ = create_child(hwnd, "STATIC", tr.bundle_label, WS_CHILD | WS_VISIBLE, 0, ID_BUNDLE_LABEL, g.body, px(24), px(133), px(158), px(28))?;
    let _ = create_child(hwnd, "COMBOBOX", "", WS_CHILD | WS_VISIBLE | WS_TABSTOP | CBS_DROPDOWNLIST as u32, 0, ID_BUNDLE, g.body, px(186), px(128), px(700), px(300))?;
    fill_bundle_combo(hwnd, lang_now, &bundle_profile);
    let list = create_child(hwnd, "SysListView32", "", WS_CHILD | WS_VISIBLE | WS_TABSTOP | LVS_REPORT | LVS_SHOWSELALWAYS | LVS_NOSORTHEADER, WS_EX_CLIENTEDGE, ID_LIST, g.body, px(24), px(LIST_TOP), w - px(48), px(380))?;
    unsafe {
        // Чекбоксы рисует сама программа в NM_CUSTOMDRAW: так они крупные и строго по верхнему краю строки.
        SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as LPARAM);
        // Высота строки — два ряда текста. Маленький пустой список изображений задаёт её штатно для report-view.
        let row_metrics = ImageList_Create(1, px(58), ILC_COLOR32, 1, 1);
        SendMessageW(list, LVM_SETIMAGELIST, LVSIL_SMALL as usize, row_metrics as LPARAM);
    }
    let cols = [(tr.col_program, px(340)), (tr.col_purpose, px(470)), (tr.col_stack, px(150)), (tr.col_version, px(100)), (tr.col_github, px(140)), (tr.col_check, px(58)), (tr.col_installed, px(101)), (tr.col_maturity, px(85))];
    for (i, (name, cx)) in cols.iter().enumerate() {
        let mut wtx = wide(name);
        let mut col = LVCOLUMNW { mask: LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM | LVCF_FMT, fmt: LVCFMT_LEFT, cx: *cx, pszText: wtx.as_mut_ptr(), cchTextMax: 0, iSubItem: i as i32, ..Default::default() };
        unsafe { SendMessageW(list, LVM_INSERTCOLUMNW, i, &mut col as *mut _ as LPARAM); }
    }
    unsafe {
        let header = SendMessageW(list, LVM_GETHEADER, 0, 0) as HWND;
        if !header.is_null() { SendMessageW(header, WM_SETFONT, g.tiny as usize, 1); }
    }
    fill_program_rows(hwnd, lang_now);
    let _ = create_child(hwnd, "STATIC", tr.folder, WS_CHILD | WS_VISIBLE | SS_NOPREFIX_V as u32, 0, ID_PATH_LABEL, g.body, px(24), px(538), px(178), px(28))?;
    let edit = create_child(hwnd, "EDIT", &bundle_dir, WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | 0x0080, 0, ID_EDIT_PATH, g.body, px(206), px(532), w - px(430), px(34))?;
    let _ = edit;
    let _ = create_child(hwnd, "BUTTON", tr.change, WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32, 0, ID_BTN_CHANGE, g.body, w - px(214), px(532), px(190), px(34))?;
    let _ = create_child(hwnd, "BUTTON", "", WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32, 0, ID_BTN_INSTALL, g.bold, px(24), px(590), px(280), px(46))?;
    // Сам комментарий — owner-draw карточка: белый прямоугольник и текст
    // рисуются одним контролом, поэтому подложка не может закрыть надпись,
    // а при скрытых «Стоп»/«Повторить» карточка и текст идут до правого края.
    let _ = create_child(hwnd, "STATIC", "", WS_CHILD | WS_VISIBLE | 0x0000_000D, 0, ID_STATUS, g.body, px(320), px(586), w - px(344), px(64))?;
    let retry = create_child(hwnd, "BUTTON", tr.retry, WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32, 0, ID_BTN_RETRY, g.body, w - px(200), px(590), px(174), px(38))?;
    unsafe { ShowWindow(retry, SW_HIDE); }
    let stop = create_child(hwnd, "BUTTON", tr.stop, WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32, 0, ID_BTN_STOP, g.body, w - px(200), px(590), px(174), px(38))?;
    unsafe { ShowWindow(stop, SW_HIDE); }
    let progress = create_child(hwnd, "msctls_progress32", "", WS_CHILD | WS_VISIBLE | PBS_SMOOTH, 0, ID_PROGRESS, g.body, px(24), px(651), w - px(48), px(24))?;
    let file_label = create_child(hwnd, "STATIC", "", WS_CHILD | WS_VISIBLE | SS_NOPREFIX_V as u32 | 0x4000, 0, ID_PROGRESS_FILE_LABEL, g.body, px(24), px(682), w - px(48), px(24))?;
    let file_progress = create_child(hwnd, "msctls_progress32", "", WS_CHILD | WS_VISIBLE | PBS_SMOOTH, 0, ID_PROGRESS_FILE, g.body, px(24), px(710), w - px(48), px(20))?;
    // Полная ссылка текущей загрузки; длинный путь аккуратно обрезается многоточием.
    let _ = create_child(hwnd, "STATIC", "", WS_CHILD | WS_VISIBLE | SS_NOPREFIX_V as u32 | 0x4000, 0, ID_SOURCE_LINK, g.body, px(24), px(736), w - px(48), px(24))?;
    unsafe {
        let none = wide("");
        SetWindowTheme(progress, none.as_ptr(), none.as_ptr());
        SetWindowTheme(file_progress, none.as_ptr(), none.as_ptr());
        SendMessageW(progress, PBM_SETRANGE32, 0, 1000);
        SendMessageW(progress, PBM_SETPOS, 0, 0);
        SendMessageW(progress, PBM_SETBARCOLOR, 0, accent() as LPARAM);
        SendMessageW(progress, PBM_SETBKCOLOR, 0, rgb(255, 240, 230) as LPARAM);
        SendMessageW(file_progress, PBM_SETRANGE32, 0, 1000);
        SendMessageW(file_progress, PBM_SETPOS, 0, 0);
        SendMessageW(file_progress, PBM_SETBARCOLOR, 0, accent() as LPARAM);
        SendMessageW(file_progress, PBM_SETBKCOLOR, 0, rgb(255, 240, 230) as LPARAM);
        ShowWindow(file_label, SW_HIDE);
        ShowWindow(file_progress, SW_HIDE);
    }
    let combo = ctrl(hwnd, ID_LANG);
    for (i, s) in ["RU", "EN", "中文"].iter().enumerate() {
        let mut ws = wide(s); unsafe { SendMessageW(combo, IDC_EDIT_MSG, 0, ws.as_mut_ptr() as LPARAM); }
        if i as i32 == match lang_now { Lang::Ru => 0, Lang::En => 1, Lang::Zh => 2 } { unsafe { SendMessageW(combo, IDC_SET_MSG, i, 0); } }
    }
    UI_READY.store(true, Ordering::Relaxed);
    refresh_ui(hwnd, false);
    Ok(())
}

fn set_subitem(list: HWND, row: i32, col: i32, text: &str) {
    let mut w = wide(text);
    let mut it = LVITEMW { iItem: row, iSubItem: col, pszText: w.as_mut_ptr(), cchTextMax: 0, ..Default::default() };
    unsafe { SendMessageW(list, LVM_SETITEMTEXTW, row as usize, &mut it as *mut _ as LPARAM); }
}

fn set_checked(_list: HWND, row: i32, yes: bool) {
    let mut s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = s.checked.get_mut(row as usize) { *v = yes; }
}

fn checked_rows(hwnd: HWND) -> Vec<usize> {
    let _ = hwnd;
    let rows: Vec<usize> = { let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner()); s.checked.iter().enumerate().filter_map(|(i, v)| if *v { Some(i) } else { None }).collect() };
    rows
}

fn display_summary(s: &AppState, p: &crate::model::ProgramCard) -> String {
    let mut text = lang::summary(s.lang, &p.id, &p.summary);
    if p.id == "SiaSetup" {
        if let Some(st) = &s.self_status { text.push_str(&lang::self_note(s.lang, st)); }
    }
    text
}

/// Пересчитать установленные версии и единое умное правило для ВСЕХ программ:
/// отсутствует или старее актуальной — галочка включена; актуальная или новее — снята.
/// Ручной выбор сохраняется до следующей смены папки или нового ответа каталога.
fn apply_smart_defaults(hwnd: HWND) {
    let path = get_text(ctrl(hwnd, ID_EDIT_PATH)).trim().to_string();
    let list = ctrl(hwnd, ID_LIST);
    let (logs, summaries, installed_texts) = {
        let mut s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        s.install_dir = path;
        let (saved_profile, saved_dir) = (s.bundle_profile.clone(), s.install_dir.clone());
        s.bundle_dirs.insert(saved_profile, saved_dir);
        let old_installed = s.installed.clone();
        let old_checked = s.checked.clone();
        let programs = s.manifest.programs.clone();
        let mut logs = Vec::new();
        let mut installed_texts = Vec::with_capacity(programs.len());
        for (i, p) in programs.iter().enumerate() {
            let installed = worker::installed_version_for(std::path::Path::new(&s.install_dir), p);
            if let Some(slot) = s.installed.get_mut(i) { *slot = installed.clone(); }
            let latest = effective_version(&s, &p.id);
            let actual = match (&installed, &latest) {
                (Some(v), Some(l)) => worker::version_cmp(v, l) >= 0,
                _ => false,
            };
            let choice = !actual;
            if let Some(v) = s.checked.get_mut(i) { *v = choice; }
            installed_texts.push(installed.as_deref().map(worker::short_version).unwrap_or_else(|| "—".to_string()));
            if latest.is_some() && (old_installed.get(i).cloned().flatten() != installed || old_checked.get(i).copied() != Some(choice)) {
                logs.push(format!("АВТОВЫБОР: {} — установлено {}, актуально {}; чекбокс {}",
                    p.id, installed.as_deref().map(worker::short_version).unwrap_or_else(|| "—".to_string()),
                    latest.unwrap_or_else(|| "?".to_string()), if choice { "включён" } else { "снят (актуально)" }));
            }
        }
        s.self_status = self_state(&s);
        let summaries = programs.iter().map(|p| display_summary(&s, p)).collect::<Vec<_>>();
        (logs, summaries, installed_texts)
    };
    for line in logs { crate::log_line(&line); }
    for (i, text) in installed_texts.iter().enumerate() {
        set_subitem(list, i as i32, 1, &summaries[i]);
        set_subitem(list, i as i32, 6, text);
    }
    unsafe { InvalidateRect(list, std::ptr::null(), 0); }
}

/// Перечитать VERSIONINFO после шага установки. В отличие от смены папки,
/// ручной выбор других строк сохраняется; снимается только галочка успешно
/// установленной программы, если её версия стала актуальной/новее эталона.
fn refresh_installed_after_install(hwnd: HWND) {
    let path = get_text(ctrl(hwnd, ID_EDIT_PATH)).trim().to_string();
    let list = ctrl(hwnd, ID_LIST);
    let (logs, summaries, installed_texts) = {
        let mut s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        s.install_dir = path;
        let old_installed = s.installed.clone();
        let completed = s.installed_this_run.clone();
        let programs = s.manifest.programs.clone();
        let mut logs = Vec::new();
        let mut installed_texts = Vec::with_capacity(programs.len());
        for (i, p) in programs.iter().enumerate() {
            let installed = worker::installed_version_for(std::path::Path::new(&s.install_dir), p);
            if let Some(slot) = s.installed.get_mut(i) { *slot = installed.clone(); }
            let text = installed.as_deref().map(worker::short_version).unwrap_or_else(|| "—".to_string());
            if old_installed.get(i).cloned().flatten() != installed {
                logs.push(format!("УСТАНОВЛЕНА ВЕРСИЯ: {} — в колонке «Установлена» теперь {text}", p.id));
            }
            if completed.iter().any(|id| id.eq_ignore_ascii_case(&p.id)) {
                let latest = effective_version(&s, &p.id);
                let actual = match (&installed, &latest) { (Some(v), Some(l)) => worker::version_cmp(v, l) >= 0, _ => false };
                if actual && s.checked.get(i).copied().unwrap_or(false) {
                    if let Some(slot) = s.checked.get_mut(i) { *slot = false; }
                    logs.push(format!("ПОСЛЕ УСТАНОВКИ: {} — установлено {text}, актуально {}; чекбокс снят", p.id, latest.unwrap_or_else(|| "?".to_string())));
                }
            }
            installed_texts.push(text);
        }
        s.self_status = self_state(&s);
        let summaries = programs.iter().map(|p| display_summary(&s, p)).collect::<Vec<_>>();
        (logs, summaries, installed_texts)
    };
    for line in logs { crate::log_line(&line); }
    for (i, text) in installed_texts.iter().enumerate() {
        set_subitem(list, i as i32, 1, &summaries[i]);
        set_subitem(list, i as i32, 6, text);
    }
    unsafe { InvalidateRect(list, std::ptr::null(), 0); }
}

fn layout(hwnd: HWND) -> Result<(), String> {
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    if unsafe { GetClientRect(hwnd, &mut rc) } == 0 { return Err("GetClientRect".to_string()); }
    let w = rc.right; let h = rc.bottom; let m = px(24);
    let list_top = px(LIST_TOP);
    let list_h = (h - list_top - px(280)).max(px(160));
    let list = ctrl(hwnd, ID_LIST);
    unsafe { MoveWindow(list, m, list_top, w - 2 * m, list_h, 1); }
    // На развёрнутом окне (и на широком мониторе) таблица занимает всю ширину:
    // дополнительное место отдаём колонке «Для чего», где переносятся описания.
    let extra = (w - px(1502)).max(0);
    let widths = [px(340), px(470) + extra, px(150), px(100), px(140), px(58), px(101), px(85)];
    for (i, width) in widths.iter().enumerate() {
        unsafe { SendMessageW(list, LVM_SETCOLUMNWIDTH, i, *width as LPARAM); }
    }
    let folder_y = list_top + list_h + px(14);
    unsafe {
        // Правая группа шапки привязана к правому краю и при смене размера окна.
        MoveWindow(ctrl(hwnd, ID_LANG), w - px(196), px(22), px(166), px(300), 1);
        MoveWindow(ctrl(hwnd, ID_BTN_LOG), w - px(196) - px(46), px(22), px(38), px(32), 1);
        MoveWindow(ctrl(hwnd, ID_BTN_CLEAR), m, px(92), px(184), px(32), 1);
        MoveWindow(ctrl(hwnd, ID_BTN_SELECT_ALL), m + px(192), px(92), px(144), px(32), 1);
        MoveWindow(ctrl(hwnd, ID_BTN_CHECK), m + px(344), px(92), px(368), px(32), 1);
        MoveWindow(ctrl(hwnd, ID_SELF_VERSION), m + px(344) + px(368) + px(16), px(92), px(384), px(32), 1);
        MoveWindow(ctrl(hwnd, ID_PRIORITY), m + px(344) + px(368) + px(16) + px(384) + px(8), px(92), px(158), px(32), 1);
        MoveWindow(ctrl(hwnd, ID_BUNDLE_LABEL), m, px(133), px(156), px(28), 1);
        MoveWindow(ctrl(hwnd, ID_BUNDLE), m + px(160), px(128), px(700).min(w - 2 * m - px(160)), px(300), 1);
        MoveWindow(ctrl(hwnd, ID_PATH_LABEL), m, folder_y + px(4), px(180), px(26), 1);
        MoveWindow(ctrl(hwnd, ID_EDIT_PATH), m + px(184), folder_y, w - m - px(184) - px(214), px(34), 1);
        MoveWindow(ctrl(hwnd, ID_BTN_CHANGE), w - m - px(196), folder_y, px(196), px(34), 1);
        let button_y = folder_y + px(34) + px(18);
        MoveWindow(ctrl(hwnd, ID_BTN_INSTALL), m, button_y, px(280), px(46), 1);
        let retry_x = w - m - px(174);
        MoveWindow(ctrl(hwnd, ID_BTN_RETRY), retry_x, button_y + px(2), px(174), px(38), 1);
        MoveWindow(ctrl(hwnd, ID_BTN_STOP), retry_x, button_y + px(2), px(174), px(38), 1);
        // Белая карточка комментария всегда доходит до правого края формы.
        // При видимых «Стоп»/«Повторить» рисовальщик сам оставляет место под
        // кнопкой только для текста; при скрытых кнопках текст занимает всю
        // ширину (раньше он всегда резервировал 174 logical px впустую).
        let panel_x = m + px(296);
        let panel_y = button_y - px(4);
        let panel_h = px(66);
        MoveWindow(ctrl(hwnd, ID_STATUS), panel_x, panel_y, w - m - panel_x, panel_h, 1);
        MoveWindow(ctrl(hwnd, ID_PROGRESS), m, button_y + px(74), w - 2 * m, px(24), 1);
        MoveWindow(ctrl(hwnd, ID_PROGRESS_FILE_LABEL), m + px(2), button_y + px(100), w - 2 * m - px(4), px(26), 1);
        MoveWindow(ctrl(hwnd, ID_PROGRESS_FILE), m, button_y + px(128), w - 2 * m, px(20), 1);
        MoveWindow(ctrl(hwnd, ID_SOURCE_LINK), m, button_y + px(154), w - 2 * m, px(24), 1);
    }
    Ok(())
}

fn op_text(lang_now: Lang, op: &Op) -> &'static str {
    let tr = lang::t(lang_now);
    match op {
        Op::CheckingDeps => tr.op_check, Op::DownloadingDep => tr.op_download_dep, Op::InstallingDep => tr.op_install_dep,
        Op::DownloadingProgram => tr.op_download_prog, Op::Verifying => tr.op_verify, Op::Extracting => tr.op_extract,
        Op::Copying => tr.op_copy, Op::Done => tr.op_done,
    }
}

fn fmt_mb(lang_now: Lang, v: f64) -> String {
    let s = format!("{v:.1}");
    if matches!(lang_now, Lang::Ru) { s.replace('.', ",") } else { s }
}

fn speed_label(lang_now: Lang) -> &'static str {
    match lang_now { Lang::Ru => "скорость", Lang::En => "speed", Lang::Zh => "速度" }
}

fn fmt_speed(lang_now: Lang, bps: u64) -> String {
    if bps >= 1048576 {
        let unit = match lang_now { Lang::Ru => "МБ/с", _ => "MB/s" };
        format!("{} {unit}", fmt_mb(lang_now, bps as f64 / 1048576.0))
    } else {
        let unit = match lang_now { Lang::Ru => "КБ/с", _ => "KB/s" };
        format!("{} {unit}", fmt_mb(lang_now, bps as f64 / 1024.0))
    }
}

fn file_progress_text(lang_now: Lang, p: &crate::app::ProgressState) -> String {
    if p.item.is_empty() { return String::new(); }
    let label = match lang_now { Lang::Ru => "Текущий файл", Lang::En => "Current file", Lang::Zh => "当前文件" };
    let mut out = format!("{label}: {} · {}%", p.item, p.file_percent());
    if matches!(p.op, Op::DownloadingProgram | Op::DownloadingDep) && p.speed_bps > 0 {
        out.push_str(&format!(" · {} {}", speed_label(lang_now), fmt_speed(lang_now, p.speed_bps)));
    }
    out
}

fn progress_status(lang_now: Lang, s: &AppState) -> String {
    let tr = lang::t(lang_now); let p = &s.progress;
    if s.cancel_requested { return tr.stopping.to_string(); }
    if p.total == 0 {
        return if p.item.is_empty() { tr.op_check.to_string() } else { p.item.clone() };
    }
    let overall = s.overall_percent();
    let mut out = format!("{} {} {} {} · ", tr.step, p.step, tr.of, p.total);
    if !p.item.is_empty() { out.push_str(&p.item); out.push_str(" · "); }
    out.push_str(op_text(lang_now, &p.op));
    if let Some(pc) = p.percent { out.push_str(&format!(" · {pc}%")); }
    if p.bytes_total > 0 {
        let done = p.bytes_done as f64 / 1048576.0;
        let total = p.bytes_total as f64 / 1048576.0;
        out.push_str(&format!(" · {} {} {} {}", fmt_mb(lang_now, done), tr.of, fmt_mb(lang_now, total), tr.mb));
        out.push_str(&format!(" · {} {overall}%", if matches!(lang_now, Lang::Ru) { "итого" } else if matches!(lang_now, Lang::Zh) { "总进度" } else { "overall" }));
    } else {
        out.push_str(&format!(" · {overall}%"));
    }
    if matches!(p.op, Op::DownloadingProgram | Op::DownloadingDep) && p.speed_bps > 0 {
        out.push_str(&format!(" · {} {}", speed_label(lang_now), fmt_speed(lang_now, p.speed_bps)));
    }
    out
}

fn status_text(s: &AppState, selected: usize) -> String {
    let tr = lang::t(s.lang);
    if s.bundle_profile == crate::model::BUNDLE_NONE { return tr.bundle_hint.to_string(); }
    if s.installing { return progress_status(s.lang, s); }
    if s.catalog_loading && s.live.is_empty() {
        let total = s.catalog_total;
        if total > 0 {
            let done = s.catalog_done.min(total);
            return tr.catalog_progress.replacen("{}", &done.to_string(), 1).replacen("{}", &total.to_string(), 1);
        }
        return tr.checking.to_string();
    }
    if let Some(e) = &s.catalog_error { return format!("{} ({e})", tr.catalog_error); }
    match &s.outcome {
        Outcome::Success { installed, skipped } => {
            let mut out = tr.success.replacen("{}", &installed.to_string(), 1).replacen("{}", &skipped.to_string(), 1);
            if s.self_in_place_updated { out.push_str(lang::self_updated_suffix(s.lang)); }
            out
        }
        Outcome::Cancelled => tr.cancelled.to_string(),
        Outcome::Error(e) => tr.failed.replacen("{}", e, 1),
        Outcome::None => {
            if s.resumed_after_self_update && selected == 0 { tr.resumed_ready.to_string() }
            else if selected == 0 { tr.all_current.to_string() }
            else { tr.ready.replacen("{}", &selected.to_string(), 1) }
        }
    }
}

use std::cell::Cell;
thread_local! {
    static MAIN_HWND: Cell<isize> = const { Cell::new(0) };
    static LAST_ACTION_RESERVED: Cell<bool> = const { Cell::new(false) };
}

fn refresh_ui(hwnd: HWND, update_texts: bool) {
    MAIN_HWND.with(|m| m.set(hwnd as isize));
    let (installing, ready, catalog_loading, lang_now, overall, programs, live, show_retry, cancel_requested, bundle_profile) = {
        let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        (s.installing, s.catalog_error.is_none() && !s.catalog_loading, s.catalog_loading, s.lang, s.overall_percent(), s.manifest.programs.clone(), s.live.clone(), s.catalog_error.is_some() && !s.catalog_loading, s.cancel_requested, s.bundle_profile.clone())
    };
    let tr = lang::t(lang_now);
    let priority_text = {
        let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        lang::priority_label(s.lang, s.priority_checked, matches!(s.source_priority, SourcePriority::SiteFirst))
    };
    set_text(ctrl(hwnd, ID_PRIORITY), priority_text);
    let has_bundle = bundle_profile != crate::model::BUNDLE_NONE;
    let selected = checked_rows(hwnd).len();
    let btn = ctrl(hwnd, ID_BTN_INSTALL);
    set_text(btn, &if installing { tr.installing.to_string() } else { tr.install.replacen("{}", &selected.to_string(), 1) });
    unsafe {
        // Пока каталог выбранного комплекта не готов, таблица, чекбоксы и
        // папка полностью заблокированы: случайный клик не изменит отметки.
        let _ = &programs;
        let content_ready = (ready && has_bundle && !installing) as i32;
        EnableWindow(ctrl(hwnd, ID_LIST), content_ready);
        EnableWindow(ctrl(hwnd, ID_EDIT_PATH), content_ready);
        EnableWindow(ctrl(hwnd, ID_BTN_CHANGE), content_ready);
        EnableWindow(ctrl(hwnd, ID_BUNDLE), (!installing && !catalog_loading) as i32);
        let catalog_commands = (!installing && !catalog_loading && has_bundle) as i32;
        EnableWindow(ctrl(hwnd, ID_BTN_CLEAR), catalog_commands);
        EnableWindow(ctrl(hwnd, ID_BTN_SELECT_ALL), catalog_commands);
        EnableWindow(ctrl(hwnd, ID_BTN_CHECK), catalog_commands);
        let retry = ctrl(hwnd, ID_BTN_RETRY);
        set_text(retry, tr.retry);
        ShowWindow(retry, if show_retry { SW_SHOW } else { SW_HIDE });
        EnableWindow(retry, show_retry as i32);
        let stop = ctrl(hwnd, ID_BTN_STOP);
        set_text(stop, tr.stop);
        ShowWindow(stop, if installing { SW_SHOW } else { SW_HIDE });
        EnableWindow(stop, (installing && !cancel_requested) as i32);
        EnableWindow(btn, (ready && has_bundle && !installing && selected > 0) as i32);
        SendMessageW(ctrl(hwnd, ID_PROGRESS), PBM_SETPOS, (overall * 10) as usize, 0);
        let (show_file_bar, file_pos, file_label) = {
            let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
            let p = &s.progress;
            let show = s.installing && p.total > 1 && p.bytes_total > 0;
            (show, p.file_percent() * 10, if show { file_progress_text(lang_now, p) } else { String::new() })
        };
        let file_bar = ctrl(hwnd, ID_PROGRESS_FILE);
        ShowWindow(file_bar, if show_file_bar { SW_SHOW } else { SW_HIDE });
        ShowWindow(ctrl(hwnd, ID_PROGRESS_FILE_LABEL), if show_file_bar { SW_SHOW } else { SW_HIDE });
        SendMessageW(file_bar, PBM_SETPOS, file_pos as usize, 0);
        set_text(ctrl(hwnd, ID_PROGRESS_FILE_LABEL), &file_label);
        InvalidateRect(file_bar, std::ptr::null(), 1);
        InvalidateRect(btn, std::ptr::null(), 1);
        InvalidateRect(ctrl(hwnd, ID_LIST), std::ptr::null(), 0);
        InvalidateRect(ctrl(hwnd, ID_STATUS), std::ptr::null(), 1);
    }
    let reserve_action_button = installing || show_retry;
    let action_area_changed = LAST_ACTION_RESERVED.with(|cell| cell.replace(reserve_action_button) != reserve_action_button);
    if action_area_changed { unsafe { InvalidateRect(ctrl(hwnd, ID_STATUS), std::ptr::null(), 1); } }
    let (status, source_text) = {
        let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        let _ = &live;
        let txt = if s.bundle_profile == crate::model::BUNDLE_NONE { status_text(&s, selected) }
            else if installing || !live.is_empty() || s.catalog_loading || s.catalog_error.is_some() { status_text(&s, selected) }
            else { tr.checking.to_string() };
        let source = if s.progress.url.is_empty() { String::new() } else { lang::download_source(s.lang, &s.progress.source, &s.progress.url) };
        (txt, source)
    };
    set_text(ctrl(hwnd, ID_STATUS), &status);
    set_text(ctrl(hwnd, ID_SOURCE_LINK), &source_text);
    if update_texts {
        let _ = programs;
        unsafe { let _ = SetWindowTextW(hwnd, wide(&lang::window_title(lang_now, &bundle_profile)).as_ptr()); set_text(ctrl(hwnd, ID_TITLE), lang::bundle_title(lang_now, &bundle_profile)); }
        refresh_column_headers(hwnd, lang_now);
    }
}

fn refresh_column_headers(hwnd: HWND, lang_now: Lang) {
    let tr = lang::t(lang_now);
    let names = [tr.col_program, tr.col_purpose, tr.col_stack, tr.col_version, tr.col_github, tr.col_check, tr.col_installed, tr.col_maturity];
    let list = ctrl(hwnd, ID_LIST);
    for (i, name) in names.iter().enumerate() {
        let mut w = wide(name);
        let mut col = LVCOLUMNW { mask: LVCF_TEXT, pszText: w.as_mut_ptr(), cchTextMax: 0, iSubItem: i as i32, ..Default::default() };
        unsafe { SendMessageW(list, LVM_SETCOLUMNW, i, &mut col as *mut _ as LPARAM); }
    }
}

/// Что показывают колонки Store и GitHub и нужно ли вместо версии GitHub рисовать тревожный знак.
fn catalog_row_versions(s: &AppState, p: &crate::model::ProgramCard) -> (String, String, bool) {
    let store = s.live.get(&p.id).map(|l| l.version.clone());
    let github = s.github.get(&p.id).and_then(|g| g.offer()).map(|o| o.version.clone());
    let mismatch = s.catalog_mismatch(p);
    (store.unwrap_or_else(|| p.snapshot.version.clone()), github.unwrap_or_else(|| "—".to_string()), mismatch)
}

fn refresh_language_texts(hwnd: HWND, lang_now: Lang) {
    let tr = lang::t(lang_now);
    set_text(ctrl(hwnd, ID_SUBTITLE), tr.subtitle);
    set_text(ctrl(hwnd, ID_BUNDLE_LABEL), tr.bundle_label);
    {
        let profile = crate::shared().lock().unwrap_or_else(|e| e.into_inner()).bundle_profile.clone();
        fill_bundle_combo(hwnd, lang_now, &profile);
    }
    set_text(ctrl(hwnd, ID_PATH_LABEL), tr.folder);
    set_text(ctrl(hwnd, ID_BTN_CHANGE), tr.change);
    set_text(ctrl(hwnd, ID_BTN_CLEAR), tr.deselect_all);
    set_text(ctrl(hwnd, ID_BTN_SELECT_ALL), tr.select_all);
    set_text(ctrl(hwnd, ID_BTN_CHECK), tr.check_updates);
    set_text(ctrl(hwnd, ID_SELF_VERSION), &lang::self_version_label(lang_now));
    set_text(ctrl(hwnd, ID_BTN_LOG), tr.log_button);
    let (programs, summaries, versions, github_versions, check_marks, installed_versions) = {
        let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        let catalog = s.manifest.programs.iter().map(|p| catalog_row_versions(&s, p)).collect::<Vec<_>>();
        (s.manifest.programs.clone(),
         s.manifest.programs.iter().map(|p| display_summary(&s, p)).collect::<Vec<_>>(),
         catalog.iter().map(|v| v.0.clone()).collect::<Vec<_>>(),
         catalog.iter().map(|v| v.1.clone()).collect::<Vec<_>>(),
         catalog.iter().map(|v| if v.2 { "?".to_string() } else { String::new() }).collect::<Vec<_>>(),
         s.installed.iter().map(|v| v.as_deref().map(worker::short_version).unwrap_or_else(|| "—".to_string())).collect::<Vec<_>>())
    };
    let list = ctrl(hwnd, ID_LIST);
    for (i, p) in programs.iter().enumerate() {
        set_subitem(list, i as i32, 0, &p.display_name());
        set_subitem(list, i as i32, 1, &summaries[i]);
        set_subitem(list, i as i32, 2, &p.stack);
        set_subitem(list, i as i32, 3, &versions[i]);
        set_subitem(list, i as i32, 4, &github_versions[i]);
        set_subitem(list, i as i32, 5, &check_marks[i]);
        set_subitem(list, i as i32, 6, &installed_versions[i]);
        set_subitem(list, i as i32, 7, &lang::maturity(lang_now, &p.maturity));
    }
    update_maturity_tooltips(hwnd, lang_now);
    refresh_ui(hwnd, true);
}

fn apply_live_catalog(hwnd: HWND) {
    let (lang_now, attention) = {
        let mut s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        s.prioritize_catalog_mismatches();
        let attention: Vec<String> = s.manifest.programs.iter()
            .filter(|p| s.catalog_mismatch(p))
            .map(|p| p.id.clone())
            .collect();
        (s.lang, attention)
    };
    if !attention.is_empty() {
        crate::log_line(&format!("КАТАЛОГ: в начале списка расхождения Store/GitHub: {}", attention.join(", ")));
    }
    // После перестановки переписываем строки целиком: имя, стек, версии, знак
    // сверки, установленная версия и готовность уже принадлежат своим программам.
    refresh_language_texts(hwnd, lang_now);
    apply_smart_defaults(hwnd);
    refresh_ui(hwnd, false);
}

/// Стандартные системные Tooltip'ы для мини-шкал готовности. Каждая шкала —
/// отдельная зона наведения с полным локализованным текстом зрелости.
fn update_maturity_tooltips(hwnd: HWND, lang_now: Lang) {
    let list = ctrl(hwnd, ID_LIST);
    let tooltip = unsafe {
        match TOOLTIPS.get() {
            Some(&h) => h as HWND,
            None => {
                let h = CreateWindowExW(WS_EX_TOPMOST, TOOLTIPS_CLASSW, std::ptr::null(), WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
                                        0, 0, 0, 0, hwnd, std::ptr::null_mut(), GetModuleHandleW(std::ptr::null()), std::ptr::null_mut());
                if h.is_null() { return; }
                let _ = TOOLTIPS.set(h as isize);
                h
            }
        }
    };
    let (programs, deps_count) = {
        let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        (s.manifest.programs.clone(), s.manifest.dependencies.len())
    };
    unsafe {
        SendMessageW(tooltip, TTM_SETMAXTIPWIDTH, 0, 420);
        SendMessageW(tooltip, TTM_SETDELAYTIME, TTDT_INITIAL as usize, 400);
    }
    let mut widths: [i32; 8] = [0; 8];
    for i in 0..8 { widths[i] = unsafe { SendMessageW(list, LVM_GETCOLUMNWIDTH, i, 0) } as i32; }
    let maturity_x: i32 = widths[..7].iter().sum();
    let texts_lock = TOOLTIP_TEXTS.get_or_init(|| std::sync::Mutex::new(Vec::new()));
    let mut texts = texts_lock.lock().unwrap_or_else(|e| e.into_inner());
    for row in 0..(programs.len() + deps_count) {
        // Сначала убираем старое описание (при смене языка), затем добавляем новое.
        let mut remove = TTTOOLINFOW { cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32, hwnd: list, uId: row + 1, ..Default::default() };
        unsafe { SendMessageW(tooltip, TTM_DELTOOLW, 0, &mut remove as *mut TTTOOLINFOW as LPARAM); }
    }
    // Текст Tooltip должен жить, пока существует инструмент: держим буферы
    // в общем хранилище, иначе после RETURN указатели станут висячими.
    texts.clear();
    for row in 0..programs.len() {
        let p = &programs[row];
        let mut rr: RECT = unsafe { std::mem::zeroed() };
        rr.left = 0;
        unsafe { SendMessageW(list, LVM_GETITEMRECT, row, &mut rr as *mut RECT as LPARAM); }
        if rr.bottom <= rr.top { continue; }
        texts.push(wide(&lang::maturity(lang_now, &p.maturity)));
        let text_ptr = texts.last_mut().map(|v| v.as_mut_ptr()).unwrap_or(std::ptr::null_mut());
        let bar_left = maturity_x + px(8);
        let bar_top = rr.top + px(12);
        let rect = RECT { left: bar_left - px(3), top: bar_top - px(3), right: bar_left + px(60) + px(3), bottom: bar_top + px(9) + px(3) };
        let mut ti = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_SUBCLASS,
            hwnd: list,
            uId: row + 1,
            rect,
            hinst: unsafe { GetModuleHandleW(std::ptr::null()) },
            lpszText: text_ptr,
            lParam: 0,
            lpReserved: std::ptr::null_mut(),
        };
        unsafe { SendMessageW(tooltip, TTM_ADDTOOLW, 0, &mut ti as *mut TTTOOLINFOW as LPARAM); }
    }
    let log_button = ctrl(hwnd, ID_BTN_LOG);
    if !log_button.is_null() {
        texts.push(wide(lang::t(lang_now).log_button));
        let text_ptr = texts.last_mut().map(|v| v.as_mut_ptr()).unwrap_or(std::ptr::null_mut());
        let mut rr: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(log_button, &mut rr) };
        let mut ti = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_SUBCLASS,
            hwnd: log_button,
            uId: 1,
            rect: rr,
            hinst: unsafe { GetModuleHandleW(std::ptr::null()) },
            lpszText: text_ptr,
            lParam: 0,
            lpReserved: std::ptr::null_mut(),
        };
        unsafe {
            SendMessageW(tooltip, TTM_DELTOOLW, 0, &mut ti as *mut TTTOOLINFOW as LPARAM);
            SendMessageW(tooltip, TTM_ADDTOOLW, 0, &mut ti as *mut TTTOOLINFOW as LPARAM);
        }
    }
}

fn on_language_change(hwnd: HWND) {
    let combo = ctrl(hwnd, ID_LANG);
    let sel = unsafe { SendMessageW(combo, 0x0147, 0, 0) } as i32; // CB_GETCURSEL
    let new_lang = match sel { 1 => Lang::En, 2 => Lang::Zh, _ => Lang::Ru };
    { let mut s = crate::shared().lock().unwrap_or_else(|e| e.into_inner()); s.lang = new_lang; }
    crate::log_line(&format!("ПОЛЬЗОВАТЕЛЬ: выбран язык интерфейса {new_lang:?}"));
    refresh_language_texts(hwnd, new_lang);
}

/// Пользователь выбрал другой набор в списке над программами. Пока идёт
/// установка или загрузка каталога, переключение не выполняется. Иначе
/// запоминаем папку прежнего набора, берём сохранённую папку нового,
/// пересобираем строки и заново загружаем для него каталог и GitHub.
fn on_bundle_change(hwnd: HWND) {
    let combo = ctrl(hwnd, ID_BUNDLE);
    let sel = unsafe { SendMessageW(combo, 0x0147, 0, 0) } as i32; // CB_GETCURSEL
    let profile = if sel <= 0 { crate::model::BUNDLE_NONE } else {
        let Some(p) = crate::model::BUNDLE_PROFILES.get((sel - 1) as usize).copied() else { return; };
        p
    };
    let (current, lang_now, blocked) = {
        let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        (s.bundle_profile.clone(), s.lang, s.installing || s.catalog_loading || s.bundle_profile == profile)
    };
    if blocked {
        fill_bundle_combo(hwnd, lang_now, &current);
        return;
    }
    let typed = get_text(ctrl(hwnd, ID_EDIT_PATH)).trim().to_string();
    let switched = {
        let mut s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        if current != crate::model::BUNDLE_NONE && !typed.is_empty() {
            s.bundle_dirs.insert(current.clone(), typed.clone());
            s.install_dir = typed;
        }
        let old_dir = s.install_dir.clone();
        s.switch_bundle(profile).map(|new_dir| (old_dir, new_dir, profile.to_string()))
    };
    let Some((old_dir, new_dir, active)) = switched else {
        fill_bundle_combo(hwnd, lang_now, &current);
        return;
    };
    if active == crate::model::BUNDLE_NONE {
        crate::log_line(&format!("ПОЛЬЗОВАТЕЛЬ: выбор комплекта сброшен — показано «{}»; папка прежнего набора \"{old_dir}\" сохранена, каталог не загружается до выбора", lang::t(lang_now).bundle_placeholder));
    } else if old_dir.is_empty() {
        crate::log_line(&format!("ПОЛЬЗОВАТЕЛЬ: выбран набор {active}; папка установки по умолчанию \"{new_dir}\""));
    } else {
        crate::log_line(&format!("ПОЛЬЗОВАТЕЛЬ: выбран набор {active}; папка прежнего набора \"{old_dir}\" сохранена, папка нового \"{new_dir}\""));
    }
    set_text(ctrl(hwnd, ID_EDIT_PATH), &new_dir);
    fill_program_rows(hwnd, lang_now);
    refresh_language_texts(hwnd, lang_now);
    refresh_ui(hwnd, true);
    if active != crate::model::BUNDLE_NONE {
        worker::start_catalog(hwnd as isize);
    }
}

fn reload_catalog(hwnd: HWND, action: &str) {
    crate::log_line(&format!("ПОЛЬЗОВАТЕЛЬ: {action} — повторный запрос живого каталога Sia Store и GitHub"));
    {
        let mut s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        s.catalog_loading = true;
        s.catalog_error = None;
        s.live.clear();
        s.github.clear();
        s.self_status = None;
        s.outcome = Outcome::None;
    }
    refresh_ui(hwnd, false);
    worker::start_priority_probe(hwnd as isize);
    worker::start_catalog(hwnd as isize);
}

fn retry_catalog(hwnd: HWND) {
    reload_catalog(hwnd, "нажата кнопка «Повторить»");
}

fn check_updates(hwnd: HWND) {
    let (installing, loading) = {
        let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        (s.installing, s.catalog_loading)
    };
    if installing || loading {
        crate::log_line("ПОЛЬЗОВАТЕЛЬ: «Проверить обновление программы» — команда пропущена, идёт установка или проверка каталога");
        return;
    }
    reload_catalog(hwnd, "нажата кнопка «Проверить обновление программы»");
}

fn check_all_programs(hwnd: HWND, choice: bool) {
    let (installing, loading) = {
        let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        (s.installing, s.catalog_loading)
    };
    if installing || loading {
        return;
    }
    let (total, marked) = {
        let mut s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        for checked in s.checked.iter_mut() { *checked = choice; }
        (s.checked.len(), s.checked.iter().filter(|v| **v).count())
    };
    crate::log_line(&format!(
        "ПОЛЬЗОВАТЕЛЬ: {} — отмечено программ: {marked} из {total}",
        if choice { "нажата кнопка «Выделить все»" } else { "нажата кнопка «Снять выделение»" }
    ));
    unsafe { InvalidateRect(ctrl(hwnd, ID_LIST), std::ptr::null(), 0); }
    refresh_ui(hwnd, false);
}

fn browse_folder(hwnd: HWND) -> Option<String> {
    let lang_now = { let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner()); s.lang };
    let title = wide(lang::t(lang_now).browse_title);
    let mut display = vec![0u16; 260];
    let mut bi: BROWSEINFOW = unsafe { std::mem::zeroed() };
    bi.hwndOwner = hwnd; bi.pszDisplayName = display.as_mut_ptr(); bi.lpszTitle = title.as_ptr(); bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_EDITBOX;
    let pidl = unsafe { SHBrowseForFolderW(&bi) };
    if pidl.is_null() { return None; }
    let mut buf = vec![0u16; 32768];
    let ok = unsafe { SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) };
    unsafe { CoTaskMemFree(pidl as *mut c_void); }
    if ok == 0 { return None; }
    let end = buf.iter().position(|x| *x == 0).unwrap_or(0);
    Some(String::from_utf16_lossy(&buf[..end]))
}

fn draw_owner_button(d: *mut DRAWITEMSTRUCT) {
    let d = unsafe { &*d };
    if d.CtlID != ID_BTN_INSTALL as u32 { return; }
    let enabled = (d.itemState & 0x4) == 0; // ODS_DISABLED
    let selected = (d.itemState & 0x10) != 0; // ODS_SELECTED
    let color = if !enabled { rgb(210, 200, 190) } else if selected { accent_hover() } else { accent() };
    unsafe {
        let br = CreateSolidBrush(color);
        FillRect(d.hDC, &d.rcItem, br);
        DeleteObject(br as HGDIOBJ);
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(d.hwndItem, buf.as_mut_ptr(), buf.len() as i32);
        let old = SelectObject(d.hDC, gdi().bold as HGDIOBJ);
        SetBkMode(d.hDC, 1); // TRANSPARENT
        SetTextColor(d.hDC, if enabled { rgb(255,255,255) } else { rgb(91,73,57) });
        let mut rc = d.rcItem;
        DrawTextW(d.hDC, buf.as_ptr(), len, &mut rc, 0x1 | 0x4 | 0x20); // CENTER | VCENTER | SINGLELINE
        SelectObject(d.hDC, old);
    }
}

/// Белая карточка статуса рисуется одним owner-draw контролом вместе с
/// текстом: подложка всегда доходит до правого края формы, а текст при
/// скрытых «Стоп»/«Повторить» занимает всю ширину карточки.
fn draw_status_panel(d: *mut DRAWITEMSTRUCT) {
    let d = unsafe { &*d };
    unsafe {
        let brush = CreateSolidBrush(rgb(255, 255, 255));
        let pen = CreatePen(PS_INSIDEFRAME, px(1).max(1), rgb(240, 223, 196));
        let old_brush = SelectObject(d.hDC, brush as HGDIOBJ);
        let old_pen = SelectObject(d.hDC, pen as HGDIOBJ);
        RoundRect(d.hDC, d.rcItem.left, d.rcItem.top, d.rcItem.right, d.rcItem.bottom, px(10), px(10));
        SelectObject(d.hDC, old_pen);
        SelectObject(d.hDC, old_brush);
        DeleteObject(pen as HGDIOBJ);
        DeleteObject(brush as HGDIOBJ);

        let parent = GetParent(d.hwndItem);
        let reserved = if IsWindowVisible(ctrl(parent, ID_BTN_STOP)) != 0 || IsWindowVisible(ctrl(parent, ID_BTN_RETRY)) != 0 {
            px(174) + px(12)
        } else { 0 };
        let mut text_rc = RECT {
            left: d.rcItem.left + px(14),
            top: d.rcItem.top + px(6),
            right: d.rcItem.right - px(14) - reserved,
            bottom: d.rcItem.bottom - px(4),
        };
        if text_rc.right > text_rc.left {
            let mut buffer = [0u16; 8192];
            let len = GetWindowTextW(d.hwndItem, buffer.as_mut_ptr(), buffer.len() as i32);
            if len > 0 {
                let old_font = SelectObject(d.hDC, gdi().body as HGDIOBJ);
                SetBkMode(d.hDC, 1); // TRANSPARENT
                SetTextColor(d.hDC, text_dark());
                DrawTextW(d.hDC, buffer.as_ptr(), len, &mut text_rc, 0x10 | 0x800); // WORDBREAK | NOPREFIX
                SelectObject(d.hDC, old_font);
            }
        }
    }
}

/// Иконка верхней панели «Журнал установщика»: белый лист с фирменной
/// оранжевой рамкой и строками. Отдельного файла иконы не требуется.
fn draw_log_button(d: *mut DRAWITEMSTRUCT) {
    let d = unsafe { &*d };
    let selected = (d.itemState & 0x10) != 0; // ODS_SELECTED
    unsafe {
        let background = CreateSolidBrush(if selected { rgb(255, 240, 230) } else { rgb(255, 255, 255) });
        let border = CreatePen(PS_INSIDEFRAME, px(1).max(1), accent());
        let old_brush = SelectObject(d.hDC, background as HGDIOBJ);
        let old_pen = SelectObject(d.hDC, border as HGDIOBJ);
        RoundRect(d.hDC, d.rcItem.left, d.rcItem.top, d.rcItem.right, d.rcItem.bottom, px(8), px(8));
        SelectObject(d.hDC, old_pen);
        SelectObject(d.hDC, old_brush);
        DeleteObject(border as HGDIOBJ);
        DeleteObject(background as HGDIOBJ);

        let cx = (d.rcItem.left + d.rcItem.right) / 2;
        let cy = (d.rcItem.top + d.rcItem.bottom) / 2;
        let width = px(17); let height = px(21);
        let left = cx - width / 2; let top = cy - height / 2;
        let ink = CreatePen(PS_SOLID, px(2).max(1), accent());
        let old_pen = SelectObject(d.hDC, ink as HGDIOBJ);
        let old_brush = SelectObject(d.hDC, GetStockObject(NULL_BRUSH));
        RoundRect(d.hDC, left, top, left + width, top + height, px(3), px(3));
        for row in 0..3 {
            let y = top + px(5 + row * 4);
            MoveToEx(d.hDC, left + px(4), y, std::ptr::null_mut());
            LineTo(d.hDC, left + width - px(4), y);
        }
        SelectObject(d.hDC, old_brush);
        SelectObject(d.hDC, old_pen);
        DeleteObject(ink as HGDIOBJ);
    }
}

fn maturity_percent(maturity: &str) -> (u32, COLORREF) {
    match maturity.trim() {
        "Полностью реализована" => (100, rgb(30, 142, 62)),
        "Базовый функционал готов" => (65, rgb(232, 93, 0)),
        "В активной разработке" => (30, rgb(217, 130, 43)),
        _ => (0, rgb(160, 150, 140)),
    }
}

fn draw_maturity_bar(hdc: HDC, left: i32, top: i32, maturity: &str) {
    unsafe {
        let (percent, color) = maturity_percent(maturity);
        let width = px(60);
        let height = px(9);
        let track = CreateSolidBrush(rgb(240, 223, 196));
        let full = RECT { left, top, right: left + width, bottom: top + height };
        FillRect(hdc, &full, track);
        DeleteObject(track as HGDIOBJ);
        if percent > 0 {
            let fill_width = ((width as f64) * percent as f64 / 100.0).round() as i32;
            let fill = CreateSolidBrush(color);
            let done = RECT { left, top, right: left + fill_width.max(1), bottom: top + height };
            FillRect(hdc, &done, fill);
            DeleteObject(fill as HGDIOBJ);
        }
    }
}

/// Строка «Системные компоненты»: три компактные строки runtime в общей таблице.
/// Галочки у них нет — компоненты ставятся автоматически по зависимостям программ.
fn draw_dependencies_row(hwnd: HWND, cd: *const NMLVCUSTOMDRAW, rr: RECT) -> LRESULT {
    unsafe {
        let list = ctrl(hwnd, ID_LIST);
        let hdc = (*cd).nmcd.hdc;
        let g = gdi();
        let tint = CreateSolidBrush(rgb(255, 248, 238));
        FillRect(hdc, &rr, tint);
        DeleteObject(tint as HGDIOBJ);
        let (lang_now, deps) = {
            let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
            let rows = s.manifest.dependencies.values().map(|d| {
                (lang::dependency_name(s.lang, d), lang::dependency_stack(s.lang, d), d.version.clone(), worker::dep_installed(d))
            }).collect::<Vec<_>>();
            (s.lang, rows)
        };
        let mut widths: [i32; 8] = [0; 8];
        for i in 0..8 { widths[i] = SendMessageW(list, LVM_GETCOLUMNWIDTH, i, 0) as i32; }
        let old_font = SelectObject(hdc, g.small as HGDIOBJ);
        SetBkMode(hdc, 1);
        SetTextColor(hdc, text_dark());
        let top = rr.top + px(2);
        let step = px(18);
        // Название блока — в первой колонке, обычной жирной строкой с переносом.
        let old_bold = SelectObject(hdc, g.bold as HGDIOBJ);
        let mut label = wide(lang::dependencies_label(lang_now));
        let mut label_rc = RECT { left: rr.left + px(8), top: top + px(2), right: rr.left + widths[0] - px(6), bottom: rr.bottom - px(2) };
        DrawTextW(hdc, label.as_mut_ptr(), -1, &mut label_rc, 0x10 | 0x2000 | 0x800);
        SelectObject(hdc, g.small as HGDIOBJ);
        let mut x = rr.left + widths[0];
        for (col, width) in widths.iter().enumerate().skip(1) {
            for (k, (name, stack, version, installed)) in deps.iter().enumerate() {
                let y = top + k as i32 * step;
                let text = match col {
                    1 => name.as_str(),
                    2 => stack,
                    3 => version.as_str(),
                    4 | 5 | 6 => "—",
                    _ => lang::dependency_status(lang_now, *installed),
                };
                let (left_pad, right_pad) = if col == 7 { (px(4), px(2)) } else { (px(8), px(6)) };
                let mut rc = RECT { left: x + left_pad, top: y, right: x + *width - right_pad, bottom: rr.bottom - px(2) };
                if rc.right > rc.left {
                    let mut wt = wide(text);
                    let old = if col == 7 {
                        SetTextColor(hdc, if *installed { rgb(30, 142, 62) } else { rgb(190, 54, 43) });
                        SelectObject(hdc, g.tiny as HGDIOBJ)
                    } else { old_font };
                    DrawTextW(hdc, wt.as_mut_ptr(), -1, &mut rc, 0x20 | 0x800);
                    if col == 7 { SelectObject(hdc, old); SetTextColor(hdc, text_dark()); }
                }
            }
            x += *width;
        }
        SelectObject(hdc, old_bold);
        SelectObject(hdc, old_font);
        let line = CreateSolidBrush(rgb(240, 223, 196));
        let sep = RECT { left: rr.left, top: rr.bottom - px(1).max(1), right: rr.right, bottom: rr.bottom };
        FillRect(hdc, &sep, line);
        DeleteObject(line as HGDIOBJ);
        CDRF_SKIPDEFAULT as LRESULT
    }
}

/// Полная отрисовка строки ListView: всё содержимое прижато к верхнему краю,
/// чекбокс крупный и рисуется своим состоянием, снизу — тонкий разделитель #E5DDD3.
fn draw_list_row(hwnd: HWND, cd: *const NMLVCUSTOMDRAW) -> LRESULT {
    unsafe {
        let stage = (*cd).nmcd.dwDrawStage;
        if stage == CDDS_PREPAINT { return CDRF_NOTIFYITEMDRAW as LRESULT; }
        if stage & CDDS_ITEMPREPAINT == 0 || stage & CDDS_SUBITEM != 0 { return CDRF_DODEFAULT as LRESULT; }
        let row = (*cd).nmcd.dwItemSpec as i32;
        let list = ctrl(hwnd, ID_LIST);
        let mut rr: RECT = std::mem::zeroed();
        rr.left = 0;
        SendMessageW(list, LVM_GETITEMRECT, row as usize, &mut rr as *mut RECT as LPARAM);
        if rr.right <= rr.left || rr.bottom <= rr.top { return CDRF_DODEFAULT as LRESULT; }
        let program_count = { crate::shared().lock().unwrap_or_else(|e| e.into_inner()).manifest.programs.len() };
        if row as usize >= program_count { return draw_dependencies_row(hwnd, cd, rr); }
        let (p_name, p_summary, p_stack, p_version, p_github, p_github_mismatch, p_installed, p_maturity, checked) = {
            let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
            let Some(p) = s.manifest.programs.get(row as usize) else { return CDRF_DODEFAULT as LRESULT; };
            let (ver, gh, mismatch) = catalog_row_versions(&s, p);
            let installed = s.installed.get(row as usize).cloned().flatten().map(|v| worker::short_version(&v)).unwrap_or_else(|| "—".to_string());
            (p.display_name(), display_summary(&s, p), p.stack.replace(" · WebView2", "\nWebView2").replace(" · WebView", "\nWebView"), ver, gh, mismatch, installed, p.maturity.clone(), s.checked.get(row as usize).copied().unwrap_or(false))
        };
        let hdc = (*cd).nmcd.hdc;
        let g = gdi();
        FillRect(hdc, &rr, g.white as HBRUSH);
        let mut widths: [i32; 8] = [0; 8];
        for i in 0..8 { widths[i] = SendMessageW(list, LVM_GETCOLUMNWIDTH, i, 0) as i32; }
        let top = rr.top + px(5);
        let old_font = SelectObject(hdc, g.body as HGDIOBJ);
        SetBkMode(hdc, 1);
        SetTextColor(hdc, text_dark());
        let mut x = rr.left;
        for (col, width) in widths.iter().enumerate() {
            if *width <= 0 { x += *width; continue; }
            if col == 7 {
                // Компактная цветная мини-шкала готовности вместо текста.
                draw_maturity_bar(hdc, x + px(8), top + px(7), &p_maturity);
                x += *width;
                continue;
            }
            if col == 5 && p_github_mismatch {
                // Store и GitHub разошлись: в отдельной колонке «Сверка» — красный квадрат с жёлтым вопросом.
                let side = px(32).min(*width - px(8)).min(rr.bottom - rr.top - px(8)).max(0);
                let cx = x + *width / 2;
                let cy = (rr.top + rr.bottom) / 2;
                let badge = RECT { left: cx - side / 2, top: cy - side / 2, right: cx - side / 2 + side, bottom: cy - side / 2 + side };
                if badge.right > badge.left && badge.bottom > badge.top {
                    let warn = CreateSolidBrush(rgb(190, 54, 43));
                    FillRect(hdc, &badge, warn);
                    DeleteObject(warn as HGDIOBJ);
                    let old_badge_font = SelectObject(hdc, g.title as HGDIOBJ);
                    SetTextColor(hdc, rgb(255, 230, 96));
                    let mut question = wide("?");
                    let mut rc = RECT { left: badge.left, top: badge.top, right: badge.right, bottom: badge.bottom };
                    DrawTextW(hdc, question.as_mut_ptr(), -1, &mut rc, 0x1 | 0x4 | 0x20 | 0x800);
                    SetTextColor(hdc, text_dark());
                    SelectObject(hdc, old_badge_font);
                }
                x += *width;
                continue;
            }
            let (text, left, wrap) = match col {
                0 => (p_name.as_str(), x + px(8) + g.check_size + px(8), false),
                1 => (p_summary.as_str(), x + px(8), true),
                2 => (p_stack.as_str(), x + px(8), true),
                3 => (p_version.as_str(), x + px(8), false),
                4 => (p_github.as_str(), x + px(8), false),
                5 => ("", x + px(8), false),
                6 => (p_installed.as_str(), x + px(8), false),
                _ => (p_installed.as_str(), x + px(8), false),
            };
            let mut rc = RECT { left, top, right: x + *width - px(6), bottom: rr.bottom - px(4) };
            if rc.right > rc.left {
                let mut wt = wide(text);
                let flags = if wrap { 0x10 | 0x2000 | 0x800 } else { 0x20 | 0x800 };
                DrawTextW(hdc, wt.as_mut_ptr(), -1, &mut rc, flags);
            }
            if col == 0 {
                ImageList_Draw(g.checks, if checked { 1 } else { 0 }, hdc, x + px(8), top, ILD_TRANSPARENT);
            }
            x += *width;
        }
        SelectObject(hdc, old_font);
        let line = CreateSolidBrush(rgb(240, 223, 196));
        let sep = RECT { left: rr.left, top: rr.bottom - px(1).max(1), right: rr.right, bottom: rr.bottom };
        FillRect(hdc, &sep, line);
        DeleteObject(line as HGDIOBJ);
        CDRF_SKIPDEFAULT as LRESULT
    }
}

fn request_cancel(hwnd: HWND) {
    let changed = {
        let mut s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        if s.installing && !s.cancel_requested { s.cancel_requested = true; true } else { false }
    };
    if changed {
        crate::log_line("ПОЛЬЗОВАТЕЛЬ: нажата кнопка «Стоп» — запрошена остановка текущей установки");
        refresh_ui(hwnd, false);
    }
}

fn start_install(hwnd: HWND) {
    let rows = checked_rows(hwnd);
    let lang_now = { let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner()); s.lang };
    if rows.is_empty() {
        let txt = wide(lang::t(lang_now).none_selected);
        unsafe { MessageBoxW(hwnd, txt.as_ptr(), wide("SiaSetup").as_ptr(), MB_OK | MB_ICONINFORMATION); }
        return;
    }
    let path = get_text(ctrl(hwnd, ID_EDIT_PATH)).trim().to_string();
    if path.is_empty() || !std::path::Path::new(&path).is_absolute() {
        let msg = match lang_now { Lang::Ru => "Укажите полный путь к папке установки.", Lang::En => "Enter a full installation folder path.", Lang::Zh => "请输入安装文件夹的完整路径。" };
        unsafe { MessageBoxW(hwnd, wide(msg).as_ptr(), wide("SiaSetup").as_ptr(), MB_OK | MB_ICONWARNING); }
        return;
    }
    let (programs, installing, ready) = { let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner()); (s.manifest.programs.clone(), s.installing, s.catalog_error.is_none() && !s.catalog_loading) };
    if installing || !ready { return; }
    let selected: Vec<_> = rows.into_iter().filter_map(|i| programs.get(i).cloned()).collect();
    worker::start_install(hwnd as isize, selected, path);
    refresh_ui(hwnd, false);
}

fn capture_to_bmp(hwnd: HWND, path: &str) -> Result<(), String> {
    unsafe {
        let mut full: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut full) == 0 { return Err("GetWindowRect".to_string()); }
        let mut vis: RECT = full;
        let dwm = DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS as u32, &mut vis as *mut RECT as *mut c_void, std::mem::size_of::<RECT>() as u32);
        if dwm < 0 { vis = full; }
        let (fw, fh) = (full.right - full.left, full.bottom - full.top);
        let (dx, dy) = (vis.left - full.left, vis.top - full.top);
        let (w, h) = (vis.right - vis.left, vis.bottom - vis.top);
        if fw <= 0 || fh <= 0 || w <= 0 || h <= 0 || dx < 0 || dy < 0 || dx + w > fw || dy + h > fh { return Err("некорректные границы окна".to_string()); }
        // Снимок делает сама программа через PrintWindow (только своё окно, без чужих окон и экрана).
        let src = GetDC(hwnd);
        if src.is_null() { return Err("GetDC".to_string()); }
        let mem = CreateCompatibleDC(src);
        let bmp = CreateCompatibleBitmap(src, fw, fh);
        if mem.is_null() || bmp.is_null() { ReleaseDC(hwnd, src); return Err("не создать bitmap".to_string()); }
        let old = SelectObject(mem, bmp as HGDIOBJ);
        let ok = PrintWindow(hwnd, mem, 2);
        SelectObject(mem, old);
        if ok == 0 { DeleteObject(bmp as HGDIOBJ); DeleteDC(mem); ReleaseDC(hwnd, src); return Err("PrintWindow не сработал".to_string()); }
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = fw;
        bmi.bmiHeader.biHeight = -fh;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = 0;
        let mut pixels = vec![0u8; (fw as usize) * (fh as usize) * 4];
        let got = GetDIBits(mem, bmp, 0, fh as u32, pixels.as_mut_ptr() as *mut c_void, &mut bmi, 0);
        DeleteObject(bmp as HGDIOBJ); DeleteDC(mem); ReleaseDC(hwnd, src);
        if got == 0 { return Err("GetDIBits".to_string()); }
        // PrintWindow отдаёт теневое поле DWM; в кадр берём ровно видимую рамку окна.
        let mut cropped = vec![0u8; (w as usize) * (h as usize) * 4];
        for row in 0..h as usize {
            let src_start = ((dy as usize + row) * fw as usize + dx as usize) * 4;
            let dst_start = row * w as usize * 4;
            cropped[dst_start..dst_start + w as usize * 4].copy_from_slice(&pixels[src_start..src_start + w as usize * 4]);
        }
        let pixels = cropped;
        let mut out = Vec::with_capacity(54 + pixels.len());
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&((54u32 + pixels.len() as u32).to_le_bytes()));
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&w.to_le_bytes()); out.extend_from_slice(&(-h).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); out.extend_from_slice(&(pixels.len() as u32).to_le_bytes());
        out.extend_from_slice(&0i32.to_le_bytes()); out.extend_from_slice(&0i32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&pixels);
        fs::write(path, out).map_err(|e| format!("не записать снимок {path}: {e}"))?;
    }
    Ok(())
}

/// Текст из файла журнала в формате, который многострочный Win32 EDIT
/// показывает с правильными переводами строк. Файл читается заново при
/// каждом обновлении окна — это именно просмотр файла, а не снимок памяти.
fn normalize_log_text(raw: &str) -> String {
    let raw = raw.trim_start_matches('\u{feff}').replace('\0', "");
    let mut out = String::with_capacity(raw.len() + raw.matches('\n').count());
    for ch in raw.chars() {
        match ch {
            '\r' => {}
            '\n' => out.push_str("\r\n"),
            _ => out.push(ch),
        }
    }
    out
}

fn refresh_log_text(hwnd: HWND) {
    let lang_now = { crate::shared().lock().unwrap_or_else(|e| e.into_inner()).lang };
    let tr = lang::t(lang_now);
    let path = crate::log_path().display().to_string();
    set_text(hwnd, tr.log_window_title);
    set_text(ctrl(hwnd, ID_LOG_TITLE), tr.log_window_title);
    set_text(ctrl(hwnd, ID_LOG_HINT), &tr.log_hint.replacen("{}", &path, 1));
    set_text(ctrl(hwnd, ID_LOG_REFRESH), tr.log_refresh);
    let text = match fs::read(crate::log_path()) {
        Ok(bytes) => {
            let decoded = String::from_utf8_lossy(&bytes);
            if decoded.trim().is_empty() { tr.log_empty.to_string() } else { normalize_log_text(&decoded) }
        }
        Err(e) => tr.log_read_error.replacen("{}", &e.to_string(), 1),
    };
    let edit = ctrl(hwnd, ID_LOG_TEXT);
    let mut w = wide(&text);
    unsafe {
        SendMessageW(edit, WM_SETTEXT, 0, w.as_mut_ptr() as LPARAM);
        // Открытый журнал показывает свежие записи внизу; читать старые
        // можно обычной прокруткой и клавиатурой.
        let len = text.encode_utf16().count();
        SendMessageW(edit, EM_SETSEL, len, len as LPARAM);
        SendMessageW(edit, EM_SCROLLCARET, 0, 0);
    }
}

fn build_log_controls(hwnd: HWND) -> Result<(), String> {
    let lang_now = { crate::shared().lock().unwrap_or_else(|e| e.into_inner()).lang };
    let tr = lang::t(lang_now);
    let g = gdi();
    let _ = create_child(hwnd, "STATIC", tr.log_window_title, WS_CHILD | WS_VISIBLE, 0, ID_LOG_TITLE, g.bold, px(24), px(18), px(780), px(32))?;
    let _ = create_child(hwnd, "STATIC", "", WS_CHILD | WS_VISIBLE | SS_NOPREFIX_V as u32 | 0x4000, 0, ID_LOG_HINT, g.small, px(24), px(52), px(900), px(24))?;
    let _ = create_child(hwnd, "BUTTON", tr.log_refresh, WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32, 0, ID_LOG_REFRESH, g.body, px(900), px(18), px(112), px(32))?;
    let _ = create_child(
        hwnd,
        "EDIT",
        "",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32,
        WS_EX_CLIENTEDGE,
        ID_LOG_TEXT,
        g.log,
        px(24),
        px(86),
        px(960),
        px(600),
    )?;
    refresh_log_text(hwnd);
    Ok(())
}

fn layout_log(hwnd: HWND) -> Result<(), String> {
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    if unsafe { GetClientRect(hwnd, &mut rc) } == 0 { return Err("GetClientRect журнала".to_string()); }
    let w = rc.right; let h = rc.bottom; let m = px(24);
    unsafe {
        MoveWindow(ctrl(hwnd, ID_LOG_TITLE), m, px(18), (w - 2 * m - px(132)).max(px(120)), px(32), 1);
        MoveWindow(ctrl(hwnd, ID_LOG_REFRESH), w - m - px(112), px(18), px(112), px(32), 1);
        MoveWindow(ctrl(hwnd, ID_LOG_HINT), m, px(54), w - 2 * m, px(24), 1);
        MoveWindow(ctrl(hwnd, ID_LOG_TEXT), m, px(88), (w - 2 * m).max(px(120)), (h - px(88) - m).max(px(80)), 1);
    }
    Ok(())
}

unsafe extern "system" fn log_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => match build_log_controls(hwnd) {
            Ok(()) => { let _ = layout_log(hwnd); 0 }
            Err(e) => {
                let text = wide(&format!("SiaSetup: не удалось создать окно журнала: {e}"));
                MessageBoxW(hwnd, text.as_ptr(), wide("SiaSetup").as_ptr(), MB_OK | MB_ICONERROR);
                -1
            }
        },
        WM_SIZE => { let _ = layout_log(hwnd); 0 }
        WM_COMMAND => {
            let id = (wparam & 0xffff) as i32;
            let code = ((wparam >> 16) & 0xffff) as u32;
            if id == ID_LOG_REFRESH && code == BN_CLICKED {
                crate::log_line("ЖУРНАЛ: пользователь обновил содержимое окна из файла");
                refresh_log_text(hwnd);
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
            let hdc = wparam as HDC;
            let child = lparam as HWND;
            let id = unsafe { GetDlgCtrlID(child) };
            unsafe {
                if id == ID_LOG_TEXT {
                    SetBkMode(hdc, 2); // OPAQUE
                    SetBkColor(hdc, rgb(255, 255, 255));
                    SetTextColor(hdc, text_dark());
                    return gdi().white as LRESULT;
                }
                SetBkMode(hdc, 1);
                SetTextColor(hdc, if id == ID_LOG_TITLE { accent() } else { text_dark() });
            }
            gdi().bg as LRESULT
        }
        WM_CLOSE => { unsafe { DestroyWindow(hwnd) }; 0 }
        WM_DESTROY => {
            let _ = LOG_HWND.compare_exchange(hwnd as isize, 0, Ordering::Relaxed, Ordering::Relaxed);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Открыть отдельное немодальное окно журнала. Если оно уже открыто,
/// показываем его и перечитываем файл, а не плодим копии.
fn open_log_window(owner: HWND) {
    let existing = LOG_HWND.load(Ordering::Relaxed);
    if existing != 0 && unsafe { IsWindow(existing as HWND) } != 0 {
        let h = existing as HWND;
        refresh_log_text(h);
        unsafe {
            ShowWindow(h, SW_SHOWNORMAL);
            SetForegroundWindow(h);
        }
        return;
    }
    let (lang_now, title, class_name, hinst) = {
        let lang_now = crate::shared().lock().unwrap_or_else(|e| e.into_inner()).lang;
        (lang_now, wide(&lang::t(lang_now).log_window_title), wide("SiaSetupLogWindow"), unsafe { GetModuleHandleW(std::ptr::null()) })
    };
    let _ = lang_now;
    let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
    let mut rc = RECT { left: 0, top: 0, right: px(1064), bottom: px(740) };
    unsafe { AdjustWindowRectEx(&mut rc, style, 0, 0); }
    let ww = rc.right - rc.left; let wh = rc.bottom - rc.top;
    let (x, y) = unsafe {
        let mut owner_rc: RECT = std::mem::zeroed();
        if GetWindowRect(owner, &mut owner_rc) == 0 {
            ((GetSystemMetrics(SM_CXSCREEN) - ww).max(0) / 2, (GetSystemMetrics(SM_CYSCREEN) - wh).max(0) / 2)
        } else {
            let x = (owner_rc.left + (owner_rc.right - owner_rc.left - ww) / 2).max(0);
            let y = (owner_rc.top + (owner_rc.bottom - owner_rc.top - wh) / 2).max(0);
            (x, y)
        }
    };
    let hwnd = unsafe {
        CreateWindowExW(WS_EX_APPWINDOW, class_name.as_ptr(), title.as_ptr(), style, x, y, ww, wh, owner, std::ptr::null_mut(), hinst, std::ptr::null())
    };
    if hwnd.is_null() {
        let code = unsafe { GetLastError() };
        crate::log_line(&format!("ЖУРНАЛ: не удалось открыть отдельное окно — код Win32 {code}"));
        return;
    }
    LOG_HWND.store(hwnd as isize, Ordering::Relaxed);
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        SetForegroundWindow(hwnd);
    }
    crate::log_line(&format!("ЖУРНАЛ: открыто отдельное окно просмотра файла \"{}\"", crate::log_path().display()));
    refresh_log_text(hwnd);
}

pub fn run_ui() -> Result<(), String> {
    crate::log_line("run_ui: начало");
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    init_common_controls();
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let brush_bg = unsafe { CreateSolidBrush(page_bg()) };
    let (initial_programs, default_dir, initial_lang, initial_profile) = { let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner()); (s.manifest.programs.clone(), s.default_dir.clone(), s.lang, s.bundle_profile.clone()) };
    if CLASS_REGISTERED.set(()).is_ok() {
        let class_name = wide("SiaSetupWindow");
        let cursor = unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) };
        let wc = WNDCLASSW {
            style: 0, lpfnWndProc: Some(wndproc), cbClsExtra: 0, cbWndExtra: 0, hInstance: hinst, hIcon: std::ptr::null_mut(), hCursor: cursor,
            hbrBackground: brush_bg, lpszMenuName: std::ptr::null(), lpszClassName: class_name.as_ptr(),
        };
        if unsafe { RegisterClassW(&wc) } == 0 { return Err("RegisterClassW не удался".to_string()); }
        let log_class_name = wide("SiaSetupLogWindow");
        let log_wc = WNDCLASSW {
            style: 0, lpfnWndProc: Some(log_wndproc), cbClsExtra: 0, cbWndExtra: 0, hInstance: hinst, hIcon: std::ptr::null_mut(), hCursor: cursor,
            hbrBackground: brush_bg, lpszMenuName: std::ptr::null(), lpszClassName: log_class_name.as_ptr(),
        };
        if unsafe { RegisterClassW(&log_wc) } == 0 { return Err("RegisterClassW журнала не удался".to_string()); }
    }
    let class_name = wide("SiaSetupWindow");
    let title = wide(&lang::window_title(initial_lang, &initial_profile));
    let requested = TEST_DPI.load(Ordering::Relaxed);
    let dpi = if requested > 0 { requested } else { unsafe { GetDpiForSystem() } };
    DPI.store(dpi.max(96), Ordering::Relaxed);
    let mut rc = RECT { left: 0, top: 0, right: px(1502), bottom: px(760) };
    unsafe { AdjustWindowRectEx(&mut rc, WS_OVERLAPPEDWINDOW, 0, 0); }
    let ww = rc.right - rc.left; let wh = rc.bottom - rc.top;
    let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) }; let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    // SiaSetup стартует сразу развёрнутым на весь доступный рабочий стол.
    // Обычные размеры ниже остаются для кнопки «Восстановить».
    let hwnd = unsafe { CreateWindowExW(0, class_name.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_MAXIMIZE, ((sw - ww) / 2).max(0), ((sh - wh) / 2).max(0), ww, wh, std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null()) };
    if hwnd.is_null() { return Err("CreateWindowExW не удался".to_string()); }
    crate::log_line("run_ui: окно создано; запуск сразу развёрнутым на весь экран");
    unsafe {
        let pref: i32 = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, &pref as *const i32 as *const c_void, std::mem::size_of::<i32>() as u32);
        ShowWindow(hwnd, SW_SHOWMAXIMIZED);
        UpdateWindow(hwnd);
        if CAPTURE_PATH.get().is_some() {
            let h = hwnd as isize;
            let delay = CAPTURE_DELAY_MS.load(Ordering::Relaxed);
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(delay as u64));
                crate::log_line("run_ui: таймер снимка истёк");
                PostMessageW(h as HWND, WM_APP_CAPTURE, 0, 0);
            });
        }
        let _ = initial_programs; let _ = default_dir;
        let mut msg: MSG = std::mem::zeroed();
        loop {
            let r = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
            if r <= 0 { break; }
            if IsDialogMessageW(hwnd, &msg) == 0 { TranslateMessage(&msg); DispatchMessageW(&msg); }
        }
    }
    Ok(())
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            crate::log_line("WM_CREATE: начало");
            let _ = init_gdi(hwnd);
            crate::log_line("WM_CREATE: gdi");
            match build_controls(hwnd) {
                Ok(()) => {
                    crate::log_line("WM_CREATE: controls");
                    let _ = layout(hwnd);
                    worker::start_priority_probe(hwnd as isize);
                    crate::log_line("WM_CREATE: авто-приоритет запущен");
                    let pending = { crate::shared().lock().unwrap_or_else(|e| e.into_inner()).bundle_profile == crate::model::BUNDLE_NONE };
                    if pending {
                        crate::log_line("WM_CREATE: комплект не выбран — ожидание выбора пользователя, каталог не запрашивается");
                    } else {
                        worker::start_catalog(hwnd as isize);
                        crate::log_line("WM_CREATE: каталог запущен");
                    }
                    0
                }
                Err(e) => {
                    let t = wide(&format!("SiaSetup: не удалось создать интерфейс: {e}"));
                    MessageBoxW(hwnd, t.as_ptr(), wide("SiaSetup").as_ptr(), MB_OK | MB_ICONERROR);
                    -1
                }
            }
        }
        WM_SIZE => { let _ = layout(hwnd); 0 }
        WM_COMMAND => {
            let id = (wparam & 0xffff) as i32;
            let code = ((wparam >> 16) & 0xffff) as u32;
            if id == ID_EDIT_PATH && code == EN_CHANGE {
                let has_live = {
                    let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
                    !s.installing && !s.catalog_loading && s.catalog_error.is_none()
                        && s.bundle_profile != crate::model::BUNDLE_NONE && !s.live.is_empty()
                };
                if UI_READY.load(Ordering::Relaxed) && has_live {
                    apply_smart_defaults(hwnd);
                    refresh_ui(hwnd, false);
                }
                0
            } else if id == ID_BTN_CHANGE && code == BN_CLICKED {
                if let Some(path) = browse_folder(hwnd) {
                    crate::log_line(&format!("ПОЛЬЗОВАТЕЛЬ: выбрана папка установки \"{path}\""));
                    set_text(ctrl(hwnd, ID_EDIT_PATH), &path);
                }
                0
            } else if id == ID_BTN_INSTALL && code == BN_CLICKED { start_install(hwnd); 0 }
            else if id == ID_BTN_STOP && code == BN_CLICKED { request_cancel(hwnd); 0 }
            else if id == ID_BTN_RETRY && code == BN_CLICKED { retry_catalog(hwnd); 0 }
            else if id == ID_BTN_CLEAR && code == BN_CLICKED { check_all_programs(hwnd, false); 0 }
            else if id == ID_BTN_SELECT_ALL && code == BN_CLICKED { check_all_programs(hwnd, true); 0 }
            else if id == ID_BTN_CHECK && code == BN_CLICKED { check_updates(hwnd); 0 }
            else if id == ID_BTN_LOG && code == BN_CLICKED { open_log_window(hwnd); 0 }
            else if id == ID_LANG && code == CBN_SELCHANGE { on_language_change(hwnd); 0 }
            else if id == ID_BUNDLE && code == CBN_SELCHANGE { on_bundle_change(hwnd); 0 }
            else { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_NOTIFY => {
            let hdr = lparam as *const NMHDR;
            if wparam as i32 == ID_LIST && !hdr.is_null() {
                if (*hdr).code == NM_CUSTOMDRAW {
                    return draw_list_row(hwnd, lparam as *const NMLVCUSTOMDRAW);
                }
                if (*hdr).code == NM_CLICK {
                    let nm = lparam as *const NMITEMACTIVATE;
                    let row = (*nm).iItem;
                    if row >= 0 {
                        let busy = {
                            let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
                            s.installing || s.catalog_loading || s.catalog_error.is_some() || s.bundle_profile == crate::model::BUNDLE_NONE
                        };
                        if !busy {
                            {
                                let mut s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
                                if let Some(v) = s.checked.get_mut(row as usize) { *v = !*v; }
                            }
                            unsafe { InvalidateRect(ctrl(hwnd, ID_LIST), std::ptr::null(), 0); }
                            refresh_ui(hwnd, false);
                        }
                    }
                    return 0;
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DRAWITEM => {
            let d = lparam as *mut DRAWITEMSTRUCT;
            let ctl = if d.is_null() { 0 } else { unsafe { (*d).CtlID } };
            if ctl == ID_BTN_INSTALL as u32 { draw_owner_button(d); }
            else if ctl == ID_STATUS as u32 { draw_status_panel(d); }
            else if ctl == ID_BTN_LOG as u32 { draw_log_button(d); }
            0
        }
        WM_CTLCOLORSTATIC => {
            let hdc = wparam as HDC; let child = lparam as HWND;
            let id = unsafe { GetDlgCtrlID(child) };
            if id == ID_SELF_VERSION {
                let brush = *SELF_VERSION_BRUSH.get_or_init(|| unsafe { CreateSolidBrush(self_version_bg()) as isize });
                unsafe { SetBkMode(hdc, 2); SetBkColor(hdc, self_version_bg()); SetTextColor(hdc, self_version_text()); }
                return brush as LRESULT;
            }
            unsafe {
                SetBkMode(hdc, 1);
                let color = if id == ID_TITLE { accent() } else if id == ID_PRIORITY { priority_text_color() } else { text_dark() };
                SetTextColor(hdc, color);
            }
            gdi().bg as LRESULT
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let hdc = wparam as HDC;
            unsafe { SetBkMode(hdc, 2); SetTextColor(hdc, text_dark()); }
            gdi().white as LRESULT
        }
        m if m == WM_APP_CATALOG => {
            crate::log_line("WM_APP_CATALOG");
            apply_live_catalog(hwnd);
            if let Some((base, ids)) = UI_TEST.get() {
                if !TEST_STARTED.swap(true, Ordering::Relaxed) {
                    set_text(ctrl(hwnd, ID_EDIT_PATH), base);
                    let programs = { crate::shared().lock().unwrap_or_else(|e| e.into_inner()).manifest.programs.clone() };
                    for (i, p) in programs.iter().enumerate() { set_checked(ctrl(hwnd, ID_LIST), i as i32, ids.iter().any(|x| x.eq_ignore_ascii_case(&p.id))); }
                    refresh_ui(hwnd, false);
                    start_install(hwnd);
                }
            } else if let Some((base, ids)) = AUTO_RESUME.get() {
                if !RESUME_STARTED.swap(true, Ordering::Relaxed) {
                    crate::log_line(&format!("АВТОПРОДОЛЖЕНИЕ: новая версия {} запущена автоматически; папка \"{}\"; осталось программ: {}", env!("CARGO_PKG_VERSION"), base, ids.len()));
                    set_text(ctrl(hwnd, ID_EDIT_PATH), base);
                    let programs = { crate::shared().lock().unwrap_or_else(|e| e.into_inner()).manifest.programs.clone() };
                    for (i, p) in programs.iter().enumerate() { set_checked(ctrl(hwnd, ID_LIST), i as i32, ids.iter().any(|x| x.eq_ignore_ascii_case(&p.id))); }
                    refresh_ui(hwnd, false);
                    if ids.is_empty() {
                        crate::log_line("АВТОПРОДОЛЖЕНИЕ: других выбранных программ нет — окно новой версии готово");
                    } else {
                        start_install(hwnd);
                    }
                }
            }
            0
        }
        m if m == WM_APP_PROGRESS => { refresh_ui(hwnd, false); 0 }
        m if m == WM_APP_REFRESH => { refresh_installed_after_install(hwnd); refresh_ui(hwnd, false); 0 }
        m if m == WM_APP_FINISHED => {
            refresh_installed_after_install(hwnd);
            refresh_ui(hwnd, false);
            let restarting = { crate::shared().lock().unwrap_or_else(|e| e.into_inner()).restarting };
            if restarting || (UI_TEST.get().is_some() && (CAPTURE_PATH.get().is_none() || CAPTURE_DONE.load(Ordering::Relaxed))) {
                DestroyWindow(hwnd);
            }
            0
        }
        m if m == WM_APP_CAPTURE => {
            crate::log_line("WM_APP_CAPTURE: старт");
            if let Some(path) = CAPTURE_PATH.get() {
                let h = hwnd as isize; let path = path.clone();
                // PrintWindow шлёт окну WM_PRINT — вызываем из отдельного потока, чтобы UI-поток мог его обработать.
                std::thread::spawn(move || {
                    if let Err(e) = capture_to_bmp(h as HWND, &path) {
                        crate::log_line(&format!("СНИМОК: ошибка — {e}"));
                        let _ = fs::write(format!("{path}.err.txt"), e);
                    } else { crate::log_line(&format!("СНИМОК: записан {path}")); }
                    unsafe { PostMessageW(h as HWND, WM_APP_CAPTURE_DONE, 0, 0); }
                });
            }
            0
        }
        m if m == WM_APP_CAPTURE_DONE => {
            CAPTURE_DONE.store(true, Ordering::Relaxed);
            let busy = crate::shared().lock().unwrap_or_else(|e| e.into_inner()).installing;
            if !busy { DestroyWindow(hwnd); }
            0
        }
        WM_CLOSE => {
            let busy = { crate::shared().lock().unwrap_or_else(|e| e.into_inner()).installing };
            if busy {
                let s = { let st = crate::shared().lock().unwrap_or_else(|e| e.into_inner()); lang::t(st.lang).busy_close };
                let t = wide(s); let c = wide("SiaSetup");
                unsafe { MessageBoxW(hwnd, t.as_ptr(), c.as_ptr(), MB_OK | MB_ICONINFORMATION); }
                0
            } else { unsafe { DestroyWindow(hwnd) }; 0 }
        }
        WM_DESTROY => { unsafe { PostQuitMessage(0) }; 0 }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
