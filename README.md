# tuisonic

> **Nota:** este proyecto fue desarrollado con fuerte asistencia de IA (Claude, de Anthropic). Antes de usarlo en serio conviene revisar el código y correr las pruebas.

Cliente de música para la terminal, escrito en Rust. Se conecta a
`rusonic` y a servidores compatibles con la API Subsonic. Reproduce el
audio por sí mismo.

## Estado

Usable, pero temprano. Se probó contra `rusonic` y Airsonic (API 1.15.0).
Navidrome todavía no se probó. Por ahora se prueba solo en Linux.

## Qué hace

- Reproduce FLAC, MP3, Ogg Vorbis, Opus, AAC/M4A, ALAC y WAV, con reproducción
  continua entre temas.
- Sobrevive a cortes de red de hasta unos 30 segundos y a cambios del
  dispositivo de salida.
- Muestra la carátula real del álbum, con gráficos de la terminal (Kitty,
  Sixel, iTerm2) o medios bloques. El color de acento sale de la carátula.
- Escenario aparte de la carátula, con personajes y escenas dibujados a mano y
  efectos (lluvia, tormenta, nieve, estrellas, luciérnagas, niebla, brasas)
  que siguen a la música.
- La forma de onda del tema es la barra de progreso. Con un clic o arrastrando
  se salta a otra posición.
- Visualizadores: espectro, barras espejadas y osciloscopio.
- Búsqueda siempre visible arriba, que busca mientras se escribe.
- Control por D-Bus (MPRIS): reproducir, pausar, siguiente, anterior, posición
  y volumen.
- Mouse: clic, doble clic, clic derecho, rueda y forma de onda.
- Favoritos y puntajes guardados en el servidor, y menú contextual en cada fila.
- Edición de listas de reproducción: crear, renombrar, borrar, agregar, quitar
  y ordenar.
- Guarda entre sesiones el volumen, la mezcla, los paneles y las preferencias, y
  al volver a abrir muestra la última cola en pausa donde quedó.
- Letra de la canción en la pantalla completa; si tiene tiempos, sigue a la
  música.
- Scrobbling opcional, apagado por defecto.

## Qué necesitás

Para usarlo, no para compilarlo:

- **Un servidor** con la API Subsonic o Airsonic, o rusonic. La conversión de
  formato la hace el servidor, así que el programa no necesita ffmpeg.
- **Sonido en Linux:** ALSA, o PipeWire con su puente `pipewire-alsa`
  (`libasound2` en Debian o Ubuntu, `alsa-lib` en Arch).
- **Carátulas en imagen real:** una terminal con gráficos Kitty, Sixel o iTerm2
  (Kitty, WezTerm, foot, iTerm2, entre otras). En cualquier otra se ven con
  medios bloques.
- **Llavero (opcional):** un servicio Secret Service, como GNOME Keyring, KWallet
  o KeePassXC con esa API activada. Sin llavero, la contraseña se pide al abrir
  o sale de `password_command`; no se guarda en ningún archivo.
- **D-Bus de sesión (opcional):** para el control por `playerctl` y las teclas
  multimedia.

## Compilar desde el código fuente

Requisitos: Rust 1.90 o superior, cabeceras de alsa-lib (`libasound2-dev` en
Debian o Ubuntu, `alsa-lib` en Arch), `pkg-config` y un compilador de C.

```sh
cargo build --release
```

El binario queda en `target/release/tuisonic`.

## Primer uso

```sh
tuisonic
```

La primera vez se abre una pantalla para escribir el servidor
(`https://…`), el usuario y la contraseña, que no se muestra. `Tab`,
`Shift+Tab` y las flechas cambian de campo, `Enter` conecta y `Esc` cancela la
conexión en curso o sale; también se puede pegar y usar el mouse. Si algo falla
(dirección inválida, sin red, contraseña rechazada), lo dice ahí mismo y se
puede reintentar. Al conectar sigue directo a la biblioteca.

La misma pantalla aparece con `tuisonic login`, para cambiar esos datos, y
al abrir el programa cuando falta la contraseña o el servidor la rechaza, con el
servidor y el usuario ya escritos. `tuisonic logout` borra la contraseña
guardada. La contraseña queda en el llavero del sistema; si no hay llavero vale
solo para esa vez y no se guarda en ningún archivo. Sin una terminal
interactiva (entrada o salida redirigida) los datos se piden por consola.

