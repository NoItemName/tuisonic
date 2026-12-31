use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Duration;

use tuisonic_domain::{
    Album, AlbumId, Artist, ArtistId, Browse, Change, Directory, Folder, FolderId, GainMode, Lang,
    Lyrics, MusicFolder, MusicFolderId, PlayerEvent, PlayerStatus, Playlist, PlaylistId,
    PlaylistJob, PlaylistReport, ScanStatus, SearchResults, Song, SongId, SourceError, Starred,
    Target, Text,
};

use crate::listen::Listen;
use crate::{Dialog, LyricsPane, Menu, Queue, Scan, marks::Writes};

/// Library sections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    /// All artists.
    #[default]
    Artists,
    /// All albums.
    Albums,
    /// Random songs.
    Random,
    /// Playlists.
    Playlists,
    /// The play queue.
    Queue,
    /// What the user starred.
    Favorites,
}

impl Section {
    /// All sections in display order.
    pub const ALL: [Self; 6] = [
        Self::Artists,
        Self::Albums,
        Self::Random,
        Self::Playlists,
        Self::Queue,
        Self::Favorites,
    ];

    /// Position in [`Section::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// Label in `lang`.
    pub fn title(self, lang: Lang) -> &'static str {
        let text = match self {
            Self::Artists => Text::Artists,
            Self::Albums => Text::Albums,
            Self::Random => Text::Random,
            Self::Playlists => Text::Playlists,
            Self::Queue => Text::Queue,
            Self::Favorites => Text::Favorites,
        };
        text.get(lang)
    }
}

/// Focusable areas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    /// Section list.
    Sidebar,
    /// Central list.
    #[default]
    List,
    /// Now playing panel.
    Now,
}

/// Visualiser mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Viz {
    /// Log-frequency bars.
    #[default]
    Spectrum,
    /// Bars mirrored around the middle.
    Mirror,
    /// Oscilloscope.
    Scope,
    /// Nothing.
    Off,
}

/// How much the interface animates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motion {
    /// Everything.
    #[default]
    Full,
    /// Calm stage.
    Reduced,
    /// Still picture and no visualiser.
    Off,
}

/// An option of the settings panel that can be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    /// Volume, in steps of 10 %.
    Volume,
    /// Shuffled playback.
    Shuffle,
    /// Repeat mode.
    Repeat,
    /// ReplayGain mode.
    ReplayGain,
    /// Telling the server what was played.
    Scrobble,
    /// The library panel.
    Sidebar,
    /// The stage.
    Stage,
    /// The cover.
    Cover,
    /// The words being sung, on the stage.
    Words,
    /// Visualiser mode.
    Viz,
    /// Animation level.
    Motion,
    /// Pinned character.
    Character,
    /// Pinned scene.
    Scene,
    /// Browsing by tags or by folders.
    Browse,
    /// Colour theme.
    Theme,
}

impl Setting {
    /// All settings in display order.
    pub const ALL: [Self; 15] = [
        Self::Volume,
        Self::Shuffle,
        Self::Repeat,
        Self::ReplayGain,
        Self::Scrobble,
        Self::Sidebar,
        Self::Stage,
        Self::Cover,
        Self::Words,
        Self::Viz,
        Self::Motion,
        Self::Character,
        Self::Scene,
        Self::Browse,
        Self::Theme,
    ];
}

