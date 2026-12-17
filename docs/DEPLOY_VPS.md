# Deploy `agesk-gateway` ke VPS

Panduan G5 dari [`GATEWAY_PLAN.md`](GATEWAY_PLAN.md). Cara pakai gateway ada di [`GATEWAY.md`](GATEWAY.md).

Target yang dipakai di sini: Linux dengan systemd, `aarch64` atau `x86_64`, akses lewat Tailscale. Gateway hanya membuka koneksi keluar ke Telegram (long polling), jadi tidak ada port yang dibuka.

```
Mac: agesk.app ──git push──► repo agent (privat) ──git pull (timer)──► VPS: /home/agesk/agents
                                                                        agesk-gateway.service (User=agesk)
                                                                          ├─ claude -p  (OAuth user agesk)
                                                                          └─ pi --mode rpc (provider user agesk)
```

## Ringkasan file

| File di repo | Tujuan di VPS |
|---|---|
| binary rilis `agesk-gateway-<arch>-linux.tar.gz` | `/usr/local/bin/agesk-gateway` |
| `deploy/systemd/agesk-gateway.service` | `/etc/systemd/system/` |
| `deploy/systemd/agesk-agents-pull.service` dan `.timer` | `/etc/systemd/system/` |
| `deploy/agents-pull.sh` | `/usr/local/lib/agesk/agents-pull.sh` |
| `crates/agesk-gateway/gateway.example.toml` | contoh untuk `/home/agesk/.config/agesk-gateway/gateway.toml` |
| (tidak di repo) file env berisi token bot | `/home/agesk/.config/agesk-gateway/env`, chmod 600 |

## 1. Di Mac: repo agent

1. Jadikan root writable agesk (misalnya `~/Projects/agesk-agents`) sebuah repo git, lalu push ke repo **privat**, karena persona bisa berisi info pribadi. `.gitignore` minimal:
   ```gitignore
   .DS_Store
   .env
   .env.*
   **/.claude/settings.local.json
   **/.pi/sessions/
   ```
2. **Skill mode Link tidak ikut ke VPS.** Link adalah symlink relatif ke library di Mac (`~/.agents/skills`), jadi di VPS menjadi symlink menggantung. Untuk agent yang dijalankan di VPS, pasang skill dengan mode **Copy**, atau sinkronkan library yang sama ke VPS.
3. Di app agesk, status `env:` token bot tampil *Missing* karena token hanya ada di VPS. Itu wajar.

## 2. Di VPS: persiapan (sekali, sebagai root)

```sh
# User khusus: bukan root, bukan user utama.
useradd --create-home --shell /bin/bash agesk

# Login Claude Code (OAuth) sebagai agesk. Interaktif: buka URL-nya, tempel kodenya.
sudo -iu agesk claude          # lalu /login, lalu keluar

# Pi untuk agesk: pasang dengan cara yang sama seperti untuk root (pi di ~/.local/bin),
# lalu siapkan provider model (GLM/zai seperti di Mac) secara interaktif:
sudo -iu agesk pi              # /login atau konfigurasi provider, pilih model default
```

Cek dengan satu prompt kecil (ada biaya kecil):

```sh
sudo -iu agesk claude -p "balas: ok"
sudo -iu agesk pi -p "balas: ok"
```

Repo agent (deploy key read-only):

```sh
sudo -iu agesk ssh-keygen -t ed25519 -N "" -f /home/agesk/.ssh/agesk_agents
cat /home/agesk/.ssh/agesk_agents.pub   # tambahkan di GitHub: repo → Settings → Deploy keys (read-only)
sudo -iu agesk sh -c 'printf "Host github.com\n  IdentityFile ~/.ssh/agesk_agents\n  IdentitiesOnly yes\n" >> ~/.ssh/config && chmod 600 ~/.ssh/config'
sudo -iu agesk git clone git@github.com:<owner>/<repo-agent>.git /home/agesk/agents
```

## 3. Pasang gateway

