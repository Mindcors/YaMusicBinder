use super::draw::*;
use crate::hotkeys::{Action, ActionMap, Shortcut};
use crate::settings::{Settings, Startup};
use crate::update;
use windows_sys::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT, DT_WORDBREAK, HDC};

pub const MINIMIZE: usize = 1;
pub const HIDE: usize = 2;
pub const ROW: usize = 3;
pub const SWITCH: usize = ROW + Action::ALL.len();
pub const MODE: usize = SWITCH + Action::ALL.len();
pub const TRAY: usize = MODE + Startup::ALL.len();
pub const UPDATE: usize = TRAY + 1;
pub const MANAGE: usize = UPDATE + 1;
pub const CHANGE: usize = MANAGE + 1;
pub const STATUS: usize = CHANGE + Action::ALL.len();
pub const VERSION: usize = STATUS + 1;
const KEY_ERROR: usize = VERSION + 1;
const START_ERROR: usize = KEY_ERROR + 1;
const HEADING: usize = START_ERROR + 1;
const START: usize = HEADING + 1;
const EMPTY: usize = START + 1;
pub const COUNT: usize = EMPTY + 1;
pub const CONTENT_TOP: f32 = 124.;
const STATUS_ICON_WIDTH: f32 = 28.;

pub fn pinned(id: usize) -> bool {
    matches!(id, MINIMIZE | HIDE | HEADING | MANAGE)
}

#[derive(Clone, Default, PartialEq)]
pub struct View {
    pub settings: Settings,
    pub recording: Option<Action>,
    pub managing: bool,
    pub connected: bool,
    pub update_available: bool,
    pub mode: Startup,
    pub key_error: String,
    pub start_error: String,
}

impl View {
    pub fn tab_order(&self) -> Vec<usize> {
        let mut order = vec![MINIMIZE, HIDE, MANAGE];
        if self.managing {
            order.extend(CHANGE..STATUS);
        } else {
            for action in self.settings.actions() {
                order.extend([ROW + action as usize, SWITCH + action as usize]);
            }
            order.push(MODE + self.mode as usize);
            if self.update_available {
                order.push(UPDATE);
            }
            order.push(TRAY);
        }
        order
    }

    fn change_label(&self, index: usize) -> &'static str {
        if self.settings.present[index] {
            "Удалить"
        } else {
            "Добавить"
        }
    }

    fn status(&self) -> &'static str {
        if !self.settings.any_enabled() {
            "Горячие клавиши выключены"
        } else if self.connected {
            "Яндекс Музыка запущена"
        } else {
            "Яндекс Музыка не запущена"
        }
    }

    pub fn checked(&self, id: usize) -> Option<bool> {
        match id {
            SWITCH..MODE => Some(self.settings.enabled[id - SWITCH]),
            MODE..TRAY => Some(id == MODE + self.mode as usize),
            _ => None,
        }
    }

    pub fn label(&self, id: usize) -> String {
        match id {
            MINIMIZE => "Свернуть",
            HIDE => "Скрыть в трей",
            HEADING if self.managing => "Действия",
            HEADING => "Горячие клавиши",
            MANAGE if self.managing => "Готово",
            MANAGE => "Изменить список действий",
            CHANGE..STATUS => {
                let i = id - CHANGE;
                return format!(
                    "{} действие «{}»",
                    self.change_label(i),
                    Action::ALL[i].label()
                );
            }
            EMPTY => "Нажмите на карандаш, чтобы добавить действие",
            SWITCH..MODE => {
                let action = Action::ALL[id - SWITCH];
                return format!("Горячие клавиши для команды «{}»", action.label());
            }
            ROW..SWITCH => {
                let action = Action::ALL[id - ROW];
                return if self.recording == Some(action) {
                    format!(
                        "Нажмите клавишу для команды «{}». Esc для отмены.",
                        action.label()
                    )
                } else {
                    format!(
                        "Изменить клавиши для команды «{}», {}",
                        action.label(),
                        self.settings.keys[id - ROW]
                    )
                };
            }
            MODE..TRAY => Startup::ALL[id - MODE].label(),
            TRAY => "В трей",
            UPDATE => "Обновить",
            VERSION => return format!("Версия {}", update::VERSION),
            STATUS => self.status(),
            KEY_ERROR => &self.key_error,
            START_ERROR => &self.start_error,
            START => "Запуск",
            _ => "",
        }
        .to_owned()
    }
}

