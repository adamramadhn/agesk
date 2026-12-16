# Pending

## Gerbang M0

- [x] `docs/NSH_NOTES.md` disetujui (trait `AgeskService` sync + `blocking`).
- [x] `docs/ADAPTERS.md` disetujui.

## Ditunda dari MVP

- Import saran binding dari config pi-gateway: lokasi `.pi-gateway/config.yaml` belum diketahui.
- File watcher untuk perubahan persona dari luar app (sementara: deteksi konflik `rev` saat save + `Cmd+R`).
- Tab subagent Claude Code (`.claude/agents/`) dan prompt template Pi: MVP hanya menampilkannya read-only.

## Perlu dicek di milestone berikutnya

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


## Catatan M3

- `agesk-service` selesai: trait `AgeskService` (sync, `Send + Sync`) dan `LocalService` di atas `agesk-core`. Dependensi: `agesk-protocol`, `agesk-core`, `toml`. `check-deps.sh` lulus untuk ketiga crate non-UI.
- Tambahan di luar §3 PROMPT yang dibutuhkan UI: `save_persona_copy`, `persona_versions`, `persona_templates`, `read_skill`/`save_skill`, `create_skill`, `delete_skill`, `settings`/`save_settings`, `data_dir`. DTO baru di `agesk-protocol` (`Settings`, `RootSetting`, `LibrarySetting`, `SkillDoc`, `CreateSkillRequest`, `PersonaTemplate`, `FileVersion`) dengan test round-trip (protocol: 30 test).
- 15 test service di atas salinan `fixtures/` di tempdir: daftar agent + badge, detail (lapisan persona, skill, config, file secret, status secret), simpan persona (backup, konflik, simpan sebagai salinan, symlink), config teredaksi, skill library (managed, duplikat, dipakai oleh, skill lokal), attach/detach symlink/copy, create/edit/delete skill, create/adopt agent (inline dan registry), channel (komentar dan key asing utuh, token ganda), settings, rescan.

### Keputusan desain M3

- **Settings** di `<data_dir>/settings.toml`. Path boleh diawali `~/`. Default pertama kali: root `~/.claude` dan `~/.pi/agent`, library `~/.agents/skills`, **semuanya read-only**; file env gateway `~/.config/agesk-gateway/env`; 20 versi backup. Root/library yang tidak ada dilewati dengan peringatan (`root_missing`, `library_missing`), bukan error.
- **Library adalah root tulis, tapi tidak di-scan sebagai folder agent.** Flag `writable` library terpisah dari root.
- **Id skill** = nama folder (di-slugify), unik di semua library lalu skill lokal agent (akhiran `-2` kalau bentrok). Dengan begitu `notes` dan `notes-copy` (sama-sama `name: notes`) tetap bisa dibedakan.
- **Agent baru dibuat langsung di dalam root** (`parent_dir` harus sebuah root writable), karena scan hanya menemukan agent di root atau satu level di bawahnya.
- **Lapisan persona** punya id berupa path absolut dan hanya bisa dibaca; `save_persona` menolaknya (`ReadOnly`).
- **Simpan sebagai salinan**: `<nama>.copy.md`, lalu `<nama>.copy-2.md`, dst., di folder yang sama.
- Skill lokal (bukan dari library) tidak bisa di-detach; dihapus lewat tab Files.
- `persona_template` di `CreateAgentRequest`: id template bawaan (`blank`, `assistant`, `researcher`, `coder`) atau teks persona langsung. `{name}` diganti nama agent.

## Catatan M4

- `agesk-app` sekarang punya `state.rs` (signal bersama `Ui`, `Ui::call` = `blocking` + tulis signal di engine thread) dan `views/` (sidebar, daftar agent, detail dengan tab Persona/Skills/Channels/Files/Config, Skill Library, status bar).
- Service diinjeksi lewat context: `boot()` memakai `use_context::<Svc>()` kalau ada (test), atau membuat `LocalService` dari `data_dir()` nsh dan `$HOME` di worker thread.
- Menu aplikasi: `Cmd+N` (agent baru), `Cmd+S` (simpan persona), `Cmd+F` (cari), `Cmd+R` (rescan), plus Edit (Undo/Redo/Cut/Copy/Paste/Select All) dan Window.
- Test headless `crates/agesk-app/tests/ui.rs` (`nsh_testing`, `LocalService` di salinan fixtures): daftar per runtime + badge, pencarian, tab detail, Reveal in Finder tercatat sebagai `FileRequest`, config teredaksi (`DUMMY_NOT_A_SECRET` tidak tampil), Skill Library.
- `nsh check` lulus.
- Keterbatasan kecil test: `press` pada elemen yang region-nya sedang dibuat ulang hilang begitu saja, jadi test menunggu detail tampil (`wait_for`) sebelum menekan tab.

## Catatan M5

