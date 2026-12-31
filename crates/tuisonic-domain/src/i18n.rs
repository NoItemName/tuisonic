//! Every text shown to the user, in each language. Spanish is the original.

use crate::{PlaylistEdit, PlaylistJob, PlaylistResult};

/// Language of the interface and the messages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    /// Spanish.
    #[default]
    Es,
    /// English.
    En,
}

impl Lang {
    /// The language named by a code: `es` or `en`.
    pub fn parse(code: &str) -> Option<Self> {
        match code {
            "es" => Some(Self::Es),
            "en" => Some(Self::En),
            _ => None,
        }
    }

    /// The language of a locale, given the values of `LC_ALL`, `LC_MESSAGES`
    /// and `LANG`. The first one that is set and not empty decides: Spanish if
    /// it starts with `es`, English otherwise, also when none is set.
    pub fn detect(lc_all: Option<&str>, lc_messages: Option<&str>, lang: Option<&str>) -> Self {
        let locale = [lc_all, lc_messages, lang]
            .into_iter()
            .flatten()
            .find(|value| !value.is_empty());
        match locale {
            Some(value) if value.starts_with("es") => Self::Es,
            _ => Self::En,
        }
    }

    fn pick<T>(self, es: T, en: T) -> T {
        match self {
            Self::Es => es,
            Self::En => en,
        }
    }
}

macro_rules! texts {
    ($($name:ident => $es:literal, $en:literal;)*) => {
        /// A text with nothing to fill in.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Text {
            $(#[doc = $es] $name,)*
        }

        impl Text {
            /// The text in `lang`.
            pub fn get(self, lang: Lang) -> &'static str {
                match self {
                    $(Self::$name => lang.pick($es, $en),)*
                }
            }
        }
    };
}

