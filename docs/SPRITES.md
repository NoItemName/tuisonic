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
| `sleep` | Pausa | `idle` con «zzz» |
| `offline` | Sin conexión, desenchufado | `idle` en gris |
| `search` | Buscando o cargando | `idle` |
| `happy` | Planeado: al puntuar con 5 o marcar favorito | `dance` |

## Reglas del dibujo

- **Tamaño del cuadro:** 32×32 recomendado, 16×16 para algo chico. Máximo 64×64.
  El alto tiene que ser par, porque cada celda de la terminal muestra dos píxeles.
- **Animación:** los cuadros van uno al lado del otro en el mismo PNG. Cuatro
  cuadros de 32×32 son una imagen de 128×32. Hasta 32 cuadros por estado.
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

- **Tamaño:** 160×90 recomendado, máximo 320×180, siempre con alto par. En la
  terminal, 160×90 ocupa 160 columnas por 45 filas.
- **Recorte:** si la terminal es más chica se recorta desde los costados y desde
  arriba. Lo importante va abajo y al centro.
- **Capas:** todas del mismo tamaño de cuadro que el fondo, con transparencia. Si
  una tiene varios cuadros, usa los `fps` del fondo.
- **Datos:** `scene.toml` también acepta `author` y `license`.
- **Estrellas:** solo aparecen sobre los colores del cielo: los que haya en la
  fila de arriba o en la mitad superior de las columnas de los bordes.
- **Orden:** fondo, luces, estrellas y niebla, personaje, lluvia, nieve y demás
  efectos, primer plano.
- **Relámpagos:** son suaves y espaciados. La tecla `x` los apaga (modo
  «reducidas») y `NO_MOTION=1` también.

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
