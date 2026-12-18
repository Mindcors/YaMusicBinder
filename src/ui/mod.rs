mod draw;
mod page;
#[cfg(test)]
mod tests;

use crate::hotkeys::{Action, SPECIAL, Shortcut};
use crate::platform::{self, Menu, wide};
use crate::settings::Startup;
use draw::{Canvas, Graphics};
pub use page::View;
use page::*;
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::{Dwm::*, Gdi::*};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{BST_HOT, SetScrollInfo, WM_MOUSELEAVE};
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::w;

const CLICK: u32 = WM_APP + 10;
const BLUR: u32 = WM_APP + 11;
const CONTEXT: u32 = WM_APP + 12;
const RESCALE: u32 = WM_APP + 13;
const SCROLL: u32 = WM_APP + 14;
const RESTORED: u32 = WM_APP + 15;

pub enum Event {
    Handled,
    Hide,
    Update,
    Manage,
    Add(Action),
    Remove(Action),
    Toggle(Action),
    Record(Action),
    Cancel,
    Special(Action, Shortcut),
    Mode(Startup),
}

thread_local! {
    static PAGE:RefCell<Option<Page>> = const { RefCell::new(None) };
    static HOT:Cell<usize> = const { Cell::new(0) };
    static KEYBOARD:Cell<bool> = const { Cell::new(false) };
    static MINIMIZED: Cell<bool> = const { Cell::new(false) };
}

fn redraw(hwnd: HWND) {
    unsafe {
        RedrawWindow(
            hwnd,
            null(),
            null_mut(),
            RDW_ALLCHILDREN | RDW_INVALIDATE | RDW_FRAME | RDW_UPDATENOW,
        );
    }
}

fn scroll_info(hwnd: HWND) -> SCROLLINFO {
    let mut info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_ALL,
        ..Default::default()
    };
    unsafe {
        GetScrollInfo(hwnd, SB_VERT, &mut info);
    }
    info
}

fn paint(hwnd: HWND, id: usize, target: HDC) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = if target.is_null() {
            BeginPaint(hwnd, &mut ps)
        } else {
            target
        };
        if target.is_null() && IsRectEmpty(&ps.rcPaint) != 0 {
            EndPaint(hwnd, &ps);
            return;
        }
        let mut rect = RECT::default();
        GetClientRect(hwnd, &mut rect);
        PAGE.with_borrow(|slot| {
            if let Some(page) = slot {
                Canvas::render(dc, rect.right, rect.bottom, &page.fonts, |c| {
                    if id == 0 {
                        page.background(c, scroll_info(hwnd).nPos as f32 / page.scale);
                    } else {
                        let state = if id < STATUS {
                            SendMessageW(hwnd, BM_GETSTATE, 0, 0) as u32
                        } else {
                            0
                        };
                        page.control(
                            c,
                            id,
                            HOT.get() == id || state & BST_HOT != 0,
                            state & BST_PUSHED != 0,
                            KEYBOARD.get() && GetFocus() == hwnd,
                        );
                    }
                });
            }
        });
        if target.is_null() {
            EndPaint(hwnd, &ps);
        }
    }
}