texts! {
    // Sections and groups.
    Artists => "Artistas", "Artists";
    Albums => "Álbumes", "Albums";
    Random => "Aleatorio", "Random";
    Playlists => "Playlists", "Playlists";
    Queue => "Cola", "Queue";
    Songs => "Canciones", "Songs";
    Folders => "Carpetas", "Folders";
    // Favorites, ratings and the context menu.
    Favorites => "Favoritos", "Favorites";
    NoFavorites => "Todavía no hay favoritos", "No favorites yet";
    NoFavoritesSupport => "Este servidor no admite favoritos",
        "This server has no favorites";
    ToggleFavorite => "Marcar / quitar favorito", "Star / unstar";
    FavoritePlaying => "Favorito: lo que suena", "Favorite: now playing";
    RateRow => "Puntuar…", "Rate…";
    RowMenu => "Menú de la fila", "Row menu";
    MenuPlay => "Reproducir", "Play";
    MenuAppend => "Agregar a la cola", "Add to queue";
    MenuOpen => "Abrir", "Open";
    MenuGoArtist => "Ir al artista", "Go to artist";
    MenuGoAlbum => "Ir al álbum", "Go to album";
    MenuStar => "Marcar favorito", "Add to favorites";
    MenuUnstar => "Quitar de favoritos", "Remove from favorites";
    NoRating => "Sin puntaje", "No rating";
    NotInQueue => "Ese tema ya no está en la cola", "That song is no longer in the queue";
    // Editing playlists.
    AddToList => "Agregar a una lista…", "Add to a playlist…";
    AddQueueToList => "Agregar la cola a una lista…", "Add the queue to a playlist…";
    NewList => "Lista nueva…", "New playlist…";
    RenameList => "Renombrar lista…", "Rename playlist…";
    DeleteList => "Borrar lista…", "Delete playlist…";
    RemoveFromList => "Quitar de la lista", "Remove from the playlist";
    MoveUp => "Subir en la lista", "Move up in the playlist";
    MoveDown => "Bajar en la lista", "Move down in the playlist";
    ChooseListTitle => "Agregar a… — Esc cierra", "Add to… — Esc closes";
    NewListTitle => "Lista nueva — Enter crea · Esc cancela",
        "New playlist — Enter creates · Esc cancels";
    RenameListTitle => "Renombrar — Enter guarda · Esc cancela",
        "Rename — Enter saves · Esc cancels";
    DeleteListTitle => "Borrar lista", "Delete playlist";
    DeleteYes => "[ Sí, borrarla ]", "[ Yes, delete it ]";
    DeleteNo => "[ No, conservarla ]", "[ No, keep it ]";
    NameNeeded => "Escribí un nombre para la lista", "Type a name for the playlist";
    NoSongsToAdd => "No hay canciones para agregar", "There are no songs to add";
    PlaylistBusy => "Todavía se está guardando el cambio anterior",
        "The previous change is still being saved";
    // Several playlist keys share a line of the help.
    HelpListAdd => "Listas: agregar, cola, nueva", "Playlists: add, queue, new";
    HelpListManage => "Listas: renombrar, borrar", "Playlists: rename, delete";
    HelpListEntry => "En lista: quitar, subir, bajar", "In a list: remove, up, down";
    HelpLyrics => "Letra: entera, en el escenario", "Lyrics: whole, on the stage";
    // Browse modes.
    BrowseTags => "Navegar por etiquetas", "Browsing by tags";
    BrowseFolders => "Navegar por carpetas", "Browsing by folders";
    ToggleBrowse => "Etiquetas / carpetas", "Tags / folders";
    // Views.
    TooSmall => "Terminal muy chica (mínimo 60×15)", "Terminal too small (minimum 60×15)";
    Stage => "Escenario", "Stage";
    Library => "Biblioteca", "Library";
    NothingPlaying => "Nada en reproducción", "Nothing playing";
    NowPlaying => "Reproduciendo", "Now playing";
    NowPlayingClose => "Reproduciendo — {back} cierra", "Now playing — {back} closes";
    Stopped => "Detenido", "Stopped";
    GalleryTitle => "Galería — {enter} elige · {tab} cambia · {back} cierra",
        "Gallery — {enter} picks · {tab} switches · {back} closes";
    TabCharacters => " Personajes ", " Characters ";
    TabScenes => " Escenas ", " Scenes ";
    AtRandom => "Al azar", "Random";
    SearchPlaceholder => "Buscar en la biblioteca…", "Search the library…";
    QueueEmpty => "La cola está vacía. «{append}» agrega temas.", "The queue is empty. “{append}” adds songs.";
    Loading => "Cargando…", "Loading…";
    RetryHint => "{enter} para reintentar", "{enter} to retry";
    NoResults => "Sin resultados", "No results";
    TypingHint => " Enter o ↓ va a los resultados · Esc borra y vuelve",
        " Enter or ↓ goes to the results · Esc clears and returns";
    ShuffleOn => "⇄ mezcla", "⇄ shuffle";
    ShuffleOff => "⇄ no", "⇄ off";
    RepeatOff => "↻ no", "↻ off";
    RepeatAll => "↻ todo", "↻ all";
    RepeatOne => "↻ uno", "↻ one";
    HelpHint => " {help} ayuda", " {help} help";
    HelpTitle => "Ayuda — Esc cierra", "Help — Esc closes";
    SidebarHidden => " (oculta)", " (hidden)";
    SidebarVisible => " (visible)", " (visible)";
    // Settings panel.
    Settings => "Ajustes", "Settings";
    SettingsButton => " ⚙ ajustes", " ⚙ settings";
    SettingsTitle => "Ajustes — {enter} cambia · {back} cierra",
        "Settings — {enter} changes · {back} closes";
    SettingVolume => "Volumen", "Volume";
    SettingCover => "Carátula", "Cover";
    SettingWords => "Letra cantada", "Stage lyrics";
    SettingViz => "Visualizador", "Visualiser";
    SettingMotion => "Animaciones", "Animations";
    SettingCharacter => "Personaje", "Character";
    SettingScene => "Escena", "Scene";
    SettingBrowse => "Navegación", "Browse mode";
    SettingTheme => "Tema", "Theme";
    SettingReplayGain => "ReplayGain", "ReplayGain";
    GainTrack => "por tema", "per track";
    GainAlbum => "por álbum", "per album";
    SettingScrobble => "Scrobbling", "Scrobbling";
    // Lyrics.
    Lyrics => "Letra", "Lyrics";
    NoLyrics => "Esta canción no tiene letra", "This song has no lyrics";
    ShowLyrics => "[ Letra ({lyrics}) ]", "[ Lyrics ({lyrics}) ]";
    HideLyrics => "[ Ocultar letra ({lyrics}) ]", "[ Hide lyrics ({lyrics}) ]";
    // Saved queue.
    QueueUnreadable => "aviso: la cola guardada está dañada o es de otra versión; no se restaura",
        "warning: the saved queue is damaged or from another version; not restored";
    FoldersHeader => "Carpetas de la biblioteca que se ven",
        "Library folders shown";
    NoFolders => "No hay carpetas", "No folders";
    ReadOnlyNote => "Solo lectura: se edita en config.toml", "Read only: edit in config.toml";
    ConfigFile => "Archivo", "Config file";
    Language => "Idioma", "Language";
    LanguageName => "español", "English";
    Server => "Servidor", "Server";
    ValueOn => "sí", "on";
    ValueOff => "no", "off";
    ValueAll => "todo", "all";
    ValueOne => "uno", "one";
    ValueShown => "visible", "shown";
    ValueHidden => "no visible", "hidden";
    VizSpectrum => "espectro", "spectrum";
    VizMirror => "espejo", "mirror";
    VizScope => "osciloscopio", "scope";
    VizOff => "apagado", "off";
    MotionFull => "completas", "full";
    MotionReduced => "reducidas", "reduced";
    MotionOff => "apagadas", "off";
    ByTags => "etiquetas", "tags";
    ByFolders => "carpetas", "folders";
    // Empty library and its scan.
    LibraryEmpty => "La biblioteca está vacía", "The library is empty";
    NothingShown => "No hay nada en las carpetas visibles. «{settings}» muestra las ocultas.",
        "Nothing in the shown folders. “{settings}” shows the hidden ones.";
    ScanButton => "[ Escanear biblioteca ({scan}) ]", "[ Scan library ({scan}) ]";
    ScanTitle => "Escanear", "Scan";
    ScanQuestion => "¿Escanear la biblioteca en el servidor?",
        "Scan the library on the server?";
    ScanYes => "[ Escanear ({enter}) ]", "[ Scan ({enter}) ]";
    ScanDecline => "[ Cancelar ({back}) ]", "[ Cancel ({back}) ]";
    ScanNo => "[ Cancelar (Esc) ]", "[ Cancel (Esc) ]";
    // Command palette.
    PaletteTitle => "Comandos — {enter} ejecuta · Esc cierra",
        "Commands — {enter} runs · Esc closes";
    // Notices.
    AnimationsFull => "Animaciones: completas", "Animations: full";
    AnimationsReduced => "Animaciones: reducidas", "Animations: reduced";
    AnimationsOff => "Animaciones: apagadas", "Animations: off";
    // Key names.
    KeyPageUp => "RePág", "PgUp";
    KeyPageDown => "AvPág", "PgDn";
    KeyBackTab => "Mayús+Tab", "Shift+Tab";
    KeySpace => "Espacio", "Space";
    KeyShift => "Mayús", "Shift";
    KeyHome => "Inicio", "Home";
    KeyEnd => "Fin", "End";
    KeyDelete => "Supr", "Del";
    // Key help.
    CommandPalette => "Paleta de comandos", "Command palette";
    ToggleLibrary => "Mostrar / ocultar biblioteca", "Show / hide library";
    Up => "Subir", "Up";
    Down => "Bajar", "Down";
    Top => "Ir al principio", "Go to top";
    Bottom => "Ir al final", "Go to bottom";
    PageUp => "Página arriba", "Page up";
    PageDown => "Página abajo", "Page down";
    Back => "Volver / cerrar", "Back / close";
    Enter => "Entrar / reproducir", "Open / play";
    FocusNext => "Panel siguiente", "Next panel";
    FocusPrev => "Panel anterior", "Previous panel";
    PlayPause => "Pausar / seguir", "Pause / resume";
    Next => "Siguiente", "Next";
    Previous => "Anterior / reiniciar", "Previous / restart";
    SeekBack => "Retroceder 10 s", "Back 10 s";
    SeekForward => "Avanzar 10 s", "Forward 10 s";
    VolumeDown => "Bajar volumen", "Volume down";
    VolumeUp => "Subir volumen", "Volume up";
    Shuffle => "Mezcla", "Shuffle";
    Repeat => "Repetición", "Repeat";
    Append => "Encolar al final", "Add to queue";
    PlayNext => "Reproducir a continuación", "Play next";
    Remove => "Quitar de la cola", "Remove from queue";
    Search => "Buscar", "Search";
    ScanLibrary => "Escanear biblioteca vacía", "Scan empty library";
    ToggleStage => "Mostrar / ocultar escenario", "Show / hide stage";
    Ambient => "Modo ambiente", "Ambient mode";
    Gallery => "Galería de arte ({tab} cambia)", "Art gallery ({tab} switches)";
    ShuffleArt => "Otro arte al azar", "Other random art";
    CycleViz => "Cambiar visualizador", "Change visualiser";
    FullScreen => "Pantalla completa", "Full screen";
    CycleMotion => "Animaciones: nivel", "Animation level";
    ToggleCover => "Mostrar / ocultar carátula", "Show / hide cover";
    ToggleWords => "Letra en el escenario", "Lyrics on the stage";
    Help => "Ayuda", "Help";
    Quit => "Salir", "Quit";
    // Command line.
    UseEsOrEn => "usá es o en", "use es or en";
    ServerPrompt => "Servidor (https://…)", "Server (https://…)";
    LoginTitle => "Conectar al servidor", "Connect to the server";
    Password => "Contraseña", "Password";
    ConnectButton => "[ Conectar ]", "[ Connect ]";
    LeaveButton => "[ Salir (Esc) ]", "[ Quit (Esc) ]";
    Connecting => "Conectando…", "Connecting…";
    LoginHint => "Tab cambia de campo · Enter conecta", "Tab moves between fields · Enter connects";
    PasswordNotKept => "Sin llavero: la contraseña no se guardó", "No keyring: the password was not saved";
    UserPrompt => "Usuario", "Username";
    CredentialsInUrl => "no pongas usuario ni contraseña en la dirección del servidor",
        "do not put a user name or password in the server address";
    Connected => "Conectado.", "Connected.";
    // Control by an agent (MCP).
    NotRunning => "tuisonic no está abierto", "tuisonic is not open";
    NoAnswer => "tuisonic no respondió", "tuisonic did not answer";
    NoControl => "aviso: no se pudo abrir el control para agentes (MCP)",
        "warning: the control for agents (MCP) could not be opened";
    BadArguments => "argumentos inválidos", "invalid arguments";
    Unconfirmed => "se pidió, pero no se pudo confirmar que haya tenido efecto",
        "it was requested, but its effect could not be confirmed";
    Busy => "no se hizo: otro pedido seguía en curso",
        "not done: another request was still in progress";
    Interrupted => "el pedido se interrumpió: algo cambió en la interfaz",
        "the request was interrupted: something changed in the interface";
    NoNextTrack => "no hay tema siguiente: es el final de la cola",
        "there is no next track: this is the end of the queue";
    NothingAudible => "no está sonando nada", "nothing is playing";
    NoSearch => "no hay resultados de búsqueda: usá search primero",
        "there are no search results: use search first";
    UnknownResult => "ese id no está en la última búsqueda",
        "that id is not in the last search";
    ArtistNotPlayable => "un artista no se puede reproducir: elegí una canción o un álbum",
        "an artist cannot be played: choose a song or an album";
    EmptyAlbum => "el álbum no tiene canciones", "the album has no songs";
    NothingQueued => "no hay nada en la cola", "there is nothing in the queue";
    QueryTooShort => "la búsqueda necesita al menos 2 caracteres",
        "the search needs at least 2 characters";
    NoStage => "no hay escenario: está oculto o sin escenas",
        "there is no stage: it is hidden or has no scenes";
    ToolNowPlaying => "Qué está sonando: título, artista, álbum, estado, posición, duración y volumen.",
        "What is playing: title, artist, album, state, position, duration and volume.";
    ToolPlayPause => "Pausa o reanuda la música.", "Pauses or resumes the music.";
    ToolNext => "Pasa al tema siguiente.", "Skips to the next track.";
    ToolPrevious => "Vuelve al tema anterior (o reinicia el actual).",
        "Goes back to the previous track (or restarts this one).";
    ToolSearch => "Busca en la biblioteca, muestra los resultados en pantalla y los devuelve con un id cada uno.",
        "Searches the library, shows the results on screen and returns them, each with an id.";
    ToolPlayResult => "Reproduce una canción o un álbum de la última búsqueda, por su id. Reemplaza la cola: una canción deja en la cola todas las canciones encontradas y empieza por ella, como Enter en la búsqueda; un álbum deja sus canciones y empieza por la primera.",
        "Plays a song or an album of the last search, by its id. It replaces the queue: a song queues every song found and starts with it, as Enter does on the results; an album queues its songs and starts with the first.";
    ToolSetVolume => "Cambia el volumen, de 0 a 100.", "Sets the volume, from 0 to 100.";
    ToolSetTheme => "Cambia el tema de colores.", "Changes the colour theme.";
    ToolSetScene => "Cambia la escena de fondo del escenario.",
        "Changes the background scene of the stage.";
    NoServer => "no hay ningún servidor configurado", "no server is configured";
    PasswordForgotten => "Contraseña olvidada.", "Password forgotten.";
    BadCredentials => "usuario o contraseña incorrectos", "wrong user name or password";
    MissingPassword => "falta la contraseña: usá TUISONIC_PASSWORD o password_command",
        "no password: use TUISONIC_PASSWORD or password_command";
    KeyringWaiting => "Esperando al llavero: puede estar pidiendo permiso en la pantalla de esa máquina. \
         Para no usarlo, cortá con Ctrl+C y definí TUISONIC_PASSWORD.",
        "Waiting for the keyring: it may be asking for permission on the screen of that machine. \
         To do without it, press Ctrl+C and set TUISONIC_PASSWORD.";
    Cancelled => "cancelado", "cancelled";
    // Personal art.
    CannotRead => "no se puede leer", "cannot be read";
    NotAFile => "no es un archivo", "not a file";
    TooBig => "pesa más de 8 MB", "larger than 8 MB";
    NotUtf8 => "no es texto UTF-8", "not UTF-8 text";
    UnknownField => "clave desconocida", "unknown field";
    UnknownVariant => "valor desconocido", "unknown variant";
    BadPng => "no es un PNG válido", "not a valid PNG";
    FrameNotAsIdle => "el cuadro no mide lo mismo que en idle",
        "the frame size differs from idle's";
    MissingIdle => "falta idle.png", "idle.png is missing";
    MissingBackground => "falta background.png", "background.png is missing";
    NotAsBackground => "no mide lo mismo que el fondo", "the size differs from the background's";
    GroundOutside => "ground cae fuera del fondo", "ground falls outside the background";
    CannotReadFolder => "no se puede leer la carpeta", "the folder cannot be read";
    NameNotUtf8 => "el nombre no es UTF-8", "the name is not UTF-8";
    UnknownName => "nombre desconocido, no se usa", "unknown name, not used";
    RepeatedName => "nombre repetido, gana la carpeta", "repeated name, the folder wins";
    // Choreographies.
    NoSteps => "[choreo] no tiene pasos: falta steps", "[choreo] has no steps";
    TooManySteps => "[choreo] tiene más de 256 pasos", "[choreo] has more than 256 steps";
    TooManyMoves => "hay más de 16 movimientos en [moves]", "more than 16 moves in [moves]";
    MovesTooBig => "los movimientos suman más de 16 MB en memoria",
        "the moves take more than 16 MB of memory";
    MovesUnused => "hay [moves] pero falta [choreo] con los pasos",
        "there are [moves] but no [choreo] with the steps";
    MoveNotListed => "no está en [moves], no se usa", "not in [moves], not used";
    // The `art` command.
    ArtCharacters => "Personajes", "Characters";
    ArtScenes => "Escenas", "Scenes";
    BuiltIn => "integrado", "built-in";
    Personal => "personal", "personal";
    Warning => "aviso", "warning";
    NoArtFolder => "no se encuentra la carpeta de arte del usuario",
        "the user's art folder cannot be found";
    NoSuchFolder => "no existe la carpeta", "the folder does not exist";
}