struct Row {
    caps: Vec<(String, Area)>,
    stacked: bool,
    height: f32,
}

impl Row {
    fn new(dc: HDC, fonts: &Fonts, width: f32, action: Action, key: Shortcut) -> Self {
        let mut caps: Vec<_> = key
            .caps()
            .into_iter()
            .map(|text| {
                let width = (fonts.width(dc, Face::Strong, &text) + 16.).max(32.);
                (text, Area::new(0., 0., width, 34.))
            })
            .collect();
        let label = fonts.width(dc, Face::Body, action.label());
        let keys = caps.iter().map(|v| v.1.width + 6.).sum::<f32>() - 6.;
        let stacked = width < 360. || 50. + label + 12. + keys + 46. > width;
        let mut x = if stacked { 14. } else { width - 46. - keys };
        let mut y = if stacked { 46. } else { 15. };
        for (_, rect) in &mut caps {
            if stacked && x + rect.width > width - 46. {
                x = 14.;
                y += 40.;
            }
            rect.x = x;
            rect.y = y;
            x += rect.width + 6.;
        }
        let height = if stacked { y + 46. } else { 64. };
        Self {
            caps,
            stacked,
            height,
        }
    }
}

pub struct Page {
    pub view: View,
    pub fonts: Fonts,
    pub scale: f32,
    pub width: f32,
    pub height: f32,
    pub areas: [Area; COUNT],
    rows: ActionMap<Option<Row>>,
    commands: Area,
    startup: Area,
}

