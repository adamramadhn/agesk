# NSH Notes

Ringkasan API Native Shell yang dipakai agesk. Setiap klaim di sini sudah diverifikasi terhadap **source crate 0.10.0** di `~/.cargo/registry` dan template `nsh init --template rust`, bukan hanya docs. Kalau ada perbedaan, yang ditulis di sini adalah perilaku source/template.

## Versi (di-pin)

| Komponen | Versi |
|---|---|
| `nsh` CLI | **0.10.0** (`138a434`), dipasang dengan `NSH_VERSION=v0.10.0` di `~/.nsh`, link di `~/.local/bin/nsh` |
| Crate `nsh-core`, `nsh-base`, `nsh-platform-macos` | **0.10.0**, dikunci di `[workspace.dependencies]` |
| Rust | 1.100.1 stable (rustup, profile minimal + clippy + rustfmt) |
| Edition | 2024 |

Aturan upgrade: versi crate `nsh-*` **harus sama** dengan versi CLI `nsh`. Upgrade keduanya bersamaan (`nsh upgrade`, lalu ubah `[workspace.dependencies]`), dan catat di sini. Rilis nsh keluar kira-kira seminggu sekali (0.8.0 → 0.10.0 dalam dua minggu), jadi jangan upgrade di tengah milestone.

## Perbedaan docs dan template

| Topik | Docs (`docs/rust.md`) | Template / source 0.10.0 |
|---|---|---|
| Versi crate di contoh | `nsh-engine = "0.1"`, `nsh-testing = "0.1"` | Semua crate di `0.10.0` |
| Root component | Mengembalikan `view()` langsung | Mengembalikan `app_window().id("main").content(..)` (`nsh_core::element::desktop::window`) |
| `Cargo.toml` | — | Template punya `[workspace]` kosong (standalone). Di agesk ini dihapus dan crate jadi member workspace root. |
| Test bawaan | Rust `tests/*.rs` | Template menyertakan `App.test.tsx` (TS, `nsh test`). **Tidak dipakai**: agesk Rust-only, jadi test pakai `cargo test` + `nsh_testing`. |

## Struktur workspace (terverifikasi dengan `nsh check`)

- `nsh.json` di root repo memakai `"rust": "crates/agesk-app"` dan `"root": "App"`. Path crate di luar root diterima.
- nsh membuat runner sendiri di `.nsh/rust/` (Cargo workspace terpisah yang memakai crate kita lewat path). Paket bentukannya `nsh-app-agesk-app-describe` dan sejenisnya. `.nsh/` di-gitignore.
- Hasil build tetap di `target/` workspace root (atau `CARGO_TARGET_DIR`).
- `src/main.rs` (`cargo run -p agesk-app`) memanggil `nsh_platform_macos::run_app` langsung. `nsh run` **tidak** memakai `main.rs`.

## Komponen dan reaktivitas

```rust
use nsh_core::prelude::*;      // view, text, signal, spawn, blocking, context, ...
use nsh_base::theme;           // theme().background / foreground / primary / muted_foreground / ...

#[component]
pub fn App() -> impl IntoElement {
    let count = signal(0_u32);                 // Copy handle; .get() / .set() / .update()
    view().flex_1().gap_2()
        .bg(move || theme().background)        // closure = reactive binding
        .child(text(move || format!("{}", count.get())))
        .on_press(move || count.update(|c| *c += 1))
}
```

- Komponen dijalankan **sekali**. Tampilan diperbarui lewat closure yang membaca signal.
- Style memakai method bertipe (`.flex_1()`, `.px_5()`, `.rounded(px(10.0))`, `.text_size(px(17.0))`). Tidak ada class string.
- `#[native_module("agesk/native")]` mengekspor komponen ke TSX. Wajib ada di template; agesk tidak memakai TSX.

## Context (injeksi service)

`nsh_core::element::reactive`, re-export di prelude:

```rust
pub fn provide_context<T: Clone + 'static>(value: T)
pub fn use_context<T: Clone + 'static>() -> Option<T>
```

- Berbasis `Rc` dan **berjalan di engine thread**. Nilai tidak perlu `Send`, tapi harus `Clone`.
- Pola agesk: root memanggil `provide_context(Service(Arc<dyn AgeskService>))`, dan komponen mengambilnya dengan `use_context::<Service>()`. Di test, root yang sama diberi `LocalService` di atas tempdir.

## Threading dan IO (keputusan: **trait `AgeskService` sync**)

Signature dari `nsh-core/src/element/ambient.rs`:

```rust
pub fn spawn<T: 'static>(future: impl Future<Output = T> + 'static) -> Spawned<T>   // engine thread, future tidak harus Send
pub fn blocking<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> tokio::task::JoinHandle<R> // = spawn_blocking
pub fn background<F: Future + Send + 'static>(future: F) -> tokio::task::JoinHandle<F::Output>             // = tokio::spawn
pub fn run_on_main_thread<R: Send + 'static>(..)                                                           // untuk API AppKit
```