/// The title of built-in art where it differs from the one in its files,
/// which are in Spanish.
pub fn builtin_title(name: &str, lang: Lang) -> Option<&'static str> {
    let english = match name {
        "campamento" => "Lakeside camp",
        "casa-lluvia" => "House in the rain",
        "castillo-noche" => "Castle at night",
        "ciudad-neon" => "Neon city",
        "gato" => "Cat",
        "fantasma" => "Ghost",
        _ => return None,
    };
    lang.pick(None, Some(english))
}

/// Album count of an artist.
pub fn album_count(lang: Lang, n: u32) -> String {
    format!("{n} {}", lang.pick("álb.", "alb."))
}

/// A favorite or rating the server did not take, and why.
pub fn mark_failed(lang: Lang, name: &str, why: &str) -> String {
    match lang {
        Lang::Es => format!("No se pudo guardar «{name}»: {why}"),
        Lang::En => format!("Could not save “{name}”: {why}"),
    }
}

/// The question before deleting the playlist called `name`.
pub fn delete_question(lang: Lang, name: &str) -> String {
    match lang {
        Lang::Es => format!("¿Borrar la lista «{name}» del servidor?"),
        Lang::En => format!("Delete the playlist “{name}” from the server?"),
    }
}

/// Notice of how a write to a playlist ended.
pub fn playlist_outcome(lang: Lang, job: &PlaylistJob, result: &PlaylistResult) -> String {
    let (name, edit) = match job {
        PlaylistJob::Create { name, .. } => (name, None),
        PlaylistJob::Edit { name, edit, .. } => (name, Some(edit)),
    };
    let es = lang == Lang::Es;
    let quoted = |name: &str| {
        if es {
            format!("«{name}»")
        } else {
            format!("“{name}”")
        }
    };
    let list = quoted(name);
    let pick = |a: String, b: String| if es { a } else { b };
    match result {
        PlaylistResult::Done => match edit {
            None => pick(
                format!("Lista creada: {list}"),
                format!("Playlist created: {list}"),
            ),
            Some(PlaylistEdit::Add(songs)) => {
                let n = songs.len();
                pick(
                    format!("{n} tema(s) agregados a {list}"),
                    format!("{n} song(s) added to {list}"),
                )
            }
            Some(PlaylistEdit::Remove { .. }) => pick(
                format!("Tema quitado de {list}"),
                format!("Song removed from {list}"),
            ),
            Some(PlaylistEdit::Move { .. }) => pick(
                format!("Orden guardado en {list}"),
                format!("Order saved in {list}"),
            ),
            Some(PlaylistEdit::Rename { name: new, .. }) => {
                let new = quoted(new);
                pick(
                    format!("Lista renombrada a {new}"),
                    format!("Playlist renamed to {new}"),
                )
            }
            Some(PlaylistEdit::Delete { .. }) => pick(
                format!("Lista {list} borrada"),
                format!("Playlist {list} deleted"),
            ),
        },
        PlaylistResult::Changed => pick(
            format!("{list} cambió en el servidor: no se tocó y ya está recargada"),
            format!("{list} changed on the server: left alone and reloaded"),
        ),
        PlaylistResult::ReadOnly => pick(
            format!("{list} no es tuya: no se puede editar"),
            format!("{list} is not yours: it cannot be edited"),
        ),
        PlaylistResult::HiddenSongs => pick(
            format!("{list} tiene temas que el servidor no muestra: no se edita para no perderlos"),
            format!("{list} has songs the server does not show: not edited, to keep them"),
        ),
        PlaylistResult::TooLong => pick(
            format!("{list} es demasiado larga para este servidor: no se tocó"),
            format!("{list} is too long for this server: left alone"),
        ),
        PlaylistResult::NotApplied(error) => {
            let why = error.as_ref().map(|e| format!(": {}", e.message(lang)));
            let why = why.unwrap_or_default();
            pick(
                format!("El servidor no aplicó el cambio en {list}{why}"),
                format!("The server did not apply the change to {list}{why}"),
            )
        }
        PlaylistResult::Mismatch => pick(
            format!("{list} no quedó como se pidió: revisala"),
            format!("{list} did not end up as asked: check it"),
        ),
        PlaylistResult::Unconfirmed(error) => {
            let why = error.message(lang);
            pick(
                format!("No se pudo comprobar el cambio en {list}: {why}"),
                format!("Could not check the change to {list}: {why}"),
            )
        }
    }
}

