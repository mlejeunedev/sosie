# Detection corpus

Labeled columns used to measure sosie's detection (`tests/detection_eval.rs`) and to train the model (`tools/sosie-train`). Plan: `docs/ML_DETECTION.md`.

Not in the published crate (`include` in `Cargo.toml` only lists `src/` and the top-level files).

Both corpora are **generated**, with synthetic values only (`tools/sosie-train`):

```bash
cargo run -p sosie-train --release -- corpus        # columns.jsonl (column detection)
cargo run -p sosie-train --release -- text-corpus   # text/fr.jsonl, text/en.jsonl (NER spike)
```

## Format

`*.jsonl` files, one column per line:

```json
{"schema": "sylius", "table": "sylius_customer", "column": "first_name", "sql_type": "varchar", "samples": ["Claire", "Théo"], "label": "first_name"}
```

| Field | Meaning |
|---|---|
| `schema` | Source schema. Train/validation split is done **by schema**, never by column. |
| `table`, `column` | Names as found in the source schema. |
| `sql_type` | Declared SQL type (`varchar`, `text`, `int`, `json`…). |
| `samples` | Up to 200 non-null values. **Never real personal data**: synthetic values only. |
| `label` | One of the labels below. |

## Labels

Same list, same order as `LABELS` in `src/scan/model.rs`:

`none`, `email`, `first_name`, `last_name`, `full_name`, `phone`, `iban`, `bic`, `ip`, `address_line`, `city`, `postcode`, `date_shift`, `siret`, `siren`, `vat`, `secret`, `free_text`.

- `none`: not sensitive.
- `secret`: passwords, tokens, keys (`null` preset).
- `free_text`: free text that may contain personal data (review, no preset).

## Free-text corpus (`text/*.jsonl`)

One document per line, entity offsets in **bytes** of the UTF-8 text:

```json
{"lang": "fr", "text": "Bonjour Claire Martin…", "entities": [{"start": 8, "end": 21, "label": "PER"}]}
```

Labels: `PER`, `LOC`, `ORG` (scored against NER models by `crates/sosie-ner/examples/ner_eval.rs`) and `ADDRESS`, `EMAIL`, `PHONE`, `IBAN` (sosie's rules).