impl Page {
    pub fn new(dc: HDC, scale: f32, width: f32, view: View) -> Self {
        let fonts = Fonts::new(scale);
        let mut areas = [Area::default(); COUNT];
        areas[MINIMIZE] = Area::new(width - 92., 4., 44., 44.);
        areas[HIDE] = Area::new(width - 48., 4., 44., 44.);
        let inner = width - 48.;
        let manage_width = if view.managing { 88. } else { 44. };
        areas[HEADING] = Area::new(24., 64., inner - manage_width - 8., 44.);
        areas[MANAGE] = Area::new(width - 24. - manage_width, 64., manage_width, 44.);
        let mut y = CONTENT_TOP + 4.;
        let rows = Action::ALL.map(|action| {
            let i = action as usize;
            if view.managing {
                let w = if width < 404. { 44. } else { 118. };
                areas[CHANGE + i] = Area::new(width - 34. - w, y + 2., w, 44.);
                y += 49.;
                return None;
            }
            let present = view.settings.present[i];
            if !present && view.recording != Some(action) {
                return None;
            }
            let row_width = inner - 8. - if present { 64. } else { 0. };
            let row = Row::new(dc, &fonts, row_width, action, view.settings.keys[i]);
            areas[ROW + i] = Area::new(28., y, row_width, row.height);
            if present {
                let top = if row.stacked { 2. } else { 10. };
                areas[SWITCH + i] = Area::new(28. + row_width, y + top, 64., 44.);
            }
            y += row.height + 1.;
            if view.recording == Some(action) && !view.key_error.is_empty() {
                let width = inner - 40.;
                let height = fonts.height(dc, &view.key_error, width);
                areas[KEY_ERROR] = Area::new(44., y + 4., width, height);
                y += height + 12.;
            }
            Some(row)
        });
        if !view.managing && rows.iter().all(Option::is_none) {
            areas[EMPTY] = Area::new(28., y, inner - 8., 64.);
            y += 65.;
        }
        y += 3.;
        let commands = Area::new(24., CONTENT_TOP, inner, y - CONTENT_TOP);
        let error = |y: &mut f32, message: &str| {
            if message.is_empty() {
                return Area::default();
            }
            *y += 8.;
            let h = fonts.height(dc, message, inner);
            let area = Area::new(24., *y, inner, h);
            *y += h;
            area
        };
        if areas[KEY_ERROR].height == 0. {
            areas[KEY_ERROR] = error(&mut y, &view.key_error);
        }
        if view.managing {
            return Self {
                view,
                fonts,
                scale,
                width,
                height: y + 24.,
                areas,
                rows,
                commands,
                startup: Area::default(),
            };
        }
        y += 24.;
        areas[START] = Area::new(24., y, inner, 27.);
        y += 39.;
        let segment_height = if width < 404. { 54. } else { 44. };
        let startup = Area::new(24., y, inner, segment_height + 8.);
        let mut x = 28.;
        for (i, ratio) in [1., 1.15, 1.65].into_iter().enumerate() {
            let w = (inner - 8.) * ratio / 3.8;
            areas[MODE + i] = Area::new(x, y + 4., w, segment_height);
            x += w;
        }
        y += startup.height;
        areas[START_ERROR] = error(&mut y, &view.start_error);
        let left = if view.update_available {
            UPDATE
        } else {
            VERSION
        };
        let left_width = 96.;
        let tray_width = 109.;
        let middle = inner - left_width - tray_width;
        let inline = middle >= 244.;
        let status_width = (fonts.width(dc, Face::Small, view.status()) + STATUS_ICON_WIDTH + 2.)
            .min(if inline { middle - 16. } else { inner });
        let h = fonts
            .height(dc, view.status(), status_width - STATUS_ICON_WIDTH)
            .max(24.);
        if inline {
            y += 28.;
            let x = 24. + left_width + (middle - status_width) / 2.;
            areas[STATUS] = Area::new(x, y + (44. - h) / 2., status_width, h);
        } else {
            y += 16.;
            areas[STATUS] = Area::new((width - status_width) / 2., y, status_width, h);
            y += h + 16.;
        }
        areas[left] = Area::new(24., y, left_width, 44.);
        areas[TRAY] = Area::new(width - 24. - tray_width, y, tray_width, 44.);
        let height = y + 44. + 24.;
        Self {
            view,
            fonts,
            scale,
            width,
            height,
            areas,
            rows,
            commands,
            startup,
        }
    }

    pub fn focus_area(&self, id: usize) -> Area {
        let mut area = self.areas[id];
        let warning = self.areas[KEY_ERROR];
        if warning.height > 0. && self.view.recording.is_some_and(|a| id == ROW + a as usize) {
            area.height = warning.y + warning.height + 8. - area.y;
        }
        area
    }

    pub fn action_caption(&self, id: usize) -> Area {
        let button = self.areas[id];
        Area::new(42., button.y, button.x - 42., button.height)
    }

