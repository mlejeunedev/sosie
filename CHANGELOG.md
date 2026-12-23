# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.3.1] - 2026-12-23

### Fixed

- `init`, `check` and `transform` no longer panic on accented values that are 13 bytes long, such as `BâtimentJava`: the French VAT number check sliced them in the middle of a character. In `init`, the crash came at the end of the scan, before the config was written.
- Library: `presets::iban_is_valid` returns `false` on non-ASCII input instead of panicking.
- `date_shift` leaves a date with an absurd year (above 1,000,000) as is, and `iban` ignores symbols when it computes the check digits of a value that is not an IBAN: both used to overflow silently.

## [0.3.0] - 2026-12-15

### Added

- **Model-assisted detection** in `init` and `check`: a small model embedded in the binary (~260 KB, pure Rust inference, no download) suggests columns the rules miss — opaque names (`CLI_NM`, `fname`), neutral names holding names or cities. It can only raise a score and stays in the review zone: its suggestions always go to `review:` with a `model (label, p=…)` comment. `--no-model` and `defaults.model: off` turn it off.
- Content detection of first names, last names, full names and cities through embedded French + English dictionaries built from open data (INSEE, US Census: ~5,600 first names, ~12,500 last names, ~32,700 French communes; review zone).
- More column-name synonyms: `fname`, `lname`, `forename`, `gsm`, `fax`, `cell`, `rib`, `adr`, `addr`, `commune`, `titulaire`, `*_nm`…
- `init` and `check` look **inside** prose columns (`notes`, `comment`…) for emails, phones, IBAN, SIREN/SIRET, VAT numbers, IP addresses, street addresses and names after a civility; the reason says what was found (`text rules (person 50%, phone 50%)`). Review zone only.
- Library: `sosie::text`, the detection and replacement of personal data inside free text (`text::detect`, `text::Redactor` with consistent labels such as `[PERSON_1]` or realistic fakes), with an `EntityModel` trait to plug a NER model.
- Library: `text::PiiKind::Other` (`[DATA_1]`, `[DONNEE_1]` in French), for values added by hand that fit no other kind.
- README: presents the new Sosie desktop app, which anonymizes PDF, Word, CSV and text documents offline, and the AI models. The app is released separately (`desktop-v*` tags) and is not part of this crate: `cargo install sosie` still installs the CLI only.

### Changed

- Library: `scan::classify`, `scan::classify_column` and `scan::render_init_yaml` take a `&scan::Models` (`Models::rules_only()`, `Models::embedded()`, `.with_text(model)`) instead of a `use_model: bool`.
- The crates.io package `include` list is anchored at the crate root (`/README.md`…): a bare pattern also matched nested files.

## [0.2.1] - 2026-12-12

### Added

- French README (`README_FR.md`), linked from the English one and shipped in release archives.

### Changed

- README rewritten: shorter, centered on the problem Sosie solves, with a terminal demo built from real output.
- The crates.io package now only ships the sources, `Cargo.lock`, the READMEs, the license and the changelog (no fixtures, tests, internal docs or CI files).

## [0.2.0] - 2026-10-12

### Added

- `siren`, `siret` and `vat` presets: valid Luhn / VAT keys, input formatting kept, and the same fake SIREN shared by a company's SIREN, SIRET and French VAT number.
- `init` now detects these columns by name (`siret`, `siren`, `vat`/`tva` as a whole word, excluding rates and amounts) and by content, and assigns the preset directly instead of leaving them in `review`.
- `columns:` section: rules matching several columns with a `*` glob on `table.column` (`"*.description": null`). An exact `tables` rule takes precedence; otherwise the first matching pattern, in file order, wins. `check` warns about patterns that match no column.
- `exclude:` section: a quick list of columns to keep as is (`- products.productName`, `- "*.*Description"`), for false positives and harmless data.
- `init` groups a column name that gets the same rule in every table that has it (at least 3) into a single `*.<name>` pattern, and prints a summary (rules, decisions to make).

