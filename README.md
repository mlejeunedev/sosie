<div align="center">
  <h1>Sosie</h1>
  <p><strong>Copy your production MySQL database to a developer laptop, without a single real piece of personal data.</strong></p>
  <p><strong>English</strong> · <a href="README_FR.md">Français</a></p>
</div>

<p align="center">
  <a href="https://crates.io/crates/sosie"><img src="https://img.shields.io/crates/v/sosie.svg?style=flat-square" alt="crates.io"></a>
  <a href="https://gitlab.com/mlejeune/sosie/-/pipelines"><img src="https://gitlab.com/mlejeune/sosie/badges/main/pipeline.svg" alt="pipeline"></a>
  <a href="https://github.com/mlejeunedev/sosie/releases"><img src="https://img.shields.io/github/v/release/mlejeunedev/sosie?style=flat-square&label=release" alt="release"></a>
  <a href="LICENSE.md"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg?style=flat-square" alt="license"></a>
</p>

<p align="center">
  <a href="https://github.com/mlejeunedev/sosie">GitHub</a> · <a href="https://gitlab.com/mlejeune/sosie">GitLab</a>
</p>

```text
$ sosie init --from dump.sql --out sosie.yaml
sosie.yaml generated from dump.sql: 16 rule(s), 4 decision(s) to make in `review:`.

$ sosie check --from dump.sql --config sosie.yaml
check OK: 6 tables, no sensitive column without a rule.

$ sosie transform --from dump.sql --config sosie.yaml --out dump_clean.sql
✔ anonymize  16 rows · 6 tables · 0.0s
  address       3 rows · 3 columns
  bank_account  2 rows · 3 columns
  user          5 rows · 6 columns
```

```text
before  (1,'jean.dupont@gmail.com','Jean','Dupont','0612345678','1985-03-14','$2y$13$abcd…','tok_a1b2c3d4e5f6','jeanjean',…)
after   (1,'ines.bertrand.de253d@example.org','Melanie','Lefevre','0687235353','1984-06-09','$2y$13$DEVONLY…',NULL,NULL,…)
```

## Why

Developers need realistic data to reproduce production bugs. The usual options all fall short:

- **Fixtures** never look like production, so the bug you are chasing doesn't show up.
- **A raw production dump** puts customer data on a laptop: a GDPR incident waiting to happen.
- **A homemade SQL script** is slow, and quietly misses the column someone added last month.
- **Existing tools** are heavy to set up or no longer maintained.

Sosie reads your `mysqldump`, replaces sensitive columns with fake but plausible values, and writes back a valid SQL dump. One rule makes it safe: **it refuses to run if a column that looks like personal data has no explicit rule.**

## Features

- **Streaming**: 1 GB and 17 million rows in about 30 s, under 100 MB of RAM (Apple M1 Pro). Works from a file or a pipe.
- **Guided setup**: `sosie init` reads the schema *and* a sample of the data, then writes a ready-to-review config.
- **Safe by default**: `sosie check` fails in CI when a sensitive column has no rule, and `transform` refuses to start.
- **Fakes that look real**: valid IBAN checksums, French phone numbers, addresses, SIREN/SIRET. `UNIQUE` values stay unique, `NOT NULL` is respected, `VARCHAR(n)` lengths fit.
- **Anonymize or pseudonymize**: a throwaway random key per run, or a stable key (`SOSIE_KEY`) for identical output across exports.
- **Nothing else touched**: everything that isn't transformed is copied byte for byte, and the report only holds counters, never a value.

## Quick Start

