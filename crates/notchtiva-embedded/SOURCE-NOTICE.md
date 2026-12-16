# Notchtiva embedded source notice

This crate contains the Notchtiva 0.5.2 backend (`src/`), Tauri configuration,
icons, capabilities and built frontend assets (`dist/`) copied from the local
user-supplied project `C:\Users\zeman\Downloads\Notchtiva-main\Notchtiva-main`
so that Notchtiva can run inside the PaperPC process instead of as a separate
`notchtiva.exe`.

- Original project: Notchtiva by JosuaZxz, version 0.5.2.
- License reported in ADR 0020: `Notchtiva Source-Available License` (personal
  non-commercial use; copying/redistribution restrictions).
- Integration is performed under the user's explicit request and the written
  integration authorization recorded in ADR 0020; the source/license file was
  not present in the local copy at integration time, so this notice is kept
  alongside the copied files.

Local adaptations relative to the upstream source:
- `run()` is exposed as `start_embedded(settings)`/`EmbeddedNotchtiva` using
  `tauri::Builder::any_thread()` and `App::run_return` on a dedicated thread.
- The embedded instance acquires the existing single-instance event and releases
  it on stop; the wake-listener thread is omitted.
- Background media/cursor/clipboard loops observe an `AtomicBool` stop flag.
- `platform::release_single_instance_handle` closes the single-instance event.
- The React frontend source was copied into `frontend/` for local adaptations:
  keyboard focus fix, the Voice to Text panel backed by native Windows speech
  recognition, and Lua-provided embedded settings.
- The same Tauri host also serves the PaperPC-authored WindowsNoBarHelper window
  (`frontend/nobar`, bundled as `dist/nobar.{html,js,css}`); it is not upstream
  Notchtiva code.
