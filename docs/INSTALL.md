# Install, upgrade and uninstall ctxspan

> **Product:** ctxspan. One binary; no Rust, no server, no network in the app.
> Pull requests that change the installer, formula, manifest or Docker image run
> `.github/workflows/packaging-selftest.yml`.

## Pick a method

| Platform | Method | Who updates it |
|----------|--------|----------------|
| macOS, Apple Silicon or Intel | Homebrew tap | `brew upgrade ctxspan` |
| macOS / Linux | curl installer | re-run it or `ctxspan upgrade` |
| Windows 10/11 x64 | Scoop | `scoop update ctxspan` |
| Linux/macOS, CI, no install | Docker | pull a new tag |
| air-gapped / old distro | manual release file | replace the file by hand |

Every method below installs a **prebuilt** binary. A release publishes five
files plus `SHA256SUMS`:

| File | Runs on |
|------|---------|
| `ctxspan-linux-x86_64` | Linux x86_64, glibc 2.35+ (Ubuntu 22.04, Debian 12, RHEL 9, …) |
| `ctxspan-linux-aarch64` | Linux arm64 (Graviton, Ampere), glibc 2.35+ |
| `ctxspan-macos-aarch64` | macOS 11+ on Apple Silicon |
| `ctxspan-macos-x86_64` | macOS 11+ on Intel |
| `ctxspan-windows-x86_64.exe` | Windows 10/11 x64 (MSVC build) |

Not published: Linux musl/Alpine, Windows arm64 (Scoop runs the x64 file under
emulation), 32-bit anything. `scripts/build-binaries-macos.sh` and
`scripts/build-binaries-ubuntu.sh` also build a mingw Windows file for local testing;
the release uses MSVC.

Verify a download against the checksum file:

```bash
sha256sum -c SHA256SUMS --ignore-missing    # GNU coreutils
shasum -a 256 -c SHA256SUMS                 # macOS
ctxspan --version                           # must print the release version
```

## curl installer

```bash
curl -fsSL https://raw.githubusercontent.com/e-sulimenko/ctxspan/main/scripts/install.sh | sh
```

Prefer to read it first:

```bash
curl -fsSL https://raw.githubusercontent.com/e-sulimenko/ctxspan/main/scripts/install.sh -o install.sh
sh install.sh --dry-run
sh install.sh
```

Flags:

```
--version VERSION     install 0.10.0 or v0.10.0 instead of the latest release
--prefix DIR          install into DIR/bin (default: $HOME/.local)
--install-dir DIR     install directly into DIR (overrides --prefix)
--releases-url URL    mirror; default $CTXSPAN_RELEASES_URL or GitHub
--dry-run             resolve and print the plan; write nothing
--uninstall           remove the installed binary (exit 0 if absent)
--keep-prev           keep the previous binary as ctxspan.prev
--force               reinstall even when the version matches
```

Environment:

| Variable | Effect |
|----------|--------|
| `CTXSPAN_INSTALL_DIR` | exact install directory (wins over flags) |
| `CTXSPAN_RELEASES_URL` | release mirror base URL |
| `CTXSPAN_OS`, `CTXSPAN_ARCH` | test hooks; not for users |
| `NO_COLOR`, `CI` | quieter output |

Behaviour:

- **No root.** The script never elevates privileges and never edits shell rc
  files. If the directory is not writable it exits 5 and suggests `--prefix`.
- **Checksum is mandatory.** A missing `SHA256SUMS`, a missing line for the
  asset or a hash mismatch exits 4 and leaves the previous binary untouched.
- **Atomic replace.** The file is downloaded to a temp file in the destination
  directory, verified, smoke-tested with `--version`, then moved into place.
- **PATH is a hint.** It prints the line to add; it does not add it.
- Windows Git Bash is rejected on purpose: use Scoop or `scripts/install.ps1`.

Exit codes: `0` ok · `1` usage · `2` unsupported platform · `3` resolve or
download failed · `4` checksum failed/missing · `5` install dir not writable ·
`6` smoke test failed.

Uninstall:

```bash
sh install.sh --uninstall          # same --prefix/--install-dir rules
rm -rf ~/.ctxspan                  # home config (optional)
rm -rf your-repo/.ctxspan          # per-repo graph (optional)
```

## Homebrew

```bash
brew install e-sulimenko/tap/ctxspan
ctxspan --version
brew test ctxspan
brew upgrade ctxspan
brew uninstall ctxspan
brew untap e-sulimenko/tap
```

The formula lives in the personal tap `e-sulimenko/homebrew-tap`, not in
homebrew-core: core requires a notability level (stars/forks/dependents) the
project does not have yet. The formula in this repository
(`Formula/ctxspan.rb`) is generated from the release `SHA256SUMS` by
`scripts/release/render_packaging.py`; the release-packaging workflow renders it
in this repository and opens a reviewed PR changing `Formula/` and `bucket/`.
Copying those files into the tap/bucket repositories is a manual step from the
external checklist. Check the formula locally with `ruby -c Formula/ctxspan.rb`,
`brew style` and `brew audit --strict`.

### Packaging placeholders

