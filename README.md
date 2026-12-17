# Helix — ACP Agent Harness

A local-first desktop and mobile/web harness for orchestrating **ACP (Agent Client Protocol)** coding agents. Built with **Tauri v2**, **React + TypeScript**, **Tailwind CSS**, **Rust** (`helix-core` / `helix-server`), and **SQLite**.

---

## Features

### Multi-Agent ACP Orchestration
- **Multiple Transports**: Connect to any ACP-compatible agent over `stdio` (local subprocess or SSH), `WebSocket`, `HTTP + SSE`, or `Hermes Gateway` (HTTP/WS with login/token support).
- **Built-in Presets & Testing**: Configure agents under **Settings → ACP Agents** with presets (Antigravity, Claude Code, OMP, Hermes Local/SSH/Gateway, or custom JSON), test connections, and set default models/options.
- **Live Session Controls**: Switch models, reasoning effort, and modes dynamically via ACP `configOptions`, and browse or resume external agent sessions via `/resume` (`session/list`, `session/resume`, `session/load`).

### Rich Chat Experience
- **Streaming & Tool Feedback**: Live Markdown rendering, collapsible **Thinking** blocks, expandable tool call cards with terminal stdout/stderr, and live **ACP `plan` task checklists** (`Tasks x/y completed`) persisted in chat history.
- **Any-File Attachments**: Upload, paste, or drag-and-drop images, code/text files, audio, PDFs, and binaries (up to 20 MB per file). Native image/audio blocks are sent when supported by the agent, with automatic staged file / embedded resource fallbacks.
- **Mentions, Quotes & Side Questions**:
  - `@file` workspace file autocomplete.
  - Highlight any text to **Quote** (`Ctrl+L`) into the composer or open a tiled **Side Question** (`Ctrl+E` or `/btw`) with parent conversation context.
- **Slash Commands**: `/model`, `/effort`, `/resume`, `/btw`, `/browse`, `/rename`, `/new`, `/copy`, plus agent-advertised ACP commands.
- **Git Worktrees, Diffs & Delegation**: Create per-session git worktrees, review & commit file changes from the **Changes** panel, and delegate tasks to another agent.
- **Source Control (PRs & Issues)**: Browse, create, review, and manage GitHub pull requests and issues directly from Helix and via MCP tools.

### Workspace & Navigation
- **Projects & Quick Chats**: Organize sessions under projects with dedicated working directories, custom instructions, and reusable skills, or spin up standalone **Quick Chats**.
- **Tiled Layouts**: View sessions in **Single**, **Split** (2 panes), or **Grid** (up to 4 panes) mode with draggable resize splitters.
- **Sidebar & Command Palette**: Switch between **Grouped** and **Recent** views, pin chats, filter by status (`All`, `Working`, `Needs approval`), search across projects/chats, or jump anywhere with **Command Palette** (`Ctrl+K`).
- **Dark & Light Themes**: Full theme toggle with responsive desktop and mobile layouts.

### Memory, MCP, Browser & Permissions
- **Cross-Session Memory**: Built-in **Local (SQLite)** memory or **Hindsight** integration with auto-recall, auto-retain, MCP memory server, and a **Memory Explorer** modal.
- **MCP Servers**: Manage global, per-project, and per-session MCP servers.
- **Integrated Browser**: Built-in headless/popout browser panel exposing `helix-browser` MCP tools to agents, plus `/browse <url>` support.
- **Granular Permissions & Shell**: Approve tool calls once, per session, per project, or globally; configure default Quick Chat policies and preferred host shell in **Settings**.

### Usage & Performance Statistics
- **Per-Session Stats Bar**: Persistent turns, steps, tokens/sec (TPS), time-to-first-token (TTFT), token counts, cache hit %, and context window % — retained across chat switches and restarts.
- **Global Usage Report**: Breakdown by timeframe (`24h`, `7d`, `30d`, `All`), daily activity, agent/model averages, and top sessions.

### Desktop, Remote Access & Mobile PWA
- **Desktop Integration**: Windows auto-start (**Settings → Chat → Start with Windows**), single-instance window focus, close-to-tray with double-click / right-click **Open Helix** & **Quit**, and built-in GitHub Releases auto-updater.
- **Embedded Remote Access Server**: Toggle the HTTP/WebSocket server directly inside the desktop app under **Backends & Paired Devices → Remote Access (This Machine)**, configure bind address (`0.0.0.0` / `127.0.0.1`) and port (`7878`), and pair browsers or phones via a one-click link or QR code.
- **Headless Server (`helix-server`)**: Run Helix standalone on Linux, macOS, or Windows for remote desktop or mobile access, with disconnect-resilient background execution and automatic live-state reconnect.
- **Installable Mobile PWA**: Includes a web app manifest, service worker, and icons so phones/tablets can install Helix to the home screen with a sticky header and compact mobile composer.

---