/// A write to a playlist that was not even sent, and why.
pub fn playlist_failed(lang: Lang, name: &str, why: &str) -> String {
    match lang {
        Lang::Es => format!("No se pudo cambiar «{name}»: {why}"),
        Lang::En => format!("Could not change “{name}”: {why}"),
    }
}

/// Palette command that rates the row under the cursor.
pub fn rating_entry(lang: Lang, stars: u8) -> String {
    let value = match stars {
        0 => Text::NoRating.get(lang).to_owned(),
        n => format!("{n} {}", "★".repeat(usize::from(n))),
    };
    format!("{}: {value}", lang.pick("Puntuar", "Rate"))
}

/// Song count of a playlist.
pub fn song_count(lang: Lang, n: u32) -> String {
    format!("{n} {}", lang.pick("temas", "songs"))
}

/// Notice after adding songs to the queue, after the current one if `next`.
pub fn queued(lang: Lang, n: usize, next: bool) -> String {
    let place = if next {
        lang.pick("a continuación", "up next")
    } else {
        lang.pick("al final de la cola", "added to the queue")
    };
    format!("{n} {} {place}", lang.pick("tema(s)", "song(s)"))
}

/// Progress of the library scan.
pub fn scanning(lang: Lang, count: u64) -> String {
    match lang {
        Lang::Es => format!("Escaneando… {count} elementos"),
        Lang::En => format!("Scanning… {count} items"),
    }
}

