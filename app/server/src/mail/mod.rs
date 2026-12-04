//! I4 bulk e-mail (MBS_SendMail): batches of e-mails to the students of a calendar row, send one or all, the
//! outbox, templates and sender profiles.
//!
//! Same pattern as `crate::school`: every OP-MAIL-* is a plain function; BR-MAIL-* rules are enforced here on the
//! server; batch counts come only from `v_mail_batch_counts` (BR-MAIL-05). Delivery goes through EXT-01
//! ([`provider`]): Resend when `RESEND_API_KEY` is set at start, else the outbox mock (D-05, BR-MAIL-08). Every
//! attempt writes one `mail_outbox` row. JOB-01 (send all) is in [`job`].
//!
//! * OP-MAIL-01 [`create_batch_from_calendar`] (BR-MAIL-07, -01, -02).
//! * OP-MAIL-02 batch fields: [`BATCH`] registry with the AP-06 lock; [`delete_email`], [`delete_batch`].
//! * OP-MAIL-03 [`send_one`] (BR-MAIL-03, -04, -08).
//! * OP-MAIL-04 [`job::start`] (BR-MAIL-06, AP-09).
//! * OP-MAIL-05 [`render`] / [`render_template`] (preview, UI-27).
//! * OP-MAIL-06/07 templates and sender profiles (AP-08): [`TEMPLATE`], [`PROFILE`], [`create_template`],
//!   [`create_profile`] (BR-MAIL-09), [`delete_profile`].
//! * OP-MAIL-08 the outbox is read by `routes` (AP-13: both roles; no secret is ever in a row).

pub mod admin;
pub mod job;
pub mod provider;
pub mod routes;

pub use crate::convention::{begin, new_uuid, DResult, DomainError, Who};

use crate::admin::templates::{has_text, mail_values, merge_mail, sanitize};
use crate::audit;
use crate::auth::Role;
use crate::autosave::{self, FieldDef, Refusal, Registry, Stamp};
use crate::convention::policy::{ap03_domain, ap06_batch_editable, ap06_child_remove};
use crate::school::Kind;
use crate::AppState;
use provider::{MailProvider, OutboxMock, OutgoingMail, ProviderError, ProviderKind, ProviderReceipt, ResendProvider};
use rusqlite::types::Value;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

// ---------------------------------------------------------------------------------------------------------------
// Runtime: the provider and the running send-all jobs
// ---------------------------------------------------------------------------------------------------------------

/// Progress of one running send-all (JOB-01).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub total: i64,
    pub done: i64,
    pub failed: i64,
}

impl Progress {
    pub fn percent(&self) -> i64 {
        if self.total == 0 {
            100
        } else {
            self.done * 100 / self.total
        }
    }
}

/// The mail side of the app state: EXT-01 provider, JOB-01 registry (one job per batch, in memory: a restart stops
/// the job and a new send-all continues with the unsent rows), and the pause between two sends of a job.
pub struct Mailer {
    provider: Arc<dyn MailProvider>,
    jobs: Mutex<HashMap<String, Progress>>,
    pace: Duration,
}

impl Mailer {
    pub fn new(provider: Arc<dyn MailProvider>, pace: Duration) -> Self {
        Self { provider, jobs: Mutex::new(HashMap::new()), pace }
    }

    /// Resend when the key is set at start, else the outbox mock (D-05).
    pub fn from_config(config: &crate::config::Config) -> Self {
        let provider: Arc<dyn MailProvider> = match &config.resend_api_key {
            Some(key) => Arc::new(ResendProvider::new(key.clone(), provider::RESEND_API)),
            None => Arc::new(OutboxMock),
        };
        Self::new(provider, Duration::from_millis(config.mail_pace_ms))
    }

    pub fn kind(&self) -> ProviderKind {
        self.provider.kind()
    }

    /// True without a key: pages show the demo banner (D-05).
    pub fn is_mock(&self) -> bool {
        self.kind() == ProviderKind::Mock
    }

    pub fn progress(&self, batch: &str) -> Option<Progress> {
        self.lock().get(batch).copied()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Progress>> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn try_start(&self, batch: &str, total: i64) -> bool {
        let mut jobs = self.lock();
        if jobs.contains_key(batch) {
            return false;
        }
        jobs.insert(batch.to_owned(), Progress { total, done: 0, failed: 0 });
        true
    }

    fn step(&self, batch: &str, ok: bool) {
        if let Some(p) = self.lock().get_mut(batch) {
            p.done += 1;
            if !ok {
                p.failed += 1;
            }
        }
    }

    fn finish(&self, batch: &str) {
        self.lock().remove(batch);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// BR-MAIL-05: status and summary text
// ---------------------------------------------------------------------------------------------------------------

fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// BR-MAIL-05 (changed, D-31): "n enviado(s)" plus " m error(es)" when errors > 0; "Nuevo" only when nothing is sent
/// and no error exists; a batch with only errors shows "0 enviados m errores".
pub fn summary_text(sent: i64, errors: i64) -> String {
    if sent == 0 && errors == 0 {
        return "Nuevo".into();
    }
    let mut s = plural(sent, "enviado", "enviados");
    if errors > 0 {
        s.push(' ');
        s.push_str(&plural(errors, "error", "errores"));
    }
    s
}

/// Tag colour of the summary: red with errors, green when all are sent, blue while partly sent, neutral when new.
pub fn summary_tag(count: i64, sent: i64, errors: i64) -> &'static str {
    if errors > 0 {
        "err"
    } else if count > 0 && sent == count {
        "ok"
    } else if sent > 0 {
        "info"
    } else {
        ""
    }
}

/// Counts of one batch from `v_mail_batch_counts`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub count: i64,
    pub sent: i64,
    pub errors: i64,
}

impl Counts {
    pub fn unsent(&self) -> i64 {
        self.count - self.sent
    }
    pub fn summary(&self) -> String {
        summary_text(self.sent, self.errors)
    }
    pub fn tag(&self) -> &'static str {
        summary_tag(self.count, self.sent, self.errors)
    }
    /// Error rows that are not sent (they are part of the unsent rows).
    pub fn drafts(&self) -> i64 {
        self.unsent() - self.errors.min(self.unsent())
    }
}

