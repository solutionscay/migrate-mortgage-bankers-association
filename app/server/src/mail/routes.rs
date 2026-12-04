//! I4 mail screens for both roles (AP-03, AP-06, AP-09, AP-13). 05 "MAIL" routes:
//!
//! * `POST /calendar/{kind}/{id}/mail` (OP-MAIL-01, from UI-18): a batch for the enrolled students, then UI-26.
//!   No enrollment: back to the offering with a message, no batch.
//! * UI-25 `GET /mail/batches`: the batch list with the BR-MAIL-05 summary.
//! * UI-26 `GET /mail/batches/{id}`: batch header (autosave fields, AP-06 lock after the first send), counts, the
//!   e-mail rows; `PATCH /mail/batches/{id}` (one field; `attachment_file_uuid` is the file widget),
//!   `POST|DELETE /mail/batches/{id}/attachment`, `DELETE /mail/batches/{id}`, `DELETE /mail/emails/{id}`.
//! * `POST /mail/emails/{id}/send` (OP-MAIL-03), `POST /mail/batches/{id}/send-all` (OP-MAIL-04, `confirm=1`,
//!   JOB-01), `GET /mail/batches/{id}/progress` (polled every second while the job runs).
//! * UI-27 `GET /mail/emails/{id}/preview` (`?ver=plantilla` shows the template with placeholders).
//! * UI-28 `GET /mail/outbox`, `GET /mail/outbox/{id}`.
//!
//! Without `RESEND_API_KEY` the pages show the demo banner (D-05). No page ever shows the key (AP-13).

use super::{counts, email_status, job, short_date, short_datetime, Counts, DomainError, Progress, Sent, Who};
use crate::audit::RequestId;
use crate::auth::{CurrentUser, RequireStaff, Shell};
use crate::autosave::{self, Control, FieldView, OneField, Outcome};
use crate::error::AppError;
use crate::school::Kind;
use crate::sys::files::{self, FileField};
use crate::web::{is_htmx, render_page, render_page_status, Page};
use crate::AppState;
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Form, Router};
use rusqlite::{Connection, OptionalExtension};
use serde::Deserialize;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/calendar/{kind}/{id}/mail", post(create_from_calendar))
        .route("/mail/batches", get(batches_page))
        .route("/mail/batches/{id}", get(batch_page).patch(batch_patch).delete(batch_delete))
        .route("/mail/batches/{id}/attachment", post(attachment_set).delete(attachment_remove))
        .route("/mail/batches/{id}/send-all", post(send_all))
        .route("/mail/batches/{id}/progress", get(progress))
        .route("/mail/emails/{id}", delete(email_delete))
        .route("/mail/emails/{id}/send", post(email_send))
        .route("/mail/emails/{id}/preview", get(preview_page))
        .route("/mail/outbox", get(outbox_page))
        .route("/mail/outbox/{id}", get(outbox_message))
}

fn rid(r: &Option<Extension<RequestId>>) -> Option<&str> {
    r.as_ref().map(|r| r.0 .0.as_str())
}

/// 303 for a plain form; `HX-Redirect` for htmx.
fn go(headers: &HeaderMap, to: &str) -> Response {
    if is_htmx(headers) {
        let mut res = StatusCode::OK.into_response();
        if let Ok(v) = HeaderValue::from_str(to) {
            res.headers_mut().insert("hx-redirect", v);
        }
        res
    } else {
        Redirect::to(to).into_response()
    }
}

fn shell(user: &CurrentUser, nav: &'static str) -> Shell {
    Shell::new(user, "correos", nav)
}

fn app(e: DomainError) -> AppError {
    match e {
        DomainError::Forbidden => AppError::Forbidden,
        DomainError::NotFound => AppError::NotFound,
        e => AppError::Internal(format!("mail: {e:?}")),
    }
}

/// Page numbers for a pager: (number, current).
fn pages(total: i64, per: i64, page: i64) -> Vec<(i64, bool)> {
    let n = ((total + per - 1) / per).max(1);
    (1..=n).map(|p| (p, p == page)).collect()
}

/// Query string without `p`, for pager links.
fn keep(pairs: &[(&str, &str)]) -> String {
    pairs.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={}&", crate::web::urlencode(v))).collect()
}

// ===============================================================================================================
// OP-MAIL-01: from a calendar row
// ===============================================================================================================

