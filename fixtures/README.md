# Fixtures

Folder agent palsu untuk test `agesk-core`/`agesk-service`. Test menyalinnya ke tempdir (symlink tetap symlink) sebelum dipakai, jadi isi di sini tidak pernah diubah.

Semua "secret" di sini palsu (`DUMMY_NOT_A_SECRET`, `sk-test-…`). Jangan menaruh nilai asli.

| Path | Untuk menguji |
|---|---|
| `home/.claude/` | Agent global Claude Code: `CLAUDE.md`, `settings.json` dengan `env` (redaksi), skill symlink ke library, skill lokal |
| `home/.pi/agent/` | Agent global Pi: `AGENTS.md`, `SYSTEM.md`, `models.json` (`apiKey`), `auth.json` (secret, nama saja) |
| `home/.agents/skills/` | Library + `.skill-lock.json`: skill valid, skill managed, frontmatter rusak, tanpa frontmatter, nama ≠ folder, duplikat nama |
| `projects/AGENTS.md` | Lapisan persona parent (Pi) |
| `projects/research/` | Pi dengan `agent.toml` inline (komentar + key asing), skill symlink, `.env` |
| `projects/webapp/` | Claude Code tanpa manifest (ephemeral), `CLAUDE.md -> AGENTS.md`, skill hasil copy yang sudah drift |
| `projects/broken/` | `agent.toml` rusak |
| `projects/plain/` | Generic (`persona.md`) |
| `projects/escape` | Symlink keluar root (harus diabaikan scan) |
| `projects/dangling-skill` | (dibuat di test) |