    pub fn background(&self, c: &Canvas<'_>, scroll: f32) {
        c.clear(BACKGROUND);
        for (panel, radius) in [(self.commands, 16.), (self.startup, 14.)] {
            if panel.height == 0. {
                continue;
            }
            c.rect(
                Area {
                    y: panel.y - scroll,
                    ..panel
                },
                radius,
                PANEL,
            );
        }
        for action in Action::ALL {
            let i = action as usize;
            let y = if self.view.managing {
                let caption = self.action_caption(CHANGE + i);
                let top = caption.y - scroll;
                let present = self.view.settings.present[i];
                icon(c, action, caption.x, top + 10., present);
                c.text(
                    action.label(),
                    Area::new(caption.x + 36., top, caption.width - 36., caption.height),
                    Face::Body,
                    if present { TEXT } else { MUTED },
                    DT_LEFT,
                );
                caption.y - 2.
            } else {
                self.areas[ROW + i].y
            };
            if y > self.commands.y + 4. {
                c.rect(
                    Area::new(44., y - scroll - 1., self.width - 88., 1.),
                    0.,
                    CAP,
                );
            }
        }
        if scroll > 0. {
            c.rect(Area::new(0., 0., self.width, CONTENT_TOP), 0., BACKGROUND);
        }
        let y = 14.;
        c.circle(24., y, 24., ACCENT);
        for (i, (a, b)) in [(12., 15.), (8., 17.), (5., 19.), (7., 16.), (10., 13.)]
            .into_iter()
            .enumerate()
        {
            let x = 29.3 + i as f32 * 3.35;
            c.line(
                [(x + (12. - a) * 0.21, y + a), (x + (12. - b) * 0.21, y + b)],
                BACKGROUND,
                2.1,
            );
        }
        c.text(
            "YaMusicBinder",
            Area::new(58., 0., self.width - 152., 52.),
            Face::Strong,
            TEXT,
            DT_LEFT,
        );
    }

