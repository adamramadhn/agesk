# Analisis Setup Prompt v2: Agesk

Tanggal: 16 Des 2026. Semua pemeriksaan bersifat read-only. Yang diperiksa: mesin ini, docs nsh.dev, docs Pi lokal, dan struktur `~/.claude`, `~/.pi`, serta `~/.agents`. Isi file secret tidak dibaca. Yang dilihat hanya nama file dan nama key di config.

## 1. Kondisi mesin

| Item | Temuan | Dampak |
|---|---|---|
| Hardware | Mac Apple Silicon dengan RAM dan disk terbatas | Build Rust + nsh (sekitar 60 crate untuk build pertama) cukup berat. Batasi `CARGO_BUILD_JOBS`, pantau ukuran `target/`. |
| OS | macOS 14+ | Sesuai syarat nsh. |
| Xcode | Xcode.app terpasang | Prasyarat macOS nsh terpenuhi. |
| Rust | **Belum terpasang** (tidak ada `cargo`, `rustc`, `~/.rustup`) | Milestone 0 harus mulai dari `rustup`. |
| nsh | **Belum terpasang** | Bisa lewat install script atau `brew install longbridge/tap/nsh`. |
| Runtime | `pi` 1.5.x (`@earendil-works/pi-coding-agent`), `claude` 2.1.x | Path adapter diverifikasi terhadap versi-versi ini (lihat §3). |
| pi-gateway | **Tidak ditemukan** `.pi-gateway/` di home (kedalaman 5) | Fitur "Import pi-gateway" belum punya data nyata. Perlu path dari kamu, atau fitur ini ditunda. |

## 2. Verifikasi API nsh (dari docs nsh.dev)

Asumsi di prompt **sebagian besar benar**:

| Asumsi prompt | Status | Catatan |
|---|---|---|
| App Rust murni (`nsh init --template rust`) | ✅ | Tanpa QuickJS. `nsh.json` berisi `"rust"`, `"root"`, `"theme"`, `"appearance"`. |
| Workspace banyak crate | ⚠️ Sebagian | `"rust"` bisa berupa daftar crate. Crate non-nsh cukup jadi path dependency. Yang **belum terverifikasi**: apakah nsh nyaman dengan Cargo workspace di root (lokasi `target/`, resolusi versi). Cek di M0. |
| `nsh_core::data_dir()` | ✅ | Mengembalikan `Option<PathBuf>`. `None` di headless test kalau path tidak dikonfigurasi. Ini penting untuk desain test. |
| `background` / `blocking` / `spawn` | ✅ disebut | Nama persis dan signature `background`/`blocking` hanya disebut sekilas di `docs/rust.md`. Verifikasi di template. |
| Dialog folder, Reveal in Finder, Trash | ✅ | `pick_paths(OpenDialog::folders())`, `reveal_path`, `open_path`, `move_to_trash` dari `nsh_core`, semuanya async. |
| Akses filesystem dari Rust | ✅ | Kode Rust berjalan dengan *trust* app, jadi `std::fs` bisa dipakai. Capability `fs.*` hanya berlaku untuk layer TSX. |
| Editor markdown | ✅ | `nsh_base::editor()` dengan `.language("markdown")`, dilengkapi find/replace dan diagnostics. Ada juga `RichEditor`, tapi editor teks biasa lebih cocok karena file harus tetap byte-identik. |
| Tiga panel / sidebar | ✅ | `h_resizable()`, `Tree`, `List`, `DataTable`, `Command` (Cmd+K). |
| Shortcut / menu aplikasi | ✅ | `set_application_menu` di `nsh/desktop`. |
| Test headless | ✅ | `nsh_testing::Headless::start(EngineConfig::new(Root::of::<App>()))`, plus `press`, `type_text`, `wait_for`. |
| Kematangan | ⚠️ | Crate `nsh-engine`/`nsh-testing` masih **0.1**, CLI sekitar 0.9. Binary belum di-sign. API bisa berubah, jadi **pin versi nsh** dan catat di NSH_NOTES. |

## 3. Verifikasi path adapter (mesin ini + docs resmi)

