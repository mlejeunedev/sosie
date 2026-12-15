//! Synthetic values for the labeled corpus. Never real personal data.
//!
//! Names and cities are drawn 70 % from sosie's detection dictionaries
//! (`src/scan/data`) and 30 % from held-out lists below that sosie has never
//! seen: the evaluation then measures how detection generalizes, instead of
//! only recognizing its own dictionaries.

use rand::RngExt;
use rand::seq::IndexedRandom;
use rand_chacha::ChaCha8Rng;

pub type Rng = ChaCha8Rng;

const HELD_OUT_FIRST: &[&str] = &[
    "Albane",
    "Bérénice",
    "Cassandre",
    "Domitille",
    "Eugénie",
    "Faustine",
    "Gaspard",
    "Hippolyte",
    "Ilyes",
    "Joachim",
    "Kenza",
    "Lisandro",
    "Maëlys",
    "Nolwenn",
    "Oriane",
    "Perrine",
    "Romane",
    "Sixtine",
    "Tanguy",
    "Ulysse",
    "Victoire",
    "Wassim",
    "Yanis",
    "Zélie",
    "Brooke",
    "Caleb",
    "Dakota",
    "Everett",
    "Fiona",
    "Griffin",
    "Hazel",
    "Imogen",
    "Jasper",
    "Kendall",
    "Landon",
    "Mabel",
    "Nolan",
    "Ophelia",
    "Preston",
    "Quinn",
    "Rowan",
    "Sienna",
    "Tristan",
    "Violet",
    "Wyatt",
];
const HELD_OUT_LAST: &[&str] = &[
    "Kerboriou",
    "Le Bihan",
    "Quéméner",
    "Etcheverry",
    "Larralde",
    "Vasseur",
    "Delattre",
    "Desmarais",
    "Grosjean",
    "Peyrot",
    "Chabanne",
    "Rouquette",
    "Mazoyer",
    "Tessier",
    "Brossard",
    "Vigouroux",
    "Lachaud",
    "Guillon",
    "Pruvost",
    "Courtois",
    "Ashworth",
    "Blackwood",
    "Calloway",
    "Donovan",
    "Fairbanks",
    "Gallagher",
    "Hargreaves",
    "Kensington",
    "Lockhart",
    "McAllister",
    "Northcott",
    "Pemberton",
    "Radcliffe",
    "Sinclair",
    "Thornton",
    "Whitaker",
    "Yardley",
    "Abernathy",
    "Beauchamp",
    "Crawford",
];
const HELD_OUT_CITIES: &[&str] = &[
    "Concarneau",
    "Morlaix",
    "Lannion",
    "Dax",
    "Mont-de-Marsan",
    "Périgueux",
    "Brive-la-Gaillarde",
    "Aurillac",
    "Rodez",
    "Millau",
    "Cahors",
    "Figeac",
    "Sète",
    "Agde",
    "Fréjus",
    "Draguignan",
    "Gap",
    "Briançon",
    "Annemasse",
    "Thonon-les-Bains",
    "Épinal",
    "Verdun",
    "Sedan",
    "Charleville-Mézières",
    "Saint-Quentin",
    "Compiègne",
    "Évreux",
    "Lisieux",
    "Alençon",
    "Vierzon",
    "Bristol",
    "Cardiff",
    "Belfast",
    "Aberdeen",
    "Denver",
    "Portland",
    "Austin",
    "Nashville",
    "Rotterdam",
    "Antwerp",
    "Ghent",
    "Bologna",
    "Porto",
    "Seville",
    "Krakow",
];
const STREET_NAMES_FR: &[&str] = &[
    "des Lilas",
    "Victor Hugo",
    "de la République",
    "Jean Jaurès",
    "du Général de Gaulle",
    "Pasteur",
    "des Écoles",
    "de la Gare",
    "du Moulin",
    "des Acacias",
    "Gambetta",
    "Voltaire",
    "de Verdun",
    "des Tilleuls",
    "Saint-Michel",
    "du Château",
    "de Bretagne",
];
const STREET_TYPES_FR: &[&str] = &[
    "rue",
    "avenue",
    "boulevard",
    "allée",
    "impasse",
    "chemin",
    "place",
];
const STREET_NAMES_EN: &[&str] = &[
    "Baker", "Oak", "Maple", "Elm", "High", "Church", "Station", "Park", "Victoria", "King",
    "Queen", "Mill", "Cedar", "Pine", "Lake", "Hill",
];
const STREET_TYPES_EN: &[&str] = &["Street", "Road", "Avenue", "Lane", "Drive", "Way", "Close"];
const DOMAINS: &[&str] = &[
    "gmail.com",
    "yahoo.fr",
    "orange.fr",
    "free.fr",
    "outlook.com",
    "hotmail.fr",
    "laposte.net",
    "proton.me",
    "acme-corp.com",
    "example.org",
    "wanadoo.fr",
    "icloud.com",
];
const WORDS: &[&str] = &[
    "table",
    "chaise",
    "lampe",
    "bureau",
    "étagère",
    "canapé",
    "tapis",
    "miroir",
    "vase",
    "coussin",
    "chair",
    "desk",
    "shelf",
    "lamp",
    "rug",
    "mirror",
    "cushion",
    "kettle",
    "bottle",
    "notebook",
    "backpack",
    "jacket",
    "sneakers",
    "watch",
    "headphones",
    "charger",
];
const ADJECTIVES: &[&str] = &[
    "basse",
    "moderne",
    "vintage",
    "en chêne",
    "en métal",
    "pliable",
    "blue",
    "wooden",
    "compact",
    "premium",
    "wireless",
    "organic",
    "large",
    "small",
    "classic",
    "deluxe",
];
const STATUSES: &[&str] = &[
    "pending",
    "paid",
    "shipped",
    "cancelled",
    "refunded",
    "draft",
    "published",
    "archived",
    "active",
    "inactive",
    "new",
    "processing",
    "completed",
    "failed",
];
const COMPANIES: &[&str] = &[
    "Acme SAS",
    "Boulangerie du Centre",
    "Transports Martin & Fils",
    "Globex Corporation",
    "Initech",
    "Umbrella SARL",
    "Stark Industries",
    "Hooli",
    "Atelier Bleu",
    "Vandelay Imports",
    "Les Jardins de Provence",
    "Nordic Supplies Ltd",
    "Pixel Studio",
    "Data Conseil",
];
const SENTENCES_PLAIN: &[&str] = &[
    "Livraison prévue sous 48 heures.",
    "Produit conforme à la description, emballage soigné.",
    "Merci de laisser le colis devant la porte.",
    "Please ring the bell twice.",
    "Item arrived damaged, requesting a replacement.",
    "Great quality, would buy again.",
    "Le client souhaite une facture au nom de la société.",
    "Rappeler en fin de journée pour confirmer le rendez-vous.",
    "Customer asked about bulk pricing for next quarter.",
    "Retour accepté, remboursement effectué.",
];
const PII_SENTENCES_FR: &[&str] = &[
    "Rappeler {name} au {phone} avant 18h.",
    "Contact : {email}, demander {first}.",
    "{name} a signalé un problème de livraison.",
    "Envoyer le devis à {email} (c/o {name}).",
    "Le colis est à déposer chez {first}, {street}.",
];
const PII_SENTENCES_EN: &[&str] = &[
    "Call {name} back on {phone} after lunch.",
    "Reach out to {email}, ask for {first}.",
    "{name} reported a missing item.",
    "Ship to {street}, attention {name}.",
    "Follow-up email sent to {email}.",
];