/// Notice when the library scan is over.
pub fn scan_done(lang: Lang, count: u64) -> String {
    match lang {
        Lang::Es => format!("Escaneo terminado: {count} elementos"),
        Lang::En => format!("Scan finished: {count} items"),
    }
}

/// Notice when the library scan cannot be started or followed.
pub fn scan_failed(lang: Lang, why: &str) -> String {
    match lang {
        Lang::Es => format!("No se pudo escanear: {why}"),
        Lang::En => format!("Could not scan: {why}"),
    }
}

/// Title of the search results.
pub fn search_title(lang: Lang, query: &str) -> String {
    match lang {
        Lang::Es => format!("Búsqueda «{query}»"),
        Lang::En => format!("Search “{query}”"),
    }
}

/// A search asked from outside that could not be done, and why.
pub fn search_failed(lang: Lang, why: &str) -> String {
    format!(
        "{}: {why}",
        lang.pick("la búsqueda falló", "the search failed")
    )
}

/// A track that could not be played, and why.
pub fn playback_failed(lang: Lang, why: &str) -> String {
    format!(
        "{}: {why}",
        lang.pick("No se pudo reproducir", "Could not play")
    )
}

/// A required answer left empty.
pub fn missing_value(lang: Lang, label: &str) -> String {
    format!(
        "{label}: {}",
        lang.pick("falta el dato", "a value is required")
    )
}

