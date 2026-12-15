# Feuille de route : détection par modèle (colonnes + texte) et application desktop hors ligne

## Contexte
Sosie détecte aujourd'hui les données personnelles par des règles (`src/scan/mod.rs` : nom de colonne + validateurs de contenu). Elles ratent les noms opaques (`cust_nm`), les colonnes neutres qui contiennent des noms ou des villes (`nickname`), et tout ce qui est caché dans du texte libre. Un squelette ML existe déjà (commit 28d7471 : `docs/ML_DETECTION.md`, `tools/sosie-train` avec Burn, `src/scan/{features,model}.rs`, non branché).

Objectif double :
1. **Sosie** trouve lui-même les colonnes à anonymiser ou pseudonymiser, grâce à un modèle.
2. **Une application desktop 100 % hors ligne** (GPUI + GPUI Kit) : on dépose un document (TXT/MD, DOCX, CSV/XLSX, PDF texte, en français ou en anglais), elle repère les données personnelles et exporte une copie où elles sont remplacées par des **étiquettes cohérentes** (`[PERSONNE_1]`, `[EMAIL_2]`…).

Décision : **deux modèles, un socle commun.**
- **Modèle colonnes** : MLP minuscule (~270 Ko), embarqué dans `sosie`. C'est le plan déjà écrit dans `ML_DETECTION.md`, étapes 1 à 4.
- **Modèle texte** : NER (reconnaissance d'entités) multilingue FR+EN, ~100 à 500 Mo, utilisé par l'application et, en option, par Sosie pour les colonnes de texte libre (étape 5 de `ML_DETECTION.md`).
- **Socle commun** : une seule taxonomie de types, les validateurs déterministes existants (prioritaires sur les modèles), et une seule couche de remplacement.

## Architecture (workspace Cargo existant)

```
sosie (lib + CLI, publié)                 crates/sosie-ner (publish = false)
 ├─ scan/   colonnes (règles + modèle         inférence NER pure : texte → entités PER/LOC/ORG
 │          colonnes ; texte libre via        feature `sosie` : implémente `sosie::text::EntityModel`
 │          `Models { text: Option<&dyn EntityModel> }`)
 ├─ text/   données personnelles dans un texte (règles + modèle optionnel), remplacement
 └─ presets/ (faux réalistes)
                     ▲
apps/sosie-desktop (publish = false) : GPUI Kit + lecture/écriture TXT/MD/DOCX,
                     dépend de sosie et de sosie-ner (feature `sosie`)
tools/sosie-train : entraînement du modèle colonnes (Burn)
```

- **Sens des dépendances (révisé en phase 3)** : c'est `sosie-ner` qui dépend de `sosie`, derrière sa feature `sosie`, et non l'inverse. `sosie` est publié sur crates.io : une dépendance, même optionnelle, vers une crate non publiée empêcherait `cargo publish`. `sosie` expose donc un trait, `text::EntityModel`, et ne dépend d'aucun runtime ML. `cargo install sosie` reste léger et sans modèle NER.
- **Hors ligne** : aucun client HTTP, TLS ou téléchargeur de modèles dans l'arbre de `sosie-desktop`. Vérification : `cargo tree -p sosie-desktop -e normal | grep -iE 'reqwest|hyper|ureq|rustls|native-tls|openssl|hf-hub'` doit être vide. `gpui_http_client` n'est qu'une interface sans transport, et `async-net` vient du runtime `smol` sans être appelé. Les poids du modèle sont **embarqués dans le bundle de l'application** au packaging, jamais téléchargés au lancement. Ils ne sont pas versionnés dans git.

## Phases (chacune a un critère de sortie, comme `docs/PLAN.md`)

### Phase 0 : socle `sosie::text` (règles seules)
- `src/text/mod.rs` : `enum PiiKind` (Person, Email, Phone, Iban, Bic, Address, City, Postcode, Ip, Siren, Siret, Vat, BirthDate, Secret, Organization), `struct Span { start, end, kind, score, source: Rule | Model }`.
- `src/text/rules.rs` : recherche **dans** un texte (et non plus sur une valeur entière) des emails, téléphones, IBAN, BIC, SIREN/SIRET, TVA et IP. On découpe des candidats puis on réutilise les validateurs existants : `scan::is_email`, `scan::is_ip`, `is_phone` / `is_iban` / `is_luhn_number` (à rendre `pub(crate)`) dans `src/scan/mod.rs`, et `presets::{iban_is_valid, luhn_is_valid, vat_fr_is_valid}` dans `src/presets/mod.rs`.
- `src/text/merge.rs` : fusion des spans qui se chevauchent (règle > modèle, puis le plus long).
- `src/text/redact.rs` : `Redactor` en mode étiquette (même valeur → même étiquette dans tout le document : `[PERSONNE_1]`, `[EMAIL_1]`…) et en mode faux réaliste, qui réutilise `presets::build` + `presets::seed_for` sans modification.
- `examples/redact_text.rs` : `cargo run --example redact_text -- fichier.txt`, pour tester sans interface. Pas de nouvelle sous-commande publique pour l'instant.
- Mettre à jour `docs/ML_DETECTION.md` : l'étape 5 renvoie vers ce document.

**Sortie** : tests unitaires sur des phrases FR et EN (email collé à une ponctuation, IBAN avec espaces, téléphone `+33 6 …`, SIRET invalide ignoré), étiquettes stables pour une même valeur, `cargo test` / `clippy -D warnings` / `fmt` verts, comportement de `transform` inchangé.

**État (2026-12-14) : fait.**
- `src/text/` : `PiiKind` (13 types : personne, organisation, lieu, adresse, code postal, email, téléphone, IBAN, BIC, IP, SIREN, SIRET, TVA), `Span`, trait `EntityModel`, `detect` et `detect_document`. Ce dernier retrouve dans tout le document un nom repéré une fois (`Jean Dupont`, puis `Dupont` seul).
- Règles (`rules.rs`) : emails, téléphones FR et internationaux, IBAN (avec ou sans espaces), BIC (après « BIC » ou « SWIFT »), TVA FR, SIRET (Luhn), SIREN (Luhn et mot-clé SIREN/SIRET/RCS à proximité), IPv4/IPv6. Sans modèle, elles repèrent aussi des motifs de noms (civilité + nom, prénom connu + nom), les adresses (`12 rue de la Paix`, `221B Baker Street`) et le couple code postal + ville connue.
- Fusion (`merge.rs`) : une règle validée gagne toujours ; sinon le span le plus long ; à étendue égale, la règle, car son type est plus précis.
- Remplacement (`redact.rs`) : étiquettes FR (`[PERSONNE_1]`) ou EN (`[PERSON_1]`), stables pour une même valeur (casse, accents et format de téléphone ignorés). Un nom de famille seul reprend l'étiquette du nom complet. Mode faux réalistes via les presets, déterministe pour une clé donnée. La table de correspondance est disponible à part.
- `sosie init` / `check` : les colonnes de prose (`notes`, `comment`…) sont aussi analysées **à l'intérieur** du texte, ce qui remplace l'ancien test (email ou téléphone sur la valeur entière, qui ne marchait presque jamais). Exemple : `order.notes: null  # free text + … + text rules (person 50%, phone 50%)`. On reste en zone `review`.
- `cargo run --example redact_text -- fichier.txt [--lang en] [--fake clé] [--spans]`.
- Mesure, règles seules, sur le corpus texte (200 documents) : rappel 100 % sur emails, téléphones, IBAN et adresses, 49 % sur les personnes, 0 % sur les lieux et organisations (c'est le rôle du NER) ; précision 100 %.

### Phase 1 : modèle colonnes
C'est le plan existant de `docs/ML_DETECTION.md`, étapes 1 à 4, sans changement : corpus d'évaluation par schéma, gains sans ML, features + entraînement Burn, inférence en Rust pur plafonnée dans la zone `review`.

**État (2026-12-14) : fait.** Le détail et les chiffres sont dans `docs/ML_DETECTION.md` (section *Results*).
- Corpus de 747 colonnes (15 schémas), généré par `cargo run -p sosie-train --release -- corpus`. Mesure : `cargo test --release --test detection_eval -- --ignored --nocapture`.
- Règles enrichies (dictionnaires FR+EN, synonymes) : sur des schémas jamais vus, **77 % → 83 %** des colonnes sensibles signalées, sans fausse alerte en plus.
- Modèle (MLP Burn, 262 Ko int8, inférence en Rust pur) branché dans `init` / `check`, plafonné en `review`, désactivable (`--no-model`, `defaults.model: off`). **Il n'apporte encore aucun gain mesurable sur les schémas jamais vus** : il manque des données réelles et variées (jeux de données publics de typage de colonnes, grandes listes INSEE / BAN). C'est le prochain chantier de cette phase.

### Phase 2 : modèle texte (spike puis crate `sosie-ner`)
- **Spike de choix** sur un corpus FR+EN annoté (`fixtures/eval/text/*.jsonl` : texte + spans). Candidats : modèles token-classification multilingues (famille XLM-RoBERTa / DistilBERT multilingue NER, GLiNER PII multilingue). Runtime : **candle** (Rust pur, simple à embarquer) en priorité, `ort` (ONNX Runtime) en repli.
- Critères : licence compatible avec une distribution commerciale, ≤ 500 Mo (int8 si possible), < 2 s par page sur CPU, rappel sur PERSONNE et ADRESSE mesuré face aux règles seules.
- `crates/sosie-ner` : `Ner::load(dir)` puis `predict(&str) -> Vec<(start, end, label, score)>` ; découpage des longs textes en fenêtres glissantes.

**Sortie** : tableau précision/rappel par type, en FR et en EN, dans ce document, et choix du modèle justifié.

**État (2026-12-14) : spike fait.**
- `crates/sosie-ner` : chargement d'un dossier local (`config.json`, `model.safetensors`, `tokenizer.json`), DistilBERT et XLM-RoBERTa via candle 0.11, découpage en morceaux, agrégation BIO en entités (offsets en octets), nettoyage de la ponctuation. Aucune crate réseau dans l'arbre de dépendances.
- Corpus : 200 documents FR+EN annotés (courriers, e-mails, comptes rendus, notes RH ou médicales), ~980 entités, générés par `cargo run -p sosie-train --release -- text-corpus`. Mesure : `cargo run -p sosie-ner --release --example ner_eval -- --model models/<modèle> --data fixtures/eval/text`.
- Modèles candidats, téléchargés une fois dans `models/` (ignoré par git) :

| Modèle (licence) | Taille | Vitesse (CPU, 1 page ≈ 2 500 car.) | Rappel PER FR / EN | Rappel LOC FR / EN | Rappel ORG FR / EN | Précision « donnée personnelle » |
|---|---|---|---|---|---|---|
| `Davlan/xlm-roberta-base-ner-hrl` (AFL-3.0) | 1,1 Go | ~0,86 s | 99 % / 97 % | 92 % / 90 % | 100 % / 93 % | 98–100 % |
| `Davlan/distilbert-base-multilingual-cased-ner-hrl` (AFL-3.0) | 539 Mo | ~0,43 s | 96 % / 95 % | 91 % / 89 % | 88 % / 94 % | 90–100 % |

Tokenizers repris des modèles de base (`FacebookAI/xlm-roberta-base`, MIT ; `distilbert-base-multilingual-cased`, Apache-2.0). Écartés : `camembert-ner` (FR seul), `bert-base-NER` (EN seul), `wikineural-multilingual-ner` (licence non commerciale).

- **Choix : XLM-RoBERTa** pour l'application desktop (la précision prime ; < 1 s par page). DistilBERT reste l'option légère.
- Critères non tenus : la taille (> 500 Mo). Stocker les poids en f16 la divise par deux sur disque (~555 Mo), sans quantification ; à trancher au packaging (phase 6).
- Limites de la mesure : documents générés à partir de modèles, avec des noms en partie issus des dictionnaires de Sosie. À compléter par de vrais documents anonymisés à la main avant la phase 4.
- Les adresses complètes (« 12 rue des Lilas ») sont souvent repérées comme LOC, ce qui convient pour anonymiser. Les e-mails, téléphones et IBAN restent du ressort des règles (phase 0).

### Phase 3 : NER branché
- Feature `ner` dans `sosie` : `text::detect` = règles + NER, fusionnés.
- Sosie, colonnes de texte libre : `init` passe le NER sur les échantillons et propose une règle avec la raison `# model (texte libre : 12 % de PERSONNE)`. Le score reste plafonné dans `review`, comme pour le modèle colonnes.

**Sortie** : `init` sur les fixtures signale `order.notes` avec une raison issue du modèle ; débit de `transform` inchangé (le modèle ne tourne que dans `init` / `check`).

**État (2026-12-14) : fait, avec un changement d'architecture.**
- Pas de feature `ner` dans `sosie` (voir « Sens des dépendances »). Le NER se branche par le trait `sosie::text::EntityModel`, implémenté par `sosie_ner::Ner` derrière la feature `sosie` de `crates/sosie-ner`.
- `scan::Models { columns, text }` remplace le booléen `use_model` de `classify`, `classify_column` et `render_init_yaml`. Avec un modèle texte, les colonnes de prose reçoivent la raison `text model (person 40%, …)`.
- `init` avec NER : `cargo run -p sosie-ner --release --features sosie --example init_ner -- --from dump.sql --model models/xlmr-ner-hrl --out sosie.yaml`. Sur `01_basic.sql` : `order.notes` signalé, 86 ms avec le modèle déjà chargé. La CLI publiée ne l'embarque pas : il faudrait d'abord publier `sosie-ner` (et son modèle de 1,1 Go).
- Correctif NER : un saut de ligne termine une entité. Auparavant, un bloc de signature « Nom\nSociété » donnait une seule entité.
- Comparaison sur le corpus texte (`cargo run -p sosie-ner --release --features sosie --example text_eval -- --data fixtures/eval/text --model models/xlmr-ner-hrl`). Rappel « bon type » (entre parenthèses : « masqué, quel que soit le type ») :

| Type | n | Règles | NER | Règles + NER |
|---|---|---|---|---|
| ADDRESS | 80 | 100 % (100 %) | 0 % (98 %) | 100 % (100 %) |
| EMAIL | 47 | 100 % | 0 % (6 %) | 100 % |
| IBAN | 35 | 100 % | 0 % | 100 % |
| LOC | 216 | 0 % | 91 % (100 %) | 91 % (100 %) |
| ORG | 166 | 0 % (2 %) | 96 % (100 %) | 95 % (100 %) |
| PER | 382 | 49 % | 98 % (100 %) | 98 % (100 %) |
| PHONE | 58 | 100 % | 0 % | 100 % |
| **Tout, masqué** | 984 | 42 % | 86 % | **100 %** |
| **Précision** | | 100 % | 100 % | **100 %** |
| Temps par page | | < 1 ms | ~0,8 s | ~0,8 s |

- `transform` n'appelle ni `text` ni le modèle : son débit ne change pas.

### Phase 4 : application desktop, MVP (TXT/MD + DOCX)
- `apps/sosie-desktop` avec `gpui-kit` 1.0 :
  1. zone de dépôt (à valider en premier : le drop de fichiers depuis l'OS via GPUI) ;
  2. analyse avec barre de progression ;
  3. aperçu du texte avec les entités surlignées et une liste par type à droite : décocher un faux positif, sélectionner du texte pour ajouter une entité oubliée ;
  4. export.
- DOCX : `zip` + `quick-xml`. On reconstruit le texte de chaque paragraphe à partir de ses `<w:t>`, avec une table d'offsets (une entité peut être coupée entre deux runs), on remplace, puis on réécrit le `.docx` en gardant la mise en forme.
- La table de correspondance étiquette → valeur d'origine est désactivée par défaut. Si on l'exporte, c'est dans un fichier séparé, avec un avertissement : c'est une clé de ré-identification.

**Sortie** : un DOCX FR et un DOCX EN réels sont anonymisés, rouverts dans Word/LibreOffice sans erreur, mise en forme conservée ; application testée réseau coupé.

**État (2026-12-14) : MVP fait, premier essai sur plusieurs PDF jugé correct ; Word et CSV réels restent à valider.**
- `apps/sosie-desktop` (GPUI Kit 1.0). La logique, sans interface, est testée seule :
  - `document.rs` : TXT/MD (paragraphes séparés par une ligne vide, reconstruction à l'identique) et DOCX ;
  - `session.rs` : analyse, entrées groupées par valeur, décochage, ajouts manuels, export ;
  - `model.rs` : recherche du modèle sur disque.
- DOCX : les parties traitées sont le corps, les en-têtes, les pieds de page, les notes et les commentaires. Un remplacement à cheval sur plusieurs runs va dans le premier, qui garde sa mise en forme (un nom en gras reste en gras). Le texte supprimé en mode révision (`w:delText`) est analysé aussi, car il reste dans le fichier. Les auteurs de révisions et de commentaires sont remplacés par « Sosie ». `dc:creator`, `cp:lastModifiedBy`, `Manager` et `Company` sont vidés.
- Interface (en français) :
  - glisser-déposer ou bouton « Ouvrir » ;
  - analyse en tâche de fond ;
  - aperçu surligné par type, où un clic sur une valeur la garde telle quelle ;
  - liste par type avec cases à cocher ;
  - « Une donnée a été oubliée ? » : on saisit le texte, et toutes ses occurrences sont masquées ;
  - remplacement par `[PERSONNE_1]`, `[PERSON_1]` ou faux réalistes ;
  - export vers `<nom>.anonymized.<ext>` (jamais par-dessus l'original), avec la table de correspondance en option dans un fichier séparé.
- Style macOS :
  - barre de titre unifiée et police système ;
  - thème clair/sombre qui suit le système ;
  - document présenté comme une page sur un fond neutre ;
  - inspecteur à droite : résumé, contrôle segmenté « Étiquettes / Noms fictifs », valeurs groupées par type (icône colorée, interrupteur par valeur) ;
  - menus Fichier et raccourcis ⌘O / ⌘E / ⌘Q ;
  - après l'export, bouton « Afficher dans le Finder ».
- Modèle cherché dans cet ordre : `$SOSIE_NER_MODEL`, `Contents/Resources/ner-model` (bundle macOS), `ner-model/` à côté de l'exécutable, `models/` du dépôt. S'il est absent, l'application tourne avec les règles seules et l'indique.
- Lancer : `cargo run --release -p sosie-desktop [-- fichier.docx]`.
- Exemples : `fixtures/exemples/documents/` (une lettre FR en `.txt`, une note RH EN en `.docx`), avec un test de bout en bout chacun (`apps/sosie-desktop/tests/examples.rs`). La copie DOCX se rouvre avec le lecteur Word de macOS (`textutil`), mise en forme conservée.
- Écarts avec le plan :
  - pas de barre de progression chiffrée (l'analyse se fait d'un bloc, < 1 s par page) ;
  - l'ajout d'une entité oubliée passe par un champ texte et non par une sélection à la souris dans l'aperçu.
- Reste à faire : tester sur de vrais DOCX dans Word et LibreOffice, réseau coupé ; prévoir un DOCX FR en plus du `.txt`.

### Phase 5 : CSV/XLSX et PDF texte
- CSV/~~XLSX~~ (XLSX mis de côté pour le moment) : `csv`, `calamine` (lecture) et `rust_xlsxwriter` (écriture). Chaque colonne passe par la détection colonnes de Sosie (en-tête + échantillons), et les cellules de texte libre passent par `text::detect`.
- PDF texte : extraction (`pdf-extract` / `lopdf`). Export en PDF caviardé à l'identique, ou en Markdown / DOCX avec étiquettes. Un PDF sans couche texte (scan) est refusé avec un message clair (pas d'OCR).

**Sortie** : un exemple par format dans `fixtures/exemples/documents/`, avec un test de bout en bout chacun.

**État (2026-12-14) : CSV fait ; ~~XLSX~~ mis de côté pour le moment ; PDF texte fait.**
- `apps/sosie-desktop/src/table.rs` :
  - lecture et écriture qui conservent la forme du fichier : séparateur détecté (`;`, `,`, tabulation, `|` ; `.tsv` toujours en tabulation), fins de ligne CRLF ou LF, encodage UTF-8 (avec ou sans BOM) ou Windows-1252 (export Excel français) ;
  - lignes de longueurs différentes acceptées.
- Chaque colonne passe par `scan::classify_column` : en-tête, échantillons (200 au plus), type déduit des valeurs, modèle colonnes, et règles de texte libre.
  - Une colonne sensible est masquée **entière**. Elle apparaît comme une seule ligne « Colonne « email » » dans l'inspecteur et se désactive d'un clic, sur l'en-tête ou sur l'interrupteur.
  - Une colonne en zone `review` porte la mention « à vérifier ».
  - Les autres colonnes sont fouillées cellule par cellule avec les règles. Le NER ne tourne que sur les colonnes de prose (la moitié des valeurs contient une espace, longueur moyenne ≥ 20).
- Une même valeur reçoit la même étiquette partout. Par exemple, « Mme Rousseau » dans un commentaire reçoit `[PERSONNE_1]`, comme la cliente de la colonne `client`.
- Aperçu en tableau (200 premières lignes ; l'export couvre tout le fichier).
- Colonne courte que les règles ne reconnaissent pas (en-tête opaque comme `type` ou `Amis`, valeurs absentes des dictionnaires) : le NER lit jusqu'à 50 valeurs une par une. Si la majorité sont des personnes, des organisations ou des lieux, toute la colonne est masquée avec la mention « à vérifier » (raison : `IA locale (personnes : 2/3)`).
- `PiiKind::Other` (`[DONNEE_n]` / `[DATA_n]`) est utilisé pour les ajouts manuels « Autre » et pour les colonnes sans type de texte (date de naissance, secret…).
- Exemple : `fixtures/exemples/documents/clients_fr.csv` (entièrement fictif), avec un test de bout en bout `french_excel_csv`.
- PDF, `apps/sosie-desktop/src/pdf.rs` :
  - `pdf-extract` (Rust pur, sans réseau) donne la position de chaque lettre ; le module reconstruit les lignes, puis les paragraphes ;
  - les lignes coupées par la mise en page sont recollées (un nom à cheval sur deux lignes est vu en entier) ; les adresses, signatures et listes gardent leurs retours à la ligne, les cellules d'un tableau sont séparées par une tabulation ;
  - export en `.pdf` caviardé (par défaut), ou texte seul en `.docx`, `.md` ou `.txt`, selon le nom choisi ;
  - refusés avec un message clair : scan sans texte, mot de passe, fichier endommagé, polices indéchiffrables ;
  - signalés par un bandeau au-dessus de l'aperçu : pages sans texte, images (non analysées), pages lues en partie, champs de formulaire remplis et commentaires (non repris).
- PDF caviardé, `apps/sosie-desktop/src/pdf/redact.rs` :
  - les lettres des valeurs masquées sont retirées des instructions de dessin, pas recouvertes ; le reste de la page ne bouge pas, et l'étiquette est dessinée dans un cadre gris au même endroit ;
  - le catalogue et les pages sont reconstruits avec le strict nécessaire : métadonnées, signets, commentaires, champs de formulaire, liens, pièces jointes, scripts et balises d'accessibilité disparaissent ;
  - la copie est relue avant d'être enregistrée : elle doit contenir exactement les lettres conservées, à la même place, et aucune valeur masquée. Sinon, pas de copie PDF ;
  - refus, avec renvoi vers `.docx`, si du texte de l'original est illisible (il resterait visible sans avoir été analysé).
- Aperçu du PDF, `apps/sosie-desktop/src/pdf/render.rs` et `preview.rs` : les vraies pages, dessinées par `hayro` (Rust pur, hors ligne).
  - Vue « Original » : données surlignées par type, un clic les conserve telles quelles.
  - Vue « Anonymisé » : le PDF tel qu'il sera exporté, refait à chaque décision.
  - Les pages sont dessinées quand elles deviennent visibles et oubliées quand elles s'éloignent. Si `hayro` ne peut pas ouvrir le fichier, l'aperçu en texte reste affiché.
- Exemple : `fixtures/exemples/documents/reclamation_fr.pdf` (fictif, deux pages), avec un test de bout en bout `french_pdf`.
- Limites du PDF :
  - le texte suit l'ordre d'écriture du fichier, en général celui de la lecture ; une mise en page complexe peut le mélanger ;
  - un nom coupé par un saut de page n'est pas recollé ;
  - les images sont gardées telles quelles, avec leurs éventuelles métadonnées : un nom dans un logo, une signature ou un scan reste visible (pas d'OCR) ;
  - l'étiquette d'une valeur courte (code postal) est écrite en très petit pour tenir dans la place disponible.

### Dictionnaires enrichis (2026-12-14)
- `src/scan/data/*.txt` est reconstruit à partir de données ouvertes par `tools/dicts/build_dicts.py` :
  - prénoms INSEE (≥ 1 500 naissances) et du recensement américain de 1990 ;
  - noms de famille INSEE (≥ 1 000 naissances) et du recensement américain de 2010 (≥ 12 000 personnes) ;
  - communes du COG 2024.
- Une liste de mots courants (`rose`, `blanc`, `king`…) est exclue, pour qu'une colonne de couleurs ne ressemble pas à une colonne de noms.
- Tailles : 230 → 5 572 prénoms, 168 → 12 479 noms, 130 → 32 675 villes (environ 550 Ko dans le binaire).
- Le modèle colonnes lit toujours les petites listes figées de `src/scan/data/model/`, celles de son entraînement : ses entrées ne changent pas. Le réentraîner sur les grandes listes est une piste pour plus tard.
- Mesures (règles seules) :
  - colonnes sensibles signalées : 85 % → 92 % sur le corpus de test, 88 % → 91 % sur tout le corpus ;
  - `full_name` : 14 % → 67 % (test) ;
  - fausses alertes inchangées : 9/63 ;
  - texte libre : PERSONNE 49 % → 69 %, précision toujours 100 %.

### Phase 6 : packaging
Bundles macOS (signé et notarisé) / Windows / Linux, poids du modèle inclus ; CI de l'application séparée de celle de la CLI.

**Décision (2026-12-14) : le modèle reste tel quel.** XLM-R complet, pas de demi-précision ni de DistilBERT.
- Tailles actuelles :
  - CLI `sosie` : 3,1 Mo (531 Ko en paquet crates.io) ;
  - application : 37 Mo, plus 1,1 Go de modèle, soit environ 1,14 Go au total.
- Sans le modèle, l'application fonctionne avec les règles seules.

**État (2026-12-14) : paquets macOS faits, Windows et Linux prêts mais jamais construits.** Voir `apps/sosie-desktop/packaging/README.md`.
- macOS Apple Silicon et Intel : `.dmg` de 845 Mo, modèle inclus, lancés depuis l'image (Intel sous Rosetta, pas sur un vrai Mac Intel). Signature locale seulement.
- Windows (installeur Inno Setup) et Linux (`.deb`, `.tar.gz`) : le code passe la vérification de types pour ces systèmes ; scripts écrits, jamais exécutés.
- CI dédiée : `.github/workflows/desktop.yml`, lancée à la main ou par un tag `desktop-v*`, jamais exécutée.
- Interface revue (2026-12-15) : apparence Automatique / Clair / Sombre (menu Présentation et barre d'outils, mémorisée dans `settings.txt`), palette inspirée d'Apple dans `look.rs`, barre d'outils de 52 px, résumé par type de donnée, contrôles segmentés.
- Textes et raccourcis adaptés à chaque système (`platform.rs`) ; « Ouvrir avec » depuis le Finder ; fermer la fenêtre quitte l'application.
- Reste à faire : signature et notarisation Apple (compte développeur à prendre), signature Windows, licences des dépendances Rust à joindre aux paquets.

## Reste à faire (noté le 2026-12-14, à reprendre plus tard)

**Pour distribuer l'application, dans l'ordre**
1. Tests sur de vrais documents, gardés hors du dépôt git. PDF : essayé sur plusieurs fichiers le 2026-12-14, correct pour une première version. Reste à essayer Word et CSV, réseau coupé, et à ouvrir les copies dans Word, LibreOffice et Acrobat.
2. Signature et notarisation de `Sosie.app` (les `.dmg` sont faits, phase 6).
3. Windows et Linux : lancer la CI `desktop.yml`, puis essayer les paquets sur de vraies machines.

**Améliorations possibles**
- OCR pour les scans et les images : reporté, à ajouter selon le besoin (décision du 2026-12-14). D'ici là, un PDF scanné est refusé avec un message clair.
- PDF : reprendre les champs de formulaire remplis, recoller un nom coupé entre deux pages, masquer une zone à la souris (signature, logo).
- Aperçu : ajouter une donnée oubliée en sélectionnant le texte ; vérifier le confort sur un très long PDF.
- XLSX : mis de côté.

**CLI `sosie`**
- Réentraîner le modèle colonnes sur des données réelles et variées (aucun gain mesurable sur les schémas inconnus à ce jour).
- Publier la prochaine version (section « Unreleased » du changelog).

## Vérification
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`.
- `cargo run --example redact_text -- fixtures/exemples/documents/reclamation_fr.txt --spans`.
- `cargo package --list -p sosie` : toujours rien en dehors de `src/**` et des fichiers déjà listés dans `include`.
- `cargo tree -p sosie | grep -E 'burn|candle|ort|gpui'` vide : la CLI ne dépend d'aucun runtime ML ni d'interface graphique.