fn pick<'a>(rng: &mut Rng, items: &'a [&'a str]) -> &'a str {
    items.choose(rng).expect("non-empty list")
}

/// A word from sosie's dictionary file (70 %) or from the held-out list (30 %).
fn from_lists(rng: &mut Rng, dictionary: &'static str, held_out: &[&str]) -> String {
    if rng.random_range(0..10) < 7 {
        let words: Vec<&str> = dictionary
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect();
        title_case(pick(rng, &words))
    } else {
        pick(rng, held_out).to_string()
    }
}

fn title_case(s: &str) -> String {
    s.split_inclusive([' ', '-'])
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect(),
                None => String::new(),
            }
        })
        .collect()
}

const FIRST_NAMES: &str = include_str!("../../../src/scan/data/first_names.txt");
const LAST_NAMES: &str = include_str!("../../../src/scan/data/last_names.txt");
const CITIES: &str = include_str!("../../../src/scan/data/cities.txt");

pub fn first_name(rng: &mut Rng) -> String {
    from_lists(rng, FIRST_NAMES, HELD_OUT_FIRST)
}

pub fn last_name(rng: &mut Rng) -> String {
    let name = from_lists(rng, LAST_NAMES, HELD_OUT_LAST);
    if rng.random_range(0..5) == 0 {
        name.to_uppercase()
    } else {
        name
    }
}

