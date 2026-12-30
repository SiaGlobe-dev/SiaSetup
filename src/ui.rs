/* MIT License · Copyright (c) 2026 Elena Me, SiaGlobe, SiaPLC. Source: https://siaplc.ru · Part of SIA GLOBE Ecosystem. · MANIFEST-CODE-MIT */
use crate::app::*;
use crate::lang::{self, Lang};
use crate::worker;
use std::fs;
use std::ffi::{c_void, OsStr};
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND};
use windows_sys::Win32::Graphics::Gdi::*;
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

const IDC_EDIT_MSG: u32 = 0x0143;
const IDC_SET_MSG: u32 = 0x014E;
const SS_NOPREFIX_V: i32 = 0x80;
static DPI: AtomicU32 = AtomicU32::new(96);
static CAPTURE_PATH: OnceLock<String> = OnceLock::new();
static CAPTURE_DELAY_MS: AtomicU32 = AtomicU32::new(4000);
static CAPTURE_DONE: AtomicBool = AtomicBool::new(false);
static UI_TEST: OnceLock<(String, Vec<String>)> = OnceLock::new();
static TEST_STARTED: AtomicBool = AtomicBool::new(false);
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

pub fn set_ui_test(base: String, ids: Vec<String>) { let _ = UI_TEST.set((base, ids)); }

struct Gdi {
    title: isize,
    body: isize,
    bold: isize,
    bg: isize,
    white: isize,
    checks: isize,
    check_size: i32,
}
static GDI: OnceLock<Gdi> = OnceLock::new();
static CLASS_REGISTERED: OnceLock<()> = OnceLock::new();

fn wide(s: &str) -> Vec<u16> { OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect() }
fn px(v: i32) -> i32 { (v as f64 * DPI.load(Ordering::Relaxed) as f64 / 96.0).round() as i32 }
fn rgb(r: u8, g: u8, b: u8) -> COLORREF { r as u32 | ((g as u32) << 8) | ((b as u32) << 16) }
fn accent() -> COLORREF { rgb(232, 93, 0) }
fn accent_hover() -> COLORREF { rgb(196, 78, 0) }
fn text_dark() -> COLORREF { rgb(36, 27, 20) }
fn bg_cream() -> COLORREF { rgb(251, 246, 240) }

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

fn init_gdi(hwnd: HWND) -> Result<(), String> {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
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
        let g = Gdi { title: mk(29, 700)?, body: mk(18, 400)?, bold: mk(19, 700)?, bg: CreateSolidBrush(bg_cream()) as isize, white: CreateSolidBrush(rgb(255,255,255)) as isize, checks, check_size: ((24.0 * dpi as f32 / 96.0).round() as i32).max(24) };
        if g.bg == 0 || g.white == 0 { return Err("не создать кисти GDI".to_string()); }
        let _ = GDI.set(g);
    }
    Ok(())
}

