use super::*;
use windows_sys::Win32::Graphics::GdiPlus as gp;
use windows_sys::core::GUID;

fn show_in_background(window: &Window) {
    unsafe {
        SetWindowPos(
            window.hwnd,
            HWND_BOTTOM,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
    }
}

#[test]
#[ignore = "Checks taskbar restore on an interactive Windows desktop"]
fn rapid_restore_repaints_background_and_shortcuts() {
    let mut view = View::default();
    let window = Window::new(view.clone(), None).unwrap();
    show_in_background(&window);
    unsafe {
        let scale = GetDpiForWindow(window.hwnd) as f32 / 96.;
        let drain = |view: &View| {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if window.event(&msg, view).is_none() {
                    DispatchMessageW(&msg);
                }
            }
        };
        let sample = || {
            [0, ROW, ROW + 1, ROW + 2, ROW + 3, SWITCH, MODE, TRAY].map(|id| {
                let hwnd = if id == 0 {
                    window.hwnd
                } else {
                    window.controls[id]
                };
                let dc = GetDC(hwnd);
                let mut rect = RECT::default();
                GetClientRect(hwnd, &mut rect);
                let (x, y) = match id {
                    0 => (rect.right / 2, 14),
                    ROW..SWITCH => (rect.right - (62. * scale) as i32, (20. * scale) as i32),
                    _ => (rect.right / 2, rect.bottom / 6),
                };
                let pixel = GetPixel(dc, x, y);
                ReleaseDC(hwnd, dc);
                pixel
            })
        };
        let height = || {
            let mut rect = RECT::default();
            GetClientRect(window.hwnd, &mut rect);
            rect.bottom
        };
        drain(&view);
        let expected = sample();
        let initial_height = height();
        assert_eq!(expected[0], draw::BACKGROUND);
        assert_eq!(expected[1..5], [draw::CAP; 4]);
        for i in 0..20 {
            ShowWindow(window.hwnd, SW_SHOWMINNOACTIVE);
            assert!(window.minimized());
            if i % 2 == 0 {
                drain(&view);
            }
            ShowWindow(window.hwnd, SW_SHOWNOACTIVATE);
            assert!(!window.minimized());
            assert_eq!(sample(), expected, "restore {i}");
        }
        view.managing = true;
        window.update(&view);
        ShowWindow(window.hwnd, SW_SHOWMINNOACTIVE);
        view.managing = false;
        window.update(&view);
        ShowWindow(window.hwnd, SW_SHOWNOACTIVATE);
        drain(&view);
        assert_eq!(height(), initial_height);
        assert_eq!(sample(), expected);
    }
}

#[test]
#[ignore = "Checks painting on an interactive Windows desktop"]
fn repaint_keeps_dark_controls_and_updates_only_changed_rows() {
    let mut view = View::default();
    let window = Window::new(view.clone(), None).unwrap();
    show_in_background(&window);
    unsafe {
        let flush = || {
            RedrawWindow(
                window.hwnd,
                null(),
                null_mut(),
                RDW_ALLCHILDREN | RDW_UPDATENOW,
            );
        };
        let pending = || {
            let mut dirty = RECT::default();
            if GetUpdateRect(window.hwnd, &mut dirty, 0) != 0 {
                let row_height = PAGE.with_borrow(|p| {
                    let p = p.as_ref().unwrap();
                    p.areas[..STATUS]
                        .iter()
                        .map(|a| (a.height * p.scale).ceil() as i32)
                        .max()
                        .unwrap()
                });
                assert!(dirty.bottom - dirty.top <= row_height);
            }
            (1..COUNT)
                .filter(|&id| GetUpdateRect(window.controls[id], null_mut(), 0) != 0)
                .collect::<Vec<_>>()
        };
        let sample = |id: usize| {
            let hwnd = window.controls[id];
            let dc = GetDC(hwnd);
            let mut r = RECT::default();
            GetClientRect(hwnd, &mut r);
            let pixel = GetPixel(dc, r.right / 2, r.bottom / 6);
            ReleaseDC(hwnd, dc);
            assert_ne!(pixel, CLR_INVALID);
            pixel
        };
        flush();
        let background = sample(ROW);
        assert_eq!(background, draw::PANEL);
        for action in [Some(Action::Like), None] {
            view.recording = action;
            window.update(&view);
            assert_eq!(sample(ROW), background);
            let mut name = [0u16; 256];
            let len = GetWindowTextW(window.controls[ROW], name.as_mut_ptr(), name.len() as i32);
            assert_eq!(
                String::from_utf16_lossy(&name[..len as usize]),
                view.label(ROW)
            );
            assert_eq!(pending(), [ROW]);
            flush();
        }
        view.settings.enabled[1] = false;
        window.update(&view);
        assert_eq!(pending(), [ROW + 1, SWITCH + 1]);
        flush();
        view.mode = Startup::Windows;
        window.update(&view);
        assert_eq!(pending(), [MODE, MODE + 1]);
        flush();
        view.managing = true;
        window.update(&view);
        flush();
        let before = sample(CHANGE);
        view.settings.present[0] = false;
        window.update(&view);
        assert_eq!(sample(CHANGE), before);
        assert_eq!(pending(), [CHANGE]);
        flush();
        assert!(pending().is_empty());
    }
}

