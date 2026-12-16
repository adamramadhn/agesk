# Runtime Adapters

Tabel path default tiap adapter. Diverifikasi 16 Des 2026 terhadap docs resmi dan struktur mesin pengembang (read-only, hanya nama file; isi file secret tidak dibuka). Semua path di sini adalah **default** dan bisa di-override lewat TOML adapter.

Runtime yang didukung: **Claude Code**, **Pi**, **generic**. Runtime lain di luar cakupan.

Legenda kolom "Akses":
- **edit**: agesk boleh menulis (dengan backup + atomic write).
- **lihat**: ditampilkan read-only (sudah diredaksi bila perlu).
- **nama**: hanya nama file yang ditampilkan; isinya tidak pernah dibaca.

## Claude Code (v2.1.x)

| Jenis | Global (`~/.claude/`) | Project (`<workdir>/`) | Akses |
|---|---|---|---|
| Persona | `CLAUDE.md` | `CLAUDE.md`, `.claude/CLAUDE.md`, `CLAUDE.local.md` | edit |
| Import persona | Baris `@path` di dalam persona | sama | lihat (diikuti hanya untuk ditampilkan) |
| Skill | `skills/<name>/SKILL.md` | `.claude/skills/<name>/SKILL.md` | edit / link |
| Subagent | `agents/*.md` | `.claude/agents/*.md` | lihat (MVP) |
| Config | `settings.json` | `.claude/settings.json`, `.claude/settings.local.json` | lihat, **redaksi** (`env` dan key sensitif) |
| Lainnya | `projects/`, `sessions/`, `history.jsonl`, `todos/`, `statsig/`, `shell-snapshots/`, … | — | diabaikan |

Catatan: pada instalasi yang memakai CLI `skills`, isi `~/.claude/skills/` berupa **symlink relatif ke `../../.agents/skills/<name>`**.

## Pi (v1.5.x, `@earendil-works/pi-coding-agent`)

Sumber: `docs/configuration.md` dan `docs/skills.md` dari paket Pi yang terpasang.

| Jenis | Global (`~/.pi/agent/`) | Project | Akses |
|---|---|---|---|
| Persona | `AGENTS.override.md` > `AGENTS.md` > `AGENTS.MD` > `CLAUDE.md` > `CLAUDE.MD` (satu yang dipakai per direktori) | `AGENTS.md` dkk. di workdir **dan setiap parent-nya** | edit (file di workdir); lapisan parent = lihat |
| System prompt | `SYSTEM.md` (pengganti), `APPEND_SYSTEM.md` (tambahan) | `.pi/SYSTEM.md`, `.pi/APPEND_SYSTEM.md` (menang atas global) | edit |
| Skill | `skills/` (rekursif) | `.pi/skills/` | edit / link |
| Skill bersama | `~/.agents/skills/` | `.agents/skills/` (dicari naik sampai root repo) | link (Library) |
| Prompt template | `prompts/` | `.pi/prompts/` | lihat (MVP) |
| Extension / theme | `extensions/`, `themes/` | `.pi/extensions/`, `.pi/themes/` | lihat |
| Config | `settings.json`, `mcp.json`, `keybindings.json` | `.pi/settings.json`, `.pi/mcp.json` | lihat, redaksi |
| Config model | `models.json` | — | lihat, **redaksi** (`apiKey`) |
| Secret | `auth.json`, `auth.json.*` | — | **nama** |
| Lainnya | `sessions/`, `npm/`, `bin/`, `mcp-cache.json`, `mcp-oauth/`, `*.tmp` | — | diabaikan; `mcp-oauth/` = nama |

Aturan skill di Pi: nama `[a-z0-9-]`, tidak boleh diawali/diakhiri/berisi dua tanda hubung berturut-turut, panjang ≤ 64; description ≤ 1024 dan wajib. Nama yang berbeda dari folder tidak membuat Pi menolak skill (agesk: warning). Kalau ada nama bentrok, yang pertama ditemukan dipakai.

Gateway nanti: `pi --mode rpc --no-session` (JSONL lewat stdio, satu objek per baris LF).

## Generic

| Jenis | Path | Akses |
|---|---|---|
| Persona | `persona.md` | edit |
| Skill | `skills/<name>/SKILL.md` | edit / link |

## Skill Library: `~/.agents/skills/`

- Dikelola CLI `skills`, dengan lock file `~/.agents/.skill-lock.json` (key level atas: `version`, `skills`, `dismissed`).
- Skill yang tercatat di `skills` milik lock file = **managed externally**: hanya boleh di-link/unlink, tidak boleh diedit, dipindah, atau dihapus oleh agesk.
- Attach default memakai **symlink relatif**, dengan format yang sama seperti yang dibuat CLI `skills` (`../../.agents/skills/<name>` dari `~/.claude/skills/`).
- Tool di luar root yang terdaftar mungkin juga me-link ke Library. Menghapus skill dari Library selalu disertai peringatan.

## Pola deteksi (`detect`)

| Adapter | Folder dianggap cocok bila ada salah satu |
|---|---|
| claude-code | `CLAUDE.md`, `.claude/` |
| pi | `AGENTS.md`, `.pi/`, atau folder itu adalah agent dir Pi (`settings.json` + `auth.json`/`models.json`) |
| generic | `persona.md` |

Folder root yang didaftarkan **tidak** dideteksi sebagai agent kecuali ia folder global runtime, punya `agent.toml`, atau root-nya diberi `runtime`. Agent dicari di root itu sendiri (dengan syarat tadi) dan di anak level 1 yang tidak tersembunyi. Symlink yang keluar dari root diabaikan.

Kalau satu folder cocok dengan lebih dari satu adapter (misalnya project yang punya `CLAUDE.md` dan `.pi/`), adapter dipilih dari `runtime` di manifest. Kalau belum ada manifest, pengguna memilih saat Adopt.

## Validasi frontmatter `SKILL.md`

| Kondisi | Severity |
|---|---|
| Tidak ada blok `---` | error (`skill_no_frontmatter`) |
| Bukan YAML, dan `name` + `description` tidak terbaca per baris | error (`skill_frontmatter_parse`) |
| Bukan YAML strict tapi terbaca per baris (mis. `description` tanpa kutip berisi `": "`) | warning (`skill_frontmatter_parse`): Pi melewati file seperti ini |
| `name` kosong atau bukan kebab-case ≤ 64 | error (`skill_name_invalid`) |
| `name` ≠ nama folder | warning (`skill_name_folder_mismatch`) |
| `description` kosong / > 1024 karakter | error |
| Nama sama di folder berbeda (setelah canonicalize) | warning (`skill_duplicate`) |
