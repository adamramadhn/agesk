# Keputusan desain

Keputusan yang masih berlaku, dikumpulkan dari brief dan log milestone (keduanya sekarang di [`archive/`](archive/)). Detail API nsh ada di [`NSH_NOTES.md`](NSH_NOTES.md), path runtime di [`ADAPTERS.md`](ADAPTERS.md), tipe lintas proses di [`PROTOCOL.md`](PROTOCOL.md).

## Lingkup

- Runtime: **Claude Code** dan **Pi** (plus `generic`). Hermes dan runtime lain tidak didukung: tidak ada adapter, scan, atau dependensi.
- MVP mengelola file dan konfigurasi saja. Menjalankan agent dan chat ada di `agesk-gateway` / `agesk-chat` ([`ROADMAP.md`](ROADMAP.md)).
- Skill Library default `~/.agents/skills`, milik CLI `skills`. agesk hidup berdampingan dengannya: skill yang tercatat di `.skill-lock.json` hanya bisa di-link, tidak diedit atau dihapus.
- Telegram: satu bot per agent (token ganda antar agent ditolak).

## Lapisan crate

- `agesk-gateway` (binary) boleh memakai tokio, reqwest (rustls), dan rusqlite. Ia membaca agent lewat `LocalService` (hanya method baca, di `spawn_blocking`) dan tidak pernah menulis ke root agent.
- `agesk-protocol`, `agesk-core`, dan `agesk-service` bebas nsh dan tokio; `scripts/check-deps.sh` (juga di CI) menjaganya. Hanya `agesk-app` yang bergantung ke nsh.
- Trait `AgeskService` **sync** dan `Send + Sync`. UI memanggilnya di `blocking` nsh; `RemoteService` nanti bisa memakai HTTP client blocking. Alasan lengkap di `NSH_NOTES.md`.
- UI tidak menyentuh disk sendiri. Semua lewat service, kecuali panggilan Finder nsh (`reveal_path`, `open_path`, `move_to_trash`) pada path yang diberikan service.

## Batas tulis dan keamanan

- agesk menulis **hanya** di root yang ditandai writable, di library writable, dan di folder datanya. Path di-canonicalize; `..`, path relatif, dan symlink yang keluar root ditolak; symlink menggantung ditolak.
- Setiap tulis: cek `rev` (konflik → dialog Reload / Overwrite / Save as Copy), backup isi lama ke `<data_dir>/history`, atomic write (temp + fsync + rename) dengan permission file dipertahankan.
- Hapus folder oleh service (skill library, skill hasil copy) → `<data_dir>/trash`, bukan hapus permanen. Hapus file dari tab Files → Trash macOS.
- **Redaksi fail-closed**: semua nilai di bawah `env`/`headers`/`auth`/`secrets` diredaksi apa pun nama key-nya. File secret hanya ditampilkan namanya dan tidak pernah dibuka.
- Secret di manifest hanya berupa referensi `env:NAMA` / `keychain:nama`; input lain ditolak tanpa mengulang teksnya. Status `env:` dicek dari **nama** variabel di file env gateway; status `keychain:` dari keberadaan item (`security find-generic-password -s` tanpa `-w`/`-g`, jadi password tidak pernah dibaca dan macOS tidak meminta izin).

## Scan dan agent

- **Root bukan agent secara otomatis.** Root dihitung sebagai agent kalau ia folder global runtime, punya `agent.toml`, atau diberi `runtime`. Selain itu root adalah folder berisi agent (anak level 1). Contoh: `projects/AGENTS.md` adalah lapisan persona induk, bukan agent.
- Agent baru dibuat langsung di dalam root writable, karena scan hanya melihat root dan satu level di bawahnya.
- Manifest dua mode: **inline** (`agent.toml` di folder agent) atau **registry** (`<data_dir>/agents/<id>.toml`, untuk folder global yang read-only seperti `~/.claude`). Manifest diubah dengan `toml_edit`: komentar, urutan, dan key asing dipertahankan.
- Lapisan persona (global, folder induk) punya id berupa path absolut dan hanya bisa dibaca.
- Simpan sebagai salinan: `<nama>.copy.md`, `<nama>.copy-2.md`, dst.

## Skill

