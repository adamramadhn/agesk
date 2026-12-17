# Memakai `agesk-gateway`

`agesk-gateway` menjalankan agent agesk (Pi dan Claude Code) di balik channel chat. Saat ini channel yang tersedia adalah **Telegram**, plus mode `chat` di terminal untuk mencoba agent. Rencana lengkap ada di [`GATEWAY_PLAN.md`](GATEWAY_PLAN.md); tipe lintas proses di [`PROTOCOL.md`](PROTOCOL.md).

## Build

```sh
cargo build --release -p agesk-gateway   # target/release/agesk-gateway
```

Hanya crate ini yang boleh memakai tokio. `scripts/check-deps.sh` memastikan `agesk-protocol`, `agesk-core`, dan `agesk-service` tetap bebas tokio dan nsh.

## Config

`~/.config/agesk-gateway/gateway.toml` (contoh lengkap: [`crates/agesk-gateway/gateway.example.toml`](../crates/agesk-gateway/gateway.example.toml)):

```toml
[[roots]]
path = "~/agents"          # selalu read-only bagi gateway

[claude]
permission_mode = "acceptEdits"
allowed_tools = []

[limits]
max_sessions = 4           # giliran yang berjalan bersamaan
idle_minutes = 30          # proses runtime yang menganggur ditutup
```

Kalau file ini tidak ada dan gateway jalan di Mac, gateway membaca settings app agesk (`~/Library/Application Support/dev.agesk.app/settings.toml`) secara read-only. Gateway hanya memanggil method baca `LocalService`.

| Path | Isi |
|---|---|
| `~/.config/agesk-gateway/env` | `NAMA=nilai`, **chmod 600** (gateway menolak file yang bisa dibaca user lain). Manifest merujuknya sebagai `env:NAMA`. |
| `~/.local/state/agesk-gateway/gateway.sqlite` | Percakapan, sesi, pesan yang sudah diproses, offset Telegram (chmod 600). |
| `~/.local/state/agesk-gateway/pi/<agent>/` | File sesi Pi (`--session-dir`). Sesi Claude disimpan Claude Code sendiri. |

## Perintah

| Perintah | Fungsi |
|---|---|
| `agesk-gateway check` | Daftar agent, model, binding, status secret (nama saja), versi `claude`/`pi`, dan flag yang dibutuhkan. |
| `agesk-gateway chat <agent> [--new]` | Chat di terminal. Melanjutkan sesi terakhir kecuali diberi `--new`. Ctrl-C menghentikan giliran, Ctrl-D keluar. |
| `agesk-gateway run` | Melayani semua agent dengan binding Telegram aktif. `SIGHUP` memuat ulang agent; `SIGTERM` berhenti. |

`--config <path>` memakai config lain. `AGESK_GATEWAY_DEBUG=1` mencetak baris perintah runtime dan stderr-nya.

Slash command (terminal dan Telegram): `/new`, `/sessions`, `/compact [instruksi]`, `/stop`, `/model`, `/thinking`, `/status`, `/help`.

**Pilihan, bukan ketikan.** `/sessions` (atau `/switch` tanpa argumen) menampilkan sesi percakapan ini: di Telegram berupa tombol per sesi plus *New session*, di terminal berupa daftar (`/switch <nomor>`).

**Model dan effort.** `/model` tanpa argumen menampilkan pilihan model. Di Telegram pilihannya berupa tombol; setelah model dipilih, muncul tombol effort. Di terminal tampil daftar bernomor, lalu pilih dengan `/model <nomor>`. `/thinking` tanpa argumen hanya menampilkan pilihan effort. `/model <id>`, `/model default`, `/thinking <level>`, dan `/thinking default` juga bisa langsung diketik.

| Runtime | Daftar model | Daftar effort | Disimpan di |
|---|---|---|---|
| Pi | `get_available_models` dari Pi (model yang terkonfigurasi) | `get_available_thinking_levels` (sesuai model aktif) | transkrip sesi Pi. RPC tidak mengubah `~/.pi/agent/settings.json`. |
| Claude Code | katalog `models.toml` agesk, plus *Default* (model akun OAuth) | `low`–`max`, plus *default* | SQLite gateway, per percakapan; tetap ada setelah restart | Pesan yang dikirim saat agent sedang menjawab diantrikan dan dikirim setelah giliran selesai.

## Runtime

- **Pi**: `pi --mode rpc --session-dir <state>/pi/<agent>` di folder agent. Sesi lama dibuka lagi dengan `--session <file>`.
- **Claude Code**: `claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --permission-mode <mode>`, plus `--session-id <uuid>` untuk sesi baru atau `--resume <uuid>` untuk sesi lanjutan. `/stop` mengirim `control_request` interrupt.
- `model` kosong di manifest berarti memakai model aktif runtime (login Pi dan OAuth Claude yang sudah ada). Kalau `model` diisi, flag disusun oleh `agesk_core::launch`, sama seperti *Open in Terminal*. Gateway tidak menyimpan API key model.
- Claude Code headless tidak bisa meminta izin. Dengan `acceptEdits`, tool di luar izin (misalnya Bash, atau baca file di luar folder agent) ditolak kecuali didaftarkan di `allowed_tools`. Dialog extension Pi dijawab *cancelled*.

## Telegram

1. Buat bot baru di BotFather, khusus untuk agent ini. Bot milik pi-gateway jangan dipakai.
2. Tulis tokennya sendiri ke file env (`TELEGRAM_BOT_TOKEN_<AGENT>=...`), lalu `chmod 600`.
3. Di app agesk, tab **Channels**: tambahkan Telegram dengan `bot_token = env:TELEGRAM_BOT_TOKEN_<AGENT>`, isi `allowed_user_ids` dengan id Telegram Anda (angka), lalu aktifkan.
4. `agesk-gateway check`, lalu `agesk-gateway run`.

Aturan:

- Hanya user di `allowed_user_ids` yang dilayani. Daftar kosong berarti bot tidak dijalankan. Pesan dari user lain hanya dicatat di log (id user, tanpa isi pesan).
- Grup diabaikan kecuali `allow_groups = true`. Di grup, setiap user punya percakapannya sendiri.
- Jawaban di-stream dengan mengedit satu pesan sekitar 1× per detik dan dipecah per 4096 karakter. Pemakaian tool hanya ditampilkan sebagai nama tool.
- **Berdampingan dengan pi-gateway**: gateway tidak pernah memanggil `setWebhook` atau `deleteWebhook`. Kalau `getUpdates` dijawab 409, bot itu dimatikan dan alasannya dicatat di log; bot lain tetap jalan.
- Satu token yang dipakai lebih dari satu agent tidak dijalankan untuk agent mana pun.
