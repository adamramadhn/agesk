# agesk

Aplikasi desktop macOS dalam Rust (dengan [Native Shell](https://nsh.dev)) untuk mengelola agent AI: persona, skill, file konteks, dan channel binding untuk Claude Code dan Pi.

Status: tahap perencanaan. Belum ada kode.

- [`PROMPT.md`](PROMPT.md): brief kerja untuk coding agent (arsitektur, model domain, milestone MVP).
- [`docs/ANALYSIS.md`](docs/ANALYSIS.md): analisis dan verifikasi asumsi yang mendasari brief.

Aturan repo: jangan pernah commit secret, token, alamat IP, hostname internal, atau isi folder agent asli. Secret hanya boleh muncul sebagai referensi (`env:NAMA`).

## Lisensi

[MIT](LICENSE).
