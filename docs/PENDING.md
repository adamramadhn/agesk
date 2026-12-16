# Pending

## Gerbang M0

- [x] `docs/NSH_NOTES.md` disetujui (trait `AgeskService` sync + `blocking`).
- [x] `docs/ADAPTERS.md` disetujui.

## Ditunda dari MVP

- Import saran binding dari config pi-gateway: lokasi `.pi-gateway/config.yaml` belum diketahui.
- File watcher untuk perubahan persona dari luar app (sementara: deteksi konflik `rev` saat save + `Cmd+R`).
- Tab subagent Claude Code (`.claude/agents/`) dan prompt template Pi: MVP hanya menampilkannya read-only.

## Perlu dicek di milestone berikutnya

- Path `data_dir()` final untuk app id `dev.agesk.app` di macOS (baca di runtime, catat di NSH_NOTES).
- Props detail `h_resizable`, `list`, tree, `editor`, `set_application_menu` (dibaca dari source saat M4).
- `cargo test` dengan `nsh_testing::Headless` + `EngineConfig::data_dir` (M5).
- Ukuran `target/` setelah setiap milestone.

## Catatan M0

- Rust 1.100.1 dan nsh 0.10.0 terpasang.
- Template `nsh init --template rust` diubah menjadi Cargo workspace (`crates/agesk-app`); `nsh check` lulus dalam sekitar 60 detik.
- `App.test.tsx` dan `tsconfig.json` dari template tidak dipakai (agesk Rust-only).
- `nsh run --target macos` pertama: build crate 4m10s + runner macOS debug 3m30s. Window tampil (1080×750, terverifikasi lewat CoreGraphics; screenshot tidak bisa diambil karena terminal tidak punya izin Screen Recording).
- `target/` sekitar 5 GB setelah M0.
- Ukuran window: `nsh run` tidak memakai `main.rs`, jadi `AppOptions.size` tidak berlaku. Ukuran awal diatur lewat atribut `app_window()` di M4.

## Catatan M1

- `agesk-protocol` selesai: id, secret ref, channel binding, conversation key, pesan gateway, DTO, dan error service. Dependensi: `serde`, `serde_json` (dev: `toml`).
- 28 test round-trip/golden/validasi lulus. Clippy `-D warnings` bersih.
- `scripts/check-deps.sh` memeriksa bahwa `agesk-protocol`/`-core`/`-service` tidak bergantung ke `nsh-*`/`tokio`.
- Belum ada CI (GitHub Actions). Jalankan `cargo test -p agesk-protocol` dan `scripts/check-deps.sh` secara lokal. CI ditambahkan setelah `agesk-core` ada.
- Keputusan desain yang perlu diketahui: di WebSocket, `InboundMessage` dibedakan dari `Command` karena tidak punya field `type`. Kalau ini terasa rapuh, saat gateway dibangun bisa dibungkus dengan `{ "type": "message", ... }` (bump ke v2 sebelum ada client).