/// Prompt for the password of a user.
pub fn password_prompt(lang: Lang, username: &str) -> String {
    format!(
        "{} {username}: ",
        lang.pick("Contraseña de", "Password for")
    )
}

/// The password could not be kept; `config` is the configuration file.
pub fn no_keyring(lang: Lang, config: &str) -> String {
    match lang {
        Lang::Es => format!(
            "No hay un llavero disponible: la contraseña no se guardó y se va a pedir en cada \
             inicio.\nPara evitarlo, agregá password_command en {config}"
        ),
        Lang::En => format!(
            "No keyring is available: the password was not saved and will be asked for on every \
             start.\nTo avoid it, add password_command to {config}"
        ),
    }
}

/// The server could not be reached.
pub fn could_not_connect(lang: Lang, why: &str) -> String {
    format!(
        "{}: {why}",
        lang.pick("no se pudo conectar", "could not connect")
    )
}

/// Label of the cause of an error.
pub fn cause(lang: Lang, why: &str) -> String {
    format!("{}: {why}", lang.pick("causa", "cause"))
}

/// A background thread panicked at `place`.
pub fn background_failed(lang: Lang, place: &str) -> String {
    format!(
        "{} {place}",
        lang.pick(
            "aviso: una tarea de fondo falló en",
            "warning: a background task failed at"
        )
    )
}

