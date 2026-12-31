# Guía de pixel art

Cómo dibujar para la biblioteca de arte de tuisonic (crate `tuisonic-art`). Este es el formato que lee el
programa al arrancar. Hay dos tipos de arte:

- **Personajes:** figuras chicas que reaccionan a la música.
- **Escenas:** fondos con ambiente, como una casa bajo la lluvia o un castillo de
  noche. Ver [Escenas](#escenas).

## Personajes: lo mínimo

Un solo PNG alcanza: `sprites/gato.png` ya es un personaje. El programa lo
anima solo: salta con el ritmo, muestra «zzz» en pausa y se pone gris sin
conexión.

## Personaje completo

Una carpeta por personaje y un PNG por estado:

```
sprites/
└── gato/
    ├── idle.png        obligatorio
    ├── dance.png
    ├── sing.png
    ├── sleep.png
    ├── offline.png
    ├── search.png
    ├── happy.png
    └── sprite.toml     opcional
```

| Estado | Cuándo aparece | Si falta |
|---|---|---|
| `idle` | Suena música sin ritmo claro, o no hay nada en la cola | Obligatorio |
| `dance` | Suena música; avanza con los golpes | `idle` saltando |
| `sing` | Suena música y en ese momento se canta; avanza con los golpes | `dance` |
| `sleep` | Pausa | `idle` con «zzz» |
| `offline` | Sin conexión, desenchufado | `idle` en gris |
| `search` | Buscando o cargando | `idle` |
| `happy` | Planeado: al puntuar con 5 o marcar favorito | `dance` |

`sing` se usa mientras suena una línea de la letra, si la canción tiene letra con
tiempos y el programa la cargó (con la letra en el escenario, tecla `w`, o
abierta). Las pausas cortas entre líneas no lo cortan;
en un solo o en una parte sin voz vuelve `dance`.

## Reglas del dibujo

- **Tamaño del cuadro:** de 32×32 a 48×48 para una figura que comparte la escena;
  de 128×128 a 200×200 para un retrato o un personaje con mucho detalle, que
  ocupa casi todo el escenario. Máximo 256×256. El alto tiene que ser par, porque
  sin gráficos cada celda de la terminal muestra dos píxeles.
- **Animación:** los cuadros van uno al lado del otro en el mismo PNG. Cuatro
  cuadros de 32×32 son una imagen de 128×32. Hasta 32 cuadros por estado, de
  cualquier tamaño permitido. Cada tira ocupa en memoria 4 bytes por píxel, con
  un máximo de 8 MB: 8 cuadros de 200×200 son 1,3 MB.
- **Mismo tamaño** de cuadro en todos los estados del personaje.
- **Ancho de cuadro:** sin `frame_width`, si el ancho del PNG es múltiplo del alto
  son cuadros cuadrados; si no, es un solo cuadro.
- **Marcas:** las «zzz» en pausa y la lupa al buscar las agrega el programa; no
  las dibujes.
- **Fondo transparente.** Cada píxel es opaco o transparente, sin medias tintas.
- **Escala 1:1.** Se exporta sin agrandar y sin suavizado.
- **Colores:** hasta 16 por personaje se ven bien en todas las terminales. No es
  un límite estricto.
- **Contraste:** conviene un contorno que se distinga sobre fondo claro y oscuro.

## sprite.toml

Todo es opcional:

```toml
name = "Gato"
author = "Tu nombre o alias"
license = "GPL-3.0-or-later"
tags = ["animales"]
frame_width = 32       # por defecto, igual al alto de la imagen

[dance]
beats = 2              # la animación completa dura 2 golpes

[idle]
fps = 4                # los estados sin ritmo usan cuadros por segundo
```

## Coreografías

Un personaje puede tener movimientos propios y un orden para bailarlos. Es
opcional: sin coreografía baila con `dance`, como siempre. Cada movimiento es una
tira más, con las mismas reglas que las otras, y se llama `move-NOMBRE.png`:

```
sprites/gato/
├── idle.png
├── move-paso.png
├── move-giro.png
└── sprite.toml
```

```toml
[moves.paso]
beats = 2              # la tira completa dura 2 golpes; sin esto, 1

[moves.giro]
beats = 4

[choreo]
steps = ["paso x4", "giro", "paso x2", "giro"]
```

- **Pasos:** cada uno es el nombre de un movimiento, solo o con las veces que se
  repite (`x1` a `x64`). Al terminar el último vuelve al primero. Ese ejemplo
  dura 20 golpes.
- **Límites:** 16 movimientos de 1 a 64 golpes y 256 pasos. Todas las tiras de
  movimientos juntas ocupan como mucho 16 MB en memoria. Los nombres llevan
  letras minúsculas sin acento, números, `-` y `_`.
- **Cuándo se ve:** mientras suena música, en lugar de `dance` y también de
  `sing`: con letra en el escenario, el personaje sigue la coreografía y el
  cuadro muestra las palabras. Un movimiento puede tener la boca abierta. Los
  otros estados no cambian.
- **Errores:** si algo está mal, el personaje se carga sin la coreografía y baila
  con `dance`. El aviso, también en `art check`, dice qué corregir.

El baile sigue la posición en la canción: la pausa lo detiene en el paso y al
saltar a otra parte va al paso que le toca. El tempo se calcula escuchando la
canción, con estos límites:

- Los primeros segundos, hasta reconocer el tempo, van a 120 golpes por minuto.
  Después se acomoda de a poco, sin saltos. Con las animaciones reducidas va
  siempre a ese ritmo si no había reconocido otro.
- Al volver a una parte ya escuchada después de eso, el paso es el mismo. En una
  parte todavía no escuchada se estima con el último tempo.
- Lo aprendido dura mientras suena esa entrada de la cola. Otra vez que se
  escuche, la misma parte puede caer en otro paso.
- El tempo se busca entre 75 y 150 golpes por minuto: una canción más lenta se
  baila al doble y una más rápida, a la mitad. Con ritmos muy sincopados o sin
  batería puede quedar a contratiempo o en otro tempo, siempre parejo.

## Escenas

También alcanza un solo PNG: `scenes/castillo.png`. La lluvia, la nieve o las
estrellas no hace falta dibujarlas: las genera el programa y se piden en
`scene.toml`.

```
scenes/
└── castillo/
    ├── background.png      obligatorio: cielo, montañas, castillo
    ├── lights.png          opcional: ventanas y antorchas encendidas
    ├── foreground.png      opcional: lo que tapa al personaje y a la lluvia
    └── scene.toml          opcional
```

```toml
name = "Castillo de noche"
tags = ["noche", "fantasia"]
effects = ["stars", "rain"]
sky = "#0b1026"        # color que completa el cielo si sobra pantalla
ground = 78            # fila donde se apoya el personaje; sin esto, no aparece

[lights]
react = "beat"         # beat | bass | flicker | steady

[background]
frame_width = 160      # solo si está animado
fps = 4
```

| Efecto | Qué hace | Cómo sigue a la música |
|---|---|---|
| `rain` | Lluvia con salpicaduras | Más intensa con el volumen |
| `storm` | Lluvia y relámpagos | Relámpago en los golpes fuertes |
| `snow` | Nieve suave | El viento cambia con los graves |
| `stars` | Estrellas que titilan | Brillan con los agudos |
| `fireflies` | Luciérnagas | Se encienden con el ritmo |
| `fog` | Niebla que se desplaza | No reacciona |
| `embers` | Brasas que suben | Más brasas con los graves |

- **Tamaño:** 160×90 recomendado, máximo 640×360, siempre con alto par. Un fondo
  animado puede tener hasta 32 cuadros y dos millones de píxeles en total: 9
  cuadros de 640×360.
- **Recorte:** si la forma del escenario no es la del dibujo, se recorta desde los
  costados y desde arriba. Lo importante va abajo y al centro.
- **Capas:** todas del mismo tamaño de cuadro que el fondo, con transparencia. Si
  una tiene varios cuadros, usa los `fps` del fondo.
- **Datos:** `scene.toml` también acepta `author` y `license`.
- **Estrellas:** solo aparecen sobre los colores del cielo: los que haya en la
  fila de arriba o en la mitad superior de las columnas de los bordes.
- **Orden:** fondo, luces, estrellas y niebla, personaje, lluvia, nieve y demás
  efectos, primer plano.
- **Relámpagos:** son suaves y espaciados. La tecla `x` los apaga (modo
  «reducidas») y `NO_MOTION=1` también.

## Cómo se ve en la terminal

En una terminal con el protocolo gráfico de Kitty (Ghostty, Kitty) el escenario
se muestra como una imagen: cada píxel del dibujo es un cuadrado nítido, y todos
son iguales. El tamaño lo decide la escena, con un múltiplo entero. Si el
personaje tiene tanto detalle que así no entra, los píxeles son más chicos, para
que se vea entero, y los de la escena pasan a ser bloques de varios de esos. Un
dibujo solo se reduce cuando no entra ni con un píxel de pantalla por píxel.

En las demás terminales, y dentro de tmux, el escenario usa medios bloques, dos
píxeles por celda, y un dibujo con mucho detalle pierde parte.
`TUISONIC_BLOCKS=1` fuerza ese modo.

## Dónde se guardan

| Biblioteca | Personajes | Escenas |
|---|---|---|
| Incluida, en este repo | `assets/sprites/` | `assets/scenes/` |
| Personal, en `~/.local/share/tuisonic/` | `sprites/` | `scenes/` |

Si hay dos del mismo tipo con el mismo nombre, gana la personal. Los archivos
editables del programa de dibujo (por ejemplo `.aseprite`) pueden ir en
`assets/art-src/`.

## Probarlos

El programa lee la carpeta personal al arrancar. Un archivo que no es válido se
omite y el programa muestra por qué, sin cerrarse.

Para revisar los dibujos sin abrir el programa, el comando `art`:

```sh
tuisonic art list              # personajes y escenas, integrados y propios
tuisonic art check [CARPETA]   # valida los PNG y sus datos; sin carpeta, la tuya
tuisonic art preview NOMBRE    # dibuja el primer cuadro en la terminal
```

`art check` valida lo que el programa necesita para cargar los dibujos: PNG
válidos, tamaños, cuadros, `sprite.toml` y `scene.toml`. No mide las
recomendaciones de colores o contraste. Muestra una línea por archivo con
problemas y sale con código distinto de 0 si hay alguno. Ejemplo, con un PNG
roto:

```
$ tuisonic art check ~/dibujos
aviso: /home/ana/dibujos/sprites/roto/idle.png: no es un PNG válido
Error: 1 archivo(s) con problemas
```

`art preview` dibuja con colores, en 80×24. Si un personaje y una escena se
llaman igual, muestra el personaje.

Para ver los dibujos como imágenes, el ejemplo `render` escribe PNG de vista
previa:

```sh
cargo run --release -p tuisonic-art --example render -- sheets <carpeta>
```

Sirve para personajes y para escenas.