pub fn counts(conn: &Connection, batch: &str) -> rusqlite::Result<Counts> {
    conn.query_row(
        "SELECT count, count_sent, count_errors FROM v_mail_batch_counts WHERE batch_uuid = ?1",
        [batch],
        |r| Ok(Counts { count: r.get(0)?, sent: r.get(1)?, errors: r.get(2)? }),
    )
}

/// One e-mail's status (BR-MAIL-05): Sent when sent, Error when error, else Draft.
pub fn email_status(sent: bool, error: bool) -> (&'static str, &'static str) {
    if sent {
        ("Enviado", "ok")
    } else if error {
        ("Error", "err")
    } else {
        ("Por enviar", "")
    }
}

/// BR-MAIL-02: the student's work e-mail and e-mail, empty ones dropped, joined with ", ".
pub fn recipients(email_work: Option<&str>, email: Option<&str>) -> Option<String> {
    let list: Vec<&str> = [email_work, email].into_iter().flatten().map(str::trim).filter(|s| !s.is_empty()).collect();
    (!list.is_empty()).then(|| list.join(", "))
}

/// "5/3/2027 5:10 p. m." from a stored timestamp (the list format of the design pages).
pub fn short_datetime(stored: &str) -> String {
    match crate::clock::parse(stored) {
        Some(t) => format!("{} {}", short_date(stored), crate::clock::spanish_time(t)),
        None => short_date(stored),
    }
}

