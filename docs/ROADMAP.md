# Roadmap setelah MVP

Urutan kasar. Semua tipe yang dibutuhkan lintas proses sudah ada di `agesk-protocol` (lihat [`PROTOCOL.md`](PROTOCOL.md)). Keputusan yang sudah diambil ada di [`DECISIONS.md`](DECISIONS.md).

## Sudah dikerjakan setelah MVP

- File watcher (FSEvents): perubahan dari luar memicu rescan senyap; persona/`SKILL.md` yang terbuka di-reload bila tidak ada draft.
- Riwayat persona di UI: daftar backup, diff terhadap editor, Load into Editor.
- Status `keychain:` dari keberadaan item di Keychain Mac ini.
- Edit `name`/`model`/`workdir` manifest dari UI (tombol **Edit…** di header agent).
- Model picker (provider/model + thinking per runtime) dari `models.toml` yang bisa diedit, plus `models.json` Pi.
- Open in Terminal: menjalankan `claude`/`pi` di folder agent dengan model dari manifest.
- Snapshot state service (pembaca tidak diblokir rescan/tulis).
- Tab Files memberi tahu bila daftar terpotong (batas 400 entri).
- Ukuran window awal dari `nsh.json` `"window"` (1240×800, minimal 900×560) dan posisi terakhir dipulihkan.
- CI macOS untuk `agesk-app` (clippy + test headless) di `main`.
- `agesk-gateway` G1–G4 ([`GATEWAY.md`](GATEWAY.md)): `check`, `chat` di terminal, runner Pi (`--mode rpc`) dan Claude Code (`stream-json`), sesi di SQLite, Telegram (long polling, allowlist, streaming edit).

## Masih terbuka

- **Distribusi**: app ditandatangani ad hoc (`--sign -`), jadi hanya jalan di Mac yang membangunnya. Untuk dibagikan: sertifikat Developer ID, notarization (`notarytool`), dan mekanisme update.
- Memasang `agesk.app` ke `/Applications` dan memilih root asli yang boleh writable (menunggu keputusan pengguna; disarankan mulai dari satu folder proyek).
- Riwayat untuk `SKILL.md` dan manifest di UI (backup-nya sudah disimpan; UI baru untuk persona).

## 1. `agesk-gateway` (Rust, di VPS dan/atau Mac)

- Trait `Channel`:
  - `TelegramChannel`: **satu bot per agent** (validasi token ganda sudah ada di `agesk-core`). Slash command dipetakan ke `Command` (`/new`, `/sessions`, `/switch`, `/compact`, `/stop`, `/model`, `/thinking`, `/status`).
  - `NativeChannel`: WebSocket `/v1/ws` + HTTP `/v1/...` lewat HTTPS `tailscale serve`, token per client (registry client di gateway, bukan di manifest).
- Trait `Runner`:
  - `PiRunner`: `pi --mode rpc --session-dir …` (JSONL lewat stdio). Sudah ada.
  - `ClaudeRunner`: `claude -p` stream-json dua arah. Sudah ada.
- Routing sesi dengan SQLite, key = `ConversationKey` (bentuk string). Idempotensi lewat `client_msg_id`.
- Referensi `env:` di-resolve dari file env gateway (default `~/.config/agesk-gateway/env`), yang sama dengan yang dicek GUI.
- Endpoint admin untuk `RemoteService` (DTO `AgeskService` apa adanya).
- **Import pi-gateway**: saran binding dari config pi-gateway (`.pi-gateway/config.yaml`), setelah lokasinya diketahui. Ditunda dari MVP.

## 2. `agesk-chat`

Client nsh (macOS dulu, lalu Android) yang memakai `agesk-protocol`: daftar agent (`ListAgents`/`SwitchAgent`), streaming `OutboundEvent`, kirim ulang pesan yang belum di-`Ack`.

## 3. `RemoteService` untuk GUI

Implementasi kedua `AgeskService` yang memanggil endpoint admin gateway dengan HTTP client blocking; UI tidak berubah (service diinjeksi lewat context).

## 4. Lain-lain

- Sinkronisasi Mac ↔ VPS (git/rsync lewat Tailscale).
- Command palette (`⌘K`).
- Tab subagent Claude Code (`.claude/agents/`) dan prompt template Pi (`prompts/`) yang bisa diedit (MVP: lihat lewat Files).
- `RemoteService` dan watcher: `watch_paths()` mengembalikan kosong untuk service jarak jauh; perubahan di gateway perlu dikirim lewat event dari gateway.
