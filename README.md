# agesk

Aplikasi desktop macOS dalam Rust murni (dengan [Native Shell](https://nsh.dev) 0.10.0) untuk mengelola agent AI **Claude Code** dan **Pi**: persona, skill, file konteks, dan *channel binding* (Telegram, aplikasi chat sendiri).

MVP ini hanya mengelola file dan konfigurasi: belum menjalankan agent dan belum ada chat. Arsitekturnya sudah disiapkan untuk `agesk-gateway` dan `agesk-chat` (lihat [`docs/ROADMAP.md`](docs/ROADMAP.md)).

## Fitur

- **Agents**: hasil scan root, dikelompokkan per runtime, dengan pencarian dan badge "not adopted", "read-only", "error".
- **Detail agent**:
  - **Persona**: editor markdown, `⌘S`, Revert, dialog konflik (Reload / Overwrite / Save as Copy) bila file berubah di disk, lapisan persona lain (global, folder induk) ditampilkan read-only. **History**: daftar versi lama dengan diff terhadap editor; *Load into Editor* memuatnya sebagai draft.
  - **Skills**: skill terpasang (link ke library, salinan + deteksi drift, lokal, link rusak), Link/Copy dari library, Detach.
  - **Channels**: Telegram (satu bot per agent) dan Native. Token hanya berupa referensi `env:NAMA` atau `keychain:nama`. Status `env:` dicek terhadap file env gateway (hanya nama variabelnya); status `keychain:` dicek dari keberadaan item di Keychain Mac ini (password tidak pernah dibaca).
  - **Files**: daftar file (maksimal 400 entri, dengan pemberitahuan bila terpotong); file secret hanya ditampilkan namanya. Reveal in Finder, Open, Edit in &lt;editor&gt;.
  - **Config**: config runtime (`settings.json`, `models.json`, …) yang sudah diredaksi.
- **Skill Library** (default `~/.agents/skills`): buat dari template, validasi frontmatter, edit `SKILL.md`, hapus (ke trash agesk), "used by". Skill yang tercatat di `.skill-lock.json` milik CLI `skills` hanya bisa di-link.
- **New agent** (`⌘N`), **Adopt** (manifest `agent.toml` di folder, atau di registry agesk untuk folder global), **Edit…** (nama, workdir, model, thinking; komentar di manifest tetap utuh), **Settings**.
- **Open in Terminal** (header agent Claude Code/Pi): membuka aplikasi terminal default di folder agent dan menjalankan `claude` atau `pi` dengan model dan level thinking dari manifest (`--model`/`--effort` untuk Claude Code; `--provider`/`--model`/`--thinking` untuk Pi). Inilah cara bicara dengan agent sampai `agesk-gateway` ada.
- **Model picker** (wizard dan Edit…): daftar model per provider dengan pencarian, level thinking yang didukung runtime terpilih, opsi *Default* dan *Custom id*. Daftarnya diambil dari `models.toml` di folder data (bisa diedit) dan, untuk Pi, dari `~/.pi/agent/models.json` (hanya nama provider dan model).
- **Perubahan dari luar** (agent menulis persona-nya sendiri, CLI `skills`, editor lain) terdeteksi otomatis lewat FSEvents: daftar dipindai ulang, dan file yang terbuka di-reload bila tidak ada perubahan yang belum disimpan. Log sesi runtime (`~/.claude/projects`, `sessions/`, …) diabaikan.
- Menu: `⌘N` agent baru, `⌘S` simpan, `⌘F` cari, `⌘R` rescan.

## Instalasi

Butuh macOS 14+ di Apple Silicon.

### Dari source

1. Pasang Rust (`rustup`, toolchain stable) dan nsh **0.10.0**:
   ```sh
   curl -fsSL https://nsh.dev/install.sh | NSH_VERSION=v0.10.0 sh
   ```
   Versi CLI `nsh` harus sama dengan crate `nsh-*` di `Cargo.toml` (lihat [`docs/NSH_NOTES.md`](docs/NSH_NOTES.md)).
2. Bangun paketnya:
   ```sh
   CARGO_BUILD_JOBS=4 nsh package --target macos --sign -
   ```
   Hasilnya `.nsh/out/agesk.app` (ditandatangani ad hoc, cukup untuk Mac ini).
3. Pindahkan `agesk.app` ke `/Applications`, atau jalankan langsung dari `.nsh/out/`.

Untuk pengembangan: `nsh run --target macos` (window dengan hot reload), atau `cargo run -p agesk-app`.

## Pemakaian pertama

Saat pertama dibuka, agesk hanya **membaca**:

| Root / library | Default |
|---|---|
| `~/.claude` (Claude Code global) | read-only |
| `~/.pi/agent` (Pi global) | read-only |
| `~/.agents/skills` (Skill Library, CLI `skills`) | read-only |

Langkah yang disarankan:

1. Buka **Settings** → **Add Root…** → pilih folder proyek yang berisi agent (misalnya `~/projects`), lalu klik `read-only` agar menjadi `writable`. Mulailah dari satu folder proyek, bukan direktori global.
2. **Save Settings**. agesk memindai ulang.
3. Pilih agent → **Adopt…** untuk membuat manifest. Folder global yang read-only diadopsi ke **registry** agesk, sehingga tidak ada file yang ditulis di `~/.claude` atau `~/.pi`.
4. Edit persona, pasang skill, atur channel.

agesk menulis **hanya** di dalam root yang ditandai writable dan di folder datanya sendiri. Path selalu di-canonicalize; symlink yang keluar root tidak diikuti.

## Lokasi data

Folder data agesk adalah `data_dir()` milik nsh untuk app id `dev.agesk.app`: `~/Library/Application Support/dev.agesk.app/` (path persisnya tampil di **Settings**, dengan tombol **Reveal Data Folder**).

| Isi | Untuk |
|---|---|
| `settings.toml` | Root, library, file env gateway, jumlah backup, editor eksternal |
| `launch/<id>.command` | Skrip yang dibuka Open in Terminal; ditulis ulang setiap kali, aman dihapus. |
| `models.toml` | Katalog model picker: provider, model, dan level thinking per runtime. Dibuat dengan isi default saat picker pertama kali dibuka; hapus untuk kembali ke default. |
| `agents/<id>.toml` | Manifest mode registry (agent global) |
| `history/<hash>/<waktu>-<urutan>-<nama>` | Versi lama setiap file yang ditimpa agesk (persona, `SKILL.md`, manifest), plus `path.txt` berisi path aslinya. Default 20 versi per file. |
| `trash/<waktu>-<nama>` | Folder yang dihapus agesk (skill library, skill hasil copy) |

Folder agent sendiri adalah sumber kebenaran: `agent.toml`, persona, dan skill adalah file biasa yang bisa diedit manual atau di-commit ke git.

## Backup dan restore

- **Backup**: salin folder data di atas (`settings.toml`, `agents/`, `history/`). Folder agent dibackup seperti proyek biasa (git).
- **Mengembalikan versi persona**: tab Persona → **History** → pilih versi → **Load into Editor** → `⌘S`. Teks yang diganti ikut di-backup, jadi langkah ini bisa dibatalkan dengan cara yang sama.
- **Mengembalikan versi `SKILL.md`/manifest**: buka `history/`, cari subfolder yang `path.txt`-nya berisi path file yang dimaksud, lalu salin versi yang diinginkan kembali ke tempatnya (atau tempel isinya di editor agesk lalu `⌘S`).
- **Mengembalikan folder yang dihapus**: pindahkan dari `trash/` kembali ke library atau folder skill agent, lalu `⌘R`.
- **Memulai ulang settings**: hapus `settings.toml`; default read-only dipakai lagi.

## Struktur

```
crates/
  agesk-protocol/  tipe bersama (DTO, error, pesan channel). Tanpa IO, tanpa nsh.
  agesk-core/      domain: manifest, adapter runtime, scan, skill, fsops, kebijakan secret.
  agesk-service/   trait AgeskService + LocalService.
  agesk-app/       UI nsh (hanya bergantung ke agesk-service + agesk-protocol).
fixtures/          folder agent palsu untuk test (secret palsu).
docs/              DECISIONS, NSH_NOTES, ADAPTERS, PROTOCOL, ROADMAP; archive/ (brief dan log milestone).
```

Test: `cargo test --workspace` (UI dijalankan headless dengan `nsh_testing` di atas salinan `fixtures/`). `scripts/check-deps.sh` memastikan crate non-UI bebas nsh/tokio. CI: crate non-UI di Ubuntu untuk setiap push/PR; `agesk-app` di macOS untuk `main` dan run manual.

Aturan repo: jangan pernah commit secret, token, alamat IP, hostname internal, atau isi folder agent asli. Secret hanya boleh muncul sebagai referensi (`env:NAMA`).

## Lisensi

[MIT](LICENSE).