fn init_common_controls() {
    unsafe {
        let c = INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_LISTVIEW_CLASSES | ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES };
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

fn build_controls(hwnd: HWND) -> Result<(), String> {
    let (programs, lang_now, default_dir) = { let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner()); (s.manifest.programs.clone(), s.lang, s.default_dir.clone()) };
    let tr = lang::t(lang_now); let g = gdi();
    let w = px(1280);
    unsafe {
        let _ = SetWindowTextW(hwnd, wide(tr.window_title).as_ptr());
        InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_LISTVIEW_CLASSES | ICC_PROGRESS_CLASS });
    }
    let _ = create_child(hwnd, "STATIC", "SiaSetup", WS_CHILD | WS_VISIBLE, 0, ID_TITLE, g.title, px(24), px(16), px(700), px(40))?;
    let _ = create_child(hwnd, "STATIC", tr.subtitle, WS_CHILD | WS_VISIBLE, 0, ID_SUBTITLE, g.body, px(26), px(57), px(900), px(28))?;
    let _ = create_child(hwnd, "COMBOBOX", "", WS_CHILD | WS_VISIBLE | WS_TABSTOP | CBS_DROPDOWNLIST as u32, 0, ID_LANG, g.body, w - px(196), px(22), px(166), px(300))?;
    let list = create_child(hwnd, "SysListView32", "", WS_CHILD | WS_VISIBLE | WS_TABSTOP | LVS_REPORT | LVS_SHOWSELALWAYS | LVS_NOSORTHEADER, WS_EX_CLIENTEDGE, ID_LIST, g.body, px(24), px(92), w - px(48), px(410))?;
    unsafe {
        // Чекбоксы рисует сама программа в NM_CUSTOMDRAW: так они крупные и строго по верхнему краю строки.
        SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as LPARAM);
        // Высота строки — два ряда текста. Маленький пустой список изображений задаёт её штатно для report-view.
        let row_metrics = ImageList_Create(1, px(58), ILC_COLOR32, 1, 1);
        SendMessageW(list, LVM_SETIMAGELIST, LVSIL_SMALL as usize, row_metrics as LPARAM);
    }
    let cols = [(tr.col_program, px(198)), (tr.col_purpose, px(440)), (tr.col_stack, px(230)), (tr.col_version, px(100)), (tr.col_maturity, px(254))];
    for (i, (name, cx)) in cols.iter().enumerate() {
        let mut wtx = wide(name);
        let mut col = LVCOLUMNW { mask: LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM | LVCF_FMT, fmt: LVCFMT_LEFT, cx: *cx, pszText: wtx.as_mut_ptr(), cchTextMax: 0, iSubItem: i as i32, ..Default::default() };
        unsafe { SendMessageW(list, LVM_INSERTCOLUMNW, i, &mut col as *mut _ as LPARAM); }
    }
    for (row, p) in programs.iter().enumerate() {
        let mut first = wide(&p.id);
        let mut item = LVITEMW { mask: LVIF_TEXT, iItem: row as i32, iSubItem: 0, pszText: first.as_mut_ptr(), cchTextMax: 0, ..Default::default() };
        unsafe { SendMessageW(list, LVM_INSERTITEMW, 0, &mut item as *mut LVITEMW as LPARAM); }
        set_subitem(list, row as i32, 1, &lang::summary(lang_now, &p.id, &p.summary));
        set_subitem(list, row as i32, 2, &p.stack);
        set_subitem(list, row as i32, 3, &p.snapshot.version);
        set_subitem(list, row as i32, 4, &lang::maturity(lang_now, &p.maturity));
        let _ = p.recommended;
    }
    let _ = create_child(hwnd, "STATIC", tr.folder, WS_CHILD | WS_VISIBLE | SS_NOPREFIX_V as u32, 0, ID_PATH_LABEL, g.body, px(24), px(538), px(178), px(28))?;
    let edit = create_child(hwnd, "EDIT", &default_dir, WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | 0x0080, 0, ID_EDIT_PATH, g.body, px(206), px(532), w - px(430), px(34))?;
    let _ = edit;
    let _ = create_child(hwnd, "BUTTON", tr.change, WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32, 0, ID_BTN_CHANGE, g.body, w - px(214), px(532), px(190), px(34))?;
    let _ = create_child(hwnd, "BUTTON", "", WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32, 0, ID_BTN_INSTALL, g.bold, px(24), px(590), px(280), px(46))?;
    let _ = create_child(hwnd, "STATIC", "", WS_CHILD | WS_VISIBLE | SS_NOPREFIX_V as u32, 0, ID_STATUS, g.body, px(322), px(586), w - px(346), px(56))?;
    let retry = create_child(hwnd, "BUTTON", tr.retry, WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32, 0, ID_BTN_RETRY, g.body, w - px(200), px(590), px(174), px(38))?;
    unsafe { ShowWindow(retry, SW_HIDE); }
    let progress = create_child(hwnd, "msctls_progress32", "", WS_CHILD | WS_VISIBLE | PBS_SMOOTH, 0, ID_PROGRESS, g.body, px(24), px(651), w - px(48), px(24))?;
    unsafe {
        let none = wide("");
        SetWindowTheme(progress, none.as_ptr(), none.as_ptr());
        SendMessageW(progress, PBM_SETRANGE32, 0, 1000);
        SendMessageW(progress, PBM_SETPOS, 0, 0);
        SendMessageW(progress, PBM_SETBARCOLOR, 0, accent() as LPARAM);
        SendMessageW(progress, PBM_SETBKCOLOR, 0, rgb(255, 240, 230) as LPARAM);
    }
    let combo = ctrl(hwnd, ID_LANG);
    for (i, s) in ["RU", "EN", "中文"].iter().enumerate() {
        let mut ws = wide(s); unsafe { SendMessageW(combo, IDC_EDIT_MSG, 0, ws.as_mut_ptr() as LPARAM); }
        if i as i32 == match lang_now { Lang::Ru => 0, Lang::En => 1, Lang::Zh => 2 } { unsafe { SendMessageW(combo, IDC_SET_MSG, i, 0); } }
    }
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

