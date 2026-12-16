# agesk protocol

Kontrak data bersama untuk GUI (`agesk-app`), gateway (`agesk-gateway`, nanti), dan client chat (`agesk-chat`, nanti). Semua tipe ada di crate `agesk-protocol`. Crate ini tanpa IO, tanpa nsh, tanpa tokio; dependensinya hanya `serde` + `serde_json`.

Contoh JSON di dokumen ini dikunci oleh test *golden* di `crates/agesk-protocol/tests/roundtrip.rs`. Kalau formatnya berubah, test gagal.

## 1. Versi

```rust
pub const PROTOCOL_VERSION: u16 = 1;
```

- Setiap pesan jaringan dibungkus `Envelope<T>`, yaitu `{ "v": 1, ...isi pesan... }`. Field `v` wajib ada.
- Penerima hanya menerima `v == PROTOCOL_VERSION` (`Envelope::check_version`). Versi lain dibalas `Error { code: "unsupported_version" }`.
- **Perubahan yang boleh** tanpa menaikkan versi:
  - menambah field baru dengan nilai default (`#[serde(default)]`);
  - menambah variant baru pada enum yang punya `Unknown`. Penerima lama men-decode variant baru itu sebagai `Unknown` lalu mengabaikannya (event) atau menolaknya dengan rapi (command).
- **Perubahan yang wajib menaikkan versi**: mengganti nama atau tipe field, menghapus field, atau mengubah arti nilai yang sudah ada.

Enum yang toleran terhadap variant baru: `OutboundEvent`, `Command`, `ErrorCode`. Enum lain (`RuntimeKind`, `ThinkingLevel`, `ManifestStorage`, dan lainnya) ketat: nilai yang tidak dikenal adalah error.

## 2. Identitas dan referensi

| Tipe | Bentuk | Aturan |
|---|---|---|
| `AgentId`, `SkillId` | string | `^[a-z0-9]+(-[a-z0-9]+)*$`, maks. 64 karakter. Divalidasi saat deserialize. |
| `PersonaFileId`, `ConfigFileId` | string | Path relatif terhadap folder agent (`AGENTS.md`, `.claude/settings.json`). |
| `SessionId`, `TurnId` | string | Opaque, ditentukan gateway. |
| `Rev` | string | Hash isi file, dihitung oleh `agesk-core`. String kosong = file belum ada. |
| `SecretRef` | string | `env:NAMA` atau `keychain:nama`. **Selain itu ditolak**, supaya token yang ter-paste tidak pernah tersimpan. Pesan error tidak pernah mengulang input. |
| `ChannelKind` | string | `telegram`, `native`, atau nama lain (`[a-z0-9_-]`, maks. 32). |

### ConversationKey

Sebagai JSON, bentuknya objek:

```json
{ "channel": "telegram", "chat": "12345", "user": "678" }
```

Bentuk string (untuk log dan kunci SQLite) adalah `<channel>:<chat>:<thread>:<user>`. Segmen kosong berarti `None`. Karakter `%`, `:`, dan karakter kontrol di dalam segmen di-*percent-encode*:

| Key | String |
|---|---|
| Telegram, chat 12345, user 678 | `telegram:12345::678` |
| Native, client `my-macbook`, thread `main` | `native:my-macbook:main:` |
| Matrix, room `!room:example.org` | `matrix:!room%3Aexample.org::` |

`chat` wajib diisi. `thread`/`user` berisi string kosong diperlakukan sama dengan `None`.

## 3. Pesan channel ↔ gateway

### InboundMessage (channel → gateway)

```json
{
  "v": 1,
  "key": { "channel": "native", "chat": "my-macbook", "thread": "main" },
  "agent": "research",
  "text": "halo",
  "attachments": [{ "id": "a1", "name": "x.png", "mime": "image/png", "size": 42 }],
  "client_msg_id": "c-1"
}
```

