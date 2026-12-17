# Prompt sesi berikutnya: selesaikan agesk M3–M8

> Tempel isi file ini ke sesi coding agent baru (Claude Code), dengan working directory `~/Projects/agesk`.
> Kamu melanjutkan proyek yang sudah berjalan. Semua yang perlu kamu tahu ada di sini dan di file yang dirujuk.

---

## Tugas

Selesaikan milestone **M3 sampai M8** dari `PROMPT.md` §7 sampai agesk **siap pakai**: app macOS terpaket, terpasang di Mac ini, dan bisa dipakai untuk mengelola agent Claude Code dan Pi.

**Kerjakan berurutan tanpa menunggu persetujuan di setiap milestone.** Pengguna sudah memberi izin untuk lanjut terus. Di setiap milestone tetap:
- tulis kode;
- jalankan test milestone itu sampai hijau (pengguna sudah menyetujui test yang diminta `PROMPT.md`; jangan tambah jenis test lain);
- jalankan `cargo fmt`, clippy `-D warnings`, dan `scripts/check-deps.sh`;
- buat commit kecil, push, dan pastikan CI hijau;
- perbarui `docs/PENDING.md` (bagian "Catatan Mx").

**Berhenti dan tanya pengguna hanya untuk:**
1. Menulis ke folder agent **asli** (`~/.claude`, `~/.pi`, `~/.agents`, atau proyek nyata). Selama development hanya `fixtures/` atau tempdir. Membaca folder asli secara read-only boleh, tapi jangan pernah membuka isi file secret.
2. Memasang app ke `/Applications` (M8).
3. Keputusan yang tidak bisa dibatalkan, atau yang bertentangan dengan keputusan di bawah.

---

## Baca dulu (urutan ini)

1. `PROMPT.md`: brief lengkap (arsitektur §3, domain §4, fitur MVP §6, milestone §7). Bagian "Keputusan yang sudah diambil" di atasnya mengikat.
2. `docs/NSH_NOTES.md`: API nsh 0.10.0 yang **sudah diverifikasi dari source crate**, bukan dari docs. Ikuti ini.
3. `docs/ADAPTERS.md`: path Claude Code / Pi / generic beserta aturan akses (edit / lihat / nama saja).
4. `docs/PROTOCOL.md`: tipe di `agesk-protocol`.
5. `docs/PENDING.md`: catatan M0–M2, keputusan desain, dan yang tertunda.
6. Kode: `crates/agesk-protocol` dan `crates/agesk-core` (baca `lib.rs` dan doc comment di setiap modul).

Sumber kebenaran API nsh: `~/.cargo/registry/src/*/nsh-core-0.10.0`, `nsh-base-0.10.0`, `nsh-testing-0.10.0`, `nsh-engine-0.10.0`. Docs online: https://nsh.dev/llms.txt (setiap halaman juga tersedia dengan akhiran `.md`). **Jangan menebak API nsh.** Kalau ragu, grep source crate-nya.

---

## Kondisi saat ini

- Repo public: https://github.com/adamramadhn/agesk (MIT). CI (Ubuntu) menjalankan fmt, clippy, test, dan check-deps untuk crate non-UI; trigger manual: `gh workflow run ci`.
- Toolchain: Rust stable (rustup), nsh **0.10.0** di `~/.local/bin/nsh`. Semua crate `nsh-*` di-pin `0.10.0` lewat `[workspace.dependencies]`. Jangan upgrade nsh di tengah pekerjaan.
- Selesai:
  - **M0**: workspace, `nsh.json` → `crates/agesk-app`, window kosong (`nsh run --target macos`).
  - **M1**: `agesk-protocol`, 28 test. Isinya: id tervalidasi, `SecretRef` (`env:`/`keychain:` saja), `ChannelBinding` yang menyimpan field/kind asing, `ConversationKey`, pesan gateway, semua DTO service, dan `AgeskError`.
  - **M2**: `agesk-core`, 40 test di atas `fixtures/`. Modulnya:
    - `roots`: batas tulis;
    - `fsops::Writer`: `write_text` (cek rev, atomic, aman untuk symlink, backup), `symlink_relative`, `remove_symlink`, `copy_dir`, `trash`;
    - `secret_policy`, `redact`;
    - `skill`: `discover`, `load`, `validate`, `duplicates`, `attach_state`, `template`;
    - `lockfile`;
    - `manifest`: `parse`, `render`, `update` (dengan `toml_edit`);
    - `adapter`: `Adapters::defaults(home)`, `persona_files`, `persona_layers`, `skills_dirs`, `config_files`, `scaffold_plan`;
    - `scan`: `scan` → `Discovered`;
    - `validate::channel_issues`;
    - `envfile`.
