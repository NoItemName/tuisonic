//! Layout and views. Also records where things are for the mouse.

use std::time::Duration;

use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Paragraph},
};
use tuisonic_app::{Action, Focus, Items, Load, Motion, Repeat, Row, Section, State, Viz};
use tuisonic_domain::{Lang, Mark, PlayState, Song, Text, Waveform, album_count, song_count};

use crate::{
    About, art,
    cover::Graphics,
    keys::Keymap,
    lyrics, menu,
    palette::{self, Palette},
    panel as settings, playlists, scan,
    stage::{KINDS, Scenery},
    theme::Theme,
    viz::Analyser,
    wave,
};

/// Clickable areas of the last frame.
#[derive(Default)]
pub(crate) struct Hits {
    /// Search box.
    pub(crate) search: Rect,
    /// Section rows.
    pub(crate) sidebar: Rect,
    /// List rows.
    pub(crate) list: Rect,
    /// Breadcrumb levels on the top border of the list, with their depth.
    pub(crate) crumbs: Vec<(Rect, usize)>,
    /// Index of the first visible list row.
    pub(crate) scroll: usize,
    /// How many rows the list has, seen or not; 0 while it shows a message.
    pub(crate) rows: usize,
    /// Now playing panel.
    pub(crate) now: Rect,
    /// Progress bar.
    pub(crate) progress: Rect,
    /// Volume label.
    pub(crate) volume: Rect,
    /// Shuffle toggle.
    pub(crate) shuffle: Rect,
    /// Repeat toggle.
    pub(crate) repeat: Rect,
    /// Previous track button.
    pub(crate) previous: Rect,
    /// Play or pause button.
    pub(crate) play_pause: Rect,
    /// Next track button.
    pub(crate) next: Rect,
    /// Gallery tab labels.
    pub(crate) tabs: [Rect; 2],
    /// Button that opens the settings panel.
    pub(crate) settings_button: Rect,
    /// The whole settings panel, while open.
    pub(crate) settings: Rect,
    /// Its rows of options.
    pub(crate) settings_rows: Rect,
    /// Index of the first visible option.
    pub(crate) settings_scroll: usize,
    /// The stage is on screen and wants animating.
    pub(crate) stage: bool,
    /// Button that offers to scan an empty library.
    pub(crate) scan: Rect,
    /// The whole question before scanning, while open.
    pub(crate) question: Rect,
    /// Its two answers.
    pub(crate) confirm: Rect,
    pub(crate) cancel: Rect,
    /// Button of the full screen view that shows or hides the lyrics.
    pub(crate) lyrics_button: Rect,
    /// Rows of the lyrics.
    pub(crate) lyrics: Rect,
    /// When the line on each of those rows is sung.
    pub(crate) lyric_times: Vec<Option<Duration>>,
    /// The whole command palette, while open.
    pub(crate) palette: Rect,
    /// Its rows of commands.
    pub(crate) palette_rows: Rect,
    /// Index of the first visible command.
    pub(crate) palette_scroll: usize,
    /// The whole context menu, while open.
    pub(crate) menu: Rect,
    /// Its rows.
    pub(crate) menu_rows: Rect,
    /// Index of the first visible one.
    pub(crate) menu_scroll: usize,
    /// The whole playlist dialog, while open.
    pub(crate) dialog: Rect,
    /// Its rows of choices.
    pub(crate) dialog_rows: Rect,
    /// Index of the first visible one.
    pub(crate) dialog_scroll: usize,
}

impl Hits {
    /// Whether `row` falls in the gap under the last one of a short list.
    pub(crate) fn below_rows(&self, row: usize) -> bool {
        self.rows > 0 && row >= self.rows
    }

    /// The breadcrumb level under `at`, if any.
    pub(crate) fn crumb_at(&self, at: Position) -> Option<usize> {
        self.crumbs
            .iter()
            .find(|(rect, _)| rect.contains(at))
            .map(|(_, depth)| *depth)
    }
}

/// What the views need besides the state.
pub(crate) struct View<'a> {
    pub(crate) covers: &'a mut art::Cache,
    pub(crate) graphics: &'a mut Graphics,
    pub(crate) cover_key: Option<&'a str>,
    /// Where this frame wants the cover; drawn last, if nothing covers it.
    pub(crate) cover_area: Option<Rect>,
    pub(crate) analyser: &'a Analyser,
    pub(crate) scenery: &'a mut Scenery,
    /// Waveform of the track being heard.
    pub(crate) waveform: Option<&'a Waveform>,
    /// Facts the settings panel shows.
    pub(crate) about: &'a About,
    /// Colours the interface is drawn with.
    pub(crate) theme: Theme,
    /// The keys in use, which the texts name.
    pub(crate) keys: &'a Keymap,
    /// The command palette, while open.
    pub(crate) palette: Option<&'a Palette>,
    /// Where the context menu was asked for with the mouse.
    pub(crate) menu_at: Option<Position>,
    /// Room the list last asked for.
    pub(crate) list_room: &'a mut ListRoom,
}

impl View<'_> {
    fn accent(&mut self) -> Color {
        match self.cover_key.and_then(|k| self.covers.get(k)) {
            Some(a) => Color::Rgb(a.accent[0], a.accent[1], a.accent[2]),
            None => self.theme.accent,
        }
    }

    fn cover(&mut self, f: &mut Frame) {
        let Some(area) = self.cover_area else { return };
        let Some(key) = self.cover_key else { return };
        match self.covers.get(key) {
            Some(a) => self.graphics.draw(f.buffer_mut(), key, a, area),
            None => {
                let y = area.y + area.height / 2;
                text(
                    f,
                    Rect {
                        y,
                        height: 1.min(area.height),
                        ..area
                    },
                    "♪",
                    self.theme.dim,
                    true,
                );
            }
        }
    }
}

fn text(f: &mut Frame, area: Rect, s: impl Into<String>, colour: Color, centred: bool) {
    let p = Paragraph::new(s.into()).style(Style::new().fg(colour));
    f.render_widget(if centred { p.centered() } else { p }, area);
}