async fn create_from_calendar(
    State(state): State<AppState>,
    staff: RequireStaff,
    headers: HeaderMap,
    Path((kind, id)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let kind = Kind::from_slug(&kind).ok_or(AppError::NotFound)?;
    let who = Who::of(&staff.0);
    let mut conn = state.db();
    let tx = super::begin(&mut conn)?;
    match super::create_batch_from_calendar(&tx, &who, kind, &id) {
        Ok(batch) => {
            tx.commit()?;
            Ok(go(&headers, &format!("/mail/batches/{batch}?hecho=creado")))
        }
        Err(DomainError::NoEnrollments) => {
            drop(tx);
            let offering: String = conn.query_row(
                &format!("SELECT {} FROM {} WHERE uuid = ?1", kind.calendar_offering_col(), kind.calendar_table()),
                [&id],
                |r| r.get(0),
            )?;
            Ok(go(&headers, &format!("/offerings/{}/{offering}?hecho=sin-matriculas", kind.slug())))
        }
        Err(e) => Err(app(e)),
    }
}

// ===============================================================================================================
// UI-25 Envíos
// ===============================================================================================================

pub struct BatchRow {
    pub uuid: String,
    pub serial: i64,
    pub title: String,
    pub created: String,
    pub sender: String,
    pub c: Counts,
}

#[derive(Template)]
#[template(path = "mail/batches.html", blocks = ["content"])]
pub struct BatchesPage {
    pub shell: Shell,
    pub mock: bool,
    pub rows: Vec<BatchRow>,
    pub total: i64,
    pub all: i64,
    pub q: String,
    pub sender: String,
    pub status: String,
    pub senders: Vec<String>,
    pub pages: Vec<(i64, bool)>,
    pub page: i64,
    pub keep: String,
    pub first: i64,
    pub last: i64,
    pub notice: Option<&'static str>,
}

impl Page for BatchesPage {
    fn render_fragment(&self) -> askama::Result<String> {
        self.as_content().render()
    }
}

#[derive(Deserialize, Default)]
struct ListQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    remitente: String,
    #[serde(default)]
    estatus: String,
    #[serde(default)]
    proveedor: String,
    p: Option<i64>,
    hecho: Option<String>,
}

const PER_PAGE: i64 = 25;

async fn batches_page(
    State(state): State<AppState>,
    staff: RequireStaff,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> Result<Response, AppError> {
    let conn = state.db();
    let status_sql = match q.estatus.as_str() {
        "nuevo" => " AND c.count_sent = 0 AND c.count_errors = 0",
        "enviados" => " AND c.count_sent > 0",
        "errores" => " AND c.count_errors > 0",
        _ => "",
    };
    let like = format!("%{}%", q.q.trim());
    let sql = format!(
        "SELECT b.uuid, b.serial, b.title, b.created_at, COALESCE(b.from_email, ''), c.count, c.count_sent, c.count_errors
           FROM mail_batches b JOIN v_mail_batch_counts c ON c.batch_uuid = b.uuid
          WHERE (?1 = '%%' OR b.title LIKE ?1 OR CAST(b.serial AS TEXT) = ?2)
            AND (?3 = '' OR b.from_email = ?3){status_sql}
          ORDER BY b.serial DESC"
    );
    let all_rows: Vec<BatchRow> = conn
        .prepare(&sql)?
        .query_map(rusqlite::params![like, q.q.trim().trim_start_matches('#'), q.remitente], |r| {
            Ok(BatchRow {
                uuid: r.get(0)?,
                serial: r.get(1)?,
                title: r.get(2)?,
                created: short_date(&r.get::<_, String>(3)?),
                sender: r.get(4)?,
                c: Counts { count: r.get(5)?, sent: r.get(6)?, errors: r.get(7)? },
            })
        })?
        .collect::<Result<_, _>>()?;
    let total = all_rows.len() as i64;
    let page = q.p.unwrap_or(1).clamp(1, ((total + PER_PAGE - 1) / PER_PAGE).max(1));
    let rows: Vec<BatchRow> =
        all_rows.into_iter().skip(((page - 1) * PER_PAGE) as usize).take(PER_PAGE as usize).collect();
    let senders = conn
        .prepare("SELECT email FROM mail_profiles ORDER BY email")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let all: i64 = conn.query_row("SELECT COUNT(*) FROM mail_batches", [], |r| r.get(0))?;
    let first = if total == 0 { 0 } else { (page - 1) * PER_PAGE + 1 };
    let last = (first + rows.len() as i64 - 1).max(0);
    let p = BatchesPage {
        shell: shell(&staff.0, "envios"),
        mock: state.mail.is_mock(),
        rows,
        total,
        all,
        pages: pages(total, PER_PAGE, page),
        page,
        keep: keep(&[("q", &q.q), ("remitente", &q.remitente), ("estatus", &q.estatus)]),
        q: q.q,
        sender: q.remitente,
        status: q.estatus,
        senders,
        first,
        last,
        notice: match q.hecho.as_deref() {
            Some("borrado") => Some("Envío borrado."),
            _ => None,
        },
    };
    Ok(render_page(&headers, &p)?.into_response())
}

// ===============================================================================================================
// UI-26 Envío de correos
// ===============================================================================================================

pub struct EmailRow {
    pub uuid: String,
    pub name: String,
    pub to: String,
    pub cc: String,
    pub status: &'static str,
    pub tag: &'static str,
    pub sent: bool,
    pub error: bool,
    pub sent_on: String,
    pub error_line: String,
}

/// The batch header: autosave fields while editable, else the saved values as text.
pub struct Header {
    pub title: FieldView,
    pub from: FieldView,
    pub template: FieldView,
    pub message: FieldView,
    pub attachment: FileField,
    pub title_text: String,
    pub from_text: String,
    pub template_text: String,
    pub message_html: String,
    pub attachment_name: Option<String>,
    pub attachment_uuid: Option<String>,
}

#[derive(Template)]
#[template(path = "mail/batch.html", blocks = ["content"])]
pub struct BatchPage {
    pub shell: Shell,
    pub mock: bool,
    pub uuid: String,
    pub serial: i64,
    pub title: String,
    pub created: String,
    pub source: String,
    pub editable: bool,
    pub h: Header,
    pub groups: Vec<crate::admin::templates::FieldGroup>,
    pub c: Counts,
    pub emails: Vec<EmailRow>,
    pub shown: usize,
    pub running: Option<Progress>,
    pub notice: Option<String>,
    pub refusal: Option<String>,
    pub filter: String,
    pub q: String,
    pub first_email: Option<String>,
    /// The CC and Error columns show only when a row has one (no column of dashes).
    pub cc_col: bool,
    pub err_col: bool,
}

impl Page for BatchPage {
    fn render_fragment(&self) -> askama::Result<String> {
        self.as_content().render()
    }
}

impl BatchPage {
    pub fn status_text(&self) -> String {
        match &self.running {
            Some(_) => format!("Enviando · {}", self.c.summary()),
            None => self.c.summary(),
        }
    }
    pub fn status_tag(&self) -> &'static str {
        if self.running.is_some() {
            "info"
        } else {
            self.c.tag()
        }
    }
    /// The confirm text of "Enviar todos".
    pub fn confirm_text(&self) -> String {
        let n = self.c.unsent();
        let mut s = format!(
            "Se enviará{} {n} correo{} del envío «{}»",
            if n == 1 { "" } else { "n" },
            if n == 1 { "" } else { "s" },
            self.title
        );
        if self.c.errors > 0 && self.c.drafts() > 0 {
            s.push_str(&format!(
                ": {} nuevo{} y {} con error",
                self.c.drafts(),
                if self.c.drafts() == 1 { "" } else { "s" },
                self.c.errors
            ));
        } else if self.c.errors > 0 {
            s.push_str(", que tuvieron error");
        }
        s.push('.');
        if self.c.sent > 0 {
            s.push_str(&format!(
                " {} ya enviado{} no se repite{}.",
                if self.c.sent == 1 { "El".to_owned() } else { format!("Los {}", self.c.sent) },
                if self.c.sent == 1 { "" } else { "s" },
                if self.c.sent == 1 { "" } else { "n" }
            ));
        }
        s
    }
}

