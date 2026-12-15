//! Annotated free-text corpus for the NER spike (`docs/ROADMAP_IA.md`, phase
//! 2): realistic FR and EN documents (letters, emails, meeting notes, HR and
//! medical notes) built from templates, with the exact byte span of every
//! entity. Values are synthetic (`synth.rs`).
//!
//! Slots: `{PER}` full name, `{FIRST}` first name, `{LOC}` city, `{ORG}`
//! organization, `{ADDR}` street address, `{EMAIL}`, `{PHONE}`, `{IBAN}`.
//! Labels: `PER`, `LOC`, `ORG` (scored against the NER model) and `ADDRESS`,
//! `EMAIL`, `PHONE`, `IBAN` (sosie's rules).

use rand::RngExt;
use serde::Serialize;

use crate::synth::{self, Rng};

const FR: &[&str] = &[
    "Bonjour {FIRST},\n\nSuite à notre échange de ce matin, je vous confirme le rendez-vous avec {PER} le 12 mars à {LOC}. Vous pouvez me joindre au {PHONE} ou par mail à {EMAIL}.\n\nCordialement,\n{PER}\n{ORG}",
    "Compte rendu de réunion — {ORG}\nPrésents : {PER}, {PER} et {PER}.\nPoints abordés : renouvellement du contrat avec {ORG}, ouverture de l'agence de {LOC}. {FIRST} enverra la proposition avant vendredi.",
    "Madame, Monsieur,\n\nJe soussigné {PER}, demeurant {ADDR}, {LOC}, sollicite le remboursement de ma commande. Merci de verser la somme sur le compte {IBAN}.\n\n{PER}",
    "Note RH : {PER} rejoint l'équipe de {LOC} le 2 septembre. Son responsable sera {PER}. Prévoir un badge et un poste de travail, contact : {EMAIL}.",
    "Le patient {PER}, né à {LOC}, a été reçu en consultation par le docteur {PER}. Adresse : {ADDR}, {LOC}. Téléphone : {PHONE}.",
    "Objet : réclamation\n\nMon colis n'est jamais arrivé à {LOC}. J'ai contacté {ORG} à plusieurs reprises sans réponse. Merci de rappeler {FIRST} au {PHONE}.",
    "{PER} et {PER} représentent la société {ORG} dans le litige qui l'oppose à {ORG}. L'audience est fixée au tribunal de {LOC}.",
    "Salut {FIRST} ! On se retrouve chez {PER} samedi, {ADDR} à {LOC}. Préviens {FIRST} si tu passes le prendre.",
    "Facture adressée à {ORG}, à l'attention de {PER}, {ADDR}, {LOC}. Règlement par virement sur le compte {IBAN}.",
    "Lors de son déplacement à {LOC}, {PER} a rencontré les équipes de {ORG} pour présenter le projet.",
    "Candidature de {PER} pour le poste de comptable chez {ORG}. Expérience précédente : six ans chez {ORG} à {LOC}. Joignable à {EMAIL}.",
    "Le contrat de location du logement situé {ADDR} à {LOC} est conclu entre {PER}, propriétaire, et {PER}, locataire.",
];

const EN: &[&str] = &[
    "Hi {FIRST},\n\nFollowing our call this morning, I can confirm the meeting with {PER} on March 12 in {LOC}. You can reach me on {PHONE} or at {EMAIL}.\n\nBest regards,\n{PER}\n{ORG}",
    "Meeting minutes — {ORG}\nAttendees: {PER}, {PER} and {PER}.\nTopics: contract renewal with {ORG}, opening of the {LOC} office. {FIRST} will send the proposal by Friday.",
    "Dear Sir or Madam,\n\nI, {PER}, residing at {ADDR}, {LOC}, request a refund for my order. Please transfer the amount to account {IBAN}.\n\n{PER}",
    "HR note: {PER} joins the {LOC} team on September 2. Their manager will be {PER}. Please prepare a badge and a laptop, contact: {EMAIL}.",
    "Patient {PER}, born in {LOC}, was seen by Dr. {PER}. Address: {ADDR}, {LOC}. Phone: {PHONE}.",
    "Subject: complaint\n\nMy parcel never arrived in {LOC}. I contacted {ORG} several times without an answer. Please call {FIRST} back on {PHONE}.",
    "{PER} and {PER} represent {ORG} in its dispute with {ORG}. The hearing is scheduled at the {LOC} court.",
    "Hey {FIRST}! Let's meet at {PER}'s place on Saturday, {ADDR} in {LOC}. Tell {FIRST} if you can pick them up.",
    "Invoice addressed to {ORG}, attention {PER}, {ADDR}, {LOC}. Payment by bank transfer to account {IBAN}.",
    "During a trip to {LOC}, {PER} met the {ORG} teams to present the project.",
    "Application from {PER} for the accountant position at {ORG}. Previous experience: six years at {ORG} in {LOC}. Reachable at {EMAIL}.",
    "The lease for the apartment at {ADDR} in {LOC} is agreed between {PER}, landlord, and {PER}, tenant.",
];