pub(crate) fn panel(
    f: &mut Frame,
    area: Rect,
    title: String,
    focused: bool,
    accent: Color,
    theme: Theme,
) -> Rect {
    let border = if focused { accent } else { theme.panel };
    let mut style = Style::new().fg(if focused { accent } else { theme.dim });
    if focused {
        style = style.add_modifier(Modifier::BOLD);
    }
    // Corners, the spaces around the title and the focus marker.
    let title = fit(
        title,
        area.width.saturating_sub(if focused { 6 } else { 4 }),
    );
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(border))
        .title(Span::styled(
            format!("{}{title} ", title_lead(focused)),
            style,
        ));
    let inner = block.inner(area);
    f.render_widget(block, area);
    inner
}

/// What comes before the title on the top border: a space, then the focus
/// marker and a space when the panel is focused.
fn title_lead(focused: bool) -> String {
    format!(
        " {}{}",
        if focused { "●" } else { "" },
        if focused { " " } else { "" }
    )
}

/// Where each breadcrumb level sits on the top border of a panel: its
/// rectangle and its depth in the stack.
fn crumb_rects(area: Rect, focused: bool, titles: &[&str]) -> Vec<(Rect, usize)> {
    let right = area.right().saturating_sub(1);
    // The left corner comes before the lead.
    let mut x = area
        .x
        .saturating_add(1)
        .saturating_add(Span::raw(title_lead(focused)).width() as u16);
    let mut out = Vec::new();
    for (depth, title) in titles.iter().enumerate() {
        if depth > 0 {
            // The separator " › ".
            x = x.saturating_add(3);
        }
        if x >= right {
            break;
        }
        let width = (Span::raw(*title).width() as u16).min(right - x);
        out.push((
            Rect {
                x,
                y: area.y,
                width,
                height: 1,
            },
            depth,
        ));
        x = x.saturating_add(width);
    }
    out
}

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{}:{:02}", s / 60, s % 60)
}

/// The visualiser to draw; none without animations.
fn viz(state: &State) -> Viz {
    if state.motion == Motion::Off {
        Viz::Off
    } else {
        state.viz
    }
}

fn current_song(state: &State) -> Option<&Song> {
    state.queue.current_entry().map(|e| &e.song)
}

/// Draws one frame.
pub(crate) fn draw(f: &mut Frame, state: &mut State, view: &mut View<'_>) -> Hits {
    let area = f.area();
    let theme = view.theme;
    let mut hits = Hits::default();
    f.render_widget(
        Block::new().style(Style::new().bg(theme.bg).fg(theme.fg)),
        area,
    );
    if area.width < 60 || area.height < 15 {
        let y = area.height / 2;
        let line = Rect {
            y,
            height: 1.min(area.height),
            ..area
        };
        text(f, line, Text::TooSmall.get(state.lang), theme.fg, true);
        return hits;
    }
    let accent = view.accent();
    if state.ambient {
        ambient(f, area, state, view, accent, theme, &mut hits);
        overlays(f, area, area, state, view, accent, theme, &mut hits);
        return hits;
    }
    let search_rows = match (state.full, area.height < 24) {
        (true, _) => 0,
        (false, true) => 1,
        (false, false) => 3,
    };
    let [search, body, bar] = Layout::vertical([
        Constraint::Length(search_rows),
        Constraint::Min(0),
        Constraint::Length(2 + wave_rows(area)),
    ])
    .areas(area);
    state.now_visible = area.width >= 96;
    if !state.now_visible && state.focus == Focus::Now {
        state.focus = Focus::List;
    }

    if state.full {
        full_screen(f, body, state, view, accent, theme, &mut hits);
    } else {
        search_box(f, search, state, accent, theme, &mut hits);
        if area.width >= 80 {
            let side = if state.hide_sidebar { 0 } else { 18 };
            let now = if state.now_visible { 38 } else { 0 };
            let [side, list_area, now_area] = Layout::horizontal([
                Constraint::Length(side),
                Constraint::Min(0),
                Constraint::Length(now),
            ])
            .areas(body);
            if !side.is_empty() {
                sidebar(f, side, state, view.keys, accent, theme, &mut hits);
            }
            centre(
                f,
                list_area,
                area.height,
                state,
                view,
                accent,
                theme,
                &mut hits,
            );
            if state.now_visible {
                now_playing(f, now_area, state, view, accent, theme, &mut hits);
            }
        } else if state.focus == Focus::Sidebar && !state.hide_sidebar {
            sidebar(f, body, state, view.keys, accent, theme, &mut hits);
        } else {
            centre(f, body, area.height, state, view, accent, theme, &mut hits);
        }
    }
    bottom(f, bar, state, view, accent, theme, &mut hits);
    overlays(f, area, body, state, view, accent, theme, &mut hits);
    hits
}

/// Messages, gallery, help and, when nothing covers it, the cover.
#[allow(clippy::too_many_arguments)]
fn overlays(
    f: &mut Frame,
    area: Rect,
    body: Rect,
    state: &State,
    view: &mut View<'_>,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    settings::draw(f, area, state, view, accent, theme, hits);
    let toasted = toasts(f, body, state, accent, theme);
    if state.gallery.is_some() {
        gallery(f, area, state, view, accent, theme, hits);
    }
    scan::question(f, area, state, view.keys, accent, theme, hits);
    if state.menu.is_some() {
        let anchor = view.menu_at.unwrap_or_else(|| cursor_at(state, hits, area));
        menu::draw(f, area, anchor, state, view.keys, accent, theme, hits);
    }
    playlists::draw(f, area, state, accent, theme, hits);
    if state.help {
        help(f, area, state, view.keys, accent, theme);
    }
    if let Some(open) = view.palette {
        let entries = palette::entries(state, view.keys, view.scenery, hits.stage);
        let found = palette::matches(entries, &open.query);
        palette::draw(f, area, state, open, &found, view.keys, accent, theme, hits);
    }
    if !state.help
        && state.gallery.is_none()
        && view.cover_area.is_some_and(|c| {
            toasted
                .iter()
                .chain([
                    &hits.settings,
                    &hits.question,
                    &hits.palette,
                    &hits.menu,
                    &hits.dialog,
                ])
                .all(|t| !t.intersects(c))
        })
    {
        view.cover(f);
    }
}