fn batch_url(id: &str) -> String {
    format!("/mail/batches/{id}")
}

fn profile_options(conn: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    conn.prepare("SELECT email, COALESCE(name, '') FROM mail_profiles ORDER BY is_default DESC, email")?
        .query_map([], |r| {
            let (e, n): (String, String) = (r.get(0)?, r.get(1)?);
            Ok((e.clone(), if n.is_empty() { e } else { format!("{n} · {e}") }))
        })?
        .collect()
}

fn template_options(conn: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    conn.prepare(
        "SELECT uuid, COALESCE(name, subject) FROM mail_templates ORDER BY COALESCE(name, subject) COLLATE NOCASE",
    )?
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
    .collect()
}

fn batch_field(conn: &Connection, id: &str, name: &str, saved: String) -> rusqlite::Result<FieldView> {
    let url = batch_url(id);
    Ok(match name {
        "title" => FieldView::new(url, name, "ce-titulo", Control::Text, saved)
            .hint("Es la línea de asunto que ve el estudiante."),
        "from_email" => FieldView::new(url, name, "ce-de", Control::Select(profile_options(conn)?), saved),
        "template_uuid" => FieldView::new(url, name, "ce-plantilla", Control::Select(template_options(conn)?), saved)
            .hint("El diseño del correo: saludo, firma y pie."),
        _ => FieldView::new(url, name, "ce-msg", Control::Textarea(6), saved).class(" rte-source"),
    })
}

fn attachment_widget(conn: &Connection, id: &str) -> Result<FileField, AppError> {
    let uuid: Option<String> = conn
        .query_row("SELECT attachment_file_uuid FROM mail_batches WHERE uuid = ?1", [id], |r| r.get(0))
        .optional()?
        .ok_or(AppError::NotFound)?;
    let file = match uuid {
        Some(u) => files::get_file(conn, &u)?,
        None => None,
    };
    Ok(FileField::new("attachment_file_uuid", "adjunto", file).with_save_url(batch_url(id)))
}

