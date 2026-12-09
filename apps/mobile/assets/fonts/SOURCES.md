# Bundled fonts (ADR-030)

Static TTFs only, bundled as assets (no runtime fetching). Both families are licensed
under the SIL Open Font License 1.1; the licences ship next to the files and are
registered with `LicenseRegistry` in `lib/main.dart`.

| File | Source | Version | SHA-256 |
|---|---|---|---|
| `Inter-Regular.ttf` | `extras/ttf/Inter-Regular.ttf` from https://github.com/rsms/inter/releases/download/v4.1/Inter-4.1.zip | Inter 4.1 (name table: Version 4.001) | `40d692fce188e4471e2b3cba937be967878f631ad3ebbbdcd587687c7ebe0c82` |
| `Inter-Medium.ttf` | `extras/ttf/Inter-Medium.ttf` from the same zip | Inter 4.1 | `97ad806f526e41546d46365bb3a393145f75b7b1568913db74549ad8b8dba872` |
| `Inter-SemiBold.ttf` | `extras/ttf/Inter-SemiBold.ttf` from the same zip | Inter 4.1 | `78a843fade9d4612a5567302fb595b56976eb5fcebf4fea5a5912d638bafcde3` |
| `Sora-SemiBold.ttf` | static instance `wght=600` of https://raw.githubusercontent.com/google/fonts/main/ofl/sora/Sora%5Bwght%5D.ttf | Sora 2.000 (google/fonts commit `a926665019d3f7f25c8b1212cecbfa871e70de82`) | `6b94c070ce382a7749fca166b82b80a6f26a56f34e1003fa49a0835a763ab566` |
| `Sora-Bold.ttf` | static instance `wght=700` of the same variable font | Sora 2.000 | `060f1fb4afa4804d26ca9c54dd4dfbe2b786bf467aefb2d860ccf3bde63b3726` |
| `OFL-Inter.txt` | `LICENSE.txt` from the Inter 4.1 zip | — | — |
| `OFL-Sora.txt` | https://raw.githubusercontent.com/google/fonts/main/ofl/sora/OFL.txt | — | — |

Downloaded inputs:

- `Inter-4.1.zip`: SHA-256 `9883fdd4a49d4fb66bd8177ba6625ef9a64aa45899767dde3d36aa425756b11e`.
- `Sora[wght].ttf`: SHA-256 `84ff7096ae3ec6c8be47d906d1a0ba4de7f2ce78c615275c77301964a316e16c`.

Sora is published only as a variable font, so the static instances were made with
fontTools 4.60.1 in a temporary virtualenv:

```sh
python -m fontTools.varLib.instancer 'Sora[wght].ttf' wght=600 --update-name-table --static -o Sora-SemiBold.ttf
python -m fontTools.varLib.instancer 'Sora[wght].ttf' wght=700 --update-name-table --static -o Sora-Bold.ttf
```

Downloaded on 2026-12-10.