pub fn full_name(rng: &mut Rng) -> String {
    let (f, l) = (first_name(rng), last_name(rng));
    match rng.random_range(0..4) {
        0 => format!("{} {f}", l.to_uppercase()),
        1 => format!("{}. {l}", f.chars().next().unwrap_or('A')),
        _ => format!("{f} {l}"),
    }
}

pub fn city(rng: &mut Rng) -> String {
    let c = from_lists(rng, CITIES, HELD_OUT_CITIES);
    if rng.random_range(0..6) == 0 {
        c.to_uppercase()
    } else {
        c
    }
}

fn ascii_slug(s: &str) -> String {
    sosie::scan::dict::fold(s)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

pub fn email(rng: &mut Rng) -> String {
    let (f, l) = (ascii_slug(&first_name(rng)), ascii_slug(&last_name(rng)));
    let local = match rng.random_range(0..4) {
        0 => format!("{f}.{l}"),
        1 => format!("{}{l}", &f[..1.min(f.len())]),
        2 => format!("{f}{}", rng.random_range(1..999)),
        _ => format!("{l}_{f}"),
    };
    format!("{local}@{}", pick(rng, DOMAINS))
}

pub fn phone(rng: &mut Rng) -> String {
    let digits: String = (0..8)
        .map(|_| char::from(b'0' + rng.random_range(0..10u8)))
        .collect();
    let lead = pick(rng, &["1", "2", "3", "4", "5", "6", "7", "9"]);
    match rng.random_range(0..4) {
        0 => format!("0{lead}{digits}"),
        1 => {
            let d = format!("0{lead}{digits}");
            d.as_bytes()
                .chunks(2)
                .map(|c| std::str::from_utf8(c).unwrap())
                .collect::<Vec<_>>()
                .join(" ")
        }
        2 => format!("+33{lead}{digits}"),
        _ => format!("+44 7{}", &digits[..8.min(digits.len())]),
    }
}

fn mod97(digits: &str) -> u32 {
    digits
        .bytes()
        .fold(0u32, |acc, b| (acc * 10 + u32::from(b - b'0')) % 97)
}

fn iban_digits(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_digit() {
                c.to_string()
            } else {
                (c as u32 - 'A' as u32 + 10).to_string()
            }
        })
        .collect()
}

pub fn iban(rng: &mut Rng) -> String {
    let bban: String = (0..23)
        .map(|_| char::from(b'0' + rng.random_range(0..10u8)))
        .collect();
    let check = 98 - mod97(&iban_digits(&format!("{bban}FR00")));
    let iban = format!("FR{check:02}{bban}");
    debug_assert!(sosie::presets::iban_is_valid(&iban));
    if rng.random_range(0..3) == 0 {
        iban.as_bytes()
            .chunks(4)
            .map(|c| std::str::from_utf8(c).unwrap())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        iban
    }
}

pub fn bic(rng: &mut Rng) -> String {
    let letters = |rng: &mut Rng, n: usize| -> String {
        (0..n)
            .map(|_| char::from(b'A' + rng.random_range(0..26u8)))
            .collect()
    };
    let bank = letters(rng, 4);
    let loc = letters(rng, 2);
    if rng.random_range(0..2) == 0 {
        format!("{bank}FR{loc}")
    } else {
        format!("{bank}FR{loc}XXX")
    }
}