La configuración vive en `~/.config/tuisonic/config.toml`:

```toml
[server]
url = "https://musica.example.com"
username = "usuario"
password_command = ["pass", "show", "airsonic"]
```

La contraseña se busca en este orden: variable `TUISONIC_PASSWORD`,
`password_command`, llavero del sistema y, por último, la pantalla de inicio de
sesión. Las variables `TUISONIC_URL` y `TUISONIC_USER` reemplazan los valores del
archivo.

La tabla `[playback]`, opcional, cambia cómo se piden y a qué nivel suenan las
canciones:

```toml
[playback]
format = "opus"        # original (por defecto), opus, mp3 u ogg
max_bitrate = 192      # kbps; solo si se transcodifica
replaygain = "track"   # off (por defecto), track o album
scrobble = true        # false por defecto: suma reproducciones en tu servidor
```

Con un formato distinto del original, el servidor convierte cada canción al
enviarla. Si el servidor no permite empezar por la mitad (Airsonic, por
ejemplo), adelantar espera a que la descarga llegue a ese punto. ReplayGain
iguala el volumen entre canciones o álbumes sin saturar; también se cambia en el
panel de ajustes, y lo elegido ahí gana sobre este archivo.

Con el scrobbling activado (acá o en el panel de ajustes), el programa avisa al
servidor qué está sonando y, al escuchar la mitad de la canción o 4 minutos,
la cuenta como reproducida. Solo cuenta lo que de verdad sonó: adelantar no
suma, y las canciones de menos de 30 segundos no se envían. Lo que está sonando solo se
avisa a servidores OpenSubsonic: Airsonic y `rusonic` lo contarían como
reproducción. Airsonic además cuenta por su cuenta cada pedido de audio, aun con
el scrobbling apagado. Si el servidor lo rechaza, se avisa una vez y la música
sigue.

La cola se guarda en esta máquina, no en el servidor:
`~/.local/state/tuisonic/queue.json` (permisos 0600), con las canciones, el
tema actual, la posición y el orden de la mezcla, sin contraseñas ni direcciones
firmadas. Los favoritos y puntajes que guarda pueden quedar viejos si se
cambiaron desde otro cliente. Se escribe al cambiar la cola, cada 15 segundos mientras suena y al
salir. Al abrir aparece en pausa, sin pedir el audio hasta reproducir. Solo se
restaura con el mismo servidor y usuario.

En el mismo archivo, la tabla `[state]` guarda lo que la interfaz recuerda entre
sesiones (volumen, paneles, carpetas ocultas, etc.). El programa solo toca sus
propias claves, así que los comentarios se conservan. Si quedaba un
`preferences.toml` de una versión anterior, se copia ahí y se renombra a
`preferences.toml.bak`.

El tema de colores se elige en el panel de ajustes (`o`) o con
`theme = "nombre"` dentro de `[state]`. Vienen `mocha` (el de siempre), `latte`
(claro) y `high-contrast`. Para agregar otros, poné archivos `.toml` en
`~/.config/tuisonic/themes/`; se leen al arrancar, y uno con el nombre de un
tema incluido lo reemplaza:

```toml
name = "mi-tema"
bg = "#11111b"      # fondo
panel = "#313244"   # bordes y fila seleccionada
fg = "#cdd6f4"      # texto
dim = "#7f849c"     # texto secundario
error = "#f38ba8"   # errores
accent = "#89b4fa"  # acento cuando no hay carátula
```

La interfaz y los mensajes están en español e inglés. El idioma sale de
`--lang es|en`; si no, de `language = "en"` en `config.toml` (antes de
`[server]`); si no, de `LC_ALL`, `LC_MESSAGES` o `LANG`: español si empiezan
con `es`, inglés en cualquier otro caso.

## Teclas principales

