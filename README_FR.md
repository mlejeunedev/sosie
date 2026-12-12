<div align="center">
  <h1>Sosie</h1>
  <p><strong>Copiez votre base MySQL de production sur un poste de développeur, sans une seule donnée personnelle réelle.</strong></p>
  <p><a href="README.md">English</a> · <strong>Français</strong></p>
</div>

<p align="center">
  <a href="https://crates.io/crates/sosie"><img src="https://img.shields.io/crates/v/sosie.svg?style=flat-square" alt="crates.io"></a>
  <a href="https://gitlab.com/mlejeune/sosie/-/pipelines"><img src="https://gitlab.com/mlejeune/sosie/badges/main/pipeline.svg" alt="pipeline"></a>
  <a href="https://github.com/mlejeunedev/sosie/releases"><img src="https://img.shields.io/github/v/release/mlejeunedev/sosie?style=flat-square&label=release" alt="release"></a>
  <a href="LICENSE.md"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg?style=flat-square" alt="licence"></a>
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
avant  (1,'jean.dupont@gmail.com','Jean','Dupont','0612345678','1985-03-14','$2y$13$abcd…','tok_a1b2c3d4e5f6','jeanjean',…)
après  (1,'ines.bertrand.de253d@example.org','Melanie','Lefevre','0687235353','1984-06-09','$2y$13$DEVONLY…',NULL,NULL,…)
```

## Pourquoi

Pour reproduire un bug de production, il faut des données réalistes. Les solutions habituelles ont toutes un défaut :

- **Les fixtures** ne ressemblent jamais à la production : le bug que vous cherchez n'apparaît pas.
- **Un dump brut de production** met des données clients sur un laptop : un incident RGPD en puissance.
- **Un script SQL maison** est lent et oublie discrètement la colonne ajoutée le mois dernier.
- **Les outils existants** sont lourds à mettre en place ou ne sont plus maintenus.

Sosie lit votre `mysqldump`, remplace les colonnes sensibles par des valeurs fictives mais plausibles, et réécrit un dump SQL valide. Une règle le rend sûr : **il refuse de s'exécuter si une colonne qui ressemble à une donnée personnelle n'a pas de règle explicite.**

## Fonctionnalités

- **Streaming** : 1 Go et 17 millions de lignes en 30 s environ, avec moins de 100 Mo de RAM (Apple M1 Pro). Depuis un fichier ou un pipe.
- **Configuration guidée** : `sosie init` lit le schéma *et* un échantillon des données, puis écrit une configuration prête à relire.
- **Sûr par défaut** : `sosie check` échoue en CI si une colonne sensible n'a pas de règle, et `transform` refuse de démarrer.
- **Des faux qui ont l'air vrais** : IBAN à clé valide, numéros de téléphone français, adresses, SIREN/SIRET. Les valeurs `UNIQUE` restent uniques, `NOT NULL` est respecté, les longueurs `VARCHAR(n)` aussi.
- **Anonymiser ou pseudonymiser** : une clé aléatoire jetée à chaque exécution, ou une clé stable (`SOSIE_KEY`) pour obtenir le même résultat d'un export à l'autre.
- **Rien d'autre n'est touché** : tout ce qui n'est pas transformé est recopié à l'octet près, et le rapport ne contient que des compteurs, jamais une valeur.

## Démarrage rapide

**Installer avec Cargo** (Rust via [rustup](https://rustup.rs))

```bash
cargo install --locked sosie
```

<details>
<summary><strong>Pas de Rust ? Utilisez un binaire précompilé</strong></summary>

Téléchargez l'archive de votre plateforme depuis les [Releases GitHub](https://github.com/mlejeunedev/sosie/releases) : macOS (Apple Silicon, Intel), Linux x86_64 ou Windows x86_64.

```bash
tar xzf sosie-<version>-<plateforme>.tar.gz
cd sosie-<version>-<plateforme>
xattr -d com.apple.quarantine ./sosie   # macOS uniquement : le binaire n'est pas signé
sudo mv sosie /usr/local/bin/
sosie --version
```

- **Linux** : le binaire demande une glibc récente (Ubuntu 24.04+, Debian 13+). Sur un système plus ancien, utilisez `cargo install`.
- **Windows** : extrayez le `.zip` et lancez `.\sosie.exe --version` ; ajoutez le dossier à votre `PATH` pour l'appeler de partout.

</details>

<details>
<summary><strong>Compiler depuis les sources</strong></summary>

```bash
git clone https://github.com/mlejeunedev/sosie.git
cd sosie
cargo build --release
./target/release/sosie --help
```

</details>

**Utiliser**

```bash
mysqldump --single-transaction my_db > dump.sql                           # 1. exporter la vraie base
sosie init --from dump.sql --out sosie.yaml                               # 2. générer une configuration de départ
#                                                                           3. traiter `review:` dans sosie.yaml (la seule étape manuelle)
sosie check --from dump.sql --config sosie.yaml                           # 4. vérifier que chaque colonne sensible est couverte
sosie transform --from dump.sql --config sosie.yaml --out dump_clean.sql  # 5. produire le dump anonymisé
mysql my_db_dev < dump_clean.sql                                          # 6. l'importer en local
```

Ou en un seul pipe, une fois la configuration écrite :

```bash
mysqldump my_db | sosie transform --config sosie.yaml > dump_clean.sql
```

Versionnez `sosie.yaml` avec votre code. Quand le schéma évolue, `sosie check` vous indique quelle nouvelle colonne attend une décision.

## Configuration

`sosie init` écrit le fichier pour vous. Chaque colonne est décidée à **un seul endroit** :

```yaml
version: 1
source:
  kind: mysql