#[test]
#[ignore = "Checks process-wide resource counts in isolation"]
fn repeat_open() {
    use windows_sys::Win32::System::Threading::{
        GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources, GetProcessHandleCount,
    };
    fn counts() -> [u32; 3] {
        unsafe {
            let process = GetCurrentProcess();
            let mut handles = 0;
            assert_ne!(GetProcessHandleCount(process, &mut handles), 0);
            [
                GetGuiResources(process, GR_GDIOBJECTS),
                GetGuiResources(process, GR_USEROBJECTS),
                handles,
            ]
        }
    }
    fn cycle() {
        let window = Window::new(sample(), None).unwrap();
        window.update(&View {
            managing: true,
            ..View::default()
        });
        window.update(&View::default());
        drop(window);
        unsafe {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&message);
            }
        }
    }
    for _ in 0..5 {
        cycle();
    }
    let before = counts();
    for _ in 0..100 {
        cycle();
    }
    let after = counts();
    println!("GDI, USER, handles before {before:?} after {after:?}");
    for (first, last) in before.into_iter().zip(after) {
        assert!(last <= first + 2);
    }
}

fn sample() -> View {
    let mut view = View {
        mode: Startup::WithMusic,
        connected: true,
        ..Default::default()
    };
    view.settings.keys[1] = Shortcut::new(0, VK_NUMPAD0);
    view.settings.keys[3] = Shortcut::new(0, VK_RIGHT);
    view
}

fn click(window: &Window, view: &View, id: usize) -> Event {
    unsafe {
        SendMessageW(window.controls[id], BM_CLICK, 0, 0);
        let mut msg = MSG::default();
        assert_ne!(
            PeekMessageW(&mut msg, window.hwnd, CLICK, CLICK, PM_REMOVE),
            0
        );
        window.event(&msg, view).unwrap()
    }
}

#[test]
fn update_replaces_the_version_and_is_keyboard_accessible() {
    let mut view = View::default();
    let window = Window::new(view.clone(), None).unwrap();
    let area = |id| PAGE.with_borrow(|slot| slot.as_ref().unwrap().areas[id]);
    let version = area(VERSION);
    assert!(window.visible(VERSION));
    assert_eq!(
        view.label(VERSION),
        concat!("Версия ", env!("CARGO_PKG_VERSION"))
    );
    assert!(!window.visible(UPDATE));
    assert!(!view.tab_order().contains(&UPDATE));
    assert!(matches!(window.click(UPDATE, &view), Event::Handled));

    view.update_available = true;
    window.update(&view);
    assert!(!window.visible(VERSION));
    assert_eq!(area(UPDATE), version);
    assert_eq!(view.label(UPDATE), "Обновить");
    assert!(view.tab_order().ends_with(&[MODE, UPDATE, TRAY]));
    assert!(matches!(click(&window, &view, UPDATE), Event::Update));
    let enter = MSG {
        hwnd: window.controls[UPDATE],
        message: WM_KEYDOWN,
        wParam: VK_RETURN as usize,
        ..Default::default()
    };
    assert!(matches!(window.event(&enter, &view), Some(Event::Update)));

    view.managing = true;
    window.update(&view);
    assert!(!window.visible(UPDATE));
    assert!(!window.visible(VERSION));
    assert!(!view.tab_order().contains(&UPDATE));
}

