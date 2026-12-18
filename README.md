# agesk

Perangkat dalam Rust untuk mengelola dan menjalankan agent AI **Claude Code** dan **Pi**. Repo ini berisi dua program:

| Program | Fungsi | Platform | Cara mendapatkan |
|---|---|---|---|
| **agesk** (app) | Mengelola persona, skill, file konteks, dan *channel binding* (Telegram, Native). Dibuat dengan [Native Shell](https://nsh.dev) 0.10.0. | macOS 14+ (Apple Silicon), Linux dengan GTK 4.14+ | macOS: build dari source. Linux: paket rilis (AppImage, `.deb`) atau build dari source ([Instalasi app](#instalasi-app)) |
| **agesk-gateway** | Menjalankan agent di balik bot Telegram, plus mode chat di terminal. | Linux (x86_64, aarch64), macOS | [Binary rilis](https://github.com/adamramadhn/agesk/releases) untuk Linux, atau build dari source ([Gateway](#agesk-gateway)) |

Keduanya membaca folder agent yang sama (`agent.toml`, persona, skill), jadi bisa dipakai sendiri-sendiri atau bersama: kelola agent di Mac dengan app, jalankan di VPS dengan gateway. `agesk-chat` dan GUI jarak jauh masih rencana (lihat [`docs/ROADMAP.md`](docs/ROADMAP.md)).

## Prasyarat

- CLI runtime yang dipakai agent sudah terpasang dan login: [`claude`](https://docs.anthropic.com/en/docs/claude-code) (OAuth atau API key) dan/atau `pi` (dengan provider model yang sudah dikonfigurasi). agesk dan gateway tidak menyimpan API key model; keduanya memakai login runtime yang sudah ada.
- Untuk Telegram: satu bot dari BotFather per agent.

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
- **Open in Terminal** (header agent Claude Code/Pi): membuka aplikasi terminal (macOS: terminal default; Linux: `$TERMINAL`, atau emulator pertama yang ditemukan seperti `gnome-terminal`, `konsole`, `xterm`) di folder agent dan menjalankan `claude` atau `pi` dengan model dan level thinking dari manifest (`--model`/`--effort` untuk Claude Code; `--provider`/`--model`/`--thinking` untuk Pi). Untuk chat lewat Telegram atau terminal tanpa membuka sesi interaktif, pakai [`agesk-gateway`](#agesk-gateway).
- **Model picker** (wizard dan Edit…): daftar model per provider dengan pencarian, level thinking yang didukung runtime terpilih, opsi *Default* dan *Custom id*. Daftarnya diambil dari `models.toml` di folder data (bisa diedit) dan, untuk Pi, dari `~/.pi/agent/models.json` (hanya nama provider dan model).
- **Perubahan dari luar** (agent menulis persona-nya sendiri, CLI `skills`, editor lain) terdeteksi otomatis lewat FSEvents: daftar dipindai ulang, dan file yang terbuka di-reload bila tidak ada perubahan yang belum disimpan. Log sesi runtime (`~/.claude/projects`, `sessions/`, …) diabaikan.
- Menu: `⌘N` agent baru, `⌘S` simpan, `⌘F` cari, `⌘R` rescan.

## Instalasi app

### Linux

Butuh GTK 4.14 atau lebih baru (Ubuntu 24.04, Fedora 40, Debian 13, atau yang lebih baru).

- **Paket rilis**: unduh `agesk-<arch>-linux.AppImage` atau `agesk-<arch>-linux.deb` (`<arch>` = `x86_64` atau `aarch64`) dari [Releases](https://github.com/adamramadhn/agesk/releases) (tag `app-v*`), cek dengan file `.sha256`. AppImage: `chmod +x agesk-*-linux.AppImage` lalu jalankan. Debian/Ubuntu: `sudo apt install ./agesk-*-linux.deb`.
- **Dari source**: pasang `libgtk-4-dev` dan `pkg-config` (Debian/Ubuntu) atau `gtk4-devel` (Fedora), Rust, dan nsh 0.10.0 seperti di bawah, lalu `nsh package --target linux --format appimage` (hasil di `.nsh/out/`), atau `cargo run -p agesk-app` untuk mencoba.

Perbedaan dengan macOS: tombol *Reveal in Finder* menjadi *Show in Folder*; *Edit in…* menjalankan perintah editor dari Settings (misalnya `code` atau `zed`), bukan nama app; status referensi `keychain:` tidak dicek (selalu *Unknown*), jadi pakai `env:`.

### macOS

Butuh macOS 14+ di Apple Silicon. Belum ada `.app` siap unduh; app dibangun dari source.

#### Dari source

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

Tanda tangan ad hoc hanya berlaku di Mac yang membangunnya. Kalau `agesk.app` disalin ke Mac lain, Gatekeeper akan memblokirnya; bangun ulang di Mac tersebut, atau hapus atribut karantina dengan `xattr -dr com.apple.quarantine agesk.app` bila Anda memercayai sumbernya.

## agesk-gateway

Gateway menjalankan agent (Pi lewat `pi --mode rpc`, Claude Code lewat `claude -p` stream-json) dan melayaninya di Telegram atau di terminal. Panduan lengkap: [`docs/GATEWAY.md`](docs/GATEWAY.md). Deploy ke VPS dengan systemd: [`docs/DEPLOY_VPS.md`](docs/DEPLOY_VPS.md).

### Memasang

- **Linux**: unduh `agesk-gateway-<arch>-linux.tar.gz` dari [Releases](https://github.com/adamramadhn/agesk/releases), cek dengan file `.sha256`, lalu salin binary-nya ke `/usr/local/bin/`. Arsipnya juga berisi `gateway.example.toml`.
- **Dari source** (Linux atau macOS, cukup Rust; nsh tidak dibutuhkan):
  ```sh
  cargo build --release -p agesk-gateway   # target/release/agesk-gateway
  ```

### Memakai

1. Tulis config `~/.config/agesk-gateway/gateway.toml` (contoh: [`crates/agesk-gateway/gateway.example.toml`](crates/agesk-gateway/gateway.example.toml)) dengan root folder agent Anda. Di Mac, tanpa file ini gateway membaca settings app agesk secara read-only.
2. Simpan token bot di `~/.config/agesk-gateway/env` (`TELEGRAM_BOT_TOKEN_<AGENT>=...`), lalu `chmod 600`. Manifest agent merujuknya sebagai `env:TELEGRAM_BOT_TOKEN_<AGENT>`, bersama `allowed_user_ids` (id Telegram Anda).
3. Jalankan:

| Perintah | Fungsi |
|---|---|
| `agesk-gateway check` | Daftar agent, binding, status secret (nama saja), versi `claude`/`pi`. |
| `agesk-gateway chat <agent> [--new]` | Chat dengan agent di terminal. |
| `agesk-gateway run` | Melayani semua agent yang punya binding Telegram aktif. |

Di chat tersedia `/new`, `/sessions`, `/model`, `/thinking`, `/compact`, `/stop`, `/status`, dan `/help`. Hanya user di `allowed_user_ids` yang dilayani.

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

Folder data agesk adalah `data_dir()` milik nsh untuk app id `dev.agesk.app`: di macOS `~/Library/Application Support/dev.agesk.app/`, di Linux di bawah folder data XDG (biasanya `~/.local/share/dev.agesk.app/`). Path persisnya tampil di **Settings**, dengan tombol **Reveal Data Folder**.

| Isi | Untuk |
|---|---|
| `settings.toml` | Root, library, file env gateway, jumlah backup, editor eksternal |
| `launch/<id>.command` (Linux: `.sh`) | Skrip yang dibuka Open in Terminal; ditulis ulang setiap kali, aman dihapus. |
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
  agesk-app/       UI nsh (hanya bergantung ke agesk-service + agesk-protocol); perbedaan per OS di src/platform.rs.
  agesk-gateway/   binary gateway (tokio): runtime Pi/Claude Code, Telegram, chat terminal, SQLite.
deploy/            unit systemd dan skrip git pull folder agent untuk VPS.
fixtures/          folder agent palsu untuk test (secret palsu).
docs/              GATEWAY, DEPLOY_VPS, GATEWAY_PLAN, DECISIONS, NSH_NOTES, ADAPTERS, PROTOCOL, ROADMAP; archive/ (brief dan log milestone).
```

Test: `cargo test --workspace` (UI dijalankan headless dengan `nsh_testing` di atas salinan `fixtures/`). `scripts/check-deps.sh` memastikan `agesk-protocol`, `agesk-core`, dan `agesk-service` bebas nsh/tokio. CI: crate non-UI, `agesk-gateway`, dan `agesk-app` (GTK) di Ubuntu untuk setiap push/PR; `agesk-app` di macOS untuk `main` dan run manual. Tag `gateway-v*` menerbitkan binary Linux gateway, tag `app-v*` paket Linux app, keduanya sebagai rilis GitHub.

Aturan repo: jangan pernah commit secret, token, alamat IP, hostname internal, atau isi folder agent asli. Secret hanya boleh muncul sebagai referensi (`env:NAMA`).

## Lisensi

[MIT](LICENSE).