| Tecla | Acción |
|---|---|
| `j` `k` / flechas | Moverse |
| `h` `l` / `Enter` | Volver / entrar o reproducir |
| `Tab` | Cambiar de panel |
| `1` a `6` | Artistas, álbumes, aleatorio, playlists, cola, favoritos |
| `Espacio` | Pausar o seguir |
| `n` `p` | Siguiente / anterior |
| `,` `.` | Retroceder / avanzar 10 s |
| `-` `+` | Bajar / subir volumen |
| `z` `r` | Mezcla / repetición |
| `a` `A` | Encolar al final / reproducir a continuación |
| `i` | Menú de la fila (o clic derecho) |
| `s` `*` | Marcar o quitar favorito: la fila / lo que suena |
| `R` | Puntuar la fila |
| `P` `Q` | Agregar a una lista: la fila / la cola entera |
| `N` `E` `D` | Lista nueva / renombrar / borrar |
| `X` `K` `J` | Dentro de una lista: quitar el tema / subirlo / bajarlo |
| `/` | Buscar |
| `B` | Navegar por etiquetas o por carpetas (la elección con `B` se recuerda); `Retroceso` sube de carpeta |
| `t` `e` `c` | Mostrar u ocultar biblioteca / escenario / carátula |
| `v` | Cambiar visualizador |
| `m` `M` | Galería de arte / otro arte al azar |
| `b` | Modo ambiente |
| `x` | Animaciones: completas, reducidas o apagadas |
| `F` `V` | Pantalla completa |
| `y` | Mostrar u ocultar la letra en la pantalla completa (o el botón «Letra») |
| `w` | Mostrar u ocultar en el escenario la línea que se canta |
| `o` | Ajustes (también con un clic en «⚙ ajustes»): `Enter`, `Espacio` o clic cambian la opción |
| `Ctrl+P` | Paleta de comandos |
| `?` `q` | Ayuda / salir |

`NO_MOTION=1` arranca con las animaciones apagadas. En modo «reducidas» no
aparecen los relámpagos. La ayuda (`?`) muestra la lista completa.

El escenario ocupa todo el lugar que la lista no necesita para mostrar enteros
los nombres. Con el protocolo gráfico de Kitty (Ghostty, Kitty) se ve como imagen,
píxel por píxel; en las demás terminales y dentro de tmux, con medios bloques.
`TUISONIC_BLOCKS=1` fuerza los medios bloques.

Las letras con tiempos (servidores OpenSubsonic con `songLyrics`) resaltan la
línea actual y se desplazan solas; un clic en una línea salta ahí. Las demás se
piden con `getLyrics` y se desplazan con `j` `k`, `RePág`, `AvPág` o la rueda.

Con el escenario a la vista, la línea que se canta aparece en un cuadro de
diálogo al pie, si la letra tiene tiempos. La letra se pide una vez por canción,
cuando empieza a sonar; con el cuadro apagado (`w`) solo se pide al abrirla. Si
no hay letra, o el escenario tiene menos de 15 filas, no aparece nada.

### Carpetas

Si el servidor tiene varias carpetas de música, la vista por carpetas no hace
falta recorrerlas: arriba hay un interruptor por carpeta (`[x]` visible, `[ ]`
oculta), que se cambia con `Enter` o con un clic, y debajo está el contenido de
todas las visibles junto, ordenado por nombre. Son los mismos interruptores que
los del panel de ajustes (`o`), y ocultar una carpeta vale para toda la
biblioteca. Con una sola carpeta se muestra directamente su contenido. Si el
servidor no distingue carpetas al listarlas, ocultar una deja la vista vacía.

### Menú contextual

El clic derecho sobre una fila (o `i` sobre la fila del cursor) abre lo que se
puede hacer con ella: reproducir, encolar, reproducir a continuación, abrir, ir
al artista o al álbum, favorito, puntuar y quitar de la cola, según el tipo. En
la pantalla completa y en el panel «Reproduciendo» actúa sobre lo que suena. Se
maneja con las flechas y `Enter`, con las teclas que muestra o con un clic;
`Esc` o un clic afuera lo cierran.

### Favoritos y puntajes

Se guardan en el servidor, solo cuando lo pedís. Las filas, lo que suena y el
modo ambiente muestran `♥` y `★1` a `★5`. El cambio se ve enseguida; si el
servidor lo rechaza, se deshace y se avisa. El puntaje se elige en el menú, con
`R` o en la paleta. Solo se puntúan canciones y carpetas: la API no permite
puntuar sin ambigüedad los álbumes y artistas navegados por etiquetas. La
sección `6` lista los favoritos, sin las carpetas ocultas. Con un servidor sin
favoritos se avisa una vez y queda el puntaje.

### Listas de reproducción

`P` (o «Agregar a una lista…» en el menú y la paleta) agrega la canción, el
álbum o la carpeta de la fila; `Q`, la cola entera. El selector incluye «Lista
nueva…», que pide el nombre. Borrar pregunta antes, nombrando la lista, y
empieza en «no». Las listas de otros usuarios no se pueden editar.