    pub fn control(&self, c: &Canvas<'_>, id: usize, hot: bool, pressed: bool, focused: bool) {
        let area = self.areas[id];
        let (w, h) = (area.width, area.height);
        let rect = Area::new(0., 0., w, h);
        c.clear(BACKGROUND);
        let panel = match id {
            ROW..MODE | CHANGE..STATUS | EMPTY => Some((self.commands, 16.)),
            STATUS => None,
            KEY_ERROR if self.view.recording.is_some() => Some((self.commands, 16.)),
            MODE..TRAY => Some((self.startup, 14.)),
            _ => None,
        };
        if let Some((panel, radius)) = panel {
            c.rect(
                Area::new(
                    panel.x - area.x,
                    panel.y - area.y,
                    panel.width,
                    panel.height,
                ),
                radius,
                PANEL,
            );
        }
        if id == MANAGE {
            c.rect(rect, 11., PANEL);
        }
        if hot && id < STATUS && !(SWITCH..MODE).contains(&id) {
            c.rect(rect, 11., if pressed { CAP } else { HOVER });
        }
        match id {
            MINIMIZE => c.line([(16., 22.), (28., 22.)], MUTED, 1.5),
            HIDE => {
                c.line([(16.5, 16.5), (27.5, 27.5)], MUTED, 1.6);
                c.line([(27.5, 16.5), (16.5, 27.5)], MUTED, 1.6);
            }
            MANAGE if self.view.managing => {
                c.text("Готово", rect, Face::Strong, ACCENT, DT_CENTER);
            }
            MANAGE => pencil(c, 13., 13., ACCENT),
            CHANGE..STATUS => {
                let i = id - CHANGE;
                let present = self.view.settings.present[i];
                let color = match (present, hot || focused) {
                    (true, true) => WARNING,
                    (true, false) => MUTED,
                    (false, _) => ACCENT,
                };
                if present {
                    trash(c, color);
                } else {
                    plus(c, 22., 22., 7.);
                }
                if w > 44. {
                    c.text(
                        self.view.change_label(i),
                        Area::new(39., 0., w - 39., h),
                        Face::Strong,
                        color,
                        DT_LEFT,
                    );
                }
            }
            EMPTY if w < 360. => c.text(
                "Нажмите на карандаш,\nчтобы добавить действие",
                Area::new(0., 12., w, 40.),
                Face::Small,
                MUTED,
                DT_CENTER | DT_WORDBREAK,
            ),
            EMPTY => c.text(&self.view.label(id), rect, Face::Small, MUTED, DT_CENTER),
            SWITCH..MODE => {
                let on = self.view.settings.enabled[id - SWITCH];
                let color = match (on, hot) {
                    (true, true) => 0xffe678,
                    (true, false) => ACCENT,
                    (false, true) => 0xa1a1a1,
                    _ => 0x858585,
                };
                c.rect(Area::new(8., 10., 44., 24.), 12., color);
                let d = if pressed { 22. } else { 18. };
                c.rect(
                    Area::new(if on { 49. - d } else { 11. }, 13., d, 18.),
                    9.,
                    if on { BACKGROUND } else { TEXT },
                );
            }
            ROW..SWITCH => self.shortcut(c, id - ROW, w, h),
            MODE..TRAY => {
                let mode = Startup::ALL[id - MODE];
                let selected = self.view.mode == mode;
                if selected {
                    c.rect(rect, 10., if pressed { EDGE } else { CAP });
                }
                let style = if selected { Face::Strong } else { Face::Small };
                let wrap = h > 44.
                    && (mode == Startup::WithMusic || (mode == Startup::Windows && w < 76.));
                let (bounds, align) = if wrap {
                    (
                        Area::new(2., (h - 38.) / 2., w - 4., 40.),
                        DT_CENTER | DT_WORDBREAK,
                    )
                } else {
                    (rect, DT_CENTER)
                };
                c.text(
                    mode.label(),
                    bounds,
                    style,
                    if selected { TEXT } else { MUTED },
                    align,
                );
            }
            VERSION => c.text(&self.view.label(id), rect, Face::Small, MUTED, DT_LEFT),
            UPDATE => {
                let color = if pressed {
                    0x43b979
                } else if hot {
                    0x83efac
                } else {
                    0x5cdb91
                };
                c.rect(rect, 12., color);
                c.text("Обновить", rect, Face::Strong, BACKGROUND, DT_CENTER);
            }
            TRAY => {
                c.rect(
                    rect,
                    12.,
                    if pressed {
                        0xeabd38
                    } else if hot {
                        0xffe678
                    } else {
                        ACCENT
                    },
                );
                c.line(
                    [(20., 24.), (20., 29.), (36., 29.), (36., 24.)],
                    BACKGROUND,
                    1.8,
                );
                c.line([(28., 14.), (28., 24.)], BACKGROUND, 1.8);
                c.line([(24., 20.), (28., 24.), (32., 20.)], BACKGROUND, 1.8);
                c.text(
                    "В трей",
                    Area::new(46., 0., w - 48., h),
                    Face::Strong,
                    BACKGROUND,
                    DT_LEFT,
                );
            }
            HEADING => c.text(
                &self.view.label(id),
                rect,
                if self.width < 394. {
                    Face::Section
                } else {
                    Face::Title
                },
                TEXT,
                DT_LEFT,
            ),
            START => c.text("Запуск", rect, Face::Section, TEXT, DT_LEFT),
            STATUS => {
                let active = self.view.connected && self.view.settings.any_enabled();
                for (i, d) in [2., 6., 9., 4., 7.].into_iter().enumerate() {
                    let x = 2. + i as f32 * 4.5;
                    let a = if active { d } else { 1. };
                    c.line(
                        [(x, h / 2. - a), (x, h / 2. + a)],
                        if active { ACCENT } else { MUTED },
                        2.6,
                    );
                }
                let bounds = Area::new(STATUS_ICON_WIDTH, 0., w - STATUS_ICON_WIDTH, h);
                c.text(
                    self.view.status(),
                    bounds,
                    Face::Small,
                    MUTED,
                    if h > 24. { DT_WORDBREAK } else { DT_LEFT },
                );
            }
            KEY_ERROR | START_ERROR => c.text(
                &self.view.label(id),
                rect,
                Face::Small,
                WARNING,
                DT_LEFT | DT_WORDBREAK,
            ),
            _ => {}
        }
        if focused {
            let primary = matches!(id, TRAY | UPDATE);
            c.outline(
                rect.inset(if primary { 3. } else { 2. }),
                10.,
                if primary { BACKGROUND } else { TEXT },
                2.,
            );
        }
    }