/// Something the user asked for, from the keyboard or the mouse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Cursor up.
    Up,
    /// Cursor down.
    Down,
    /// First row.
    Top,
    /// Last row.
    Bottom,
    /// One page up.
    PageUp,
    /// One page down.
    PageDown,
    /// Go back or close.
    Back,
    /// Go back to the level at this depth of the breadcrumb (0 is the root).
    Crumb(usize),
    /// Enter or play.
    Enter,
    /// Next focus area.
    FocusNext,
    /// Previous focus area.
    FocusPrev,
    /// Switch section.
    Go(Section),
    /// Play or pause.
    PlayPause,
    /// Next track.
    Next,
    /// Previous track or restart.
    Previous,
    /// Seek 10 s back.
    SeekBack,
    /// Seek 10 s forward.
    SeekForward,
    /// Volume down.
    VolumeDown,
    /// Volume up.
    VolumeUp,
    /// Toggle shuffle.
    Shuffle,
    /// Cycle repeat.
    Repeat,
    /// Append to the queue.
    Append,
    /// Queue after the current track.
    PlayNext,
    /// Remove from the queue.
    Remove,
    /// Focus the search box.
    Search,
    /// Leave the search box, keeping the text.
    SearchBlur,
    /// Show or hide the library panel.
    ToggleSidebar,
    /// Show or hide the stage.
    ToggleStage,
    /// Enter or leave the ambient mode.
    Ambient,
    /// Open or close the art gallery.
    Gallery,
    /// Show a tab of the gallery.
    GalleryTab(usize),
    /// Pick other random art now.
    ShuffleArt,
    /// Cycle the visualiser.
    CycleViz,
    /// Cycle the animation level.
    CycleMotion,
    /// Toggle the full screen view.
    FullScreen,
    /// Show or hide the lyrics, opening the full screen view if needed.
    Lyrics,
    /// Show or hide the cover.
    ToggleCover,
    /// Show or hide the words being sung on the stage.
    ToggleWords,
    /// Switch between browsing by tags and by folders.
    ToggleBrowse,
    /// Ask to scan the empty library; [`Action::Enter`] confirms it.
    ScanLibrary,
    /// Toggle help.
    Help,
    /// Show the command palette, which the interface draws; panels close.
    CommandPalette,
    /// Open the settings panel, or close it if it is open.
    OpenSettings,
    /// Close the settings panel.
    CloseSettings,
    /// Move the highlighted row of the settings panel.
    SettingsMove(i32),
    /// Change the setting at this position of [`Setting::ALL`]; the positions
    /// after it are the switches of [`State::music_folders`].
    SettingsActivate(usize),
    /// Quit.
    Quit,
    /// Focus an area.
    Focus(Focus),
    /// Select a row of the list or sidebar.
    Select(Focus, usize),
    /// Move the cursor of an area without focusing it.
    Scroll(Focus, isize),
    /// Show or hide the library root whose switch is on this row of the list.
    ToggleRoot(usize),
    /// Seek to a fraction of the track.
    SeekRatio(f32),
    /// Type a search character.
    SearchChar(char),
    /// Delete a search character.
    SearchBackspace,
    /// Run the search.
    SearchSubmit,
    /// Clear the search and go back.
    SearchCancel,
    /// Start or resume, never pause.
    Play,
    /// Pause, never resume.
    Pause,
    /// Stop playback.
    Stop,
    /// Seek by a signed number of microseconds.
    SeekBy(i64),
    /// Seek to a position of the track.
    SeekTo(std::time::Duration),
    /// Set the volume, from 0.0 to 1.0.
    SetVolume(f32),
    /// Choose the theme at this position of [`State::themes`].
    SetTheme(usize),
    /// Pin the scene at this position of [`State::scenes`].
    SetScene(usize),
    /// Keep the search just run in [`State::remote_search`].
    KeepSearch,
    /// Play the kept songs from this position, as Enter does on the results.
    PlayFound(usize),
    /// Replace the queue with the kept album at this position and play it.
    PlayAlbum(usize),
    /// Star or unstar the row under the cursor, or the current song when the
    /// cursor is on what is playing.
    ToggleFavorite,
    /// Star or unstar the current song.
    FavoritePlaying,
    /// Open the ratings of the row under the cursor.
    Rate,
    /// Rate the row under the cursor; 0 removes the rating.
    SetRating(u8),
    /// Open the menu of the row under the cursor, or close it.
    ContextMenu,
    /// Run this row of the menu.
    MenuChoose(usize),
    /// Close the menu.
    MenuClose,
    /// Add the songs of the row under the cursor, or the current song, to a
    /// playlist.
    AddToPlaylist,
    /// Add the whole queue to a playlist.
    AddQueueToPlaylist,
    /// Create an empty playlist.
    NewPlaylist,
    /// Rename the playlist that is open or under the cursor.
    RenamePlaylist,
    /// Ask to delete the playlist that is open or under the cursor.
    DeletePlaylist,
    /// Take the entry under the cursor out of the open playlist.
    RemoveFromPlaylist,
    /// Move that entry up.
    MoveUp,
    /// Move that entry down.
    MoveDown,
    /// Type into the name of a playlist.
    DialogChar(char),
    /// Delete a character of that name.
    DialogErase,
    /// Choose this row of the open dialog.
    DialogChoose(usize),
}