unsafe extern "system" fn control_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                paint(hwnd, id, null_mut());
                return 0;
            }
            WM_PRINTCLIENT | WM_PRINT => {
                paint(hwnd, id, w as HDC);
                return 0;
            }
            WM_SETTEXT => {
                let result = DefWindowProcW(hwnd, msg, w, l);
                InvalidateRect(hwnd, null(), 0);
                return result;
            }
            WM_ERASEBKGND => return 1,
            WM_SETCURSOR if id < STATUS => {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                return 1;
            }
            WM_MOUSEMOVE if id < STATUS && HOT.get() != id => {
                HOT.set(id);
                TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                });
                InvalidateRect(hwnd, null(), 0);
            }
            WM_MOUSELEAVE => {
                if HOT.get() == id {
                    HOT.set(0);
                }
                InvalidateRect(hwnd, null(), 0);
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => KEYBOARD.set(false),
            WM_CONTEXTMENU if (ROW..SWITCH).contains(&id) => {
                PostMessageW(GetParent(hwnd), CONTEXT, id, l);
                return 0;
            }
            _ => {}
        }
        let result = DefSubclassProc(hwnd, msg, w, l);
        if matches!(
            msg,
            WM_SETFOCUS
                | WM_KILLFOCUS
                | BM_SETSTATE
                | BM_SETCHECK
                | WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_CAPTURECHANGED
        ) {
            InvalidateRect(hwnd, null(), 0);
        }
        result
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                paint(hwnd, 0, null_mut());
                0
            }
            WM_PRINTCLIENT => {
                paint(hwnd, 0, w as HDC);
                0
            }
            WM_ERASEBKGND => 1,
            WM_SIZE if w == SIZE_MINIMIZED as usize => {
                MINIMIZED.set(true);
                0
            }
            WM_SIZE if w == SIZE_RESTORED as usize && MINIMIZED.replace(false) => {
                redraw(hwnd);
                PostMessageW(hwnd, RESTORED, 0, 0);
                0
            }
            WM_NCHITTEST => {
                let hit = DefWindowProcW(hwnd, msg, w, l);
                if hit != HTCLIENT as isize {
                    return hit;
                }
                let mut p = point(l);
                ScreenToClient(hwnd, &mut p);
                let mut rect = RECT::default();
                GetClientRect(hwnd, &mut rect);
                let scale = GetDpiForWindow(hwnd) as f32 / 96.;
                let top = (52. * scale).round() as i32;
                if p.y < top && p.x < rect.right - (92. * scale).round() as i32 {
                    HTCAPTION as isize
                } else {
                    hit
                }
            }
            WM_COMMAND if w >> 16 == BN_CLICKED as usize => {
                PostMessageW(hwnd, CLICK, w & 65535, 0);
                0
            }
            WM_CLOSE => {
                PostMessageW(hwnd, CLICK, HIDE, 0);
                0
            }
            WM_DPICHANGED => {
                let r = &*(l as *const RECT);
                PostMessageW(hwnd, RESCALE, r.left as usize, r.top as isize);
                0
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
                let mut r = RECT::default();
                GetWindowRect(hwnd, &mut r);
                PostMessageW(hwnd, RESCALE, r.left as usize, r.top as isize);
                0
            }
            WM_ACTIVATE if w & 65535 == WA_INACTIVE as usize => {
                PostMessageW(hwnd, BLUR, 0, 0);
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_MOUSEWHEEL | WM_VSCROLL => {
                PostMessageW(hwnd, SCROLL, w, msg as isize);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

fn point(l: LPARAM) -> POINT {
    POINT {
        x: l as i16 as i32,
        y: (l >> 16) as i16 as i32,
    }
}

pub struct Window {
    hwnd: HWND,
    controls: [HWND; COUNT],
    clipped: [Cell<bool>; COUNT],
    _graphics: Graphics,
}

impl Window {
    pub fn new(view: View, position: Option<POINT>) -> Result<Self, String> {
        let graphics = Graphics::start()?;
        let hwnd = platform::create_window(
            w!("YaMusicBinder.Settings"),
            Some(window_proc),
            w!("YaMusicBinder"),
            WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU | WS_CLIPCHILDREN,
            WS_EX_APPWINDOW | WS_EX_COMPOSITED,
        )?;
        let mut window = Self {
            hwnd,
            controls: [null_mut(); COUNT],
            clipped: [const { Cell::new(false) }; COUNT],
            _graphics: graphics,
        };
        unsafe {
            for (key, value) in [
                (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND),
                (DWMWA_USE_IMMERSIVE_DARK_MODE, 1),
            ] {
                DwmSetWindowAttribute(
                    hwnd,
                    key as u32,
                    (&value as *const i32).cast(),
                    size_of::<i32>() as u32,
                );
            }
            if let Some(p) = position {
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    p.x,
                    p.y,
                    1,
                    1,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
            for (id, slot) in window.controls.iter_mut().enumerate().skip(1) {
                let class = if id < STATUS {
                    w!("BUTTON")
                } else {
                    w!("STATIC")
                };
                let kind = match id {
                    SWITCH..MODE => BS_CHECKBOX,
                    MODE..TRAY => BS_RADIOBUTTON,
                    _ => BS_PUSHBUTTON,
                };
                let style = WS_CHILD | kind as u32 | if id < STATUS { WS_TABSTOP } else { 0 };
                let child = CreateWindowExW(
                    0,
                    class,
                    null(),
                    style,
                    0,
                    0,
                    0,
                    0,
                    hwnd,
                    id as HMENU,
                    GetModuleHandleW(null()),
                    null(),
                );
                if child.is_null() || SetWindowSubclass(child, Some(control_proc), id, 0) == 0 {
                    return Err("Не удалось создать элементы окна настроек.".into());
                }
                *slot = child;
            }
        }
        window.arrange(view, position);
        Ok(window)
    }

    pub fn show(&self) {
        unsafe {
            ShowWindow(
                self.hwnd,
                if self.minimized() {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            if IsWindowVisible(self.hwnd) == 0 {
                ShowWindow(self.hwnd, SW_SHOW);
            }
            SetForegroundWindow(self.hwnd);
            UpdateWindow(self.hwnd);
        }
    }

    pub fn minimized(&self) -> bool {
        unsafe { IsIconic(self.hwnd) != 0 }
    }

    pub fn position(&self) -> POINT {
        let mut rect = RECT::default();
        unsafe {
            if self.minimized() {
                let mut placement = WINDOWPLACEMENT {
                    length: size_of::<WINDOWPLACEMENT>() as u32,
                    ..Default::default()
                };
                GetWindowPlacement(self.hwnd, &mut placement);
                rect = placement.rcNormalPosition;
            } else {
                GetWindowRect(self.hwnd, &mut rect);
            }
        }
        POINT {
            x: rect.left,
            y: rect.top,
        }
    }

    fn arrange(&self, view: View, position: Option<POINT>) {
        unsafe {
            let hwnd = self.hwnd;
            let dpi = GetDpiForWindow(hwnd).max(96);
            let scale = dpi as f32 / 96.;
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(
                MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            );
            let work = monitor.rcWork;
            let work_width = (work.right - work.left).max(1);
            let work_height = (work.bottom - work.top).max(1);
            let dc = GetDC(hwnd);
            let mut page = Page::new(dc, scale, (work_width as f32 / scale).min(504.), view);
            let mut content_height = (page.height * scale).round() as i32;
            let bar = if content_height > work_height {
                GetSystemMetricsForDpi(SM_CXVSCROLL, dpi)
            } else {
                0
            };
            if bar > 0 && (page.width * scale).round() as i32 + bar > work_width {
                page = Page::new(dc, scale, (work_width - bar) as f32 / scale, page.view);
                content_height = (page.height * scale).round() as i32;
            }
            ReleaseDC(hwnd, dc);
            let width = ((page.width * scale).round() as i32 + bar).min(work_width);
            let height = content_height.min(work_height);
            let origin = position.unwrap_or(POINT {
                x: work.left + (work_width - width) / 2,
                y: work.top + (work_height - height) / 2,
            });
            let x = origin.x.clamp(work.left, work.right - width);
            let y = origin.y.clamp(work.top, work.bottom - height);
            let scroll = PAGE.with_borrow(|slot| {
                if slot
                    .as_ref()
                    .is_some_and(|p| p.view.managing == page.view.managing)
                {
                    scroll_info(hwnd).nPos
                } else {
                    0
                }
            });
            let info = SCROLLINFO {
                cbSize: size_of::<SCROLLINFO>() as u32,
                fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
                nMin: 0,
                nMax: content_height - 1,
                nPage: height as u32,
                nPos: scroll,
                ..Default::default()
            };
            let focus = GetFocus();
            let restore_focus = (1..STATUS)
                .find(|&id| self.controls[id] == focus)
                .and_then(|id| {
                    page.view
                        .recording
                        .map(|a| ROW + a as usize)
                        .or_else(|| (page.areas[id].height == 0.).then_some(MANAGE))
                });
            if page.areas[HOT.get()].height == 0. {
                HOT.set(0);
            }
            let mut bounds = RECT::default();
            GetWindowRect(hwnd, &mut bounds);
            let move_window = !self.minimized()
                && (bounds.left, bounds.top, bounds.right, bounds.bottom)
                    != (x, y, x + width, y + height);
            let old = PAGE.replace(Some(page));
            let layout_changed = PAGE.with_borrow(|slot| {
                let page = slot.as_ref().unwrap();
                let layout_changed = move_window
                    || old
                        .as_ref()
                        .is_none_or(|p| p.scale != page.scale || p.areas != page.areas);
                self.sync_controls(page, old.as_ref().map(|p| &p.view), scroll, layout_changed);
                layout_changed
            });
            if layout_changed {
                SetScrollInfo(hwnd, SB_VERT, &info, 0);
                if move_window {
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        x,
                        y,
                        width,
                        height,
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOREDRAW,
                    );
                }
                self.place_children();
            }
            if let Some(id) = restore_focus {
                self.focus(id);
            }
        }
    }

    fn sync_controls(
        &self,
        page: &Page,
        previous: Option<&View>,
        scroll: i32,
        layout_changed: bool,
    ) {
        for (id, &child) in self.controls.iter().enumerate().skip(1) {
            let label = page.view.label(id);
            if previous.is_none_or(|v| v.label(id) != label) {
                unsafe { SetWindowTextW(child, wide(&label).as_ptr()) };
                if !layout_changed && page.view.managing && (CHANGE..STATUS).contains(&id) {
                    let mut rect = page.action_caption(id).pixels(page.scale);
                    rect.top -= scroll;
                    rect.bottom -= scroll;
                    unsafe { InvalidateRect(self.hwnd, &rect, 0) };
                }
            }
            if let Some(on) = page.view.checked(id)
                && previous.and_then(|v| v.checked(id)) != Some(on)
            {
                unsafe { SendMessageW(child, BM_SETCHECK, on as usize, 0) };
                if !layout_changed && id < MODE {
                    unsafe { InvalidateRect(self.controls[ROW + id - SWITCH], null(), 0) };
                }
            }
        }
    }

    fn place_children(&self) {
        let scroll = scroll_info(self.hwnd).nPos;
        PAGE.with_borrow(|slot| {
            let page = slot.as_ref().unwrap();
            let top = (CONTENT_TOP * page.scale).round() as i32;
            for id in 1..COUNT {
                let bounds = page.areas[id].pixels(page.scale);
                let width = bounds.right - bounds.left;
                let height = bounds.bottom - bounds.top;
                let y = if pinned(id) {
                    bounds.top
                } else {
                    bounds.top - scroll
                };
                let clip = if pinned(id) {
                    0
                } else {
                    (top - y).clamp(0, height)
                };
                let show = if height > 0 {
                    SWP_SHOWWINDOW
                } else {
                    SWP_HIDEWINDOW
                };
                unsafe {
                    if clip > 0 {
                        let region = CreateRectRgn(0, clip, width, height);
                        if !region.is_null() {
                            if SetWindowRgn(self.controls[id], region, 0) != 0 {
                                self.clipped[id].set(true);
                            } else {
                                DeleteObject(region);
                            }
                        }
                    } else if self.clipped[id].replace(false) {
                        SetWindowRgn(self.controls[id], null_mut(), 0);
                    }
                    SetWindowPos(
                        self.controls[id],
                        null_mut(),
                        bounds.left,
                        y,
                        width,
                        height,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW | show,
                    );
                }
            }
        });
        redraw(self.hwnd);
    }

    pub fn update(&self, view: &View) {
        if PAGE.with_borrow(|p| p.as_ref().is_some_and(|p| p.view != *view)) {
            self.arrange(view.clone(), Some(self.position()));
        }
    }

    fn scroll(&self, w: WPARAM, wheel: bool) {
        let info = scroll_info(self.hwnd);
        if info.nMax < info.nPage as i32 {
            return;
        }
        let line = unsafe { GetDpiForWindow(self.hwnd) } as i32 / 3;
        let pos = if wheel {
            info.nPos - (w >> 16) as i16 as i32 * line * 2 / WHEEL_DELTA as i32
        } else {
            match (w & 65535) as i32 {
                SB_LINEUP => info.nPos - line,
                SB_LINEDOWN => info.nPos + line,
                SB_PAGEUP => info.nPos - info.nPage as i32,
                SB_PAGEDOWN => info.nPos + info.nPage as i32,
                SB_THUMBTRACK | SB_THUMBPOSITION => info.nTrackPos,
                SB_TOP => 0,
                SB_BOTTOM => info.nMax,
                _ => return,
            }
        };
        self.set_scroll(pos);
    }

    fn set_scroll(&self, pos: i32) {
        let info = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_POS,
            nPos: pos,
            ..Default::default()
        };
        unsafe {
            SetScrollInfo(self.hwnd, SB_VERT, &info, 1);
        }
        self.place_children();
    }

    fn focus(&self, id: usize) {
        let info = scroll_info(self.hwnd);
        if !pinned(id) && info.nMax >= info.nPage as i32 && info.nPage > 0 {
            let (rect, top) = PAGE.with_borrow(|slot| {
                let page = slot.as_ref().unwrap();
                (
                    page.focus_area(id).pixels(page.scale),
                    (CONTENT_TOP * page.scale).round() as i32,
                )
            });
            if rect.top < info.nPos + top {
                self.set_scroll(rect.top - top);
            } else if rect.bottom > info.nPos + info.nPage as i32 {
                self.set_scroll(rect.bottom - info.nPage as i32);
            }
        }
        unsafe {
            SetFocus(self.controls[id]);
        }
    }

    pub fn has_target(&self, msg: &MSG) -> bool {
        self.hwnd == msg.hwnd || self.controls[1..].contains(&msg.hwnd)
    }

    fn click(&self, id: usize, view: &View) -> Event {
        if !self.visible(id) {
            return Event::Handled;
        }
        match id {
            MINIMIZE => {
                unsafe {
                    ShowWindow(self.hwnd, SW_MINIMIZE);
                }
                Event::Cancel
            }
            HIDE | TRAY => Event::Hide,
            UPDATE => Event::Update,
            MANAGE => Event::Manage,
            CHANGE..STATUS => {
                let action = Action::ALL[id - CHANGE];
                if view.settings.present[id - CHANGE] {
                    Event::Remove(action)
                } else {
                    Event::Add(action)
                }
            }
            ROW..SWITCH => Event::Record(Action::ALL[id - ROW]),
            SWITCH..MODE => Event::Toggle(Action::ALL[id - SWITCH]),
            MODE..TRAY => Event::Mode(Startup::ALL[id - MODE]),
            _ => Event::Handled,
        }
    }

    fn visible(&self, id: usize) -> bool {
        PAGE.with_borrow(|slot| {
            slot.as_ref()
                .and_then(|page| page.areas.get(id))
                .is_some_and(|area| area.height > 0.)
        })
    }

    fn special(&self, id: usize, l: LPARAM) -> Event {
        if !(ROW..SWITCH).contains(&id) || !self.visible(id) {
            return Event::Handled;
        }
        let mut menu = Menu::new();
        for (i, key) in SPECIAL.iter().enumerate() {
            if matches!(i, 5 | 8) {
                menu.separator();
            }
            menu.add(i + 1, &Shortcut::new(0, *key).key_name(true), false);
        }
        let p = if l == -1 {
            let mut rect = RECT::default();
            unsafe {
                GetWindowRect(self.controls[id], &mut rect);
            }
            POINT {
                x: rect.left + 24,
                y: rect.bottom,
            }
        } else {
            point(l)
        };
        let choice = menu.show(self.hwnd, Some(p));
        if choice == 0 {
            return Event::Cancel;
        }
        let key = Shortcut::new(0, SPECIAL[choice - 1]);
        Event::Special(Action::ALL[id - ROW], key)
    }

    pub fn event(&self, msg: &MSG, view: &View) -> Option<Event> {
        if !self.has_target(msg) {
            return None;
        }
        let w = msg.wParam;
        let l = msg.lParam;
        let event = match msg.message {
            CLICK => self.click(w, view),
            BLUR => Event::Cancel,
            RESTORED => {
                if !self.minimized() {
                    self.arrange(view.clone(), Some(self.position()));
                }
                Event::Handled
            }
            CONTEXT => self.special(w, l),
            RESCALE => {
                self.arrange(
                    view.clone(),
                    Some(POINT {
                        x: w as i32,
                        y: l as i32,
                    }),
                );
                Event::Handled
            }
            SCROLL => {
                self.scroll(w, l == WM_MOUSEWHEEL as isize);
                Event::Handled
            }
            WM_KEYDOWN => {
                let id = self
                    .controls
                    .iter()
                    .position(|&hwnd| hwnd == msg.hwnd)
                    .unwrap_or(0);
                let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
                match w as u16 {
                    VK_TAB => {
                        let order = view.tab_order();
                        let pos = order.iter().position(|&i| i == id);
                        let index = if shift {
                            pos.unwrap_or(0) + order.len() - 1
                        } else {
                            pos.map_or(0, |p| p + 1)
                        };
                        KEYBOARD.set(true);
                        self.focus(order[index % order.len()]);
                        Event::Handled
                    }
                    VK_UP | VK_DOWN if view.managing && (MANAGE..STATUS).contains(&id) => {
                        let count = Action::ALL.len();
                        let next = match (id, w as u16) {
                            (MANAGE, VK_DOWN) => 0,
                            (MANAGE, _) => count - 1,
                            (_, VK_DOWN) => (id - CHANGE + 1) % count,
                            _ => (id - CHANGE + count - 1) % count,
                        };
                        KEYBOARD.set(true);
                        self.focus(CHANGE + next);
                        Event::Handled
                    }
                    VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN if (MODE..TRAY).contains(&id) => {
                        let offset = if matches!(w as u16, VK_LEFT | VK_UP) {
                            2
                        } else {
                            1
                        };
                        let new = MODE + (id - MODE + offset) % 3;
                        KEYBOARD.set(true);
                        self.focus(new);
                        self.click(new, view)
                    }
                    VK_RETURN if l & (1 << 30) == 0 => self.click(id, view),
                    VK_ESCAPE if view.managing => Event::Cancel,
                    VK_ESCAPE => Event::Hide,
                    VK_F10 if shift => self.special(id, -1),
                    _ => return None,
                }
            }
            _ => return None,
        };
        Some(event)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
        PAGE.replace(None);
        HOT.set(0);
        KEYBOARD.set(false);
        MINIMIZED.set(false);
    }
}
