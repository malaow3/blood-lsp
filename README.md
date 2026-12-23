# blood-lsp

Hybrid Language Server Protocol (LSP 3.17) server and official-grade **VS Code** and **Zed** editor extensions for the [Blood](https://blood-lang.org) programming language ([`anomalyco/blood`](https://github.com/anomalyco/blood)).

[![CI](https://github.com/conikeec/blood-lsp/actions/workflows/ci.yml/badge.svg)](https://github.com/conikeec/blood-lsp/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

## Why Hybrid?

Blood (`0.0.19+`) ships a fast, compiler-backed `blood lsp` subcommand covering live diagnostics, hover, go-to-definition, document symbols, workspace symbols, and folding ranges. Meanwhile, Blood's editor tooling currently provides syntax highlighting only, leaving the remaining IDE features unimplemented.

`blood-lsp` bridges both worlds in a single fast Rust binary:

```text
┌───────────────────────────┐
│   VS Code / Zed / Neovim  │
└─────────────┬─────────────┘
              │ LSP 3.17 (stdio JSON-RPC)
┌─────────────▼──────────────────────────────────────────────┐
│                        blood-lsp                           │
│                                                            │
│  Enhanced IDE Layer (Rust)                                 │
│   • Context-aware completions (std.*, fields, @, needs)    │
│   • Workspace-wide Find References & Rename                │
│   • Signature Help, Inlay Hints, Semantic Tokens           │
│   • Blood-idiomatic Quick Fixes & Code Actions             │
│   • Document Highlights (read/write) & Test CodeLenses     │
│   • Standalone fallback when `blood` is not on PATH        │
│                                                            │
│  Compiler Bridge (async JSON-RPC proxy)                    │
│   • Streams live compiler diagnostics                      │
│   • Delegates hover, go-to-definition, symbols & folding   │
└─────────────────────────────┬──────────────────────────────┘
                              │ stdio JSON-RPC
                  ┌───────────▼───────────┐
                  │      blood lsp        │
                  │  (Blood Compiler)     │
                  └───────────────────────┘
```

Both editor extensions also support switching directly to native `blood lsp` mode (or falling back to it automatically if `blood-lsp` is not installed).

## Feature Matrix

| LSP 3.17 Capability | Native `blood lsp` | `blood-lsp` (Hybrid) |
| --- | :---: | :---: |
| Live Compiler Diagnostics (`publishDiagnostics`) | Yes | Yes (streamed from `blood lsp`) |
| Hover (`textDocument/hover`) | Yes | Yes (compiler-exact + keywords, `@` attrs, `std.*` signatures, locals inferred locally) |
| Go to Definition (`textDocument/definition`) | Yes | Yes (compiler-exact + local/field/variant fallback) |
| Document Symbols (`textDocument/documentSymbol`) | Yes | Yes |
| Workspace Symbols (`workspace/symbol`) | Yes | Yes |
| Folding Ranges (`textDocument/foldingRange`) | Yes | Yes |
| Completions (`textDocument/completion`) | — | Yes (`.` members, `std.*`, `@derive`, `needs {}`, `fails {}`, snippets) |
| Find References (`textDocument/references`) | — | Yes (workspace-wide + lexical local scoping) |
| Rename Symbol (`prepareRename` / `rename`) | — | Yes (workspace-wide `WorkspaceEdit`) |
| Signature Help (`textDocument/signatureHelp`) | — | Yes (workspace functions + `std.*`, active parameter tracking) |
| Code Actions (`textDocument/codeAction`) | — | Yes (`let mut` -> `let`, `.len` -> `.len()`, `::` -> `.`, `@derive(Clone)` fix, test stub, `provide` wrapper) |
| Inlay Hints (`textDocument/inlayHint`) | — | Yes (inferred `let`/`for`/pattern binding types + call parameter names & `mut`/`move`) |
| Semantic Tokens (`semanticTokens/full`) | — | Yes |
| Document Highlight (`documentHighlight`) | — | Yes (Read vs Write classification) |
| CodeLens (`textDocument/codeLens`) | — | Yes (`▶ Run Test "..."`, `▶ Run`, `Check`) |

## Repository Layout

| Path | Description |
| --- | --- |
| [`server/`](server/) | `blood-lsp` Rust LSP 3.17 server (`tower-lsp`, `tokio`, `dashmap`) with unit and end-to-end integration tests |
| [`editors/vscode/`](editors/vscode/) | Full VS Code extension (works in VS Code, Cursor, Windsurf, VSCodium) with LSP client, TextMate grammar, snippets, commands, tasks, and status bar switcher |
| [`editors/zed/`](editors/zed/) | Full Zed extension (`extension.toml`, `wasm32-wasip1` Rust `zed_extension_api` bridge, tree-sitter grammar wiring & queries) |

## Quick Start

### 1. Install Blood (optional, recommended for full compiler diagnostics)

```sh
curl -fsSLO https://github.com/anomalyco/blood/raw/HEAD/tools/install/install.sh && sh install.sh
export PATH="$HOME/.blood/bin:$PATH"
```

### 2. Install `blood-lsp`

From source (requires Rust 1.80+):

```sh
git clone https://github.com/conikeec/blood-lsp.git
cd blood-lsp
cargo install --path server
```

Verify installation:

```sh
blood-lsp --version
```

CLI options:

```text
blood-lsp [--blood-bin <PATH>] [--no-upstream] [--log-level <LEVEL>] [-V|--version] [-h|--help]
```

### 3. Install Editor Extension

#### VS Code / Cursor / Windsurf / VSCodium

```sh
cd editors/vscode
npm install
npm run package
code --install-extension blood-0.1.0.vsix
```

(Substitute `cursor`, `windsurf`, or `codium` for `code`.)

See [`editors/vscode/README.md`](editors/vscode/README.md) for all commands, tasks, snippets, and settings.

#### Zed

1. Open Zed and invoke **zed: install dev extension** from the Command Palette.
2. Select `editors/zed/` from your local clone of this repository.

Zed compiles `editors/zed` to `wasm32-wasip1`, registers `tree-sitter-blood` syntax highlighting, and launches `blood-lsp` (or falls back to `blood lsp`).

See [`editors/zed/README.md`](editors/zed/README.md) for `settings.json` overrides and manual WASM builds.

#### Neovim (`nvim-lspconfig` / built-in LSP)

```lua
vim.lsp.config("blood_lsp", {
  cmd = { "blood-lsp" },
  filetypes = { "blood" },
  root_markers = { "package.blood", "workspace.blood", ".git" },
})
vim.lsp.enable("blood_lsp")
```

## Blood-Aware Language Intelligence

`blood-lsp` is built specifically around Blood's language rules rather than generic C/Rust heuristics:

- **Dot-qualified paths, no imports**: Navigates and completes `namespace` paths and `std.sys.Fs.*`, `std.bytes.Bytes.*`, `std.text.*`, `std.json.*`, `std.num.*`, `std.path.*`, `std.tasks.*`, and prelude types (`Vec`, `Map`, `Set`, `Option`, `Result`).
- **Mutable `let` & explicit call-site `mut`/`move`**: Offers quick fixes for accidental `let mut` and displays `mut`/`move` parameter inlay hints at call sites.
- **Effects & failures**: Context-aware completions inside `needs { ... }`, `provide { ... }`, and `fails { ... }` clauses.
- **Method syntax**: Understands both `pub fn Type.method(...)` declarations and `impl` blocks.
- **Built-in `.clone()` & `.len()`**: Catches common mistakes like `.len` without `()` or `@derive(Clone)` with one-click quick fixes.

## Development & Verification

```sh
# 1. Server unit + integration tests + clippy
cd server
cargo test
cargo clippy --all-targets -- -D warnings

# 2. VS Code extension typecheck, bundle & VSIX check
cd ../editors/vscode
npm install
npm run package

# 3. Zed WASM extension build & clippy
cd ../editors/zed
rustup target add wasm32-wasip1
cargo build --target wasm32-wasip1 --release
cargo clippy --target wasm32-wasip1 -- -D warnings
```

## Ecosystem & Donation

This project was created by **Chetan Conikee (`conikeec`)** for the Blood developer ecosystem and is MIT-licensed and structured to be donated to and maintained under **Anomaly (`anomalyco`)** (either as `anomalyco/blood-lsp` or merged into `anomalyco/blood/editors/`).

## License

MIT License — Copyright (c) 2026 Chetan Conikee. See [LICENSE](LICENSE) and [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