- Belum ada: `crates/agesk-service`, UI selain window kosong, `docs/ROADMAP.md`, README pemakaian.

---

## Keputusan yang mengikat (jangan diubah tanpa bertanya)

- Runtime: **Claude Code, Pi, generic**. Hermes **tidak didukung sama sekali** (tanpa adapter, scan, atau dependensi).
- Skill Library default: **`~/.agents/skills`**. Skill yang tercatat di `~/.agents/.skill-lock.json` dikelola CLI `skills`: hanya boleh di-link/unlink, tidak boleh diedit, dipindah, atau dihapus. Attach default memakai **symlink relatif**.
- Manifest: `inline` (`agent.toml` di folder proyek) atau `registry` (`<data_dir>/agents/<id>.toml`) untuk direktori global runtime. **Jangan menaruh file agesk di dalam `~/.claude` atau `~/.pi`.**
- Backup di `<data_dir>/history`; folder yang dihapus service masuk `<data_dir>/trash`; hapus file dari UI memakai `move_to_trash` milik nsh, selalu dengan konfirmasi.
- Telegram: **satu bot per agent**. Import pi-gateway **ditunda** (masuk ROADMAP).
- Status secret `env:NAMA` dicek terhadap file env gateway (default `~/.config/agesk-gateway/env`). Yang dicek hanya keberadaan nama, nilainya tidak pernah dibaca.
- `AgeskService` adalah **trait sync** (`Send + Sync`), dipakai di UI sebagai `Arc<dyn AgeskService>` yang diinjeksi lewat `provide_context` / `use_context` milik nsh. Setiap panggilan dari UI dibungkus `spawn(async { blocking(move || svc.x()).await })`, dan signal ditulis di engine thread.
- `agesk-protocol`, `agesk-core`, `agesk-service` tidak boleh bergantung ke `nsh-*` atau `tokio` (`scripts/check-deps.sh`; tambahkan `agesk-service` begitu crate itu dibuat — skrip sudah menyiapkannya).
- `agesk-app` tidak boleh mengakses filesystem langsung; semua lewat service. Satu-satunya pengecualian: dialog file, `reveal_path`, `open_path`, dan `move_to_trash` milik nsh, untuk path yang diberikan service.

---

## Rencana per milestone

### M3: `crates/agesk-service`
- Trait sesuai `PROMPT.md` §3. Semua tipe diambil dari `agesk-protocol`.
- `LocalService::new(config: ServiceConfig)`, dengan `ServiceConfig { data_dir, home, settings }`. `settings` dibaca dari dan ditulis ke `<data_dir>/settings.toml`, dan berisi: roots (path, runtime?, writable), library dirs (default `~/.agents/skills`), path file env gateway, jumlah versi backup, editor eksternal. Override `AdapterPaths` boleh opsional.
- Simpan hasil scan di memori (`Mutex<State>`), diperbarui oleh `rescan()` dan setelah setiap operasi tulis.
- Pemetaan ke `agesk-core`:
  - `get_agent`: `AgentDetail` dari `Discovered` + adapter + `skill::attach_state` + `secret_policy::sensitivity` + `validate::channel_issues` + `envfile`.
  - `read_persona` / `save_persona`: `fsops::read_text` / `Writer::write_text`. `PersonaFileId` = path relatif; tolak id yang tidak ada di `persona_files`.
  - `read_config`: `redact` + `viewable_format`. File secret → `AgeskError::Secret`.
  - `list_skills` / `validate_skill`: gabungan library + skill per agent, `duplicates`, `lockfile`.
  - `attach_skill` / `detach_skill`: `symlink_relative` / `copy_dir`, lalu `remove_symlink` / `trash` (untuk copy). Tolak kalau ada nama yang sama.
  - `create_agent`: `scaffold_plan` dieksekusi lewat `Writer`, plus manifest inline.
  - `adopt_agent`: global → registry, proyek → inline; salin skill lokal ke library kalau diminta (copy, bukan move).
  - `set_channels`: `manifest::update` dengan `expected_rev`, lalu validasi channel.
