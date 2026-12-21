//! The settings menu's new look, as Darner's F1 menu draws it: the whole
//! picture in a plum gradient, the tabs along the top, the rows of the tab
//! on the left and what the row picked does on the right. The rows, their
//! values and what changing them does are the menu's (\`super::menu\`); this
//! file says which tab and section a row is in and how it all looks.
//!
//! Painted on the processor with GDI (Bahnschrift and Verdana) into a
//! picture the size of the output only when something changes, and blended
//! over the game by each pixel's alpha (\`larp_gpu::overlay\`): the
//! background 20% see-through, the text and the controls solid. The layout
//! is that of a 1920 x 1080 reference, scaled and kept in a 16:9 area in
//! the middle. If the picture cannot be painted the classic panel is shown
//! instead.
//!
//! Ported from the community fork's \`larp-hle/src/settings/look.rs\`, with
//! the options' own tabs and rows kept from this tree (no controls editor,
//! import/export, console or start-option rows: this tree has no such
//! layer options and its input layer is not the community one).

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use larp_game::settings::{Page, When};

use larp_gpu::overlay;

use super::State;
use super::menu::{self, BACK, CONFIRM, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RIGHT, UP};

fn t(key: &str) -> &str {
    larp_core::i18n::lookup(key).unwrap_or(key)
}

/// Where the cursor is in the new look.
#[derive(Default)]
pub(super) struct Place {
    tab: usize,
    /// Per tab: the row picked (an index into the tab's rows).
    row: Vec<usize>,
    /// Choosing a value of the row from its list (Enter opened it): the
    /// value the cursor is on.
    pub(super) choosing: Option<usize>,
    /// The last input came from a pad: its buttons are shown at the foot.
    pub(super) pad: bool,
    /// Where the mouse was last (reference measures); `None` since the menu
    /// opened, so that a first move only marks where it is.
    pub(super) mouse_at: Option<(f32, f32)>,
}

/// A row of a tab: an option (an index into the state's) or one of the
/// menu's own settings.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Item {
    Opt(usize),
    /// The menu's style (new look or classic panel).
    Style,
    /// How much of the game shows through the background.
    See,
    /// The size of the new look's text.
    Text,
    /// Writes every F10 setting to a shareable `.ini` (`super::share`).
    Export,
    /// Reads such a file, chosen in a dialog, and applies it.
    Import,
    /// A live clock row (by id, as in `super::menu`'s clock rows): nothing
    /// is written unless the player uses it.
    Clock(u8),
}

struct Section {
    title: &'static str,
    items: Vec<Item>,
}

struct Tab {
    name: &'static str,
    sections: Vec<Section>,
}

/// The tested options' places: tab, then its sections and their keys. A
/// key that is not an option here is passed over; \`*\` rows are the menu's.
const LAYOUT: &[(&str, &[(&str, &[&str])])] = &[
    (
        "look.tab.display",
        &[
            ("look.section.output", &["resolution", "frame_rate", "sync_interval", "display_mode", "fullscreen"]),
            (
                "look.section.image",
                &["gamma", "taa", "motion_blur", "motion_blur_limit", "motion_blur_scale", "ray_tracing", "graphics"],
            ),
            ("look.section.menu", &["*style", "*see", "*text", "*export", "*import", "*time", "*preset", "*freeze", "*wset", "*wcycle"]),
            ("look.section.panels", &["panel_key"]),
        ],
    ),
    (
        "look.tab.controls",
        &[("look.section.camera", &["mouse_speed", "mouse_aim_speed", "vehicle_camera", "first_person", "first_person_fov"]), ("look.section.pad", &["keyboard_prompts", "pad_rumble", "ds_lightbar", "ds_haptics", "haptics_gain", "ds_trigger_rumble"])],
    ),
    (
        "look.tab.upscaling",
        &[
            ("look.section.upscaler", &["upscaler", "upscaler_mode", "scaling_mode", "upscaler_sharpening"]),
            ("look.section.generation", &["frame_generation", "frame_generator", "mfg_unlocker"]),
            ("look.section.latency", &["reflex"]),
            ("look.section.detail", &["texture_detail"]),
        ],
    ),
    ("look.tab.quality", &[("look.section.untested", &[])]),
];

