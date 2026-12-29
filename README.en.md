# goodnotion

[Español](README.md)

Open-source local Rust CLI to move GoodNotes notebooks (exported as PDF) into Notion without paid AI.

## Current status

Only phase **F0** (local OCR quality benchmark on handwritten pages) is implemented. The `init`, `run`, `status`, `schedule`, and `doctor` subcommands are stubs that are not implemented yet.

## Privacy

- Recognized note text is written only to the output `.txt` files.
- Note text is never written to stdout, stderr, logs, error messages, or reports (`report.md`, `report.json`).
- No telemetry. The only network call is to local loopback Ollama (`127.0.0.1:11434`), with no proxy and no redirects.
- `goodnotion f0 run` refuses an `--output` directory inside a Git working tree so notes cannot be committed by accident.
- Pages used for F0 evaluation must not contain personal data.

## Running F0

1. Render PDFs and run OCR engines (default: `vision`, `ollama:qwen3-vl:8b-instruct`, `ollama:deepseek-ocr`):

```bash
cargo run -- f0 run --input ~/goodnotion-f0/paginas --output ~/goodnotion-f0/salida
```

2. Score against manual reference transcriptions (`page-NN.txt`):

```bash
cargo run -- f0 score --output ~/goodnotion-f0/salida --reference ~/goodnotion-f0/referencias
```

For the full Spanish guide, see [docs/f0.md](docs/f0.md).

## License

Dual-licensed under `MIT OR Apache-2.0` ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
