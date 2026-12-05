# Releasing & Evolution Playbook

This document defines Veil's versioning contract, commit workflow, release checklist, and phased roadmap so every release stays predictable, auditable, and compatible with plugins and Agent integrations.

---

## 1. Versioning & Compatibility Policy

Veil follows **Semantic Versioning (`MAJOR.MINOR.PATCH`)** alongside an explicit **Protocol Version (`protocol_version`)**:

| Track | Cadence / Meaning | Compatibility Promise |
| :--- | :--- | :--- |
| **`0.1.x` (Patch)** | Bug fixes, Windows/WSL2 polish, UI tweaks, docs & CI improvements | Drop-in upgrade; zero breaking changes to config, CLI, plugins, or Agent hooks |
| **`0.2.0`, `0.3.0` (Minor)** | Planned milestone capabilities (e.g. `veil plugin install`, Scoop/WinGet, registry, macOS/Linux backends) | Additive changes preferred; any config migration must auto-upgrade safely |
| **`1.0.0+` (Major)** | Stable multi-platform runtime & frozen v1 ABI | Strict SemVer backwards compatibility |
| **`protocol_version` (`1`)** | Wire schema between `veil` kernel, `veil-sdk` plugins, and `integrations/` | Additive-only during `0.x`; only incremented on true wire-breaking changes |

### Immutable Tags Rule
- **Never force-push, delete, or re-point an already-published `vX.Y.Z` release tag.**
- Once `vX.Y.Z` is live on GitHub Releases, any follow-up fix goes into `vX.Y.(Z+1)` (or the next minor version).

---

## 2. Branching & Commit Conventions

- **Trunk-based `main`**: `main` must always build cleanly and pass all 3 OS CI checks (`windows-latest`, `ubuntu-latest`, `macos-latest`).
- **Conventional Commits** (used to auto-generate GitHub Release Notes):
  - `feat(scope): ...` — user-visible new capability
  - `fix(scope): ...` — bug fix
  - `perf(scope): ...` — performance improvement
  - `refactor(scope): ...` — internal restructure with no behavior change
  - `docs: ...` / `test: ...` / `chore: ...` — docs, tests, tooling, CI, releases
- **Changelog discipline**: record notable user-facing changes under `## [Unreleased]` in [CHANGELOG.md](CHANGELOG.md) as they land.

---

## 3. Standard Release Checklist (5 Steps)

### Step 1 — Bump Version & Finalize Changelog
1. Update `[workspace.package].version` in root [Cargo.toml](Cargo.toml) (and any independent plugin versions if applicable).
2. In [CHANGELOG.md](CHANGELOG.md):
   - Rename `## [Unreleased]` changes into `## [X.Y.Z] - YYYY-MM-DD`.
   - Add a fresh empty `## [Unreleased]` heading at the top.

### Step 2 — Local Full Verification
```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo build --workspace --bins
cargo test --workspace
node integrations/test-hooks.mjs
```
Optional local portable bundle dry-run:
```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\package-windows.ps1 -Version vX.Y.Z
```

### Step 3 — Push `main` & Confirm Green CI
```bash
git add Cargo.toml CHANGELOG.md
git commit -m "chore(release): prepare vX.Y.Z"
git push origin main
```
Wait for the `CI` workflow on `main` to pass **3/3** (`windows-latest`, `ubuntu-latest`, `macos-latest`).

### Step 4 — Tag & Trigger Automated GitHub Release
```bash
git tag -a vX.Y.Z -m "vX.Y.Z"
git push origin vX.Y.Z
```
Pushing `v*` automatically runs [.github/workflows/release.yml](.github/workflows/release.yml), which builds the workspace in release mode, packages the self-contained portable bundle via [scripts/package-windows.ps1](scripts/package-windows.ps1), computes `SHA256SUMS.txt`, and publishes the GitHub Release with uniform title **`vX.Y.Z`** (`name: ${{ github.ref_name }}`, never prefixed with `Veil `) and auto-generated notes.

### Step 5 — Post-Release Smoke Check
1. Verify both `veil-vX.Y.Z-windows-x86_64.zip` and `SHA256SUMS.txt` are attached on the GitHub Releases page.
2. Smoke-test upgrade/install using `install.ps1`:
   ```powershell
   .\install.ps1 -Version vX.Y.Z
   veil --version
   veil doctor
   ```

---

## 4. Evolution Roadmap

| Stage | Target Version | Focus |
| :--- | :--- | :--- |
| **Stage 1 — Stabilization** | `v0.1.x` | Real-world Windows HiDPI / multi-monitor / WSL2 polish, bug fixes, rock-solid core UX |
| **Stage 2 — Ecosystem Tooling** | `v0.2.0` | `veil plugin install / update / remove` (GitHub repo, URL, local zip) with upfront permission approval UI; Scoop & WinGet manifests; optional in-app update notice |
| **Stage 3 — Open Community & Cross-Platform** | `v0.3.0+` | Static GitHub-hosted plugin catalog (`veil-registry`) + Control Center `Discover` tab; Claude Code Plugin Marketplace submission; native macOS & Linux platform backends |