#[derive(Serialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub label: &'static str,
}

#[derive(Serialize)]
pub struct Doc {
    pub lang: &'static str,
    pub text: String,
    pub entities: Vec<Span>,
}

const ORG_PATTERNS_FR: &[&str] = &[
    "{L} & Fils",
    "Cabinet {L}",
    "Boulangerie {L}",
    "Garage {L}",
    "Transports {L}",
    "Clinique de {C}",
    "Mairie de {C}",
    "Pharmacie {L}",
    "Société Générale",
    "Crédit Agricole",
    "La Poste",
    "SNCF",
];
const ORG_PATTERNS_EN: &[&str] = &[
    "{L} & Sons",
    "{L} Consulting",
    "{L} Ltd",
    "{C} General Hospital",
    "{C} City Council",
    "Bank of {C}",
    "Acme Corporation",
    "Globex",
    "Initech",
    "{L} Law Group",
];

fn organization(rng: &mut Rng, lang: &str) -> String {
    let patterns = if lang == "fr" {
        ORG_PATTERNS_FR
    } else {
        ORG_PATTERNS_EN
    };
    let p = patterns[rng.random_range(0..patterns.len())];
    let last = synth::last_name(rng);
    let last = if last.chars().all(|c| !c.is_lowercase()) {
        synth_title(&last)
    } else {
        last
    };
    p.replace("{L}", &last).replace(
        "{C}",
        &synth::city(rng)
            .to_lowercase()
            .split(['-', ' '])
            .map(synth_title)
            .collect::<Vec<_>>()
            .join("-"),
    )
}

fn synth_title(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut c = lower.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

fn person(rng: &mut Rng) -> String {
    // Documents write names in natural case; a few in "LAST First" form.
    let (f, l) = (synth::first_name(rng), synth_title(&synth::last_name(rng)));
    if rng.random_range(0..8) == 0 {
        format!("{} {f}", l.to_uppercase())
    } else {
        format!("{f} {l}")
    }
}

pub fn document(rng: &mut Rng, lang: &'static str) -> Doc {
    let templates = if lang == "fr" { FR } else { EN };
    let template = templates[rng.random_range(0..templates.len())];
    let mut text = String::new();
    let mut entities = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        text.push_str(&rest[..open]);
        let close = rest[open..].find('}').expect("closed slot") + open;
        let slot = &rest[open + 1..close];
        let (value, label) = match slot {
            "PER" => (person(rng), "PER"),
            "FIRST" => (synth::first_name(rng), "PER"),
            "LOC" => (synth_title_words(&synth::city(rng)), "LOC"),
            "ORG" => (organization(rng, lang), "ORG"),
            "ADDR" => (synth::street(rng), "ADDRESS"),
            "EMAIL" => (synth::email(rng), "EMAIL"),
            "PHONE" => (synth::phone(rng), "PHONE"),
            "IBAN" => (synth::iban(rng), "IBAN"),
            other => panic!("unknown slot {{{other}}}"),
        };
        let start = text.len();
        text.push_str(&value);
        entities.push(Span {
            start,
            end: text.len(),
            label,
        });
        rest = &rest[close + 1..];
    }
    text.push_str(rest);
    Doc {
        lang,
        text,
        entities,
    }
}

/// `SAINT-ÉTIENNE` / `saint-etienne` -> `Saint-Etienne`: cities as written in prose.
fn synth_title_words(s: &str) -> String {
    s.split_inclusive([' ', '-']).map(synth_title).collect()
}