`Formula/ctxspan.rb` and `bucket/ctxspan.json` are **generated artifacts**, not
hand-maintained files. Until the first release publishes `SHA256SUMS` they carry
the literal placeholders `__SHA256_LINUX_X86_64__`, `__SHA256_MACOS_AARCH64__`,
`__SHA256_WINDOWS_X86_64__` and the other asset keys. Consequences:

- `brew install` / `scoop install` from the checked-in files do not work before
  the packaging PR fills the real hashes — install from the tap/bucket after that
  PR is merged, or use the curl installer/Docker meanwhile.
- `python3 scripts/release/render_packaging.py --version <tag> --sums SHA256SUMS
  --root . --check` reports drift (`exit 1`) by design until those placeholders
  are replaced. After a real render it returns `0`, and a mutated hash returns `1`.
- Verifying a real release: download `<asset>` and `SHA256SUMS` from the release,
  run `sha256sum -c SHA256SUMS --ignore-missing` (or `shasum -a 256 -c`), and
  compare the four `sha256` values in `Formula/ctxspan.rb` and the Scoop `hash`
  with the file. `render_packaging.py --self-test` runs the whole pipeline on
  synthetic hashes without network access.

## Scoop

```powershell
scoop bucket add ctxspan https://github.com/e-sulimenko/scoop-bucket
scoop install ctxspan
ctxspan --version
scoop update ctxspan
scoop uninstall ctxspan
scoop bucket rm ctxspan
```

`bucket/ctxspan.json` is generated like the formula, declares `checkver.github`
and `autoupdate`, and installs `ctxspan.exe` with a `ctxspan` shim. On Windows
arm64 Scoop installs the x64 file and Windows emulates it; there is no native
arm64 asset.

Without Scoop, `scripts/install.ps1` is the fallback:

```powershell
$env:CTXSPAN_RELEASES_URL = "https://github.com/e-sulimenko/ctxspan/releases"  # optional
.\install.ps1 -Version v0.10.0 -Prefix "$env:LOCALAPPDATA\ctxspan\bin"
.\install.ps1 -DryRun
```

## Docker

The image is built from source (multi-stage, distroless, non-root) and needs no
network at runtime. `index` writes `.ctxspan/`; mount the repository and the
graph directory:

```bash
# build the graph on the host (sources read-only); the image's WORKDIR is /repo
mkdir -p "$PWD/.ctxspan"            # host-owned; Docker would create it as root
docker run --rm --network none \
  -v "$PWD:/repo:ro" -v "$PWD/.ctxspan:/repo/.ctxspan" \
  --user "$(id -u):$(id -g)" \
  ghcr.io/e-sulimenko/ctxspan:0.10 index

# impact from a diff produced on the host (no git inside the image)
git diff --name-only origin/main | docker run --rm -i --network none \
  -v "$PWD:/repo" --user "$(id -u):$(id -g)" \
  ghcr.io/e-sulimenko/ctxspan:0.10 impact --stdin --format markdown

docker run --rm --network none -v "$PWD:/repo" \
  --user "$(id -u):$(id -g)" ghcr.io/e-sulimenko/ctxspan:0.10 coverage
docker run --rm ghcr.io/e-sulimenko/ctxspan:0.10 --version
```

`index` with no path auto-creates `.ctxspan/` in the working directory; pass an
explicit path (`index /repo/other`) only after `ctxspan init` has created a
config there.

Permissions (Linux):

- The image runs as `nonroot` (uid 65532). When `index` writes into a bind mount,
  either pass `--user "$(id -u):$(id -g)"` (shown above) or make the mount
  writable for that uid. Without it: `Permission denied` creating `/repo/.ctxspan`.
- The separate `-v "$PWD/.ctxspan:/repo/.ctxspan"` mount must exist on the host
  **before** the first run. Docker creates a missing bind-mount source as
  `root:root`, and then the non-root process cannot create `graph.db` inside it.
  Run `mkdir -p "$PWD/.ctxspan"` first, or simply mount the whole repo
  (`-v "$PWD:/repo"`) and let `index` create `.ctxspan/` as your uid.
- `CTXSPAN_HOME=/tmp/ctxspan` is writable inside the container, so the home
  config never lands in the bind mount.

Notes:

- On macOS the VM maps ownership already, but `--user` is harmless and keeps the
  commands identical across platforms.
- `CTXSPAN_HOME=/tmp/ctxspan` is set inside the image, so nothing is written to
  a mounted `$HOME`.
- No `git`, `curl` or shell in the image: `impact --since/--staged`,
  `ctxspan setup` and `ctxspan upgrade` are unavailable. Use `--files`/`--stdin`;
  run `setup` on the host.
- MCP stdio is not supported in the container (it exits with stdin); install the
  binary on the host for MCP.
- The image is 15.7 MB on amd64 (`docker image inspect .Size`; ≤ 60 MB gate in
  CI). Tags: `vX.Y.Z`, `X.Y`, `latest` (prereleases do not move `latest`).
- Local build: `docker build -t ctxspan:dev .` and
  `docker buildx build --platform linux/arm64 --load -t ctxspan:dev .`.

