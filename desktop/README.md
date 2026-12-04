# PocketRecorder Desktop

Windows app that turns recorder audio into a page of notes, todos, practice
questions and flashcards. Phase 1 of the [desktop proposal](https://claude.ai/artifact/NqRgjPrEpkyU5W83JkKPPh).

```
core/        Rust library: SQLite library, import, whisper.cpp, LLM recipes, job queue
src-tauri/   Tauri 2 shell: commands, events, card watcher
src/         React UI: inbox, recording pages (BlockNote editor), tasks, settings
```

## Install

GitHub Actions builds installers on every push that touches `desktop/`. Open the
latest **Desktop app** run under the repo's Actions tab and download:

- `PocketRecorder-windows-gpu`: uses your graphics card through Vulkan
  (NVIDIA, AMD or Intel). Use this one.
- `PocketRecorder-windows-cpu`: fallback if the GPU build won't start.

Run the `*-setup.exe` inside. It installs for your user only.

## First run

1. **Settings → Transcription**: download *Large v3 Turbo* (574 MB, once).
2. **Settings → Notes engine**: the default uses your Claude Pro plan through
   Claude Code. Install Claude Code, run `claude` once in a terminal to sign in,
   then press **Test notes engine**. Anthropic API key and Ollama are the other options.
3. Drop any audio file on the window, or get recordings off the recorder:
   - **Card reader**: plug the microSD in. The app spots `REC####.WAV` files and
     imports new ones automatically (turn this off in Settings).
   - **Wi-Fi**: press PWR on the recorder, join `PocketRec-XXXX` from the PC,
     press **From recorder Wi-Fi** in the Inbox.

Each recording is copied into the library, checked by SHA-256 so nothing is
imported twice, transcribed, then sent (as text only) to the notes engine. The
recipe (lecture, meeting, brain dump, call) is picked automatically; change it
on the page and press **Regenerate**. Your edits to notes and titles are kept.

The library lives in `%APPDATA%\com.thebrosdn.pocketrecorder\Library`: one
`library.sqlite` plus an `audio` folder. Back up that folder.

## Develop

Needs Rust, Node 22, CMake and LLVM (for whisper.cpp's bindings; set
`LIBCLANG_PATH` to `C:\Program Files\LLVM\bin` on Windows).

```bash
npm install
npm run tauri dev                          # CPU build
npm run tauri dev -- --features vulkan     # GPU build, needs the Vulkan SDK
cargo test -p pocketrec-core               # core tests
```
