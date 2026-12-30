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

1. Set the version in `[workspace.package]` of `Cargo.toml`, run `cargo check` to update `Cargo.lock`, and merge.
2. Tag the commit on `main`:

   ```bash
   git tag v1.2.3
   git push origin v1.2.3
   ```

The version has to be higher than every existing tag. After the first release, make the container package public in its settings on GitHub, or nobody else can pull the image.

The release workflow runs all checks, builds the archive for 64-bit ARM Linux and the images for `amd64` and `arm64`, and publishes the release. The tag has to match the version. A tag such as `v1.2.3-rc.1` becomes a pre-release and leaves the image tag `latest` alone.

To try the workflow, start it by hand without a tag. It then builds everything and publishes nothing.
