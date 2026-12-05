//! The settings menu over the game: toggled with F10, driven by a pad's
//! d-pad or left stick, A and B and the shoulders, or by the keyboard's
//! arrows, Enter, Escape, Tab and the page keys (`crate::modules::gameinput`
//! gives the buttons held at each of its polls). While it is open, and
//! until everything is let go after it closes, the title is given no pad
//! or keyboard input. Drawn by `larp_gpu::overlay`.
//!
//! Controls follow Darner's menu (GPL-3.0) unless `LARP_MENU_DARNER_KEYS=0`:
//! F1 as well as F10 toggles, a pad's L3 and R3 together toggle, Left/Right
//! change the picked value, and the page moves on the shoulders, Tab and the
//! page keys.

use std::time::{Duration, Instant};

use larp_game::settings::{Page, When};
use larp_gpu::overlay::{self, Band, Panel, Row, Span, Tone};

use super::{Pick, QUEUED, State, file, save, state};

/// The menu's actions, as bits of what is held.
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 0x10;
pub const BACK: u32 = 0x20;
pub const PREV_PAGE: u32 = 0x40;
pub const NEXT_PAGE: u32 = 0x80;
pub const TOGGLE: u32 = 0x100;

/// Whether L3+R3 together toggle the menu: off unless
/// `LARP_MENU_STICKS=1`, since the title uses both sticks clicked itself.
pub fn sticks_menu() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_MENU_STICKS").is_ok_and(|v| v.trim() == "1"))
}

/// Darner's controls (`LARP_MENU_DARNER_KEYS`, on; `0`: larp's own).
pub fn darner_keys() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_MENU_DARNER_KEYS").map_or(true, |v| v.trim() != "0"))
}

/// The menu action of keyboard virtual key `vk` (0 for none): F10, the
/// arrows, Enter, Escape, Tab, Page Up and Page Down, and with Darner's
/// controls F1 too.
pub fn key_action(vk: u8, darner: bool) -> u32 {
    match vk {
        0x79 => TOGGLE,
        0x70 if darner => TOGGLE,
        0x26 => UP,
        0x28 => DOWN,
        0x25 => LEFT,
        0x27 => RIGHT,
        0x0D => CONFIRM,
        0x1B => BACK,
        0x09 | 0x22 => NEXT_PAGE,
        0x21 => PREV_PAGE,
        _ => 0,
    }
}

/// Both stick buttons held toggle the menu, with Darner's controls.
pub fn sticks_toggle(left: bool, right: bool, darner: bool) -> u32 {
    if darner && left && right { TOGGLE } else { 0 }
}

/// What Left/Right do with no value being chosen: with Darner's controls
/// the step (-1, 1) of the picked value, else none (they turn the page).
fn value_step(act: u32, darner: bool) -> Option<isize> {
    match (darner, act & (LEFT | RIGHT)) {
        (true, LEFT) => Some(-1),
        (true, RIGHT) => Some(1),
        _ => None,
    }
}

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);

const COLUMNS: u16 = 76;
/// Options shown at once; the list scrolls past them.
const VISIBLE: usize = 14;
const LABEL_AT: u16 = 2;
const VALUE_AT: u16 = 34;
const WHEN_AT: u16 = 60;
/// Rows of the selected option's description.
const ABOUT_ROWS: usize = 2;
/// Rows of when its change takes effect.
const EFFECT_ROWS: usize = 2;

#[derive(Default)]
pub(super) struct Menu {
    open: bool,
    page: usize,
    /// Per page: the option the cursor is on and the first one shown.
    cursor: [usize; 2],
    top: [usize; 2],
    /// While a value is being chosen: its index in the option's picks
    /// (0 the default).
    edit: Option<usize>,
    /// What was held at the last poll.
    held: u32,
    /// The direction repeating and when it repeats next.
    repeat: Option<(u32, Instant)>,
    /// Closed, and the title gets nothing until all is let go.
    swallow: bool,
    /// A line for the next panel (a refused change).
    note: Option<String>,
    /// The action row whose first Confirm was seen: the second runs it.
    confirm: Option<usize>,
}

