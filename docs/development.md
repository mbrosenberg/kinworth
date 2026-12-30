# Development

## Structure

| Path | Content |
| --- | --- |
| `crates/kinworth-core` | Statement parsers, encrypted ledger, positions, prices, and valuation |
| `crates/kinworth-app` | Views and commands that the server offers to the dashboard |
| `crates/kinworth-cli` | Command line for import, prices, and totals |
| `apps/server` | HTTP server (axum): sign-in, API, scheduler, dashboard files |
| `apps/web` | Dashboard (React, TypeScript, Vite, Tailwind CSS) |
| `e2e` | Browser tests (Playwright) |
| `deploy` | Service file, installer, and backup script |

The dashboard computes nothing about the ledger that the server can compute, apart from the person view and the planning pages. Amounts are decimal text all the way, never floating point.

## Run it

```bash
cargo run -p kinworth-server             # API on http://127.0.0.1:8080
cd apps/web && npm ci && npm run dev     # dashboard with hot reload
```

Without a running server the development dashboard shows made-up sample data.

## Tests

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

cd apps/web
npm test
npm run typecheck
npm run build
```

The browser tests start the real server with an empty ledger, run through the setup, and add a made-up household. They contact no price service.

```bash
cargo build --release -p kinworth-server
(cd apps/web && npm ci && npm run build)
cd e2e && npm ci && npx playwright install --with-deps chromium && npm test
```

CI runs all of this for each pull request. Changes to documentation alone skip it.

## Languages

Every visible text is in `apps/web/src/i18n/en.ts` and `de.ts`. Tests reject text written into a component, a missing key, and a placeholder that differs. To add a language, copy `en.ts`, translate it, and add it to the list in `apps/web/src/i18n`.

## Command line

`kinworth` works on a ledger file directly. Stop the server first, or work on a copy.

```bash
cargo run -p kinworth-cli -- --help
cargo run -p kinworth-cli -- summary --db kinworth.db
```

For an encrypted ledger, put the household password into `KINWORTH_PASSWORD`. The flag `--password` works too, but other users of the machine can see it while the command runs. A ledger that the command line creates is not encrypted. The first setup of the server encrypts it.

## Release

Every merge to `main` publishes a release. The workflow does not commit back to `main`.

1. If the version in `[workspace.package]` of `Cargo.toml` is higher than the latest `vX.Y.Z` tag, and that version has no tag yet, that version is used. Raise it when you want a minor or major release, and run `cargo check` to update `Cargo.lock`.
2. Otherwise the patch number of the latest stable tag is increased by one. After `v0.1.1`, the next ordinary merge becomes `0.1.2`.
3. The workflow runs all checks again, builds the archive for 64-bit ARM Linux and the images for `amd64` and `arm64`, and pushes the images without a tag.
4. It signs the archive, the package list, and the image. If this fails, nothing is released.
5. It creates the tag, publishes the release, and then tags the image that was signed.

A commit that already has a `v*` tag is not released again. Pre-release tags such as `v0.1.2-rc.1` do not count as the latest stable version. The release tag, the archive name (`kinworth-<version>-linux-arm64.tar.gz`), the GitHub Release title, and the container tags (`v<version>` and `latest`) all use the version chosen above. The server and the command line still report the version from `Cargo.toml` with `--version`.

A version such as `1.2.3-rc.1` becomes a pre-release and leaves the image tag `latest` alone. After the first release, make the container package public in its settings on GitHub, or nobody else can pull the image.

To try the workflow, start it by hand. It then builds everything and publishes nothing. It does not sign either, so signing is only tested by a real release.

Actions and base images are pinned to a digest, and Dependabot raises them. The versions of Zig, `cargo-zigbuild`, and Syft at the top of `release.yml` are raised by hand.