/// The configuration names a theme there is not.
pub fn unknown_theme(lang: Lang, name: &str) -> String {
    match lang {
        Lang::Es => format!("aviso: no hay un tema llamado «{name}», se usa mocha"),
        Lang::En => format!("warning: there is no theme called \"{name}\", using mocha"),
    }
}

/// The server did not take a scrobble.
pub fn scrobble_failed(lang: Lang, why: &str) -> String {
    format!(
        "{}: {why}",
        lang.pick("no se pudo hacer scrobble", "could not scrobble")
    )
}

/// The lyrics could not be fetched.
pub fn lyrics_failed(lang: Lang, why: &str) -> String {
    format!(
        "{}: {why}",
        lang.pick("no se pudo traer la letra", "could not get the lyrics")
    )
}

/// An agent asked for a theme that does not exist.
pub fn no_such_theme(lang: Lang, name: &str, valid: &[String]) -> String {
    let valid = valid.join(", ");
    match lang {
        Lang::Es => format!("no hay un tema llamado «{name}». Los que hay: {valid}"),
        Lang::En => format!("there is no theme called \"{name}\". Valid ones: {valid}"),
    }
}

/// An agent asked for a scene that does not exist.
pub fn no_such_scene(lang: Lang, name: &str, valid: &[String]) -> String {
    let valid = valid.join(", ");
    match lang {
        Lang::Es => format!("no hay una escena llamada «{name}». Las que hay: {valid}"),
        Lang::En => format!("there is no scene called \"{name}\". Valid ones: {valid}"),
    }
}

/// A theme file that was left out; `why` says what is wrong with it.
pub fn theme_skipped(lang: Lang, file: &str, why: &str) -> String {
    format!(
        "{} {file}: {why}",
        lang.pick("aviso: se ignora el tema", "warning: ignoring theme")
    )
}

/// An art description that does not parse.
pub fn bad_toml(lang: Lang, line: usize, why: &str) -> String {
    format!(
        "{} {line}: {why}",
        lang.pick("TOML inválido en la línea", "invalid TOML on line")
    )
}

/// An art image with impossible dimensions.
pub fn size_out_of_range(lang: Lang, width: u32, height: u32) -> String {
    match lang {
        Lang::Es => format!("tamaño {width}×{height} fuera de rango"),
        Lang::En => format!("size {width}×{height} out of range"),
    }
}

/// An art image of odd height.
pub fn odd_height(lang: Lang, height: u32) -> String {
    match lang {
        Lang::Es => format!("el alto ({height}) tiene que ser par"),
        Lang::En => format!("the height ({height}) must be even"),
    }
}

/// A strip whose width does not hold whole frames.
pub fn width_not_multiple(lang: Lang, width: u32, frame: u32) -> String {
    match lang {
        Lang::Es => format!("el ancho ({width}) no es múltiplo del ancho de cuadro ({frame})"),
        Lang::En => format!("the width ({width}) is not a multiple of the frame width ({frame})"),
    }
}

/// A frame wider than allowed.
pub fn frame_too_wide(lang: Lang, width: u32, height: u32, max: u32) -> String {
    match lang {
        Lang::Es => format!("cuadro de {width}×{height}: el ancho máximo es {max}"),
        Lang::En => format!("{width}×{height} frame: the maximum width is {max}"),
    }
}

/// A strip with more frames than allowed.
pub fn too_many_frames(lang: Lang, frames: u32) -> String {
    match lang {
        Lang::Es => format!("{frames} cuadros: el máximo es 32"),
        Lang::En => format!("{frames} frames: the maximum is 32"),
    }
}

