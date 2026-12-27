# airsonic-cli

Cliente de música para la terminal, en Rust, para `airsonic-rs` y servidores
compatibles con la API Subsonic.

## Estado

En desarrollo temprano: todavía no hay nada utilizable. El binario solo
responde a `--version` y avisa que la interfaz no está implementada. El diseño
está en el [plan](docs/PLAN.md) y el de los sprites en
[docs/SPRITES.md](docs/SPRITES.md).

## Compilar desde el código fuente

Requisitos: Rust 1.88 o superior.

```sh
cargo build --release
```

El binario queda en `target/release/airsonic-cli`. Cuando llegue el audio, en
Linux hará falta tener instaladas las cabeceras de alsa-lib (`libasound2-dev`
en Debian o Ubuntu, `alsa-lib` en Arch).

## Desarrollo

Cada clon activa una vez el hook que bloquea archivos de entorno y credenciales:

```sh
git config core.hooksPath .githooks
```

Comprobaciones, las mismas que corre la CI:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo deny check   # requiere cargo-deny
```

## Licencia

Copyright (C) 2026 NoItemName

Software libre bajo la GNU General Public License, versión 3 o, a elección de
quien lo use, cualquier versión posterior (GPL-3.0-or-later). Se distribuye sin
ninguna garantía. Ver [LICENSE](LICENSE).