**Install with Cargo** (Rust from [rustup](https://rustup.rs))

```bash
cargo install --locked sosie
```

<details>
<summary><strong>No Rust? Use a prebuilt binary</strong></summary>

Download the archive for your platform from [GitHub Releases](https://github.com/mlejeunedev/sosie/releases): macOS (Apple Silicon, Intel), Linux x86_64 or Windows x86_64.

```bash
tar xzf sosie-<version>-<platform>.tar.gz
cd sosie-<version>-<platform>
xattr -d com.apple.quarantine ./sosie   # macOS only: the binary isn't signed
sudo mv sosie /usr/local/bin/
sosie --version
```

- **Linux**: the binary needs a recent glibc (Ubuntu 24.04+, Debian 13+). On older systems, use `cargo install`.
- **Windows**: extract the `.zip` and run `.\sosie.exe --version`; add the folder to your `PATH` to call it from anywhere.

</details>

<details>
<summary><strong>Build from source</strong></summary>

```bash
git clone https://github.com/mlejeunedev/sosie.git
cd sosie
cargo build --release
./target/release/sosie --help
```

</details>

**Run**

```bash
mysqldump --single-transaction my_db > dump.sql                           # 1. export the real database
sosie init --from dump.sql --out sosie.yaml                               # 2. generate a starter config
#                                                                           3. review `review:` in sosie.yaml (the only manual step)
sosie check --from dump.sql --config sosie.yaml                           # 4. make sure every sensitive column is covered
sosie transform --from dump.sql --config sosie.yaml --out dump_clean.sql  # 5. produce the anonymized dump
mysql my_db_dev < dump_clean.sql                                          # 6. import it locally
```

Or in one pipe, once the config exists:

```bash
mysqldump my_db | sosie transform --config sosie.yaml > dump_clean.sql
```

Commit `sosie.yaml` with your code. When the schema changes, `sosie check` tells you which new column needs a decision.

## Configuration

`sosie init` writes the file for you. Each column is decided in **one place only**:

```yaml
version: 1
source:
  kind: mysql
mode: anonymize                # or pseudonymize

tables:                        # columns Sosie is sure about
  user:
    email: email
    first_name: first_name
    password: null
    birth_date: { preset: date_shift, days: 365 }

columns:                       # one rule for many columns (`*` = anything)
  "*.phone": phone

exclude:                       # kept as is, never anonymized
  - products.*

review:                        # to decide: `check` fails until this is empty
  order.notes: null            # free text
```

| Section | What it holds | Your job |
|---|---|---|
| `tables` | columns detected with confidence, with their rule | glance at it |
| `columns` | glob patterns, and the `review` lines you confirm | move confirmed lines here |
| `exclude` | harmless columns (product names, descriptions…) | add false positives |
| `review` | uncertain columns, with a cautious default rule | **empty it** |

A rule is `keep`, `null`, `constant("…")` or a preset. Full reference: [`docs/CONFIGURATION.md`](https://gitlab.com/mlejeune/sosie/-/blob/main/docs/CONFIGURATION.md).

## Presets

`hash` · `email` · `first_name` · `last_name` · `full_name` · `phone` · `date_shift` · `iban` · `bic` · `address_line` · `city` · `postcode` · `ip` · `siren` · `siret` · `vat`

Run `sosie presets` to see an example of each:

```text
$ sosie presets
email          example -> romain.garnier.59d199@example.org
phone          0612345678 -> 0650788685
iban           FR7630006000011234567890189 -> FR1124735780902526533963261
siret          73282932000074 -> 98223307438177
...
```

## Anonymize or pseudonymize?

- **`anonymize`** (recommended): a random key per run, thrown away afterwards. Irreversible, and the output changes every time.
- **`pseudonymize`**: the key comes from `SOSIE_KEY` (16+ characters). The same input always gives the same output, which keeps exports consistent with each other. Under GDPR, pseudonymized data is **still personal data**: protect the key.

## Limitations

- MySQL / MariaDB `mysqldump` only.
- Generated values use the `fr_FR` locale only.
- No compressed output: pipe it yourself (`sosie transform … | zstd -o out.sql.zst`).

## Documentation

- [`docs/USAGE.md`](https://gitlab.com/mlejeune/sosie/-/blob/main/docs/USAGE.md): every command, a complete walkthrough, limitations, testing at scale.
- [`docs/CONFIGURATION.md`](https://gitlab.com/mlejeune/sosie/-/blob/main/docs/CONFIGURATION.md): `sosie.yaml` in detail.
- [`CHANGELOG.md`](CHANGELOG.md): release history.

## Contributing

Issues and merge requests are welcome on [GitLab](https://gitlab.com/mlejeune/sosie) or [GitHub](https://github.com/mlejeunedev/sosie). CI runs these three commands:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

To test at scale, generate a 1 GB synthetic dump:

```bash
cargo run --release --example gen_dump -- --size 1G --out fixtures/big/big.sql
```

## License

Licensed under either of MIT or Apache-2.0, at your option. See [`LICENSE.md`](LICENSE.md).
