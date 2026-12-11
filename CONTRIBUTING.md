# Contributing

Work on Trailhead is tracked in Trailhead, in the `TRAIL` project. [AGENTS.md](AGENTS.md) has the conventions, for people as much as for agents: commit titles, the lints, and how tasks are claimed and closed. [docs/PLAN.md](docs/PLAN.md) is the source of truth for the architecture and the order of work.

## Checks

```sh
cargo test
cargo clippy --all-targets
cargo fmt --all
```

`cargo test` covers the engine and the whole factory lifecycle on in-memory fakes. Tests that touch real services are `#[ignore]`d and run as mise tasks (`mise run test-live-sprites`, `mise run test-live-daemon`), with secrets from Bitwarden through fnox. Work on Trailhead is tracked in Trailhead, in the `TRAIL` project; [AGENTS.md](AGENTS.md) has the conventions for agents working here.

CI (`.github/workflows/ci.yml`) runs `cargo fmt --all -- --check`, `cargo clippy --all-targets --locked -- -D warnings` and `cargo test --locked` on every pull request and push to `main`, and checks that the published crates package (`cargo package -p trailhead-model -p trailhead-core -p trailhead-client -p trailhead-log`). The factory's crates aren't published yet.

The docs in `docs/` are also a book, built with mdBook and published to the [docs site](https://lanesawyer.github.io/trailhead/) by `.github/workflows/docs.yml`, which builds them on pull requests that touch them and deploys from `main`. `mise run docs` builds them locally and `mise run docs-serve` previews them (a plain `mdbook serve` fails or draws no diagrams on a fresh clone, because the git-ignored `mermaid.min.js` is unpacked by the docs tasks). A new page has to be listed in `docs/SUMMARY.md`; the build fails on a listed page that doesn't exist.

## Releasing

Releases are cut from GitHub Actions; there's nothing to do locally.

1. Run the **Release** workflow on `main` (Actions → Release → Run workflow). Leave the version empty to take the next version [git-cliff](https://git-cliff.org) calculates from the conventional commits since the last tag (`feat` and breaking changes bump the minor version while we're pre-1.0, everything else the patch), or enter one to override it.
2. It sets every crate to that version, regenerates [CHANGELOG.md](CHANGELOG.md) from `cliff.toml`, commits `chore(release): vX.Y.Z` to `main`, and pushes the tag.
3. It then builds `trailhead` Linux binaries (x86_64 and arm64) and a static `trailhead-daemon` (`trailhead-daemon-vX.Y.Z-x86_64-unknown-linux-musl`, with a `.sha256` beside it, which the factory's control plane downloads and verifies), publishes `trailhead-model`, `trailhead-core`, `trailhead-client`, `trailhead-log`, `trailhead-server` and `trailhead` to crates.io, and creates a GitHub release with that version's changelog and the binaries.

Publishing needs a crates.io API token in the `CARGO_REGISTRY_TOKEN` repository secret, and the Release workflow needs to be able to push to `main`.
