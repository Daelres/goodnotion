# goodnotion

[English](README.en.md)

CLI local y de código abierto en Rust para pasar cuadernos de GoodNotes (exportados como PDF) a Notion sin depender de IA de pago.

## Estado actual

Solo está implementada la fase **F0** (benchmark local de calidad OCR sobre páginas manuscritas). Los subcomandos `init`, `run`, `status`, `schedule` y `doctor` existen únicamente como stubs y aún no están implementados.

## Privacidad

- El texto reconocido de tus notas se guarda exclusivamente en los archivos `.txt` de salida.
- Nunca se imprime texto de las notas por stdout, stderr, logs, errores ni reportes (`report.md`, `report.json`).
- Sin telemetría. La única llamada de red permitida es hacia Ollama local en loopback (`127.0.0.1:11434`), sin proxy ni redirecciones.
- `goodnotion f0 run` rechaza directorios `--output` que estén dentro de un árbol de trabajo de Git para evitar commits accidentales.
- Las páginas usadas en la evaluación F0 no deben contener datos personales.

## Cómo ejecutar F0

Consulta la guía paso a paso en [docs/f0.md](docs/f0.md).

Resumen rápido:

```bash
cargo run -- f0 run --input ~/goodnotion-f0/paginas --output ~/goodnotion-f0/salida
cargo run -- f0 score --output ~/goodnotion-f0/salida --reference ~/goodnotion-f0/referencias
```

## Licencia

Licenciado bajo `MIT OR Apache-2.0` ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