    fn shortcut(&self, c: &Canvas<'_>, index: usize, w: f32, h: f32) {
        let action = Action::ALL[index];
        let Some(row) = &self.rows[index] else {
            return;
        };
        let enabled = self.view.settings.enabled[index];
        let color = if enabled { TEXT } else { 0xababab };
        let top = if row.stacked { 12. } else { (h - 24.) / 2. };
        icon(c, action, 14., top, enabled);
        let left = if row.stacked { 46. } else { 50. };
        c.text(
            action.label(),
            Area::new(left, top - 2., w - left, 28.),
            Face::Body,
            color,
            DT_LEFT,
        );
        if self.view.recording == Some(action) {
            let x = if row.stacked { 14. } else { w - 174. };
            let y = if row.stacked { 42. } else { 12. };
            let align = if row.stacked { DT_LEFT } else { DT_RIGHT };
            c.text(
                "Нажмите клавишу",
                Area::new(x, y, 160., 20.),
                Face::Small,
                ACCENT,
                align,
            );
            c.text(
                "Esc для отмены",
                Area::new(x, y + 20., 160., 20.),
                Face::Small,
                MUTED,
                align,
            );
            return;
        }
        for (text, area) in &row.caps {
            c.rect(*area, 8., EDGE);
            c.rect(
                Area {
                    height: area.height - 3.,
                    ..area.inset(1.)
                },
                7.,
                CAP,
            );
            c.text(text, *area, Face::Strong, color, DT_CENTER);
        }
        let x = w - 32.;
        let y = if row.stacked { h - 38. } else { top + 3. };
        pencil(c, x, y, MUTED);
    }
}

fn pencil(c: &Canvas<'_>, x: f32, y: f32, color: Color) {
    c.line(
        [
            (x + 2., y + 12.),
            (x + 12., y + 2.),
            (x + 14., y + 1.),
            (x + 17., y + 4.),
            (x + 16., y + 6.),
            (x + 6., y + 16.),
            (x + 1., y + 17.),
            (x + 2., y + 12.),
        ],
        color,
        1.6,
    );
    c.line([(x + 10.5, y + 3.5), (x + 14.5, y + 7.5)], color, 1.6);
}

fn plus(c: &Canvas<'_>, x: f32, y: f32, radius: f32) {
    c.line([(x - radius, y), (x + radius, y)], ACCENT, 2.);
    c.line([(x, y - radius), (x, y + radius)], ACCENT, 2.);
}

fn trash(c: &Canvas<'_>, color: Color) {
    c.line([(14., 17.), (30., 17.)], color, 1.6);
    c.line([(19., 17.), (20., 14.), (24., 14.), (25., 17.)], color, 1.6);
    c.line([(16., 17.), (17., 30.), (27., 30.), (28., 17.)], color, 1.6);
    for x in [20., 24.] {
        c.line([(x, 21.), (x, 26.)], color, 1.4);
    }
}