```sh
ARCH=$(uname -m)                       # aarch64 atau x86_64
TAG=gateway-v0.1.0                     # rilis terbaru: github.com/adamramadhn/agesk/releases
BASE=https://github.com/adamramadhn/agesk/releases/download/$TAG
cd /tmp
curl -fLO "$BASE/agesk-gateway-$ARCH-linux.tar.gz"
curl -fLO "$BASE/agesk-gateway-$ARCH-linux.tar.gz.sha256"
sha256sum -c "agesk-gateway-$ARCH-linux.tar.gz.sha256"
tar xzf "agesk-gateway-$ARCH-linux.tar.gz"
cd "agesk-gateway-$ARCH-linux"

install -m 755 agesk-gateway /usr/local/bin/agesk-gateway
install -d -m 755 /usr/local/lib/agesk
install -m 755 deploy/agents-pull.sh /usr/local/lib/agesk/agents-pull.sh
install -m 644 deploy/systemd/agesk-gateway.service deploy/systemd/agesk-agents-pull.service \
  deploy/systemd/agesk-agents-pull.timer /etc/systemd/system/
```

Config milik `agesk`:

```sh
sudo -iu agesk sh -c 'umask 077 && mkdir -p ~/.config/agesk-gateway && touch ~/.config/agesk-gateway/env'
sudo -iu agesk tee /home/agesk/.config/agesk-gateway/gateway.toml >/dev/null <<'EOF'
[[roots]]
path = "~/agents"

[claude]
permission_mode = "acceptEdits"
allowed_tools = []

[limits]
max_sessions = 3
idle_minutes = 30
EOF
```

Token bot: **pemilik bot sendiri** yang mengisi `/home/agesk/.config/agesk-gateway/env` (satu baris `TELEGRAM_BOT_TOKEN_<AGENT>=...`, sesuai `env:` di `agent.toml`). Jangan ditempel di chat atau log. Setelah itu pastikan izinnya:

```sh
chown agesk:agesk /home/agesk/.config/agesk-gateway/env && chmod 600 /home/agesk/.config/agesk-gateway/env
```

## 4. Jalankan

```sh
sudo -iu agesk agesk-gateway check     # agent, binding, token "present", versi claude/pi, flag ok
systemctl daemon-reload
systemctl enable --now agesk-gateway.service agesk-agents-pull.timer
journalctl -u agesk-gateway -f         # "polling as @<bot>"
```

**Satu bot hanya boleh punya satu poller.** Kalau bot yang sama masih dijalankan di Mac (`agesk-gateway run`), matikan dulu yang di Mac. Kalau tidak, salah satu gateway mendapat 409 lalu mematikan bot itu.

## Operasional

| Kebutuhan | Perintah |
|---|---|
| Status dan log | `systemctl status agesk-gateway`, `journalctl -u agesk-gateway -n 100` |
| Muat ulang agent setelah edit manual | `systemctl reload agesk-gateway` (SIGHUP) |
| Tarik repo agent sekarang | `systemctl start agesk-agents-pull.service` |
| Update binary | unduh rilis baru (langkah 3), `install -m 755 … /usr/local/bin/`, lalu `systemctl restart agesk-gateway` |
| Berhenti | `systemctl disable --now agesk-gateway agesk-agents-pull.timer` |

Catatan:

- Reload (termasuk setelah `git pull` yang membawa perubahan) menghentikan jawaban yang sedang berjalan. Sesi tetap tersimpan, jadi pesan berikutnya melanjutkan percakapan.
- Data gateway ada di `/home/agesk/.local/state/agesk-gateway/` (SQLite dan sesi Pi). Sesi Claude ada di `/home/agesk/.claude/projects/`.
- Batas memori unit: `MemoryHigh=3G`, `MemoryMax=4G`, sudah termasuk proses `claude`/`pi` dan tool yang mereka jalankan. Ubah lewat `systemctl edit agesk-gateway`.
- Waktu timer berbasis interval (`OnUnitActiveSec`), jadi zona waktu server tidak berpengaruh.
- File yang ditulis agent di VPS **tidak** di-push otomatis. Kalau `git pull --ff-only` gagal karena ada perubahan lokal, log timer (`journalctl -u agesk-agents-pull`) menunjukkannya.