#[test]
fn footer_keeps_its_position_when_the_player_status_changes() {
    let screen = unsafe { GetDC(null_mut()) };
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        for width in [320., 504.] {
            let mut view = View {
                update_available: true,
                ..View::default()
            };
            let footer = |view| {
                let page = Page::new(screen, scale, width, view);
                let [update, status, tray] = [UPDATE, STATUS, TRAY].map(|id| page.areas[id]);
                assert!(update.x + update.width < tray.x);
                assert!(
                    status.y + status.height <= update.y
                        || (update.x + update.width < status.x && status.x + status.width < tray.x)
                );
                (update, tray, page.height)
            };
            let initial = footer(view.clone());
            view.connected = true;
            assert_eq!(footer(view.clone()), initial);
            view.settings.enabled.fill(false);
            assert_eq!(footer(view), initial);
        }
    }
    unsafe { ReleaseDC(null_mut(), screen) };
}

#[test]
fn action_buttons_follow_the_current_list_and_keyboard_order() {
    let mut view = View::default();
    let window = Window::new(view.clone(), None).unwrap();
    assert!(matches!(click(&window, &view, MANAGE), Event::Manage));
    assert!(view.label(MANAGE).contains("Изменить"));
    view.managing = true;
    view.settings.present.fill(true);
    window.update(&view);
    assert!(!window.visible(TRAY));
    assert!(!window.visible(MODE));
    assert!(!view.tab_order().contains(&MODE));
    let height = || PAGE.with_borrow(|p| p.as_ref().unwrap().height);
    let full = height();
    for action in Action::ALL {
        let i = action as usize;
        assert!(!window.visible(ROW + i));
        assert!(!window.visible(SWITCH + i));
        assert!(window.visible(CHANGE + i));
        assert!(view.label(CHANGE + i).contains(action.label()));
        assert!(view.label(CHANGE + i).starts_with("Удалить"));
        assert!(matches!(click(&window, &view, CHANGE + i), Event::Remove(a) if a == action));
        view.settings.present[i] = false;
        window.update(&view);
        assert_eq!(height(), full);
        assert!(view.label(CHANGE + i).starts_with("Добавить"));
        assert!(matches!(click(&window, &view, CHANGE + i), Event::Add(a) if a == action));
    }
    let escape = MSG {
        hwnd: window.controls[CHANGE],
        message: WM_KEYDOWN,
        wParam: VK_ESCAPE as usize,
        ..Default::default()
    };
    assert!(matches!(window.event(&escape, &view), Some(Event::Cancel)));
    assert!(matches!(click(&window, &view, MANAGE), Event::Manage));
    view.managing = false;
    window.update(&view);
    assert!(height() < full);
    assert_eq!(view.tab_order(), [MINIMIZE, HIDE, MANAGE, MODE, TRAY]);
    assert!(!window.visible(CHANGE));
    assert!(matches!(window.click(ROW, &view), Event::Handled));
    assert!(matches!(window.click(SWITCH, &view), Event::Handled));
    assert!(matches!(window.click(CHANGE, &view), Event::Handled));
    view.settings.present[..4].copy_from_slice(&[false, true, false, true]);
    window.update(&view);
    assert_eq!(
        view.tab_order(),
        [
            MINIMIZE,
            HIDE,
            MANAGE,
            ROW + 1,
            SWITCH + 1,
            ROW + 3,
            SWITCH + 3,
            MODE,
            TRAY
        ]
    );
    assert!(matches!(
        click(&window, &view, ROW + 3),
        Event::Record(Action::Next)
    ));
    assert!(matches!(
        click(&window, &view, SWITCH + 1),
        Event::Toggle(Action::Dislike)
    ));
    PAGE.with_borrow(|p| {
        let areas = &p.as_ref().unwrap().areas;
        assert_eq!(areas[ROW + 1].y, 128.);
        assert_eq!(
            areas[ROW + 3].y,
            areas[ROW + 1].y + areas[ROW + 1].height + 1.
        );
    });
}