- Tambahan yang dibutuhkan UI: `settings()` / `save_settings()`, `persona_versions()` (opsional), `create_skill(name, description)` untuk M6. Tambahkan DTO-nya ke `agesk-protocol` dengan test round-trip.
- Test: setiap operasi di atas salinan `fixtures/` di tempdir. Pakai ulang pola `Fx` dari `crates/agesk-core/tests/core.rs`.

### M4: UI read-only
- Struktur: `crates/agesk-app/src/{lib.rs, state.rs, views/…}`. Root menyediakan context service. App asli memakai `LocalService` dengan `data_dir()` nsh; test memakai tempdir.
- Tiga panel `h_resizable()`: sidebar (Agents dikelompokkan per runtime, Skill Library, Settings), list (`list(..)` virtual), detail dengan tab Persona / Skills / Channels / Files / Config. Pakai badge "belum diadopsi", "read-only", dan "error".
- Menu aplikasi `set_application_menu` dengan `Cmd+N`, `Cmd+S`, `Cmd+F`, `Cmd+R`.
- Ukuran window awal diatur lewat atribut `app_window()`, bukan `main.rs` (`nsh run` tidak memakai `main.rs`).
- Light/dark lewat `theme()`. Empty state jelas; pesan error menyebut path dan penyebabnya.
- Detail props komponen (`h_resizable`, `list`, tree, `editor`, `input`, `alert_dialog`, menu) dibaca dari source `nsh-base` / `nsh-core` 0.10.0, lalu dicatat di `NSH_NOTES.md`.

### M5: edit persona
- `nsh_base::editor()` dengan `.language("markdown")`, indikator belum tersimpan, dan `Cmd+S`.
- Saat konflik rev: dialog dengan pilihan muat ulang / timpa / simpan sebagai salinan.
- Lapisan persona (parent/global) ditampilkan read-only.
- Test headless: `nsh_testing::Headless::start(EngineConfig)` dengan `cfg.data_dir = Some(tmp)` dan `LocalService` di tempdir. Skenario: edit → simpan → file berubah → backup ada → konflik terdeteksi. Dev-deps: `nsh-engine` dan `nsh-testing` versi `0.10.0`.

### M6: Skill Library
Create dari template, validasi (tampilkan warning frontmatter longgar), attach/detach (symlink/copy), drift, label "managed by skills CLI", dan daftar "dipakai oleh". Hapus skill dari library: peringatkan bahwa tool di luar root mungkin masih me-link-nya, lalu konfirmasi. Test end-to-end di fixtures (sudah ada `.skill-lock.json` dummy).

### M7: Channels, wizard, Adopt, Settings
- Form Telegram/Native. Input secret hanya menerima `env:NAMA`/`keychain:nama` (parser `SecretRef` sudah menolak token mentah), dan menampilkan status `ada` / `tidak ada` / `tidak bisa dicek`. Validasi token ganda.
- Wizard agent baru; Adopt (pilih inline/registry); Settings (roots + writable, library, file env gateway, editor eksternal).
- Test: manifest hasil GUI di-parse ulang dengan komentar dan key asing tetap utuh.