- Tab Persona: `nsh_base::editor()` (markdown, soft wrap; read-only untuk root yang tidak writable dan untuk lapisan), badge "unsaved", tombol Save (`Cmd+S`) dan Revert, konfirmasi "Discard unsaved changes?" saat pindah file/agent dengan draft belum disimpan.
- Konflik `rev` → dialog sistem dengan pilihan **Reload** (draft dibuang), **Overwrite** (ditulis di atas versi baru; versi itu tetap masuk history), dan **Save as Copy** (`AGENTS.copy.md` di sebelahnya).
- Test headless (`nsh_testing::Headless` + `EngineConfig::data_dir` + `LocalService` di tempdir): edit → simpan → file berubah → backup berisi teks asli; konflik → Overwrite; konflik → Save as Copy; persona read-only tidak bisa disimpan.
- Temuan layout: teks path absolut yang panjang tanpa `truncate()` mendorong tombol keluar dari jendela; `Headless::press` menolak elemen di luar layar. Path sekarang di-truncate.
- Region `dynamic` yang membaca `signal.with(..)` berjalan ulang di **setiap** `set`, walau nilainya sama. Pakai `computed(..)` (memo dengan `PartialEq`) bila region hanya bergantung pada sebagian nilai (detail agent → summary).

## Catatan M6

- Skill Library: daftar per library (lalu skill lokal agent) dengan badge "managed by skills CLI", jumlah error/warning validasi, dan "used by N". Detail: deskripsi, isu validasi, daftar agent pemakai (klik → buka agent), editor `SKILL.md` (read-only dengan alasan untuk skill managed / library read-only), Save, Reveal, Delete.
- New skill dari template (form di panel detail). Delete memindahkan folder ke `<data_dir>/trash` setelah dialog yang menyebut agent pemakai dan peringatan bahwa tool di luar root mungkin masih me-link-nya.
- Tab Skills agent: daftar "ATTACH FROM LIBRARY" (Link = symlink relatif, Copy = salinan), Detach per skill, label drift untuk salinan.
- Test end-to-end di fixtures (termasuk `.skill-lock.json` dummy): managed read-only dan tidak bisa dihapus, create → edit → validasi, link relatif, copy, drift setelah rescan, detach (library utuh), delete ke trash.
- Form (New skill, New agent, Adopt) tampil di panel detail, bukan overlay: lebih sederhana dan tidak butuh API overlay nsh.

## Catatan M7

- **Channels**: kartu per binding (Telegram: aktif, referensi token, user id, grup; Native: aktif, client). Field token hanya menerima `env:NAMA`/`keychain:nama`; token mentah langsung ditolak di layar (pesan `SecretRef` tidak mengulang input) dan tidak pernah disimpan. Status: ada / tidak ada / tidak bisa dicek di mesin ini / dicek setelah disimpan. Kind yang tidak dikenal ditampilkan dan dipertahankan apa adanya. Agent yang belum diadopsi diarahkan ke Adopt.
- **Wizard agent baru**: nama, id opsional, runtime, root writable tujuan, template persona, skill library (di-link), channel awal (disimpan nonaktif), model opsional.
- **Adopt**: inline (hanya kalau root writable) atau registry (default untuk root read-only), id/nama/runtime, salin skill lokal ke library writable (copy, bukan move).
- **Settings**: root (writable, runtime, hapus, tambah lewat dialog folder), library (writable, hapus, tambah), file env gateway, jumlah backup, editor eksternal. Panel kanan menjelaskan default read-only dan menampilkan folder data.
- "Edit in <editor>" di tab Files memakai `open -a <app> <path>` (dari `blocking`) bila editor eksternal diisi.
- Service menerima `~/` di path request (`parent_dir`, `path`, library).
- Test headless: manifest hasil GUI di-parse ulang, komentar dan key asing (`color = "teal"`) tetap utuh; token mentah ditolak dan file tidak berubah; token ganda antar agent ditolak; Adopt lewat form; wizard membuat folder + persona template + symlink skill + channel; Adopt ke registry tanpa menulis di `~/.claude`; Settings tersimpan ke `settings.toml` dan langsung dipakai.

## Catatan M8

- `nsh package --target macos --sign -` → `.nsh/out/agesk.app` (19 MB, ditandatangani ad hoc, `codesign --verify --deep --strict` lulus). Build pertama 6m30s (crate 1m11s + runner release 5m16s). `target/` ~17 GB setelah build release; disk bebas ~13 GB.
- Metadata `nsh.json`: ikon `assets/icon.svg`, kategori `developer-tools`, copyright; `LSMinimumSystemVersion` 14.0 (default nsh).
- App dijalankan dari `.nsh/out` (belum dipasang ke `/Applications`): proses hidup, window tampil (CoreGraphics), folder data dibuat di `~/Library/Application Support/dev.agesk.app/` dan tetap kosong karena default settings read-only dan belum ada yang disimpan.
- README (instalasi, pemakaian pertama, lokasi data, backup/restore) dan `docs/ROADMAP.md` ditulis.

### Menunggu keputusan pengguna

- Memasang `agesk.app` ke `/Applications`.
- Root asli mana yang boleh dibuat writable (disarankan mulai dari satu folder proyek; `~/.claude`, `~/.pi/agent`, `~/.agents/skills` tetap read-only).

### Keterbatasan yang diketahui

- Ukuran window awal 1116×750, bukan `default_size(1240×800)` yang diminta di `app_window()`; kemungkinan bounds dipulihkan/diatur runner nsh. Tidak mengganggu (window bisa diubah ukurannya).
- Status `keychain:` selalu "tidak bisa dicek di mesin ini".
- Belum ada file watcher: perubahan dari luar terlihat setelah `⌘R` atau terdeteksi sebagai konflik saat simpan.
