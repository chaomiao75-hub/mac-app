# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

**image-exporter** is a Tauri 2.x desktop application for batch QR code generation. Users select a ZIP file containing `.txt` files (each with one URL per line), then the app generates 2953x2953 QR code PNG images with a centered icon overlay, organized into per-file subfolders. Chinese filenames are supported via GBK decoding.

## Development Commands

Package manager is **pnpm**. All commands run from this directory (`image-exporter/`).

```bash
pnpm install              # Install dependencies
pnpm tauri dev            # Full dev: Vite on :1420 + Tauri window
pnpm tauri build          # Production build (type-checks frontend first)
pnpm dev                  # Frontend-only Vite dev server (no Tauri shell)
pnpm build                # vue-tsc --noEmit && vite build (frontend only)
cargo check               # Rust type-check only (from src-tauri/)
cargo build               # Rust build only (from src-tauri/)
```

There are no tests or linters configured.

## Architecture

Single-component Vue 3 frontend + minimal Rust backend.

### Frontend — `src/App.vue` (single monolithic component, ~684 lines)

All application logic lives here:
- **ZIP handling:** File picker via `@tauri-apps/plugin-dialog`, parse with `jszip`, GBK filename decoding for Windows-created ZIPs
- **QR generation:** `qrcode` library renders onto a 2953x2953 canvas, then composites `src/assets/icon.png` at 20% of QR size in the center
- **File output:** Canvas → PNG data URL → `Uint8Array` → passed as `Array.from(buffer)` to Rust `save_file` command
- **Progress tracking:** Per-file reactive state (`TxtFile` interface with `status`, `progress`, `total`), yields to UI every 4 QR codes via `setTimeout`

### Backend — `src-tauri/src/lib.rs`

Two Tauri commands registered:
- `save_file(path: String, contents: Vec<u8>)` — binary file write to disk
- `greet(name: &str)` — unused scaffold, safe to remove

Plugins initialized: `dialog`, `fs`, `opener`

### Key conventions

- UI text is in Chinese (status messages, button labels)
- Apple-inspired "Cupertino" design system with CSS custom properties, dark mode support via `prefers-color-scheme`
- Path separator detection is done at runtime (`\\` vs `/`) for cross-platform support
- Tauri capabilities in `src-tauri/capabilities/default.json` grant `core:default`, `opener:default`, `dialog:default`, `fs:default`
- Output directory structure: `<selected-folder>/<txt-filename-without-ext>/<txt-filename>_<index>.png`

## Tech Stack

- **Frontend:** Vue 3 (`<script setup>` + TypeScript 5.6), Vite 6
- **Backend:** Rust 2021, Tauri 2.x
- **Key deps:** `qrcode`, `jszip`, `@tauri-apps/plugin-dialog`, `@tauri-apps/plugin-fs`
- **App identifier:** `com.edy.image-exporter` (in `src-tauri/tauri.conf.json`)
- **Window size:** 400x300 (configured in `tauri.conf.json`)