/// A step of a choreography that is not `name` or `name xN`.
pub fn bad_step(lang: Lang, step: &str) -> String {
    match lang {
        Lang::Es => format!("paso {step:?}: se escribe \"nombre\" o \"nombre x4\", de x1 a x64"),
        Lang::En => format!("step {step:?}: write \"name\" or \"name x4\", from x1 to x64"),
    }
}

/// A step that names no move.
pub fn unknown_move(lang: Lang, name: &str) -> String {
    match lang {
        Lang::Es => format!("el paso {name:?} no está en [moves]"),
        Lang::En => format!("step {name:?} is not in [moves]"),
    }
}

/// A move whose name cannot be that of a file.
pub fn bad_move_name(lang: Lang, name: &str) -> String {
    match lang {
        Lang::Es => {
            format!("movimiento {name:?}: solo letras minúsculas sin acento, números, - y _")
        }
        Lang::En => format!("move {name:?}: only lowercase letters, digits, - and _"),
    }
}

/// A move with a length that is not allowed.
pub fn bad_move_beats(lang: Lang, name: &str) -> String {
    match lang {
        Lang::Es => format!("movimiento {name:?}: beats va de 1 a 64"),
        Lang::En => format!("move {name:?}: beats goes from 1 to 64"),
    }
}

/// A move without its image.
pub fn missing_move(lang: Lang, name: &str) -> String {
    match lang {
        Lang::Es => format!("falta move-{name}.png"),
        Lang::En => format!("move-{name}.png is missing"),
    }
}

/// A colour that is not `#rrggbb`.
pub fn bad_colour(lang: Lang, text: &str) -> String {
    format!(
        "{}: {text:?}",
        lang.pick("color inválido", "invalid colour")
    )
}

/// Result of `art check` when nothing is wrong.
pub fn art_check_ok(lang: Lang, characters: usize, scenes: usize) -> String {
    match lang {
        Lang::Es => format!("Sin problemas: {characters} personajes y {scenes} escenas"),
        Lang::En => format!("No problems: {characters} characters and {scenes} scenes"),
    }
}

/// Count of files with problems found by `art check`.
pub fn art_problems(lang: Lang, n: usize) -> String {
    match lang {
        Lang::Es => format!("{n} archivo(s) con problemas"),
        Lang::En => format!("{n} file(s) with problems"),
    }
}

/// `art preview` with a name that is neither a character nor a scene.
pub fn no_such_art(lang: Lang, name: &str) -> String {
    match lang {
        Lang::Es => format!("no hay ningún personaje ni escena llamado «{name}»"),
        Lang::En => format!("there is no character or scene named “{name}”"),
    }
}

/// Palette command that opens a section.
pub fn section_entry(lang: Lang, section: &str) -> String {
    format!("{}: {section}", lang.pick("Sección", "Section"))
}

/// Palette command that chooses a theme.
pub fn theme_entry(lang: Lang, theme: &str) -> String {
    format!("{}: {theme}", lang.pick("Tema", "Theme"))
}

/// Palette command that pins a scene.
pub fn scene_entry(lang: Lang, scene: &str) -> String {
    format!("{}: {scene}", lang.pick("Escena", "Scene"))
}

/// A name in `[keys]` that is no action; `valid` lists the ones there are.
pub fn unknown_key_action(lang: Lang, name: &str, valid: &str) -> String {
    match lang {
        Lang::Es => format!("[keys]: no hay una acción llamada `{name}`. Las que hay: {valid}"),
        Lang::En => format!("[keys]: there is no action called `{name}`. Valid ones: {valid}"),
    }
}

/// Something in `[keys]` that is not a key that can be bound.
pub fn unknown_key(lang: Lang, action: &str, key: &str) -> String {
    match lang {
        Lang::Es => format!("[keys]: tecla desconocida `{key}` en `{action}`"),
        Lang::En => format!("[keys]: unknown key `{key}` in `{action}`"),
    }
}

/// One key bound to two actions.
pub fn key_conflict(lang: Lang, key: &str, first: &str, second: &str) -> String {
    match lang {
        Lang::Es => format!(
            "[keys]: `{key}` está asignada a `{first}` y a `{second}`; cambiá o vaciá una de las dos"
        ),
        Lang::En => format!(
            "[keys]: `{key}` is bound to both `{first}` and `{second}`; change or empty one of them"
        ),
    }
}

/// Ctrl+C given to an action other than quitting.
pub fn key_reserved(lang: Lang, action: &str) -> String {
    match lang {
        Lang::Es => format!("[keys]: Ctrl+C siempre sale: no se puede asignar a `{action}`"),
        Lang::En => format!("[keys]: Ctrl+C always quits: it cannot be bound to `{action}`"),
    }
}

#[cfg(test)]
mod tests;