const PAGES: [Page; 2] = [Page::Picture, Page::Untested];

/// The options of page `page`, by index into the state's.
fn on_page(s: &State, page: usize) -> Vec<usize> {
    (0..s.opts.len())
        .filter(|&i| s.opts[i].def.page == PAGES[page])
        .collect()
}

/// Where `pick` stands in an option's picks: the default first.
fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

/// The menu's share of a poll of the input: `held`, the actions held now,
/// and whether anything at all is pressed. True if the title is to get no
/// input from this poll.
pub fn input(held: u32, anything: bool) -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return false;
    };
    let pressed = held & !s.menu.held;
    s.menu.held = held;
    if pressed & TOGGLE != 0 {
        if s.menu.open {
            close(s);
        } else {
            s.menu.open = true;
            s.menu.swallow = false;
            show(s);
        }
        return true;
    }
    if !s.menu.open {
        if s.menu.swallow && anything {
            return true;
        }
        s.menu.swallow = false;
        return false;
    }
    let now = Instant::now();
    let mut act = pressed;
    match s.menu.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            s.menu.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => s.menu.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            s.menu.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    if act != 0 {
        act_on(s, act);
        if s.menu.open {
            show(s);
        }
    }
    true
}

fn close(s: &mut State) {
    s.menu.open = false;
    s.menu.edit = None;
    s.menu.repeat = None;
    s.menu.note = None;
    s.menu.confirm = None;
    s.menu.swallow = true;
    overlay::hide();
}