fn layout(hwnd: HWND) -> Result<(), String> {
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    if unsafe { GetClientRect(hwnd, &mut rc) } == 0 { return Err("GetClientRect".to_string()); }
    let w = rc.right; let h = rc.bottom; let m = px(24);
    let list_top = px(92);
    let list_h = (h - list_top - px(198)).max(px(160));
    unsafe { MoveWindow(ctrl(hwnd, ID_LIST), m, list_top, w - 2 * m, list_h, 1); }
    let folder_y = list_top + list_h + px(14);
    unsafe {
        MoveWindow(ctrl(hwnd, ID_PATH_LABEL), m, folder_y + px(4), px(180), px(26), 1);
        MoveWindow(ctrl(hwnd, ID_EDIT_PATH), m + px(184), folder_y, w - m - px(184) - px(214), px(34), 1);
        MoveWindow(ctrl(hwnd, ID_BTN_CHANGE), w - m - px(196), folder_y, px(196), px(34), 1);
        let button_y = folder_y + px(34) + px(18);
        MoveWindow(ctrl(hwnd, ID_BTN_INSTALL), m, button_y, px(280), px(46), 1);
        let retry_x = w - m - px(174);
        MoveWindow(ctrl(hwnd, ID_BTN_RETRY), retry_x, button_y + px(2), px(174), px(38), 1);
        MoveWindow(ctrl(hwnd, ID_STATUS), m + px(296), button_y - px(4), retry_x - px(12) - (m + px(296)), px(66), 1);
        MoveWindow(ctrl(hwnd, ID_PROGRESS), m, button_y + px(74), w - 2 * m, px(24), 1);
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

fn progress_status(lang_now: Lang, s: &AppState) -> String {
    let tr = lang::t(lang_now); let p = &s.progress;
    if p.total == 0 { return tr.op_check.to_string(); }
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
    out
}

fn status_text(s: &AppState, selected: usize) -> String {
    let tr = lang::t(s.lang);
    if s.installing { return progress_status(s.lang, s); }
    if s.catalog_loading && s.live.is_empty() { return tr.checking.to_string(); }
    if let Some(e) = &s.catalog_error { return format!("{} ({e})", tr.catalog_error); }
    match &s.outcome {
        Outcome::Success { installed, skipped } => tr.success.replacen("{}", &installed.to_string(), 1).replacen("{}", &skipped.to_string(), 1),
        Outcome::Error(e) => tr.failed.replacen("{}", e, 1),
        Outcome::None => {
            tr.ready.replacen("{}", &selected.to_string(), 1)
        }
    }
}

use std::cell::Cell;
thread_local! { static MAIN_HWND: Cell<isize> = const { Cell::new(0) }; }

fn refresh_ui(hwnd: HWND, update_texts: bool) {
    MAIN_HWND.with(|m| m.set(hwnd as isize));
    let (installing, ready, lang_now, overall, programs, live, show_retry) = {
        let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        (s.installing, s.catalog_error.is_none() && !s.catalog_loading, s.lang, s.overall_percent(), s.manifest.programs.clone(), s.live.clone(), s.catalog_error.is_some() && !s.catalog_loading)
    };
    let tr = lang::t(lang_now);
    let selected = checked_rows(hwnd).len();
    let btn = ctrl(hwnd, ID_BTN_INSTALL);
    set_text(btn, &if installing { tr.installing.to_string() } else { tr.install.replacen("{}", &selected.to_string(), 1) });
    unsafe {
        EnableWindow(ctrl(hwnd, ID_LIST), (!installing) as i32);
        EnableWindow(ctrl(hwnd, ID_EDIT_PATH), (!installing) as i32);
        EnableWindow(ctrl(hwnd, ID_BTN_CHANGE), (!installing) as i32);
        let retry = ctrl(hwnd, ID_BTN_RETRY);
        set_text(retry, tr.retry);
        ShowWindow(retry, if show_retry { SW_SHOW } else { SW_HIDE });
        EnableWindow(retry, show_retry as i32);
        EnableWindow(btn, (ready && !installing) as i32);
        SendMessageW(ctrl(hwnd, ID_PROGRESS), PBM_SETPOS, (overall * 10) as usize, 0);
        InvalidateRect(btn, std::ptr::null(), 1);
        InvalidateRect(ctrl(hwnd, ID_LIST), std::ptr::null(), 0);
    }
    let status = {
        let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        let _ = &live;
        let txt = if installing || !live.is_empty() || s.catalog_loading || s.catalog_error.is_some() { status_text(&s, selected) } else { tr.checking.to_string() };
        txt
    };
    set_text(ctrl(hwnd, ID_STATUS), &status);
    if update_texts {
        let _ = programs;
        unsafe { let _ = SetWindowTextW(hwnd, wide(tr.window_title).as_ptr()); }
        refresh_column_headers(hwnd, lang_now);
    }
}

fn refresh_column_headers(hwnd: HWND, lang_now: Lang) {
    let tr = lang::t(lang_now);
    let names = [tr.col_program, tr.col_purpose, tr.col_stack, tr.col_version, tr.col_maturity];
    let list = ctrl(hwnd, ID_LIST);
    for (i, name) in names.iter().enumerate() {
        let mut w = wide(name);
        let mut col = LVCOLUMNW { mask: LVCF_TEXT, pszText: w.as_mut_ptr(), cchTextMax: 0, iSubItem: i as i32, ..Default::default() };
        unsafe { SendMessageW(list, LVM_SETCOLUMNW, i, &mut col as *mut _ as LPARAM); }
    }
}

fn refresh_language_texts(hwnd: HWND, lang_now: Lang) {
    let tr = lang::t(lang_now);
    set_text(ctrl(hwnd, ID_SUBTITLE), tr.subtitle);
    set_text(ctrl(hwnd, ID_PATH_LABEL), tr.folder);
    set_text(ctrl(hwnd, ID_BTN_CHANGE), tr.change);
    let (programs, live) = { let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner()); (s.manifest.programs.clone(), s.live.clone()) };
    let list = ctrl(hwnd, ID_LIST);
    for (i, p) in programs.iter().enumerate() {
        set_subitem(list, i as i32, 1, &lang::summary(lang_now, &p.id, &p.summary));
        set_subitem(list, i as i32, 4, &lang::maturity(lang_now, &p.maturity));
        let ver = live.get(&p.id).map(|x| x.version.as_str()).unwrap_or(&p.snapshot.version);
        set_subitem(list, i as i32, 3, ver);
    }
    refresh_ui(hwnd, true);
}

fn apply_live_catalog(hwnd: HWND) {
    let (programs, live) = { let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner()); (s.manifest.programs.clone(), s.live.clone()) };
    let list = ctrl(hwnd, ID_LIST);
    for (i, p) in programs.iter().enumerate() {
        if let Some(l) = live.get(&p.id) { set_subitem(list, i as i32, 3, &l.version); }
    }
    refresh_ui(hwnd, false);
}