Para no perder canciones, antes de escribir se vuelve a leer la lista: si cambió
en el servidor no se toca y se recarga. Después se lee otra vez, y solo se
informa que salió bien si quedó como se pidió. Tampoco se editan las canciones
de una lista que tiene temas que el servidor no muestra, ni se envía un
reemplazo que no entre en un solo pedido. Se probó solo contra servidores
falsos.

### Paleta de comandos

`Ctrl+P` lista lo que se puede hacer en ese momento, con su atajo, además de
las secciones, los temas y las escenas. Al escribir se filtra, sin distinguir
mayúsculas ni tildes; `↑` `↓` o `Tab` eligen, `Enter` o un clic ejecutan, y
`Esc`, `Ctrl+P` o un clic afuera la cierran. Mientras se escribe en el buscador
no se abre.

### Cambiar los atajos

La tabla `[keys]` de `config.toml` asigna a cada acción una tecla o una lista.
Las teclas nuevas reemplazan a todas las de esa acción, una lista vacía la deja
sin atajo y lo que no se menciona queda como está. Se lee al arrancar.

```toml
[keys]
next = ["n", "Ctrl+n"]
previous = "F7"
full_screen = "Alt+Enter"
shuffle = []
```

Las acciones son `up`, `down`, `top`, `bottom`, `page_up`, `page_down`,
`back`, `enter`, `focus_next`, `focus_prev`, `go_artists`, `go_albums`,
`go_random`, `go_playlists`, `go_queue`, `go_favorites`, `context_menu`,
`favorite`, `favorite_playing`, `rate`, `play_pause`, `next`, `previous`,
`seek_back`, `seek_forward`, `volume_down`, `volume_up`, `shuffle`, `repeat`,
`append`, `play_next`, `remove`, `playlist_add`, `playlist_add_queue`,
`playlist_new`, `playlist_rename`, `playlist_delete`, `playlist_remove`,
`move_up`, `move_down`, `search`, `toggle_library`, `toggle_stage`,
`ambient`, `gallery`, `shuffle_art`, `visualiser`, `full_screen`, `motion`,
`toggle_cover`, `lyrics`, `toggle_words`, `toggle_browse`, `scan_library`, `settings`, `command_palette`,
`help` y `quit`.

Una tecla es un carácter (`x`, `X`, `?`) o `Space`, `Enter`, `Esc`, `Tab`,
`Backspace`, `Delete`, `Insert`, `Home`, `End`, `PageUp`, `PageDown`, `Up`,
`Down`, `Left`, `Right` o `F1` a `F12`, con `Ctrl+`, `Alt+` o `Shift+` delante
si hace falta. Con `Ctrl` no se distinguen mayúsculas. Algunas combinaciones
las resuelve la terminal o el escritorio y no llegan, o llegan como otra tecla
(`Ctrl+i` es `Tab`, `Ctrl+m` es `Enter`).

Una acción o tecla desconocida, o una tecla en dos acciones (también contra un
atajo original), impide arrancar y el mensaje dice cuáles. `Ctrl+C` siempre
sale y no se puede asignar a otra cosa. Las teclas del buscador, de la pantalla
de inicio de sesión y `Esc` para cerrar la ayuda y la paleta no cambian.

## Arte personal

Los personajes y escenas propios van en `~/.local/share/tuisonic/`
(`sprites/` y `scenes/`). Formato en [docs/SPRITES.md](docs/SPRITES.md).

```sh
tuisonic art list              # personajes y escenas, integrados y propios
tuisonic art check [CARPETA]   # valida los PNG y sus datos; sin carpeta, la tuya
tuisonic art preview NOMBRE    # dibuja el primer cuadro en la terminal
```

`art check` sale con código distinto de 0 si hay problemas. Ninguno de los tres
pide servidor, contraseña ni audio.

## Control por D-Bus

En Linux el programa se publica como `org.mpris.MediaPlayer2.tuisonic`:

```sh
playerctl --player=tuisonic play-pause
playerctl --player=tuisonic volume 0.05+
playerctl --player=tuisonic volume 0.05-
```

El volumen es el del programa, no el del sistema. Por D-Bus todavía no hay
carátula, mezcla ni repetición.

## Control por un agente (MCP)

`tuisonic mcp` es un servidor MCP por stdio para que un agente controle el
programa **mientras está abierto**: qué suena, pausa, siguiente y anterior,
búsqueda, reproducir un resultado, volumen, tema y escena. En Claude Code:

