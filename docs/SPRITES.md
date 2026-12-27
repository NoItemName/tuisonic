# Guía de sprites

Cómo dibujar personajes para la biblioteca de airsonic-cli. El programa todavía
no existe; este es el formato que va a leer.

## Lo mínimo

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
| `happy` | Al puntuar con 5 o marcar favorito | `dance` |

## Reglas del dibujo

- **Tamaño del cuadro:** 32×32 recomendado, 16×16 para algo chico. Máximo 64×64.
  El alto tiene que ser par, porque cada celda de la terminal muestra dos píxeles.
- **Animación:** los cuadros van uno al lado del otro en el mismo PNG. Cuatro
  cuadros de 32×32 son una imagen de 128×32. Hasta 32 cuadros por estado.
- **Mismo tamaño** de cuadro en todos los estados del personaje.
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

## Dónde se guardan

| Biblioteca | Carpeta |
|---|---|
| Incluida en el programa | `assets/sprites/` de este repo |
| Personal | `~/.local/share/airsonic-cli/sprites/` |

Si hay dos con el mismo nombre de carpeta, gana la personal. Los archivos
editables del programa de dibujo (por ejemplo `.aseprite`) pueden ir en
`assets/sprites-src/`.

## Probarlos

```
airsonic-cli sprites check <carpeta>      explica qué está mal y en qué archivo
airsonic-cli sprites preview <carpeta>    lo muestra y se actualiza al guardar
```