- Id skill = nama folder (di-slugify), unik di semua library lalu skill lokal (akhiran `-2` kalau bentrok).
- Frontmatter longgar: kalau YAML strict gagal tapi `name`/`description` masih terbaca per baris, hasilnya warning dengan saran, bukan error.
- Attach: Link = symlink relatif (seperti CLI `skills`), Copy = salinan dengan deteksi drift. Skill lokal (bukan dari library) tidak bisa di-detach.

## Settings

- `<data_dir>/settings.toml`, path boleh diawali `~/`. Default pertama kali: `~/.claude`, `~/.pi/agent`, dan `~/.agents/skills`, **semuanya read-only**; file env gateway `~/.config/agesk-gateway/env`; 20 versi backup per file.
- Root/library yang tidak ada dilewati dengan peringatan, bukan error. Settings yang tidak bisa diterapkan tidak disimpan.

## State service dan perubahan dari luar

- `LocalService` menyimpan hasil scan sebagai snapshot immutable (`Arc<State>`). Pembaca mengambil snapshot lalu melepas lock seketika; penulis diserialkan oleh mutex terpisah dan memasang snapshot baru setelah membangunnya di luar lock. Rescan yang lambat tidak memblokir pembacaan.
- Isi persona selalu dibaca dari disk, jadi simpan persona tidak memicu rescan.
- **File watcher** (`agesk_service::watch`, FSEvents lewat `notify`): app mengawasi root, library, dan registry; event dikumpulkan (debounce 400 ms, maksimal 2 dtk), lalu rescan senyap. Noise dibuang sebelum dikumpulkan: log sesi dan cache runtime (`projects/`, `sessions/`, `todos/`, …), `.git`, `node_modules`, `target`, dan file temp agesk. Persona/`SKILL.md` yang terbuka di-reload otomatis bila tidak ada draft; bila ada draft, draft dipertahankan dan konflik ditangani saat simpan. Watcher hanya berjalan di app, tidak di test headless.

## UI

- Form (New agent, Adopt, Edit agent, New skill) tampil di panel detail, bukan overlay.
- **Open in Terminal**: service menyusun perintah (`agesk_core::launch`, flag dicocokkan dengan `claude --help` dan `pi --help`) dan menulis `<data_dir>/launch/<id>.command`; app membukanya dengan `open`, jadi jalan di aplikasi terminal default pengguna tanpa izin Automation. Semua argumen di-quote untuk shell; nama agent hanya muncul di komentar dan banner yang di-quote. Skrip ini file sementara milik agesk, jadi tidak di-backup ke `history/`. `model` di manifest hanya terpakai lewat jalur ini (runtime sendiri tidak membaca `agent.toml`).
- **UI menjelaskan dirinya sendiri.** Setiap tombol atau fitur yang tidak tersedia disertai alasannya, di tempat yang sama, beserta satu aksi untuk mengubahnya (misalnya "Change in Settings"). Badge punya tooltip berisi arti statusnya. Mode baca-saja saat pertama dibuka diumumkan lewat banner. Notifikasi berhasil hilang sendiri setelah 6 detik; pesan error tetap sampai ditutup. Bahasa UI: Inggris.
- Riwayat persona: daftar backup dan diff baris terhadap teks di editor. **Load into Editor** memuat versi lama sebagai draft; disk baru berubah setelah ⌘S, yang juga mem-backup teks yang diganti (jadi restore bisa dibatalkan).
- Edit agent: `name`, `workdir` (relatif, tanpa `..`), dan `model` (provider, id, thinking).
- **Model picker** (popover nsh-base) dipakai wizard dan Edit…. Katalog di `<data_dir>/models.toml` (bukan di kode), jadi model baru tidak butuh build ulang; isi default: model Anthropic untuk Claude Code dan Pi. Level thinking per runtime (Claude Code: low–max; Pi: off–xhigh; runtime lain: semua). Untuk Pi, provider dan model dari `~/.pi/agent/models.json` ikut ditampilkan; dari file itu hanya `providers.<nama>` dan `models[].id`/`name` yang dibaca. *Default* = tidak menulis `model` ke manifest. Ikon provider berupa monogram huruf, bukan logo merek. Channel diedit di tab Channels; id, runtime, dan mode penyimpanan tidak berubah setelah adopsi.