fn icon(c: &Canvas<'_>, action: Action, x: f32, y: f32, enabled: bool) {
    let p = |u: f32, v: f32| (x + u, y + v);
    let shape = |points: &[(f32, f32)]| {
        let path = Path::new();
        for pair in points.windows(2) {
            path.line(pair[0], pair[1]);
        }
        c.fill(&path, MUTED);
    };
    match action {
        Action::PlayPause => {
            shape(&[p(2., 4.), p(13., 12.), p(2., 20.)]);
            for dx in [15., 20.] {
                c.rect(Area::new(x + dx, y + 5., 2.5, 14.), 1., MUTED);
            }
        }
        Action::VolumeUp | Action::VolumeDown | Action::Mute => {
            shape(&[
                p(2., 8.),
                p(6., 8.),
                p(12., 3.5),
                p(12., 20.5),
                p(6., 16.),
                p(2., 16.),
            ]);
            if action == Action::Mute {
                c.line([p(15.5, 9.), p(21.5, 15.)], MUTED, 1.8);
                c.line([p(15.5, 15.), p(21.5, 9.)], MUTED, 1.8);
            } else {
                c.line([p(15., 12.), p(22., 12.)], MUTED, 1.8);
                if action == Action::VolumeUp {
                    c.line([p(18.5, 8.5), p(18.5, 15.5)], MUTED, 1.8);
                }
            }
        }
        Action::SeekBackward | Action::SeekForward => {
            let dx = if action == Action::SeekForward {
                10.
            } else {
                -10.
            };
            for start in [12., 12. - dx] {
                shape(&[p(start, 5.), p(start + dx, 12.), p(start, 19.)]);
            }
        }
        Action::Shuffle => {
            c.line([p(3., 6.), p(6., 6.), p(16., 18.), p(21., 18.)], MUTED, 2.);
            c.line([p(3., 18.), p(6., 18.), p(9., 14.5)], MUTED, 2.);
            c.line([p(13.5, 9.), p(16., 6.), p(21., 6.)], MUTED, 2.);
            for dy in [6., 18.] {
                c.line([p(18., dy - 3.), p(21., dy), p(18., dy + 3.)], MUTED, 2.);
            }
        }
        Action::Repeat => {
            c.line([p(3., 11.), p(3., 9.), p(5.5, 6.5), p(20., 6.5)], MUTED, 2.);
            c.line([p(17., 3.5), p(20., 6.5), p(17., 9.5)], MUTED, 2.);
            c.line(
                [p(21., 13.), p(21., 15.), p(18.5, 17.5), p(4., 17.5)],
                MUTED,
                2.,
            );
            c.line([p(7., 14.5), p(4., 17.5), p(7., 20.5)], MUTED, 2.);
        }
        Action::Like | Action::Dislike => {
            let path = Path::new();
            path.curve(
                (x + 12., y + 21.),
                (x + 9., y + 18.3),
                (x + 2., y + 14.),
                (x + 2., y + 8.2),
            );
            path.curve(
                (x + 2., y + 8.2),
                (x + 2., y + 3.2),
                (x + 8., y + 1.3),
                (x + 12., y + 5.9),
            );
            path.curve(
                (x + 12., y + 5.9),
                (x + 16., y + 1.3),
                (x + 22., y + 3.2),
                (x + 22., y + 8.2),
            );
            path.curve(
                (x + 22., y + 8.2),
                (x + 22., y + 14.),
                (x + 15., y + 18.3),
                (x + 12., y + 21.),
            );
            c.fill(
                &path,
                if enabled && action == Action::Like {
                    ACCENT
                } else {
                    MUTED
                },
            );
            if action == Action::Dislike {
                c.line(
                    [
                        (x + 12., y + 3.),
                        (x + 10.7, y + 12.),
                        (x + 13.5, y + 12.8),
                        (x + 12., y + 22.),
                    ],
                    PANEL,
                    2.2,
                );
            }
        }
        Action::Previous | Action::Next => {
            let path = Path::new();
            let at = |u: f32, v: f32| (x + if action == Action::Next { 24. - u } else { u }, y + v);
            c.rect(
                Area::new(
                    at(if action == Action::Next { 6. } else { 3. }, 0.).0,
                    y + 4.,
                    3.,
                    16.,
                ),
                1.,
                MUTED,
            );
            path.curve(at(8., 13.), at(6.5, 12.), at(6.5, 12.), at(8., 11.));
            path.line(at(8., 11.), at(19., 4.2));
            path.curve(at(19., 4.2), at(21., 3.), at(21., 4.), at(21., 5.5));
            path.line(at(21., 5.5), at(21., 18.5));
            path.curve(at(21., 18.5), at(21., 20.), at(21., 21.), at(19., 19.8));
            path.line(at(19., 19.8), at(8., 13.));
            c.fill(&path, MUTED);
        }
    }
}
