//! Column inventory of the corpus: names and types modeled on open-source
//! schemas (WordPress, WooCommerce, Magento, PrestaShop, Sylius, Drupal, Odoo,
//! Laravel…) plus legacy and business schemas with opaque or neutral names, the
//! cases rules miss. Values are always synthetic (`synth.rs`).
//!
//! One line per column: `schema table column sql_type generator`. The label
//! follows from the generator ([`label_of`]).

use crate::synth::{self, Rng};

pub const INVENTORY: &str = "
wordpress wp_users user_login varchar username
wordpress wp_users user_pass varchar password
wordpress wp_users user_nicename varchar username
wordpress wp_users user_email varchar email
wordpress wp_users user_url varchar url
wordpress wp_users user_registered datetime datetime
wordpress wp_users user_activation_key varchar token
wordpress wp_users display_name varchar full_name
wordpress wp_posts post_title text product
wordpress wp_posts post_content text html
wordpress wp_posts post_status varchar status
wordpress wp_posts post_name varchar slug
wordpress wp_comments comment_author varchar full_name
wordpress wp_comments comment_author_email varchar email
wordpress wp_comments comment_author_IP varchar ip
wordpress wp_comments comment_content text free_text
wordpress wp_comments comment_agent varchar status
wordpress wp_options option_value text json_conf
woocommerce wc_customer_lookup first_name varchar first_name
woocommerce wc_customer_lookup last_name varchar last_name
woocommerce wc_customer_lookup email varchar email
woocommerce wc_customer_lookup city varchar city
woocommerce wc_customer_lookup postcode varchar postcode
woocommerce wc_customer_lookup country char country
woocommerce wc_order_addresses address_1 varchar street
woocommerce wc_order_addresses address_2 varchar street
woocommerce wc_order_addresses phone varchar phone
woocommerce wc_orders customer_note text free_text
woocommerce wc_orders currency varchar currency
woocommerce wc_orders total_amount decimal price
woocommerce wc_orders ip_address varchar ip
woocommerce wc_orders status varchar status
magento customer_entity firstname varchar first_name
magento customer_entity lastname varchar last_name
magento customer_entity middlename varchar first_name
magento customer_entity dob date birth_date
magento customer_entity password_hash varchar password
magento customer_entity rp_token varchar token
magento customer_entity taxvat varchar vat
magento customer_address_entity street text street
magento customer_address_entity telephone varchar phone
magento customer_address_entity fax varchar phone
magento customer_address_entity company varchar company
magento customer_address_entity region varchar category
magento sales_order remote_ip varchar ip
magento sales_order customer_email varchar email
magento sales_order increment_id varchar sku
magento sales_order base_grand_total decimal price
magento catalog_product_entity sku varchar sku
magento catalog_product_entity_text value text description
prestashop ps_customer firstname varchar first_name
prestashop ps_customer lastname varchar last_name
prestashop ps_customer email varchar email
prestashop ps_customer passwd varchar password
prestashop ps_customer birthday date birth_date
prestashop ps_customer siret varchar siret
prestashop ps_customer ape varchar sku
prestashop ps_customer secure_key varchar token
prestashop ps_customer note text free_text
prestashop ps_address alias varchar category
prestashop ps_address address1 varchar street
prestashop ps_address address2 varchar street
prestashop ps_address postcode varchar postcode
prestashop ps_address city varchar city
prestashop ps_address phone_mobile varchar phone
prestashop ps_address vat_number varchar vat
prestashop ps_address dni varchar siren
prestashop ps_connections ip_address varchar ip
prestashop ps_product reference varchar sku
prestashop ps_product_lang name varchar product
sylius sylius_customer email varchar email
sylius sylius_customer email_canonical varchar email
sylius sylius_customer first_name varchar first_name
sylius sylius_customer last_name varchar last_name
sylius sylius_customer birthday datetime birth_date
sylius sylius_customer phone_number varchar phone
sylius sylius_address street varchar street
sylius sylius_address city varchar city
sylius sylius_address postcode varchar postcode
sylius sylius_address province_name varchar category
sylius sylius_shop_user username varchar username
sylius sylius_shop_user password varchar password
sylius sylius_shop_user email_verification_token varchar token
sylius sylius_order notes text free_text
sylius sylius_order locale_code varchar locale
sylius sylius_order checkout_state varchar status
sylius sylius_product_translation name varchar product
sylius sylius_product_translation slug varchar slug
drupal users_field_data name varchar username
drupal users_field_data mail varchar email
drupal users_field_data init varchar email
drupal users_field_data pass varchar password
drupal users_field_data timezone varchar locale
drupal node_field_data title varchar product
drupal comment_field_data hostname varchar ip
drupal comment_field_data subject varchar product
drupal comment__comment_body comment_body_value text free_text
drupal watchdog location text url
odoo res_partner name varchar full_name
odoo res_partner street varchar street
odoo res_partner street2 varchar street
odoo res_partner zip varchar postcode
odoo res_partner city varchar city
odoo res_partner email varchar email
odoo res_partner mobile varchar phone
odoo res_partner vat varchar vat
odoo res_partner comment text free_text
odoo res_partner ref varchar sku
odoo res_partner_bank acc_number varchar iban
odoo res_partner_bank acc_holder_name varchar full_name
odoo res_bank bic varchar bic
odoo product_template default_code varchar sku
odoo product_template description_sale text description
odoo hr_employee identification_id varchar siren
odoo hr_employee birthday date birth_date
odoo hr_employee private_email varchar email
odoo hr_employee place_of_birth varchar city
laravel users name varchar full_name
laravel users email varchar email
laravel users password varchar password
laravel users remember_token varchar token
laravel password_reset_tokens token varchar token
laravel sessions ip_address varchar ip
laravel sessions user_agent text status
laravel sessions payload text checksum
laravel personal_access_tokens abilities text json_conf
laravel failed_jobs uuid varchar uuid
symfony_shop user email varchar email
symfony_shop user roles json json_conf
symfony_shop user prenom varchar first_name
symfony_shop user nom varchar last_name
symfony_shop user telephone varchar phone
symfony_shop user date_naissance date birth_date
symfony_shop user pseudo varchar username
symfony_shop adresse ligne1 varchar street
symfony_shop adresse ville varchar city
symfony_shop adresse code_postal varchar postcode
symfony_shop commande reference varchar sku
symfony_shop commande statut varchar status
symfony_shop commande commentaire text free_text
symfony_shop produit libelle varchar product
symfony_shop produit prix decimal price
symfony_shop compte_bancaire iban varchar iban
symfony_shop compte_bancaire bic varchar bic
symfony_shop compte_bancaire titulaire varchar full_name
crm_fr contact civilite varchar status
crm_fr contact nom_complet varchar full_name
crm_fr contact courriel varchar email
crm_fr contact tel_portable varchar phone
crm_fr contact tel_fixe varchar phone
crm_fr contact adresse_postale varchar street
crm_fr contact commune varchar city
crm_fr contact cp varchar postcode
crm_fr contact libelle_client varchar full_name
crm_fr contact interlocuteur varchar full_name
crm_fr contact observations text free_text
crm_fr societe raison_sociale varchar company
crm_fr societe siren varchar siren
crm_fr societe siret_siege varchar siret
crm_fr societe num_tva varchar vat
crm_fr societe secteur varchar category
crm_fr societe site_web varchar url
erp_legacy CLIENT CLI_NM varchar full_name
erp_legacy CLIENT CLI_PRN varchar first_name
erp_legacy CLIENT CLI_ADR1 varchar street
erp_legacy CLIENT CLI_ADR2 varchar street
erp_legacy CLIENT CLI_VIL varchar city
erp_legacy CLIENT CLI_CP varchar postcode
erp_legacy CLIENT CLI_TEL varchar phone
erp_legacy CLIENT CLI_MEL varchar email
erp_legacy CLIENT CLI_DTN date birth_date
erp_legacy CLIENT CLI_RIB varchar iban
erp_legacy CLIENT CLI_OBS text free_text
erp_legacy CLIENT CLI_CAT varchar category
erp_legacy CLIENT CLI_STAT varchar status
erp_legacy ARTICLE ART_LIB varchar product
erp_legacy ARTICLE ART_REF varchar sku
erp_legacy ARTICLE ART_PX decimal price
hr_en employees fname varchar first_name
hr_en employees lname varchar last_name
hr_en employees full_nm varchar full_name
hr_en employees home_addr varchar street
hr_en employees home_town varchar city
hr_en employees zip varchar postcode
hr_en employees cell varchar phone
hr_en employees personal_mail varchar email
hr_en employees dob date birth_date
hr_en employees emergency_contact varchar full_name
hr_en employees manager_notes text free_text
hr_en employees job_title varchar category
hr_en employees department varchar category
hr_en payroll bank_account varchar iban
hr_en payroll swift_code varchar bic
hr_en payroll salary decimal price
clinic_en patients given_name varchar first_name
clinic_en patients family_name varchar last_name
clinic_en patients date_of_birth date birth_date
clinic_en patients contact_number varchar phone
clinic_en patients contact_email varchar email
clinic_en patients residence varchar street
clinic_en patients kin_name varchar full_name
clinic_en appointments reason text free_text
clinic_en appointments room varchar sku
clinic_en appointments starts_at datetime datetime
marketplace sellers shop_name varchar company
marketplace sellers owner varchar full_name
marketplace sellers payout_iban varchar iban
marketplace sellers legal_id varchar siret
marketplace sellers contact varchar email
marketplace buyers handle varchar username
marketplace buyers shipping_to varchar street
marketplace buyers shipping_city varchar city
marketplace buyers last_login_ip varchar ip
marketplace buyers preferences json json_pii
marketplace listings title varchar product
marketplace listings body text description
marketplace listings color varchar color
marketplace messages content text free_text
misc_app kv_store value text email
misc_app kv_store k varchar slug
misc_app import_rows col1 varchar full_name
misc_app import_rows col2 varchar city
misc_app import_rows col3 varchar price
misc_app import_rows col4 varchar phone
misc_app labels label varchar city
misc_app labels code varchar country
misc_app audit payload json json_pii
misc_app audit created_at datetime datetime
misc_app settings app_version varchar version
misc_app settings brand_color varchar color
misc_app files checksum varchar checksum
misc_app files path varchar url
woocommerce wc_orders date_paid date event_date
magento sales_order created_at date event_date
magento sales_shipment shipped_on date event_date
prestashop ps_orders delivery_date date event_date
prestashop ps_orders invoice_date date event_date
sylius sylius_promotion starts_at date event_date
odoo account_move invoice_date_due date event_date
odoo sale_order date_order date event_date
laravel subscriptions ends_at date event_date
symfony_shop commande date_livraison date event_date
crm_fr contact date_relance date event_date
erp_legacy CLIENT CLI_DTCREA date event_date
hr_en employees hire_date date event_date
hr_en payroll pay_date date event_date
clinic_en appointments visit_date date event_date
marketplace listings published_on date event_date
misc_app import_rows col5 varchar event_date
";