#[test]
fn arrows_wrap_in_the_action_list_and_escape_returns_focus_to_the_pencil() {
    let mut view = View {
        managing: true,
        ..View::default()
    };
    let window = Window::new(view.clone(), None).unwrap();
    let press = |id: usize, key: u16| {
        let message = MSG {
            hwnd: window.controls[id],
            message: WM_KEYDOWN,
            wParam: key as usize,
            ..Default::default()
        };
        window.event(&message, &view).unwrap()
    };
    let last = CHANGE + Action::ALL.len() - 1;
    for (from, key, to) in [
        (MANAGE, VK_DOWN, CHANGE),
        (CHANGE, VK_UP, last),
        (last, VK_DOWN, CHANGE),
    ] {
        assert!(matches!(press(from, key), Event::Handled));
        assert_eq!(unsafe { GetFocus() }, window.controls[to]);
    }
    assert!(matches!(
        press(CHANGE, VK_RETURN),
        Event::Remove(Action::Like)
    ));
    assert!(matches!(press(CHANGE, VK_ESCAPE), Event::Cancel));
    view.managing = false;
    window.update(&view);
    assert_eq!(unsafe { GetFocus() }, window.controls[MANAGE]);
}

#[test]
fn scrolling_keeps_the_editor_and_window_buttons_in_reach() {
    let mut view = View {
        managing: true,
        ..View::default()
    };
    let window = Window::new(view.clone(), None).unwrap();
    let scale = PAGE.with_borrow(|p| p.as_ref().unwrap().scale);
    let pixels = |n: f32| (n * scale).round() as i32;
    let bounds = |id: usize| {
        let mut rect = RECT::default();
        assert_ne!(unsafe { GetWindowRect(window.controls[id], &mut rect) }, 0);
        rect
    };
    let info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_PAGE,
        nPage: pixels(400.) as u32,
        ..Default::default()
    };
    unsafe { SetScrollInfo(window.hwnd, SB_VERT, &info, 0) };
    let header = || [MINIMIZE, HIDE, MANAGE].map(|id| bounds(id).top);
    let before = header();
    let first = bounds(CHANGE).top;
    window.set_scroll(pixels(30.));
    assert_eq!(header(), before);
    assert_eq!(bounds(CHANGE).top, first - pixels(30.));
    let mut region = RECT::default();
    assert_ne!(
        unsafe { GetWindowRgnBox(window.controls[CHANGE], &mut region) },
        0
    );
    assert!((region.top - pixels(24.)).abs() <= 1);
    window.focus(STATUS - 1);
    assert_eq!(header(), before);
    assert!(window.clipped[CHANGE].get());
    assert!(!window.clipped[STATUS - 1].get());
    window.focus(CHANGE);
    assert!(!window.clipped[CHANGE].get());
    window.focus(STATUS - 1);
    view.managing = false;
    window.update(&view);
    assert_eq!(scroll_info(window.hwnd).nPos, 0);
    assert!(window.clipped.iter().all(|c| !c.get()));
}