Pola baku untuk semua IO disk di UI:

```rust
let svc = use_context::<Service>().unwrap();
let agents = signal(Vec::<AgentSummary>::new());
spawn(async move {
    let s = svc.0.clone();
    match blocking(move || s.list_agents()).await {
        Ok(Ok(list)) => agents.set(list),   // signal ditulis di engine thread
        Ok(Err(e)) => { /* tampilkan AgeskError */ }
        Err(join) => { /* panic di worker */ }
    }
});
```

Alasan memilih sync:
1. `blocking` memang dirancang untuk fungsi sync, jadi tidak perlu async di crate domain.
2. Crate `agesk-core`, `agesk-protocol`, dan `agesk-service` bisa bebas tokio/nsh. Tokio hanya masuk lewat nsh di `agesk-app`.
3. `Arc<dyn AgeskService>` tetap dyn-safe. Async fn di trait tidak dyn-safe tanpa crate tambahan.
4. `RemoteService` nanti bisa memakai HTTP client blocking dan tetap dipanggil lewat `blocking`.

Konsekuensinya: tokio memang ada di dependency tree `agesk-app` (lewat nsh). Pengecekan dependensi berlaku untuk tiga crate non-UI.

## Direktori data

- `nsh_core::data_dir() -> Option<PathBuf>` dan `cache_dir()` (juga `prelude::data_dir()`). Hanya tersedia **di engine thread**. Baca di engine thread, lalu kirim `PathBuf`-nya ke worker.
- Bernilai `None` di headless test, kecuali `EngineConfig::data_dir` diisi (field `pub data_dir: Option<PathBuf>` di `nsh-engine`).
- Di macOS, basisnya `~/Library/Application Support/…` (`nsh_engine::storage::support_dir`). Path final untuk agesk: `~/Library/Application Support/dev.agesk.app/` (lihat bagian Paket macOS).

## Dialog file dan Finder (`nsh_core::element::ambient`)

```rust
pick_paths(OpenDialog::folders())  -> Answer<Result<Option<Vec<PathBuf>>, String>>  // None = cancel
pick_save_path(SaveDialog)         -> Answer<Result<Option<PathBuf>, String>>
open_path(path)                    -> Answer<Result<(), String>>
reveal_path(path)                  -> Answer<Result<(), String>>
move_to_trash(path)                -> Answer<Result<Option<PathBuf>, String>>        // lokasi di Trash kalau macOS memberi tahu
```

Semua di-await di dalam `spawn(async { .. })`. Kode Rust berjalan dengan *trust* app, jadi capability `fs.*` di `nsh.json` hanya berlaku untuk TSX dan tidak membatasi kode kita.

## Komponen UI (diverifikasi M4 dari source dan `nsh-base/tests/base/*.rs`)

Contoh Rust paling andal ada di **test `nsh-base` 0.10.0** (`~/.cargo/registry/src/*/nsh-base-0.10.0/tests/base/`), bukan di docs (yang sebagian besar TSX).