## Upgrade

```bash
ctxspan upgrade --check   # current vs latest release, no download
ctxspan upgrade           # download, verify SHA256SUMS, replace this binary
```

- Checksum is mandatory: the release must publish `SHA256SUMS` with an entry for
  this OS/arch, and the downloaded file must match. A mismatch removes the
  partial download and keeps the current binary.
- A Homebrew/Scoop/Nix/Snap binary is not overwritten: the command tells you to
  use the package manager. `--force` overrides (with a warning).
- A build whose version carries a suffix (`0.10.0-dev`, `0.10.0-dirty`,
  `SNAPSHOT`, …) needs `--force`. A plain local `cargo build` reports `0.10.0`
  and is treated like a release build.
- `CTXSPAN_UPGRADE_FILE=<path>` is a development hook: it replaces the binary
  from a local file and bypasses the network, manifest and checksum.
- Manual rollback: keep a copy (`install.sh --keep-prev` writes
  `ctxspan.prev`), or install the previous version explicitly
  (`install.sh --version v0.9.6`).

## Manual install

1. Download the file for your system from
   <https://github.com/e-sulimenko/ctxspan/releases>.
2. macOS/Linux: `mv ctxspan-macos-aarch64 ctxspan && chmod +x ctxspan`, then move
   it to a directory on `PATH` (`~/.local/bin`, `/usr/local/bin` — the latter
   needs your own permission decision).
3. Windows: keep `ctxspan.exe`.
4. macOS browser downloads carry a quarantine flag:
   `xattr -d com.apple.quarantine ctxspan`.
5. `ctxspan setup`, then restart the editor.

## Managed installs (brew / scoop)

`ctxspan setup` copies the **running** binary into `~/.local/bin` and writes the
MCP entry and OpenCode plugin pointing at that copy. After `brew upgrade` or
`scoop update` the copy is stale. Options:

1. Re-run `ctxspan setup` after every package-manager upgrade.
2. Point the host config at the stable path instead, for example
   `command: ["/opt/homebrew/bin/ctxspan", "serve"]` (or `$(brew --prefix)/bin/ctxspan`).
3. Docker needs no `setup`; MCP is host-only.

A future release will teach `setup` not to copy for managed installs.

## Troubleshooting

| Symptom | Cause / fix |
|---------|-------------|
| `no prebuilt release asset for ...` (exit 2) | Unsupported OS/arch. Use a supported platform, Docker, or build from source. |
| `release ... publishes no SHA256SUMS` (exit 4) | Old release or a mirror missing the file. Pin a release that publishes it; do not disable checksums. |
| `checksum mismatch` (exit 4) | Truncated/corrupt download, proxy or antivirus rewrite. Retry; if it persists, report it — never bypass. |
| 404 on `--version` | That tag has no such asset, or old `v1.0.x` tags are still "latest". Pass an explicit recent `--version`. |
| `permission denied` on `/usr/local` (exit 5) | Use `--prefix "$HOME/.local"`; the installer never uses root escalation. |
| `GLIBC_2.xx not found` | The Linux asset needs glibc 2.35+. Build from source on older distros. |
| macOS `cannot be opened because the developer cannot be verified` | Browser downloads only: `xattr -d com.apple.quarantine ctxspan`. curl downloads are not quarantined. |
| `command not found` right after install | The shell caches binaries: `hash -r`, or open a new terminal. Check the PATH hint. |
| Docker: `permission denied` writing `.ctxspan` | Add `--user "$(id -u):$(id -g)"` (Linux bind mounts). If `.ctxspan` was created by an earlier run, remove the root-owned dir or pass `--user root` once; for the read-only-repo + separate-mount form run `mkdir -p "$PWD/.ctxspan"` first. |
| Docker: `impact --since` fails | No git in the image; produce the diff on the host and use `--stdin`. |
| arm64 Mac runs the Intel build under Rosetta | Install `ctxspan-macos-aarch64` (or `uname -m` to check). |

## Publishing (external checklist)

These steps need repositories, tags and registry rights that CI does not have in
a development session:

1. Tag and push `v0.10.0` (`git tag`, `git push origin v0.10.0`); the `guard` job
   requires the tag to equal `Cargo.toml`'s workspace version. Wait for five
   assets and `SHA256SUMS`.
2. Make sure GitHub's "latest" release is this one, not an old `v1.0.x` tag.
3. Create `e-sulimenko/homebrew-tap`, copy `Formula/ctxspan.rb`, run
   `brew install`, `brew test`, `brew audit --strict`.
4. Create `e-sulimenko/scoop-bucket`, copy `bucket/ctxspan.json`, run
   `scoop install`, `scoop checkver`, `scoop update`.
5. Push the first image to `ghcr.io/e-sulimenko/ctxspan`, make the package
   public, run it on amd64 and arm64, check `docker buildx imagetools inspect`.
6. Run `curl … | sh` on clean Linux and macOS (Intel and Apple Silicon) machines.
7. Optional: a Docker Hub mirror, a PAT for automated tap/bucket sync, and
   build attestations (out of scope for P-14).