fn act_on(s: &mut State, act: u32) {
    let page = s.menu.page;
    let list = on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let Some(&o) = list.get(at) else { return };
    s.menu.note = None;
    // An action holds no value: Confirm asks once, then runs it.
    let action = s.opts[o].def.action();
    if !action {
        s.menu.confirm = None;
    }
    if let Some(e) = s.menu.edit {
        let n = s.opts[o].def.choices.len() + 1;
        if act & (UP | LEFT) != 0 {
            s.menu.edit = Some((e + n - 1) % n);
        } else if act & (DOWN | RIGHT) != 0 {
            s.menu.edit = Some((e + 1) % n);
        } else if act & CONFIRM != 0 {
            s.menu.edit = None;
            change(s, o, pick(e));
        } else if act & BACK != 0 {
            s.menu.edit = None;
        }
        return;
    }
    if act & UP != 0 {
        s.menu.cursor[page] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[page] = (at + 1) % list.len();
    } else if action {
        if act & (LEFT | PREV_PAGE) != 0 {
            s.menu.page = (page + PAGES.len() - 1) % PAGES.len();
        } else if act & (RIGHT | NEXT_PAGE) != 0 {
            s.menu.page = (page + 1) % PAGES.len();
        } else if act & CONFIRM != 0 {
            if s.menu.confirm == Some(o) {
                s.menu.confirm = None;
                reset_all(s);
            } else {
                s.menu.confirm = Some(o);
                s.menu.note = Some("Press Enter again to set every option back to its default.".to_owned());
            }
        } else if act & BACK != 0 {
            close(s);
            return;
        }
    } else if let Some(d) = value_step(act, darner_keys()) {
        match s.opts[o].def.env.filter(|_| s.opts[o].env.is_some()) {
            Some(var) => s.menu.note = Some(format!("Fixed by {var} in the environment: not changed here.")),
            None => {
                let n = (s.opts[o].def.choices.len() + 1) as isize;
                let to = (index(s.opts[o].wanted) as isize + d).rem_euclid(n) as usize;
                change(s, o, pick(to));
            }
        }
    } else if act & (LEFT | PREV_PAGE) != 0 {
        s.menu.page = (page + PAGES.len() - 1) % PAGES.len();
    } else if act & (RIGHT | NEXT_PAGE) != 0 {
        s.menu.page = (page + 1) % PAGES.len();
    } else if act & CONFIRM != 0 {
        match s.opts[o].def.env.filter(|_| s.opts[o].env.is_some()) {
            Some(var) => {
                s.menu.note = Some(format!(
                    "Fixed by {var} in the environment: not changed here."
                ))
            }
            None => s.menu.edit = Some(index(s.opts[o].wanted)),
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }
    // The cursor's row stays in view.
    let page = s.menu.page;
    let at = s.menu.cursor[page];
    let top = &mut s.menu.top[page];
    if at < *top {
        *top = at;
    } else if at >= *top + VISIBLE {
        *top = at + 1 - VISIBLE;
    }
}

/// The file's value of option `o` becomes `to`: written to the file at
/// once, and given to the title at once or at the next start.
fn change(s: &mut State, o: usize, to: Pick) {
    let opt = &mut s.opts[o];
    if opt.wanted == to {
        return;
    }
    let (was, def) = (opt.text(opt.wanted), opt.def);
    opt.wanted = to;
    let text = to.map_or("default", |i| def.choices[i].text);
    s.file.set(def.key, text, def.page);
    let saved = match save(&s.path, &s.file.text()) {
        Ok(()) => format!("written to {}", s.path.display()),
        Err(e) => format!("not written to {} ({e})", s.path.display()),
    };
    let opt = &mut s.opts[o];
    let when = match opt.when(s.live) {
        w @ (When::Now | When::Reset) if !def.in_block() => {
            opt.running = to;
            super::ours(def.target, to.map(|i| def.choices[i].value));
            if w == When::Now { "at once, by the layer" } else { "at the title's frame reset, which the layer asks for" }
                .to_owned()
        }
        w @ (When::Now | When::Reset) => {
            opt.queued = Some(to);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
            if w == When::Now { "at once" } else { "at once, by the title's frame reset" }.to_owned()
        }
        When::Start(why) => format!("at the next start ({why})"),
    };
    println!(
        "settings       menu: {} {} -> {}, {when}; {saved}",
        def.key,
        was,
        opt.text(to)
    );
}

/// Sets every option of the file back to default, as the menu's RESET ALL
/// row does: each one written and given to the title the way a change made
/// by hand is. An option the environment fixes stays as it is, and the
/// note says how many.
fn reset_all(s: &mut State) {
    let (indices, fixed) = to_reset(&s.opts);
    let changed = indices.len();
    for o in indices {
        change(s, o, None);
    }
    s.menu.note = Some(format!(
        "{changed} option{} set back to default in {}{}.",
        if changed == 1 { "" } else { "s" },
        s.path.display(),
        if fixed == 0 {
            String::new()
        } else {
            format!("; {fixed} left as the environment fixes them")
        }
    ));
    println!(
        "settings       menu: reset all to defaults: {changed} options written to {}{}",
        s.path.display(),
        if fixed == 0 {
            String::new()
        } else {
            format!(", {fixed} fixed by the environment")
        }
    );
}

/// The options a reset writes, and how many the environment fixes: every
/// option a value is held for, but an action and one the environment
/// fixes. Pure.
fn to_reset(opts: &[super::Opt]) -> (Vec<usize>, usize) {
    let mut indices = Vec::new();
    let mut fixed = 0;
    for (i, opt) in opts.iter().enumerate() {
        if opt.def.action() {
            continue;
        }
        if opt.env.is_some() {
            fixed += 1;
            continue;
        }
        if opt.wanted.is_some() {
            indices.push(i);
        }
    }
    (indices, fixed)
}

/// Words of `text` in lines of at most `width` characters.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().expect("one line at least");
        if !line.is_empty() && line.len() + 1 + word.len() > width {
            lines.push(word.to_owned());
        } else {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    lines
}

fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
    Span {
        column,
        text: text.into(),
        tone,
    }
}

fn row(band: Band, spans: Vec<Span>) -> Row {
    Row { band, spans }
}

fn rule() -> Row {
    row(Band::Rule, Vec::new())
}