/// Where the menu goes when opened with a key: by the cursor row, or by what
/// is playing.
fn cursor_at(state: &State, hits: &Hits, area: Rect) -> Position {
    if state.full || state.focus == Focus::Now {
        return Position::new(hits.now.x.max(area.width / 3), hits.now.y.max(2));
    }
    let (cursor, scroll) = match state.section {
        Section::Queue => (state.queue_cursor, state.queue_scroll),
        _ => state.page().map_or((0, 0), |p| (p.cursor, p.scroll)),
    };
    let row = cursor.saturating_sub(scroll) as u16;
    Position::new(
        hits.list.x.saturating_add(6),
        hits.list.y.saturating_add(row),
    )
}

/// The favorite and rating of an item, such as `♥ ★3`; empty without them.
fn marks(mark: Mark) -> String {
    let rating = mark.rating.map(|n| format!("★{n}"));
    let parts = [mark.starred.then(|| "♥".to_owned()), rating];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// From this width of the centre area the stage is a column beside the list.
const STAGE_COLUMN_FROM: u16 = 90;
/// Fewest columns of the list and of the stage side by side, with borders.
const LIST_COLUMNS: u16 = 36;
const STAGE_COLUMNS: u16 = 44;
/// Fewest rows of the list over the stage, with borders.
const LIST_ROWS: u16 = 8;

/// Columns and rows that every row of the list needs to be read whole, borders
/// included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ListRoom {
    pub(crate) columns: u16,
    pub(crate) rows: u16,
}

/// Columns `text` takes on screen.
fn columns(text: &str) -> usize {
    // Most names are plain, and long lists are measured in every frame.
    if text.is_ascii() {
        text.len()
    } else {
        Span::raw(text).width()
    }
}

fn digits(n: usize) -> usize {
    n.checked_ilog10().unwrap_or(0) as usize + 1
}

/// Columns that [`row`] needs to show `item` without cutting it.
fn row_columns(item: Row<'_>, number: Option<usize>, lang: Lang) -> usize {
    let (left, right, mark) = match item {
        Row::Header(h) => return columns(h.get(lang)) + 3,
        Row::Failed(_) => return 0,
        Row::Artist(a) => {
            let count = a.album_count.map_or(0, |n| columns(&album_count(lang, n)));
            (columns(&a.name), count, a.mark)
        }
        Row::Album(a) => {
            let artist = a.artist.as_ref().map_or(0, |s| columns(s) + 2);
            let year = a.year.map_or(0, |y| y.to_string().len());
            (columns(&a.name) + artist, year, a.mark)
        }
        Row::Playlist(p) => {
            let count = p.song_count.map_or(0, |n| columns(&song_count(lang, n)));
            (columns(&p.name), count, Mark::default())
        }
        Row::Switch(s) => (columns(&s.root.name) + 4, 0, Mark::default()),
        Row::Folder(d) => (columns(&d.name) + 1, 0, d.mark),
        Row::Group(artist, _) => (columns(artist) + 1, 0, Mark::default()),
        Row::Song(s) => {
            let number = number.or(s.track.map(|t| t as usize)).map_or(3, digits);
            let artist = s.artist.as_ref().map_or(0, |a| columns(a) + 2);
            // Minutes, a colon and two digits.
            let time = s
                .duration
                .map_or(0, |d| digits(d.as_secs() as usize / 60) + 3);
            (number.max(3) + 1 + columns(&s.title) + artist, time, s.mark)
        }
    };
    let marked = match marks(mark).chars().count() {
        0 => 0,
        n => n + 3,
    };
    // The sign of what is playing, a gap before the right side and one after.
    1 + left + 1 + marked + right + 1
}

/// The room the list on screen needs, all its rows counted, so that it does not
/// change while scrolling. Widths over `most` are not told apart. `None` while
/// there are no rows to measure.
fn list_room(state: &State, most: u16) -> Option<ListRoom> {
    let lang = state.lang;
    let most = usize::from(most);
    let widest = |widths: &mut dyn Iterator<Item = usize>| {
        let mut widest = 0;
        for width in widths {
            widest = width.max(widest);
            if widest >= most {
                return most;
            }
        }
        widest
    };
    let (rows, width) = if state.section == Section::Queue {
        let songs = state.queue.entries.iter().enumerate();
        let mut widths = songs.map(|(i, e)| row_columns(Row::Song(&e.song), Some(i + 1), lang));
        (state.queue.entries.len(), widest(&mut widths))
    } else {
        let page = state.stacks[state.section.index()].last()?;
        let Load::Ready(items) = &page.content else {
            return None;
        };
        let mut widths = items.rows().map(|item| row_columns(item, None, lang));
        (items.len(), widest(&mut widths))
    };
    (rows > 0).then(|| ListRoom {
        columns: (width + 2).min(usize::from(u16::MAX)) as u16,
        rows: (rows + 2).min(usize::from(u16::MAX)) as u16,
    })
}

/// The list and the stage: a column at its right when there is width for both,
/// otherwise, on a tall terminal, a row under it. The list takes the room its
/// names need and the stage all the rest.
#[allow(clippy::too_many_arguments)]
fn centre(
    f: &mut Frame,
    area: Rect,
    screen: u16,
    state: &mut State,
    view: &mut View<'_>,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let column = area.width >= STAGE_COLUMN_FROM;
    let [rest, stage] = if state.hide_stage || !column && screen < 32 {
        [area, Rect::ZERO]
    } else {
        let most = area.width.saturating_sub(STAGE_COLUMNS);
        // While another list loads, the room of the last one is kept.
        if let Some(room) = list_room(state, most) {
            *view.list_room = room;
        }
        let room = *view.list_room;
        if column {
            let cols = room.columns.clamp(LIST_COLUMNS, most);
            Layout::horizontal([Constraint::Length(cols), Constraint::Min(0)]).areas(area)
        } else {
            let most = (u32::from(area.height) * 60 / 100) as u16;
            let rows = room.rows.clamp(LIST_ROWS.min(most), most);
            Layout::vertical([Constraint::Length(rows), Constraint::Min(0)]).areas(area)
        }
    };
    list(f, rest, state, view.keys, accent, theme, hits);
    if !stage.is_empty() {
        let inner = panel(
            f,
            stage,
            Text::Stage.get(state.lang).into(),
            false,
            accent,
            theme,
        );
        view.scenery.render(f.buffer_mut(), inner, inner);
        lyrics::words(f, inner, state, accent, theme);
        hits.stage = true;
    }
}