/// Data requested from the music source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// All artists.
    Artists,
    /// Albums of an artist.
    ArtistAlbums(ArtistId),
    /// One page of albums by name.
    Albums {
        /// First album.
        offset: u32,
    },
    /// Songs of an album.
    AlbumSongs(AlbumId),
    /// Songs of a playlist.
    PlaylistSongs(PlaylistId),
    /// Random songs.
    Random,
    /// All playlists.
    Playlists,
    /// Library search.
    Search(String),
    /// The server's library roots.
    MusicFolders,
    /// The top level of one library root.
    FolderIndex(MusicFolderId),
    /// The top level of several library roots, as one.
    FolderRoots {
        /// The roots to show.
        shown: Vec<MusicFolderId>,
        /// The roots whose content must not show up.
        hidden: Vec<MusicFolderId>,
    },
    /// The contents of a directory.
    Directory(FolderId),
    /// The folders of a group; their contents are read and shown as one.
    Group(Vec<Folder>),
    /// Every song under a directory, subdirectories included.
    FolderSongs(FolderId),
    /// Start a library scan on the server.
    StartScan,
    /// How the library scan is going.
    ScanStatus,
    /// The words of a song.
    Lyrics(Box<Song>),
    /// The user's favorites.
    Favorites,
}

/// Size of an album page.
pub const ALBUM_PAGE: u32 = 100;

/// Rows of a list.
#[derive(Clone, Debug)]
pub enum Items {
    /// Artists.
    Artists(Vec<Artist>),
    /// Albums.
    Albums(Vec<Album>),
    /// Songs.
    Songs(Vec<Song>),
    /// Playlists.
    Playlists(Vec<Playlist>),
    /// Grouped search results.
    Search(SearchResults),
    /// Library roots, as the server lists them; not a list on screen.
    MusicFolders(Vec<MusicFolder>),
    /// The top level of the folders: a switch per root over their contents.
    Library(Library),
    /// Subdirectories followed by songs.
    Directory(Directory),
    /// Progress of the library scan; not a list.
    Scan(ScanStatus),
    /// The words of a song, if it has any; not a list.
    Lyrics(Option<Lyrics>),
    /// Starred folders, artists, albums and songs, in groups.
    Favorites(Starred),
}

/// A library root and whether it is shown.
#[derive(Clone, Debug)]
pub struct Switch {
    /// The root.
    pub root: MusicFolder,
    /// Its contents are listed.
    pub shown: bool,
}

/// The switches of the roots and, under them, what the shown ones hold.
#[derive(Clone, Debug)]
pub struct Library {
    /// One per root of the server.
    pub switches: Vec<Switch>,
    /// What the shown roots hold, read after the switches are on screen.
    pub contents: Load<Directory>,
}

impl Library {
    pub(crate) fn len(&self) -> usize {
        self.switches.len()
            + match &self.contents {
                Load::Ready(d) => directory_len(d),
                Load::Loading | Load::Failed(_) => 1,
            }
    }

    /// The row at `i`: the switches first, then what the shown roots hold.
    pub(crate) fn row(&self, i: usize) -> Option<Row<'_>> {
        let Some(i) = i.checked_sub(self.switches.len()) else {
            return self.switches.get(i).map(Row::Switch);
        };
        match &self.contents {
            Load::Ready(d) => directory_row(d, i),
            Load::Loading => (i == 0).then_some(Row::Header(Text::Loading)),
            Load::Failed(e) => (i == 0).then_some(Row::Failed(e)),
        }
    }
}

/// Rows of a directory: its folder rows, then the songs.
fn directory_len(d: &Directory) -> usize {
    directory_head(d) + d.songs.len()
}

/// Rows before the songs of a directory: one per group and per folder outside
/// the groups, since the folders of a group share one row.
fn directory_head(d: &Directory) -> usize {
    d.folders.len() - d.groups.iter().map(|g| g.len - 1).sum::<usize>()
}