| Kebutuhan | API persis | Catatan |
|---|---|---|
| Window | `nsh_core::element::desktop::window().id("main").title("agesk").default_size(size(px(w), px(h))).restore_bounds(true).content(f)` | Runner membuka window **sebelum** komponen jalan, memakai `nsh.json` `"window"` (`defaultSize`, `minSize`, `restoreBounds`, …). Isi keduanya sama. |
| Bagian yang berubah | `dynamic(move \|\| ...)` (dibuat ulang saat signal yang dibaca berubah), `when(cond, then).otherwise(..)`, `each(items, key, row)` | `dynamic` mengembalikan `AnyElement`; isi boleh `Vec<AnyElement>`. |
| Tiga panel | `nsh_base::h_resizable().handle_class("w-px bg-border").child(resizable_panel().size(px(190.0)).size_range(px(150.0)..px(300.0)).child(..))` | Panel tanpa `size` mengisi sisa. |
| Scroll | `scroll().flex_1().child(..)` | Daftar agent memakai `scroll` + `dynamic` (beberapa puluh baris, dikelompokkan per runtime). `list(count, row)` virtual tersedia kalau nanti ribuan. |
| Tombol | `nsh_base::button().test_id("x").disabled(..).child(text(..)).on_press(move \|\| ..)` | Tanpa tampilan bawaan; gaya diatur sendiri. `test_id` menerima `&str`. |
| Teks | `text(impl IntoReactive<SharedString>)`: string statis atau closure | `.text_size(px(13.0))`, `.text_color(move \|\| theme().foreground)`, `.truncate()`. |
| Input | `nsh_core::element::input()` (juga `nsh_base::input`): `.value(..)`/`.default_value(..)`, `.placeholder(..)`, `.on_change(move \|s: &str\| ..)`, `.on_submit(..)`, `.auto_focus(..)`, `.masked(..)` | Tidak ada di prelude. |
| Editor | `nsh_base::editor().language(Some(SharedString::from("markdown"))).read_only(b).soft_wrap(b).default_value(s).value(move \|\| ..).on_change(move \|t: &SharedString\| ..)` | Bahasa: `markdown`, `json`, `toml`, `yaml`. |
| Dialog sistem | `nsh_base::alert_dialog().title(..).description(..).cancel(id, label).action(id, label).destructive(id, label).show()` → future `Result<AlertDialogResult { action: Option<SharedString>, value }, String>` | Di-await di `spawn`. Test: `app.answer_dialog(DialogAnswer::..)` / `on_dialog`. |
| Menu aplikasi | `nsh_core::element::desktop::{MenuItem, set_application_menu}`; `nsh_core::desktop::MenuRole` (**tidak** di-re-export di `element::desktop`) | `MenuItem::submenu("File", [MenuItem::new("Save").shortcut("mod+s").on_select(..), MenuItem::separator(), MenuItem::role(MenuRole::Quit)])`. Role: About, Hide, HideOthers, ShowAll, Quit, Undo, Redo, Cut, Copy, Paste, SelectAll, Minimize, Zoom, ToggleFullScreen, Close. |
| Warna | `nsh_base::theme()`: `background`, `foreground`, `card`, `popover`, `primary(_foreground)`, `secondary(_foreground)`, `muted(_foreground)`, `accent(_foreground)`, `destructive`, `border`, `input`, `ring`, `sidebar*` | Light/dark mengikuti sistem. |
| State non-reaktif | `stored(v) -> Stored<T>` (`Copy`, `.get()`, `.with(..)`) | Dipakai untuk `Arc<dyn AgeskService>` dan `Owner` di `Ui`. |

### Task dan owner

`spawn` berakhir bersama **owner** tempat ia dibuat. Tombol di dalam `dynamic` dibuat ulang setiap kali region berjalan lagi, sehingga task yang dimulai dari handler-nya bisa batal di tengah jalan. agesk menyimpan `Owner::current()` milik shell (`Stored<Owner>`) dan menjalankan semua panggilan service lewat `owner.run(|| spawn(..))` (`Ui::call_with`).

## Test headless (`nsh-testing` 0.10.0)

```rust
let mut cfg = EngineConfig::new(Root::of::<agesk_app::App>());
cfg.data_dir = Some(tmp.path().to_path_buf());   // supaya data_dir() tidak None
let mut app = nsh_testing::Headless::start(cfg)?;
app.wait_for("text:agesk")?;
app.press("label:Save")?;
app.type_text("id:persona-editor", "...")?;
```

- Selector: `text:`, `label:`, `id:` (test id).
- Teks diukur dengan estimasi lebar karakter, kecuali test memakai `start_with_text_engine` dengan `nsh_platform_macos::CoreTextEngine`.
- Dev-dependency yang dibutuhkan: `nsh-engine` dan `nsh-testing`, keduanya di versi 0.10.0.

## Build lokal

- `CARGO_BUILD_JOBS=4` (mesin pengembangan dengan RAM terbatas).
- `nsh check` (cargo check pertama, tanpa cache): sekitar 60 detik.
- `nsh run --target macos` pertama: sekitar 7m40s (crate 4m10s + runner 3m30s). `target/` sekitar 5 GB.
- Opsional: fork `huacnlee/cargo` membagi cache build antar-proyek. Tidak dipasang, karena mengganti `~/.cargo/bin/cargo`.

## Paket macOS (M8)

- `nsh package --target macos --sign -` → `.nsh/out/agesk.app`; tanpa `--sign` app tidak ditandatangani (tetap bisa dibuka di Mac yang membangunnya).
- `data_dir()` di app terpaket = `~/Library/Application Support/<id>` → `~/Library/Application Support/dev.agesk.app/`.
- Ikon boleh SVG (`"icon": "assets/icon.svg"`); nsh membuat `AppIcon`.

## Keterbatasan yang ditemukan (0.10.0)

- `MenuRole` tidak di-re-export di `nsh_core::element::desktop`; impor dari `nsh_core::desktop`.
- `Headless::press` hanya menekan elemen yang terlihat di viewport, dan press pada elemen di region yang sedang dibuat ulang hilang; test perlu `wait_for` dulu.
- `Headless::pending_dialog` ada, tetapi `Screen::pending_dialog` privat; tunggu dialog dengan loop `idle`.
- Ukuran window dari `default_size` komponen tidak dipakai runner untuk membuka window utama (1116×750 = ukuran bawaan runner). Runner membaca `nsh.json` `"window"` (`MainWindowOptions::from_json`, `nsh-platform-macos` `app.rs`). agesk mengisi `"window"` di `nsh.json`.