### Pi (docs lokal `configuration.md`, `skills.md`)
- Agent dir global: `~/.pi/agent/`. Persona: `AGENTS.override.md` > `AGENTS.md` > `CLAUDE.md`. Ada juga `SYSTEM.md` (mengganti prompt dasar) dan `APPEND_SYSTEM.md`.
- Project: `.pi/SYSTEM.md`, `.pi/APPEND_SYSTEM.md`, `.pi/skills/`, `.pi/prompts/`, `.pi/extensions/`, `.pi/settings.json`. **`AGENTS.md` project ada di workdir**, bukan di `.pi/`.
- **Context file dicari mulai dari workdir naik ke semua parent.** Artinya persona efektif berlapis.
- Skill: `~/.pi/agent/skills/`, `.pi/skills/`, **`~/.agents/skills/`, dan `.agents/skills/`** (dicari naik sampai root repo). Dicari secara rekursif. Nama ≤ 64 karakter dan ≤ 1024 untuk description. Nama sama dengan folder tidak diwajibkan, tapi dianjurkan.
- Mode gateway: `pi --mode rpc` (JSONL lewat stdio). Sudah terkonfirmasi untuk `PiRpcRunner`.

### Claude Code
- Persona: `CLAUDE.md`, `.claude/CLAUDE.md`, `CLAUDE.local.md`, plus `~/.claude/CLAUDE.md` global. Mendukung `@import`.
- Skill: `~/.claude/skills/` dan `.claude/skills/`. Subagent: `.claude/agents/*.md`.
- `~/.claude/settings.json` punya key **`env`**, yang bisa berisi token. Tampilan Config wajib meredaksi nilainya.


### Temuan terpenting: Skill Library sudah ada
`~/.agents/skills/` dikelola CLI `skills` lewat `~/.agents/.skill-lock.json`. Dari folder ini ada **symlink relatif** di `~/.claude/skills` (juga dipakai tool lain di luar cakupan), dan Pi membacanya langsung.

Kalau Agesk membuat Library terpisah, akan ada dua sumber kebenaran untuk skill. Usulan:
- Jadikan `~/.agents/skills` **Library default**.
- Skill yang tercatat di `.skill-lock.json` diberi label "managed by skills CLI". Agesk hanya boleh me-link/unlink skill seperti itu, tidak boleh mengedit atau menghapusnya.
- Attach memakai **symlink relatif**, mengikuti konvensi yang sudah ada.

## 4. Masalah desain di prompt v2 dan perbaikannya

### A. Model "Agent = folder + agent.toml" tidak cocok dengan agent global
Agent yang benar-benar kamu pakai berbasis direktori global (`~/.claude`, `~/.pi/agent`). Menaruh `agent.toml` atau `.agesk/history` di dalam folder-folder itu berarti mengotori direktori runtime, dan updater runtime bisa saja menghapus atau mengubahnya.
**Perbaikan:** manifest punya dua mode penyimpanan:
- `inline`: `agent.toml` disimpan di folder agent, untuk agent per-project.
- `registry`: manifest disimpan di `data_dir()/agents/<id>.toml` dan menunjuk ke folder runtime, untuk agent global.

Backup juga disimpan di `data_dir()/history/` dengan kunci hash path, bukan di dalam root. Alasannya: supaya tidak ikut ter-commit ke git dan tidak mengotori runtime.

### B. Atomic write merusak symlink
Pola `CLAUDE.md -> AGENTS.md` umum dipakai, dan skill hasil attach memang berupa symlink. Kalau file sementara langsung di-rename ke path symlink, symlink itu tergantikan file biasa.
**Perbaikan:** resolve symlink ke target aslinya dulu. Pastikan target masih di dalam root terdaftar, lalu tulis atomik di lokasi target. Pertahankan permission (banyak file di sini ber-mode `600`). Pakai `fsync` sebelum rename.

### C. Round-trip TOML menghapus komentar dan field asing
Kalau `agent.toml` di-serialize ulang lewat `serde`, komentar dan key yang tidak dikenal ikut hilang padahal file ini diedit manual juga.
**Perbaikan:** tulis dengan `toml_edit` (yang menjaga format), dan simpan field yang tidak dikenal (`#[serde(flatten)] extra`). Test M7 harus memastikan komentar dan key asing tetap ada.

### D. Deteksi secret dengan denylist nama file tidak cukup
Secret juga muncul di dalam file config biasa: `settings.json` → `env` dan `models.json` → `apiKey`.
**Perbaikan:**
- Tampilkan isi file hanya untuk ekstensi yang ada di allowlist.
- Redaksi nilai yang key-nya cocok `(?i)token|key|secret|password|auth|cookie|credential`.
- Perluas denylist: `.env*`, `auth.json`, `*cred*`, `*secret*`, `*.pem`, `*.key`, `*.db*`, `sessions/`, `mcp-oauth/`, `pairing/`.
- Jangan pernah mengikuti symlink ke luar root saat scan.

