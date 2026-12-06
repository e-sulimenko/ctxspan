# Config and data — `.ctxspan/`

> **Product:** ctxspan. Settings live at home; the graph lives in each repository.

```
~/.ctxspan/
  ctxspan.yaml      # one yaml: version, ignore, index.incremental
my-repo/
  .ctxspan/
    graph.db        # graph after index (SQLite); init does not write yaml into the repo
  src/
```

## Installation

The user does not need Rust. The main paths are Homebrew (macOS), `scripts/install.sh` (macOS/Linux), Scoop (Windows) and Docker; all commands, flags, exit codes and uninstall are in [INSTALL.md](INSTALL.md). Downloading the file from GitHub Releases by hand remains the fallback: macOS and Ubuntu — `ctxspan`, Windows — `ctxspan.exe`. A macOS file will not run on Ubuntu, and vice versa.

**Managed installs:** `brew`, `scoop` and Docker install the binary themselves, while `setup` copies the **current** file into `~/.local/bin` and writes an MCP entry pointing at that copy. For brew/scoop this is a duplicate: `brew upgrade` will not update the copy. After `brew upgrade ctxspan`/`scoop update ctxspan`, repeat `ctxspan setup` or specify the stable path `$(brew --prefix)/bin/ctxspan` in the host config. This is a known limitation (P-14b), see [INSTALL.md §Managed installs](INSTALL.md#managed-installs-brew--scoop).

From the directory with the downloaded file (manual option):

```bash
./ctxspan setup
```

`setup` does three things:

1. Copies the binary into `~/.local/bin` (macOS, Ubuntu) or `%USERPROFILE%\bin` (Windows) and adds that directory to `PATH` if it is not there yet.
2. Writes the plugin `~/.config/opencode/plugins/ctxspan.ts`. Inside is the absolute path to the binary. The plugin calls `ctxspan span` before the model.
3. Appends the server `mcp.servers.ctxspan` (`type: local`, `command: [binary, serve]`, `protocol: legacy`, `codemode: false`). Other servers and comments in the file are preserved.

Next: a new terminal, a restart of OpenCode, and `ctxspan index` in each repository. `index` creates `.ctxspan/` itself if it does not exist yet. Run `index` again after code changes.

Check: `ctxspan --version`.

The plugin and config directory is `$XDG_CONFIG_HOME/opencode` when that variable is set, otherwise `~/.config/opencode`. If `opencode.jsonc` exists there, the server is written into it: OpenCode layers this file on top of `opencode.json`. If there is no `opencode.jsonc`, the server is written into `opencode.json`, and the file is created. A repeated `setup` replaces the `ctxspan` server and rewrites the plugin.

If `span` did not find the binary, did not open the graph or exited with an error, the plugin appends one line to system and prints it to OpenCode's stderr. An empty stdout with code 0 still adds nothing: the message had no anchor.

Build the file yourself: `cargo install --path crates/ctxspan`, then `ctxspan setup`. `~/.cargo/bin` is already in `PATH`, but `setup` still puts a copy into the user bin and wires up OpenCode.

### Other hosts (Cursor, Claude Code, VS Code, Windsurf, Devin)

`ctxspan setup` without flags configures only OpenCode — as before. Other IDEs are connected explicitly; the file of the selected host is edited in place, other keys and comments are preserved.

| Flag | What it does |
|------|------------|
| `--host ID` | Host: `opencode`, `cursor`, `claude`, `vscode`, `copilot`, `windsurf`, `devin` or `all`. The flag is repeatable |
| `--project` | Write the project file (in the current repo) instead of the global one |
| `--dry-run` | Write nothing; show the actions, paths and entry |
| `--print` | Print the ready config fragment and exit (also works for `manual` hosts) |
| `--force` | Overwrite `ctxspan` if it points at a different binary; write a host that was not found |

Path matrix (Unix; Windows for Cursor/Claude/VS Code — `manual`, the path is not confirmed):

| host | scope | path | key | format | write |
|------|-------|------|------|--------|-------|
| `opencode` | global | `$XDG_CONFIG_HOME/opencode/opencode.json[c]` | `mcp.servers.ctxspan` | JSONC | edit |
| `cursor` | global | `~/.cursor/mcp.json` | `mcpServers.ctxspan` | JSON | edit |
| `cursor` | project | `<repo>/.cursor/mcp.json` | `mcpServers.ctxspan` | JSON | edit |
| `claude` | global | `~/.claude.json` | — | — | **manual** (we do not write) |
| `claude` | project | `<repo>/.mcp.json` | `mcpServers.ctxspan` | JSON | edit |
| `vscode` | project | `<repo>/.vscode/mcp.json` | `servers.ctxspan` | JSON | edit |
| `copilot` | global | `$COPILOT_HOME/mcp-config.json` / `~/.copilot/mcp-config.json` | `mcpServers.ctxspan` | JSON | edit |
| `windsurf` | global | `~/.codeium/windsurf/mcp_config.json` | `mcpServers.ctxspan` | JSON | edit if the file already exists; otherwise `manual` |
| `devin` | global | `~/.config/devin/mcp_config.json` | `mcpServers.ctxspan` | JSON | edit |
| `devin` | project | `<repo>/.devin/mcp_config.json` | `mcpServers.ctxspan` | JSON | edit |

Details recorded in P-03:

- **Claude Code.** The project `.mcp.json` is the working path. The user `~/.claude.json` is a large file with history and OAuth; we **do not overwrite** it. `ctxspan setup --host claude --print` prints `claude mcp add --scope user ctxspan -- <bin> serve`.
- **VS Code — two entries.** `.vscode/mcp.json` is the editor-managed "Local harness" (with `servers`, `type: stdio` is required); it is declared legacy and is removed in February 2027. Native Copilot reads `~/.copilot/mcp-config.json` (`mcpServers`). Hence two ids: `vscode` (project) and `copilot` (global).
- **Windsurf.** The path is confirmed, the entry shape is not (`PathOnly`). We write only if the file already exists; otherwise `--print`.
- **Codex.** Not supported: the official `config.toml` page is unavailable for verification. `doctor` shows `unsupported` if `~/.codex/config.toml` exists.
- **`--host all` and scope.** Without `--project` only global hosts are configured; `vscode` (it has only a project file) prints `manual` with a hint to `add --project` and does not create a file. `--project` without a host that has a project file is an explicit error (`--project needs a host…`), not a silent no-op.
- **Repeated run.** If `ctxspan` already points at this binary, `setup` updates only its own fields (`command`, `args`, `type`, and `protocol`/`codemode` for OpenCode) while preserving the user's `cwd`, `env`, `timeout` inside the entry. Someone else's `command` — `conflict` without `--force`.
- **File permissions.** An atomic write preserves the mode of an existing config; a new file is created `0600` (not world-readable), because other people's `env` secrets may live in the config.

`--print` does not require an installed IDE. `--dry-run` creates no files at all (no binary, no PATH, no plugin). `setup` exit code: `0` — all requested hosts are `created|updated|unchanged|manual`; `1` — there is a `conflict|invalid|error` (the rest are still applied).

### If setup did not update PATH

The terminal looks for the `ctxspan` command in `PATH`. After `setup` the plugin uses an absolute path and does not depend on `PATH`.

Check after a new terminal: `ctxspan --version`.

### macOS

The usual shell is zsh. The `~/.local/bin` directory is not part of the system `PATH` by default.

```bash
mkdir -p "$HOME/.local/bin"
cp /path/to/ctxspan "$HOME/.local/bin/ctxspan"
chmod +x "$HOME/.local/bin/ctxspan"
echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$HOME/.zshrc"
source "$HOME/.zshrc"
```

If the file was downloaded from a browser and the system blocks it:

```bash
xattr -d com.apple.quarantine "$HOME/.local/bin/ctxspan"
```

### Ubuntu

The file must be a Linux build.

```bash
mkdir -p "$HOME/.local/bin"
cp /path/to/ctxspan "$HOME/.local/bin/ctxspan"
chmod +x "$HOME/.local/bin/ctxspan"
echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$HOME/.bashrc"
source "$HOME/.bashrc"
```

On Ubuntu, `~/.profile` adds `~/.local/bin` only if the directory already existed at session login. The line in `~/.bashrc` covers a new terminal.

### Windows

The main path is Scoop; the PowerShell script below is the fallback without Scoop. After Scoop you need a new terminal.

```powershell
scoop bucket add ctxspan https://github.com/e-sulimenko/scoop-bucket
scoop install ctxspan
```

Without Scoop: `scripts/install.ps1` (`-Version v0.10.0`, `-Prefix`, `-DryRun`) verifies SHA256SUMS and puts `ctxspan.exe` into `%LOCALAPPDATA%\ctxspan\bin`. The manual option with a user `PATH`:

```powershell
New-Item -ItemType Directory -Force "$env:USERPROFILE\bin"
Copy-Item .\ctxspan.exe "$env:USERPROFILE\bin\ctxspan.exe"
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($userPath -notlike "*$env:USERPROFILE\bin*") {
  [Environment]::SetEnvironmentVariable("Path", "$env:USERPROFILE\bin;$userPath", "User")
}
```

Check: `where.exe ctxspan`, then `ctxspan --version`.

Build the file yourself if there is no ready one: `cargo install --path crates/ctxspan` (puts the binary into `~/.cargo/bin`, that directory is already in `PATH`) or `cargo build --release -p ctxspan` and then copy `target/release/ctxspan` as above.

All five files at once: `./scripts/build-binaries-macos.sh` on macOS. It puts Apple Silicon and Intel (macOS 11 and newer), Ubuntu x86_64 and arm64 (22.04 and newer, glibc 2.35) and Windows 10/11 x64 into `dist/`. Requires `cargo install --locked cargo-zigbuild`. Zig 0.14–0.16 is taken from PATH, otherwise the script downloads 0.15.2 into `dist/zig`. Which file is for which system — `dist/README.txt`.

One script per host, and the host is in the file name: `scripts/build-binaries-macos.sh` (all five), `scripts/build-binaries-ubuntu.sh` on Ubuntu/Linux (both Linux files plus the mingw Windows file; Apple files need macOS and Xcode) and `scripts/build-binaries-windows.ps1` on Windows (the Windows file, MSVC). Each one refuses to run on another host and names the scripts for the others.

---

Initialization:

```bash
ctxspan setup         # PATH + OpenCode; other IDEs: --host cursor|claude|vscode|...
ctxspan doctor        # read-only check of the install, the graph and IDE configs
ctxspan upgrade       # latest GitHub Release for this OS instead of the current binary
ctxspan init          # ~/.ctxspan/ctxspan.yaml if missing; <repo>/.ctxspan/; .gitignore
ctxspan init --force  # overwrite the home yaml
ctxspan index         # creates .ctxspan/ if missing; graph.db in this repo
ctxspan watch         # same index on file changes; Ctrl-C stops it
```

`ctxspan visualize` listens on `127.0.0.1` (the OS picks the port), prints the URL and opens the page for the already built `.ctxspan/graph.db`. Canvas scale — the −/+ buttons, the percentage between them; 100% is the node size as drawn. The module graph is a circle per component, with neighboring nodes 280 apart. It does not fit in the window: you see it whole by zooming out. In WSL the Windows browser opens via `wslview` or `cmd.exe /C start`, not `xdg-open`. If the browser did not open, the page still listens on the printed URL. Without a database the command prints the same error as `check` and does not occupy a port. `--no-open` does not open the browser. Stop — Ctrl-C, there is no separate daemon. This is not MCP: the agent still goes to `ctxspan serve` over stdio. The command does not accept several `--config`.

`ctxspan upgrade --check` compares the current version with the latest release and downloads nothing. `ctxspan upgrade` reads the latest release of `e-sulimenko/ctxspan`, verifies the file against `SHA256SUMS` (no manifest or a hash mismatch is an error, the current file is not touched) and replaces the running file. The file names are the same as for downloading: `ctxspan-macos-aarch64`, `ctxspan-macos-x86_64`, `ctxspan-linux-x86_64` (fallback `ctxspan-ubuntu-x86_64`), `ctxspan-linux-aarch64` (fallback `ctxspan-ubuntu-aarch64`), `ctxspan-windows-x86_64.exe`. The command does not overwrite a binary from Homebrew/Scoop/Nix/Snap: it says `brew upgrade ctxspan`/`scoop update ctxspan`; `--force` bypasses the protection and allows replacing a dev build. Requires `curl` and `sha256sum`/`shasum`/`openssl` (`certutil` on Windows). While there is no release, the command says there is no public release and does not touch the current file. A `407` response is a proxy, not an empty release list: the command retries the request directly and in WSL also via `curl.exe`.

`CTXSPAN_HOME` overrides the home `.ctxspan` directory (tests).

---

## doctor

`ctxspan doctor` — one read-only check. It runs **before** looking for a graph: in a repository without `.ctxspan/` it explains what to do. It writes no files, does not start `serve`, and does not go online.

The checks in order:

| id | what it checks | error | warn |
|----|----------------|-------|------|
| `binary` | the current exe, version, exec bit, match with the installed copy | not executable | no installed copy or a different one (`ctxspan upgrade`/`setup`) |
| `path` | the binary directory in `PATH` (comparison after canonicalize) | — | missing → new terminal |
| `home_yaml` | `$CTXSPAN_HOME/ctxspan.yaml` (or `~/.ctxspan/ctxspan.yaml`) parses | parse error | no file (`ctxspan index` will create it) |
| `extractors` | `extractors.enable/disable/options` from the repo yaml (walk-up) or the home yaml: unknown name/option/type | invalid config | an extractor is enabled without a prerequisite (`needs`) |
| `repo` | walk-up to `.ctxspan/` and `graph.db` | no `.ctxspan/` or `graph.db` | — |
| `graph` | `stats`: nodes/edges/`indexed_at`/age | 0 nodes / does not open | index older than an hour → `ctxspan index` |
| `coverage` | the graph hole summary | — | **never**: always `info` |
| `mcp.<host>` | the host file: exists, parses, entry in place, command is our binary | broken JSON | no entry, the command points at a deleted or a different binary |
| `env` | only the names `CTXSPAN_HOME`, `CTXSPAN_SETUP_BIN_DIR`, `CTXSPAN_SETUP_SKIP_PATH`, `XDG_CONFIG_HOME`, `COPILOT_HOME` | — | — (values are not printed) |

Host states: `ok`, `missing`, `broken`, `other_binary`, `stale_command` (the path in the command does not exist), `manual` (Claude user scope / Windsurf without a file), `not_installed`, `unsupported` (codex). `not_installed` by itself is `info`. But if **no** host has a `ctxspan` entry (all `not_installed`/`manual`), a `hosts` check with status `warn` and `next: ctxspan setup` is added — the install works, but MCP is not connected to any IDE yet. Therefore `doctor` on an installed binary with an empty HOME and an indexed repo returns `2`, not `0`.

`doctor` does not accept `--config`: it always walks up from the current directory. `ctxspan --config x doctor` fails with `doctor does not support --config`.

`ctxspan doctor --json` prints only JSON to stdout (warnings — to stderr). The schema is stable and additive: `schema: "ctxspan.doctor/1"`, `version`, `status` (`ok|warn|error`), `checks[]` (`id`, `status` = `ok|info|warn|error`, `summary`, `path`, `age_seconds`, `next`), `graph`, `coverage`, `hosts[]` (`id`, `label`, `scope`, `path`, `state`, `entry_command`, `next`, `verified`), `next[]` — deduplicated commands. Fields may be added; renaming/removing is not allowed.

Exit codes:

| code | meaning | examples |
|-----|----------|---------|
| `0` | everything `ok`/`info` | the graph has holes; at least one host is configured, the rest are `not_installed` |
| `2` | works, but something is off | index older than an hour, the binary directory is not in `PATH`, a configured host without `ctxspan`, an entry pointing at a deleted file, the binary is not installed, **no host is configured** |
| `1` | ctxspan cannot answer | no `.ctxspan/`, missing/broken `graph.db`, 0 nodes, a broken host config, the binary is not executable |

Priority: any `error` → `1`; otherwise any `warn` → `2`; otherwise `0`. **Holes (`coverage`) are `info`, not `warn`**: they are graph content, not install health, otherwise `doctor` could not be a CI gate on an honest repository. This is a deliberate deviation from the original backlog wording.

`CTXSPAN_NOW` (unix seconds) overrides "now" for the index age only — tests use it to avoid waiting and touching `graph.db`.

---

`--config` — CLI / tests / fixtures only (yaml layout next to `graph.db`). There is no flag in mcp.json. Several graphs: `ctxspan --config a.yaml --config b.yaml find Foo`. `index` / `init` / `check` accept only one `--config`.

No `graph.db` → `serve` errors out (`ctxspan init` / `index`), not an empty server.

---

## Home yaml (v0.7)

```yaml
version: 1
ignore:
  - target/
  - "**/node_modules/"
  - .ctxspan/
index:
  incremental: true
```

There is **no `languages` field** (removed: the indexer did not read it). Tree pruning — `ignore` + the repo's `.gitignore`. There is **no `root` field in the home file**: the root = the repository that holds `.ctxspan/graph.db`.

The old `<repo>/.ctxspan/ctxspan.yaml` (fixtures, `--config`) may contain `root: ..` — the root relative to the yaml directory.

---

## Defaults

| Field | Default | Comment |
|------|---------|-------------|
| `version` | `1` | Required |
| `ignore` | see init | Plus `.gitignore` at index time. Do not ignore `**/graphql/**` / `modules/**` if you need the client `gql` / `useQuery` |
| `index.incremental` | `true` | `index --force` ignores the hash cache |
| `index.jobs` | `null` (auto) | CPU-part threads; `0`/`null` = `min(cores, 8)`. CLI `--jobs` > env `CTXSPAN_JOBS` > yaml |

**`index.jobs` / parallelism.** `ctxspan index --jobs 8` parallelizes reading, tree-sitter parse and extraction **per file**; extractors still run strictly in registry order (`extractors.enable` sets only the set, not the order). The graph is deterministic: `--jobs 1|2|4|8` give a byte-identical dump (nodes/edges). SQLite writes from one thread in one transaction. Only extractors without cross-file maps are parallelized (`sql-migrations`, `pg-queries`, `env-vars`, `fastify`, `nextjs` — the shard adapter), plus the internal parse phases of `typescript-core`, `rust-core`, `express-routes`, `nestjs-routes` and the leaf TS extractors; for `graphql`, `http-client`, `react-components`, `prisma`, `typeorm`, `sequelize`, `mongo`, `kafka`, `rabbitmq`, `clickhouse`, `redux` only reading/parse is parallelized, while symbol collection and resolution across all files run sequentially. Small repositories (<32 files) run without a thread pool. Measurements on the current working tree (277 files, release): `--jobs 1` 7.24 s → `--jobs 8` 5.58 s, that is **~1.3×** (on a 211-file copy 6.25 → 5.15 s); a synthetic set of 401 TS files — **2.1×**. The P-13 plan target (`dmp ≤ 4 s`, 4–5×) was **not reached**, and dmp-backend is absent on the measurement machine, so §8.1 was not verified. RSS on a small tree — **~2.0×** (72 → 143 MB) against a 1.5× target. The rest of the time is sequential cross-file phases and repeated parsing of the same files by different extractors; a shared parse cache (plan §9) is outside P-13.

**Graph:** always `<repo>/.ctxspan/graph.db`. Do not put the db next to the home yaml: node ids have no repo prefix. There is no separate `output` field.

Fixture `--config`: `graph.db` next to the yaml inside `.ctxspan/`.

---

## Example: mini-redis

```bash
git clone https://github.com/tokio-rs/mini-redis
cd mini-redis
ctxspan init
ctxspan index
ctxspan stats
```

`ctxspan init` appends `.ctxspan/` to the repository's `.gitignore` if this pattern is not there yet (`.ctxspan` without a slash also counts as already set). An existing ignore is not overwritten; if there is no file, it is created with a single line.

---

## MCP in Cursor

Connection: **without `--config`**. The quick path is `ctxspan setup --host cursor` (or `--project` to write `<repo>/.cursor/mcp.json`). The manual option, if Cursor keeps the config elsewhere (`ctxspan setup --host cursor --print` prints the entry without writing):

```json
{
  "mcpServers": {
    "ctxspan": {
      "command": "/absolute/path/to/ctxspan",
      "args": ["serve"],
      "cwd": "${workspaceFolder}"
    }
  }
}
```

`cwd` is needed only if Cursor substitutes some other cwd.

`serve` without `--config`: walk-up from cwd to `.ctxspan/graph.db`; settings from `~/.ctxspan/ctxspan.yaml`. Several repositories in one process — still `--config` on the CLI/fixtures (each SQLite is its own; ids are **not** prefixed with the repo name). There is none of this in a production mcp.json: one workspace = one graph.db.

`find` / `callers` / `route_to_data` search across all loaded graphs. One name in several repos → `partial` + `candidates` with a `root` field. The optional MCP `root` parameter — a substring or an exact path — narrows the graph.

Before `serve`: `ctxspan init` and `ctxspan index` in **this** repo.

**After `ctxspan index` an MCP restart is not needed.** A long-running `serve` compares `MAX(file_hashes.indexed_at)` with what it was at the last petgraph build before a request and reloads the graph. `blast_radius` / `route_to_data` / `neighbors` see new nodes without a restart.

**After a `cargo build` of ctxspan — restart the MCP process** (Restart / toggle the server or fully quit, **Cmd+Q**) if `mcp.json` points at this binary (often `target/debug/ctxspan`). The process holds the **old** binary; a rebuild on disk is not picked up by `serve` on its own. A new extractor in the code will not appear until the process is restarted.

`stats.indexed_at` / `index_age_seconds` — the freshness of the **index** (when `graph.db` was written). `stats.serve_started_at` — the first open of this process; `stats.memory_loaded_at` — the last petgraph rebuild. This is not the binary version.

**Reload in Settings is often not enough** for a **new binary**. Cursor caches the tool list (`snapshotEpoch`) for the whole lifetime of the app. If the UI still shows 6 tools while `ctxspan blast-radius --help` already exists — fully quit Cursor (**Cmd+Q**, not closing the window) and open it again. To check that the binary is live: a new chat + the MCP card should show `blast_radius`.

### Tools (15)

| Tool | When to use |
|------|-------------------|
| `find` | Find a symbol by name or id |
| `shared` | One `topic` / `route` / `env` id in several graphs. `matched` when the id exists in more than one. Does not merge databases |
| `boundaries` | Who imports a `pkg` / `crate` / `mod` and what it imports. Only `IMPORTS` across the boundary |
| `callers` | Who calls a function (refactoring, breaking change) |
| `callees` | Whom a function calls (to understand the logic of a fn) |
| `references` | All incident edges except DEFINES |
| `explain` | Why a node is connected to its neighbors: `why` for each edge, `defined_by`, `incoming`/`outgoing`, extractor limitations, `unlinked`/`partial`. No snippets |
| `neighbors` | BFS around a symbol — related code |
| `impact` | Change → possibly affected nodes. Pass paths from `git diff --name-only` (`paths`), depth/limit/include_tests/root. Does not run git. Two passes, severity/checklist, `--fail-on` in the CLI only |
| `context` | Text/anchors → bounded context (`MultiGraph::span`). Empty → `status: not_found` + `anchors` + `next_step`, not an empty string |
| `blast_radius` | What a column/collection/env change may affect (incoming, advisory) |
| `env_usage` | Which code reads an env var (names, not values) |
| `route_to_data` | HTTP route or GraphQL operation → handler → READS/WRITES (Axum v0.2; Express/NestJS/gql — v0.3) |
| `coverage` | Graph holes: route without HANDLES, table/ch_table/collection without READS\|WRITES, gql without RESOLVES. Prefer over an empty blast_radius — "no hole" ≠ "the tool is broken" |
| `stats` | Graph size; `indexed_at` / `index_age_seconds` — **index** freshness; `serve_started_at` / `memory_loaded_at` — process and petgraph. Several `--config`: sums on top + a `graphs` array |

Answers are JSON (like the CLI), limit 50. On edges (`blast_radius`, `route_to_data`, `neighbors`, `references`): `confidence` and `provenance.extractor` (extractor name). `blast_radius` also returns `advisory` and `partial: true` when trimmed. It does not duplicate a text grep — only the call/import graph.

### Hints for the agent

- **Server instructions** — in `ctxspan-mcp` (`#[tool_handler]`).
- **Cursor rule** — `.cursor/rules/project.mdc` § MCP.
- Post-v0.1 (prompts, resources, …): [OPEN_QUESTIONS.md § N-9](OPEN_QUESTIONS.md#n-9-mcp-agent-ux-post-v01---postponed).

---

## v0.2+ fields

```yaml
index:
  incremental: true   # default; skip unchanged files on re-index

extractors:                     # optional; this is the only key merged between layers
  enable: [rust-core, typescript-core, prisma]   # exact run set (empty [] = run nothing)
  disable: [redux]                               # removed after enable
  options:
    prisma:
      field_level: false        # default true; emit column-level READS/WRITES

# v0.5: prisma … fastify; MCP: serve without --config (walk-up); --config for fixtures
# mcp: { result_limit: 50 }
```

`extractors` is merged **only** for this key: home yaml (`~/.ctxspan/ctxspan.yaml`)
< repo yaml (`<repo>/.ctxspan/ctxspan.yaml`) < CLI. `enable` is replaced by the top layer,
`disable` is unioned, `options` are merged by key (`null` removes the lower layer's value).
`ignore` and `index` are still taken only from the top layer and are not merged.

CLI:

- `ctxspan index --extractors rust-core,typescript-core` — an allowlist, wins over the config `disable`;
- `ctxspan index --no-extractor redux` — exclude one extractor (repeatable);
- `--extractors` and `--no-extractor` are mutually exclusive (clap: exit 2); the order of names in
  `--extractors`/`enable` does not change the run order — it always comes from the registry;
- `ctxspan watch` accepts the same flags;
- `ctxspan extractors list [--json] [--all]` — name, phase, since, enabled/reason, needs, options;
  also works outside a repository; `doctor` shows the `extractors` check (Info/Warn/Error).

An unknown name or option key is an error with a hint (`did you mean …`), not a silently empty graph.
`enable: []` is legal: no extractor runs.

`index --force` on the CLI ignores the hash cache and rebuilds the graph completely.

A repeated `index`: hash-changed + dependents (CALLS/IMPORTS, transitively, [#15](V0.3.1.md)). A signature/type change without a rename is not an invalidation ([ADR-017](KNOWLEDGE_BASE.md#adr-017-semantic-invalidation-postponed-v031-18)).

---

## Workspace: several repositories and cross-repo impact (P-09)

`ctxspan workspace` links separate `graph.db` files **outside the graph**. Databases are not merged, ids are not prefixed. The links are a separate artifact with static edges between nodes of different repos.

```
my-org/
  ctxspan.workspace.yaml        # config (machine-managed)
  .ctxspan/workspace.json       # artifact of `workspace link`
  services/api/.ctxspan/graph.db
  services/worker/.ctxspan/graph.db
```

```yaml
version: 1
repos:
  - name: api
    root: ./services/api              # relative to the yaml; canonicalized
  - name: worker
    root: ./services/worker
    package: "@acme/worker"           # enables package-links
links: []                             # explicit links on top of the automatic ones
suppress: []                          # suppresses automatic links, survives `workspace link`
ignore:
  env: [PORT, HOST, NODE_ENV]
  route: ["/health", "/metrics"]
link:
  min_confidence: 0.5
  data_include_default: false
artifact: .ctxspan/workspace.json
```

```bash
ctxspan workspace init --repo api=./services/api --repo worker=./services/worker
ctxspan workspace link                 # the only command that writes the artifact
ctxspan workspace list --json
ctxspan workspace validate             # 0 ok, 2 warn, 1 error
ctxspan workspace remove --kind env --id env:AWS_REGION

ctxspan impact --workspace ctxspan.workspace.yaml --repo api --files src/users.ts
ctxspan serve --workspace ctxspan.workspace.yaml
```

Auto-link rules:

| kind | Condition | Confidence |
|------|---------|------------|
| `topic` | exact id, producer→consumer roles (+ PUBLISHES/CONSUMES/BINDS) | 0.90 |
| `queue` / `exchange` | exact id, producer→consumer roles (exchange: BINDS in both directions) | 0.60 |
| `env` | exact id, not generic (`PORT`, `NODE_ENV`, …) | 0.60 |
| `http` | exactly one server `route:` and a client `http_call:`/`route:` for the same `METHOD path` | 0.70 |
| `data` | `table:` / `collection:` / `ch_table:`; `public`/`default` only with `data_include_default: true` | 0.60 |
| `package` | `pkg:X` is imported, and `repos[].package: X` is declared by another repo | 0.85 |
| `route` / `rabbit` | only explicitly in `links:` | 1.0 / explicit |

Not auto-linked: `/health`-like and single-segment routes, `route↔route`, dynamic URLs, two servers on one path (`ambiguous_server`), `public`/`default` data. Explicit `links:` complement auto-links and set the direction `both|from_to|to_from`.

Limitations worth knowing:

- **The Kafka cluster is not part of the id.** `topic:user.created` matches by name: two clusters with the same topic name produce a false link. For such a case use `suppress` or explicit `links`.
- **Usages are trimmed to 20 per endpoint.** In the artifact `endpoints[].sites` has at most 20 entries (`sites_truncated`), and `workspace link` adds a warning — it is visible in `list`/`validate` and gives exit 2 for `link`.
- **There are hard traversal limits.** No more than 3 link hops, 50 links per node, 5000 links in total and 200 cross-traversals per `impact`; when a limit is hit, `summary.partial=true`/`omitted_by_limit` instead of unbounded growth. `--limit` trims already found targets and also gives `partial`.
- **`ctxspan.workspace.yaml` is machine-managed.** `workspace remove` (and any rewrite) canonicalizes `root` into an absolute path and does not preserve comments or the original key order; relative paths from `workspace init` survive only until the first rewrite.
- `--repo NAME=PATH` in `init` keeps the path as entered (relative), `load` canonicalizes it in memory, and `remove` writes the already absolute one.

Exit codes: `workspace link` and `workspace validate` — `0` ok, `2` warnings/partial, `1` error. `workspace list`/`init` — `0`, error — `1`. `impact` does not change its own codes.

`http_call:METHOD path` — a node for an **unresolved** literal `fetch`/`axios`/`apiClient` (no `route:` in this repo). A resolved call still has only CALLS to the route, with no twin node.

Freshness: each repo in the artifact has `indexed_at` and optionally `commit`. If `indexed_at` changed, `impact --workspace` rebuilds the links in memory (`workspace.source: "live"`), while `--no-refresh` honestly keeps the old artifact (`source: "artifact"`, `stale: true`, `partial: true`). If the artifact is invalid (does not parse / a different schema), `--no-refresh` still resolves live: `source: "live"`, `stale: true` and a warning with the reason. MCP never writes files: it resolves live. `workspace link` is the only writer of the artifact.

Suppression: `workspace remove --kind http --id 'route:POST /api/users'` accepts `route:`/`http_call:`/`http:` and writes the canonical `http:POST /api/users`; after the rebuild the command reports whether the link disappeared (`suppressed …: no longer linked`). `--dry-run` writes nothing.

In the `impact` answer the new fields are additive and appear only with a workspace: `workspace` (config/artifact/source/stale/repos/counters), `affected[].cross_repo`, `link_kind`, `link_confidence`, `via_links`, `summary.cross_repo_targets`/`cross_repo_roots`/`http_calls`, `ambiguous_repo_files`. An empty cross-traversal is not proof that other services are unaffected.

---

## OpenCode

`ctxspan setup` installs the plugin into `~/.config/opencode/plugins/ctxspan.ts` and the MCP server `ctxspan` into `~/.config/opencode/opencode.json`. The plugin is not an MCP client: it runs `ctxspan span --text` and appends the JSON to system before the model. If there is no anchor or the graph does not know it, nothing is added to the prompt. If the binary did not start or there is no graph, one error line lands in system.

The file [`.opencode/plugins/ctxspan.ts`](../.opencode/plugins/ctxspan.ts) in this repository is the source that `setup` copies. `DEFAULT_BIN` in the copy is replaced with an absolute path. The session directory is the root from which OpenCode opened the project, so that walk-up finds `.ctxspan/graph.db`.

OpenCode 2: hooks `prompt` (warm-up), `context` and `compaction` (the package in `system` as `{ type: "text", text }`). OpenCode 1.18.29+: the same file, the `server()` method (`chat.message`, `experimental.chat.system.transform`, `experimental.session.compacting`). The plugin does not rewrite the user's message text.

Overrides: `CTXSPAN_BIN`, `CTXSPAN_SPAN_BUDGET` (1…200, default 40), `CTXSPAN_SPAN_TIMEOUT_MS` (default 8000). The same fields can be passed as plugin options: `bin`, `budget`, `timeoutMs`.

Checking the file without OpenCode: `node --experimental-strip-types --test plugins/opencode/ctxspan.test.ts`.

---

## Related documents

- [V0.7.md](V0.7.md)
- [V0.1.md](V0.1.md)
- [V0.2.md](V0.2.md)
- [V0.3.md](V0.3.md)
- [DEV.md](DEV.md)