/// Only the stage, with a title and the progress.
#[allow(clippy::too_many_arguments)]
fn ambient(
    f: &mut Frame,
    area: Rect,
    state: &State,
    view: &mut View<'_>,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let [title, stage, progress] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(wave_rows(area)),
    ])
    .areas(area);
    let name = current_song(state).map_or_else(
        || Text::NothingPlaying.get(state.lang).to_string(),
        |s| {
            let name = match &s.artist {
                Some(a) => format!("{} — {a}", s.title),
                None => s.title.clone(),
            };
            format!("{name} {}", marks(s.mark)).trim_end().to_owned()
        },
    );
    text(f, title, fit(name, title.width), accent, true);
    view.scenery.render(f.buffer_mut(), stage, stage);
    lyrics::words(f, stage, state, accent, theme);
    hits.stage = true;
    progress_row(f, progress, state, view.waveform, accent, theme, hits);
}

fn wave_rows(screen: Rect) -> u16 {
    if screen.height >= 32 { 2 } else { 1 }
}

#[allow(clippy::too_many_arguments)]
fn gallery(
    f: &mut Frame,
    area: Rect,
    state: &State,
    view: &mut View<'_>,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let Some(gallery) = &state.gallery else {
        return;
    };
    let width = area.width.saturating_sub(4).min(110);
    let height = area.height.saturating_sub(2).min(30);
    let popup = Rect {
        x: (area.width - width) / 2,
        y: (area.height - height) / 2,
        width,
        height,
    };
    f.render_widget(Clear, popup);
    f.render_widget(
        Block::new().style(Style::new().bg(theme.bg).fg(theme.fg)),
        popup,
    );
    let title = view.keys.fill(Text::GalleryTitle, state.lang);
    let inner = panel(f, popup, title, true, accent, theme);
    let [tabs, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
    let mut x = tabs.x + 1;
    for (i, label) in [Text::TabCharacters, Text::TabScenes]
        .into_iter()
        .enumerate()
    {
        let label = label.get(state.lang);
        let width = Line::raw(label).width() as u16;
        let tab = Rect { x, width, ..tabs }.intersection(tabs);
        let style = if i == gallery.tab {
            selected(true, accent, theme)
        } else {
            Style::new().fg(theme.dim)
        };
        f.render_widget(Paragraph::new(label).style(style), tab);
        hits.tabs[i] = tab;
        x += width + 1;
    }
    let [list, preview] =
        Layout::horizontal([Constraint::Length(28), Constraint::Min(0)]).areas(body);
    let mut names = view.scenery.titles(KINDS[gallery.tab.min(1)]);
    names.insert(0, Text::AtRandom.get(state.lang).into());
    let rows = usize::from(list.height);
    let cursor = gallery.cursor[gallery.tab.min(1)];
    let scroll = follow(0, cursor, rows, names.len());
    hits.list = list;
    hits.scroll = scroll;
    hits.rows = names.len();
    for (n, (i, name)) in names
        .into_iter()
        .enumerate()
        .skip(scroll)
        .take(rows)
        .enumerate()
    {
        let row = Rect {
            y: list.y + n as u16,
            height: 1,
            ..list
        };
        let style = if i == cursor {
            selected(true, accent, theme)
        } else {
            Style::new()
        };
        f.render_widget(
            Paragraph::new(format!(" {}", fit(name, list.width - 2))).style(style),
            row,
        );
    }
    view.scenery.render(f.buffer_mut(), preview, preview);
    hits.stage = true;
}

pub(crate) fn selected(focused: bool, accent: Color, theme: Theme) -> Style {
    if focused {
        Style::new()
            .bg(accent)
            .fg(theme.bg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::new().bg(theme.panel).fg(theme.fg)
    }
}

/// The search box: bordered when there is room, a single line otherwise.
fn search_box(
    f: &mut Frame,
    area: Rect,
    state: &State,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    hits.search = area;
    let inner = if area.height >= 3 {
        let border = if state.typing { accent } else { theme.panel };
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(border));
        let inner = block.inner(area);
        f.render_widget(block, area);
        inner
    } else {
        area
    };
    let cursor = if state.typing { "█" } else { "" };
    let mut spans = vec![Span::styled(" / ", Style::new().fg(accent))];
    if state.query.is_empty() {
        spans.push(Span::styled(cursor, Style::new().fg(accent)));
        spans.push(Span::styled(
            Text::SearchPlaceholder.get(state.lang),
            Style::new().fg(theme.dim),
        ));
    } else {
        // Keep the end of a long text in view.
        let room = usize::from(inner.width.saturating_sub(5));
        let mut shown = state.query.as_str();
        while Line::raw(shown).width() > room {
            let mut rest = shown.chars();
            rest.next();
            shown = rest.as_str();
        }
        spans.push(Span::raw(shown));
        spans.push(Span::styled(cursor, Style::new().fg(accent)));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), inner);
}

fn sidebar(
    f: &mut Frame,
    area: Rect,
    state: &State,
    keys: &Keymap,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let focused = state.focus == Focus::Sidebar;
    let inner = panel(
        f,
        area,
        Text::Library.get(state.lang).into(),
        focused,
        accent,
        theme,
    );
    hits.sidebar = inner;
    for (i, s) in Section::ALL
        .iter()
        .enumerate()
        .take(usize::from(inner.height))
    {
        let row = Rect {
            y: inner.y + i as u16,
            height: 1,
            ..inner
        };
        let on = *s == state.section;
        // The number is the key that goes there.
        let usual = KeyCode::Char(char::from(b'1' + i as u8));
        let key = keys.hint(Action::Go(*s), usual, state.lang);
        let entry = |key: &str| {
            let mark = if on { "▸" } else { " " };
            format!("{mark} {key} {}", state.section_title(*s))
        };
        let mut label = entry(key.as_deref().unwrap_or(" "));
        // A long key name would cut the section's: the help has it.
        if Line::raw(label.as_str()).width() > usize::from(inner.width) {
            label = entry(" ");
        }
        if *s == Section::Queue && !state.queue.entries.is_empty() {
            label = format!("{label} ({})", state.queue.entries.len());
        }
        let style = if on {
            selected(focused, accent, theme)
        } else {
            Style::new().fg(theme.fg)
        };
        f.render_widget(Paragraph::new(label).style(style), row);
    }
}

