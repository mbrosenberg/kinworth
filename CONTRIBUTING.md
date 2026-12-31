# Contributing

Thank you for helping. Bug reports, fixes, documentation, and new statement importers are all welcome.

## Before you start

- For a small fix, open a pull request directly.
- For a new feature, a schema change, or a new dependency, open an issue first so the approach is agreed before you write the code.
- Report a security problem privately. See [SECURITY.md](SECURITY.md).

## Never share real financial data

This project handles bank statements and net worth. Issues, pull requests, tests, fixtures, and screenshots must only contain made-up data.

- Use synthetic ISINs such as `IE00SYNTH001`, and names such as `Person A` and `Bank Alpha`.
- Do not commit a ledger, a key file, or a broker export. `.gitignore` excludes `*.db` and `*.csv` outside `fixtures/`.
- Do not write names of real people into code, documentation, or examples.

## Set up

You need Node.js 26, a C compiler, Perl, and `make`. `rustup` installs the pinned Rust version by itself.

```bash
cargo run -p kinworth-server      # API on http://127.0.0.1:8080
cd apps/web && npm ci && npm run dev  # dashboard with hot reload
```

[Development](docs/development.md) describes the structure, the tests, and the command line.

## Rules of the code

- **Money is `Decimal`.** Never use floating point for an amount in Rust. Amounts are stored and sent as text. The dashboard adds them with the helpers in `apps/web/src/decimal.ts`.
- **A missing value stays missing.** Do not guess a price or an exchange rate, and do not count an unknown amount as zero. Show what is missing.
- **Old ledgers keep opening.** A schema change raises `SCHEMA_VERSION`, migrates in place without losing a row, can run twice, comes with a `schema_vNN.rs` test, and is listed in [docs/database.md](docs/database.md).
- **Network access is limited** to the services listed in [Prices](docs/prices.md#sources). No telemetry, and no amounts or names in a request.
- **Two languages.** Every visible text is in `apps/web/src/i18n/en.ts` and `de.ts`, with the same keys in the same order. A test rejects text written into a component. The German text says “Sie”. Code, comments, documentation, and commit messages are English.
- Comments explain why, not what.

## Check your change

These are the checks CI runs:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

cd apps/web
npm test
npm run typecheck
npm run build
```

`npm test` in `apps/web` runs every `*.test.ts` and `*.test.tsx` file under `src`. Shared render helpers and sample books are in `src/testRender.tsx`, `src/testMarkup.tsx`, and `src/testData.ts`. The browser tests are described under [Tests](docs/development.md#tests).

## Pull requests

- Work on a branch with a short descriptive name, such as `fix/split-import`.
- Keep one topic per pull request, and add a test that fails without your change.
- Write commit subjects as [Conventional Commits](https://www.conventionalcommits.org/): `feat:`, `fix:`, `docs:`, `refactor:`, `test:`, `chore:`.
- Update the documentation when behavior, configuration, or the schema changes.

## License

Contributions are accepted under the [Apache License 2.0](LICENSE), as described in section 5 of the license. There is no separate contributor agreement.
