# Roadmap setelah MVP

Urutan kasar. Tidak ada yang dikerjakan di MVP; semua tipe yang dibutuhkan lintas proses sudah ada di `agesk-protocol` (lihat [`PROTOCOL.md`](PROTOCOL.md)).

## 1. `agesk-gateway` (Rust, di VPS dan/atau Mac)

- Trait `Channel`:
  - `TelegramChannel`: **satu bot per agent** (validasi token ganda sudah ada di `agesk-core`). Slash command dipetakan ke `Command` (`/new`, `/sessions`, `/switch`, `/compact`, `/stop`, `/model`, `/thinking`, `/status`).
  - `NativeChannel`: WebSocket `/v1/ws` + HTTP `/v1/...` lewat HTTPS `tailscale serve`, token per client (registry client di gateway, bukan di manifest).
- Trait `Runner`:
  - `PiRpcRunner`: `pi --mode rpc --no-session` (JSONL lewat stdio).
  - `ClaudeCodeRunner`: `claude -p --output-format stream-json` (verifikasi flag di versi terpasang).
- Routing sesi dengan SQLite, key = `ConversationKey` (bentuk string). Idempotensi lewat `client_msg_id`.
- Referensi `env:` di-resolve dari file env gateway (default `~/.config/agesk-gateway/env`), yang sama dengan yang dicek GUI.
- Endpoint admin untuk `RemoteService` (DTO `AgeskService` apa adanya).
- **Import pi-gateway**: saran binding dari config pi-gateway (`.pi-gateway/config.yaml`), setelah lokasinya diketahui. Ditunda dari MVP.

## 2. `agesk-chat`

Client nsh (macOS dulu, lalu Android) yang memakai `agesk-protocol`: daftar agent (`ListAgents`/`SwitchAgent`), streaming `OutboundEvent`, kirim ulang pesan yang belum di-`Ack`.

## 3. `RemoteService` untuk GUI

Implementasi kedua `AgeskService` yang memanggil endpoint admin gateway dengan HTTP client blocking; UI tidak berubah (service diinjeksi lewat context).

## 4. Lain-lain

- File watcher: agent sering menulis ke persona-nya sendiri. Sementara ini: cek `rev` saat simpan + `⌘R`.
- Sinkronisasi Mac ↔ VPS (git/rsync lewat Tailscale).
- Diff dan restore riwayat persona dari UI (backup sudah disimpan di `<data_dir>/history`; service sudah punya `persona_versions`).
- Command palette (`⌘K`).
- Tab subagent Claude Code (`.claude/agents/`) dan prompt template Pi (`prompts/`) yang bisa diedit (MVP: lihat lewat Files).
- Status `keychain:` (MVP: "tidak bisa dicek di mesin ini").
- Edit `name`/`model`/`workdir` manifest dari UI (MVP: lewat file atau wizard).