/// Keeps the cursor inside the visible window.
pub(crate) fn follow(scroll: usize, cursor: usize, rows: usize, len: usize) -> usize {
    // Row 1 may sit under a header, which should stay visible.
    let top = if cursor <= 1 { 0 } else { cursor };
    let scroll = scroll.min(top).max((cursor + 1).saturating_sub(rows));
    scroll.min(len.saturating_sub(rows))
}

fn list(
    f: &mut Frame,
    area: Rect,
    state: &mut State,
    keys: &Keymap,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let focused = state.focus == Focus::List && !state.typing;
    let mut crumbs = Vec::new();
    let title = if state.section == Section::Queue {
        Text::Queue.get(state.lang).to_string()
    } else {
        let stack = &state.stacks[state.section.index()];
        let titles: Vec<&str> = stack.iter().map(|p| p.title.as_str()).collect();
        crumbs = crumb_rects(area, focused, &titles);
        titles.join(" › ")
    };
    let inner = panel(f, area, title, focused, accent, theme);
    hits.list = inner;
    hits.crumbs = crumbs;
    let rows = usize::from(inner.height);
    state.page_rows = rows;
    let line = |i: usize| Rect {
        y: inner.y + i as u16,
        height: 1,
        ..inner
    };
    let playing = state
        .queue
        .current_entry()
        .map(|e| (e.token, e.song.id.clone()));

    if state.section == Section::Queue {
        let len = state.queue.entries.len();
        if len == 0 {
            let empty = keys.fill(Text::QueueEmpty, state.lang);
            text(f, inner, empty, theme.dim, true);
            return;
        }
        state.queue_scroll = follow(state.queue_scroll, state.queue_cursor, rows, len);
        hits.scroll = state.queue_scroll;
        hits.rows = len;
        let visible = state
            .queue
            .entries
            .iter()
            .enumerate()
            .skip(state.queue_scroll)
            .take(rows);
        for (n, (i, e)) in visible.enumerate() {
            let now = playing.as_ref().is_some_and(|(t, _)| *t == e.token);
            let style = (i == state.queue_cursor).then(|| selected(focused, accent, theme));
            row(
                f,
                line(n),
                Row::Song(&e.song),
                Some(i + 1),
                now,
                style,
                accent,
                theme,
                state.lang,
            );
        }
        return;
    }

    let lang = state.lang;
    if let Some(vacancy) = state.vacancy() {
        return scan::empty(f, inner, state, keys, vacancy, accent, theme, hits);
    }
    let Some(page) = state.stacks[state.section.index()].last_mut() else {
        return;
    };
    let items: &Items = match &page.content {
        Load::Ready(items) => items,
        Load::Loading => return text(f, inner, Text::Loading.get(lang), theme.dim, true),
        Load::Failed(e) => {
            let message = format!("✖ {e}\n{}", keys.fill(Text::RetryHint, lang));
            return text(f, inner, message, theme.error, true);
        }
    };
    if items.is_empty() {
        let none = match state.section {
            Section::Favorites if state.no_favorites => Text::NoFavoritesSupport,
            Section::Favorites if matches!(items, Items::Favorites(_)) => Text::NoFavorites,
            _ => Text::NoResults,
        };
        return text(f, inner, none.get(lang), theme.dim, true);
    }
    page.scroll = follow(page.scroll, page.cursor, rows, items.len());
    hits.scroll = page.scroll;
    hits.rows = items.len();
    for n in 0..rows.min(items.len() - page.scroll) {
        let i = page.scroll + n;
        let Some(item) = items.row(i) else { break };
        let now =
            matches!(item, Row::Song(s) if playing.as_ref().is_some_and(|(_, id)| *id == s.id));
        let style = (i == page.cursor).then(|| selected(focused, accent, theme));
        row(f, line(n), item, None, now, style, accent, theme, lang);
    }
}

/// A header line over a group of rows, in the accent colour.
fn render_header(f: &mut Frame, area: Rect, title: &str, accent: Color) {
    let header = Style::new().fg(accent).add_modifier(Modifier::BOLD);
    f.render_widget(Paragraph::new(format!("── {title}")).style(header), area);
}