/// The row at `i` of a directory: the folders and groups in sorted order,
/// then the songs.
fn directory_row(d: &Directory, i: usize) -> Option<Row<'_>> {
    // `next` is the folder of the next row, and `at` that row's index.
    let (mut next, mut at) = (0, 0);
    for group in &d.groups {
        // Singletons before the group, one row each.
        let singles = group.first - next;
        if i < at + singles {
            return Some(Row::Folder(&d.folders[next + i - at]));
        }
        at += singles;
        next = group.first;
        if i == at {
            let members = &d.folders[next..next + group.len];
            return Some(Row::Group(&group.artist, members));
        }
        at += 1;
        next += group.len;
    }
    let singles = d.folders.len() - next;
    if i < at + singles {
        return Some(Row::Folder(&d.folders[next + i - at]));
    }
    d.songs.get(i - at - singles).map(Row::Song)
}

/// Every row of a directory, in order. Finding each one with
/// [`directory_row`] would go through the groups every time.
fn directory_rows(d: &Directory) -> impl Iterator<Item = Row<'_>> {
    let mut groups = d.groups.iter().peekable();
    let mut next = 0;
    let head = std::iter::from_fn(move || {
        if let Some(group) = groups.next_if(|g| g.first == next) {
            next += group.len;
            let members = &d.folders[group.first..next];
            return Some(Row::Group(&group.artist, members));
        }
        next += 1;
        d.folders.get(next - 1).map(Row::Folder)
    });
    head.chain(d.songs.iter().map(Row::Song))
}