/// The tabs with the options there are, every option in one of them.
fn tabs(s: &State) -> Vec<Tab> {
    let find = |key: &str| s.opts.iter().position(|o| o.def.key == key && menu::available(o.def));
    let mut placed = vec![false; s.opts.len()];
    let mut tabs: Vec<Tab> = LAYOUT
        .iter()
        .map(|(name, sections)| Tab {
            name,
            sections: sections
                .iter()
                .map(|(title, keys)| Section {
                    title,
                    items: keys
                        .iter()
                        .filter_map(|&k| {
                            match k {
                                "*style" => return Some(Item::Style),
                                "*see" => return Some(Item::See),
                                "*text" => return Some(Item::Text),
                                "*export" => return Some(Item::Export),
                                "*import" => return Some(Item::Import),
                                "*time" => return Some(Item::Clock(0)),
                                "*preset" => return Some(Item::Clock(1)),
                                "*freeze" => return Some(Item::Clock(2)),
                                // Only with `LARP_WEATHER_ROWS=1` ([`menu::weather_rows`]).
                                "*wset" => return menu::weather_rows().then_some(Item::Clock(3)),
                                "*wcycle" => return menu::weather_rows().then_some(Item::Clock(4)),
                                _ => {}
                            }
                            let o = find(k).filter(|&o| s.opts[o].def.page == Page::Picture)?;
                            placed[o] = true;
                            Some(Item::Opt(o))
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect();
    // Tested options this layout does not name: under "Other" in the first tab.
    let other: Vec<Item> = (0..s.opts.len())
        .filter(|&o| !placed[o] && s.opts[o].def.page == Page::Picture && menu::available(s.opts[o].def))
        .map(Item::Opt)
        .collect();
    tabs[0].sections.push(Section { title: "look.section.other", items: other });
    let untested: Vec<Item> = (0..s.opts.len())
        .filter(|&o| s.opts[o].def.page == Page::Untested)
        .map(Item::Opt)
        .collect();
    if let Some(tab) = tabs.iter_mut().find(|tab| tab.name == "look.tab.quality")
        && let Some(section) = tab.sections.first_mut()
    {
        section.items = untested;
    }
    for tab in &mut tabs {
        tab.sections.retain(|section| !section.items.is_empty());
    }
    // A tab with nothing in it (no untested options here) is not shown.
    tabs.retain(|tab| !tab.sections.is_empty());
    tabs
}

fn rows(tab: &Tab) -> Vec<Item> {
    tab.sections.iter().flat_map(|section| section.items.iter().copied()).collect()
}

/// The values the row offers and the one it is on: the list to choose from.
fn values_of(s: &State, item: &Item) -> Option<(usize, usize)> {
    match *item {
        Item::Style => Some((2, usize::from(menu::classic(s)))),
        Item::See => {
            let now = menu::SEES.iter().position(|&v| v == menu::see(s)).unwrap_or(2);
            Some((menu::SEES.len(), now))
        }
        Item::Text => {
            let now = TEXTS.iter().position(|t| t.0 == text_size(s).0).unwrap_or(0);
            Some((TEXTS.len(), now))
        }
        // A press acts on these two (export, or choose a file): no list.
        Item::Export | Item::Import => None,
        Item::Opt(o) => {
            let opt = &s.opts[o];
            Some((opt.def.choices.len() + 1, menu::index(opt.wanted)))
        }
        // A clock row has no list to choose from: CONFIRM steps it live
        // (`choosing` is its stepping flag), the arrows step it.
        Item::Clock(_) => None,
    }
}

fn set_to(s: &mut State, item: Item, to: usize) {
    match item {
        Item::Style => {
            let to = if to == 1 { Some("classic") } else { None };
            menu::set_value(s, "style", to);
        }
        Item::See => menu::set_see(s, menu::SEES[to.min(menu::SEES.len() - 1)]),
        Item::Text => menu::set_value(s, "text", (to != 0).then_some(TEXTS[to.min(TEXTS.len() - 1)].0)),
        Item::Export | Item::Import => {}
        Item::Opt(o) => {
            if to <= s.opts[o].def.choices.len() && !menu::hidden(s.opts[o].def, to) {
                // A row the launcher's variable fixed: the choice goes to the file, and the
                // launch script drops that variable at the next start (in-game choices win).
                s.opts[o].env = None;
                menu::change(s, o, menu::pick(to));
            }
        }
        Item::Clock(_) => {}
    }
}

/// The new look's share of a press: \`act\`, the actions pressed or repeating.
pub(super) fn act_on(s: &mut State, act: u32) {
    let tabs = tabs(s);
    if tabs.is_empty() {
        return;
    }
    let n = tabs.len();
    s.menu.look.row.resize(n, 0);
    s.menu.look.tab = s.menu.look.tab.min(n - 1);
    let tab = s.menu.look.tab;
    // Turning the tabs comes before the rows: a tab with no rows still lets
    // the next tab be reached.
    if act & PREV_PAGE != 0 {
        s.menu.look.tab = (tab + n - 1) % n;
        s.menu.look.choosing = None;
        return;
    }
    if act & NEXT_PAGE != 0 {
        s.menu.look.tab = (tab + 1) % n;
        s.menu.look.choosing = None;
        return;
    }
    let list = rows(&tabs[tab]);
    if list.is_empty() {
        return;
    }
    let at = s.menu.look.row[tab].min(list.len() - 1);
    s.menu.note = None;
    if act == menu::RESET_ROW {
        if let Some(&Item::Opt(o)) = list.get(at) {
            menu::reset_row(s, o);
        }
        return;
    }
    // Choosing from the row's list: up and down move, Enter takes, back leaves.
    if let Some(k) = s.menu.look.choosing {
        // Stepping a clock row live (CONFIRM on it set `choosing`): the
        // arrows step it at once, CONFIRM or BACK leaves.
        if let Some(&Item::Clock(id)) = list.get(at) {
            if act & (CONFIRM | BACK) != 0 {
                s.menu.look.choosing = None;
            } else if act & (LEFT | RIGHT | UP | DOWN) != 0 {
                s.menu.note = Some(menu::clock_step_note(usize::from(id), act));
            }
            return;
        }
        let Some((n, _)) = list.get(at).and_then(|i| values_of(s, i)) else {
            s.menu.look.choosing = None;
            return;
        };
        let step = |s: &State, by: usize| match list[at] {
            Item::Opt(o) => menu::step_choice(&s.opts[o].def, k, by, n),
            _ => (k + by) % n,
        };
        if act & UP != 0 {
            s.menu.look.choosing = Some(step(s, n - 1));
        } else if act & DOWN != 0 {
            s.menu.look.choosing = Some(step(s, 1));
        } else if act & CONFIRM != 0 {
            s.menu.look.choosing = None;
            set_to(s, list[at], k);
        } else if act & BACK != 0 {
            s.menu.look.choosing = None;
        }
        return;
    }
    if act & UP != 0 {
        s.menu.look.row[tab] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.look.row[tab] = (at + 1) % list.len();
    } else if act & CONFIRM != 0
        && let Some((n, now)) = list.get(at).and_then(|i| values_of(s, i))
        && n > 2
    {
        s.menu.look.choosing = Some(now);
    } else if act & (LEFT | RIGHT | CONFIRM) != 0 {
        let back = act & LEFT != 0;
        match list.get(at) {
            Some(&Item::Export) => {
                if act & CONFIRM != 0 {
                    s.menu.note = Some(super::share::export(s));
                }
            }
            Some(&Item::Import) => {
                if act & CONFIRM != 0 {
                    s.menu.note = Some(super::share::start_import(s));
                }
            }
            Some(&Item::Opt(o)) => match super::env_var(s.opts[o].def).filter(|_| s.opts[o].env.is_some()) {
                Some(var) => s.menu.note = Some(larp_core::i18n::format("look.env.note", &[&var])),
                None => {
                    let def = s.opts[o].def;
                    let count = def.choices.len() + 1;
                    let now = menu::index(s.opts[o].wanted);
                    let next = if back {
                        menu::step_choice(def, now, count - 1, count)
                    } else {
                        menu::step_choice(def, now, 1, count)
                    };
                    menu::change(s, o, menu::pick(next));
                }
            },
            Some(&Item::Clock(id)) => {
                if act & CONFIRM != 0 && matches!(id, 0 | 3 | 4) {
                    // Enter stepping live, as the classic panel does.
                    if crate::gameclock::clock_supported() && id == 0 || crate::gameclock::weather_supported() && id != 0 {
                        s.menu.look.choosing = Some(0);
                    } else if id == 0 {
                        s.menu.note = Some("Clock controls unavailable: title bytes do not match build 1.0.2.1.".into());
                    } else {
                        s.menu.note = Some("Weather controls unavailable: no weather sets are loaded.".into());
                    }
                } else if matches!(id, 1 | 2) {
                    s.menu.note = Some(menu::clock_run_note(usize::from(id)));
                } else {
                    s.menu.note = Some(menu::clock_step_note(usize::from(id), act));
                }
            }
            Some(&item) => {
                if let Some((n, now)) = values_of(s, &item) {
                    let next = if back { (now + n - 1) % n } else { (now + 1) % n };
                    set_to(s, item, next);
                }
            }
            None => {}
        }
    } else if act & BACK != 0 {
        menu::close(s);
    }
}

/// Where the last painting put what the mouse can point at, in the
/// reference's measures (1920 x 1080): read by [`mouse`].
#[derive(Clone, Default, Debug)]
struct Hits {
    /// Key events may have changed the row since the last presentation.
    owner: (usize, usize),
    /// The rows shown: top, bottom, the row's place in its tab, whether it
    /// has the two arrows.
    rows: Vec<(f32, f32, usize, bool)>,
    /// The values of the options list shown: top, bottom, the value.
    options: Vec<(f32, f32, usize)>,
    /// The tabs shown: left, right, the tab.
    tabs: Vec<(f32, f32, usize)>,
    /// The keys that turn the tabs (back, on): left and right of each.
    keys: [(f32, f32); 2],
}

static HITS: Mutex<Option<Hits>> = Mutex::new(None);

fn hits() -> std::sync::MutexGuard<'static, Option<Hits>> {
    HITS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The picture is gone (closed, or the classic panel shown): nothing to point at.
pub(super) fn forget_hits() {
    *hits() = None;
}

/// What is at a point of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    /// A row of the list; on one of its arrows (`Some(true)`: the right).
    Row { row: usize, arrow: Option<bool> },
    /// A value of the options list.
    Value(usize),
    Tab(usize),
    /// A key that turns the tabs (`true`: on to the next).
    Turn(bool),
}

const LIST_X: (f32, f32) = (33.0, 970.0);
const ARROW_RIGHT: f32 = 925.0;
const HELP_X: (f32, f32) = (1182.0, 1869.0);
const TAB_Y: (f32, f32) = (77.0, 112.0);
/// The middle of the options list's last value, and of the notes' last line, at most.
const OPTIONS_LAST: f32 = 960.0;
const NOTES_LAST: f32 = 990.0;
/// Values of the options list kept in sight before the help is cut.
const OPTIONS_LEAST: usize = 5;

/// The first value shown of an options list of `len` with room for
/// `slots`: in pages of `slots`, so that `focus` is in sight and the list
/// stands still while the cursor stays on its page (the last page ends at
/// the list's end).
fn options_window(len: usize, slots: usize, focus: usize) -> usize {
    if slots == 0 || len <= slots {
        return 0;
    }
    (focus.min(len - 1) / slots * slots).min(len - slots)
}

fn hit(h: &Hits, x: f32, y: f32) -> Option<Hit> {
    if (TAB_Y.0..TAB_Y.1).contains(&y) {
        if let Some(&(_, _, tab)) = h.tabs.iter().find(|t| (t.0..t.1).contains(&x)) {
            return Some(Hit::Tab(tab));
        }
        return h.keys.iter().position(|k| (k.0..k.1).contains(&x)).map(|i| Hit::Turn(i == 1));
    }
    if (LIST_X.0..LIST_X.1).contains(&x) {
        let &(_, _, row, arrows) = h.rows.iter().find(|r| (r.0..r.1).contains(&y))?;
        // The arrows are drawn 36 apart, the right one at `ARROW_RIGHT`.
        let mid = ARROW_RIGHT - 18.0;
        let arrow = (arrows && (mid - 40.0..ARROW_RIGHT + 25.0).contains(&x)).then_some(x >= mid);
        return Some(Hit::Row { row, arrow });
    }
    if (HELP_X.0..HELP_X.1).contains(&x) {
        return h.options.iter().find(|o| (o.0..o.1).contains(&y)).map(|o| Hit::Value(o.2));
    }
    None
}

fn current_hit(h: &Hits, tab: usize, row: usize, x: f32, y: f32) -> Option<Hit> {
    if tab != h.owner.0 {
        return None;
    }
    hit(h, x, y).filter(|target| !matches!(target, Hit::Value(_)) || row == h.owner.1)
}

/// The new look's share of the mouse (`menu::input`, each poll the menu is
/// open): pointing at a row picks it, at a value while one is chosen
/// moves to it; a click acts as Enter does on a row (on its arrows as left
/// and right), takes a value, turns to a tab; the right button leaves a
/// list being chosen from; the wheel moves up and down. The right button
/// never closes the menu, so the title is not handed a held button. True
/// if anything changed.
pub(super) fn mouse(s: &mut State, events: &[menu::Mouse]) -> bool {
    let Some(h) = hits().clone() else {
        return false;
    };
    let tabs = tabs(s);
    if tabs.is_empty() {
        return false;
    }
    s.menu.look.row.resize(tabs.len(), 0);
    let tab = s.menu.look.tab.min(tabs.len() - 1);
    let list = rows(&tabs[tab]);
    let mut changed = false;
    for &event in events {
        match event {
            menu::Mouse::Move(x, y) => {
                let was = s.menu.look.mouse_at.replace((x, y));
                if was.is_none_or(|w| w == (x, y)) {
                    continue;
                }
                match (current_hit(&h, tab, s.menu.look.row[tab], x, y), s.menu.look.choosing) {
                    (Some(Hit::Row { row, .. }), None) if row < list.len() && s.menu.look.row[tab] != row => {
                        s.menu.look.row[tab] = row;
                        changed = true;
                    }
                    (Some(Hit::Value(n)), Some(k)) if n != k && !matches!(list.get(s.menu.look.row[tab]), Some(Item::Clock(_))) => {
                        s.menu.look.choosing = Some(n);
                        changed = true;
                    }
                    _ => {}
                }
            }
            menu::Mouse::Left(x, y) => {
                s.menu.look.mouse_at = Some((x, y));
                let at = s.menu.look.row[tab].min(list.len().saturating_sub(1));
                match (current_hit(&h, tab, at, x, y), s.menu.look.choosing) {
                    (Some(Hit::Tab(to)), _) if to < tabs.len() => {
                        s.menu.look.tab = to;
                        s.menu.look.choosing = None;
                    }
                    (Some(Hit::Turn(on)), _) => act_on(s, if on { NEXT_PAGE } else { PREV_PAGE }),
                    (Some(Hit::Value(n)), Some(_)) if !matches!(list.get(at), Some(Item::Clock(_))) => {
                        s.menu.look.choosing = Some(n);
                        act_on(s, CONFIRM);
                    }
                    // A click off the list being chosen from leaves it.
                    (_, Some(_)) => act_on(s, BACK),
                    (Some(Hit::Value(n)), None) => {
                        if let Some(&item) = list.get(at) {
                            s.menu.note = None;
                            set_to(s, item, n);
                        }
                    }
                    (Some(Hit::Row { row, arrow }), None) if row < list.len() => {
                        s.menu.look.row[tab] = row;
                        act_on(s, match arrow {
                            Some(true) => RIGHT,
                            Some(false) => LEFT,
                            None => CONFIRM,
                        });
                    }
                    _ => continue,
                }
                // What was painted no longer stands: the rest waits for the next picture.
                return true;
            }
            menu::Mouse::Right => {
                if s.menu.look.choosing.is_some() {
                    act_on(s, BACK);
                    return true;
                }
            }
            menu::Mouse::Wheel(n) => {
                for _ in 0..n.unsigned_abs().min(5) {
                    act_on(s, if n > 0 { UP } else { DOWN });
                }
                return true;
            }
        }
    }
    changed
}

/// A row's control at the right of the list.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Control {
    /// Off or on, as a switch.
    Switch(bool),
    /// One of a list: the value, its place ("2 / 5") and both arrows.
    Choice,
}

/// A line of the list as it is laid out.
#[derive(Clone)]
enum Line {
    Heading(String),
    Row { label: String, value: String, values: Vec<String>, control: Control, dim: bool, pending: bool },
}

/// What the picture shows, read from the state under its lock, so that the
/// painting (at the present) needs nothing of it.
#[derive(Clone)]
struct View {
    chinese: bool,
    title: String,
    tabs: Vec<String>,
    tab: usize,
    lines: Vec<Line>,
    /// The list's offset kept from the last picture (`LARP_MENU_KEEP_SCROLL`); `None` = worked out afresh.
    scroll: Option<f32>,
    picked: usize,
    help_title: String,
    help_text: String,
    options: Vec<(String, bool)>,
    /// Menu indexes for pointer hits when the default replaces a middle value.
    option_indexes: Vec<usize>,
    /// The option the cursor is on while a value is chosen from the list.
    pub(super) choosing: Option<usize>,
    notes: Vec<String>,
    foot_note: Option<String>,
    pad: bool,
    playstation: bool,
    see: u8,
    /// The text's own scale (letters and button prompts, not the layout).
    text: f32,
    words: Words,
}

/// The look's own words in the language shown.
#[derive(Clone)]
struct Words {
    options: String,
    buttons: Vec<(String, char)>,
}

fn upper(text: &str, chinese: bool) -> String {
    if chinese { text.to_owned() } else { text.to_uppercase() }
}

/// The sizes of the new look's text: kept value, message key, scale (as Darner's).
const TEXTS: [(&str, &str, f32); 4] = [
    ("small", "look.text.small", 1.0),
    ("medium", "look.text.medium", 1.12),
    ("large", "look.text.large", 1.25),
    ("xlarge", "look.text.xlarge", 1.4),
];

fn text_size(s: &State) -> (&'static str, &'static str, f32) {
    let kept = menu::value(s, "text");
    TEXTS.iter().copied().find(|t| Some(t.0) == kept.as_deref()).unwrap_or(TEXTS[0])
}

/// The text size kept in the menu's file, by its name (`small` when none):
/// the export's `[menu] text`.
pub(super) fn text_name(s: &State) -> &'static str {
    text_size(s).0
}

/// The names of the text sizes, the default first.
pub(super) fn text_names() -> Vec<&'static str> {
    TEXTS.iter().map(|t| t.0).collect()
}

/// A row's label and help, translated when the catalogue has them and the
/// option's own English otherwise.
fn label(def: &larp_game::settings::Setting) -> String {
    larp_core::i18n::lookup(&format!("setting.{}.label", def.key)).unwrap_or(def.label).to_owned()
}

fn about(def: &larp_game::settings::Setting) -> String {
    larp_core::i18n::lookup(&format!("setting.{}.about", def.key)).unwrap_or(def.about).to_owned()
}

const LIST_TOP: f32 = 171.0;
const LIST_BOTTOM: f32 = 850.0;

/// Where each line of the list sits (top, bottom) before scrolling, and where the list ends.
fn list_bounds(lines: &[Line]) -> (Vec<(f32, f32)>, f32) {
    let mut ys = Vec::with_capacity(lines.len());
    let mut y = LIST_TOP;
    for (i, l) in lines.iter().enumerate() {
        if matches!(l, Line::Heading(_)) && i > 0 {
            y += 30.0;
        }
        ys.push((y, y + 68.0));
        y += 68.0;
    }
    (ys, y)
}

/// The list's offset that keeps the offset of the last picture while the
/// picked row (with its heading) stays inside the window, so moving back up
/// moves the highlight, not the list. Source: larpcity b485fb5 (Altroo).
fn kept_scroll(lines: &[Line], picked: usize, previous: f32) -> f32 {
    let (ys, end_y) = list_bounds(lines);
    let mut scroll = previous.clamp(0.0, (end_y - LIST_BOTTOM).max(0.0));
    if let Some(&(start, end)) = ys.get(picked) {
        let start = if picked > 0 && matches!(lines[picked - 1], Line::Heading(_)) { ys[picked - 1].0 } else { start };
        scroll = scroll.max(end - LIST_BOTTOM).min(start - LIST_TOP).max(0.0);
    }
    scroll
}

/// `LARP_MENU_KEEP_SCROLL` (default on, `0`/`off` = the old rule: the picked row
/// is pushed to the top when moving up).
fn keep_scroll_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_MENU_KEEP_SCROLL"))
}

/// The offset of each tab's list at its last picture.
fn scrolls() -> std::sync::MutexGuard<'static, Vec<f32>> {
    static SCROLLS: std::sync::Mutex<Vec<f32>> = std::sync::Mutex::new(Vec::new());
    SCROLLS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Both pointer and keyboard use the same ordered scale. Step through
/// 95%, default (100%), 105%, with a single stop at the default.
fn option_order(def: &larp_game::settings::Setting) -> Vec<usize> {
    match menu::mouse_neutral(def) {
        Some(mid) => (0..def.choices.len()).map(|i| if mid == i { 0 } else { i + 1 }).collect(),
        None => (0..=def.choices.len()).collect(),
    }
}

fn option_index(def: &larp_game::settings::Setting, index: usize) -> usize {
    if index != 0 && menu::pick(index) == menu::mouse_neutral(def) { 0 } else { index }
}

fn view(s: &State) -> View {
    let chinese = larp_core::i18n::language().starts_with("zh");
    let tabs = tabs(s);
    if tabs.is_empty() {
        return empty_view(chinese);
    }
    let tab = s.menu.look.tab.min(tabs.len() - 1);
    let list = rows(&tabs[tab]);
    let at = s.menu.look.row.get(tab).copied().unwrap_or(0).min(list.len().saturating_sub(1));
    let style_words = [t("look.menu_style.new").to_owned(), t("look.menu_style.classic").to_owned()];
    let mut lines = Vec::new();
    let mut picked = 0;
    let mut n = 0;
    let mut pending_any = false;
    for section in &tabs[tab].sections {
        lines.push(Line::Heading(upper(t(section.title), chinese)));
        for item in &section.items {
            if n == at {
                picked = lines.len();
            }
            n += 1;
            lines.push(match *item {
                Item::Style => Line::Row {
                    label: t("look.menu_style.label").to_owned(),
                    value: style_words[usize::from(menu::classic(s))].clone(),
                    values: style_words.to_vec(),
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Text => Line::Row {
                    label: t("look.text.label").to_owned(),
                    value: t(text_size(s).1).to_owned(),
                    values: TEXTS.iter().map(|x| t(x.1).to_owned()).collect(),
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::See => Line::Row {
                    label: t("look.see.label").to_owned(),
                    value: format!("{} %", menu::see(s)),
                    values: menu::SEES.iter().map(|v| format!("{v} %")).collect(),
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Export => Line::Row {
                    label: super::share::phrase("look.share.export.label", "Export settings").to_owned(),
                    value: super::share::phrase("look.share.export.value", "Export now").to_owned(),
                    values: vec![super::share::phrase("look.share.export.value", "Export now").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Import => Line::Row {
                    label: super::share::phrase("look.share.import.label", "Import settings").to_owned(),
                    value: super::share::phrase("look.share.import.value", "Choose file...").to_owned(),
                    values: vec![super::share::phrase("look.share.import.value", "Choose file...").to_owned()],
                    control: Control::Choice,
                    dim: false,
                    pending: false,
                },
                Item::Clock(id) => {
                    let (value, ok) = menu::clock_value(usize::from(id));
                    Line::Row {
                        label: menu::clock_label(usize::from(id)).to_owned(),
                        values: vec![value.clone()],
                        value,
                        control: if id == 2 { Control::Switch(crate::gameclock::freeze_time_enabled()) } else { Control::Choice },
                        dim: !ok,
                        pending: false,
                    }
                }
                Item::Opt(o) => {
                    let opt = &s.opts[o];
                    let mut label = label(opt.def);
                    if menu::live_prompts_row(opt.def) && opt.env.is_none() {
                        label = larp_core::i18n::format("look.prompts.live_label", &[&label]);
                    }
                    match &opt.env {
                        // Fixed by the launcher's variable: its value, said to be the launcher's,
                        // not a dead row.
                        Some((text, _)) => {
                            let shown = super::choice_display(opt.def, text);
                            let value = if opt.def.target == larp_game::settings::Target::DisplayMode {
                                opt.shown()
                            } else {
                                larp_core::i18n::format("look.env.value", &[&shown.as_str()])
                            };
                            Line::Row { label, values: vec![value.clone()], value, control: Control::Choice, dim: false, pending: false }
                        }
                        None => {
                            let values = option_order(opt.def).into_iter().map(|i| opt.text(menu::pick(i))).collect();
                            let value = if opt.def.target == larp_game::settings::Target::DisplayMode {
                                opt.shown()
                            } else {
                                opt.text(menu::pick(option_index(opt.def, menu::index(opt.wanted))))
                            };
                            let texts: Vec<&str> = opt.def.choices.iter().map(|c| c.text).collect();
                            let control = match opt.wanted {
                                Some(i) if texts == ["off", "on"] => Control::Switch(i == 1),
                                _ => Control::Choice,
                            };
                            let pending = opt.wanted != opt.running && matches!(opt.when(s.live), When::Start(_));
                            pending_any |= pending;
                            // An option nothing reads (`Setting::works`) is dimmed: it is there, not working yet.
                            let dim = !opt.def.works();
                            Line::Row { label, value, values, control, dim, pending }
                        }
                    }
                }
            });
        }
    }
    let mut option_indexes = Vec::new();
    let mut choosing = s.menu.look.choosing;
    let (help_title, help_text, options, mut notes) = match list.get(at) {
        Some(Item::Style) => (
            t("look.menu_style.label").to_owned(),
            t("look.menu_style.about").to_owned(),
            vec![(style_words[0].clone(), !menu::classic(s)), (style_words[1].clone(), menu::classic(s))],
            Vec::new(),
        ),
        Some(Item::Text) => (
            t("look.text.label").to_owned(),
            t("look.text.about").to_owned(),
            TEXTS.iter().map(|x| (t(x.1).to_owned(), x.0 == text_size(s).0)).collect(),
            Vec::new(),
        ),
        Some(Item::See) => (
            t("look.see.label").to_owned(),
            t("look.see.about").to_owned(),
            menu::SEES.iter().map(|&v| (format!("{v} %"), v == menu::see(s))).collect(),
            Vec::new(),
        ),
        Some(Item::Export) => (
            super::share::phrase("look.share.export.label", "Export settings").to_owned(),
            super::share::phrase_with(
                "look.share.export.about",
                "Writes every F10 setting to {0} beside settings.ini and shows it in Explorer, so you can share it. Folders, paths and anything specific to this PC are left out.",
                &[&super::share::FILE_NAME],
            ),
            Vec::new(),
            vec![super::share::phrase(
                "look.share.effect",
                "Most settings apply at once; the ones that wait for the next start are said after the import.",
            )
            .to_owned()],
        ),
        Some(Item::Import) => (
            super::share::phrase("look.share.import.label", "Import settings").to_owned(),
            super::share::phrase(
                "look.share.import.about",
                "Reads an exported .ini chosen in the Windows dialog and applies it. Unknown keys are ignored; invalid values, folders and paths are skipped.",
            )
            .to_owned(),
            Vec::new(),
            vec![super::share::phrase(
                "look.share.effect",
                "Most settings apply at once; the ones that wait for the next start are said after the import.",
            )
            .to_owned()],
        ),
        Some(&Item::Clock(id)) => (
            menu::clock_label(usize::from(id)).to_owned(),
            menu::clock_about(usize::from(id)).to_owned(),
            Vec::new(),
            Vec::new(),
        ),
        Some(&Item::Opt(o)) => {
            let opt = &s.opts[o];
            let layer = opt.def.target.layer_default().is_some();
            let whose = t(if layer { "look.default.layer_name" } else { "look.default.title_name" });
            let default_text = if coast_on() && let Some(value) = opt.def.target.layer_default() {
                format!("{whose} ({value})")
            } else {
                format!("{whose}: {}", opt.text(None))
            };
            option_indexes = option_order(opt.def);
            let wanted = option_index(opt.def, menu::index(opt.wanted));
            choosing = choosing.and_then(|k| {
                let cursor = option_index(opt.def, k);
                option_indexes.iter().position(|&i| i == cursor)
            });
            let options = option_indexes.iter().map(|&i| {
                let text = if i == 0 { default_text.clone() } else { opt.text(menu::pick(i)) };
                (text, wanted == i)
            }).collect();
            let mut notes = Vec::new();
            match (&opt.env, super::env_var(opt.def)) {
                (Some((text, _)), Some(var)) => {
                    // The launcher's value for now; a choice here is saved and wins at the next start.
                    let shown = super::choice_display(opt.def, text);
                    notes.push(larp_core::i18n::format("look.env.about", &[&var, &shown.as_str()]))
                }
                _ if !opt.def.works() => notes.push(t("look.not_working").to_owned()),
                _ if menu::live_prompts_row(opt.def) => notes.push(t("look.prompts.live").to_owned()),
                _ => {
                    let when = opt.when(s.live);
                    let soon = matches!(when, When::Now | When::Reset);
                    let running = if opt.wanted != opt.running && !soon {
                        larp_core::i18n::format("menu.status.this_run", &[&opt.text(opt.running)])
                    } else {
                        super::ours_status(opt.def.target)
                    };
                    notes.push(format!("{}\t{running}", super::file::when_localized(when)));
                }
            }
            if opt.env.is_none() {
                let key = if layer { "look.default.layer" } else { "look.default.title" };
                notes.push(format!("\t{}", t(key)));
            }
            if s.manager.is_none() && opt.def.target.in_block() {
                notes.push(t("menu.status.no_hooks").to_owned());
            }
            (label(opt.def), about(opt.def), options, notes)
        }
        None => (String::new(), String::new(), Vec::new(), Vec::new()),
    };
    if tabs[tab].sections.iter().any(|s| s.title == "look.section.untested") {
        notes.push(format!("\t{}", t("menu.page_about.untested")));
    }
    let foot_note = match &s.menu.note {
        Some(note) => Some(note.clone()),
        None if pending_any => Some(t("look.pending_restart").to_owned()),
        None => None,
    };
    let scroll = keep_scroll_on().then(|| {
        let mut kept = scrolls();
        if kept.len() < tabs.len() {
            kept.resize(tabs.len(), 0.0);
        }
        let now = kept_scroll(&lines, picked, kept[tab]);
        kept[tab] = now;
        now
    });
    let mut buttons = vec![
        (upper(t("look.foot.switch_tab"), chinese), 'T'),
        (upper(t("look.foot.select"), chinese), 'A'),
        (upper(t("look.foot.back"), chinese), 'B'),
    ];
    if let Some(&Item::Opt(o)) = list.get(at) && let Some(next) = menu::reset_target(s, o) {
        let word = if next.is_some() {
            super::share::phrase("look.foot.undo", "Undo reset")
        } else {
            super::share::phrase("look.foot.reset", "Reset")
        };
        buttons.insert(0, (upper(word, chinese), 'X'));
    }
    use crate::modules::gameinput::{last_input, LastInput};
    View {
        chinese,
        title: t("look.title").to_owned(),
        tabs: tabs.iter().map(|tab| upper(t(tab.name), chinese)).collect(),
        tab,
        lines,
        scroll,
        picked,
        help_title: upper(&help_title, chinese),
        help_text,
        options,
        option_indexes,
        choosing,
        notes,
        foot_note,
        pad: s.menu.look.pad,
        playstation: s.menu.look.pad && last_input() == Some(LastInput::PlayStationPad),
        see: menu::see(s),
        text: text_size(s).2,
        words: Words {
            options: t("look.options").to_owned(),
            buttons,
        },
    }
}

fn empty_view(chinese: bool) -> View {
    View {
        scroll: None,
        chinese,
        title: t("look.title").to_owned(),
        tabs: Vec::new(),
        tab: 0,
        lines: Vec::new(),
        picked: 0,
        help_title: String::new(),
        help_text: String::new(),
        options: Vec::new(),
        option_indexes: Vec::new(),
        choosing: None,
        notes: Vec::new(),
        foot_note: None,
        pad: false,
        playstation: false,
        see: menu::SEE_DEFAULT,
        text: 1.0,
        words: Words {
            options: t("look.options").to_owned(),
            buttons: Vec::new(),
        },
    }
}

/// Paints the menu new and shows it from the next present; false if it
/// cannot be painted (the classic panel is shown then).
pub(super) fn show(s: &State) -> bool {
    if s.opts.is_empty() {
        return false;
    }
    let v = view(s);
    // A DIB is the only fallible part of painting at menu sizes. Do not
    // rebuild the whole view or publish miniature pointer targets before
    // the GPU asks for the picture at its actual output size.
    let ready = if overlay::direct_paint() {
        Canvas::new(64, 36, v.chinese).is_some()
    } else {
        paint(&v, 320, 180).is_some()
    };
    if !ready {
        return false;
    }
    overlay::show_painted(Arc::new(move |w, h| paint(&v, w, h)));
    true
}

// ---------------------------------------------------------------- painting

type Rgb = (u8, u8, u8);

const PLUM_TL: Rgb = (0x5A, 0x2E, 0x63);
const PLUM_BL: Rgb = (0x45, 0x24, 0x56);
const PLUM_TR: Rgb = (0x92, 0x4D, 0x8A);
const PLUM_BR: Rgb = (0x5B, 0x25, 0x65);
const WHITE: Rgb = (0xFF, 0xFF, 0xFF);
const IVORY: Rgb = (0xFB, 0xF3, 0xED);
const LILAC: Rgb = (0xD5, 0xA2, 0xD4);
const INK: Rgb = (0x24, 0x00, 0x38);
const PINK: Rgb = (0xFD, 0x74, 0xAF);
const DIM: Rgb = (0xB8, 0x9C, 0xC0);

/// The original plum menu stays available beside the classic text panel.
fn coast_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_MENU_COAST"))
}

#[derive(Clone, Copy)]
struct Palette {
    coast: bool,
    corners: [Rgb; 4],
    ink: Rgb,
    dim: Rgb,
    accent: Rgb,
    alert: Rgb,
    selection: [Rgb; 2],
}

fn palette(coast: bool) -> Palette {
    if coast {
        Palette {
            coast,
            corners: [(10, 25, 39), (7, 14, 25), (12, 44, 52), (10, 21, 34)],
            ink: (5, 28, 37),
            dim: (180, 203, 214),
            accent: (122, 238, 213),
            alert: (255, 168, 117),
            selection: [(221, 255, 246), (123, 231, 213)],
        }
    } else {
        Palette {
            coast,
            corners: [PLUM_TL, PLUM_BL, PLUM_TR, PLUM_BR],
            ink: INK, dim: DIM, accent: WHITE, alert: PINK, selection: [IVORY, LILAC],
        }
    }
}

const TITLE_FACE: &str = "Bahnschrift SemiBold Condensed";
const HEAD_FACE: &str = "Bahnschrift SemiBold Condensed";
const BODY_FACE: &str = "Verdana";
const CHINESE_FACE: &str = "Microsoft YaHei UI";

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_pels_per_meter: i32,
    y_pels_per_meter: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 1],
}

#[repr(C)]
struct GdiSize {
    cx: i32,
    cy: i32,
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
    fn DeleteDC(hdc: *mut c_void) -> i32;
    fn CreateDIBSection(
        hdc: *mut c_void,
        info: *const BitmapInfo,
        usage: u32,
        bits: *mut *mut c_void,
        section: *mut c_void,
        offset: u32,
    ) -> *mut c_void;
    fn SelectObject(hdc: *mut c_void, object: *mut c_void) -> *mut c_void;
    fn DeleteObject(object: *mut c_void) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strikeout: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_and_family: u32,
        face: *const u16,
    ) -> *mut c_void;
    fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
    fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
    fn TextOutW(hdc: *mut c_void, x: i32, y: i32, text: *const u16, count: i32) -> i32;
    fn GetTextExtentPoint32W(hdc: *mut c_void, text: *const u16, count: i32, size: *mut GdiSize) -> i32;
    fn GdiFlush() -> i32;
}

const TRANSPARENT: i32 = 1;
const ANTIALIASED_QUALITY: u32 = 4;
const DEFAULT_CHARSET: u32 = 1;

type Font = (&'static str, u32, i32);

/// A DIB section to paint on: shapes into its pixels, text with GDI as it
/// comes (GDI leaves the alpha byte of the pixels it touched at 0, which
/// [`Canvas::finish`] makes solid).
struct Canvas {
    dc: *mut c_void,
    bitmap: *mut c_void,
    old: *mut c_void,
    bits: *mut u8,
    w: i32,
    h: i32,
    fonts: HashMap<Font, *mut c_void>,
    chinese: bool,
}

impl Canvas {
    fn new(w: u32, h: u32, chinese: bool) -> Option<Canvas> {
        let info = BitmapInfo {
            header: BitmapInfoHeader {
                size: size_of::<BitmapInfoHeader>() as u32,
                width: w as i32,
                height: -(h as i32),
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_pels_per_meter: 0,
                y_pels_per_meter: 0,
                clr_used: 0,
                clr_important: 0,
            },
            colors: [0],
        };
        // SAFETY: a DC and a DIB section of our own, released in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(dc, &info, 0, &mut bits, std::ptr::null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT);
            Some(Canvas { dc, bitmap, old, bits: bits.cast(), w: w as i32, h: h as i32, fonts: HashMap::new(), chinese })
        }
    }

    fn px(&mut self) -> &mut [u8] {
        // SAFETY: the DIB section's pixels, 4 bytes each, ours while the canvas lives; GDI's
        // drawing so far is finished first.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize)
        }
    }

    fn font(&mut self, (face, px, weight): Font) -> *mut c_void {
        let face = if self.chinese { CHINESE_FACE } else { face };
        *self.fonts.entry((face, px, weight)).or_insert_with(|| {
            let name: Vec<u16> = face.encode_utf16().chain([0]).collect();
            // SAFETY: a font of our own, deleted in `drop`.
            unsafe { CreateFontW(-(px as i32), 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, 0, 0, ANTIALIASED_QUALITY, 0, name.as_ptr()) }
        })
    }

    fn width(&mut self, text: &str, font: Font) -> f32 {
        let f = self.font(font);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut size = GdiSize { cx: 0, cy: 0 };
        // SAFETY: our DC and font; the text and size are ours.
        unsafe {
            SelectObject(self.dc, f);
            GetTextExtentPoint32W(self.dc, wide.as_ptr(), wide.len() as i32, &mut size);
        }
        size.cx as f32
    }

    /// Text at `x` with its middle at `mid`.
    fn text(&mut self, x: f32, mid: f32, text: &str, font: Font, (r, g, b): Rgb) {
        let f = self.font(font);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let top = mid - font.1 as f32 * if font.0 == BODY_FACE { 0.70 } else { 0.62 };
        // SAFETY: our DC and font; the text is ours.
        unsafe {
            SelectObject(self.dc, f);
            SetTextColor(self.dc, u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16);
            TextOutW(self.dc, x.round() as i32, top.round() as i32, wide.as_ptr(), wide.len() as i32);
        }
    }

    fn text_right(&mut self, right: f32, mid: f32, text: &str, font: Font, rgb: Rgb) {
        let w = self.width(text, font);
        self.text(right - w, mid, text, font, rgb);
    }

    /// `text` cut with "…" to fit `room`.
    fn fitted(&mut self, text: &str, font: Font, room: f32) -> String {
        if self.width(text, font) <= room {
            return text.to_owned();
        }
        let chars: Vec<char> = text.chars().collect();
        for n in (0..chars.len()).rev() {
            let cut = chars[..n].iter().collect::<String>().trim_end().to_owned() + "…";
            if self.width(&cut, font) <= room {
                return cut;
            }
        }
        String::new()
    }

    /// `text` broken into lines no wider than `room`.
    fn wrap(&mut self, text: &str, font: Font, room: f32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        let cjk = text.chars().any(|c| larp_core::i18n::char_width(c) > 1);
        let pieces: Vec<String> =
            if cjk { text.chars().map(String::from).collect() } else { text.split_whitespace().map(|w| format!("{w} ")).collect() };
        for p in pieces {
            let next = format!("{line}{p}");
            if !line.is_empty() && self.width(next.trim_end(), font) > room {
                lines.push(line.trim_end().to_owned());
                line = p;
            } else {
                line = next;
            }
        }
        if !line.trim().is_empty() {
            lines.push(line.trim_end().to_owned());
        }
        lines
    }

    /// `rgb` over pixel `(x, y)` by `a`; `solid`: the pixel becomes as solid as that much of it.
    fn put(px: &mut [u8], w: i32, h: i32, x: i32, y: i32, (r, g, b): Rgb, a: f32, solid: bool) {
        if x < 0 || y < 0 || x >= w || y >= h || a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        let i = (y * w + x) as usize * 4;
        let p = &mut px[i..i + 4];
        if a == 1.0 && fast_paint() {
            // What the mixing below gives at 1, without it.
            Self::fill(p, (r, g, b), solid);
            return;
        }
        p[0] = mix(p[0], b, a);
        p[1] = mix(p[1], g, a);
        p[2] = mix(p[2], r, a);
        if solid {
            let old = if p[3] == 0 { 255.0 } else { f32::from(p[3]) };
            p[3] = (old + (255.0 - old) * a).round().clamp(1.0, 255.0) as u8;
        }
    }

    /// The pixels of `px` (4 bytes each) become `rgb`, and solid with `solid`: what
    /// [`Canvas::put`] makes of a pixel covered wholly by an opaque colour.
    fn fill(px: &mut [u8], (r, g, b): Rgb, solid: bool) {
        for p in px.chunks_exact_mut(4) {
            p[..3].copy_from_slice(&[b, g, r]);
            if solid {
                p[3] = 255;
            }
        }
    }

    fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, rgb: Rgb, a: f32, solid: bool) {
        let (w, h) = (self.w, self.h);
        let px = self.px();
        let fast = fast_paint();
        let (left, right) = ((x0.floor() as i32).max(0), (x1.ceil() as i32).min(w));
        // The columns each row covers wholly (`cx` 1 below).
        let (inner_left, inner_right) = ((x0.ceil() as i32).max(left), (x1.floor() as i32).min(right));
        for y in (y0.floor() as i32).max(0)..(y1.ceil() as i32).min(h) {
            let cy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).clamp(0.0, 1.0);
            let mut x = left;
            while x < right {
                if fast && x == inner_left && inner_left < inner_right && a * cy >= 1.0 {
                    // Wholly covered by an opaque colour: filled at once.
                    let at = (y * w) as usize * 4;
                    Self::fill(&mut px[at + inner_left as usize * 4..at + inner_right as usize * 4], rgb, solid);
                    x = inner_right;
                    continue;
                }
                let cx = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).clamp(0.0, 1.0);
                Self::put(px, w, h, x, y, rgb, a * cx * cy, solid);
                x += 1;
            }
        }
    }

    fn gradient(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, left: Rgb, right: Rgb) {
        let (w, h) = (self.w, self.h);
        let px = self.px();
        let span = (x1 - x0).max(1.0);
        for x in (x0.floor() as i32).max(0)..(x1.ceil() as i32).min(w) {
            let t = ((x as f32 + 0.5 - x0) / span).clamp(0.0, 1.0);
            let cx = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).clamp(0.0, 1.0);
            let c = mix_rgb(left, right, t);
            for y in (y0.floor() as i32).max(0)..(y1.ceil() as i32).min(h) {
                let cy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).clamp(0.0, 1.0);
                Self::put(px, w, h, x, y, c, cx * cy, true);
            }
        }
    }

    fn outline(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, t: f32, rgb: Rgb, a: f32) {
        self.rect(x0, y0, x1, y0 + t, rgb, a, true);
        self.rect(x0, y1 - t, x1, y1, rgb, a, true);
        self.rect(x0, y0 + t, x0 + t, y1 - t, rgb, a, true);
        self.rect(x1 - t, y0 + t, x1, y1 - t, rgb, a, true);
    }

    /// A shape by its signed distance (negative inside) over its box, smoothed at the edge.
    fn shape(&mut self, (x0, y0, x1, y1): (f32, f32, f32, f32), rgb: Rgb, a: f32, solid: bool, d: impl Fn(f32, f32) -> f32) {
        let (w, h) = (self.w, self.h);
        let px = self.px();
        for y in (y0.floor() as i32 - 1).max(0)..(y1.ceil() as i32 + 1).min(h) {
            for x in (x0.floor() as i32 - 1).max(0)..(x1.ceil() as i32 + 1).min(w) {
                let cover = (0.5 - d(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                if cover > 0.0 {
                    Self::put(px, w, h, x, y, rgb, a * cover, solid);
                }
            }
        }
    }

    fn capsule(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: Rgb) {
        let r = h / 2.0;
        let (ax, bx, cy) = (x + r, x + w - r, y + r);
        self.shape((x, y, x + w, y + h), rgb, 1.0, true, |px, py| {
            let qx = px.clamp(ax, bx);
            ((px - qx).powi(2) + (py - cy).powi(2)).sqrt() - r
        });
    }

    fn disc(&mut self, cx: f32, cy: f32, r: f32, rgb: Rgb) {
        self.shape((cx - r, cy - r, cx + r, cy + r), rgb, 1.0, true, |px, py| ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r);
    }

    fn ring(&mut self, cx: f32, cy: f32, r: f32, t: f32, rgb: Rgb) {
        self.shape((cx - r - t, cy - r - t, cx + r + t, cy + r + t), rgb, 1.0, true, |px, py| {
            (((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r).abs() - t / 2.0
        });
    }

    fn line(&mut self, (ax, ay): (f32, f32), (bx, by): (f32, f32), t: f32, rgb: Rgb) {
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let r = t / 2.0;
        let b = (ax.min(bx) - r, ay.min(by) - r, ax.max(bx) + r, ay.max(by) + r);
        self.shape(b, rgb, 1.0, true, |px, py| {
            let s = (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0);
            ((px - ax - s * dx).powi(2) + (py - ay - s * dy).powi(2)).sqrt() - r
        });
    }

    /// A chevron pointing left or right, its middle at `(x, y)`, `h` high.
    fn chevron(&mut self, x: f32, y: f32, h: f32, right: bool, rgb: Rgb) {
        let w = h * 0.45 * if right { 1.0 } else { -1.0 };
        let t = (h * 0.13).max(1.4);
        self.line((x - w / 2.0, y - h / 2.0), (x + w / 2.0, y), t, rgb);
        self.line((x + w / 2.0, y), (x - w / 2.0, y + h / 2.0), t, rgb);
    }

    /// The picture as RGBA: GDI's letters (alpha left at 0) made solid.
    fn finish(mut self) -> Vec<[u8; 4]> {
        if !fast_paint() {
            return self.px().chunks_exact(4).map(|p| [p[2], p[1], p[0], if p[3] == 0 { 255 } else { p[3] }]).collect();
        }
        to_rgba(self.px())
    }
}

/// `LARP_MENU_FAST_PAINT` (default on, `0`/`off` = the painting as before): same pixels, less
/// work. Source: larpcity 35b5a06d (Antoan Peychev).
fn fast_paint() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_MENU_FAST_PAINT"))
}

/// BGRA pixels to RGBA, an alpha GDI left at 0 made 255 ([`Canvas::finish`]): a word at a
/// time, with no branch. Pixels that do not start on a word (never a DIB section's, which
/// start on a page) take the same conversion from their bytes.
fn to_rgba(px: &[u8]) -> Vec<[u8; 4]> {
    fn rgba(bgra: u32) -> [u8; 4] {
        let rgba = (bgra & 0xFF00_FF00) | (bgra >> 16 & 0xFF) | (bgra & 0xFF) << 16;
        (rgba | (u32::from(rgba >> 24 == 0) * 0xFF00_0000)).to_le_bytes()
    }
    // SAFETY: `align_to` is an unsafe fn; any 4 initialised bytes are a valid `u32`.
    let (head, words, tail) = unsafe { px.align_to::<u32>() };
    if head.is_empty() && tail.is_empty() {
        words.iter().map(|&w| rgba(u32::from_le(w))).collect()
    } else {
        px.chunks_exact(4).map(|p| rgba(u32::from_le_bytes([p[0], p[1], p[2], p[3]]))).collect()
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: objects created by `new` and `font`, deselected before deletion.
        unsafe {
            SelectObject(self.dc, self.old);
            for &f in self.fonts.values() {
                DeleteObject(f);
            }
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

fn mix(a: u8, b: u8, t: f32) -> u8 {
    (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round().clamp(0.0, 255.0) as u8
}

fn mix_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    (mix(a.0, b.0, t), mix(a.1, b.1, t), mix(a.2, b.2, t))
}

/// The reference's measures scaled into the picture: `k` reference pixels to one, and the
/// 16:9 area's corner.
#[derive(Clone, Copy)]
struct Geo {
    k: f32,
    ox: f32,
    oy: f32,
    /// The text's own scale ([`TEXTS`]).
    text: f32,
}

impl Geo {
    fn x(&self, v: f32) -> f32 {
        self.ox + v * self.k
    }
    fn y(&self, v: f32) -> f32 {
        self.oy + v * self.k
    }
    fn s(&self, v: f32) -> f32 {
        v * self.k
    }
    fn px(&self, v: f32) -> u32 {
        (v * self.k * self.text).round().max(8.0) as u32
    }
}

/// A row's control at the right of the list, its middle at `mid`.
#[allow(clippy::too_many_arguments)]
fn draw_control(
    c: &mut Canvas,
    geo: Geo,
    control: Control,
    value: &str,
    values: &[String],
    mid: f32,
    arrow_right: f32,
    picked: bool,
    dim: bool,
    font: Font,
    label_end: f32,
    yes_no: (&str, &str),
    theme: Palette,
) {
    let ink = if picked { theme.ink } else if dim { theme.dim } else { WHITE };
    let chevron_h = geo.s(17.0);
    match control {
        Control::Switch(on) => {
            // The word, then the switch at the right.
            let (x, wd, ht) = (geo.x(875.0), geo.s(61.0), geo.s(28.0));
            let track = match (theme.coast, on, picked) {
                (true, true, _) => (7, 117, 108),
                (true, false, _) => (78, 101, 118),
                (false, true, _) => PINK,
                (false, false, true) => (0xB9, 0xA6, 0xBE),
                (false, false, false) => (0x8F, 0x7B, 0x96),
            };
            c.capsule(x, mid - ht / 2.0, wd, ht, track);
            let r = ht / 2.0 - geo.s(3.0);
            let cx = if on { x + wd - ht / 2.0 } else { x + ht / 2.0 };
            c.disc(cx, mid, r, IVORY);
            c.text_right(geo.x(855.0), mid, if on { yes_no.0 } else { yes_no.1 }, font, ink);
        }
        Control::Choice => {
            // As Darner's: the value, its place in the list ("1 / 4"), then both arrows at the right.
            let left = geo.x(arrow_right - 36.0);
            let right = geo.x(arrow_right);
            let at = values.iter().position(|v| v == value);
            let mut end = geo.x(855.0);
            // Long lists already show their position on the right.
            if let (Some(i), true) = (at, values.len() > 1 && !theme.coast) {
                let count = format!("{}  /  {}", i + 1, values.len());
                c.text_right(end, mid, &count, font, ink);
                end -= c.width(&count, font) + geo.s(26.0);
            }
            let room = (end - label_end - geo.s(40.0)).max(if theme.coast { 0.0 } else { geo.s(200.0) });
            let shown = c.fitted(value, font, room);
            c.text_right(end, mid, &shown, font, ink);
            if values.len() > 1 {
                c.chevron(left, mid, chevron_h, false, ink);
                c.chevron(right, mid, chevron_h, true, ink);
            }
        }
    }
}

/// A button's word and its key at the foot, ending at `right`. Where it begins.
#[allow(clippy::too_many_arguments)]
fn foot_button(c: &mut Canvas, geo: Geo, right: f32, mid: f32, word: &str, key: char, pad: bool, ps: bool, px: u32) -> f32 {
    let r = geo.s(17.0) * geo.text;
    let gap = geo.s(14.0) * geo.text;
    let key_font = (HEAD_FACE, geo.px(19.0), 400);
    let boxed = |c: &mut Canvas, k: &str| {
        let kw = c.width(k, key_font);
        let key_w = kw + geo.s(22.0);
        c.outline(right - key_w, mid - r, right, mid + r, geo.s(2.0).max(1.0), WHITE, 1.0);
        c.text(right - key_w + geo.s(11.0), mid, k, key_font, WHITE);
        key_w
    };
    let key_w = if key == 'T' {
        boxed(c, if ps { "L1 / R1" } else if pad { "LB / RB" } else { "Q / E" })
    } else if ps {
        boxed(c, match key { 'A' => "CROSS", 'X' => "SQUARE", _ => "CIRCLE" })
    } else if pad {
        let cx = right - r;
        c.ring(cx, mid, r - geo.s(1.0), geo.s(2.2), WHITE);
        let k = key.to_string();
        let kf = (HEAD_FACE, geo.px(22.0), 400);
        let kw = c.width(&k, kf);
        c.text(cx - kw / 2.0, mid, &k, kf, WHITE);
        2.0 * r
    } else {
        boxed(
            c,
            match key {
                'A' => "ENTER",
                'X' => "BKSP",
                'Y' => "F",
                _ => "ESC",
            },
        )
    };
    let font = (HEAD_FACE, px, 400);
    let ww = c.width(word, font);
    let x = right - key_w - gap - ww;
    c.text(x, mid, word, font, WHITE);
    x
}

/// `LARP_MENU_TAB_SOLID` (default on, `0`/`off` = as before): the tab shown is
/// painted solid on a see-through menu. Source: larpcity 8065ceb (Magn-coder).
fn tab_solid() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_MENU_TAB_SOLID"))
}

/// The picture of `v` for an output `w` x `h`; where it put what the mouse
/// can point at is kept for [`mouse`].
fn paint(v: &View, w: u32, h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    let (picture, found) = paint_hits(v, w, h)?;
    *hits() = Some(found);
    Some(picture)
}

/// [`paint`], with where it put the rows, values and tabs.
fn paint_hits(v: &View, w: u32, h: u32) -> Option<((u32, u32, Vec<[u8; 4]>), Hits)> {
    draw_view(v, w, h, palette(coast_on()))
}

fn draw_view(v: &View, w: u32, h: u32, theme: Palette) -> Option<((u32, u32, Vec<[u8; 4]>), Hits)> {
    if w < 64 || h < 36 {
        return None;
    }
    let mut c = Canvas::new(w, h, v.chinese)?;
    let k = (w as f32 / 1920.0).min(h as f32 / 1080.0);
    let geo = Geo { k, ox: (w as f32 - 1920.0 * k) / 2.0, oy: (h as f32 - 1080.0 * k) / 2.0, text: v.text };
    // Keep the player's exact transparency preference across both styles.
    {
        let alpha = (255.0 * (1.0 - f32::from(v.see) / 100.0)).round() as u8;
        let (fw, fh) = ((w.max(2) - 1) as f32, (h.max(2) - 1) as f32);
        let px = c.px();
        let row = w as usize * 4;
        let fast = fast_paint();
        // A row is made of its two ends' colours alone, and those change every few rows at
        // most: a row with the same ends as the one above is a copy of it.
        let mut above = None;
        for y in 0..h as usize {
            let t = y as f32 / fh;
            let [tl, bl, tr, br] = theme.corners;
            let (l, r) = (mix_rgb(tl, bl, t), mix_rgb(tr, br, t));
            if fast {
                if above == Some((l, r)) {
                    px.copy_within((y - 1) * row..y * row, y * row);
                    continue;
                }
                above = Some((l, r));
            }
            for x in 0..w as usize {
                let col = mix_rgb(l, r, x as f32 / fw);
                let i = (y * w as usize + x) * 4;
                px[i..i + 4].copy_from_slice(&[col.2, col.1, col.0, alpha]);
            }
        }
    }
    let line_t = geo.s(1.5).max(1.0);
    let coast = theme.coast;
    let body = if coast { "Segoe UI" } else { BODY_FACE };
    let face = if coast { "Bahnschrift SemiBold" } else { HEAD_FACE };
    let tab_font = (face, geo.px(if coast { 24.0 } else { 27.0 }), 400);
    let heading_font = (face, geo.px(if coast { 30.0 } else { 35.0 }), 400);
    let label_font = (body, geo.px(if coast { 29.0 } else { 24.0 }), 400);
    let help_font = (body, geo.px(if coast { 28.0 } else { 25.0 }), 400);
    let help_strong = (body, geo.px(if coast { 28.0 } else { 25.0 }), 600);
    let mut found = Hits::default();
    let to_ref = |x: f32| (x - geo.ox) / geo.k;

    // The title and the tabs.
    if coast {
        let mark = geo.x(53.0);
        c.disc(mark, geo.y(40.0), geo.s(18.0), theme.alert);
        for (dy, half) in [(44.0, 21.0), (53.0, 17.0), (62.0, 9.0)] {
            c.rect(mark - geo.s(half), geo.y(dy - 2.0), mark + geo.s(half), geo.y(dy + 2.0), theme.ink, 1.0, true);
        }
        c.text(geo.x(89.0), geo.y(43.0), &v.title, (face, geo.px(33.0), 400), WHITE);
        c.rect(geo.x(33.0), geo.y(140.0), geo.x(1869.0), geo.y(140.0) + line_t, theme.dim, 0.25, false);
        c.rect(geo.x(33.0), geo.y(1004.0), geo.x(1869.0), geo.y(1004.0) + line_t, theme.dim, 0.25, false);
    } else {
        c.text(geo.x(33.0), geo.y(45.0), &v.title, (TITLE_FACE, geo.px(37.0), 400), WHITE);
    }
    // As Darner's tab bar: a narrow strip over the list's width, each tab a light see-through
    // block as wide as its name, slanted at both sides, the tab shown white with dark letters.
    // What does not fit is hidden, faded out where it begins; the strip slides so the tab shown
    // is in sight. The keys that turn the tabs at both ends.
    let (ty0, ty1) = (geo.y(TAB_Y.0), geo.y(TAB_Y.1));
    let tmid = (ty0 + ty1) / 2.0;
    let (key_l, key_r) = if v.playstation { ("L1", "R1") } else if v.pad { ("LB", "RB") } else { ("Q", "E") };
    let (room0, room1) = (geo.x(76.0), geo.x(985.0));
    let (pad_x, gap, slant, fade) = (geo.s(15.0), geo.s(6.0), geo.s(if coast { 0.0 } else { 6.0 }), geo.s(56.0));
    let widths: Vec<f32> = v.tabs.iter().map(|n| c.width(n, tab_font) + 2.0 * pad_x).collect();
    let mut starts = Vec::with_capacity(widths.len());
    let mut x = 0.0;
    for wd in &widths {
        starts.push(x);
        x += wd + gap;
    }
    let row_len = x - gap;
    let room = room1 - room0;
    let shown_end = starts[v.tab] + widths[v.tab] + if v.tab + 1 < widths.len() { fade } else { 0.0 };
    let shift = (shown_end - room).max(0.0).min((row_len - room).max(0.0));
    // The strip's ground before the tabs: what hidden parts and the fade go back to.
    let (sx0, sx1) = (0u32, ((room1 + slant * 2.0 + geo.s(400.0)) as u32).min(w));
    let (sy0, sy1) = ((ty0.floor() as u32).saturating_sub(1), (ty1.ceil() as u32 + 1).min(h));
    let ground: Vec<[u8; 4]> = {
        let bits = c.px();
        (sy0..sy1)
            .flat_map(|y| (sx0..sx1).map(move |x| (x, y)))
            .map(|(x, y)| {
                let i = ((y * w + x) * 4) as usize;
                [bits[i], bits[i + 1], bits[i + 2], bits[i + 3]]
            })
            .collect()
    };
    for (i, name) in v.tabs.iter().enumerate() {
        let x0 = room0 + starts[i] - shift;
        let x1 = x0 + widths[i];
        if x1 <= room0 - slant || x0 >= room1 + slant {
            continue;
        }
        let active = i == v.tab;
        let (hh, s) = (ty1 - ty0, slant);
        // Both sides lean as "/": the bottom further left than the top.
        c.shape((x0 - s, ty0, x1 + s, ty1), theme.accent, if active { 1.0 } else { 0.16 }, tab_solid() || !active, |px, py| {
            let off = s * ((py - ty0) / hh - 0.5);
            (x0 - off - px).max(px - (x1 - off)).max(ty0 - py).max(py - ty1)
        });
        let tw = c.width(name, tab_font);
        c.text(x0 + (widths[i] - tw) / 2.0, tmid, name, tab_font, if active { theme.ink } else { WHITE });
        found.tabs.push((to_ref(x0.max(room0)), to_ref(x1.min(room1)), i));
    }
    // Past the ends: the ground again; just inside an end with more hidden past it, a fade to it.
    let (hidden_l, hidden_r) = (shift > 0.5, row_len - shift > room + 0.5);
    {
        let out = c.px();
        for y in sy0..sy1 {
            for x in sx0..sx1 {
                let fx = x as f32 + 0.5;
                let back = if fx < room0 || fx > room1 {
                    1.0
                } else if hidden_r && fx > room1 - fade {
                    (fx - (room1 - fade)) / fade
                } else if hidden_l && fx < room0 + fade {
                    ((room0 + fade) - fx) / fade
                } else {
                    0.0
                };
                if back > 0.0 {
                    let g = ground[((y - sy0) * (sx1 - sx0) + (x - sx0)) as usize];
                    let (i, k) = (((y * w + x) * 4) as usize, back.min(1.0));
                    for b in 0..3 {
                        out[i + b] = (f32::from(out[i + b]) * (1.0 - k) + f32::from(g[b]) * k).round() as u8;
                    }
                    // GDI's letters leave the alpha at 0: the ground's is kept.
                    out[i + 3] = g[3].max(out[i + 3]);
                }
            }
        }
    }
    let right_key = (room0 + row_len.min(room) + geo.s(35.0)).min(room1 + geo.s(35.0));
    for (n, (kname, kx)) in [(key_l, geo.x(48.0)), (key_r, right_key)].into_iter().enumerate() {
        let kf = (HEAD_FACE, geo.px(19.0), 700);
        let kw = c.width(kname, kf);
        let (bw, bh) = ((kw + geo.s(12.0)).max(geo.s(30.0)), geo.s(22.0));
        found.keys[n] = (to_ref(kx - bw / 2.0 - geo.s(6.0)), to_ref(kx + bw / 2.0 + geo.s(6.0)));
        c.rect(kx - bw / 2.0, tmid - bh / 2.0, kx + bw / 2.0, tmid + bh / 2.0, WHITE, 1.0, true);
        c.text(kx - kw / 2.0, tmid, kname, kf, theme.ink);
    }

    // The list: rows always 68 high (the list scrolls), a heading 68 high with 30 before it.
    let (top, bottom): (f32, f32) = (LIST_TOP, LIST_BOTTOM);
    let (ys, content_end) = list_bounds(&v.lines);
    let scroll = match v.scroll {
        Some(kept) => kept,
        None => {
            let mut scroll: f32 = 0.0;
            if let Some(&(_, end)) = ys.get(v.picked) {
                let at = v.picked;
                let first = if at > 0 && matches!(v.lines[at - 1], Line::Heading(_)) { at - 1 } else { at };
                if end > bottom {
                    scroll = end - bottom;
                }
                if ys[first].0 - scroll < top {
                    scroll = ys[first].0 - top;
                }
            }
            scroll.clamp(0.0, (content_end - bottom).max(0.0))
        }
    };
    let (lx0, lx1) = LIST_X;
    let arrow_right = ARROW_RIGHT;
    let yes_no = (t("menu.choice.on"), t("menu.choice.off"));
    let mut counter = (0, 0);
    for (i, (l, &(y0, y1))) in v.lines.iter().zip(&ys).enumerate() {
        if matches!(l, Line::Row { .. }) {
            counter.1 += 1;
            if i == v.picked {
                counter.0 = counter.1;
            }
        }
        let (y0, y1) = (y0 - scroll, y1 - scroll);
        if y0 < top - 0.5 || y1 > bottom + 0.5 {
            continue;
        }
        // A heading is not left at the foot without its first row.
        if matches!(l, Line::Heading(_)) && ys.get(i + 1).is_some_and(|&(_, next)| next - scroll > bottom + 0.5) {
            continue;
        }
        let mid = geo.y((y0 + y1) / 2.0);
        match l {
            Line::Heading(title) => c.text(geo.x(lx0), geo.y(y0 + 35.0), title, heading_font, theme.accent),
            Line::Row { label, value, values, control, dim, pending } => {
                found.rows.push((y0, y1, counter.1 - 1, *control == Control::Choice && values.len() > 1));
                let picked = i == v.picked;
                let ink = if picked { theme.ink } else if *dim { theme.dim } else { WHITE };
                if picked {
                    c.gradient(geo.x(lx0), geo.y(y0 + 2.0), geo.x(lx1), geo.y(y1 - 2.0), theme.selection[0], theme.selection[1]);
                } else {
                    c.rect(geo.x(lx0), geo.y(y1) - line_t, geo.x(950.0), geo.y(y1), WHITE, 0.18, false);
                }
                if *pending {
                    c.disc(geo.x(lx0 + 7.0), mid, geo.s(3.5), if coast && picked { theme.ink } else { theme.alert });
                }
                let label = c.fitted(label, label_font, geo.s(520.0));
                c.text(geo.x(lx0 + 16.0), mid, &label, label_font, ink);
                let label_end = geo.x(lx0 + 16.0) + c.width(&label, label_font);
                draw_control(&mut c, geo, *control, value, values, mid, arrow_right, picked, *dim, label_font, label_end, yes_no, theme);
            }
        }
    }
    // Where the row picked is in the list, under it at the left: "17 / 24".
    if counter.0 > 0 {
        found.owner = (v.tab, counter.0 - 1);
        let (cf, cy) = ((BODY_FACE, geo.px(23.0), 400), geo.y(879.0));
        let here = counter.0.to_string();
        let rest = format!("  /  {}", counter.1);
        c.text(geo.x(lx0), cy, &here, cf, WHITE);
        let hw = c.width(&here, cf);
        c.text(geo.x(lx0) + hw, cy, &rest, cf, theme.dim);
    }
    // More above or below: a thin light bar at the list's right, as long as the part shown.
    let total = content_end - top;
    if total > bottom - top + 0.5 {
        let (bx0, bx1) = (geo.x(978.0), geo.x(985.0));
        let shown = (bottom - top) / total;
        let t0 = top + (bottom - top) * (scroll / total);
        let t1 = (t0 + (bottom - top) * shown).min(bottom);
        c.rect(bx0, geo.y(t0), bx1, geo.y(t1), theme.accent, if coast { 0.85 } else { 0.3 }, true);
    }

    // The help on the right: the title level with the first heading, a pink line under it,
    // then the text 39 a line, the values to choose from 38 a line, then the notes. The
    // notes keep their room, the options list a few values at least (it shows a page of
    // them at a time when they do not all fit), and the help gives way last.
    let (hx0, hx1) = HELP_X;
    let mut hy = top;
    let title = if coast { c.fitted(&v.help_title, heading_font, geo.s(hx1 - hx0)) } else { v.help_title.clone() };
    c.text(geo.x(hx0), geo.y(hy + 35.0), &title, heading_font, WHITE);
    c.rect(geo.x(hx0), geo.y(hy + 63.0), geo.x(hx1), geo.y(hy + 63.0) + line_t, theme.alert, 0.9, true);
    hy += 109.0;
    let step = 39.0;
    let room_w = geo.s(hx1 - hx0);
    let warn_font = (body, geo.px(if coast { 25.0 } else { 23.0 }), 400);
    let mut note_lines: Vec<(String, Rgb, Font)> = Vec::new();
    for note in &v.notes {
        // A line after a tab: plain help under the pink warning, in white.
        let (warn, plain) = note.split_once('\t').unwrap_or((note.as_str(), ""));
        for (part, ink, f) in [(warn, theme.alert, warn_font), (plain, WHITE, help_font)] {
            for l in c.wrap(part, f, room_w) {
                note_lines.push((l, ink, f));
            }
        }
    }
    let notes_h = if note_lines.is_empty() { 0.0 } else { 17.0 + note_lines.len() as f32 * step };
    let listed = v.options.len() > 1;
    let options_last = OPTIONS_LAST.min(NOTES_LAST - notes_h);
    let mut help = c.wrap(&v.help_text, help_font, room_w);
    if listed {
        let want = v.options.len().min(OPTIONS_LEAST) as f32;
        let room = options_last - hy - 58.0 - (want - 1.0) * 38.0;
        let most = ((room / step).floor().max(3.0)) as usize;
        if help.len() > most {
            help.truncate(most);
            if let Some(last) = help.last_mut() {
                *last = c.fitted(&format!("{last} …"), help_font, room_w);
            }
        }
    }
    for l in &help {
        c.text(geo.x(hx0), geo.y(hy), l, help_font, WHITE);
        hy += step;
    }
    if listed {
        hy += 18.0;
        c.text(geo.x(hx0), geo.y(hy), &v.words.options, help_strong, theme.accent);
        let first_mid = hy + 40.0;
        let len = v.options.len();
        let slots = ((((options_last - first_mid) / 38.0).floor().max(0.0)) as usize + 1).min(len);
        let focus = v.choosing.or_else(|| v.options.iter().position(|o| o.1)).unwrap_or(0);
        let first = options_window(len, slots, focus);
        if slots < len {
            // Which of them are shown: "11-20 / 31".
            let shown = format!("{}-{}  /  {len}", first + 1, first + slots);
            c.text_right(geo.x(hx1), geo.y(hy), &shown, warn_font, theme.dim);
        }
        hy = first_mid;
        for (n, (o, current)) in v.options.iter().enumerate().skip(first).take(slots) {
            if v.choosing == Some(n) {
                c.rect(geo.x(hx0), geo.y(hy - 19.0), geo.x(hx1), geo.y(hy + 19.0), WHITE, 0.25, true);
                c.rect(geo.x(hx0), geo.y(hy - 19.0), geo.x(hx0 + 6.0), geo.y(hy + 19.0), theme.alert, 0.9, true);
            }
            let f = if *current { help_strong } else { help_font };
            let ink = if !*current { WHITE } else if coast { theme.accent } else { IVORY };
            if coast && *current {
                c.disc(geo.x(hx0 + 15.0), geo.y(hy), geo.s(5.0), ink);
            }
            let value = if coast { c.fitted(o, f, room_w - geo.s(26.0)) } else { o.clone() };
            c.text(geo.x(hx0 + 26.0), geo.y(hy), &value, f, ink);
            found.options.push((hy - 19.0, hy + 19.0, v.option_indexes.get(n).copied().unwrap_or(n)));
            hy += 38.0;
        }
    }
    if !note_lines.is_empty() {
        hy += 18.0;
        for (l, ink, f) in &note_lines {
            if hy > NOTES_LAST {
                break;
            }
            c.text(geo.x(hx0), geo.y(hy), l, *f, *ink);
            hy += step;
        }
    }

    // The foot: what the menu says, and the buttons.
    let foot_mid = geo.y(1036.0);
    let foot_px = geo.px(30.0);
    let mut right = geo.x(1884.0);
    for (word, key) in v.words.buttons.iter().rev() {
        right = foot_button(&mut c, geo, right, foot_mid, word, *key, v.pad, v.playstation, foot_px);
        right -= geo.s(36.0);
    }
    if let Some(note) = &v.foot_note {
        let f = (BODY_FACE, geo.px(24.0), 400);
        let beside = right - geo.x(33.0);
        let (mid, room) = if c.width(note, f) <= beside { (foot_mid, beside) } else { (geo.y(990.0), geo.s(1851.0)) };
        let note = c.fitted(note, f, room);
        c.text(geo.x(33.0), mid, &note, f, theme.alert);
    }

    Some(((w, h, c.finish()), found))
}


#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> View {
        let row = |label: &str, control| Line::Row {
            label: label.into(),
            value: "b".into(),
            values: vec!["a".into(), "b".into()],
            control,
            dim: false,
            pending: true,
        };
        View {
            scroll: None,
            chinese: false,
            title: "LARP SETTINGS".into(),
            tabs: (0..3).map(|i| format!("TAB NUMBER {i}")).collect(),
            tab: 1,
            lines: vec![Line::Heading("H".into()), row("one", Control::Choice), row("two", Control::Switch(true))],
            picked: 1,
            help_title: "T".into(),
            help_text: "some help text that wraps".into(),
            options: vec![("a".into(), true), ("b".into(), false)],
            option_indexes: Vec::new(),
            choosing: None,
            notes: vec!["note\tplain".into()],
            foot_note: Some("pending".into()),
            pad: false,
            playstation: false,
            see: 20,
            text: 1.0,
            words: Words {
                options: "Options".into(),
                buttons: vec![("TAB".into(), 'T'), ("SELECT".into(), 'A'), ("BACK".into(), 'B')],
            },
        }
    }

    #[test]
    fn mouse_speed_clicks_and_steps_share_one_default() {
        for def in larp_game::settings::SETTINGS {
            let order = option_order(def);
            let Some(mid) = menu::mouse_neutral(def) else {
                assert_eq!(order, (0..=def.choices.len()).collect::<Vec<_>>());
                continue;
            };
            assert_eq!(order.len(), def.choices.len());
            assert_eq!(order[mid], 0);
            assert_eq!(option_index(def, mid + 1), 0);
            let n = def.choices.len() + 1;
            for pair in order.windows(2) {
                assert_eq!(menu::step_choice(def, pair[0], 1, n), pair[1]);
                assert_eq!(menu::step_choice(def, pair[1], n - 1, n), pair[0]);
            }
        }
    }

    /// Moving up from the bottom moves the highlight, not the list, and a
    /// heading stays with its first row (larpcity b485fb5).
    #[test]
    fn moving_up_keeps_the_list_in_place() {
        let row = || Line::Row {
            label: "o".into(),
            value: "b".into(),
            values: vec!["a".into(), "b".into()],
            control: Control::Choice,
            dim: false,
            pending: false,
        };
        let mut lines: Vec<Line> = (0..24).map(|_| row()).collect();
        let last = kept_scroll(&lines, 23, 0.0);
        let (ys, _) = list_bounds(&lines);
        assert_eq!(ys[23].1 - last, LIST_BOTTOM);
        assert_eq!(kept_scroll(&lines, 22, last), last);
        assert_eq!(kept_scroll(&lines, 0, last), 0.0);
        lines[9] = Line::Heading("section".into());
        let up = kept_scroll(&lines, 10, kept_scroll(&lines, 23, 0.0));
        let (ys, _) = list_bounds(&lines);
        assert_eq!(ys[9].0 - up, LIST_TOP);
    }

    #[test]
    fn paints() {
        let (w, h, px) = paint(&sample(), 1280, 720).expect("painted");
        assert_eq!(px.len(), (w * h) as usize);
        assert!(px.iter().any(|p| p[3] == 255));
        // The background is see-through.
        assert!(px.iter().any(|p| p[3] == 204));
    }

    #[test]
    fn options_pages() {
        assert_eq!(options_window(5, 10, 4), 0);
        assert_eq!(options_window(31, 10, 0), 0);
        assert_eq!(options_window(31, 10, 9), 0);
        assert_eq!(options_window(31, 10, 10), 10);
        assert_eq!(options_window(31, 10, 30), 21);
        assert_eq!(options_window(31, 0, 30), 0);
        // Every focus is in sight.
        for focus in 0..31 {
            let first = options_window(31, 7, focus);
            assert!((first..first + 7).contains(&focus));
        }
    }

    /// A long list is shown a page at a time, the chosen value in it.
    #[test]
    fn long_options_are_paged() {
        let mut v = sample();
        v.options = (0..31).map(|i| (format!("value {i}"), i == 0)).collect();
        v.help_text = "word ".repeat(120);
        v.choosing = Some(27);
        let (_, h) = paint_hits(&v, 1920, 1080).expect("painted");
        assert!(h.options.len() >= OPTIONS_LEAST && h.options.len() < 31);
        assert!(h.options.iter().any(|o| o.2 == 27));
        assert!(h.options.iter().all(|o| o.1 <= OPTIONS_LAST + 19.5));
    }

    #[test]
    fn mouse_points() {
        // A 32:9 client: the picture's 16:9 area is in the middle.
        let (x, y) = menu::reference_point(2560.0, 720.0, 5120.0, 1440.0);
        assert!((x - 960.0).abs() < 0.01 && (y - 540.0).abs() < 0.01);
        let (x, _) = menu::reference_point(1280.0, 0.0, 5120.0, 1440.0);
        assert!((x - 0.0).abs() < 0.01);
        let h = Hits {
            owner: (0, 1),
            rows: vec![(171.0, 239.0, 0, true), (239.0, 307.0, 1, false)],
            options: vec![(300.0, 338.0, 0), (338.0, 376.0, 1)],
            tabs: vec![(76.0, 300.0, 0), (306.0, 500.0, 1)],
            keys: [(30.0, 66.0), (520.0, 560.0)],
        };
        assert_eq!(hit(&h, 200.0, 200.0), Some(Hit::Row { row: 0, arrow: None }));
        assert_eq!(hit(&h, 890.0, 200.0), Some(Hit::Row { row: 0, arrow: Some(false) }));
        assert_eq!(hit(&h, 925.0, 200.0), Some(Hit::Row { row: 0, arrow: Some(true) }));
        // A row without arrows: the whole of it is the row.
        assert_eq!(hit(&h, 925.0, 250.0), Some(Hit::Row { row: 1, arrow: None }));
        assert_eq!(hit(&h, 200.0, 400.0), None);
        assert_eq!(hit(&h, 1300.0, 340.0), Some(Hit::Value(1)));
        assert_eq!(current_hit(&h, 0, 1, 1300.0, 340.0), Some(Hit::Value(1)));
        assert_eq!(current_hit(&h, 0, 0, 1300.0, 340.0), None);
        assert_eq!(current_hit(&h, 1, 1, 1300.0, 340.0), None);
        assert_eq!(hit(&h, 400.0, 90.0), Some(Hit::Tab(1)));
        assert_eq!(hit(&h, 40.0, 90.0), Some(Hit::Turn(false)));
        assert_eq!(hit(&h, 540.0, 90.0), Some(Hit::Turn(true)));
    }

    #[test]
    fn finish_gives_rgba_with_gdi_letters_solid() {
        let mut c = Canvas::new(3, 1, false).unwrap();
        c.px().copy_from_slice(&[1, 2, 3, 0, 10, 20, 30, 204, 7, 8, 9, 255]);
        assert_eq!(c.finish(), [[3, 2, 1, 255], [30, 20, 10, 204], [9, 8, 7, 255]]);
        // The same pixels one byte off a word: the byte path gives the same.
        let mut bytes = vec![0u8; 13];
        bytes[1..].copy_from_slice(&[1, 2, 3, 0, 10, 20, 30, 204, 7, 8, 9, 255]);
        let off = &bytes[1..];
        assert_ne!(off.as_ptr() as usize % 4, 0, "the slice is meant to be off a word");
        assert_eq!(to_rgba(off), [[3, 2, 1, 255], [30, 20, 10, 204], [9, 8, 7, 255]]);
    }

    #[test]
    fn rect_fills_as_each_pixel_put() {
        let (w, h) = (40, 24);
        let rects = [
            (0.0, 0.0, 40.0, 24.0, 1.0),
            (2.3, 1.6, 30.7, 20.2, 1.0),
            (-5.5, 3.0, 12.25, 9.75, 1.0),
            (4.0, 4.0, 4.6, 30.0, 1.0),
            (1.5, 2.5, 38.5, 21.5, 0.6),
            (10.0, 10.0, 20.0, 12.0, 1.7),
        ];
        for solid in [false, true] {
            for (x0, y0, x1, y1, a) in rects {
                let start: Vec<u8> = (0..w * h * 4).map(|i| (i * 37 % 251) as u8).collect();
                let mut c = Canvas::new(w as u32, h as u32, false).unwrap();
                c.px().copy_from_slice(&start);
                c.rect(x0, y0, x1, y1, PINK, a, solid);
                let mut want = start.clone();
                for y in (y0.floor() as i32).max(0)..(y1.ceil() as i32).min(h) {
                    let cy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).clamp(0.0, 1.0);
                    for x in (x0.floor() as i32).max(0)..(x1.ceil() as i32).min(w) {
                        let cx = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).clamp(0.0, 1.0);
                        let (a, i) = ((a * cx * cy).min(1.0), ((y * w + x) * 4) as usize);
                        if a <= 0.0 {
                            continue;
                        }
                        let p = &mut want[i..i + 4];
                        (p[0], p[1], p[2]) = (mix(p[0], PINK.2, a), mix(p[1], PINK.1, a), mix(p[2], PINK.0, a));
                        if solid {
                            let old = if p[3] == 0 { 255.0 } else { f32::from(p[3]) };
                            p[3] = (old + (255.0 - old) * a).round().clamp(1.0, 255.0) as u8;
                        }
                    }
                }
                assert!(c.px() == want.as_slice(), "rect {x0},{y0} to {x1},{y1} at {a}, solid {solid}");
            }
        }
    }

    #[test]
    fn both_styles_keep_pointer_targets_at_each_text_size() {
        let mut v = sample();
        v.options = (0..21).map(|i| (format!("{}%", 50 + i * 5), i == 10)).collect();
        v.option_indexes = (0..21).map(|i| if i == 10 { 0 } else { i + 1 }).collect();
        for (_, _, scale) in TEXTS {
            v.text = scale;
            for coast in [true, false] {
                for (w, h) in [(640, 360), (848, 275)] {
                    let (_, targets) = draw_view(&v, w, h, palette(coast)).expect("menu");
                    assert_eq!(targets.rows.len(), 2);
                    assert!(targets.options.iter().any(|&(_, _, i)| i == 0));
                    for &(y0, y1, index) in &targets.options {
                        let tapped = hit(&targets, HELP_X.0 + 50.0, (y0 + y1) * 0.5);
                        assert!(matches!(tapped, Some(Hit::Value(i)) if i == index));
                    }
                }
            }
        }
    }

    #[test]
    fn painting_marks_the_rows() {
        let v = sample();
        let (_, h) = paint_hits(&v, 1920, 1080).expect("painted");
        // Two rows (the heading is not one), the first with arrows.
        assert_eq!(h.rows.iter().map(|r| (r.2, r.3)).collect::<Vec<_>>(), vec![(0, true), (1, false)]);
        assert_eq!(h.options.len(), 2);
        assert_eq!(h.tabs.first().map(|t| t.2), Some(0));
    }

    /// A picture of the look in \`LARP_MENU_SHOT\` (a .ppm file), to compare with Darner's.
    #[test]
    #[ignore = "writes a picture; run with LARP_MENU_SHOT"]
    fn look_picture() {
        let Some(path) = std::env::var_os("LARP_MENU_SHOT") else { return };
        let (w, h, px) = paint(&sample(), 1920, 1080).unwrap();
        let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
        for p in px {
            ppm.extend_from_slice(&p[..3]);
        }
        std::fs::write(path, ppm).unwrap();
    }
}