#[allow(clippy::too_many_arguments)]
fn row(
    f: &mut Frame,
    area: Rect,
    item: Row<'_>,
    number: Option<usize>,
    playing: bool,
    style: Option<Style>,
    accent: Color,
    theme: Theme,
    lang: Lang,
) {
    let dim = if style.is_some() {
        Style::new()
    } else {
        Style::new().fg(theme.dim)
    };
    let main = if playing && style.is_none() {
        Style::new().fg(accent).add_modifier(Modifier::BOLD)
    } else {
        Style::new()
    };
    let (mut left, right) = match item {
        Row::Header(h) => {
            render_header(f, area, h.get(lang), accent);
            return;
        }
        Row::Artist(a) => (
            vec![Span::raw(a.name.clone())],
            a.album_count.map(|n| album_count(lang, n)),
        ),
        Row::Album(a) => {
            let mut spans = vec![Span::raw(a.name.clone())];
            if let Some(artist) = &a.artist {
                spans.push(Span::styled(format!("  {artist}"), dim));
            }
            (spans, a.year.map(|y| y.to_string()))
        }
        Row::Playlist(p) => (
            vec![Span::raw(p.name.clone())],
            p.song_count.map(|n| song_count(lang, n)),
        ),
        Row::Switch(s) => {
            let mark = if s.shown { "[x]" } else { "[ ]" };
            (vec![Span::raw(format!("{mark} {}", s.root.name))], None)
        }
        Row::Failed(e) => {
            let color = if style.is_some() {
                Style::new()
            } else {
                Style::new().fg(theme.error)
            };
            let line = Paragraph::new(format!(" ✖ {e}"));
            f.render_widget(line.style(style.unwrap_or(color)), area);
            return;
        }
        Row::Folder(d) => (vec![Span::raw(format!("{}/", d.name))], None),
        Row::Group(artist, _) => (vec![Span::raw(format!("{artist}/"))], None),
        Row::Song(s) => {
            let n = number.or(s.track.map(|t| t as usize));
            let mut spans = vec![
                Span::styled(n.map_or("    ".into(), |n| format!("{n:>3} ")), dim),
                Span::styled(s.title.clone(), main),
            ];
            if let Some(artist) = &s.artist {
                spans.push(Span::styled(format!("  {artist}"), dim));
            }
            (spans, s.duration.map(clock))
        }
    };
    left.insert(0, Span::raw(if playing { "▶" } else { " " }));
    let right = right.unwrap_or_default();
    let mut marked = marks(match item {
        Row::Artist(a) => a.mark,
        Row::Album(a) => a.mark,
        Row::Folder(d) => d.mark,
        Row::Song(s) => s.mark,
        Row::Header(_) | Row::Group(..) | Row::Playlist(_) | Row::Switch(_) | Row::Failed(_) => {
            Mark::default()
        }
    });
    if !marked.is_empty() {
        marked = format!(" {marked}  ");
    }
    let width = (marked.chars().count() + right.chars().count()) as u16 + 1;
    let [l, r] =
        Layout::horizontal([Constraint::Min(0), Constraint::Length(width)]).areas::<2>(area);
    let base = style.unwrap_or_default();
    f.buffer_mut().set_style(area, base);
    f.render_widget(Paragraph::new(fit_line(left, l.width)), l);
    let loud = if style.is_some() {
        Style::new()
    } else {
        Style::new().fg(accent)
    };
    let right = Line::from(vec![
        Span::styled(marked, loud),
        Span::styled(format!("{right} "), dim),
    ]);
    f.render_widget(Paragraph::new(right), r);
}

/// Cuts `s` to `width` columns, marking the cut.
fn fit(mut s: String, width: u16) -> String {
    let width = usize::from(width);
    if Line::raw(s.as_str()).width() <= width {
        return s;
    }
    while !s.is_empty() && Line::raw(s.as_str()).width() >= width {
        s.pop();
    }
    s.push('…');
    s
}

/// [`fit`] for a line of differently styled parts.
pub(crate) fn fit_line(spans: Vec<Span<'_>>, width: u16) -> Line<'_> {
    let line = Line::from(spans);
    if line.width() <= usize::from(width) {
        return line;
    }
    let mut room = width.saturating_sub(1);
    let mut kept = Vec::new();
    for span in line.spans {
        let used = span.width();
        if used <= usize::from(room) {
            room -= used as u16;
            kept.push(span);
            continue;
        }
        let mut text = span.content.into_owned();
        while Line::raw(text.as_str()).width() > usize::from(room) {
            text.pop();
        }
        kept.push(Span::styled(text, span.style));
        kept.push(Span::styled("…", span.style));
        break;
    }
    Line::from(kept)
}

fn details(state: &State, accent: Color, theme: Theme, width: u16) -> Vec<Line<'static>> {
    let Some(s) = current_song(state) else {
        let nothing = Text::NothingPlaying.get(state.lang);
        return vec![Line::styled(nothing, Style::new().fg(theme.dim))];
    };
    let year = s.year.map(|y| format!(" · {y}")).unwrap_or_default();
    vec![
        Line::styled(
            // The marks stay in view however long the title is.
            match marks(s.mark) {
                none if none.is_empty() => fit(s.title.clone(), width),
                found => {
                    let room = width.saturating_sub(found.chars().count() as u16 + 1);
                    format!("{} {found}", fit(s.title.clone(), room))
                }
            },
            Style::new().fg(accent).add_modifier(Modifier::BOLD),
        ),
        Line::raw(fit(s.artist.clone().unwrap_or_default(), width)),
        Line::styled(
            fit(
                format!("{}{year}", s.album.clone().unwrap_or_default()),
                width,
            ),
            Style::new().fg(theme.dim),
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn now_playing(
    f: &mut Frame,
    area: Rect,
    state: &State,
    view: &mut View<'_>,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let inner = panel(
        f,
        area,
        Text::NowPlaying.get(state.lang).into(),
        state.focus == Focus::Now,
        accent,
        theme,
    );
    hits.now = inner;
    let cover_rows = if state.hide_cover {
        0
    } else {
        view.graphics
            .rows(inner.width)
            .min(inner.height.saturating_sub(7))
    };
    let [cover, info, spectrum] = Layout::vertical([
        Constraint::Length(cover_rows),
        Constraint::Length(4),
        Constraint::Min(0),
    ])
    .areas(inner);
    if current_song(state).is_some() {
        view.cover_area = (!cover.is_empty()).then_some(cover);
    }
    let [_, info] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(info);
    f.render_widget(
        Paragraph::new(details(state, accent, theme, info.width)).centered(),
        info,
    );
    view.analyser
        .draw(f.buffer_mut(), spectrum, viz(state), accent, theme.fg);
}

/// The stage as a backdrop, the cover framed at the left, the character in the
/// free space to its right and the visualiser along the bottom.
#[allow(clippy::too_many_arguments)]
fn full_screen(
    f: &mut Frame,
    area: Rect,
    state: &mut State,
    view: &mut View<'_>,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    // On a short screen the lyrics need the rows of the visualiser.
    let band = if viz(state) == Viz::Off || state.lyrics.show && area.height < 20 {
        0
    } else {
        (area.height / 5).max(3)
    };
    let [upper, spectrum] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(band)]).areas(area);
    // Borders plus a blank row and three of text.
    let chrome = 6;
    let mut cols = if state.hide_cover {
        0
    } else {
        upper.width * 2 / 5
    };
    while cols > 0 && view.graphics.rows(cols) + chrome > upper.height {
        cols -= 1;
    }
    let rows = if cols == 0 {
        0
    } else {
        view.graphics.rows(cols)
    };
    // Wide enough for the title, which says how to leave.
    let width = (cols.max(30) + 2).min(upper.width);
    let height = (rows + chrome).min(upper.height);
    let framed = Rect {
        x: upper.x + 1.min(upper.width - width),
        y: upper.y + (upper.height - height) / 2,
        width,
        height,
    };
    let free = Rect {
        x: framed.right(),
        width: upper.right() - framed.right(),
        ..upper
    };
    view.scenery.render(f.buffer_mut(), area, free);
    hits.stage = true;

    f.render_widget(Clear, framed);
    f.render_widget(
        Block::new().style(Style::new().bg(theme.bg).fg(theme.fg)),
        framed,
    );
    let inner = panel(
        f,
        framed,
        view.keys.fill(Text::NowPlayingClose, state.lang),
        true,
        accent,
        theme,
    );
    let [cover, info] =
        Layout::vertical([Constraint::Length(rows), Constraint::Min(0)]).areas(inner);
    if current_song(state).is_some() && !cover.is_empty() {
        let x = cover.x + (cover.width - cols.min(cover.width)) / 2;
        view.cover_area = Some(Rect {
            x,
            width: cols.min(cover.width),
            ..cover
        });
    }
    let [button, info] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(info);
    if current_song(state).is_some() && !button.is_empty() {
        let label = if state.lyrics.show {
            Text::HideLyrics
        } else {
            Text::ShowLyrics
        };
        let label = view.keys.fill(label, state.lang);
        let width = (Line::raw(label.as_str()).width() as u16).min(button.width);
        hits.lyrics_button = Rect {
            x: button.x + (button.width - width) / 2,
            width,
            ..button
        };
        text(f, hits.lyrics_button, &label, theme.dim, false);
    }
    f.render_widget(
        Paragraph::new(details(state, accent, theme, info.width)).centered(),
        info,
    );
    view.analyser
        .draw(f.buffer_mut(), spectrum, viz(state), accent, theme.fg);
    if state.lyrics.show {
        lyrics::draw(f, free, state, accent, theme, hits);
    } else {
        lyrics::words(f, free, state, accent, theme);
    }
}