/// One row of a list.
#[derive(Clone, Copy, Debug)]
pub enum Row<'a> {
    /// Title of a list that is still loading, not selectable.
    Header(Text),
    /// Folders of one primary artist, shown as one folder named after the
    /// artist; the folders are what opens.
    Group(&'a str, &'a [Folder]),
    /// An artist.
    Artist(&'a Artist),
    /// An album.
    Album(&'a Album),
    /// A song.
    Song(&'a Song),
    /// A playlist.
    Playlist(&'a Playlist),
    /// The switch of a library root.
    Switch(&'a Switch),
    /// The contents under the switches could not be read.
    Failed(&'a str),
    /// A directory.
    Folder(&'a Folder),
}

impl Items {
    /// Number of rows, headers included.
    pub fn len(&self) -> usize {
        match self {
            Self::Artists(v) => v.len(),
            Self::Albums(v) => v.len(),
            Self::Songs(v) => v.len(),
            Self::Playlists(v) => v.len(),
            Self::Search(r) => grouped_len(r),
            Self::Favorites(s) => folders_len(s) + grouped_len(&s.found),
            Self::Library(l) => l.len(),
            Self::Directory(d) => directory_len(d),
            Self::MusicFolders(_) | Self::Scan(_) | Self::Lyrics(_) => 0,
        }
    }

    /// Whether there are no rows.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The row at `i`.
    pub fn row(&self, i: usize) -> Option<Row<'_>> {
        match self {
            Self::MusicFolders(_) | Self::Scan(_) | Self::Lyrics(_) => None,
            Self::Artists(v) => v.get(i).map(Row::Artist),
            Self::Albums(v) => v.get(i).map(Row::Album),
            Self::Songs(v) => v.get(i).map(Row::Song),
            Self::Playlists(v) => v.get(i).map(Row::Playlist),
            Self::Library(l) => l.row(i),
            Self::Directory(d) => directory_row(d, i),
            Self::Search(r) => grouped_row(r, i),
            Self::Favorites(s) => match folders_len(s) {
                0 => grouped_row(&s.found, i),
                head if i >= head => grouped_row(&s.found, i - head),
                _ if i == 0 => Some(Row::Header(Text::Folders)),
                _ => s.folders.get(i - 1).map(Row::Folder),
            },
        }
    }

    /// Every row, in order: the same as [`Items::row`] for each index, but
    /// quick to go through in full.
    pub fn rows(&self) -> Box<dyn Iterator<Item = Row<'_>> + '_> {
        match self {
            Self::Directory(d) => Box::new(directory_rows(d)),
            Self::Library(l) => {
                let switches = l.switches.iter().map(Row::Switch);
                match &l.contents {
                    Load::Ready(d) => Box::new(switches.chain(directory_rows(d))),
                    Load::Loading | Load::Failed(_) => {
                        Box::new(switches.chain(l.row(l.switches.len())))
                    }
                }
            }
            _ => Box::new((0..self.len()).map_while(|i| self.row(i))),
        }
    }

    /// The songs that playing the row at `cursor` would queue, and where that
    /// row sits among them.
    pub fn songs_from(&self, cursor: usize) -> Option<(&[Song], usize)> {
        let (songs, first) = match self {
            Self::Songs(s) => (s, 0),
            Self::Directory(d) => (&d.songs, directory_head(d)),
            Self::Library(Library {
                switches,
                contents: Load::Ready(d),
            }) => (&d.songs, switches.len() + directory_head(d)),
            Self::Search(r) => (&r.songs, self.len() - r.songs.len()),
            Self::Favorites(s) => (&s.found.songs, self.len() - s.found.songs.len()),
            _ => return None,
        };
        Some((songs, cursor.saturating_sub(first)))
    }
}

/// Rows of the artists, albums and songs, with their headers.
fn grouped_len(r: &SearchResults) -> usize {
    [r.artists.len(), r.albums.len(), r.songs.len()]
        .iter()
        .filter(|n| **n > 0)
        .map(|n| n + 1)
        .sum()
}

/// Rows of the starred folders, with their header.
fn folders_len(starred: &Starred) -> usize {
    match starred.folders.len() {
        0 => 0,
        n => n + 1,
    }
}

fn grouped_row(r: &SearchResults, mut i: usize) -> Option<Row<'_>> {
    if !r.artists.is_empty() {
        if i == 0 {
            return Some(Row::Header(Text::Artists));
        }
        if i <= r.artists.len() {
            return r.artists.get(i - 1).map(Row::Artist);
        }
        i -= r.artists.len() + 1;
    }
    if !r.albums.is_empty() {
        if i == 0 {
            return Some(Row::Header(Text::Albums));
        }
        if i <= r.albums.len() {
            return r.albums.get(i - 1).map(Row::Album);
        }
        i -= r.albums.len() + 1;
    }
    if r.songs.is_empty() {
        None
    } else if i == 0 {
        Some(Row::Header(Text::Songs))
    } else {
        r.songs.get(i - 1).map(Row::Song)
    }
}

/// Loading state of a view.
#[derive(Clone, Debug)]
pub enum Load<T> {
    /// Waiting for the server.
    Loading,
    /// Data available.
    Ready(T),
    /// The request failed.
    Failed(String),
}

/// One level of the browsing stack.
#[derive(Debug)]
pub struct Page {
    /// Breadcrumb label.
    pub title: String,
    /// What was asked to fill this page.
    pub request: Request,
    /// Generation of the latest request; other replies are dropped.
    pub generation: u64,
    /// Rows.
    pub content: Load<Items>,
    /// Selected row.
    pub cursor: usize,
    /// First visible row, maintained by the view.
    pub scroll: usize,
    /// Whether more albums may exist.
    pub more: bool,
    /// Whether the next album page is in flight.
    pub loading_more: bool,
}

/// A transient message.
#[derive(Debug)]
pub struct Toast {
    /// Text.
    pub text: String,
    /// Time left on screen.
    pub left: Duration,
}

/// A search asked from outside, kept whatever the user does with the screen.
#[derive(Debug)]
pub struct RemoteSearch {
    /// Generation of its request.
    pub generation: u64,
    /// What was found.
    pub results: Load<SearchResults>,
}

/// The last track that could not be played.
#[derive(Debug, Default)]
pub struct PlayFailure {
    /// Failures so far, to tell a new one from an old one.
    pub count: u64,
    /// Queue entry that failed.
    pub token: u64,
    /// Why.
    pub reason: String,
}

/// The open art gallery: characters in tab 0, scenes in tab 1.
#[derive(Debug, Default)]
pub struct Gallery {
    /// Selected tab.
    pub tab: usize,
    /// Selected row of each tab.
    pub cursor: [usize; 2],
    /// Rows of each tab, set by the view.
    pub len: [usize; 2],
}

/// The whole application state.
#[derive(Debug, Default)]
pub struct State {
    /// Language of everything shown.
    pub lang: Lang,
    /// Selected section.
    pub section: Section,
    /// Focused area.
    pub focus: Focus,
    /// Browsing stack per section; the queue one stays empty.
    pub stacks: [Vec<Page>; 6],
    /// Selected row in the queue.
    pub queue_cursor: usize,
    /// First visible queue row, maintained by the view.
    pub queue_scroll: usize,
    /// Play queue.
    pub queue: Queue,
    /// Latest player snapshot.
    pub status: PlayerStatus,
    /// Text of the search box.
    pub query: String,
    /// The search box has the keyboard.
    pub typing: bool,
    /// Time left before searching what was typed.
    pub search_due: Option<Duration>,
    /// Section to return to when the search is cleared.
    pub(crate) search_from: Option<Section>,
    /// The library panel is hidden.
    pub hide_sidebar: bool,
    /// The stage is hidden.
    pub hide_stage: bool,
    /// Ambient mode: only the stage.
    pub ambient: bool,
    /// Art gallery, while open.
    pub gallery: Option<Gallery>,
    /// Help overlay visible.
    pub help: bool,
    /// Highlighted row of the settings panel, while it is open.
    pub settings_panel: Option<usize>,
    /// Full screen player visible.
    pub full: bool,
    /// Visualiser mode.
    pub viz: Viz,
    /// Animation level.
    pub motion: Motion,
    /// The cover is switched off.
    pub hide_cover: bool,
    /// The words being sung are not shown on the stage.
    pub hide_words: bool,
    /// Whether the stage is on screen, set by the view.
    pub stage_visible: bool,
    /// Whether the library is browsed by tags or by folders.
    pub browse: Browse,
    /// The browse mode picked with the toggle, see
    /// [`crate::Settings::chosen_browse`].
    pub chosen_browse: Option<Browse>,
    /// Every library root of the server, hidden ones included, as last heard.
    pub music_folders: Vec<MusicFolder>,
    /// Ids of the roots left out of the library: folders, artists, albums,
    /// search and random songs. Those the server no longer has do no harm.
    pub hidden_folders: BTreeSet<String>,
    /// Theme chosen, now or in an earlier session, whether or not it exists.
    pub theme: Option<String>,
    /// How ReplayGain levels the songs.
    pub replaygain: GainMode,
    /// The mode picked in the panel, see
    /// [`crate::Settings::chosen_replaygain`].
    pub chosen_replaygain: Option<GainMode>,
    /// Names of the themes there are; the first one is the default.
    pub themes: Vec<String>,
    /// Names of the scenes the stage can show.
    pub scenes: Vec<String>,
    /// Scene the stage shows now, as the interface reports it; `None` while
    /// a gallery preview is open or when no scene is shown.
    pub scene_shown: Option<String>,
    /// Plays are told to the server.
    pub scrobble: bool,
    /// The switch set in the panel, see
    /// [`crate::Settings::chosen_scrobble`].
    pub chosen_scrobble: Option<bool>,
    /// The lyrics of the full screen view.
    pub lyrics: LyricsPane,
    /// The song being listened to, for scrobbling.
    pub(crate) listen: Option<Listen>,
    /// Entry and position of a restored queue that has not been played yet.
    pub(crate) held: Option<(u64, Duration)>,
    /// The library scan being confirmed or followed.
    pub scan: Option<Scan>,
    /// Generation of the roots asked for by the settings panel, while pending.
    pub folders_fetch: Option<u64>,
    /// The roots were already asked for to explain an empty library.
    pub(crate) roots_checked: bool,
    /// The last search asked from outside.
    pub remote_search: Option<RemoteSearch>,
    /// The last album asked to be played from outside, by request generation.
    pub album_play: Option<(u64, Load<()>)>,
    /// The last playback failure.
    pub play_failure: PlayFailure,
    /// Pending messages.
    pub toasts: Vec<Toast>,
    /// The user asked to leave.
    pub quit: bool,
    /// Whether the now playing panel is on screen, set by the view.
    pub now_visible: bool,
    /// Visible list rows, set by the view.
    pub page_rows: usize,
    /// Consecutive playback failures.
    pub(crate) failures: u8,
    pub(crate) last_generation: u64,
    /// Albums or playlists being fetched to be queued: true means play next.
    pub(crate) pending_adds: HashMap<u64, bool>,
    /// The server has no favorites: they are not offered.
    pub no_favorites: bool,
    /// That was already said.
    pub(crate) told_no_favorites: bool,
    /// Marks on their way to the server.
    pub(crate) writes: Writes,
    /// The context menu, while open.
    pub menu: Option<Menu>,
    /// Generation of the songs asked for to be played from the menu.
    pub(crate) menu_play: Option<u64>,
    /// Every playlist of the server, as last heard.
    pub playlists: Vec<Playlist>,
    /// The playlist question on screen.
    pub dialog: Option<Dialog>,
    /// Lists with a write on its way; `None` is a new one.
    pub(crate) playlist_writes: HashSet<Option<PlaylistId>>,
}

impl State {
    /// The page on top of the current section.
    pub fn page(&self) -> Option<&Page> {
        self.stacks[self.section.index()].last()
    }

    /// Label of a section; the artists one holds the folders when browsing
    /// by them.
    pub fn section_title(&self, section: Section) -> &'static str {
        match (section, self.browse) {
            (Section::Artists, Browse::Folders) => Text::Folders.get(self.lang),
            _ => section.title(self.lang),
        }
    }

    /// Name of the theme in use: the chosen one if there is such a theme,
    /// else the default. Empty when there are none.
    pub fn theme_name(&self) -> &str {
        let chosen = self.themes.iter().find(|n| Some(*n) == self.theme.as_ref());
        chosen.or(self.themes.first()).map_or("", String::as_str)
    }

    /// Rows of the settings panel that can be changed.
    pub fn settings_rows(&self) -> usize {
        Setting::ALL.len() + self.music_folders.len()
    }

    /// Whether this row of the list is the switch of a library root.
    pub fn switch_at(&self, row: usize) -> bool {
        matches!(
            self.page().map(|p| &p.content),
            Some(Load::Ready(items)) if matches!(items.row(row), Some(Row::Switch(_)))
        )
    }

    /// Mutable version of [`State::page`].
    pub fn page_mut(&mut self) -> Option<&mut Page> {
        self.stacks[self.section.index()].last_mut()
    }
}

/// Input of [`crate::update`].
#[derive(Debug)]
pub enum Msg {
    /// Start up.
    Init,
    /// A user action.
    Action(Action),
    /// A player event.
    Player(PlayerEvent),
    /// A fresh player snapshot.
    Status(PlayerStatus),
    /// A reply from the music source.
    Loaded(u64, Result<Items, String>),
    /// Time passed.
    Tick(Duration),
    /// Something worth telling the user.
    Notice(String),
    /// The server answered to a mark.
    Written(Target, Change, Result<(), SourceError>),
    /// A write to a playlist ended.
    PlaylistDone(PlaylistJob, Result<PlaylistReport, SourceError>),
}

/// Work for the outside world.
#[derive(Debug)]
pub enum Effect {
    /// Ask the source and reply with [`Msg::Loaded`] and the same generation.
    Fetch(u64, Request),
    /// Play a song under a token.
    Play(u64, Song),
    /// Prepare the following song.
    PrepareNext(Option<(u64, Song)>),
    /// Pause.
    Pause,
    /// Resume.
    Resume,
    /// Stop.
    Stop,
    /// Seek.
    Seek(Duration),
    /// Set the volume.
    Volume(f32),
    /// Level the songs this way.
    ReplayGain(GainMode),
    /// Tell the server this song is playing, or, with `true`, was played.
    Scrobble(SongId, bool),
    /// Keep the gallery row chosen in a tab.
    SelectArt(usize, usize),
    /// Pick other random art.
    ShuffleArt,
    /// Pin the next character (tab 0) or scene (tab 1), random included.
    CycleArt(usize),
    /// Set a mark on the server and reply with [`Msg::Written`].
    Write(Target, Change),
    /// Write a playlist and reply with [`Msg::PlaylistDone`].
    Playlist(PlaylistJob),
}