/// The corpus label of a generator (see `LABELS` in `src/scan/model.rs`).
pub fn label_of(generator: &str) -> &'static str {
    match generator {
        "email" => "email",
        "first_name" => "first_name",
        "last_name" => "last_name",
        "full_name" | "username" => "full_name",
        "phone" => "phone",
        "iban" => "iban",
        "bic" => "bic",
        "ip" => "ip",
        "street" => "address_line",
        "city" => "city",
        "postcode" => "postcode",
        "birth_date" => "date_shift",
        "siret" => "siret",
        "siren" => "siren",
        "vat" => "vat",
        "password" | "token" => "secret",
        "free_text" | "json_pii" => "free_text",
        _ => "none",
    }
}

/// One synthetic value from `generator`.
pub fn generate(generator: &str, rng: &mut Rng) -> String {
    match generator {
        "email" => synth::email(rng),
        "first_name" => synth::first_name(rng),
        "last_name" => synth::last_name(rng),
        "full_name" => synth::full_name(rng),
        "username" => synth::username(rng),
        "phone" => synth::phone(rng),
        "iban" => synth::iban(rng),
        "bic" => synth::bic(rng),
        "ip" => synth::ip(rng),
        "street" => synth::street(rng),
        "city" => synth::city(rng),
        "postcode" => synth::postcode(rng),
        "birth_date" => synth::date(rng, 1940..=2008),
        "siret" => synth::siret(rng),
        "siren" => synth::siren(rng),
        "vat" => synth::vat(rng),
        "password" => synth::password_hash(rng),
        "token" => synth::token(rng),
        "free_text" => synth::free_text_pii(rng),
        "json_pii" => synth::json_pii(rng),
        "product" => synth::product(rng),
        "description" => synth::description(rng),
        "html" => synth::html(rng),
        "sku" => synth::sku(rng),
        "slug" => synth::slug(rng),
        "url" => synth::url(rng),
        "price" => synth::price(rng),
        "status" => synth::status(rng),
        "locale" => synth::locale(rng),
        "currency" => synth::currency(rng),
        "country" => synth::country(rng),
        "color" => synth::color(rng),
        "version" => synth::version(rng),
        "json_conf" => synth::json_conf(rng),
        "company" => synth::company(rng),
        "category" => synth::category(rng),
        "checksum" => synth::checksum(rng),
        "uuid" => synth::uuid(rng),
        "datetime" => synth::datetime(rng),
        // Business dates (orders, invoices, hires): not personal, unlike birth dates.
        "event_date" => synth::date(rng, 2015..=2026),
        other => panic!("unknown generator `{other}` in the inventory"),
    }
}