pub fn ip(rng: &mut Rng) -> String {
    if rng.random_range(0..5) == 0 {
        format!(
            "2001:db8:{:x}::{:x}",
            rng.random_range(0..0xffffu32),
            rng.random_range(1..0xffffu32)
        )
    } else {
        format!(
            "{}.{}.{}.{}",
            rng.random_range(1..224u32),
            rng.random_range(0..256u32),
            rng.random_range(0..256u32),
            rng.random_range(1..255u32)
        )
    }
}

pub fn street(rng: &mut Rng) -> String {
    let n = rng.random_range(1..250u32);
    if rng.random_range(0..3) == 0 {
        format!(
            "{n} {} {}",
            pick(rng, STREET_NAMES_EN),
            pick(rng, STREET_TYPES_EN)
        )
    } else {
        let bis = if rng.random_range(0..8) == 0 {
            " bis"
        } else {
            ""
        };
        format!(
            "{n}{bis} {} {}",
            pick(rng, STREET_TYPES_FR),
            pick(rng, STREET_NAMES_FR)
        )
    }
}

pub fn postcode(rng: &mut Rng) -> String {
    format!(
        "{:02}{:03}",
        rng.random_range(1..96u32),
        rng.random_range(0..1000u32)
    )
}

pub fn date(rng: &mut Rng, years: std::ops::RangeInclusive<u32>) -> String {
    format!(
        "{}-{:02}-{:02}",
        rng.random_range(years),
        rng.random_range(1..=12u32),
        rng.random_range(1..=28u32)
    )
}

pub fn datetime(rng: &mut Rng) -> String {
    format!(
        "{} {:02}:{:02}:{:02}",
        date(rng, 2018..=2026),
        rng.random_range(0..24u32),
        rng.random_range(0..60u32),
        rng.random_range(0..60u32)
    )
}

fn luhn_complete(body: &str) -> String {
    for check in 0..10u8 {
        let candidate = format!("{body}{}", char::from(b'0' + check));
        if sosie::presets::luhn_is_valid(&candidate) {
            return candidate;
        }
    }
    unreachable!("a Luhn check digit always exists")
}

pub fn siren(rng: &mut Rng) -> String {
    let body: String = (0..8)
        .map(|_| char::from(b'0' + rng.random_range(0..10u8)))
        .collect();
    luhn_complete(&format!("{}{}", rng.random_range(1..10u8), &body[1..]))
}

pub fn siret(rng: &mut Rng) -> String {
    let nic: String = (0..4)
        .map(|_| char::from(b'0' + rng.random_range(0..10u8)))
        .collect();
    luhn_complete(&format!("{}{nic}", siren(rng)))
}

pub fn vat(rng: &mut Rng) -> String {
    let siren = siren(rng);
    let n: u64 = siren.parse().expect("digits");
    format!("FR{:02}{siren}", (12 + 3 * (n % 97)) % 97)
}

fn hex(rng: &mut Rng, n: usize) -> String {
    (0..n)
        .map(|_| char::from_digit(rng.random_range(0..16u32), 16).unwrap())
        .collect()
}

pub fn password_hash(rng: &mut Rng) -> String {
    let alphabet = b"./ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let tail: String = (0..53)
        .map(|_| char::from(alphabet[rng.random_range(0..alphabet.len())]))
        .collect();
    format!("$2y$13${tail}")
}

pub fn token(rng: &mut Rng) -> String {
    match rng.random_range(0..3) {
        0 => format!("tok_{}", hex(rng, 24)),
        1 => format!("sk_live_{}", hex(rng, 32)),
        _ => hex(rng, 64),
    }
}

pub fn checksum(rng: &mut Rng) -> String {
    hex(rng, 40)
}

pub fn uuid(rng: &mut Rng) -> String {
    format!(
        "{}-{}-4{}-a{}-{}",
        hex(rng, 8),
        hex(rng, 4),
        hex(rng, 3),
        hex(rng, 3),
        hex(rng, 12)
    )
}

pub fn username(rng: &mut Rng) -> String {
    let f = ascii_slug(&first_name(rng));
    let l = ascii_slug(&last_name(rng));
    match rng.random_range(0..3) {
        0 => format!("{}{l}", &f[..1.min(f.len())]),
        1 => format!("{f}{}", rng.random_range(1..99)),
        _ => format!("{f}_{}", &l[..3.min(l.len())]),
    }
}