- `agent` opsional. Kalau tidak ada, pesan diarahkan ke agent yang sedang terikat ke conversation itu (lihat `SwitchAgent`).
- `client_msg_id` dipilih oleh client. Kalau gateway menerima `client_msg_id` yang sama dua kali, pesan tidak diproses ulang; gateway cukup mengirim `Ack` lagi.
- Lampiran di-upload terpisah lebih dulu (`POST /v1/attachments`, nanti), lalu dirujuk lewat `id`.

### OutboundEvent (gateway → channel, streaming)

Urutan normal satu turn:

```
ack → turn_started → (text_delta | tool_activity)* → final → settled
```

Kalau terjadi error: `error` (bisa dengan atau tanpa `turn`), lalu `settled` untuk turn tersebut.

```json
{ "v": 1, "type": "ack", "client_msg_id": "c-1", "turn": "t1" }
{ "v": 1, "type": "turn_started", "turn": "t1", "agent": "research" }
{ "v": 1, "type": "text_delta", "turn": "t1", "text": "Ha" }
{ "v": 1, "type": "tool_activity", "turn": "t1", "tool": "read" }
{ "v": 1, "type": "final", "turn": "t1", "text": "Halo" }
{ "v": 1, "type": "error", "code": "agent_busy", "message": "busy" }
{ "v": 1, "type": "settled", "turn": "t1" }
```

- `tool_activity` **hanya berisi nama tool yang sudah disanitasi**: tanpa argumen, tanpa hasil, tanpa isi thinking.
- `ErrorCode`: `unauthorized`, `agent_not_found`, `agent_busy`, `invalid_command`, `runtime_failed`, `rate_limited`, `timeout`, `unsupported_version`, `internal`. Kode yang tidak dikenal di-decode sebagai `unknown`.

### Command (channel → gateway)

Perintah universal. Di Telegram muncul sebagai slash command; di `agesk-chat` sebagai menu.

| JSON | Telegram |
|---|---|
| `{ "type": "new_session" }` | `/new` |
| `{ "type": "list_sessions" }` | `/sessions` |
| `{ "type": "switch", "session": "s-2" }` | `/switch s-2` |
| `{ "type": "compact", "instructions": "keep the plan" }` | `/compact [instruksi]` |
| `{ "type": "stop" }` | `/stop` |
| `{ "type": "set_model", "model": "claude-sonnet-5-5" }` | `/model <id>` |
| `{ "type": "set_thinking", "level": "high" }` | `/thinking <level>` |
| `{ "type": "status" }` | `/status` |
| `{ "type": "list_agents" }` | `/agents` |
| `{ "type": "switch_agent", "agent": "research" }` | `/agent <id>` |

`ThinkingLevel`: `off`, `minimal`, `low`, `medium`, `high`, `xhigh`, `max`. Pi memakai `off` sampai `xhigh`; Claude Code memakai `low` sampai `max`. Gateway memetakan level ke yang didukung runtime tujuan.

Karena satu bot Telegram terikat ke satu agent, `list_agents`/`switch_agent` di Telegram baru berguna kalau nanti ada bot bersama. Di `agesk-chat`, perintah ini dipakai sejak awal.

## 4. Channel binding (manifest dan service)

Setiap `[[channels]]` di `agent.toml` sama dengan satu `ChannelBinding`. Nama kind ada di field `kind`.

```toml
[[channels]]
kind = "telegram"
enabled = false
bot_token = "env:TELEGRAM_BOT_TOKEN_RESEARCH"
allowed_user_ids = [123456789]
allow_groups = false

[[channels]]
kind = "native"
enabled = true
allowed_clients = ["my-macbook", "my-android"]
```

