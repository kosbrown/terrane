# Bundled fonts (K1)

| File | Family, weight | Version | Licence | Source |
|---|---|---|---|---|
| `Inter-Regular.otf` | Inter 400 | 4.0 (Debian `fonts-inter`) | SIL OFL 1.1, `LICENSE-Inter.txt` | https://github.com/rsms/inter |
| `Inter-Medium.otf` | Inter 500 | 4.0 | SIL OFL 1.1 | same |
| `Inter-SemiBold.otf` | Inter 600 | 4.0 | SIL OFL 1.1 | same |
| `JetBrainsMono-Regular.ttf` | JetBrains Mono 400 | 2.304 | SIL OFL 1.1, `LICENSE-JetBrainsMono.txt` (the licence is also embedded in the font's name table) | https://github.com/JetBrains/JetBrainsMono |

The OFL allows bundling and embedding the fonts in software; the font files are unmodified and are
not sold by themselves. The reserved font names are not used for any derived font.
Inter is the interface font (sentence case, 11/12/13/15 px); JetBrains Mono is for numeric values and key caps only (plan section 4).
The files are compiled into `terrane-ui-kit` (`fonts.rs`, `include_bytes!`).