#[test]
fn shortcut_conflict_is_next_to_the_affected_action() {
    let mut view = View {
        managing: true,
        ..View::default()
    };
    view.settings.present.fill(true);
    let i = Action::VolumeDown as usize;
    view.settings.present[i] = false;
    let window = Window::new(view.clone(), None).unwrap();
    window.focus(CHANGE + i);
    view.managing = false;
    view.recording = Some(Action::VolumeDown);
    view.key_error = "Эти клавиши уже назначены другой команде. Выберите другие.".into();
    window.update(&view);
    assert_eq!(unsafe { GetFocus() }, window.controls[ROW + i]);
    let bottom = PAGE.with_borrow(|slot| {
        let page = slot.as_ref().unwrap();
        let row = page.areas[ROW + i];
        let focus = page.focus_area(ROW + i);
        assert!(focus.height > row.height);
        assert_eq!(focus.y + focus.height, page.areas[ROW + i + 1].y);
        focus.pixels(page.scale).bottom
    });
    let info = scroll_info(window.hwnd);
    assert!(bottom <= info.nPos + info.nPage as i32);
    view.key_error.clear();
    view.recording = None;
    window.update(&view);
    assert!(!window.visible(ROW + i));
    assert_eq!(unsafe { GetFocus() }, window.controls[MANAGE]);
}

#[test]
fn native_controls_and_errors() {
    let mut view = sample();
    let window = Window::new(view.clone(), None).unwrap();
    for action in view.settings.actions() {
        let i = action as usize;
        assert!(matches!(click(&window, &view, ROW + i), Event::Record(a) if a == action));
        assert!(matches!(click(&window, &view, SWITCH + i), Event::Toggle(a) if a == action));
        assert!(view.label(SWITCH + i).contains(action.label()));
        let enter = MSG {
            hwnd: window.controls[SWITCH + i],
            message: WM_KEYDOWN,
            wParam: VK_RETURN as usize,
            ..Default::default()
        };
        assert!(matches!(window.event(&enter, &view), Some(Event::Toggle(a)) if a == action));
    }
    assert!(matches!(
        click(&window, &view, MODE + 1),
        Event::Mode(Startup::Windows)
    ));
    assert!(matches!(click(&window, &view, TRAY), Event::Hide));
    let height = || PAGE.with_borrow(|p| p.as_ref().unwrap().height);
    let initial = height();
    assert_eq!(initial, 602.);
    view.settings.enabled[..4].copy_from_slice(&[true, false, false, true]);
    window.update(&view);
    for (i, enabled) in view.settings.enabled.into_iter().enumerate() {
        let checked = unsafe { SendMessageW(window.controls[SWITCH + i], BM_GETCHECK, 0, 0) };
        assert_eq!(checked != 0, enabled);
    }
    for mode in Startup::ALL {
        view.mode = mode;
        window.update(&view);
        assert_eq!(height(), initial);
        assert_eq!(
            unsafe { SendMessageW(window.controls[MODE + mode as usize], BM_GETCHECK, 0, 0) },
            1
        );
    }
    view.key_error = "Такое сочетание уже назначено.".to_string();
    window.update(&view);
    let error = height();
    assert!(error > initial);
    view.start_error = "Ошибка автозапуска.".to_string();
    window.update(&view);
    assert!(height() > error);
    window.update(&sample());
    assert_eq!(height(), initial);
    drop(window);
    assert!(PAGE.with_borrow(Option::is_none));
}

fn snapshot(name: &str, view: View, scale: f32, width: f32) {
    unsafe {
        let screen = GetDC(null_mut());
        let page = Page::new(screen, scale, width, view);
        let (w, h) = (
            (width * scale).round() as i32,
            (page.height * scale).round() as i32,
        );
        let canvas = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let original = SelectObject(canvas, bitmap);
        Canvas::render(canvas, w, h, &page.fonts, |c| page.background(c, 0.));
        for id in 1..COUNT {
            let rect = page.areas[id].pixels(scale);
            if rect.top == rect.bottom {
                continue;
            }
            assert!(rect.left >= 0 && rect.right <= w && rect.top >= 0 && rect.bottom <= h);
            SetViewportOrgEx(canvas, rect.left, rect.top, null_mut());
            Canvas::render(
                canvas,
                rect.right - rect.left,
                rect.bottom - rect.top,
                &page.fonts,
                |c| {
                    page.control(
                        c,
                        id,
                        false,
                        false,
                        page.view
                            .recording
                            .is_some_and(|action| id == ROW + action as usize),
                    )
                },
            );
        }
        SelectObject(canvas, original);
        let mut img = null_mut();
        assert_eq!(
            gp::GdipCreateBitmapFromHBITMAP(bitmap, null_mut(), &mut img),
            gp::Ok
        );
        let png = GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);
        let file = wide(&format!("artifacts/{name}.png"));
        assert_eq!(
            gp::GdipSaveImageToFile(img.cast(), file.as_ptr(), &png, null()),
            gp::Ok
        );
        gp::GdipDisposeImage(img.cast());
        DeleteObject(bitmap);
        DeleteDC(canvas);
        ReleaseDC(null_mut(), screen);
        println!("{name}: {w}x{h}");
    }
}

