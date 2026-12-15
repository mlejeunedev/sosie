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

Sosie replaces personal data with fake but plausible values. It comes as two programs:

| | **`sosie` CLI** | **Sosie desktop app** (preview) |
|---|---|---|
| For | developers, CI | anyone who shares documents |
| Input | a MySQL `mysqldump` dump | a PDF, Word, CSV, text or Markdown file |
| Output | an anonymized SQL dump, ready to import | an anonymized copy of the document |
| How | a YAML config, checked in CI | drop the file, review, export |
| Install | `cargo install --locked sosie` (3 MB) | from source for now ([below](#desktop-app-preview)) |

Both run entirely on your machine: no server, no account, no upload. The rest of this page covers the CLI first; see [Desktop app](#desktop-app-preview) and [AI models](#ai-models) further down.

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

## Desktop app (preview)

An offline app to share a letter, a contract or a CSV export without the personal data in it.

1. **Drop a document**: PDF with text, Word (`.docx`), CSV, text or Markdown.
2. **Review**: every value found is highlighted by type (person, organization, place, e-mail, phone, IBAN…). Untick what should stay, add what was missed. A CSV column can be kept or masked in one click.
3. **Export a copy**: values become labels (`[PERSON_1]`, in French or English) or realistic fake names, the same value always getting the same replacement. The original is never modified. An optional correspondence table, written to a separate file, maps labels back to the original values.

In a PDF, masked text is **removed from the file**, not hidden under a black box, and metadata, bookmarks, comments, form fields and attachments are dropped. The copy is read back before it is saved: if a masked value is still in it, no copy is written.

The app follows the system's light or dark appearance, or keeps the one you pick.

**Run it from source** (macOS, Windows, Linux):

```bash
apps/sosie-desktop/packaging/fetch-model.sh   # downloads the AI model (1.1 GB, checked by SHA-256)
cargo run --release -p sosie-desktop
```

Without the model, the app still works with rules only (e-mails, phones, IBANs, known first names and cities…). Packaging scripts for `.dmg`, Windows installer, `.deb` and `.tar.gz` are in [`apps/sosie-desktop/packaging`](apps/sosie-desktop/packaging/README.md).

**Status**: being tested on macOS; Windows and Linux builds compile but have not been tried on real machines yet; packages are not signed. No downloadable release yet.

**Limits**: scanned PDFs are refused (no OCR yet), and text inside images (a logo, a signature, a scan) is not masked.

## AI models

Rules come first everywhere: validators (IBAN, SIRET, e-mail…), keywords and open-data dictionaries (INSEE first and last names, French towns). Models only add what rules miss, and they run locally.

| | Column model | Named-entity model |
|---|---|---|
| Used by | `sosie init` / `sosie check` (CLI) | the desktop app |
| Finds | sensitive columns with opaque names (`CLI_NM`, `fname`) | names of people, organizations and places in free text |
| What it is | a small network trained in Rust with [Burn](https://burn.dev) | [XLM-RoBERTa base NER](https://huggingface.co/Davlan/xlm-roberta-base-ner-hrl), run with [Candle](https://github.com/huggingface/candle) |
| Size | ~260 KB, inside the binary | 1.1 GB, shipped with the app |
| Guard rail | can only raise a score; its suggestions always land in `review:` | each finding is shown to you before export |
| Turn off | `--no-model` or `defaults.model: off` | remove the model folder |

The column model is in the next CLI release (see [`CHANGELOG.md`](CHANGELOG.md)). The CLI never depends on Candle, Burn or a GUI toolkit: `cargo install sosie` stays small. Details: [`docs/ML_DETECTION.md`](docs/ML_DETECTION.md).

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