fn email_rows(conn: &Connection, batch: &str) -> rusqlite::Result<Vec<EmailRow>> {
    conn.prepare(
        "SELECT uuid, COALESCE(name, ''), COALESCE(to_addrs, ''), COALESCE(cc, ''), sent, error, sent_on, error_log
           FROM mail_emails WHERE batch_uuid = ?1 ORDER BY name COLLATE NOCASE",
    )?
    .query_map([batch], |r| {
        let (sent, error) = (r.get::<_, i64>(4)? == 1, r.get::<_, i64>(5)? == 1);
        let (status, tag) = email_status(sent, error);
        let log: Option<String> = r.get(7)?;
        Ok(EmailRow {
            uuid: r.get(0)?,
            name: r.get(1)?,
            to: r.get(2)?,
            cc: r.get(3)?,
            status,
            tag,
            sent,
            error: error && !sent,
            sent_on: r.get::<_, Option<String>>(6)?.map(|s| short_datetime(&s)).unwrap_or_default(),
            error_line: if error && !sent {
                log.unwrap_or_default().lines().next().unwrap_or("").to_owned()
            } else {
                String::new()
            },
        })
    })?
    .collect()
}

#[derive(Deserialize, Default)]
struct BatchQuery {
    hecho: Option<String>,
    correo: Option<String>,
    #[serde(default)]
    estatus: String,
    #[serde(default)]
    q: String,
}