fn on_language_change(hwnd: HWND) {
    let combo = ctrl(hwnd, ID_LANG);
    let sel = unsafe { SendMessageW(combo, 0x0147, 0, 0) } as i32; // CB_GETCURSEL
    let new_lang = match sel { 1 => Lang::En, 2 => Lang::Zh, _ => Lang::Ru };
    { let mut s = crate::shared().lock().unwrap_or_else(|e| e.into_inner()); s.lang = new_lang; }
    refresh_language_texts(hwnd, new_lang);
}

fn retry_catalog(hwnd: HWND) {
    crate::log_line("ПОЛЬЗОВАТЕЛЬ: нажата кнопка «Повторить» — повторный запрос живого каталога Sia Store");
    {
        let mut s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
        s.catalog_loading = true;
        s.catalog_error = None;
        s.live.clear();
        s.outcome = Outcome::None;
    }
    refresh_ui(hwnd, false);
    worker::start_catalog(hwnd as isize);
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
        let (p_name, p_summary, p_stack, p_version, p_maturity, checked) = {
            let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner());
            let Some(p) = s.manifest.programs.get(row as usize) else { return CDRF_DODEFAULT as LRESULT; };
            let ver = s.live.get(&p.id).map(|l| l.version.clone()).unwrap_or_else(|| p.snapshot.version.clone());
            (p.id.clone(), lang::summary(s.lang, &p.id, &p.summary), p.stack.clone(), ver, lang::maturity(s.lang, &p.maturity), s.checked.get(row as usize).copied().unwrap_or(false))
        };
        let hdc = (*cd).nmcd.hdc;
        let g = gdi();
        FillRect(hdc, &rr, g.white as HBRUSH);
        let mut widths: [i32; 5] = [0; 5];
        for i in 0..5 { widths[i] = SendMessageW(list, LVM_GETCOLUMNWIDTH, i, 0) as i32; }
        let top = rr.top + px(5);
        let old_font = SelectObject(hdc, g.body as HGDIOBJ);
        SetBkMode(hdc, 1);
        SetTextColor(hdc, text_dark());
        let mut x = rr.left;
        for (col, width) in widths.iter().enumerate() {
            if *width <= 0 { x += *width; continue; }
            let (text, left, wrap) = match col {
                0 => (p_name.as_str(), x + px(8) + g.check_size + px(8), false),
                1 => (p_summary.as_str(), x + px(8), true),
                2 => (p_stack.as_str(), x + px(8), false),
                3 => (p_version.as_str(), x + px(8), false),
                _ => (p_maturity.as_str(), x + px(8), false),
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
        let line = CreateSolidBrush(rgb(229, 221, 211));
        let sep = RECT { left: rr.left, top: rr.bottom - px(1).max(1), right: rr.right, bottom: rr.bottom };
        FillRect(hdc, &sep, line);
        DeleteObject(line as HGDIOBJ);
        CDRF_SKIPDEFAULT as LRESULT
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

pub fn run_ui() -> Result<(), String> {
    crate::log_line("run_ui: начало");
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    init_common_controls();
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let brush_bg = unsafe { CreateSolidBrush(bg_cream()) };
    let (initial_programs, default_dir, initial_lang) = { let s = crate::shared().lock().unwrap_or_else(|e| e.into_inner()); (s.manifest.programs.clone(), s.default_dir.clone(), s.lang) };
    if CLASS_REGISTERED.set(()).is_ok() {
        let class_name = wide("SiaSetupWindow");
        let cursor = unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) };
        let wc = WNDCLASSW {
            style: 0, lpfnWndProc: Some(wndproc), cbClsExtra: 0, cbWndExtra: 0, hInstance: hinst, hIcon: std::ptr::null_mut(), hCursor: cursor,
            hbrBackground: brush_bg, lpszMenuName: std::ptr::null(), lpszClassName: class_name.as_ptr(),
        };
        if unsafe { RegisterClassW(&wc) } == 0 { return Err("RegisterClassW не удался".to_string()); }
    }
    let class_name = wide("SiaSetupWindow");
    let title = wide(lang::t(initial_lang).window_title);
    let dpi = unsafe { GetDpiForSystem() };
    DPI.store(dpi.max(96), Ordering::Relaxed);
    let mut rc = RECT { left: 0, top: 0, right: px(1280), bottom: px(760) };
    unsafe { AdjustWindowRectEx(&mut rc, WS_OVERLAPPEDWINDOW, 0, 0); }
    let ww = rc.right - rc.left; let wh = rc.bottom - rc.top;
    let sw = unsafe { GetSystemMetrics(SM_CXSCREEN) }; let sh = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let hwnd = unsafe { CreateWindowExW(0, class_name.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, ((sw - ww) / 2).max(0), ((sh - wh) / 2).max(0), ww, wh, std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null()) };
    if hwnd.is_null() { return Err("CreateWindowExW не удался".to_string()); }
    crate::log_line("run_ui: окно создано");
    unsafe {
        let pref: i32 = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, &pref as *const i32 as *const c_void, std::mem::size_of::<i32>() as u32);
        ShowWindow(hwnd, SW_SHOW);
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
                    worker::start_catalog(hwnd as isize);
                    crate::log_line("WM_CREATE: каталог запущен");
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
            if id == ID_BTN_CHANGE && code == BN_CLICKED {
                if let Some(path) = browse_folder(hwnd) { set_text(ctrl(hwnd, ID_EDIT_PATH), &path); }
                0
            } else if id == ID_BTN_INSTALL && code == BN_CLICKED { start_install(hwnd); 0 }
            else if id == ID_BTN_RETRY && code == BN_CLICKED { retry_catalog(hwnd); 0 }
            else if id == ID_LANG && code == CBN_SELCHANGE { on_language_change(hwnd); 0 }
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
                        let installed = crate::shared().lock().unwrap_or_else(|e| e.into_inner()).installing;
                        if !installed {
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
        WM_DRAWITEM => { draw_owner_button(lparam as *mut DRAWITEMSTRUCT); 0 }
        WM_CTLCOLORSTATIC => {
            let hdc = wparam as HDC; let child = lparam as HWND;
            unsafe { SetBkMode(hdc, 1); SetTextColor(hdc, if GetDlgCtrlID(child) == ID_TITLE { accent() } else { text_dark() }); }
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
            }
            0
        }
        m if m == WM_APP_PROGRESS => { refresh_ui(hwnd, false); 0 }
        m if m == WM_APP_FINISHED => {
            refresh_ui(hwnd, false);
            if UI_TEST.get().is_some() && (CAPTURE_PATH.get().is_none() || CAPTURE_DONE.load(Ordering::Relaxed)) {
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