fn when_text(when: When) -> (&'static str, Tone) {
    match when {
        When::Now => ("now", Tone::Now),
        When::Reset => ("now, resets", Tone::Now),
        When::Start(_) => ("next start", Tone::Later),
    }
}

/// The panel for the menu as it stands, shown from the next present.
fn show(s: &State) {
    let page = s.menu.page;
    let list = on_page(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let top = s.menu.top[page];
    let mut rows = Vec::new();
    let mut title = vec![span(1, "Settings", Tone::Heading)];
    let mut column = 46;
    for (i, name) in ["Picture", "Untested"].iter().enumerate() {
        let tone = if i == page { Tone::Value } else { Tone::Dim };
        let text = if i == page {
            format!("[{name}]")
        } else {
            format!(" {name} ")
        };
        let width = text.len() as u16 + 2;
        title.push(span(column, text, tone));
        column += width;
    }
    rows.push(row(Band::Title, title));
    let about_page = match PAGES[page] {
        Page::Picture => "Read in the title's code.",
        Page::Untested => "Read by the title; their effect on this host is not known.",
    };
    rows.push(row(
        Band::Plain,
        vec![
            span(1, about_page, Tone::Dim),
            span(WHEN_AT + 6, format!("{}/{}", at + 1, list.len()), Tone::Dim),
        ],
    ));
    rows.push(rule());
    for slot in 0..VISIBLE {
        let Some(&o) = list.get(top + slot) else {
            rows.push(row(Band::Plain, Vec::new()));
            continue;
        };
        let opt = &s.opts[o];
        let selected = top + slot == at;
        let label_tone = if selected { Tone::Heading } else { Tone::Text };
        let mut spans = vec![span(LABEL_AT, opt.def.label, label_tone)];
        match (&opt.env, s.menu.edit.filter(|_| selected)) {
            (Some((text, _)), _) => {
                spans.push(span(VALUE_AT, text.clone(), Tone::Fixed));
                spans.push(span(WHEN_AT, "environment", Tone::Fixed));
            }
            (None, _) if opt.def.action() => {
                spans.push(span(VALUE_AT, "Enter", Tone::Value));
                spans.push(span(WHEN_AT, "action", Tone::Now));
            }
            (None, Some(e)) => {
                spans.push(span(
                    VALUE_AT,
                    format!("< {} >", opt.text(pick(e))),
                    Tone::Value,
                ));
                let (w, t) = when_text(opt.when(s.live));
                spans.push(span(WHEN_AT, w, t));
            }
            (None, None) => {
                spans.push(span(VALUE_AT, opt.text(opt.wanted), Tone::Value));
                let (w, t) = when_text(opt.when(s.live));
                spans.push(span(WHEN_AT, w, t));
            }
        }
        rows.push(row(
            if selected {
                Band::Selected
            } else {
                Band::Plain
            },
            spans,
        ));
    }
    rows.push(rule());
    let selected = list.get(at).map(|&o| &s.opts[o]);
    let mut about = selected.map_or_else(Vec::new, |o| wrap(o.def.about, (COLUMNS - 2) as usize));
    about.resize(ABOUT_ROWS, String::new());
    for line in about.into_iter().take(ABOUT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, Tone::Text)]));
    }
    let (effect, effect_tone, state_line) = match selected {
        Some(o) => match (&o.env, o.def.env) {
            (Some((text, _)), Some(var)) => (
                format!("Fixed by {var}={text} in the environment; the file's value is not used."),
                Tone::Fixed,
                String::new(),
            ),
            _ => {
                let when = o.when(s.live);
                let tone = if matches!(when, When::Now | When::Reset) {
                    Tone::Now
                } else {
                    Tone::Later
                };
                let running = if o.wanted != o.running && !matches!(when, When::Now | When::Reset) {
                    format!("This run: {}.", o.text(o.running))
                } else {
                    super::ours_status(o.def.target)
                };
                (file::when(when), tone, running)
            }
        },
        None => (String::new(), Tone::Dim, String::new()),
    };
    let mut effect = wrap(&effect, (COLUMNS - 2) as usize);
    effect.resize(EFFECT_ROWS, String::new());
    for line in effect.into_iter().take(EFFECT_ROWS) {
        rows.push(row(Band::Plain, vec![span(1, line, effect_tone)]));
    }
    let line = s.menu.note.clone().unwrap_or(state_line);
    rows.push(row(Band::Plain, vec![span(1, line, Tone::Later)]));
    if s.manager.is_none() && selected.is_some_and(|o| o.def.in_block()) {
        let last = rows.len() - 1;
        rows[last] = row(
            Band::Plain,
            vec![span(
                1,
                "No hooks for this build: the title's settings are not changed.",
                Tone::Fixed,
            )],
        );
    }
    rows.push(rule());
    let hints = if s.menu.edit.is_some() {
        "Left/Right choose   A/Enter set   B/Esc cancel"
    } else if darner_keys() {
        "Up/Down pick   Left/Right change   Enter list   Tab/LB/RB page   Esc close   F1/F10 hide"
    } else {
        "Up/Down move   Left/Right page   A/Enter change   B/Esc close   F10 hide"
    };
    rows.push(row(Band::Plain, vec![span(1, hints, Tone::Dim)]));
    overlay::show(Panel {
        columns: COLUMNS,
        rows,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f1_toggles_only_with_darner_keys() {
        assert_eq!(key_action(0x70, true), TOGGLE);
        assert_eq!(key_action(0x70, false), 0);
        assert_eq!(key_action(0x79, true), TOGGLE);
        assert_eq!(key_action(0x79, false), TOGGLE);
        assert_eq!(key_action(0x78, true), 0, "F9 stays the perf panel");
    }

    #[test]
    fn keys_map_as_before() {
        for darner in [true, false] {
            assert_eq!(key_action(0x26, darner), UP);
            assert_eq!(key_action(0x28, darner), DOWN);
            assert_eq!(key_action(0x25, darner), LEFT);
            assert_eq!(key_action(0x27, darner), RIGHT);
            assert_eq!(key_action(0x0D, darner), CONFIRM);
            assert_eq!(key_action(0x1B, darner), BACK);
            assert_eq!(key_action(0x09, darner), NEXT_PAGE);
            assert_eq!(key_action(0x22, darner), NEXT_PAGE);
            assert_eq!(key_action(0x21, darner), PREV_PAGE);
        }
    }

    #[test]
    fn both_sticks_toggle() {
        assert_eq!(sticks_toggle(true, true, true), TOGGLE);
        assert_eq!(sticks_toggle(true, false, true), 0);
        assert_eq!(sticks_toggle(false, true, true), 0);
        assert_eq!(sticks_toggle(true, true, false), 0);
    }

    #[test]
    fn left_right_change_value_or_page() {
        assert_eq!(value_step(LEFT, true), Some(-1));
        assert_eq!(value_step(RIGHT, true), Some(1));
        assert_eq!(value_step(LEFT | RIGHT, true), None);
        assert_eq!(value_step(UP, true), None);
        assert_eq!(value_step(LEFT, false), None);
        assert_eq!(value_step(RIGHT, false), None);
    }

    #[test]
    fn the_reset_writes_values_and_leaves_actions_and_the_environment() {
        let rows = super::super::layer::ROWS;
        let preload = rows.iter().find(|r| !r.is_action()).expect("a value row");
        let action = rows.iter().find(|r| r.is_action()).expect("the reset row");
        let opt = |def, wanted, env| super::super::Opt {
            def: super::super::Desc::from(def),
            wanted,
            running: wanted,
            queued: None,
            title: None,
            env,
        };
        let opts = vec![
            opt(preload, Some(0), None),
            opt(action, None, None),
            opt(preload, None, None),
            opt(preload, Some(1), Some(("LARP_X".to_owned(), 1.0))),
        ];
        assert_eq!(to_reset(&opts), (vec![0], 1));
    }
}