## Architecture

- [`src/`](src/) — React 19 + TypeScript + Vite + Tailwind CSS frontend (`src/backend.ts` abstracts Tauri IPC vs. remote HTTP/WebSocket transport; `src/api.ts` wraps RPC calls; `src/components/` holds UI panels).
- [`crates/helix-core/`](crates/helix-core/) — Shared Rust library (ACP client & transports, SQLite DB & migrations, auth/pairing, memory providers, browser/terminal managers, and session services).
- [`crates/helix-server/`](crates/helix-server/) — Multi-OS Axum HTTP/WebSocket server library & headless binary (`--host`, `--port`, `--db`, `--static-dir`).
- [`src-tauri/`](src-tauri/) — Tauri v2 desktop wrapper (tray, single-instance, autostart, updater, and embedded remote server).

---

## Local Development

### Prerequisites
- **Node.js** (v20+) & **npm**
- **Rust** (stable toolchain via [rustup](https://rustup.rs/))
- On **Ubuntu/Debian** (for Tauri desktop builds):
  ```bash
  sudo apt update && sudo apt install -y \
    libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev \
    patchelf pkg-config libssl-dev libgtk-3-dev
  ```

### Install & Run Desktop App
```bash
npm install
npm run tauri dev
```

### Build Desktop Bundles
```bash
npm run tauri build
```

### Run Standalone Headless Server (`helix-server`)

#### From GitHub Releases (no Rust/Node toolchain required)
Download the `helix-server-<platform>` archive from the [GitHub Releases](https://github.com/jodendaal/helix-acp-harness/releases/latest) page (includes both the binary and pre-built `dist/` web UI, auto-detected automatically):

```bash
# Example for headless Linux (x64):
curl -LO https://github.com/jodendaal/helix-acp-harness/releases/latest/download/helix-server-linux-x64.tar.gz
tar -xzf helix-server-linux-x64.tar.gz
cd helix-server-linux-x64
./helix-server --host 0.0.0.0 --port 7878
```

#### From Source
Build the web UI once and start the standalone HTTP/WebSocket server:

```bash
npm run build
cargo run -p helix-server -- --host 0.0.0.0 --port 7878 --static-dir dist
```

Or build and run the release binary directly:

```bash
npm run build
cargo build --release -p helix-server
./target/release/helix-server --host 0.0.0.0 --port 7878 --static-dir dist
```

Open the printed pairing URL (`http://<host>:7878/?pair=<CODE>`) or scan the terminal QR code to pair a browser or mobile device.

#### CLI Flags & Environment Variables
| Flag | Env Var | Default | Description |
|---|---|---|---|
| `--host` | `HELIX_HOST` | `127.0.0.1` | Bind address (`0.0.0.0` for LAN/Tailscale access) |
| `--port` | `HELIX_PORT` | `7878` | HTTP & WebSocket server port |
| `--db` | `HELIX_DB` | `helix-server.db` | SQLite database path |
| `--static-dir` | `HELIX_STATIC_DIR` | *(auto-detects `dist/`)* | Path to built web UI directory (`dist`) |

#### What Headless Mode Supports
- **Disconnect-Resilient Background Execution**: Chat prompts and Agent Teamwork runs continue executing on the server even if you close the browser tab or put your laptop to sleep, persisting all messages, tool calls, plans, subagent outputs, and Teamwork runs to SQLite.
- **Automatic Reconnect & Live-State Hydration**: Reopening the browser or waking from sleep automatically reconnects the WebSocket and restores in-progress streaming text, **Thinking** blocks, tool calls, subagents, plan checklists, Teamwork board snapshots, sidebar `Working` indicators, and any pending permission approval prompts.
- **Device Pairing & Scoped Auth**: Issues one-time pairing codes and QR URLs; paired browsers and phones authenticate over HTTP/WebSocket using device-scoped Bearer tokens.
- **Full Web/PWA Feature Parity**: Serves the complete React UI and PWA from `--static-dir`, including Projects, Quick Chats, Agent Teamwork orchestration, ACP/tool subagent inspection, workspace file viewer, Git worktrees/diffs, Memory, MCP servers, and the encrypted Secrets vault.

---

## Testing & Verification

```bash
# Frontend unit & component tests (Vitest)
npm test

# Frontend TypeScript check & production build
npm run build

# Rust workspace tests (helix-core, helix-server, src-tauri)
cargo test --workspace
```

---

## CI & Releases

- **CI (`.github/workflows/ci.yml`)**: Runs frontend tests/build and `cargo test --workspace` on pull requests and `main`.
- **Release Builds (`.github/workflows/build.yml`)**: Triggered on `v*` tags (or manual `workflow_dispatch`), building macOS, Linux, and Windows desktop installers, standalone `helix-server` archives, and updater artifacts on GitHub Releases.

---

## Repository

https://github.com/jodendaal/helix-acp-harness