#[test]
#[ignore = "Renders PNG previews in artifacts"]
fn render() {
    std::fs::create_dir_all("artifacts").unwrap();
    let _graphics = Graphics::start().unwrap();
    let mut view = sample();
    snapshot("arrow", view.clone(), 1., 504.);
    snapshot("arrow-175", view.clone(), 1.75, 504.);
    snapshot("idle", View::default(), 1., 504.);
    let standard = View {
        connected: true,
        ..View::default()
    };
    snapshot("main", standard.clone(), 1., 504.);
    snapshot("main-2x", standard.clone(), 2., 504.);
    let mut update = standard.clone();
    update.update_available = true;
    snapshot("update", update.clone(), 1., 504.);
    snapshot("update-2x", update.clone(), 2., 504.);
    update.connected = false;
    snapshot("update-narrow", update.clone(), 1., 320.);
    update.settings.enabled.fill(false);
    snapshot("update-disabled", update, 1.75, 504.);
    let mut actions = standard;
    actions.managing = true;
    snapshot("actions", actions.clone(), 1., 504.);
    snapshot("actions-175", actions.clone(), 1.75, 504.);
    snapshot("actions-narrow", actions.clone(), 1., 320.);
    actions.settings.present.fill(true);
    snapshot("actions-full", actions.clone(), 1., 504.);
    actions.managing = false;
    snapshot("all-shortcuts", actions.clone(), 1., 504.);
    snapshot("all-narrow", actions.clone(), 1.25, 320.);
    actions.settings.present.fill(false);
    for action in [
        Action::PlayPause,
        Action::VolumeUp,
        Action::VolumeDown,
        Action::Mute,
    ] {
        actions.settings.present[action as usize] = true;
    }
    snapshot("playback", actions.clone(), 1., 504.);
    actions.settings.present.fill(false);
    actions.settings.present[..4].copy_from_slice(&[true, false, false, true]);
    snapshot("two", actions.clone(), 1., 504.);
    actions.settings.present.fill(false);
    snapshot("empty", actions.clone(), 1., 504.);
    snapshot("empty-narrow", actions.clone(), 1., 320.);
    actions.recording = Some(Action::Previous);
    actions.key_error = "Эти клавиши уже назначены другой команде. Выберите другие.".into();
    snapshot("reassign", actions, 1., 504.);
    view.settings.enabled[..4].copy_from_slice(&[true, false, true, false]);
    snapshot("mixed", view.clone(), 1., 504.);
    view.settings.enabled.fill(false);
    snapshot("disabled", view.clone(), 1., 504.);
    view.settings.enabled.fill(true);
    view.recording = Some(Action::Like);
    snapshot("capture", view.clone(), 1., 504.);
    view.key_error = "Эти клавиши уже назначены другой команде. Выберите другие.".to_owned();
    snapshot("duplicate", view.clone(), 1., 375.);
    view.recording = Some(Action::Previous);
    view.key_error.clear();
    snapshot("previous", view.clone(), 1., 504.);
    view.recording = None;
    view.settings.keys[0] = Shortcut::new(15, VK_MEDIA_PLAY_PAUSE);
    snapshot("narrow", view.clone(), 1., 320.);
    snapshot("long", view, 1.25, 504.);
}
