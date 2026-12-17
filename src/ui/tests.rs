use super::*;
use windows_sys::Win32::Graphics::GdiPlus as gp;
use windows_sys::core::GUID;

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

#[test]
fn native_controls_and_errors() {
    let mut view = sample();
    let window = Window::new(view.clone(), None).unwrap();
    let clicked = |id: usize| unsafe {
        SendMessageW(window.controls[id], BM_CLICK, 0, 0);
        let mut msg = MSG::default();
        assert_ne!(
            PeekMessageW(&mut msg, window.hwnd, CLICK, CLICK, PM_REMOVE),
            0
        );
        window.event(&msg, &view).unwrap()
    };
    for (i, action) in Action::ALL.into_iter().enumerate() {
        assert!(matches!(clicked(ROW + i), Event::Record(a) if a == action));
        assert!(matches!(clicked(SWITCH + i), Event::Toggle(a) if a == action));
        assert!(view.label(SWITCH + i).contains(action.label()));
        let enter = MSG {
            hwnd: window.controls[SWITCH + i],
            message: WM_KEYDOWN,
            wParam: VK_RETURN as usize,
            ..Default::default()
        };
        assert!(matches!(window.event(&enter, &view), Some(Event::Toggle(a)) if a == action));
    }
    assert!(matches!(clicked(MODE + 1), Event::Mode(Startup::Windows)));
    assert!(matches!(clicked(TRAY), Event::Hide));
    let height = || PAGE.with_borrow(|p| p.as_ref().unwrap().height);
    let initial = height();
    assert_eq!(initial, 602.);
    view.settings.enabled = [true, false, false, true];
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
    snapshot("main-2x", standard, 2., 504.);
    view.settings.enabled = [true, false, true, false];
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