mode: anonymize                # ou pseudonymize

tables:                        # colonnes dont Sosie est sûr
  user:
    email: email
    first_name: first_name
    password: null
    birth_date: { preset: date_shift, days: 365 }

columns:                       # une règle pour plusieurs colonnes (`*` = n'importe quoi)
  "*.phone": phone

exclude:                       # conservées telles quelles, jamais anonymisées
  - products.*

review:                        # à décider : `check` échoue tant que ce n'est pas vide
  order.notes: null            # texte libre
```

| Section | Contenu | Votre rôle |
|---|---|---|
| `tables` | colonnes détectées avec certitude, avec leur règle | y jeter un œil |
| `columns` | motifs glob, et les lignes de `review` que vous confirmez | y déplacer les lignes confirmées |
| `exclude` | colonnes sans risque (noms de produits, descriptions…) | y ajouter les faux positifs |
| `review` | colonnes incertaines, avec une règle prudente par défaut | **la vider** |

Une règle vaut `keep`, `null`, `constant("…")` ou un preset. Référence complète (en anglais) : [`docs/CONFIGURATION.md`](https://gitlab.com/mlejeune/sosie/-/blob/main/docs/CONFIGURATION.md).

## Presets

`hash` · `email` · `first_name` · `last_name` · `full_name` · `phone` · `date_shift` · `iban` · `bic` · `address_line` · `city` · `postcode` · `ip` · `siren` · `siret` · `vat`

Lancez `sosie presets` pour voir un exemple de chacun :

```text
$ sosie presets
email          example -> romain.garnier.59d199@example.org
phone          0612345678 -> 0650788685
iban           FR7630006000011234567890189 -> FR1124735780902526533963261
siret          73282932000074 -> 98223307438177
...
```

## Anonymiser ou pseudonymiser ?

- **`anonymize`** (recommandé) : une clé aléatoire par exécution, jetée ensuite. Irréversible, et le résultat change à chaque fois.
- **`pseudonymize`** : la clé vient de `SOSIE_KEY` (16 caractères minimum). La même entrée donne toujours la même sortie, ce qui garde les exports cohérents entre eux. Au sens du RGPD, des données pseudonymisées **restent des données personnelles** : protégez la clé.

## Limites

- `mysqldump` MySQL / MariaDB uniquement.
- Les valeurs générées utilisent uniquement la locale `fr_FR`.
- Pas de sortie compressée : passez par un pipe (`sosie transform … | zstd -o out.sql.zst`).

## Documentation

Les guides détaillés sont en anglais :

- [`docs/USAGE.md`](https://gitlab.com/mlejeune/sosie/-/blob/main/docs/USAGE.md) : toutes les commandes, un exemple complet, les limites, les tests à grande échelle.
- [`docs/CONFIGURATION.md`](https://gitlab.com/mlejeune/sosie/-/blob/main/docs/CONFIGURATION.md) : `sosie.yaml` en détail.
- [`CHANGELOG.md`](CHANGELOG.md) : historique des versions.

## Contribuer

Issues et merge requests sont les bienvenues sur [GitLab](https://gitlab.com/mlejeune/sosie) ou [GitHub](https://github.com/mlejeunedev/sosie). La CI lance ces trois commandes :

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Pour tester à grande échelle, générez un dump synthétique de 1 Go :

```bash
cargo run --release --example gen_dump -- --size 1G --out fixtures/big/big.sql
```

## Licence

Au choix, sous licence MIT ou Apache-2.0. Voir [`LICENSE.md`](LICENSE.md).
