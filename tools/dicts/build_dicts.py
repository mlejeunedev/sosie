#!/usr/bin/env python3
"""Rebuilds the detection dictionaries in src/scan/data/ from open data.

Sources (download them into one directory, then run
`python3 -I tools/dicts/build_dicts.py DOWNLOAD_DIR`):

- INSEE, "Fichier des prénoms" (nat2022.csv), Licence Ouverte 2.0:
  https://www.insee.fr/fr/statistiques/fichier/7633685/nat2022_csv.zip
- INSEE, "Noms de famille" 1891-2000 (noms2008nat_txt.txt), Licence Ouverte 2.0:
  https://www.insee.fr/fr/statistiques/fichier/3536630/noms2008nat_txt.zip
- INSEE, Code officiel géographique 2024 (v_commune_2024.csv), Licence Ouverte 2.0:
  https://www.insee.fr/fr/statistiques/fichier/7766585/v_commune_2024.csv
- US Census Bureau 1990, first names (dist.male.first, dist.female.first),
  public domain: https://www2.census.gov/topics/genealogy/1990surnames/
- US Census Bureau 2010, surnames (Names_2010Census.csv), public domain:
  https://www2.census.gov/topics/genealogy/2010surnames/names.zip

Entries already in the files are kept (hand-picked international cities...).
Thresholds keep frequent names only: a rare name is also more likely to be an
ordinary word, and the lists ship inside the binary.
"""

import csv
import sys
import unicodedata
from pathlib import Path

DATA = Path(__file__).resolve().parents[2] / "src/scan/data"

# Births in France 1900-2022 for a first name; births 1891-2000 for a surname.
FR_FIRST_MIN = 1500
FR_LAST_MIN = 1000
# Share of the US population (percent) for 1990 first names; count for 2010 surnames.
US_FIRST_MIN = 0.002
US_LAST_MIN = 12000

# Frequent names that are mostly ordinary words: kept out, a column of these
# words must not look like a column of names.
STOP = {
    # French words
    "france", "paris", "marine", "rose", "ange", "lune", "soleil", "avril", "mai",
    "juin", "juillet", "aout", "fleur", "flore", "olive", "prune", "perle",
    "blanc", "blanche", "noir", "rouge", "vert", "brun", "petit", "grand", "gros",
    "jeune", "vieux", "bon", "bel", "beau", "roi", "lion", "loup", "renard", "chat",
    "chevalier", "boucher", "boulanger", "meunier", "berger", "marchand", "masson",
    "fevrier", "mars", "janvier", "dimanche", "noel", "toussaint",
    "lundi", "lebon", "bonheur", "vrai", "faux", "riche", "pauvre", "sage", "doux",
    "grace", "joie", "paix", "victoire", "constance", "patience", "prudence",
    "aime", "desire", "parfait", "fidele", "modeste",
    "mer", "terre", "ciel", "bois", "lac", "mont", "val", "roche", "pont",
    "port", "fort", "rue", "porte", "chemin", "chene", "fontaine", "riviere",
    "le", "la", "les", "de", "du", "des", "un", "une", "et", "ou", "en", "au", "aux",
    "client", "test", "demo", "admin", "user", "nom", "prenom", "ville",
    # English words
    "will", "may", "june", "april", "august", "summer", "autumn", "winter", "dawn",
    "hope", "faith", "joy", "honor", "page", "king", "young", "white",
    "black", "brown", "green", "gray", "grey", "long", "short", "little", "small",
    "rich", "bell", "hill", "wood", "woods", "lane", "street", "park", "rivers",
    "stone", "field", "fields", "ford", "bush", "baker", "cook", "miller", "carpenter",
    "mason", "turner", "hunter", "fisher", "shepherd", "porter", "price", "cash",
    "case", "major", "chance", "sterling", "golden", "silver", "rice", "lamb",
    "fox", "wolf", "bird", "swan", "crane", "moon", "star", "sun", "day", "night",
    "jack", "bill", "art", "ray", "mark", "pat", "sky", "storm", "river", "angel",
    "the", "and", "an", "in", "on", "of", "to", "by", "as", "is", "it",
    "new", "old", "yes", "no", "none", "null", "true", "false", "home", "work",
    "free", "best", "good", "bad", "sale", "love", "dear",
}


def fold(s: str) -> str:
    s = unicodedata.normalize("NFD", s.strip().lower())
    return "".join(c for c in s if unicodedata.category(c) != "Mn")


def keep(name: str) -> bool:
    return len(name) >= 3 and name not in STOP and not any(c.isdigit() for c in name)


def read_existing(path: Path) -> tuple[list[str], set[str]]:
    header, names = [], set()
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("#"):
            header.append(line)
        elif line.strip():
            names.add(fold(line))
    return header, names


def write(path: Path, header: list[str], names: set[str]) -> None:
    body = "\n".join(sorted(names))
    path.write_text("\n".join(header) + "\n" + body + "\n", encoding="utf-8")
    print(f"{path.name}: {len(names)} entries")


def first_names(src: Path) -> set[str]:
    totals: dict[str, int] = {}
    with open(src / "nat2022.csv", encoding="utf-8") as f:
        for row in csv.DictReader(f, delimiter=";"):
            name = row["preusuel"]
            if name.startswith("_"):
                continue
            totals[fold(name)] = totals.get(fold(name), 0) + int(row["nombre"])
    out = {n for n, t in totals.items() if t >= FR_FIRST_MIN}
    for file in ("dist.male.first", "dist.female.first"):
        for line in (src / file).read_text().splitlines():
            parts = line.split()
            if len(parts) >= 2 and float(parts[1]) >= US_FIRST_MIN:
                out.add(fold(parts[0]))
    return {n for n in out if keep(n)}


def last_names(src: Path) -> set[str]:
    out = set()
    with open(src / "noms2008nat_txt.txt", encoding="latin-1") as f:
        next(f)
        for line in f:
            parts = line.rstrip("\n").split("\t")
            if sum(int(x) for x in parts[1:]) >= FR_LAST_MIN:
                out.add(fold(parts[0]))
    with open(src / "Names_2010Census.csv", encoding="utf-8") as f:
        for row in csv.DictReader(f):
            if row["count"].isdigit() and int(row["count"]) >= US_LAST_MIN:
                out.add(fold(row["name"]))
    return {n for n in out if keep(n) and n != "all other names"}


def cities(src: Path) -> set[str]:
    out = set()
    with open(src / "v_commune_2024.csv", encoding="utf-8") as f:
        for row in csv.DictReader(f):
            if row["TYPECOM"] in ("COM", "ARM"):
                out.add(fold(row["LIBELLE"]))
    return {n for n in out if len(n) >= 3 and n not in STOP}


def main() -> None:
    src = Path(sys.argv[1])
    for file, build in (
        ("first_names.txt", first_names),
        ("last_names.txt", last_names),
        ("cities.txt", cities),
    ):
        path = DATA / file
        header, existing = read_existing(path)
        write(path, header, existing | build(src))


if __name__ == "__main__":
    main()
