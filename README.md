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

### Implementado

- Objetos *blob*, *tree* y *commit*, identificados con SHA-1 y almacenados en un formato propio
  dentro de `.gust/` (no compatible con el formato interno de Git).
- *Snapshots* completos del directorio: no hay zona de preparación; al guardar se registran todos
  los cambios detectados.
- Creación de *commits* con mensaje, fecha y padre actual, más recorrido del historial.
- Persistencia en disco de objetos y referencias (`FsStore` y `FsRefs`), con verificación de
  integridad de los objetos y actualizaciones condicionales de referencias.
- Interfaz en la terminal para revisar cambios, guardar puntos, consultar el historial y sus
  diferencias, retroceder, avanzar y descartar cambios. Las operaciones que reescriben archivos
  muestran una vista previa y advierten si hay cambios sin guardar.
- *Backends* en memoria y una abstracción de directorio de trabajo, además de operaciones
  reutilizables para crear commits, aplanar árboles y recorrer el historial.
- Una API genérica de diferencias entre índices, árboles, commits y directorio de trabajo, y un
  algoritmo de diff por líneas basado en `similar`.

La aplicación tiene una sola línea de historial en su interfaz. El modelo de objetos permite
representar commits con varios padres, pero la operación de creación actual solo registra el
padre actual y la interfaz no ofrece gestión de ramas ni *merge*.

### Aún no integrado o pendiente

- La interfaz todavía calcula sus cambios por separado: no usa la API genérica de `src/repo/diff/`.
- Leer un `.gitignore`. Por ahora se excluyen `.gust` y `.git` en cualquier nivel, y `target`
  solo en la raíz.
- Gestión de ramas desde la interfaz, *merge* y *rebase*.
- Repositorios remotos y configuración de datos del usuario.

### Limitaciones conocidas

- Reescribir un archivo (al retroceder, avanzar o descartar) le quita sus permisos
  especiales, como el de ejecución.
- Los *symlinks* no se versionan.
- Las carpetas vacías no forman parte de un punto.
- Los objetos se guardan sin comprimir.
- Se usa SHA-1; no debe considerarse resistente a colisiones.
- La restauración se hace archivo por archivo, no como una transacción completa. Un error a mitad
  de la operación podría dejar la carpeta parcialmente restaurada.
- Si el programa se corta mientras actualiza una referencia, puede quedar un archivo `.lock` en `.gust/refs/` que hay que borrar a mano.

## Estructura del código

| Ruta | Contenido |
|---|---|
| `src/main.rs` | Inicialización del repositorio y arranque de la interfaz |
| `src/hash.rs` | *Traits* base: estrategia de *hash*, serialización e identificadores |
| `src/objects/` | `Blob`, `Tree`, `Commit` y `Meta` |
| `src/store.rs` | *Trait* del almacén de objetos, con lectura verificada |
| `src/refs.rs` | *Trait* de `HEAD` y referencias |
| `src/workdir.rs` | *Traits* del directorio de trabajo; escaneo y *snapshot* |
| `src/index.rs` | Índice plano y conversión de árboles a índice |
| `src/repo/commit.rs` | Construcción de árboles y creación de *commits* |
| `src/repo/log.rs` | Recorrido del historial por el primer padre |
| `src/repo/diff/` | Diferencias entre índices, árboles, *commits* y directorio de trabajo |
| `src/backends/` | Implementaciones concretas: `fs`, `mem`, SHA-1 y diff por líneas |
| `src/gui.rs` | Interfaz en la terminal |
| `src/demo.rs` | Flujo de ejemplo sin interfaz (no forma parte del flujo principal actual) |

## Desarrollo

```bash
cargo check
cargo clippy --all-targets
cargo fmt --check
```

