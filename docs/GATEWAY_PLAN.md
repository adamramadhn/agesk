# Rencana: agent di VPS lewat `agesk-gateway`

Status: **G1–G4 selesai dan dicoba di Mac** (Desember 2026), termasuk Telegram dengan bot sungguhan, pemilih model/effort dan pemilih sesi. Berikutnya G5 (deploy VPS). Cara pakai: [`GATEWAY.md`](GATEWAY.md). Mengikuti [`ROADMAP.md`](ROADMAP.md) §1 dan [`PROTOCOL.md`](PROTOCOL.md), dengan keputusan pengguna (Desember 2026):

| Topik | Keputusan |
|---|---|
| Akses VPS | **Tailscale.** Tidak ada port yang dibuka ke internet. Telegram tetap jalan karena memakai long polling (koneksi keluar). |
| pi-gateway yang sudah ada | **Dibiarkan jalan.** agesk-gateway hidup berdampingan dan tidak boleh mengganggu bot milik pi-gateway. |
| File agent ke VPS | **Git repo.** Diedit di Mac dengan agesk, di-push, lalu VPS pull. |
| Runtime | **Pi dan Claude Code sekaligus.** |
| Login runtime | Memakai login yang sudah aktif di VPS: Pi dengan provider GLM (default di settings Pi), Claude Code dengan OAuth (`claude login`). Gateway **tidak** menyimpan API key model. |

## Kondisi sekarang

- Telegram **belum berfungsi**. agesk hanya menulis binding (`[[channels]] kind = "telegram"`) ke `agent.toml` dan memvalidasinya (satu bot per agent, `allowed_user_ids`). Belum ada proses yang memanggil Bot API atau menjalankan agent.
- Yang sudah siap dipakai gateway: tipe di `agesk-protocol` (`InboundMessage`, `OutboundEvent`, `Command`, `ConversationKey`, `ThinkingLevel`), parser manifest dan validasi di `agesk-core`, scan agent di `LocalService`, dan cek file env.

## Arsitektur

```
HP / Mac ──Telegram──► api.telegram.org ◄──long polling── agesk-gateway (VPS, systemd)
                                                            │  registry agent (scan repo git)
Mac (agesk.app) ──git push──► repo agent ──git pull──► VPS  │  router + SQLite (sesi)
                                                            ├─ PiRunner:     pi --mode rpc
                                                            └─ ClaudeRunner: claude -p (stream-json)
```

Crate baru `crates/agesk-gateway` (binary, boleh tokio; tiga crate non-UI tetap bebas tokio). Target utama Linux (VPS), tetap bisa jalan di macOS untuk dicoba.

### Komponen

1. **Config** `~/.config/agesk-gateway/gateway.toml`: root agent (folder repo git), path file env (default `~/.config/agesk-gateway/env`, chmod 600), path database, batas sesi paralel, mode izin Claude.
2. **Registry agent**: memakai `LocalService` (read-only, di `spawn_blocking`) untuk membaca agent, manifest, dan binding. Reload saat `SIGHUP`, saat perintah `/reload` dari admin, dan saat file berubah (watcher `notify` yang sama dengan app, backend inotify).
3. **Runner** (trait `Runner`: start/prompt/abort/new/compact/set_model/set_thinking/status, menghasilkan stream `OutboundEvent`):
   - `PiRunner`: satu proses `pi --mode rpc --session-dir <state>/pi/<agent>` per percakapan, dijalankan di folder agent. JSONL dengan pemisah LF saja, sesuai `docs/rpc.md` Pi. Pemetaan: `/new` → `new_session`, `/compact` → `compact`, `/stop` → `abort`, `/model` → `set_model`, `/thinking` → `set_thinking_level`, `/status` → `get_state`, `/sessions` + `/switch` → `switch_session`. Selesai satu giliran = event `agent_settled`.
   - `ClaudeRunner`: `claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages` dengan `--session-id <uuid>` (sesi baru) atau `--resume <uuid>` (lanjutan), di folder agent. Model/effort dari manifest bila ada; kalau kosong, pakai default runtime. Flag dicek ulang terhadap `claude --help` versi di VPS saat start (`agesk-gateway check`).
   - Model kosong di manifest berarti **pakai model aktif runtime** (GLM untuk Pi, akun OAuth untuk Claude), sama dengan pilihan *Default* di model picker.
   - Proses yang menganggur ditutup setelah N menit (stdin ditutup, lalu SIGTERM). Sesi tetap tersimpan, jadi pesan berikutnya me-resume.
4. **Router + SQLite** (`rusqlite` bundled): tabel percakapan (`ConversationKey` → agent, runtime, session id aktif), daftar sesi per percakapan, dan `update_id`/`client_msg_id` yang sudah diproses (idempotensi). Satu giliran berjalan per percakapan; pesan yang masuk saat agent sibuk diantrikan (Pi: `follow_up`).
5. **TelegramChannel** (HTTP langsung ke Bot API dengan `reqwest` + rustls, tanpa framework bot):
   - Satu task long polling per bot yang aktif (`getUpdates` dengan timeout 50 detik).
   - **Hanya** user di `allowed_user_ids` yang dilayani. Daftar kosong = tidak ada yang dilayani. Grup diabaikan kecuali `allow_groups = true`. Pesan dari orang lain tidak diteruskan ke agent, cukup dicatat di log (tanpa isi pesan).
   - Streaming: satu pesan dibuat lalu diperbarui dengan `editMessageText` maksimal sekitar 1× per detik, dipecah per 4096 karakter, plus `sendChatAction typing`. Pemberitahuan pemakaian tool dibuat singkat (nama tool saja).
   - `setMyCommands` untuk `/new /sessions /switch /compact /stop /model /thinking /status`.
   - **Hidup berdampingan dengan pi-gateway**: gateway tidak pernah memanggil `deleteWebhook` atau `setWebhook`. Kalau `getUpdates` dijawab 409 (bot sedang dipakai poller lain atau punya webhook), bot itu dimatikan di gateway dengan pesan log yang jelas ("token dipakai proses lain, kemungkinan pi-gateway"), dan bot lain tetap jalan. Jadi pakai bot baru (dari BotFather) untuk agent yang dilayani agesk.