### E. Status resolve `env:NAMA` di GUI menyesatkan
App GUI yang dibuka dari Finder tidak mewarisi env shell, dan gateway nanti jalan di VPS dengan env-nya sendiri. Akibatnya status "tidak ter-resolve" di GUI hampir selalu salah.
**Perbaikan:** resolve terhadap sumber yang dideklarasikan, yaitu file env milik gateway (mis. `~/.config/agesk-gateway/env`). Yang diperiksa hanya **keberadaan nama key**, tidak pernah nilainya. Kalau sumber itu tidak ada, status ditampilkan sebagai "tidak bisa dicek di mesin ini", bukan merah.

### F. `agesk-protocol` belum cukup sebagai kontrak jaringan
- DTO milik `AgeskService` (`AgentSummary`, `SkillIssue`, dan lainnya) serta tipe error harus **ada di `agesk-protocol`** dan bisa di-serialize. Tanpa itu `RemoteService` tidak mungkin dibuat.
- Format string `ConversationKey` dengan pemisah `:` rusak kalau id mengandung `:`. Gunakan struct JSON, dan untuk bentuk string pakai percent-encoding.
- Tambahkan envelope `{ "v": 1, "type": ..., ... }` (`#[serde(tag = "type")]`), aturan untuk variant yang tidak dikenal, serta event `Ack { client_msg_id, turn }` dan `TurnStarted`.
- Tambahkan `Command::ListAgents` dan `Command::SwitchAgent`, karena satu chat bisa saja berganti agent.
- `model.id = ""` lebih tepat ditulis `Option<String>`.

### G. Trait `AgeskService` sync atau async
Async fn di trait belum dyn-safe, sementara `agesk-service` tidak boleh bergantung ke nsh atau tokio.
**Rekomendasi:** trait tetap **sync** (`Send + Sync`). `agesk-app` membungkus setiap panggilan dengan `blocking` milik nsh. `RemoteService` nanti bisa memakai HTTP client blocking (mis. `ureq`). Keputusan final diambil di M0 setelah signature `blocking` diverifikasi.
Service juga diinjeksi ke UI lewat **context nsh** (`Arc<dyn AgeskService>`), supaya test headless bisa memakai `LocalService` di atas tempdir. Ini perlu karena `data_dir()` bernilai `None` di headless.

### H. Validasi channel yang belum ada
- Dua agent aktif yang memakai referensi `bot_token` yang sama akan bentrok saat polling Telegram. Tolak kondisi ini saat validasi.
- `allowed_user_ids` bertipe `i64`. Kalau `allowed_user_ids` kosong padahal channel `enabled = true`, tampilkan peringatan.

### I. Lain-lain
- Validasi skill dibuat konkret: nama `^[a-z0-9]+(-[a-z0-9]+)*$` dengan panjang ≤ 64, description wajib dengan panjang ≤ 1024 (spesifikasi Agent Skills dan Pi). Ketidakcocokan nama dengan folder cukup jadi **warning**, bukan error. Duplikat dicek setelah canonicalize path, karena symlink yang sama bisa terlihat dua kali.
- Persona efektif Pi berlapis. Tab Persona sebaiknya menampilkan lapisan global, parent, dan project secara read-only, dengan satu lapisan yang bisa diedit.
- Belum ada file watcher. Agent bisa menulis ke `CLAUDE.md` saat app terbuka; deteksi konflik lewat rev menangani itu saat save. Watcher dijadwalkan pasca-MVP.

## 5. Keputusan (dijawab 16 Des 2026)

1. Library = `~/.agents/skills`: **ya**.
2. Manifest agent global di `data_dir()` (mode `registry`): **ya**.
3. Telegram: **satu bot per agent** (rekomendasi diterima). Alasannya: identitas bot jelas per agent, routing tanpa state tambahan, gangguan di satu bot tidak memengaruhi bot lain, dan sesuai pola pi-gateway. Opsi bot bersama tetap bisa ditambah lewat `Command::SwitchAgent`.
4. pi-gateway: lokasi belum diketahui, jadi **Import ditunda** ke roadmap.
5. Hermes: **dihapus dari cakupan** (tanpa adapter, scan, atau dependensi).
6. Nama: **agesk**. Repo GitHub private.