### Changed

- **`review:` is now a map of default rules**, no longer an informative list: `init` writes each ambiguous column there only (not in `tables`), with a cautious rule (the suggested preset, else `null`) that applies until decided. Deciding means moving the line to `columns:` (rule confirmed) or its key to `exclude:` (column kept as is).
- **`check` now fails while `review:` is not empty.** The legacy list form is still accepted, but blocks `check` the same way: existing configs that kept entries in `review:` must clear them.
- **A column must be decided in one place only**: an entry of `review` or `exclude` that also has a rule in `tables`/`columns` is an error — at load time for identical keys, in `check` and `transform` for overlapping `*` patterns.
- Column names are matched as whole words instead of substrings: `hotel` is no longer a phone (`tel`), `nombre` a last name (`nom`), `is_true` an address (`rue`), `security_level` a social security number (`secu`). Names ending with a metadata word (`_id`, `_type`, `_count`, `_status`, `_verified`, `_at`…) are no longer flagged (`address_id`, `content_type`, `email_verified_at`). Content detection is unchanged.
- IPv6 content detection uses a real address parse: values such as `1:10` or `12:30:00` are no longer taken for IP addresses.

## [0.1.0] - 2026-09-28

First public release.

### Added

- `transform` command: anonymizes or pseudonymizes a `mysqldump` dump in streaming, from a file or stdin, to a file or stdout, without ever loading the dump into memory (only the deduplication state of `UNIQUE` columns grows with the data).
- `init` command: analyzes a dump (column names and a content sample) and generates a starter `sosie.yaml`, with a `review` section for ambiguous columns.
- `check` command: verifies that the config covers every sensitive column of a dump.
- `presets` command: lists available presets with a generated example.
- 13 deterministic presets (`fr_FR` locale): `hash`, `email`, `first_name`, `last_name`, `full_name`, `phone`, `date_shift`, `iban`, `bic`, `address_line`, `city`, `postcode`, `ip`.
- Two modes: `anonymize` (random key on every run) and `pseudonymize` (key read from `SOSIE_KEY`, output stable from one run to the next).
- Per-column rules: `keep`, `null`, `constant("…")` or a preset with parameters; excluded tables via `skip_tables` / `truncate_tables` (structure kept, no rows).
- Safety guards: refuses to run if a sensitive column has no rule, and rejects any secret key (`dsn`, `password`, `key`) in the config file.
- Schema awareness: guaranteed uniqueness of generated values on `PRIMARY KEY` / `UNIQUE` columns, empty string instead of `NULL` on `NOT NULL` columns, `GENERATED` columns ignored.
- Byte-exact rewrite of everything that isn't transformed (byte-for-byte round-trip verified).
- End-of-run report (counters only, never a data value), with per-column detail via `--verbose` and a detailed JSON report.
- Progress bar on stderr (percentage, throughput, ETA, current table), hidden outside a terminal.
- `--dry-run` option: validates the config and the dump without writing the output.
- `gen_dump` example: realistic synthetic dump generator for testing at scale.
- Prebuilt binaries for Linux, macOS (Intel and Apple Silicon) and Windows, published on GitHub Releases.

### Known limitations

- MySQL only, `fr_FR` locale only.
- No compressed output: compress it yourself (`sosie transform … | zstd -o out.sql.zst`).

[Unreleased]: https://github.com/mlejeunedev/sosie/compare/v0.3.0...HEAD
[0.1.0]: https://github.com/mlejeunedev/sosie/releases/tag/v0.1.0
[0.2.0]: https://github.com/mlejeunedev/sosie/releases/tag/v0.2.0
[0.2.1]: https://github.com/mlejeunedev/sosie/releases/tag/v0.2.1
[0.3.0]: https://github.com/mlejeunedev/sosie/releases/tag/v0.3.0