/// "5/3/2027" from `YYYY-MM-DD...`.
pub fn short_date(stored: &str) -> String {
    use chrono::Datelike;
    match stored.get(..10).and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) {
        Some(d) => format!("{}/{}/{}", d.month(), d.day(), d.year()),
        None => stored.to_owned(),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// OP-MAIL-01: a batch from a calendar row
// ---------------------------------------------------------------------------------------------------------------

/// A recipient of a new batch: (student uuid, name, work e-mail, e-mail).
pub type Contact = (String, String, Option<String>, Option<String>);

/// OP-MAIL-01 (BR-MAIL-07): the students enrolled in the calendar row, one e-mail each. No enrollment: no batch
/// (`NoEnrollments`). Returns the batch uuid.
pub fn create_batch_from_calendar(tx: &Transaction, who: &Who, kind: Kind, calendar: &str) -> DResult<String> {
    ap03_domain(who)?;
    let offering: String = tx
        .query_row(
            &format!(
                "SELECT o.{} FROM {} c JOIN {} o ON o.uuid = c.{} WHERE c.uuid = ?1",
                kind.name_col(),
                kind.calendar_table(),
                kind.offering_table(),
                kind.calendar_offering_col()
            ),
            [calendar],
            |r| r.get(0),
        )
        .optional()?
        .ok_or(DomainError::NotFound)?;
    let contacts: Vec<Contact> = tx
        .prepare(&format!(
            "SELECT s.uuid, s.nombre, s.email_work, s.email FROM students s
              WHERE s.uuid IN (SELECT student_uuid FROM {} WHERE {} = ?1)
              ORDER BY s.nombre COLLATE NOCASE",
            kind.enrollment_table(),
            kind.enrollment_calendar_col()
        ))?
        .query_map([calendar], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<Result<_, _>>()?;
    if contacts.is_empty() {
        return Err(DomainError::NoEnrollments);
    }
    let first = crate::school::offerings::calendar_row(tx, kind, calendar)?.and_then(|r| r.first_date);
    let when = first.as_deref().and_then(crate::clock::spanish_date);
    // The subject starts as the default template's subject and the course ("Confirmación de su matrícula:
    // Suscripción de Préstamos FHA"); the class date stays in the source label.
    let title = match default_template(tx)? {
        Some((_, subject, _)) if !subject.trim().is_empty() => format!("{}: {offering}", subject.trim()),
        _ => offering.clone(),
    };
    let label = match &when {
        Some(d) => format!("{offering}, {d}"),
        None => offering,
    };
    create_batch(tx, who, &contacts, &title, Some(&label))
}

/// BR-MAIL-01 and BR-MAIL-02: the default sender profile and the default template (setting), subject and HTML
/// copied from the template, one e-mail per contact with the name copied. Changed: from a class row the subject
/// is the template subject and the course ("Confirmación de su matrícula: Suscripción de Préstamos FHA") instead
/// of "Sin título", so the student sees what the e-mail is about even when staff keep it.
pub fn create_batch(
    tx: &Transaction,
    who: &Who,
    contacts: &[Contact],
    title: &str,
    source_label: Option<&str>,
) -> DResult<String> {
    ap03_domain(who)?;
    let profile: Option<String> = tx
        .query_row("SELECT email FROM mail_profiles ORDER BY is_default DESC, email LIMIT 1", [], |r| r.get(0))
        .optional()?;
    let template = default_template(tx)?;
    let (tpl_uuid, subject, html) = match &template {
        Some(t) => (Some(t.0.clone()), Some(t.1.clone()), Some(t.2.clone())),
        None => (None, None, None),
    };
    let serial = crate::convention::next_serial(tx, "mail_batches", "serial", 0)?;
    let uuid = new_uuid();
    let title = if title.trim().is_empty() { "Sin título" } else { title.trim() };
    tx.execute(
        "INSERT INTO mail_batches (uuid, template_uuid, subject, body, body_entry, serial, title, from_email, source_label)
         VALUES (?1, ?2, ?3, ?4, '', ?5, ?6, ?7, ?8)",
        params![uuid, tpl_uuid, subject, html, serial, title, profile, source_label],
    )?;
    audit::stamp_created(tx, "mail_batches", "uuid", &uuid, &who.actor)?;
    for (student, name, work, email) in contacts {
        let eu = new_uuid();
        tx.execute(
            "INSERT INTO mail_emails (uuid, batch_uuid, student_uuid, name, to_addrs) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![eu, uuid, student, name, recipients(work.as_deref(), email.as_deref())],
        )?;
        audit::stamp_created(tx, "mail_emails", "uuid", &eu, &who.actor)?;
    }
    audit::log(
        tx,
        who.actor.user_id,
        "mail.batch_create",
        Some("mail_batches"),
        Some(&uuid),
        Some(&json!({ "text": format!("Envío «{title}»: {} correos", contacts.len()) })),
    )?;
    Ok(uuid)
}

/// (uuid, subject, html) of the template for new batches: the setting, else the first by name (D-20).
fn default_template(conn: &Connection) -> rusqlite::Result<Option<(String, String, String)>> {
    let set = crate::db::setting(conn, "mail.default_template_uuid")?.unwrap_or_default();
    conn.query_row(
        "SELECT uuid, subject, html_template FROM mail_templates
          ORDER BY uuid = ?1 DESC, COALESCE(name, subject) COLLATE NOCASE LIMIT 1",
        [set],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()
}

// ---------------------------------------------------------------------------------------------------------------
// OP-MAIL-02: batch fields, deletes
// ---------------------------------------------------------------------------------------------------------------

fn title200(s: &str) -> Result<Value, String> {
    autosave::required_text(s, 200).map_err(|_| "Escriba el asunto que verá el estudiante.".to_owned())
}
fn key64(s: &str) -> Result<Value, String> {
    autosave::required_text(s, 200).map_err(|_| "Escoja una opción de la lista.".to_owned())
}
/// The message: the editor's HTML, sanitized to the toolbar tags; `{{token}}` merge fields stay (UI-30 editor).
fn message(s: &str) -> Result<Value, String> {
    let clean = sanitize(s.trim());
    if clean.len() > 100_000 {
        Err("El mensaje es demasiado largo.".into())
    } else if has_text(&clean) {
        Ok(Value::Text(clean))
    } else {
        Ok(Value::Text(String::new()))
    }
}

/// `PATCH /mail/batches/{id}` (OP-MAIL-02). Every field patches only while no e-mail of the batch is sent (AP-06).
/// `template_uuid` copies the template's subject and HTML into the batch (BR-MAIL-01).
pub static BATCH: Registry = Registry {
    table: "mail_batches",
    key_col: "uuid",
    stamp: Stamp::Full,
    fields: &[
        FieldDef::new("title", "title", "Asunto", title200),
        FieldDef::new("from_email", "from_email", "Remitente", key64),
        FieldDef::new("template_uuid", "template_uuid", "Plantilla", key64),
        FieldDef::new("body_entry", "body_entry", "Mensaje", message),
    ],
};

/// One batch field (OP-MAIL-02), with the AP-06 lock and the reference checks in the save transaction.
pub fn patch_batch(
    conn: &mut Connection,
    who: &Who,
    request_id: Option<&str>,
    batch: &str,
    name: &str,
    raw: &str,
) -> Result<Option<autosave::Outcome>, crate::error::AppError> {
    ap03_domain(who).map_err(|_| crate::error::AppError::Forbidden)?;
    let Some(def) = BATCH.get(name) else { return Ok(None) };
    let title: String = conn
        .query_row("SELECT title FROM mail_batches WHERE uuid = ?1", [batch], |r| r.get(0))
        .optional()?
        .ok_or(crate::error::AppError::NotFound)?;
    let record = format!("Envío «{title}»");
    let ctx = autosave::Ctx { actor: &who.actor, request_id, record: &record };
    let key = Value::Text(batch.to_owned());
    let outcome = autosave::save(conn, &BATCH, &key, def, raw, &ctx, |tx, _old, new| {
        if let Err(e) = ap06_batch_editable(tx, batch) {
            return Err(Refusal::Invalid(e.message()));
        }
        let Value::Text(v) = new else { return Ok(()) };
        match def.name {
            "from_email" => {
                let ok = tx.query_row("SELECT 1 FROM mail_profiles WHERE email = ?1", [v], |_| Ok(())).optional()?;
                if ok.is_none() {
                    return Err(Refusal::Invalid("Escoja un remitente de la lista.".into()));
                }
            }
            "template_uuid" => {
                let n = tx.execute(
                    "UPDATE mail_batches SET subject = t.subject, body = t.html_template
                       FROM (SELECT subject, html_template FROM mail_templates WHERE uuid = ?1) t WHERE uuid = ?2",
                    [v, batch],
                )?;
                if n == 0 {
                    return Err(Refusal::Invalid("Escoja una plantilla de la lista.".into()));
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(Some(outcome))
}

/// Attach (stored file uuid) or remove (empty) the batch attachment (OP-MAIL-02, AP-06 lock).
pub fn set_attachment(tx: &Transaction, who: &Who, batch: &str, file: Option<&str>) -> DResult<()> {
    ap03_domain(who)?;
    crate::school::offerings::exists(tx, "mail_batches", batch)?;
    ap06_batch_editable(tx, batch)?;
    let name: Option<String> = match file {
        Some(f) => Some(
            tx.query_row("SELECT filename FROM stored_files WHERE uuid = ?1", [f], |r| r.get(0))
                .optional()?
                .ok_or_else(|| DomainError::Validation("attachment", "Suba el archivo otra vez.".into()))?,
        ),
        None => None,
    };
    tx.execute(
        "UPDATE mail_batches SET attachment_file_uuid = ?1, attachment_name = ?2 WHERE uuid = ?3",
        params![file, name, batch],
    )?;
    audit::stamp_modified(tx, "mail_batches", "uuid", &batch, &who.actor)?;
    Ok(())
}

/// Removes one e-mail from a batch: only while no e-mail of the batch is sent (AP-06). Returns the batch uuid.
pub fn delete_email(tx: &Transaction, who: &Who, email: &str) -> DResult<String> {
    ap06_child_remove(who)?;
    let (batch, name): (String, Option<String>) = tx
        .query_row("SELECT batch_uuid, name FROM mail_emails WHERE uuid = ?1", [email], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?
        .ok_or(DomainError::NotFound)?;
    ap06_batch_editable(tx, &batch)?;
    tx.execute("DELETE FROM mail_emails WHERE uuid = ?1", [email])?;
    audit::log(
        tx,
        who.actor.user_id,
        "mail.email_delete",
        Some("mail_emails"),
        Some(email),
        Some(&json!({ "text": format!("Correo a {} quitado del envío", name.unwrap_or_default()) })),
    )?;
    Ok(batch)
}

/// Deletes a batch and its e-mails: only while none is sent (AP-06).
pub fn delete_batch(tx: &Transaction, who: &Who, batch: &str) -> DResult<()> {
    ap06_child_remove(who)?;
    let title: String = tx
        .query_row("SELECT title FROM mail_batches WHERE uuid = ?1", [batch], |r| r.get(0))
        .optional()?
        .ok_or(DomainError::NotFound)?;
    ap06_batch_editable(tx, batch)?;
    tx.execute("DELETE FROM mail_batches WHERE uuid = ?1", [batch])?;
    audit::log(
        tx,
        who.actor.user_id,
        "mail.batch_delete",
        Some("mail_batches"),
        Some(batch),
        Some(&json!({ "text": format!("Envío «{title}» borrado") })),
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// OP-MAIL-05 / BR-MAIL-03: rendering
// ---------------------------------------------------------------------------------------------------------------

/// The template letter fields of UI-31 beside the student fields of [`crate::admin::templates::MAIL_FIELDS`]:
/// (token, label). `{{nombre}}` (a student field) is the recipient name (`<SCI_NAME>` of the source).
pub const DESIGN_FIELDS: &[(&str, &str)] = &[
    ("mensaje", "Mensaje del envío"),
    ("remitente", "Nombre del remitente"),
    ("cargo_remitente", "Cargo del remitente"),
];

/// The source tokens and the editor fields that replace them (a migrated FileMaker design opens in the editor).
const LEGACY_TOKENS: &[(&str, &str)] = &[
    ("<SCI_NAME>", "{{nombre}}"),
    ("<SCI_BODY>", "{{mensaje}}"),
    ("<SCI_USER>", "{{remitente}}"),
    ("<SCI_TITLE>", "{{cargo_remitente}}"),
];

/// A design in the source form (`<SCI_*>` tags) with the editor fields instead.
pub fn legacy_to_fields(html: &str) -> String {
    LEGACY_TOKENS.iter().fold(html.to_owned(), |s, (from, to)| s.replace(from, to))
}

/// The letter frame every e-mail shares (UI-31 edits only the letter): font, width and the inline styles of the
/// editor tags, because mail clients drop style sheets.
pub fn mail_frame(letter: &str) -> String {
    let styled = style_tags(letter);
    format!(
        "<div style=\"font-family:Arial,Helvetica,sans-serif;font-size:15px;line-height:1.55;color:#1d1c1a;max-width:600px;margin:0 auto\">{styled}</div>"
    )
}

/// Text typed on the first line of the editor has no paragraph: wrap it, so the letter keeps its spacing.
pub fn lead_paragraph(html: &str) -> String {
    const BLOCKS: [&str; 3] = ["<p", "<h2", "<ul"];
    let t = html.trim();
    if t.is_empty() || BLOCKS.iter().any(|b| t.starts_with(b)) {
        return t.to_owned();
    }
    let cut = BLOCKS.iter().filter_map(|b| t.find(b)).min().unwrap_or(t.len());
    format!("<p>{}</p>{}", &t[..cut], &t[cut..])
}

/// Inline styles for the bare editor tags (template letter and batch message).
pub fn style_tags(html: &str) -> String {
    html.replace("<h2>", "<h2 style=\"margin:0 0 18px;font-size:18px;font-weight:700;color:#0f6e66\">")
        .replace("<p>", "<p style=\"margin:0 0 14px\">")
        .replace("<ul>", "<ul style=\"margin:0 0 14px;padding-left:22px\">")
}

/// BR-MAIL-03: the recipient name, the batch message (HTML) and the sender profile name and title go into the
/// template. A UI-31 design uses the editor fields (`{{nombre}}`, `{{mensaje}}`, `{{remitente}}`,
/// `{{cargo_remitente}}`) and gets [`mail_frame`]; a migrated design keeps the source tags (`<SCI_NAME>`,
/// `<SCI_BODY>`, `<SCI_USER>`, `<SCI_TITLE>`) and its own HTML. `name`, `user` and `title` are plain text (escaped
/// here); `body_html` is HTML. Other student fields stay for [`merge_mail`].
pub fn render_template(template_html: &str, body_html: &str, name: &str, user: &str, title: &str) -> String {
    let esc = crate::admin::templates::escape;
    if template_html.contains("<SCI_") {
        return template_html
            .replace("<SCI_NAME>", &esc(name))
            .replace("<SCI_USER>", &esc(user))
            .replace("<SCI_TITLE>", &esc(title))
            .replace("<SCI_BODY>", body_html);
    }
    let letter = template_html
        .replace("{{nombre}}", &esc(name))
        .replace("{{remitente}}", &esc(user))
        .replace("{{cargo_remitente}}", &esc(title));
    // The message is block HTML: a paragraph that holds only the field gives way to it.
    let (before, after) = match letter.split_once("<p>{{mensaje}}</p>") {
        Some((b, a)) => (b.to_owned(), a.to_owned()),
        None => match letter.split_once("{{mensaje}}") {
            Some((b, a)) => (b.to_owned(), a.to_owned()),
            None => (letter, String::new()),
        },
    };
    let framed = mail_frame(&format!("{before}\u{1}{after}"));
    framed.replacen('\u{1}', body_html, 1)
}

/// The template with readable placeholders where the fields go (the "Plantilla" view of UI-27).
pub fn template_outline(template_html: &str) -> String {
    let mut out = render_template(
        template_html,
        "<p style=\"background:#eef6f5;padding:8px\">[Mensaje del envío]</p>",
        "[Nombre del estudiante]",
        "[Nombre del remitente]",
        "[Cargo del remitente]",
    );
    for f in crate::admin::templates::fields("mail") {
        out = out.replace(&format!("{{{{{}}}}}", f.token), &format!("[{}]", f.label));
    }
    out
}

/// One e-mail, rendered as it would leave now (OP-MAIL-05 preview and OP-MAIL-03 send).
#[derive(Clone, Debug)]
pub struct Rendered {
    pub email_uuid: String,
    pub batch_uuid: String,
    pub batch_serial: i64,
    pub batch_title: String,
    pub name: String,
    pub from_name: String,
    pub from_email: Option<String>,
    pub to: Option<String>,
    pub cc: Option<String>,
    pub bcc: Option<String>,
    pub subject: String,
    pub html: String,
    pub template_html: String,
    pub attachment_uuid: Option<String>,
    pub attachment_name: Option<String>,
    pub sent: bool,
    pub error: bool,
    pub sent_on: Option<String>,
    pub error_log: Option<String>,
    pub has_message: bool,
}

impl Rendered {
    /// `Name <email>` (the `from` of the provider request).
    pub fn from_header(&self) -> String {
        let email = self.from_email.clone().unwrap_or_default();
        if self.from_name.trim().is_empty() {
            email
        } else {
            format!("{} <{email}>", self.from_name.replace(['<', '>', '"'], ""))
        }
    }
}

pub fn render(conn: &Connection, email: &str) -> DResult<Rendered> {
    type Row = (
        (String, String, String, Option<String>, Option<String>, Option<String>, Option<String>),
        (bool, bool, Option<String>, Option<String>),
        (String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, i64),
        (Option<String>, Option<String>),
    );
    let row: Row = conn
        .query_row(
            "SELECT e.uuid, e.batch_uuid, e.student_uuid, e.name, e.to_addrs, e.cc, e.bcc,
                    e.sent, e.error, e.sent_on, e.error_log,
                    b.title, b.body, b.body_entry, b.from_email, b.attachment_file_uuid, b.attachment_name, b.serial,
                    p.name, p.title
               FROM mail_emails e JOIN mail_batches b ON b.uuid = e.batch_uuid
               LEFT JOIN mail_profiles p ON p.email = b.from_email
              WHERE e.uuid = ?1",
            [email],
            |r| {
                Ok((
                    (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?),
                    (r.get::<_, i64>(7)? == 1, r.get::<_, i64>(8)? == 1, r.get(9)?, r.get(10)?),
                    (r.get(11)?, r.get(12)?, r.get(13)?, r.get(14)?, r.get(15)?, r.get(16)?, r.get(17)?),
                    (r.get(18)?, r.get(19)?),
                ))
            },
        )
        .optional()?
        .ok_or(DomainError::NotFound)?;
    let ((uuid, batch, student, name, to, cc, bcc), (sent, error, sent_on, error_log), b, (pname, ptitle)) = row;
    let (title, template_html, body_entry, from_email, att_uuid, att_name, serial) = b;
    let template_html = template_html.unwrap_or_else(|| "<SCI_BODY>".into());
    let body_entry = body_entry.unwrap_or_default();
    let values = mail_values(conn, &student)?;
    let name = name.unwrap_or_default();
    let from_name = pname.unwrap_or_default();
    // Merge fields of the template first, then the message: a value never passes through the merge twice.
    let shell = merge_mail(
        &render_template(&template_html, "\u{1}SCI_BODY\u{1}", &name, &from_name, ptitle.as_deref().unwrap_or("")),
        &values,
    );
    let message = lead_paragraph(&merge_mail(&body_entry, &values));
    let message = if template_html.contains("<SCI_") { message } else { style_tags(&message) };
    let html = shell.replace("\u{1}SCI_BODY\u{1}", &message);
    Ok(Rendered {
        email_uuid: uuid,
        batch_uuid: batch,
        batch_serial: serial,
        batch_title: title.clone(),
        name,
        from_name,
        from_email,
        to,
        cc,
        bcc,
        subject: title,
        html,
        template_html,
        attachment_uuid: att_uuid,
        attachment_name: att_name,
        sent,
        error,
        sent_on,
        error_log,
        has_message: has_text(&body_entry),
    })
}

// ---------------------------------------------------------------------------------------------------------------
// OP-MAIL-03: send one (EXT-01, BR-MAIL-04)
// ---------------------------------------------------------------------------------------------------------------

/// A message ready for the provider, or the reason it cannot leave ("Preparación: ...", BR-MAIL-04 "Create:").
pub struct Prepared {
    pub rendered: Rendered,
    pub msg: OutgoingMail,
    pub problem: Option<String>,
}

fn split_addrs(s: Option<&str>) -> Vec<String> {
    s.unwrap_or("").split([',', ';']).map(str::trim).filter(|a| !a.is_empty()).map(str::to_owned).collect()
}

pub fn prepare(conn: &Connection, data_dir: &Path, email: &str) -> DResult<Prepared> {
    let r = render(conn, email)?;
    let accepted: i64 = conn.query_row(
        "SELECT COUNT(*) FROM mail_outbox WHERE email_uuid = ?1 AND status IN ('sent', 'mocked')",
        [email],
        |x| x.get(0),
    )?;
    let to = split_addrs(r.to.as_deref());
    let mut problem = None;
    if to.is_empty() {
        problem = Some("Preparación: el estudiante no tiene correo electrónico.".to_owned());
    } else if r.from_email.is_none() {
        problem = Some("Preparación: el envío no tiene remitente.".to_owned());
    }
    let mut attachment = None;
    if let Some(f) = &r.attachment_uuid {
        match crate::sys::files::get_file(conn, f)? {
            Some(sf) => match std::fs::read(data_dir.join(&sf.storage_path)) {
                Ok(bytes) => attachment = Some((sf.filename, bytes)),
                Err(_) => problem = problem.or(Some("Preparación: no se encontró el adjunto.".into())),
            },
            None => problem = problem.or(Some("Preparación: no se encontró el adjunto.".into())),
        }
    }
    let msg = OutgoingMail {
        from: r.from_header(),
        to,
        cc: split_addrs(r.cc.as_deref()),
        bcc: split_addrs(r.bcc.as_deref()),
        subject: r.subject.clone(),
        html: r.html.clone(),
        attachment,
        idempotency_key: if accepted == 0 { email.to_owned() } else { format!("{email}-{accepted}") },
    };
    Ok(Prepared { rendered: r, msg, problem })
}

/// BR-MAIL-04 and the outbox: one `mail_outbox` row per attempt; success sets `sent` and `sent_on` (and clears the
/// error flag; the log keeps the history); failure sets `error` and puts the message on top of `error_log`.
pub fn record(
    conn: &mut Connection,
    who: &Who,
    p: &Prepared,
    kind: ProviderKind,
    result: &Result<ProviderReceipt, ProviderError>,
) -> DResult<()> {
    let tx = begin(conn)?;
    let now = crate::clock::now_text();
    let (status, id, err) = match result {
        Ok(rc) if kind == ProviderKind::Mock => ("mocked", rc.id.clone(), None),
        Ok(rc) => ("sent", rc.id.clone(), None),
        Err(e) => ("failed", None, Some(e.message.clone())),
    };
    let r = &p.rendered;
    tx.execute(
        "INSERT INTO mail_outbox (email_uuid, provider, from_addr, to_addrs, cc, bcc, subject, html,
           attachment_file_uuid, status, provider_message_id, error, created_at, created_by)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            r.email_uuid,
            kind.as_db(),
            p.msg.from,
            p.msg.to.join(", "),
            r.cc,
            r.bcc,
            r.subject,
            r.html,
            r.attachment_uuid,
            status,
            id,
            err,
            now,
            who.actor.username
        ],
    )?;
    match &err {
        None => {
            tx.execute(
                "UPDATE mail_emails SET sent = 1, sent_on = ?1, error = 0 WHERE uuid = ?2",
                params![now, r.email_uuid],
            )?;
        }
        Some(m) => {
            let line = if m.starts_with("Preparación:") { m.clone() } else { format!("Envío: {m}") };
            tx.execute(
                "UPDATE mail_emails SET error = 1,
                        error_log = ?1 || CASE WHEN error_log IS NULL OR error_log = '' THEN '' ELSE char(10) || error_log END
                  WHERE uuid = ?2",
                params![line, r.email_uuid],
            )?;
        }
    }
    audit::stamp_modified(&tx, "mail_emails", "uuid", &r.email_uuid, &who.actor)?;
    tx.commit()?;
    Ok(())
}

/// The outcome of one send, for the row fragment and the toast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
    Ok,
    Failed(String),
}

/// OP-MAIL-03: render, call the provider outside any transaction and outside the database lock, then record.
pub async fn send_one(state: &AppState, who: &Who, email: &str) -> DResult<Sent> {
    ap03_domain(who)?;
    let prepared = {
        let conn = state.db();
        prepare(&conn, &state.config.data_dir, email)?
    };
    if !prepared.rendered.has_message {
        return Err(DomainError::EmptyMessage);
    }
    deliver(state, who, prepared).await
}

async fn deliver(state: &AppState, who: &Who, prepared: Prepared) -> DResult<Sent> {
    let kind = state.mail.kind();
    let result = match &prepared.problem {
        Some(m) => Err(ProviderError { message: m.clone() }),
        None => {
            let p = state.mail.provider.clone();
            let msg = prepared.msg.clone();
            tokio::task::spawn_blocking(move || p.send(&msg))
                .await
                .unwrap_or_else(|_| Err(ProviderError { message: "El envío se interrumpió.".into() }))
        }
    };
    record(&mut state.db(), who, &prepared, kind, &result)?;
    Ok(match result {
        Ok(_) => Sent::Ok,
        Err(e) => Sent::Failed(e.message),
    })
}

// ---------------------------------------------------------------------------------------------------------------
// OP-MAIL-06 / OP-MAIL-07: templates and sender profiles (AP-08)
// ---------------------------------------------------------------------------------------------------------------

fn ap08(who: &Who) -> DResult<()> {
    if who.role == Role::Admin {
        Ok(())
    } else {
        Err(DomainError::Forbidden)
    }
}

/// The letter a new template starts with: greeting, message, signature.
pub const NEW_TEMPLATE_HTML: &str =
    "<p>Hola {{nombre}}:</p><p>{{mensaje}}</p><p>{{remitente}}<br>{{cargo_remitente}}</p>";

pub fn create_template(tx: &Transaction, who: &Who, name: &str) -> DResult<String> {
    ap08(who)?;
    let name = crate::convention::required("name", name, 100)?;
    let uuid = new_uuid();
    tx.execute(
        "INSERT INTO mail_templates (uuid, name, subject, html_template) VALUES (?1, ?2, ?2, ?3)",
        params![uuid, name, NEW_TEMPLATE_HTML],
    )?;
    audit::stamp_created(tx, "mail_templates", "uuid", &uuid, &who.actor)?;
    audit::log(
        tx,
        who.actor.user_id,
        "mail.template_create",
        Some("mail_templates"),
        Some(&uuid),
        Some(&json!({ "text": format!("Plantilla de correo «{name}» creada") })),
    )?;
    Ok(uuid)
}

/// The template for new batches (D-20 setting `mail.default_template_uuid`).
pub fn set_default_template(tx: &Transaction, who: &Who, uuid: &str) -> DResult<()> {
    ap08(who)?;
    crate::school::offerings::exists(tx, "mail_templates", uuid)?;
    tx.execute(
        "UPDATE app_settings SET value = ?1, modified_at = ?2, modified_by = ?3 WHERE key = 'mail.default_template_uuid'",
        params![uuid, crate::clock::now_text(), who.actor.username],
    )?;
    Ok(())
}

fn email_ok(s: &str) -> bool {
    s.split_once('@').is_some_and(|(a, d)| !a.is_empty() && d.contains('.') && !d.ends_with('.')) && !s.contains(' ')
}

/// OP-MAIL-07 (BR-MAIL-09): a new sender profile; the e-mail is unique. The first profile becomes the default.
pub fn create_profile(tx: &Transaction, who: &Who, email: &str, name: &str, title: &str) -> DResult<()> {
    ap08(who)?;
    let email = email.trim().to_lowercase();
    if !email_ok(&email) {
        return Err(DomainError::Validation("email", "Escriba un e-mail como nombre@ejemplo.com.".into()));
    }
    let dup = tx.query_row("SELECT 1 FROM mail_profiles WHERE email = ?1", [&email], |_| Ok(())).optional()?;
    if dup.is_some() {
        return Err(DomainError::Validation(
            "email",
            format!("Ya existe un remitente con {email}. Cada e-mail es único."),
        ));
    }
    let name = crate::convention::optional("name", name, 100)?;
    let title = crate::convention::optional("title", title, 100)?;
    let first: i64 = tx.query_row("SELECT COUNT(*) = 0 FROM mail_profiles", [], |r| r.get(0))?;
    tx.execute(
        "INSERT INTO mail_profiles (email, name, title, is_default) VALUES (?1, ?2, ?3, ?4)",
        params![email, name, title, first],
    )?;
    audit::stamp_created(tx, "mail_profiles", "email", &email, &who.actor)?;
    audit::log(
        tx,
        who.actor.user_id,
        "mail.profile_create",
        Some("mail_profiles"),
        Some(&email),
        Some(&json!({ "text": format!("Remitente {email} añadido") })),
    )?;
    Ok(())
}

/// Removes a sender profile that no batch uses and that is not the default.
pub fn delete_profile(tx: &Transaction, who: &Who, email: &str) -> DResult<()> {
    ap08(who)?;
    let is_default: i64 = tx
        .query_row("SELECT is_default FROM mail_profiles WHERE email = ?1", [email], |r| r.get(0))
        .optional()?
        .ok_or(DomainError::NotFound)?;
    if is_default == 1 {
        return Err(DomainError::Validation(
            "profile",
            "Es el remitente predeterminado. Marque otro como predeterminado antes de quitarlo.".into(),
        ));
    }
    let used = crate::convention::count(tx, "SELECT COUNT(*) FROM mail_batches WHERE from_email = ?1", email)?;
    if used > 0 {
        return Err(DomainError::Validation(
            "profile",
            format!(
                "Lo usa{} {used} envío{}. No se quita.",
                if used == 1 { "" } else { "n" },
                if used == 1 { "" } else { "s" }
            ),
        ));
    }
    tx.execute("DELETE FROM mail_profiles WHERE email = ?1", [email])?;
    audit::log(
        tx,
        who.actor.user_id,
        "mail.profile_delete",
        Some("mail_profiles"),
        Some(email),
        Some(&json!({ "text": format!("Remitente {email} quitado") })),
    )?;
    Ok(())
}

/// `PATCH /admin/mail/templates/{id}` (OP-MAIL-06).
pub static TEMPLATE: Registry = Registry {
    table: "mail_templates",
    key_col: "uuid",
    stamp: Stamp::Full,
    fields: &[
        FieldDef::new("name", "name", "Nombre", |s| autosave::required_text(s, 100)),
        FieldDef::new("subject", "subject", "Asunto", |s| autosave::required_text(s, 200)),
        // The UI-31 editor sends p, br, b, i, h2 and lists with {{field}} chips; anything else is dropped.
        FieldDef::new("html_template", "html_template", "Carta", |s| {
            let clean = crate::admin::templates::sanitize(&legacy_to_fields(s));
            if !crate::admin::templates::has_text(&clean) {
                Err("Escriba la carta del correo.".into())
            } else if clean.len() > 100_000 {
                Err("La carta es demasiado larga.".into())
            } else {
                Ok(Value::Text(clean.trim().to_owned()))
            }
        }),
    ],
};

fn opt100(s: &str) -> Result<Value, String> {
    autosave::optional_text(s, 100)
}

/// `PATCH /admin/mail/profiles/{email}` (OP-MAIL-07): name, title, default (one default).
pub static PROFILE: Registry = Registry {
    table: "mail_profiles",
    key_col: "email",
    stamp: Stamp::Full,
    fields: &[
        FieldDef::new("name", "name", "Nombre", opt100),
        FieldDef::new("title", "title", "Cargo", opt100),
        FieldDef::new("is_default", "is_default", "Predeterminado", autosave::flag),
    ],
};

/// One template or profile field, ROLE-ADMIN only (AP-08). `None`: the field is not in the allow list.
pub fn patch_config(
    conn: &mut Connection,
    who: &Who,
    request_id: Option<&str>,
    reg: &'static Registry,
    key: &str,
    name: &str,
    raw: &str,
) -> Result<Option<autosave::Outcome>, crate::error::AppError> {
    ap08(who).map_err(|_| crate::error::AppError::Forbidden)?;
    let Some(def) = reg.get(name) else { return Ok(None) };
    let label: Option<String> = conn
        .query_row(
            &format!(
                "SELECT COALESCE({}, '') FROM {} WHERE {} = ?1",
                if reg.table == "mail_templates" { "name" } else { "email" },
                reg.table,
                reg.key_col
            ),
            [key],
            |r| r.get(0),
        )
        .optional()?;
    let Some(label) = label else { return Err(crate::error::AppError::NotFound) };
    let record =
        if reg.table == "mail_templates" { format!("Plantilla «{label}»") } else { format!("Remitente {label}") };
    let ctx = autosave::Ctx { actor: &who.actor, request_id, record: &record };
    let keyv = Value::Text(key.to_owned());
    let outcome = autosave::save(conn, reg, &keyv, def, raw, &ctx, |tx, old, new| {
        if def.name == "is_default" {
            match (old, new) {
                (Value::Integer(1), Value::Integer(0)) => {
                    return Err(Refusal::Invalid("Debe haber un remitente predeterminado: marque otro.".into()));
                }
                (_, Value::Integer(1)) => {
                    tx.execute("UPDATE mail_profiles SET is_default = 0 WHERE email <> ?1", [key])?;
                }
                _ => {}
            }
        }
        Ok(())
    })?;
    Ok(Some(outcome))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_text_follows_br_mail_05() {
        assert_eq!(summary_text(0, 0), "Nuevo");
        assert_eq!(summary_text(1, 0), "1 enviado");
        assert_eq!(summary_text(14, 1), "14 enviados 1 error");
        assert_eq!(summary_text(20, 3), "20 enviados 3 errores");
        assert_eq!(summary_text(0, 3), "0 enviados 3 errores");
        assert_eq!(summary_text(0, 1), "0 enviados 1 error");
    }

    #[test]
    fn recipients_drop_empty_ones() {
        assert_eq!(
            recipients(Some("w@ejemplo.com"), Some("e@ejemplo.com")).as_deref(),
            Some("w@ejemplo.com, e@ejemplo.com")
        );
        assert_eq!(recipients(Some(" "), Some("e@ejemplo.com")).as_deref(), Some("e@ejemplo.com"));
        assert_eq!(recipients(None, Some("")), None);
    }

    #[test]
    fn tokens_are_replaced() {
        let t = "<p>Hola <SCI_NAME>:</p><SCI_BODY><p><SCI_USER><br><SCI_TITLE></p>";
        let out = render_template(t, "<p>Mensaje</p>", "Ana <Demo>", "Escuela", "Coordinación");
        assert_eq!(out, "<p>Hola Ana &lt;Demo&gt;:</p><p>Mensaje</p><p>Escuela<br>Coordinación</p>");
    }

    #[test]
    fn editor_fields_are_replaced_inside_the_frame() {
        let t = "<p>Hola {{nombre}}:</p><p>{{mensaje}}</p><p>{{remitente}}<br>{{cargo_remitente}}</p>";
        let out = render_template(t, "<p>Mensaje</p>", "Ana <Demo>", "Escuela", "Coordinación");
        assert!(out.starts_with("<div style=\"font-family:Arial"), "{out}");
        assert!(out.contains(">Hola Ana &lt;Demo&gt;:</p><p>Mensaje</p><p style"), "{out}");
        assert!(out.contains(">Escuela<br>Coordinación</p></div>"), "{out}");
        assert_eq!(legacy_to_fields("<SCI_NAME>|<SCI_BODY>"), "{{nombre}}|{{mensaje}}");
        assert_eq!(lead_paragraph("Uno <b>dos</b><p>tres</p>"), "<p>Uno <b>dos</b></p><p>tres</p>");
        assert_eq!(lead_paragraph("<p>uno</p>"), "<p>uno</p>");
    }
}
