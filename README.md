# gust

Sistema de control de versiones escrito en Rust, con una interfaz en la terminal que explica
cada operación antes de hacerla. Toma ideas de Git, pero busca ser más simple: no hay
*staging* y el historial es una sola línea de tiempo.

> **Aviso: por ahora usarlo solo en una carpeta de prueba.** Retroceder y descartar reescriben y
> borran archivos, y **los cambios sin guardar se pierden**.

## Cómo ejecutarlo

Requiere Rust estable con soporte para la edición 2024 (probado con 1.97.1).

Desde la raíz del proyecto:

```bash
mkdir -p /tmp/gust-demo
echo "hola" > /tmp/gust-demo/saludo.txt
cargo run -- /tmp/gust-demo
```

El argumento es la carpeta a versionar y es obligatorio. Edita sus archivos desde otra
terminal o tu editor: la interfaz detecta los cambios sola.

La primera vez se crea la carpeta `.gust/` dentro de la carpeta versionada. Ahí queda el
historial, que se conserva al cerrar el programa; borrarla lo elimina.

### Recorrido de ejemplo

1. Pulsa `g`, escribe un título y pulsa `Enter` para guardar el primer punto.
2. Modifica `saludo.txt`, revisa las diferencias y guarda un segundo punto.
3. Pulsa `[` para retroceder y `]` para avanzar, confirmando con `Enter`.
4. Haz un cambio sin guardar y descártalo con `d` y luego `y`.

## Teclas

| Tecla | Acción |
|---|---|
| `←` `→` o `Tab` | Cambiar entre *Cambios* e *Historial* |
| `↑` `↓` | Elegir un archivo o un punto |
| `PgUp` `PgDn` | Desplazar el panel derecho |
| `g` | Guardar un punto |
| `Enter` | En *Cambios*: guardar. En *Historial*: ir al punto elegido |
| `[` `]` | Retroceder o avanzar un punto |
| `v` | Alternar entre resumen y detalle del punto |
| `d` | Descartar los cambios sin guardar |
| `r` | Recargar |
| `?` | Ayuda |
| `q` | Salir |

## Estado actual

### Funciona

- Objetos *blob*, *tree* y *commit*, identificados con SHA-1.
- Creación de *commits* y recorrido del historial.
- Lectura y escritura de archivos reales (`FsWorkDir`).
- Historial en disco: objetos (`FsStore`) y referencias (`FsRefs`) dentro de `.gust/`.
- Interfaz en la terminal: cambios y diferencias, guardar, historial con detalle, retroceder,
  avanzar y descartar, con explicación y vista previa de cada acción.



### Pendiente

- Leer un `.gitignore`. Por ahora solo se ignoran `.gust` y `.git`, y `target` en la raíz.
- Ramas, y combinarlas con *merge* o *rebase*.
- Integrar el módulo de *diff* de la rama `feat/diff/Gerlad64`.
- Opcional: repositorios remotos y datos del usuario.

### Limitaciones conocidas

- Reescribir un archivo (al retroceder, avanzar o descartar) le quita sus permisos
  especiales, como el de ejecución.
- Los *symlinks* no se versionan.
- Las carpetas vacías no forman parte de un punto.
- Los objetos se guardan sin comprimir.
- Si el programa se corta mientras actualiza una referencia, puede quedar un archivo `.lock` en `.gust/refs/` que hay que borrar a mano.

## Estructura del código

| Ruta | Contenido |
|---|---|
| `src/hash.rs` | *Traits* base: *hash* y serialización |
| `src/objects/` | `Blob`, `Tree`, `Commit` y `Meta` |
| `src/store.rs` | *Trait* del almacén de objetos |
| `src/refs.rs` | *Trait* de `HEAD` y referencias |
| `src/workdir.rs` | *Traits* del directorio de trabajo |
| `src/commit.rs`, `src/log.rs` | Creación de *commits* y recorrido del historial |
| `src/backends/` | Implementaciones concretas: `mem`, `fs` y `hash` |
| `src/gui.rs` | Interfaz en la terminal |
| `src/demo.rs` | Flujo de ejemplo sin interfaz (hoy no se usa) |

## Desarrollo

```bash
cargo check
cargo clippy --all-targets
cargo fmt --check
```