#[allow(clippy::too_many_arguments)]
fn bottom(
    f: &mut Frame,
    area: Rect,
    state: &State,
    view: &View<'_>,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let [title, progress, options] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(area);
    let icon = match state.status.state {
        PlayState::Playing => "▶",
        PlayState::Paused => "⏸",
        PlayState::Loading => "…",
        PlayState::Stopped => "■",
    };
    let song = current_song(state);
    let mut spans = vec![Span::styled(format!(" {icon} "), Style::new().fg(accent))];
    match song {
        Some(s) => {
            // First, so that a long title does not push them out.
            let found = marks(s.mark);
            if !found.is_empty() {
                spans.push(Span::styled(format!("{found} "), Style::new().fg(accent)));
            }
            spans.push(Span::styled(
                s.title.clone(),
                Style::new().add_modifier(Modifier::BOLD),
            ));
            if let Some(a) = &s.artist {
                spans.push(Span::styled(format!(" — {a}"), Style::new().fg(theme.dim)));
            }
        }
        None => spans.push(Span::styled(
            Text::Stopped.get(state.lang),
            Style::new().fg(theme.dim),
        )),
    }
    let [words, buttons] =
        Layout::horizontal([Constraint::Min(0), Constraint::Length(9)]).areas(title);
    f.render_widget(Paragraph::new(fit_line(spans, words.width)), words);
    transport(f, buttons, state, accent, theme, hits);
    progress_row(f, progress, state, view.waveform, accent, theme, hits);

    if state.typing {
        text(f, options, Text::TypingHint.get(state.lang), accent, false);
        return;
    }
    options_row(f, options, area.width, state, view, accent, theme, hits);
}

/// Previous, play or pause and next, at the end of the title row.
fn transport(
    f: &mut Frame,
    area: Rect,
    state: &State,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let [previous, play, next] = Layout::horizontal([Constraint::Length(3); 3]).areas(area);
    let toggle = if matches!(state.status.state, PlayState::Playing) {
        "⏸"
    } else {
        "▶"
    };
    text(f, previous, "⏮", theme.fg, true);
    text(f, play, toggle, accent, true);
    text(f, next, "⏭", theme.fg, true);
    hits.previous = previous;
    hits.play_pause = play;
    hits.next = next;
}

/// Elapsed time, the seek bar and the duration.
fn progress_row(
    f: &mut Frame,
    area: Rect,
    state: &State,
    wave: Option<&Waveform>,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let [elapsed, track, total] = Layout::horizontal([
        Constraint::Length(8),
        Constraint::Min(0),
        Constraint::Length(8),
    ])
    .areas(area);
    let duration = state.status.duration.unwrap_or_default();
    let ratio = if duration.is_zero() {
        0.0
    } else {
        (state.status.position.as_secs_f64() / duration.as_secs_f64()).min(1.0)
    };
    let last = |r: Rect| Rect {
        y: r.bottom().saturating_sub(1),
        height: 1.min(r.height),
        ..r
    };
    text(
        f,
        last(elapsed),
        format!(" {:>5} ", clock(state.status.position)),
        theme.dim,
        false,
    );
    text(
        f,
        last(total),
        format!(" {}", clock(duration)),
        theme.dim,
        false,
    );
    let rest = if wave.is_some() {
        theme.dim
    } else {
        theme.panel
    };
    wave::draw(f.buffer_mut(), track, wave, ratio, accent, rest);
    hits.progress = track;
}