```sh
claude mcp add rusonic -- tuisonic mcp
```

En opencode, en `~/.config/opencode/opencode.json` o en el `opencode.json` de un
proyecto:

```json
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "rusonic": {
      "type": "local",
      "command": ["tuisonic", "mcp"],
      "enabled": true,
      "timeout": 50000
    }
  }
}
```

El `timeout` (en milisegundos) hace falta porque opencode espera 5 segundos si no
se indica otro, y una búsqueda en un servidor lento puede tardar más.

`search` muestra los resultados en pantalla y los devuelve como JSON: hasta 20
canciones (`id`, `title`, `artist`, `album`, `duration_seconds`), 10 álbumes
(`id`, `name`, `artist`) y 10 artistas (`id`, `name`). Los ids llevan el tipo
delante: `song:…`, `album:…`, `artist:…`.

`play_result` reproduce una canción o un álbum de la última búsqueda del agente,
aunque después se haya cambiado de sección. **Reemplaza la cola**: con una
canción quedan todas las canciones encontradas y empieza por la elegida, igual
que Enter en la búsqueda; con un álbum quedan sus canciones y empieza por la
primera. Mostrar u ocultar una carpeta de música olvida los resultados.

Cada acción contesta cuando se ve su efecto: el estado y el tema actual, o el
valor aplicado. Si en 8 segundos (35 al buscar o al reproducir un resultado) no
se pudo confirmar, lo dice y la marca como error; el pedido puede haberse
aplicado igual, o aplicarse más tarde.

Habla con la interfaz por un socket Unix privado (permisos 0600),
`$XDG_RUNTIME_DIR/tuisonic.sock`, o dentro de
`~/.local/state/tuisonic/` si no hay carpeta de ejecución. Si hay dos
instancias abiertas, responde la primera.

## Desarrollo

Cada clon activa una vez el hook que bloquea archivos de entorno y
credenciales:

```sh
git config core.hooksPath .githooks
```

Comprobaciones que corre la CI:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo deny check   # requiere cargo-deny
```

## Limitaciones conocidas

- macOS no se compiló nunca. Necesita la versión 14.2 o posterior y todavía no
  tiene controles multimedia.
- Navidrome no se probó todavía.
- El decodificador de Opus es un proyecto joven. Si falla, el plan B es usar
  libopus.
- Los cortes de red y el cambio de salida de audio se probaron con simulaciones,
  no con una red mala ni con auriculares reales.
- Los comandos `doctor`, `servers` y `completions` todavía no existen.

## Créditos

tuisonic se apoya en el trabajo de otras personas. Entre las bibliotecas
que usa están:

| Biblioteca | Para qué | Licencia |
|---|---|---|
| [ratatui](https://github.com/ratatui/ratatui) | Interfaz en la terminal | MIT |
| [ratatui-image](https://github.com/ratatui/ratatui-image) | Tapas de los álbumes | MIT |
| [symphonia](https://github.com/pdeljanov/Symphonia) | Decodificar el audio | MPL-2.0 |
| [cpal](https://github.com/RustAudio/cpal) | Salida de audio | Apache-2.0 |
| [rubato](https://github.com/HEnquist/rubato) | Cambiar la frecuencia de muestreo | MIT o Apache-2.0 |
| [zbus](https://github.com/z-galaxy/zbus) | D-Bus | MIT |

La lista completa está en `Cargo.lock`. El arte incluido indica su autor y su
licencia en el `sprite.toml` o `scene.toml` de cada dibujo.

Las licencias de las dependencias van en `THIRD_PARTY_LICENSES`. Para generarlo
o regenerarlo, con `cargo-about` instalado:
`cargo about generate --fail -o THIRD_PARTY_LICENSES about.hbs`.

Gracias a quienes mantienen estas bibliotecas y a toda la comunidad del
software libre: sin ese trabajo compartido, este programa no existiría. También
gracias a los proyectos Subsonic, Airsonic, rusonic y OpenSubsonic, cuya API
hace posible hablar con el servidor, y a quienes prueban el programa y reportan
lo que falla.

## Licencia

Copyright (C) 2026 NoItemName

Software libre bajo la GNU General Public License, versión 3 o, a elección de
quien lo use, cualquier versión posterior (GPL-3.0-or-later). Se distribuye sin
ninguna garantía. Ver [LICENSE](LICENSE).