- **Telegram: satu bot per agent.** `bot_token` boleh kosong selama binding nonaktif. Dua agent aktif dengan `bot_token` yang sama ditolak oleh validasi `agesk-core` (`channel_token_shared`).
- Field yang tidak dikenal (misalnya `parse_mode`) dan kind yang tidak dikenal (misalnya `webhook`) **tetap disimpan apa adanya**. Test memastikan keduanya selamat saat round trip JSON maupun TOML.
- `allowed_clients` hanya berisi nama perangkat. Token per client disimpan di gateway, tidak di manifest.

## 5. Tipe service (`AgeskService`)

Semua argumen dan hasil `AgeskService` (§3 PROMPT) didefinisikan di `agesk-protocol::dto`, supaya `RemoteService` nanti tinggal mengirimnya sebagai JSON:

| Tipe | Isi |
|---|---|
| `AgentSummary` | id, nama, `RuntimeKind` (`claude-code` \| `pi` \| `generic`), path, `ManifestStorage` (`inline` \| `registry` \| `ephemeral`), `writable`, issues |
| `AgentDetail` | summary + workdir, model, file persona (bisa diedit) dan lapisan persona (read-only), skill terpasang, file config, file, channel, status secret, `manifest_rev` |
| `PersonaDoc` | teks + `rev` untuk `save_persona` |
| `SkillSummary` / `AttachedSkill` | sumber skill (`library`, dengan flag `managed_externally`, atau `agent`) dan cara pemasangan (`linked`, `copied` + drift, `local`, `broken`) |
| `RedactedDoc` | file config yang nilai sensitifnya sudah diganti, beserta daftar path yang diredaksi |
| `Issue` | `severity` (`warning` \| `error`), `code` stabil (`issue_code::*`), pesan, path |
| `CreateAgentRequest`, `AdoptRequest`, `ScanReport` | input wizard, input Adopt, hasil rescan |
| `Settings` (`RootSetting`, `LibrarySetting`) | isi `<data_dir>/settings.toml`: root + flag writable, library, file env gateway, jumlah backup, editor eksternal |
| `SkillDoc`, `CreateSkillRequest` | isi `SKILL.md` + rev + alasan read-only; input "New skill" |
| `PersonaTemplate`, `FileVersion` | template persona bawaan wizard; backup file di `<data_dir>/history` |

### AgeskError

Error dikirim sebagai objek dengan tag `code`:

```json
{ "code": "conflict", "path": "/p/AGENTS.md", "current_rev": "r2" }
```

Kode yang tersedia: `not_found`, `conflict`, `outside_root`, `read_only`, `invalid`, `secret`, `io`, `unsupported`, `internal`.

## 6. Rencana transport `native` (dibangun di `agesk-gateway`, BUKAN MVP)

- Gateway berjalan di VPS dan/atau Mac, dan **hanya** dapat diakses lewat Tailscale: `tailscale serve` memberi HTTPS di nama host tailnet. Port tidak dibuka ke internet.
- `GET /v1/ws` adalah WebSocket. Setiap frame teks berisi satu `Envelope` JSON.
  - Client → gateway: `InboundMessage` atau `Envelope<Command>` (dibedakan lewat field `type`; `InboundMessage` tidak punya `type`).
  - Gateway → client: `Envelope<OutboundEvent>`.
- Endpoint HTTP `/v1/...`: `POST /v1/attachments`, `GET /v1/sessions`, serta endpoint admin untuk `RemoteService` (`/v1/admin/agents`, …), yang memakai DTO di §5.
- Autentikasi memakai **token per client** (`Authorization: Bearer …`), diterbitkan oleh gateway dan disimpan di Keychain client. Nama client di token harus ada di `allowed_clients` milik agent tujuan.
- Sesi dirutekan berdasarkan `ConversationKey` (bentuk string) dan disimpan di SQLite bersama id/file sesi runtime: `pi --mode rpc` untuk Pi, `stream-json` untuk Claude Code.
- Kalau koneksi WebSocket putus, client menyambung ulang dan mengirim ulang pesan yang belum mendapat `Ack` dengan `client_msg_id` yang sama, sehingga pesan tidak diproses dua kali.
