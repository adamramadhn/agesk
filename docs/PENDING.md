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

## Catatan M2

- `agesk-core` selesai: `roots` (batas tulis), `fsops` (atomic write aman-symlink, cek `rev`, backup di `data_dir/history`, trash agesk di `data_dir/trash`), `secret_policy`, `redact` (JSON/TOML/YAML/Markdown), `skill` + `lockfile`, `manifest` (`toml_edit`, dua mode), `adapter` (Claude Code/Pi/generic, scaffold sebagai rencana), `scan`, `validate` (channel), `envfile`.
- 40 test di atas `fixtures/` lulus; clippy `-D warnings` bersih; `check-deps.sh` lulus untuk `agesk-protocol` dan `agesk-core`.
- CI GitHub Actions (`.github/workflows/ci.yml`) untuk crate non-UI di Ubuntu: fmt, clippy, test, check-deps. `agesk-app` (nsh/macOS) tetap dibangun lokal.
- `crates/agesk-core/examples/survey.rs`: survei read-only folder agent asli (hanya angka, kode issue, path key yang diredaksi).

### Keputusan desain M2

- **Root bukan agent secara otomatis.** Folder root dihitung sebagai agent hanya kalau ia folder global runtime, punya `agent.toml`, atau root diberi `runtime`. Selain itu root adalah folder berisi agent (anak level 1). Alasan: `projects/AGENTS.md` adalah lapisan persona parent, bukan agent.
- **Frontmatter longgar.** Kalau YAML strict gagal tapi `name`/`description` masih terbaca per baris (kasus umum: `description` tanpa tanda kutip berisi `": "`), hasilnya *warning* dengan saran memberi tanda kutip, bukan error. Pi melewati file seperti ini.
- **Hapus folder oleh service** (melepas skill hasil copy) dipindah ke `data_dir/trash/`, bukan dihapus permanen. Hapus file dari UI tetap memakai Trash macOS (`move_to_trash` nsh).
- **Redaksi fail-closed.** Semua nilai di bawah `env`/`headers`/`auth`/`secrets` diredaksi apa pun nama key-nya (termasuk nilai yang tidak sensitif seperti `API_TIMEOUT_MS`).