### M8: paket dan siap pakai
- `nsh package --target macos`. Isi metadata/ikon di `nsh.json` sesuai `docs/packaging.md` nsh.
- `README.md`: instalasi, pemakaian, lokasi data (`data_dir`), cara backup/restore.
- Tulis `docs/ROADMAP.md` (`PROMPT.md` §8 + import pi-gateway).
- **Tanya pengguna** sebelum memasang ke `/Applications` dan sebelum root asli dibuat writable. Default konfigurasi awal: `~/.claude` dan `~/.pi/agent` **read-only**, `~/.agents/skills` read-only, sampai pengguna mengizinkan. Mulai menulis dari satu agent proyek, bukan direktori global.
- Laporan akhir sesuai `PROMPT.md` §9.

---

## Jebakan yang sudah ditemui (jangan diulang)

- **`.gitignore`**: pola yang terlalu luas (`*secret*`) pernah memblokir `secret.rs`. Setelah menambah file, cek `git status --ignored`; sebelum push besar, pastikan clone bersih bisa di-build (`git clone . /tmp/x && cargo test`).
- **Filesystem macOS case-insensitive**: `Research` dan `research` adalah folder yang sama. Jangan menulis test yang bergantung pada perbedaan huruf besar/kecil.
- **Path tempdir macOS**: `/var` → `/private/var`. Selalu canonicalize sebelum membandingkan path.
- **`cargo fmt` mengubah teks**: patch berbasis string bisa gagal setelah fmt. Baca ulang file sebelum mengedit.
- **CI**: jangan `gh run rerun` untuk run lama; picu run baru (push atau `gh workflow run ci`).
- **Screenshot**: terminal tidak punya izin Screen Recording, jadi `screencapture` gagal. Verifikasi window lewat CoreGraphics (`CGWindowListCopyWindowInfo` dari skrip Swift) atau lewat test headless.
- **`nsh run` di background** mati setelah batas waktu task. Itu normal; untuk verifikasi cukup pastikan prosesnya hidup dan window-nya ada.
- **Mesin**: RAM terbatas dan disk sekitar 23 GB bebas (`target/` sudah sekitar 6 GB). Pakai `CARGO_BUILD_JOBS=4`, laporkan ukuran `target/`, dan jalankan `cargo clean -p <crate>` atau hapus `target/debug/incremental` kalau disk mulai penuh.

---

## Privasi repo (repo ini public)

- Git email repo-lokal sudah diset ke alamat noreply GitHub. Jangan mengubahnya.
- **Jangan pernah meng-commit**: email pribadi, path `/Users/<nama>`, spesifikasi mesin, alamat IP atau hostname tailnet, nama file pribadi dari mesin pengguna, isi atau ringkasan folder agent asli, maupun hasil survei mesin. Temuan seperti itu dilaporkan di chat saja, tidak ditulis ke repo.
- Sebelum setiap push, scan file yang di-stage:
  ```
  git diff --cached --name-only | xargs grep -nE '([0-9]{1,3}\.){3}[0-9]{1,3}|/Users/|@gmail|\.ts\.net|ghp_[A-Za-z0-9]{30}|xox[bp]-[0-9]|AKIA[0-9A-Z]{12}'
  ```
  Kecocokan di kode deteksi atau string palsu di test boleh, tapi periksa satu per satu.
- Fixtures hanya berisi secret palsu (`DUMMY_NOT_A_SECRET`).
- Akhiri setiap commit dengan `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

---

## Gaya kerja dan laporan

- Bahasa komunikasi dengan pengguna: **Indonesia**. Kode, komentar kode, dan pesan commit: Inggris.
- Setelah setiap milestone, kirim laporan singkat: apa yang jadi, hasil test/CI, ukuran `target/`, dan yang tertunda.
- Kalau API nsh ternyata kurang atau ada bug, catat di `NSH_NOTES.md` (bagian "Keterbatasan"), pilih workaround paling sederhana, lalu lanjut.
- Selesai berarti: M3–M8 hijau di CI dan lokal, app terpaket, README dan ROADMAP ditulis, laporan akhir dikirim, dan pengguna tinggal menjawab pertanyaan izin (pemasangan dan root writable).