/// Volume, modes, format and the small spectrum.
#[allow(clippy::too_many_arguments)]
fn options_row(
    f: &mut Frame,
    options: Rect,
    screen: u16,
    state: &State,
    view: &View<'_>,
    accent: Color,
    theme: Theme,
    hits: &mut Hits,
) {
    let song = current_song(state);
    let button = Text::SettingsButton.get(state.lang);
    // Nothing to announce when help has no key.
    let help_hint = view
        .keys
        .hint(Action::Help, KeyCode::Char('?'), state.lang)
        .map_or(String::new(), |_| {
            view.keys.fill(Text::HelpHint, state.lang)
        });
    let [left, spectrum, gear, hint] = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(if screen >= 90 { 24 } else { 12 }),
        Constraint::Length(Line::raw(button).width() as u16),
        Constraint::Length((Line::raw(help_hint.as_str()).width() as u16 + 1).max(9)),
    ])
    .areas(options);
    hits.settings_button = gear;
    let volume = format!(
        " vol {:>3} % ",
        (state.status.volume * 100.0).round() as u32
    );
    hits.volume = Rect {
        width: (volume.len() as u16).min(left.width),
        ..left
    };
    let on = |active: bool| Style::new().fg(if active { accent } else { theme.dim });
    let repeat = match state.queue.repeat {
        Repeat::Off => Text::RepeatOff,
        Repeat::All => Text::RepeatAll,
        Repeat::One => Text::RepeatOne,
    };
    let format = song.map_or(String::new(), |s| {
        let kind = s.suffix.as_deref().unwrap_or("").to_uppercase();
        s.bit_rate
            .map_or(kind.clone(), |b| format!("{kind} {b} kbps"))
    });
    let shuffle = if state.queue.shuffle {
        Text::ShuffleOn
    } else {
        Text::ShuffleOff
    };
    let shuffle_label = format!(" {} ", shuffle.get(state.lang));
    let repeat_label = format!(" {} ", repeat.get(state.lang));
    let shuffle_at = Line::raw(volume.as_str()).width();
    let repeat_at = shuffle_at + Line::raw(shuffle_label.as_str()).width();
    hits.shuffle = label_rect(left, shuffle_at, &shuffle_label);
    hits.repeat = label_rect(left, repeat_at, &repeat_label);
    let line = Line::from(vec![
        Span::raw(volume),
        Span::styled(shuffle_label, on(state.queue.shuffle)),
        Span::styled(repeat_label, on(state.queue.repeat != Repeat::Off)),
        Span::styled(format!("  {format}"), Style::new().fg(theme.dim)),
    ]);
    f.render_widget(Paragraph::new(fit_line(line.spans, left.width)), left);
    let mini = if viz(state) == Viz::Off {
        Viz::Off
    } else {
        Viz::Spectrum
    };
    view.analyser
        .draw(f.buffer_mut(), spectrum, mini, accent, theme.fg);
    text(f, gear, button, theme.dim, false);
    text(f, hint, help_hint, theme.dim, false);
}

/// Where a label of `width` columns starts, `at` columns into `row`, clipped to it.
fn label_rect(row: Rect, at: usize, label: &str) -> Rect {
    let start = usize::from(row.x).saturating_add(at);
    let end = usize::from(row.right()).min(start.saturating_add(Line::raw(label).width()));
    let start = start.min(usize::from(row.right()));
    Rect {
        x: start as u16,
        y: row.y,
        width: end.saturating_sub(start) as u16,
        height: row.height,
    }
}

/// Draws the messages and returns where they are.
fn toasts(f: &mut Frame, body: Rect, state: &State, accent: Color, theme: Theme) -> Vec<Rect> {
    let mut used = Vec::new();
    // The progress of a scan stays for as long as it runs.
    let progress = scan::progress(state);
    let messages = progress
        .iter()
        .map(String::as_str)
        .chain(state.toasts.iter().map(|t| t.text.as_str()));
    for (i, message) in messages.enumerate() {
        let columns = Line::raw(message).width().min(usize::from(u16::MAX - 4));
        let width = (columns as u16 + 4).min(body.width.saturating_sub(2));
        let y = body.bottom().saturating_sub(2 + i as u16);
        let area = Rect {
            x: body.right().saturating_sub(width + 1),
            y,
            width,
            height: 1,
        };
        used.push(area);
        f.render_widget(Clear, area);
        let style = Style::new().bg(theme.panel).fg(accent);
        let message = fit(message.to_owned(), width.saturating_sub(4));
        f.render_widget(Paragraph::new(format!("  {message}  ")).style(style), area);
    }
    used
}

fn help(f: &mut Frame, area: Rect, state: &State, keys: &Keymap, accent: Color, theme: Theme) {
    let entries = keys.help_lines(state.lang);
    // As many columns as it takes for every key to be listed.
    let rows = usize::from(area.height.saturating_sub(2)).max(1);
    let columns = entries.len().div_ceil(rows).max(1);
    let per = entries.len().div_ceil(columns);
    let width = (44 * columns as u16 + 2).min(area.width);
    let height = (per as u16 + 2).min(area.height);
    let popup = Rect {
        x: (area.width - width) / 2,
        y: (area.height - height) / 2,
        width,
        height,
    };
    f.render_widget(Clear, popup);
    f.render_widget(
        Block::new().style(Style::new().bg(theme.bg).fg(theme.fg)),
        popup,
    );
    let inner = panel(
        f,
        popup,
        Text::HelpTitle.get(state.lang).into(),
        true,
        accent,
        theme,
    );
    let areas = Layout::horizontal(vec![Constraint::Fill(1); columns]).split(inner);
    for (chunk, column) in entries.chunks(per).zip(areas.iter()) {
        // A column of space between the texts.
        let room = column.width.saturating_sub(1);
        let lines: Vec<Line> = chunk
            .iter()
            .map(|(keys_of, help, action)| {
                let mut label = format!(" {keys_of:<10}");
                // A long list of keys still needs a gap before its text.
                if !label.ends_with(' ') {
                    label.push(' ');
                }
                let mut spans = vec![
                    Span::styled(label, Style::new().fg(accent)),
                    Span::raw(keys.fill(*help, state.lang)),
                ];
                if *action == Some(Action::ToggleSidebar) {
                    let on = if state.hide_sidebar {
                        Text::SidebarHidden
                    } else {
                        Text::SidebarVisible
                    };
                    spans.push(Span::styled(on.get(state.lang), Style::new().fg(theme.dim)));
                }
                fit_line(spans, room)
            })
            .collect();
        f.render_widget(Paragraph::new(lines), *column);
    }
}