fn build_batch(
    state: &AppState,
    conn: &Connection,
    user: &CurrentUser,
    id: &str,
    q: &BatchQuery,
) -> Result<BatchPage, AppError> {
    type Head = (i64, String, String, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>);
    let (serial, title, created, source, from, template, body, att_name): Head = conn
        .query_row(
            "SELECT serial, title, created_at, source_label, from_email, template_uuid, body_entry, attachment_name
               FROM mail_batches WHERE uuid = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
        )
        .optional()?
        .ok_or(AppError::NotFound)?;
    let c = counts(conn, id)?;
    let editable = c.sent == 0;
    let att_uuid: Option<String> =
        conn.query_row("SELECT attachment_file_uuid FROM mail_batches WHERE uuid = ?1", [id], |r| r.get(0))?;
    let from_text =
        profile_options(conn)?.into_iter().find(|(e, _)| Some(e) == from.as_ref()).map(|(_, l)| l).unwrap_or_default();
    let template_text = template_options(conn)?
        .into_iter()
        .find(|(u, _)| Some(u) == template.as_ref())
        .map(|(_, l)| l)
        .unwrap_or_default();
    let body = body.unwrap_or_default();
    let h = Header {
        title: batch_field(conn, id, "title", title.clone())?,
        from: batch_field(conn, id, "from_email", from.unwrap_or_default())?,
        template: batch_field(conn, id, "template_uuid", template.unwrap_or_default())?,
        message: batch_field(conn, id, "body_entry", body.clone())?,
        attachment: attachment_widget(conn, id)?,
        title_text: title.clone(),
        from_text,
        template_text,
        message_html: message_readonly(&body),
        attachment_name: att_name,
        attachment_uuid: att_uuid,
    };
    let mut emails = email_rows(conn, id)?;
    let first_email = emails.first().map(|e| e.uuid.clone());
    let cc_col = emails.iter().any(|e| !e.cc.is_empty());
    let err_col = emails.iter().any(|e| e.error);
    let total_rows = emails.len();
    let needle = q.q.trim().to_lowercase();
    emails.retain(|e| {
        let st = match q.estatus.as_str() {
            "por-enviar" | "borrador" => !e.sent && !e.error,
            "enviado" => e.sent,
            "error" => e.error,
            _ => true,
        };
        st && (needle.is_empty() || e.name.to_lowercase().contains(&needle) || e.to.to_lowercase().contains(&needle))
    });
    let _ = total_rows;
    let notice = match q.hecho.as_deref() {
        Some("creado") => Some(format!(
            "Envío creado con {} correo{}. Escriba el mensaje y revise la vista previa antes de enviar.",
            c.count,
            if c.count == 1 { "" } else { "s" }
        )),
        Some("enviado") | Some("error") => {
            let who: Option<(String, String)> = q.correo.as_deref().and_then(|e| {
                conn.query_row(
                    "SELECT COALESCE(name, ''), COALESCE(to_addrs, '') FROM mail_emails WHERE uuid = ?1",
                    [e],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .ok()
                .flatten()
            });
            who.map(|(n, t)| {
                if q.hecho.as_deref() == Some("enviado") {
                    format!("Correo enviado a {n} ({t}).")
                } else {
                    format!("El correo a {n} no salió. Vea el error en su fila.")
                }
            })
        }
        Some("terminado") => Some(if c.errors > 0 {
            format!(
                "Envío terminado: {}. Revise las filas en rojo; «Enviar todos» reintenta solo los que no salieron.",
                c.summary()
            )
        } else {
            format!("Envío terminado: {}. Cada correo quedó en la bandeja de salida.", c.summary())
        }),
        Some("borrado") => Some("Correo quitado del envío.".into()),
        _ => None,
    };
    let mut shell = shell(user, "envios");
    shell.autosave = editable;
    let shown = emails.len();
    Ok(BatchPage {
        shell,
        mock: state.mail.is_mock(),
        uuid: id.to_owned(),
        serial,
        title,
        created: short_date(&created),
        source: source.unwrap_or_default(),
        editable,
        h,
        groups: crate::admin::templates::field_groups("mail"),
        c,
        emails,
        shown,
        running: state.mail.progress(id),
        notice,
        refusal: None,
        filter: q.estatus.clone(),
        q: q.q.clone(),
        first_email,
        cc_col,
        err_col,
    })
}

/// The saved message for a locked batch: merge fields shown as their Spanish labels in brackets.
fn message_readonly(body: &str) -> String {
    let mut out = body.to_owned();
    for f in crate::admin::templates::fields("mail") {
        for t in [format!("{{{{{}}}}}", f.token), format!("{{{{ {} }}}}", f.token)] {
            out = out.replace(&t, &format!("<span class=\"rte-chip\">{}</span>", f.label));
        }
    }
    out
}

async fn batch_page(
    State(state): State<AppState>,
    staff: RequireStaff,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<BatchQuery>,
) -> Result<Response, AppError> {
    let page = build_batch(&state, &state.db(), &staff.0, &id, &q)?;
    Ok(render_page(&headers, &page)?.into_response())
}

/// The batch page with a refusal message and the domain status (409 and friends).
fn batch_refusal(
    state: &AppState,
    user: &CurrentUser,
    headers: &HeaderMap,
    id: &str,
    e: DomainError,
) -> Result<Response, AppError> {
    if matches!(e, DomainError::Forbidden | DomainError::NotFound | DomainError::Db(_)) {
        return Err(app(e));
    }
    let status = e.status();
    let mut page = build_batch(state, &state.db(), user, id, &BatchQuery::default())?;
    page.refusal = Some(e.message());
    Ok(render_page_status(status, headers, &page))
}

async fn batch_patch(
    State(state): State<AppState>,
    staff: RequireStaff,
    r: Option<Extension<RequestId>>,
    Path(id): Path<String>,
    field: OneField,
) -> Result<Response, AppError> {
    let who = Who::of(&staff.0);
    let mut conn = state.db();
    if field.name == "attachment_file_uuid" {
        let v = field.value.trim();
        return attachment_apply(&mut conn, &who, &id, if v.is_empty() { None } else { Some(v) });
    }
    let Some(outcome) = super::patch_batch(&mut conn, &who, rid(&r), &id, &field.name, &field.value)? else {
        return Ok(autosave::contract_error("Este campo no se puede cambiar aquí."));
    };
    let def = super::BATCH.get(&field.name).ok_or(AppError::NotFound)?;
    let saved: rusqlite::types::Value =
        conn.query_row(&format!("SELECT {} FROM mail_batches WHERE uuid = ?1", def.column), [&id], |r| r.get(0))?;
    let view = batch_field(&conn, &id, def.name, autosave::text_of(&saved))?;
    let (view, extra) = match outcome {
        Outcome::Saved { changed, .. } => {
            let extra = if changed && def.name == "title" {
                autosave::oob("batch-title", &crate::admin::templates::escape(&autosave::text_of(&saved)))
            } else {
                String::new()
            };
            (view, extra)
        }
        Outcome::Invalid(m) => (view.refused(&field.value, m), String::new()),
    };
    Ok(autosave::respond(&view, &extra))
}

fn attachment_apply(conn: &mut Connection, who: &Who, id: &str, file: Option<&str>) -> Result<Response, AppError> {
    let res = (|| {
        let tx = super::begin(conn)?;
        super::set_attachment(&tx, who, id, file)?;
        tx.commit()?;
        Ok::<_, DomainError>(())
    })();
    let mut w = attachment_widget(conn, id)?;
    let status = match res {
        Ok(()) => StatusCode::OK,
        Err(DomainError::Validation(..)) => {
            w.error = Some("Suba el archivo otra vez.");
            StatusCode::UNPROCESSABLE_ENTITY
        }
        Err(DomainError::BatchLocked(_)) => {
            w.error = Some("Ya salieron correos de este envío: el adjunto no se cambia.");
            StatusCode::CONFLICT
        }
        Err(e) => return Err(app(e)),
    };
    Ok((status, Html(w.render()?)).into_response())
}

#[derive(Deserialize)]
struct AttachmentForm {
    #[serde(default)]
    attachment_file_uuid: String,
}

async fn attachment_set(
    State(state): State<AppState>,
    staff: RequireStaff,
    Path(id): Path<String>,
    Form(f): Form<AttachmentForm>,
) -> Result<Response, AppError> {
    let v = f.attachment_file_uuid.trim().to_owned();
    if v.is_empty() {
        let w = attachment_widget(&state.db(), &id)?;
        return Ok((StatusCode::UNPROCESSABLE_ENTITY, Html(w.render()?)).into_response());
    }
    attachment_apply(&mut state.db(), &Who::of(&staff.0), &id, Some(&v))
}

async fn attachment_remove(
    State(state): State<AppState>,
    staff: RequireStaff,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    attachment_apply(&mut state.db(), &Who::of(&staff.0), &id, None)
}

async fn batch_delete(
    State(state): State<AppState>,
    staff: RequireStaff,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let who = Who::of(&staff.0);
    let res = {
        let mut conn = state.db();
        let tx = super::begin(&mut conn)?;
        let r = super::delete_batch(&tx, &who, &id);
        if r.is_ok() {
            tx.commit()?;
        }
        r
    };
    match res {
        Ok(()) => Ok(go(&headers, "/mail/batches?hecho=borrado")),
        Err(e) => batch_refusal(&state, &staff.0, &headers, &id, e),
    }
}

async fn email_delete(
    State(state): State<AppState>,
    staff: RequireStaff,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let who = Who::of(&staff.0);
    let res = {
        let mut conn = state.db();
        let batch: Option<String> =
            conn.query_row("SELECT batch_uuid FROM mail_emails WHERE uuid = ?1", [&id], |r| r.get(0)).optional()?;
        let tx = super::begin(&mut conn)?;
        let r = super::delete_email(&tx, &who, &id);
        if r.is_ok() {
            tx.commit()?;
        }
        (batch, r)
    };
    match res {
        (_, Ok(batch)) => Ok(go(&headers, &format!("/mail/batches/{batch}?hecho=borrado"))),
        (Some(batch), Err(e)) => batch_refusal(&state, &staff.0, &headers, &batch, e),
        (None, Err(e)) => Err(app(e)),
    }
}

/// One field of an optional url-encoded body ("" when absent).
fn form_value(body: &[u8], name: &str) -> String {
    crate::web::form_pairs(body).into_iter().find(|(k, _)| k == name).map(|(_, v)| v).unwrap_or_default()
}

/// OP-MAIL-03. Back to the batch (or to the preview the button was on) with the outcome.
async fn email_send(
    State(state): State<AppState>,
    staff: RequireStaff,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Result<Response, AppError> {
    let who = Who::of(&staff.0);
    let batch: String = state
        .db()
        .query_row("SELECT batch_uuid FROM mail_emails WHERE uuid = ?1", [&id], |r| r.get(0))
        .optional()?
        .ok_or(AppError::NotFound)?;
    if state.mail.progress(&batch).is_some() {
        return batch_refusal(&state, &staff.0, &headers, &batch, DomainError::AlreadyRunning);
    }
    let back_preview = form_value(&body, "volver") == "preview";
    match super::send_one(&state, &who, &id).await {
        Ok(sent) => {
            let hecho = if sent == Sent::Ok { "enviado" } else { "error" };
            let to = if back_preview {
                format!("/mail/emails/{id}/preview?hecho={hecho}")
            } else {
                format!("/mail/batches/{batch}?hecho={hecho}&correo={id}#correos-lista")
            };
            Ok(go(&headers, &to))
        }
        Err(e) => batch_refusal(&state, &staff.0, &headers, &batch, e),
    }
}

/// OP-MAIL-04: two-step confirm (the dialog sends `confirm=1`), then JOB-01; the page polls the progress.
async fn send_all(
    State(state): State<AppState>,
    staff: RequireStaff,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Result<Response, AppError> {
    let who = Who::of(&staff.0);
    if form_value(&body, "confirm") != "1" {
        return batch_refusal(&state, &staff.0, &headers, &id, DomainError::ConfirmRequired);
    }
    match job::start(&state, &who, &id) {
        Ok(_) => Ok(go(&headers, &batch_url(&id))),
        Err(e) => batch_refusal(&state, &staff.0, &headers, &id, e),
    }
}

#[derive(Template)]
#[template(path = "mail/progress.html")]
pub struct ProgressPart {
    pub uuid: String,
    pub p: Progress,
}

/// While JOB-01 runs: the bar (polled every second). When it ends: back to the batch with the result.
async fn progress(
    State(state): State<AppState>,
    _staff: RequireStaff,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    match state.mail.progress(&id) {
        Some(p) => Ok(Html(ProgressPart { uuid: id, p }.render()?).into_response()),
        None => {
            crate::school::offerings::exists(&state.db(), "mail_batches", &id).map_err(app)?;
            Ok(go(&headers, &format!("/mail/batches/{id}?hecho=terminado")))
        }
    }
}

// ===============================================================================================================
// UI-27 Vista previa
// ===============================================================================================================

#[derive(Template)]
#[template(path = "mail/preview.html", blocks = ["content"])]
pub struct PreviewPage {
    pub shell: Shell,
    pub mock: bool,
    pub r: super::Rendered,
    pub template_view: bool,
    pub srcdoc: String,
    pub status: &'static str,
    pub tag: &'static str,
    pub sent_on: String,
    pub error_line: String,
    pub attachment_size: String,
    pub prev: Option<String>,
    pub next: Option<String>,
    pub position: String,
    pub notice: Option<String>,
    pub running: bool,
}

impl Page for PreviewPage {
    fn render_fragment(&self) -> askama::Result<String> {
        self.as_content().render()
    }
}

#[derive(Deserialize, Default)]
struct PreviewQuery {
    ver: Option<String>,
    hecho: Option<String>,
}

/// The HTML of a message for an `iframe srcdoc` (sandboxed, no scripts): a white page with the e-mail centred.
pub fn frame_doc(html: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"></head><body style=\"margin:0;padding:24px;background:#fff\">{html}</body></html>"
    )
}

async fn preview_page(
    State(state): State<AppState>,
    staff: RequireStaff,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<PreviewQuery>,
) -> Result<Response, AppError> {
    let conn = state.db();
    let r = super::render(&conn, &id).map_err(app)?;
    let template_view = q.ver.as_deref() == Some("plantilla");
    let srcdoc = frame_doc(&if template_view { super::template_outline(&r.template_html) } else { r.html.clone() });
    let (status, tag) = email_status(r.sent, r.error);
    let ids: Vec<String> = conn
        .prepare("SELECT uuid FROM mail_emails WHERE batch_uuid = ?1 ORDER BY name COLLATE NOCASE")?
        .query_map([&r.batch_uuid], |x| x.get(0))?
        .collect::<Result<_, _>>()?;
    let pos = ids.iter().position(|u| *u == id).unwrap_or(0);
    let attachment_size = match &r.attachment_uuid {
        Some(u) => files::get_file(&conn, u)?.map(|f| f.size_label()).unwrap_or_default(),
        None => String::new(),
    };
    let notice = match q.hecho.as_deref() {
        Some("enviado") => Some(format!("Correo enviado a {} ({}).", r.name, r.to.clone().unwrap_or_default())),
        Some("error") => Some(format!("El correo a {} no salió.", r.name)),
        _ => None,
    };
    let page = PreviewPage {
        shell: shell(&staff.0, "envios"),
        mock: state.mail.is_mock(),
        template_view,
        srcdoc,
        status,
        tag,
        sent_on: r.sent_on.as_deref().map(short_datetime).unwrap_or_default(),
        error_line: if r.error && !r.sent {
            r.error_log.clone().unwrap_or_default().lines().next().unwrap_or("").to_owned()
        } else {
            String::new()
        },
        attachment_size,
        prev: pos.checked_sub(1).and_then(|i| ids.get(i).cloned()),
        next: ids.get(pos + 1).cloned(),
        position: format!("{} de {}", pos + 1, ids.len()),
        notice,
        running: state.mail.progress(&r.batch_uuid).is_some(),
        r,
    };
    Ok(render_page(&headers, &page)?.into_response())
}

// ===============================================================================================================
// UI-28 Bandeja de salida
// ===============================================================================================================

pub struct OutboxRow {
    pub id: i64,
    pub date: String,
    pub name: String,
    pub to: String,
    pub subject: String,
    pub status: &'static str,
    pub tag: &'static str,
}

pub struct OutboxDetail {
    pub id: i64,
    pub at: String,
    pub from: String,
    pub name: String,
    pub to: String,
    pub cc: String,
    pub subject: String,
    pub status: &'static str,
    pub tag: &'static str,
    pub error: String,
    pub batch: Option<(String, String)>,
    pub attachment: Option<(String, String)>,
    pub srcdoc: String,
}

/// UI-28 as a mail client: the list on the left (its own scroll), the open message on the right. A row click
/// swaps only the reading pane (`reading` block, `HX-Target: ob-read`), so the list keeps its scroll position.
#[derive(Template)]
#[template(path = "mail/outbox.html", blocks = ["content", "reading"])]
pub struct OutboxPage {
    pub shell: Shell,
    pub mock: bool,
    pub rows: Vec<OutboxRow>,
    pub detail: Option<OutboxDetail>,
    pub total: i64,
    pub all: i64,
    pub q: String,
    pub provider: String,
    pub status: String,
    /// The provider filter shows only when the outbox holds more than one provider.
    pub providers: bool,
    pub pages: Vec<(i64, bool)>,
    pub page: i64,
    pub keep: String,
    pub first: i64,
    pub last: i64,
}

impl Page for OutboxPage {
    fn render_fragment(&self) -> askama::Result<String> {
        self.as_content().render()
    }
}

/// Status as a business viewer reads it: the provider took the message, or it refused it. In demo mode the
/// message stays on the server; the banner says so once, the rows do not repeat it.
fn outbox_status(s: &str) -> (&'static str, &'static str) {
    match s {
        "sent" | "mocked" => ("Enviado", "ok"),
        _ => ("Error", "err"),
    }
}

const OUTBOX_PER_PAGE: i64 = 50;

fn outbox(state: &AppState, user: &CurrentUser, q: &ListQuery, selected: Option<i64>) -> Result<OutboxPage, AppError> {
    let conn = state.db();
    let like = format!("%{}%", q.q.trim());
    let status_sql = match q.estatus.as_str() {
        "enviado" => " AND o.status IN ('sent', 'mocked')",
        "error" => " AND o.status = 'failed'",
        _ => "",
    };
    let provider = match q.proveedor.as_str() {
        "demostracion" => "mock",
        "resend" => "resend",
        _ => "",
    };
    let from_sql = "FROM mail_outbox o LEFT JOIN mail_emails e ON e.uuid = o.email_uuid";
    let where_sql = format!(
        "WHERE (?1 = '%%' OR o.to_addrs LIKE ?1 OR o.subject LIKE ?1 OR e.name LIKE ?1) AND (?2 = '' OR o.provider = ?2){status_sql}"
    );
    let total: i64 =
        conn.query_row(&format!("SELECT COUNT(*) {from_sql} {where_sql}"), rusqlite::params![like, provider], |r| {
            r.get(0)
        })?;
    let page = q.p.unwrap_or(1).clamp(1, ((total + OUTBOX_PER_PAGE - 1) / OUTBOX_PER_PAGE).max(1));
    let rows: Vec<OutboxRow> = conn
        .prepare(&format!(
            "SELECT o.id, o.created_at, COALESCE(e.name, ''), o.to_addrs, o.subject, o.status {from_sql} {where_sql}
              ORDER BY o.created_at DESC, o.id DESC LIMIT ?3 OFFSET ?4"
        ))?
        .query_map(rusqlite::params![like, provider, OUTBOX_PER_PAGE, (page - 1) * OUTBOX_PER_PAGE], |r| {
            let (status, tag) = outbox_status(&r.get::<_, String>(5)?);
            Ok(OutboxRow {
                id: r.get(0)?,
                date: short_date(&r.get::<_, String>(1)?),
                name: r.get(2)?,
                to: r.get(3)?,
                subject: r.get(4)?,
                status,
                tag,
            })
        })?
        .collect::<Result<_, _>>()?;
    let pick = selected.or_else(|| rows.first().map(|r| r.id));
    let detail = match pick {
        Some(id) => outbox_detail(&conn, id)?,
        None => None,
    };
    if selected.is_some() && detail.is_none() {
        return Err(AppError::NotFound);
    }
    let all: i64 = conn.query_row("SELECT COUNT(*) FROM mail_outbox", [], |r| r.get(0))?;
    let providers: i64 = conn.query_row("SELECT COUNT(DISTINCT provider) FROM mail_outbox", [], |r| r.get(0))?;
    let first = if total == 0 { 0 } else { (page - 1) * OUTBOX_PER_PAGE + 1 };
    let last = (first + rows.len() as i64 - 1).max(0);
    Ok(OutboxPage {
        shell: shell(user, "bandeja-salida"),
        mock: state.mail.is_mock(),
        rows,
        detail,
        total,
        all,
        providers: providers > 1 || !provider.is_empty(),
        pages: pages(total, OUTBOX_PER_PAGE, page),
        page,
        keep: keep(&[("q", &q.q), ("proveedor", &q.proveedor), ("estatus", &q.estatus)]),
        q: q.q.clone(),
        provider: q.proveedor.clone(),
        status: q.estatus.clone(),
        first,
        last,
    })
}

fn outbox_detail(conn: &Connection, id: i64) -> Result<Option<OutboxDetail>, AppError> {
    type Row = (String, String, String, Option<String>, String, String, Option<String>, Option<String>, Option<String>);
    let row: Option<Row> = conn
        .query_row(
            "SELECT created_at, from_addr, to_addrs, cc, subject, status, error, email_uuid, attachment_file_uuid
               FROM mail_outbox WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?)),
        )
        .optional()?;
    let Some((at, from, to, cc, subject, status, error, email, att)) = row else { return Ok(None) };
    let html: String = conn.query_row("SELECT html FROM mail_outbox WHERE id = ?1", [id], |r| r.get(0))?;
    let (name, batch) = match email {
        Some(e) => conn
            .query_row(
                "SELECT e.name, b.uuid, b.title FROM mail_emails e JOIN mail_batches b ON b.uuid = e.batch_uuid WHERE e.uuid = ?1",
                [e],
                |r| Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), Some((r.get(1)?, r.get(2)?)))),
            )
            .optional()?
            .unwrap_or_default(),
        None => (String::new(), None),
    };
    let attachment = match att {
        Some(u) => files::get_file(conn, &u)?.map(|f| (f.uuid, f.filename)),
        None => None,
    };
    let (status, tag) = outbox_status(&status);
    Ok(Some(OutboxDetail {
        id,
        at: short_datetime(&at),
        from,
        name,
        to,
        cc: cc.unwrap_or_default(),
        subject,
        status,
        tag,
        error: error.unwrap_or_default(),
        batch,
        attachment,
        srcdoc: frame_doc(&html),
    }))
}

async fn outbox_page(
    State(state): State<AppState>,
    staff: RequireStaff,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> Result<Response, AppError> {
    let page = outbox(&state, &staff.0, &q, None)?;
    Ok(render_page(&headers, &page)?.into_response())
}

/// A row of the list: the whole page, or only the reading pane when htmx asks for `#ob-read`.
async fn outbox_message(
    State(state): State<AppState>,
    staff: RequireStaff,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<ListQuery>,
) -> Result<Response, AppError> {
    let page = outbox(&state, &staff.0, &q, Some(id))?;
    if headers.get("hx-target").is_some_and(|v| v == "ob-read") {
        return Ok(axum::response::Html(page.as_reading().render()?).into_response());
    }
    Ok(render_page(&headers, &page)?.into_response())
}
