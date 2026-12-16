# Setup Prompt v3: Agesk (macOS GUI, Rust + Native Shell)

> Simpan file ini sebagai `PROMPT.md` di root repo baru, lalu suruh coding agent membacanya.
> `agesk` hanya nama kerja (calon modul Seneschal).
> Perubahan dari v2 ada di bagian akhir ("Changelog v3"). Bukti dan alasannya ada di `ANALYSIS.md`.

---

## Keputusan yang sudah diambil (16 Des 2026)

1. Skill Library default = `~/.agents/skills` (dikelola CLI `skills`).
2. Manifest agent global disimpan di `data_dir()` (mode `registry`), bukan di dalam direktori runtime.
3. Telegram: satu bot per agent.
4. Import pi-gateway ditunda (lokasi config belum diketahui).
5. Hermes **tidak didukung sama sekali**: tidak ada adapter, tidak ada scan, tidak ada dependensi.
6. Nama proyek: **agesk**.

---

## 0. Ringkasan tugas

Bangun **MVP aplikasi desktop macOS dalam Rust murni** dengan **Native Shell (nsh)** (https://nsh.dev), tanpa TSX/QuickJS. Aplikasi ini mengelola agent AI: persona, skill, file konteks, dan *channel binding* (lewat mana agent bisa diajak bicara).

MVP hanya **mengelola file dan konfigurasi**: belum ada agent yang dijalankan dan belum ada chat. Meski begitu, arsitekturnya **wajib siap** untuk dua tahap berikutnya:

1. **`agesk-gateway`**: daemon Rust pengganti pi-gateway (Python). Daemon ini menghubungkan agent ke banyak channel: **Telegram** dan **aplikasi chat buatan sendiri**.
2. **`agesk-chat`**: client chat nsh (macOS dulu, lalu Android) yang memakai crate protokol yang sama.

Tujuan akhirnya **full Rust end-to-end**: GUI, gateway, dan client memakai tipe data dari satu crate.

---

## 1. Aturan kerja

1. **Jangan menebak API nsh.** Framework ini baru, dan crate-nya masih versi 0.1. Sebelum menulis kode UI, baca:
   - Indeks: https://nsh.dev/llms.txt (setiap halaman tersedia juga dalam bentuk `.md`)
   - Wajib dibaca: `docs/installation.md`, `docs/getting-started.md`, `docs/rust.md`, `docs/project-structure.md`, `docs/cli.md`, `docs/macos.md`, `docs/reactivity.md`, `docs/lists.md`, `docs/forms-and-keyboard.md`, `docs/navigation.md`, `docs/testing-and-trace.md`, `modules/nsh-desktop.md`, `modules/nsh-base.md`, `elements/editor.md`, `elements/resizable.md`, `elements/tree.md`, `docs/sandbox-and-capabilities.md`.
   - Alternatif: MCP server docs nsh di `https://mcp.nsh.dev`.
   - Cocokkan dengan kode hasil `nsh init --template rust`. Kalau docs dan template berbeda, **ikuti template** dan catat perbedaannya.
2. Tulis `docs/NSH_NOTES.md` **sebelum** milestone 1. Isinya:
   - versi `nsh` yang di-pin dan versi crate `nsh-*`;
   - cara membuat komponen dan signal, cara memakai context, list/tree, editor, dialog file, `reveal_path`/`move_to_trash`, menu aplikasi dan shortcut;
   - nama dan signature persis `spawn`/`background`/`blocking`;
   - cara headless test menyuntikkan dependensi.
3. Selama development, **pakai `fixtures/`**. Folder agent asli (`~/.claude`, `~/.pi`, `~/.agents`) hanya boleh di-scan **read-only** sampai saya memberi izin menulis. **Jangan membuka isi file secret** walaupun read-only (lihat §6 "Keamanan data").
4. Kerjakan per milestone. Di setiap milestone: tulis kode, test lulus, commit kecil, lalu kirim laporan singkat. Catat yang tertunda di `docs/PENDING.md`.
5. Kalau ada keputusan yang tidak bisa dibatalkan atau yang menyentuh data asli, **berhenti dan tanya saya**.
6. Mesin build: Mac Apple Silicon dengan RAM dan disk terbatas. Set `CARGO_BUILD_JOBS=4`, laporkan ukuran `target/` di setiap milestone, dan jangan menambah dependensi berat tanpa alasan.

---

## 2. Konteks pengguna

- Satu pengguna, kerja solo, banyak proyek sekaligus.
- Target MVP: **macOS di Mac** (nsh butuh macOS 14+). Xcode sudah terpasang. **Rust dan nsh belum terpasang.**
- Ada VPS headless yang terhubung lewat Tailscale; nanti `agesk-gateway` jalan di sana. GUI tidak jalan di VPS.
- Runtime agent yang didukung: **Claude Code CLI** dan **Pi** (pi.dev, saat ini v1.5.x). Runtime lain di luar dua ini (dan `generic`) berada di luar cakupan. Jangan menambahkan adapter, scan, atau dependensi untuk runtime lain.
- Skill dikelola terpusat di **`~/.agents/skills/`** lewat CLI `skills` (`~/.agents/.skill-lock.json`). Dari folder itu ada symlink relatif ke `~/.claude/skills/` (dan mungkin ke tool lain di luar cakupan), dan Pi membacanya langsung. Agesk **harus hidup berdampingan** dengan pengaturan ini, tidak boleh menggantikannya.
- Prinsip: sederhana, minim dependensi, self-hosted, dan semua data berupa file biasa yang bisa diedit manual atau di-commit ke git.

---

## 3. Arsitektur (wajib)

```
agesk/                      # cargo workspace
├─ crates/
│  ├─ agesk-protocol/   # SEMUA tipe yang melintasi batas service/jaringan: DTO, error, pesan channel. TANPA nsh, TANPA IO.
│  ├─ agesk-core/       # domain: manifest, adapter runtime, scan, skill, fsops, secret-policy. TANPA nsh.
│  ├─ agesk-service/    # trait AgeskService + LocalService (akses disk langsung). TANPA nsh.
│  └─ agesk-app/        # UI nsh macOS. Hanya bergantung ke agesk-service + agesk-protocol.
├─ nsh.json            # "rust": "crates/agesk-app" (verifikasi di M0)
├─ fixtures/  templates/
└─ docs/  NSH_NOTES.md  PENDING.md  ROADMAP.md  PROTOCOL.md  ADAPTERS.md
# Nanti (BUKAN MVP): crates/agesk-gateway, crates/agesk-chat
```

### Aturan dependensi

- `agesk-protocol`, `agesk-core`, dan `agesk-service` **tidak boleh** bergantung ke `nsh-*`, tokio, atau apa pun yang spesifik platform. Tambahkan test/skrip `scripts/check-deps.sh` yang menjalankan `cargo tree -e normal -p <crate>` dan gagal kalau ada `nsh` atau `tokio`.
- `agesk-app` **tidak boleh** mengakses filesystem secara langsung. Satu-satunya pengecualian adalah dialog/reveal/trash milik nsh, yang hanya menerima path dari service. Semua akses lain harus lewat `AgeskService`.
- Service diinjeksi ke UI lewat **context nsh** sebagai `Arc<dyn AgeskService>`. Dengan begitu, test headless bisa menyuntikkan `LocalService` di atas tempdir (ingat: `data_dir()` bernilai `None` di headless), dan nanti `RemoteService` bisa dipasang tanpa mengubah UI.

```rust
// agesk-service. Tipe argumen/hasil didefinisikan di agesk-protocol.
pub trait AgeskService: Send + Sync {
    fn list_agents(&self) -> Result<Vec<AgentSummary>, AgeskError>;
    fn get_agent(&self, id: &AgentId) -> Result<AgentDetail, AgeskError>;
    fn read_persona(&self, id: &AgentId, file: &PersonaFileId) -> Result<PersonaDoc, AgeskError>;
    fn save_persona(&self, id: &AgentId, file: &PersonaFileId, text: &str, expected_rev: Rev) -> Result<Rev, AgeskError>;
    fn list_skills(&self) -> Result<Vec<SkillSummary>, AgeskError>;
    fn validate_skill(&self, id: &SkillId) -> Result<Vec<SkillIssue>, AgeskError>;
    fn attach_skill(&self, agent: &AgentId, skill: &SkillId, mode: AttachMode) -> Result<(), AgeskError>;
    fn detach_skill(&self, agent: &AgentId, skill: &SkillId) -> Result<(), AgeskError>;
    fn create_agent(&self, req: CreateAgentRequest) -> Result<AgentId, AgeskError>;
    fn adopt_agent(&self, req: AdoptRequest) -> Result<AgentId, AgeskError>;
    fn set_channels(&self, id: &AgentId, ch: Vec<ChannelBinding>, expected_rev: Rev) -> Result<Rev, AgeskError>;
    fn read_config(&self, id: &AgentId, file: &ConfigFileId) -> Result<RedactedDoc, AgeskError>; // sudah diredaksi
    fn rescan(&self) -> Result<ScanReport, AgeskError>;
}
```

- **Trait sync** adalah default yang direkomendasikan. `agesk-app` memanggilnya di dalam `blocking` milik nsh; `RemoteService` nanti bisa memakai HTTP client blocking. Kalau setelah membaca docs ternyata async lebih tepat, jelaskan alasannya di NSH_NOTES. Perhatikan bahwa async fn di trait tidak dyn-safe.
- `AgeskError` adalah enum serializable dengan kode stabil, misalnya `NotFound`, `Conflict { current_rev }`, `OutsideRoot`, `ReadOnly`, `Invalid(Vec<Issue>)`, `Io { path, cause }`.
- `Rev` = hash (blake3/sha256) dari isi file. Fungsinya mencegah satu perubahan menimpa perubahan lain secara diam-diam, karena nanti ada beberapa client (GUI, gateway, editor manual, dan agent itu sendiri).

---

## 4. Model domain

**Filesystem adalah sumber kebenaran.** Aplikasi hanya menyimpan pengaturan, registry, dan backup miliknya sendiri di `nsh_core::data_dir()`. Path ini diteruskan ke `LocalService` saat start.

### Manifest agent: dua mode penyimpanan

| Mode | Lokasi | Untuk |
|---|---|---|
| `inline` | `<folder-agent>/agent.toml` | Agent per-project (folder dengan `CLAUDE.md`, `AGENTS.md`, `.pi/`, dll.) |
| `registry` | `<data_dir>/agents/<id>.toml`, dengan `path = "..."` | Agent global (`~/.claude`, `~/.pi/agent`). **Jangan menaruh file Agesk di dalam direktori runtime.** |

```toml
schema = 1
id = "research"                 # kebab-case, unik di semua root
name = "Research Agent"
runtime = "pi"                  # "claude-code" | "pi" | "generic"
path = "~/projects/research"   # hanya untuk mode registry; mode inline = folder file ini
workdir = "."                   # cwd saat runtime dijalankan (oleh gateway nanti), relatif ke path
persona = ["AGENTS.md"]         # opsional; default dari adapter
model = { provider = "anthropic", id = "claude-sonnet-5-5", thinking = "medium" }  # opsional, semua field Option

[[channels]]
kind = "telegram"
enabled = false
bot_token = "env:TELEGRAM_BOT_TOKEN_RESEARCH"   # REFERENSI saja
allowed_user_ids = [123456789]                  # i64
allow_groups = false

[[channels]]
kind = "native"
enabled = true
allowed_clients = ["my-macbook", "my-android"]
```

- Penulisan memakai **`toml_edit`** supaya komentar, urutan, dan key yang tidak dikenal tetap terjaga. Struct domain menyimpan field asing di `#[serde(flatten)] extra`.
- Kalau agent belum punya manifest, adapter **membuat manifest sementara di memori**. Manifest baru ditulis setelah pengguna menekan "Adopt". Saat itu pengguna memilih mode `inline` atau `registry`; defaultnya `registry` untuk direktori global.
- **Secret tidak pernah ditulis ke manifest.** Yang disimpan hanya referensi `env:NAMA` (nanti bisa ditambah `keychain:nama`).
- **Status resolve secret**: GUI yang dibuka dari Finder tidak mewarisi env shell, dan gateway jalan di mesin lain. Karena itu resolve dilakukan terhadap **file env gateway yang dideklarasikan di Settings** (default `~/.config/agesk-gateway/env`), dan yang dicek **hanya keberadaan nama key-nya**. Nilai tidak pernah dibaca ke memori UI atau ditampilkan. Status yang mungkin: `ada` / `tidak ada` / `tidak bisa dicek di mesin ini`.
- **Import pi-gateway: DITUNDA** (bukan MVP). Lokasi config pi-gateway belum diketahui. Fitur ini dicatat di `docs/PENDING.md` dan baru dikerjakan setelah lokasinya jelas.
- **Telegram: satu bot per agent.** Setiap agent dengan channel Telegram punya bot token sendiri (dibuat lewat BotFather). Konsekuensinya:
  - Validasi menolak dua agent `enabled` yang memakai referensi `bot_token` yang sama, karena satu token hanya bisa di-poll oleh satu proses.
  - Kebutuhan "satu bot memilih agent lewat `/agent`" bisa ditambahkan nanti tanpa mengubah skema: `Command::SwitchAgent` sudah ada di protokol.

### Entitas

| Entitas | Bentuk |
|---|---|
| Root | Folder yang didaftarkan untuk di-scan, masing-masing punya adapter default dan flag `writable`. |
| Agent | Folder + manifest (`inline` atau `registry`, atau sementara). |
| Persona | Satu atau lebih file markdown. Untuk Pi, tampilkan juga **lapisan efektif** (global → parent → project) secara read-only. |
| Skill | Folder berisi `SKILL.md` (YAML frontmatter `name`, `description`, field lain opsional) dan file pendukung. |
| Skill Library | Default **`~/.agents/skills/`**. Skill yang tercatat di `.skill-lock.json` = *managed externally*: hanya boleh di-link/unlink, tidak boleh diedit atau dihapus. Library tambahan bisa didaftarkan. |
| ChannelBinding | Entri `[[channels]]`: `telegram`, `native`, dan nanti `discord`, `slack`, `webhook`. Kind yang tidak dikenal tetap dipertahankan (`Other`). |

### Adapter runtime (diverifikasi 16 Des 2026; konfirmasi ulang di M0, tulis ke `docs/ADAPTERS.md`)

Semua path bisa di-override lewat TOML adapter, tidak boleh di-hardcode.

- **Claude Code** (v2.1.x)
  - Persona: `CLAUDE.md`, `.claude/CLAUDE.md`, `CLAUDE.local.md`. Global: `~/.claude/CLAUDE.md`. Ikuti `@import` hanya untuk ditampilkan.
  - Skill: `.claude/skills/<name>/SKILL.md`, `~/.claude/skills/`.
  - Subagent: `.claude/agents/*.md`. Config: `.claude/settings.json`, `settings.local.json`. `settings.json` punya `env`, **redaksi**.
- **Pi** (v1.5.x)
  - Global `~/.pi/agent/`: `AGENTS.override.md` > `AGENTS.md` > `CLAUDE.md`, plus `SYSTEM.md`, `APPEND_SYSTEM.md`, `skills/`, `prompts/`, `extensions/`, `themes/`, `settings.json`, `models.json` (redaksi), `mcp.json`. `auth.json` = **secret**.
  - Project: `AGENTS.md` di workdir (context file dicari dari workdir naik ke parent), `.pi/SYSTEM.md`, `.pi/APPEND_SYSTEM.md`, `.pi/skills/`, `.pi/prompts/`, `.pi/extensions/`, `.pi/settings.json`.
  - Skill juga dibaca dari `~/.agents/skills/` dan `.agents/skills/` (rekursif).
  - Gateway nanti: `pi --mode rpc` (JSONL lewat stdio).
- **Generic**: `persona.md` + `skills/`.

```rust
pub trait RuntimeAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    fn detect(&self, dir: &Path) -> bool;
    fn persona_files(&self, agent: &Path) -> Vec<PathBuf>;
    fn effective_persona_layers(&self, agent: &Path) -> Vec<PathBuf>; // read-only, mis. lapisan parent di Pi
    fn skills_dirs(&self, agent: &Path) -> Vec<PathBuf>;              // bisa lebih dari satu
    fn config_files(&self, agent: &Path) -> Vec<PathBuf>;
    fn scaffold(&self, agent: &Path, tpl: &AgentTemplate) -> Result<()>;
    // Untuk agesk-gateway, BELUM diimplementasikan:
    // fn launch_spec(&self, manifest: &AgentManifest) -> LaunchSpec;
}
```

---

## 5. `agesk-protocol`: kontrak untuk channel dan service

Crate ini didefinisikan **sekarang**. Telegram hanyalah salah satu channel; aplikasi buatan sendiri adalah channel kelas satu.

```rust
pub const PROTOCOL_VERSION: u16 = 1;

// Struct, bukan string mentah. Bentuk string untuk log/SQLite memakai percent-encoding per segmen:
// "telegram:12345::678", "native:my-macbook:main:". Karakter ':' di dalam id di-escape.
pub struct ConversationKey { pub channel: ChannelKind, pub chat: String, pub thread: Option<String>, pub user: Option<String> }

pub enum ChannelKind { Telegram, Native, Other(String) }   // serde sebagai string: "telegram", "native", "<lain>"

pub struct Envelope<T> { pub v: u16, #[serde(flatten)] pub body: T }   // semua pesan jaringan dibungkus

pub struct InboundMessage {      // dari channel ke gateway
    pub key: ConversationKey, pub agent: Option<AgentId>,   // None = pakai agent default conversation
    pub text: String, pub attachments: Vec<Attachment>,
    pub client_msg_id: String,                              // untuk idempotensi
}

#[serde(tag = "type")]
pub enum OutboundEvent {         // dari gateway ke channel (streaming)
    Ack { client_msg_id: String, turn: TurnId },
    TurnStarted { turn: TurnId, agent: AgentId },
    TextDelta { turn: TurnId, text: String },
    ToolActivity { turn: TurnId, tool: String },   // HANYA nama tool yang sudah disanitasi
    Final { turn: TurnId, text: String },
    Error { turn: Option<TurnId>, code: ErrorCode, message: String },
    Settled { turn: TurnId },
}

#[serde(tag = "type")]
pub enum Command {
    NewSession, ListSessions, Switch(SessionId), Compact(Option<String>),
    Stop, SetModel(String), SetThinking(ThinkingLevel), Status,
    ListAgents, SwitchAgent(AgentId),
}
```

- Isi crate ini juga mencakup **semua DTO dan error `AgeskService`** (`AgentSummary`, `AgentDetail`, `PersonaDoc`, `SkillSummary`, `SkillIssue`, `ChannelBinding`, `Rev`, `AgeskError`, …), supaya `RemoteService` nanti tinggal mengirimnya lewat jaringan.
- Serialisasi: `serde` + JSON. Semua tipe punya test round-trip. Aturan versi: field baru wajib `#[serde(default)]`; variant yang tidak dikenal di-decode menjadi `Unknown` atau error yang bisa ditangani, bukan panic.
- `docs/PROTOCOL.md` berisi contoh pesan, aturan versi, dan rencana transport `native`: **WebSocket (`/v1/ws`) + HTTP (`/v1/...`) lewat HTTPS `tailscale serve`, dengan token per client** (registry client disimpan di gateway, bukan di manifest). Transport baru dibangun di `agesk-gateway`.
- Sesi dirutekan berdasarkan `ConversationKey` dan disimpan di SQLite bersama id/file sesi runtime. Ini juga baru dibangun di `agesk-gateway`.

---

## 6. Fitur MVP (GUI macOS)

1. **Daftar agent**: sidebar berisi hasil scan root, dikelompokkan per runtime, dengan search/filter. Badge yang ditampilkan: "belum diadopsi", "read-only" (root tidak writable), dan "error" (manifest rusak, dengan pesan).
2. **Detail agent** (tab):
   - **Persona**: `nsh_base::editor()` dengan mode markdown. Ada indikator belum tersimpan, `Cmd+S` untuk menyimpan, dan dialog konflik kalau `rev` berubah (pilihan: muat ulang / timpa / simpan sebagai salinan). Lapisan persona efektif ditampilkan read-only.
   - **Skills**: daftar skill terpasang dengan asalnya (symlink ke Library / lokal / managed externally), tombol pasang/lepas dari Library, dan peringatan validasi.
   - **Channels**: form `[[channels]]` untuk Telegram dan Native (aktif/nonaktif, allowed user/client, referensi secret beserta status resolve). Di MVP **hanya menyimpan konfigurasi**.
   - **Files**: daftar file (file secret hanya ditampilkan namanya), dengan tombol Reveal in Finder dan Open.
   - **Config**: tampilan read-only file config runtime yang **sudah diredaksi**.
3. **Skill Library**:
   - Buat skill dari template.
   - Validasi: frontmatter YAML valid; `name` cocok `^[a-z0-9]+(-[a-z0-9]+)*$` dengan panjang ≤ 64; `description` wajib dengan panjang ≤ 1024; nama berbeda dari folder = *warning*; duplikat nama dihitung setelah canonicalize (symlink yang sama tidak dihitung dua kali).
   - Pasang via **symlink relatif** (default, mengikuti konvensi `~/.agents/skills`) atau **copy**.
   - Deteksi *drift* untuk hasil copy lewat hash isi folder.
   - Tampilkan agent mana saja yang memakai skill tersebut.
   - Skill managed externally: read-only, dengan petunjuk "update lewat `skills` CLI".
   - Menghapus skill dari Library selalu disertai peringatan bahwa tool di luar root yang terdaftar mungkin masih me-link-nya.
4. **Wizard agent baru**: isi nama, runtime, template persona, skill, dan channel awal, lalu scaffold folder + manifest.
5. **Adopt/Import**: buat manifest untuk folder yang sudah ada (pilih mode inline/registry), dan salin skill lokal ke Library (copy, bukan move).
6. **Settings**: root dan adapter-nya (plus flag writable), Library, file env gateway untuk status secret, dan editor eksternal. Settings disimpan di `data_dir()/settings.toml`.

### Keamanan data (wajib)

- **Batas tulis:** hanya di dalam root yang `writable` dan di `data_dir()`. Canonicalize setiap path dan tolak traversal. Saat scan, **jangan ikuti symlink ke luar root** (cukup tampilkan targetnya).
- **Atomic write yang aman untuk symlink:**
  - Kalau target adalah symlink, resolve dulu ke file aslinya dan pastikan file asli itu masih di dalam root writable.
  - Tulis ke file sementara di direktori yang sama, `fsync`, lalu rename.
  - Pertahankan permission asli (banyak file ber-mode `600`).
- **Backup** sebelum menimpa persona, SKILL.md, atau manifest: simpan di `data_dir()/history/<hash-path>/<timestamp>`, bukan di dalam root, supaya tidak ikut ter-commit dan tidak mengotori direktori runtime. Simpan N versi terakhir (N bisa diatur, default 20).
- Hapus berarti **move to trash** (`move_to_trash`), selalu dengan konfirmasi.
- **Kebijakan secret** (di `agesk-core::secret_policy`, ada test-nya):
  - Denylist path: `.env*`, `auth.json*`, `*cred*`, `*secret*`, `*token*`, `*.pem`, `*.key`, `*.db*`, `sessions/`, `mcp-oauth/`, `pairing/`, `.pi-gateway/config.yaml`. File seperti ini hanya ditampilkan namanya.
  - Isi file ditampilkan hanya untuk allowlist ekstensi teks (`.md`, `.toml`, `.json`, `.yaml`, `.yml`, `.txt`).
  - Redaksi nilai yang key-nya cocok `(?i)(token|key|secret|password|passwd|auth|cookie|credential|bearer)` di JSON/YAML/TOML. Termasuk `env` di `settings.json`, dan `apiKey` di `models.json`.
- Semua IO disk berjalan di luar UI thread (`blocking`/`background` nsh).

### UI/UX

- Tampilan native macOS. Light/dark mengikuti sistem, warna diambil dari `theme()`.
- Tiga panel (`h_resizable`): Sidebar (Agents / Skill Library / Settings), List, Detail.
- Shortcut lewat menu aplikasi: `Cmd+N`, `Cmd+S`, `Cmd+F`, `Cmd+R` (rescan), `Cmd+K` (command palette, opsional).
- Empty state yang jelas, dan pesan error yang menyebut path serta penyebabnya.

---

## 7. Milestone MVP

| # | Isi | Selesai bila |
|---|---|---|
| 0 | Install Rust (`rustup`) dan nsh (`brew install longbridge/tap/nsh` atau install script, **pin versinya**). Jalankan `nsh init agesk --template rust`, ubah jadi workspace (`"rust": "crates/agesk-app"`), lalu `nsh run --target macos`. Baca docs dan tulis `NSH_NOTES.md`. Verifikasi path adapter (read-only, tanpa membuka file secret) dan tulis `ADAPTERS.md`. | Window kosong muncul. Saya sudah menyetujui NSH_NOTES, ADAPTERS, dan keputusan sync/async. |
| 1 | `agesk-protocol`: semua tipe di §5 + DTO/error service, test round-trip serde, `PROTOCOL.md`. | `cargo test -p agesk-protocol` hijau, dan `check-deps.sh` lulus. |
| 2 | `agesk-core`: manifest (dua mode, `toml_edit`), adapter, scan, skill parse + validasi, fsops (atomic + aman untuk symlink + backup), secret_policy, fixtures (termasuk symlink, file `600`, dan file secret dummy). | Test mencakup manifest rusak, frontmatter rusak, duplikat lewat symlink, persona symlink, konflik rev, traversal ditolak, dan redaksi. |
| 3 | `agesk-service`: trait + `LocalService`. | Semua operasi teruji di atas fixtures (tempdir). |
| 4 | UI read-only: sidebar, daftar, detail (Persona/Skills/Files/Config), service diinjeksi lewat context. | Fixtures bisa ditelusuri. Reveal in Finder berfungsi. Config tampil sudah diredaksi. |
| 5 | Edit persona: backup, atomic save, dialog konflik. | Test headless `nsh_testing` dengan `LocalService` di tempdir: edit, simpan, file berubah, backup ada, konflik terdeteksi. |
| 6 | Skill Library lengkap (create, validasi, attach/detach symlink relatif/copy, drift, managed externally). | Skenario end-to-end di fixtures (termasuk `.skill-lock.json` dummy) lulus. |
| 7 | Tab Channels (+ validasi token ganda), wizard, Adopt/Import, Settings. | Manifest hasil GUI bisa di-parse ulang **dengan komentar dan key asing tetap utuh**. |
| 8 | `nsh package --target macos` dan README. | App terpasang di Mac. Baru setelah ini root asli boleh ditulis, dengan izin saya, dimulai dari satu agent project (bukan direktori global). |

---

## 8. Roadmap setelah MVP (tulis ke `docs/ROADMAP.md`, JANGAN dikerjakan sekarang)

1. **`agesk-gateway`** (Rust, jalan di VPS dan/atau Mac):
   - Trait `Channel`: `TelegramChannel` (satu bot per agent) dan `NativeChannel` (WebSocket).
   - Import saran binding dari config pi-gateway, setelah lokasinya diketahui.
   - Trait `Runner`: `PiRpcRunner` (`pi --mode rpc`, JSONL) dan `ClaudeCodeRunner` (`claude -p --output-format stream-json`; verifikasi flag di versi terpasang).
   - Routing sesi pakai SQLite, dengan key = `ConversationKey`. File env gateway dipakai untuk menyelesaikan referensi `env:`.
   - Endpoint admin untuk `RemoteService`.
2. **`agesk-chat`**: client nsh (macOS, lalu Android) yang memakai `agesk-protocol`.
3. `RemoteService` untuk GUI.
4. File watcher (agent sering menulis ke persona-nya sendiri), sinkronisasi Mac ↔ VPS (git/rsync lewat Tailscale), diff riwayat persona.

---

## 9. Laporan akhir yang saya harapkan

- Fitur yang sudah jadi dan cara menjalankannya.
- Asumsi yang diambil, dan keputusan yang masih perlu saya ambil.
- Isi terbaru `docs/PENDING.md`, `docs/ROADMAP.md`, `docs/PROTOCOL.md`, dan `docs/ADAPTERS.md`.
- Keterbatasan nsh yang ditemukan (API yang belum ada, bug, workaround) beserta versi nsh yang dipakai.

---

## Changelog v3 (dari v2)

- Skill Library default memakai `~/.agents/skills` (`skills` CLI) dan menghormati `.skill-lock.json`; attach memakai symlink relatif.
- Manifest punya dua mode, `inline` dan `registry`, supaya direktori runtime global tidak dikotori. Backup dipindah ke `data_dir()`.
- Atomic write dibuat aman untuk symlink dan menjaga permission. Manifest ditulis dengan `toml_edit`.
- Kebijakan secret diperkuat: allowlist untuk tampilan isi, redaksi key sensitif, denylist diperluas.
- Status `env:` di-resolve terhadap file env gateway, bukan env proses GUI.
- `agesk-protocol` sekarang memuat DTO/error service, envelope versi, `Ack`/`TurnStarted`, `ListAgents`/`SwitchAgent`, dan escaping `ConversationKey`.
- Service diinjeksi lewat context nsh; trait sync dipakai sebagai default.
- Path adapter Pi dan Claude Code dikoreksi berdasarkan docs dan mesin. Hermes dihapus sepenuhnya dari cakupan.
- Validasi skill dibuat konkret (64/1024 karakter, nama tidak sama dengan folder = warning, dedupe setelah canonicalize).
- Validasi token Telegram ganda ditambahkan; Telegram memakai satu bot per agent.
- Import pi-gateway dipindah ke roadmap.
- Nama proyek menjadi agesk (crate `agesk-*`).
- Batasan build untuk mesin dengan RAM terbatas ditambahkan; versi nsh di-pin.