6. **CLI `agesk-gateway`**:
   - `run`: menjalankan gateway.
   - `check`: daftar agent, binding, status secret (nama variabel saja), versi `claude`/`pi`, dan flag yang dibutuhkan.
   - `chat <agent>`: chat lewat terminal (SSH) untuk mencoba runner sebelum Telegram.

### Keamanan

- Siapa pun yang lolos allowlist bisa menyuruh agent menjalankan perintah di VPS dengan izin user Linux gateway. Karena itu:
  - Gateway berjalan sebagai **user Linux khusus** (misalnya `agesk`), bukan root dan bukan user utama Anda. `~/.claude` dan `~/.pi` milik user itu yang di-login.
  - `allowed_user_ids` wajib diisi untuk bot yang aktif (sudah divalidasi di agesk-core, akan diperketat: binding aktif tanpa user ditolak).
  - Claude Code headless tidak bisa meminta persetujuan tool. Mode izin dipilih per agent lewat config (lihat keputusan terbuka).
- Token bot hanya ada di file env VPS (chmod 600), dirujuk lewat `env:NAMA`. Tidak pernah masuk git, log, atau balasan.
- Log memakai redaksi `agesk-core` dan tidak menyimpan isi pesan secara default.

### Git dan sinkronisasi

- Root agent di VPS = clone repo git yang sama dengan di Mac (misalnya `~/agents`). Agent baru dibuat di Mac lewat agesk, di-commit dan di-push.
- Di VPS: `git pull --ff-only` dijalankan oleh systemd timer (misalnya tiap 2 menit) dan/atau perintah admin `/reload` di Telegram. Watcher gateway lalu memuat ulang registry.
- File yang ditulis agent di VPS (catatan, kode) **tidak** di-push otomatis. `.gitignore` di repo mengecualikan sesi dan state; keputusan auto-commit dari VPS ditunda.
- Di app Mac, status `env:` token bot akan tampil *Missing* karena token hanya ada di VPS. Ini wajar; nanti (`RemoteService`) status diambil dari gateway.

## Tahapan

| Fase | Isi | Hasil yang bisa dicoba |
|---|---|---|
| **G0. Persiapan VPS** (oleh Anda, dipandu) | Tailscale, user `agesk`, login `claude` dan `pi` (GLM) sebagai user itu, clone repo agent, file env berisi token bot baru, rustup atau binary hasil build. | `claude -p "hai"` dan `pi -p "hai"` jalan sebagai user `agesk`. |
| **G1. Kerangka gateway** ✅ | Crate `agesk-gateway`, `gateway.toml`, registry agent, `check`, CI build Linux. | `agesk-gateway check` di VPS menampilkan agent dan binding. |
| **G2. Runner** ✅ | `PiRunner` dan `ClaudeRunner`, mode `chat` di terminal, timeout dan penutupan proses. | Chat dengan agent Pi dan Claude lewat SSH, streaming, `/new`, `/stop`. |
| **G3. Sesi** ✅ | SQLite, resume setelah gateway restart, `/sessions`, `/switch`, idempotensi. | Restart gateway, percakapan lanjut. |
| **G4. Telegram** ✅ | Polling per bot, allowlist, streaming edit, slash command, penanganan 409 (pi-gateway). | Chat dengan agent dari HP lewat bot Telegram. |
| **G5. Deploy** (file siap: [`DEPLOY_VPS.md`](DEPLOY_VPS.md)) | Unit systemd (user `agesk`, restart otomatis), timer `git pull`, `docs/DEPLOY_VPS.md`, binary rilis (`x86_64`/`aarch64` Linux) dari CI. | Gateway hidup terus setelah reboot VPS. |
| **G6. Nanti** | `NativeChannel` (WebSocket lewat `tailscale serve`), endpoint admin, `RemoteService` di agesk.app, `agesk-chat`. | — |

Test: sesuai aturan proyek, test baru hanya dibuat bila diminta. Verifikasi tiap fase dilakukan manual (`check`, `chat`, bot sungguhan) plus clippy/fmt/check-deps.

## Catatan implementasi (G1–G4)

- Reload: `SIGHUP` (watcher file dan `/reload` admin belum ada).
- Sesi: `/switch` memakai nomor sesi dari `/sessions` (id baris SQLite, stabil). Judul sesi = awal pesan pertama, disimpan di database (chmod 600) dan hanya ditampilkan ke percakapan yang sama.
- Batas paralel `max_sessions` menghitung giliran yang sedang berjalan; proses yang menganggur ditutup setelah `idle_minutes`.
- Pesan yang masuk saat agent sibuk diantrikan di gateway untuk kedua runtime (bukan `follow_up` Pi), supaya perilakunya sama.

## Keputusan terbuka

1. **Mode izin Claude Code di VPS**: `--permission-mode acceptEdits` dengan daftar `--allowedTools` per agent (disarankan), atau `bypassPermissions` (bebas penuh, hanya aman di user/VM terisolasi).
2. ~~Arsitektur CPU VPS~~: `aarch64`, Ubuntu 26.04. Binary rilis dibangun untuk `aarch64` dan `x86_64`.
3. Nama repo agent dan apakah repo itu privat di GitHub (disarankan privat; persona bisa berisi info pribadi).