pub fn free_text_pii(rng: &mut Rng) -> String {
    // Most user notes hold no PII; enough of them do to make the column risky.
    if rng.random_range(0..10) < 6 {
        return pick(rng, SENTENCES_PLAIN).to_string();
    }
    let template = if rng.random_range(0..2) == 0 {
        pick(rng, PII_SENTENCES_FR)
    } else {
        pick(rng, PII_SENTENCES_EN)
    };
    template
        .replace("{name}", &full_name(rng))
        .replace("{first}", &first_name(rng))
        .replace("{email}", &email(rng))
        .replace("{phone}", &phone(rng))
        .replace("{street}", &street(rng))
}

pub fn json_pii(rng: &mut Rng) -> String {
    format!(
        r#"{{"email":"{}","phone":"{}","newsletter":{}}}"#,
        email(rng),
        phone(rng),
        rng.random_range(0..2) == 0
    )
}

pub fn product(rng: &mut Rng) -> String {
    format!("{} {}", title_case(pick(rng, WORDS)), pick(rng, ADJECTIVES))
}

pub fn description(rng: &mut Rng) -> String {
    format!(
        "{} {} — {} Dimensions: {}x{} cm.",
        title_case(pick(rng, WORDS)),
        pick(rng, ADJECTIVES),
        pick(
            rng,
            &[
                "Fabriqué en France.",
                "Livré monté.",
                "Machine washable.",
                "Two-year warranty."
            ]
        ),
        rng.random_range(20..200u32),
        rng.random_range(20..200u32)
    )
}

pub fn sku(rng: &mut Rng) -> String {
    format!(
        "{}-{:05}",
        pick(rng, &["SKU", "REF", "ART", "PRD"]),
        rng.random_range(0..100_000u32)
    )
}

pub fn slug(rng: &mut Rng) -> String {
    format!(
        "{}-{}-{}",
        ascii_slug(pick(rng, WORDS)),
        ascii_slug(pick(rng, ADJECTIVES)),
        rng.random_range(1..999u32)
    )
}

pub fn url(rng: &mut Rng) -> String {
    format!("https://cdn.example.com/media/{}.jpg", slug(rng))
}

pub fn price(rng: &mut Rng) -> String {
    format!(
        "{}.{:02}",
        rng.random_range(1..2000u32),
        rng.random_range(0..100u32)
    )
}

pub fn status(rng: &mut Rng) -> String {
    pick(rng, STATUSES).to_string()
}

pub fn locale(rng: &mut Rng) -> String {
    pick(rng, &["fr_FR", "en_US", "en_GB", "de_DE", "es_ES", "it_IT"]).to_string()
}

pub fn currency(rng: &mut Rng) -> String {
    pick(rng, &["EUR", "USD", "GBP", "CHF"]).to_string()
}

pub fn country(rng: &mut Rng) -> String {
    pick(
        rng,
        &["FR", "BE", "CH", "DE", "GB", "US", "ES", "IT", "LU", "CA"],
    )
    .to_string()
}

pub fn color(rng: &mut Rng) -> String {
    format!("#{}", hex(rng, 6))
}

pub fn version(rng: &mut Rng) -> String {
    format!(
        "{}.{}.{}",
        rng.random_range(0..5u32),
        rng.random_range(0..20u32),
        rng.random_range(0..50u32)
    )
}

pub fn html(rng: &mut Rng) -> String {
    format!(
        "<p>{}</p><ul><li>{}</li></ul>",
        description(rng),
        product(rng)
    )
}

pub fn json_conf(rng: &mut Rng) -> String {
    format!(
        r#"{{"theme":"{}","items_per_page":{},"beta":{}}}"#,
        pick(rng, &["dark", "light"]),
        rng.random_range(10..100u32),
        rng.random_range(0..2) == 0
    )
}

pub fn company(rng: &mut Rng) -> String {
    pick(rng, COMPANIES).to_string()
}

pub fn category(rng: &mut Rng) -> String {
    title_case(pick(rng, WORDS))
}
