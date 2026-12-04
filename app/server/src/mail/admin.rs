//! UI-31 Plantillas y remitentes (OP-MAIL-06, OP-MAIL-07; AP-08 ROLE-ADMIN). Mounted under `/admin` by
//! `crate::admin::routes` behind `require_admin`, and every handler takes `RequireAdmin` too.
//!
//! * `GET /admin/mail/templates` (first template), `GET /admin/mail/templates/{id}`, `GET /admin/mail/profiles`.
//! * `POST /admin/mail/templates` (name), `PATCH /admin/mail/templates/{id}` (name, subject, HTML; the HTML answer
//!   carries the refreshed sample preview out of band), `POST /admin/mail/templates/{id}/default`.
//! * `GET /admin/mail/templates/{id}/preview` (UI-27 for a template: sample student, default sender).
//! * `POST /admin/mail/profiles` (BR-MAIL-09: a duplicate e-mail is refused with 422), `PATCH
//!   /admin/mail/profiles/{email}` (name, title, default), `DELETE /admin/mail/profiles/{email}`.

use super::{render_template, routes::frame_doc, DomainError, Who};
use crate::admin::templates::{escape, mail_values, merge_mail};
use crate::audit::RequestId;
use crate::auth::{CurrentUser, RequireAdmin, Shell};
use crate::autosave::{self, Control, FieldView, OneField, Outcome};
use crate::error::AppError;
use crate::web::{is_htmx, render_page, render_page_status, Page};
use crate::AppState;
use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Extension, Form, Router};
use rusqlite::{Connection, OptionalExtension};
use serde::Deserialize;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/mail/templates", get(templates_index).post(template_create))
        .route("/mail/templates/{id}", get(template_show).patch(template_patch))
        .route("/mail/templates/{id}/default", post(template_default))
        .route("/mail/templates/{id}/preview", get(template_preview))
        .route("/mail/templates/{id}/sample", post(template_sample))
        .route("/mail/profiles", get(profiles_index).post(profile_create))
        .route("/mail/profiles/{email}", axum::routing::patch(profile_patch).delete(profile_delete))
}

fn rid(r: &Option<Extension<RequestId>>) -> Option<&str> {
    r.as_ref().map(|r| r.0 .0.as_str())
}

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

pub struct TplRow {
    pub uuid: String,
    pub name: String,
    pub is_default: bool,
}

pub struct TplRecord {
    pub uuid: String,
    pub name: String,
    pub is_default: bool,
    pub name_f: FieldView,
    pub subject_f: FieldView,
    pub html_f: FieldView,
    pub sample: String,
    pub used: i64,
}

/// One group of the "Insertar campo" menu of the letter editor.
pub struct MenuGroup {
    pub label: &'static str,
    pub fields: Vec<(&'static str, &'static str)>,
}

/// Letter fields first, then the student and organization fields (no logo: a mail client cannot load it).
fn letter_menu() -> Vec<MenuGroup> {
    let mut out = vec![MenuGroup { label: "Carta", fields: super::DESIGN_FIELDS.to_vec() }];
    for g in crate::admin::templates::field_groups("mail") {
        let fields: Vec<_> = g.fields.iter().filter(|f| f.token != "logo").map(|f| (f.token, f.label)).collect();
        if !fields.is_empty() {
            out.push(MenuGroup { label: g.label, fields });
        }
    }
    out
}

pub struct ProfileRow {
    pub email: String,
    pub name_f: FieldView,
    pub title_f: FieldView,
    pub is_default: bool,
    pub used: i64,
}

#[derive(Default)]
pub struct NewProfile {
    pub email: String,
    pub name: String,
    pub title: String,
    pub error: Option<String>,
}

#[derive(Template)]
#[template(path = "mail/admin.html", blocks = ["content"])]
pub struct AdminPage {
    pub shell: Shell,
    pub mock: bool,
    pub templates: Vec<TplRow>,
    pub record: Option<TplRecord>,
    pub profiles: Vec<ProfileRow>,
    pub new_profile: NewProfile,
    pub new_template_error: Option<String>,
    pub menu: Vec<MenuGroup>,
    pub open: Option<&'static str>,
    pub notice: Option<String>,
    pub refusal: Option<String>,
    pub sample_name: String,
}

impl Page for AdminPage {
    fn render_fragment(&self) -> askama::Result<String> {
        self.as_content().render()
    }
}

fn tpl_url(id: &str) -> String {
    format!("/admin/mail/templates/{id}")
}

fn tpl_field(id: &str, name: &str, saved: String) -> FieldView {
    match name {
        "name" => FieldView::new(tpl_url(id), name, "tp-nombre", Control::Text, saved),
        "subject" => FieldView::new(tpl_url(id), name, "tp-asunto", Control::Text, saved)
            .hint("Asunto sugerido; cada envío tiene el suyo."),
        // The hidden autosave field under the rich-text editor (UI-30 pattern); a migrated design shows the
        // editor fields instead of the source tags.
        _ => FieldView::new(tpl_url(id), name, "tp-html", Control::Textarea(4), super::legacy_to_fields(&saved))
            .class(" rte-source"),
    }
}

fn profile_url(email: &str) -> String {
    format!("/admin/mail/profiles/{}", crate::web::urlencode(email))
}

fn profile_field(email: &str, name: &str, saved: String) -> FieldView {
    let id = format!("pr-{}-{name}", email.replace(|c: char| !c.is_ascii_alphanumeric(), "-"));
    let label = if name == "name" { "Nombre del remitente" } else { "Cargo del remitente" };
    FieldView::new(profile_url(email), name, &id, Control::Text, saved).aria(label)
}

/// The sample student of the previews: the first by name (the same record the template builder offers first).
fn sample_student(conn: &Connection) -> rusqlite::Result<Option<(String, String)>> {
    conn.query_row("SELECT uuid, nombre FROM students ORDER BY nombre COLLATE NOCASE LIMIT 1", [], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })
    .optional()
}

const SAMPLE_MESSAGE: &str = "<p>Este es el lugar del mensaje de cada envío. Aquí va lo que escribe el personal de la Escuela: fechas, salón, qué traer.</p>";

/// The template merged with the sample student and the default sender (srcdoc of the preview frame).
fn sample(conn: &Connection, html: &str) -> rusqlite::Result<String> {
    let (user, title): (String, String) = conn
        .query_row(
            "SELECT COALESCE(name, ''), COALESCE(title, '') FROM mail_profiles ORDER BY is_default DESC, email LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or_default();
    let (values, name) = match sample_student(conn)? {
        Some((u, n)) => (mail_values(conn, &u)?, n),
        None => (Default::default(), "Estudiante de ejemplo".to_owned()),
    };
    Ok(frame_doc(&merge_mail(&render_template(html, SAMPLE_MESSAGE, &name, &user, &title), &values)))
}

fn default_template_uuid(conn: &Connection) -> rusqlite::Result<String> {
    Ok(crate::db::setting(conn, "mail.default_template_uuid")?.unwrap_or_default())
}

fn template_rows(conn: &Connection) -> rusqlite::Result<Vec<TplRow>> {
    let def = default_template_uuid(conn)?;
    conn.prepare(
        "SELECT uuid, COALESCE(name, subject) FROM mail_templates ORDER BY COALESCE(name, subject) COLLATE NOCASE",
    )?
    .query_map([], |r| {
        let uuid: String = r.get(0)?;
        Ok(TplRow { is_default: uuid == def, uuid, name: r.get(1)? })
    })?
    .collect()
}

fn template_record(conn: &Connection, id: &str) -> Result<TplRecord, AppError> {
    let (name, subject, html): (String, String, String) = conn
        .query_row(
            "SELECT COALESCE(name, subject), subject, html_template FROM mail_templates WHERE uuid = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or(AppError::NotFound)?;
    let used = crate::convention::count(conn, "SELECT COUNT(*) FROM mail_batches WHERE template_uuid = ?1", id)?;
    Ok(TplRecord {
        uuid: id.to_owned(),
        is_default: default_template_uuid(conn)? == id,
        name_f: tpl_field(id, "name", name.clone()),
        subject_f: tpl_field(id, "subject", subject),
        sample: sample_frame(&sample(conn, &html)?),
        html_f: tpl_field(id, "html_template", html),
        name,
        used,
    })
}

fn profile_rows(conn: &Connection) -> rusqlite::Result<Vec<ProfileRow>> {
    conn.prepare(
        "SELECT p.email, COALESCE(p.name, ''), COALESCE(p.title, ''), p.is_default,
                (SELECT COUNT(*) FROM mail_batches b WHERE b.from_email = p.email)
           FROM mail_profiles p ORDER BY p.is_default DESC, p.email",
    )?
    .query_map([], |r| {
        let email: String = r.get(0)?;
        Ok(ProfileRow {
            name_f: profile_field(&email, "name", r.get(1)?),
            title_f: profile_field(&email, "title", r.get(2)?),
            is_default: r.get::<_, i64>(3)? == 1,
            used: r.get(4)?,
            email,
        })
    })?
    .collect()
}

fn admin_page(
    state: &AppState,
    conn: &Connection,
    user: &CurrentUser,
    selected: Option<&str>,
) -> Result<AdminPage, AppError> {
    let templates = template_rows(conn)?;
    let pick = selected
        .map(str::to_owned)
        .or_else(|| templates.iter().find(|t| t.is_default).or(templates.first()).map(|t| t.uuid.clone()));
    let record = match pick {
        Some(id) => Some(template_record(conn, &id)?),
        None => None,
    };
    let mut shell = Shell::new(user, "admin", "admin-correo");
    shell.autosave = true;
    Ok(AdminPage {
        shell,
        mock: state.mail.is_mock(),
        templates,
        record,
        profiles: profile_rows(conn)?,
        new_profile: NewProfile::default(),
        new_template_error: None,
        menu: letter_menu(),
        open: None,
        notice: None,
        refusal: None,
        sample_name: sample_student(conn)?.map(|s| s.1).unwrap_or_default(),
    })
}

#[derive(Deserialize, Default)]
struct AdminQuery {
    hecho: Option<String>,
}

fn notice_of(q: &AdminQuery) -> Option<String> {
    match q.hecho.as_deref() {
        Some("plantilla") => Some("Plantilla creada. Escriba su diseño; se guarda al salir de cada campo.".into()),
        Some("predeterminada") => Some("Los envíos nuevos usarán esta plantilla.".into()),
        Some("remitente") => Some("Remitente añadido.".into()),
        Some("remitente-quitado") => Some("Remitente quitado.".into()),
        Some("predeterminado") => Some("Los envíos nuevos saldrán de este remitente.".into()),
        _ => None,
    }
}

async fn templates_index(
    State(state): State<AppState>,
    admin: RequireAdmin,
    headers: HeaderMap,
    Query(q): Query<AdminQuery>,
) -> Result<Response, AppError> {
    let mut page = admin_page(&state, &state.db(), &admin.0, None)?;
    page.notice = notice_of(&q);
    Ok(render_page(&headers, &page)?.into_response())
}

async fn profiles_index(
    State(state): State<AppState>,
    admin: RequireAdmin,
    headers: HeaderMap,
    Query(q): Query<AdminQuery>,
) -> Result<Response, AppError> {
    templates_index(State(state), admin, headers, Query(q)).await
}

async fn template_show(
    State(state): State<AppState>,
    admin: RequireAdmin,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<AdminQuery>,
) -> Result<Response, AppError> {
    let mut page = admin_page(&state, &state.db(), &admin.0, Some(&id))?;
    page.notice = notice_of(&q);
    Ok(render_page(&headers, &page)?.into_response())
}

#[derive(Deserialize)]
struct NewTemplate {
    #[serde(default)]
    name: String,
}

async fn template_create(
    State(state): State<AppState>,
    admin: RequireAdmin,
    headers: HeaderMap,
    Form(f): Form<NewTemplate>,
) -> Result<Response, AppError> {
    let who = Who::of(&admin.0);
    let res = {
        let mut conn = state.db();
        let tx = super::begin(&mut conn)?;
        let r = super::create_template(&tx, &who, &f.name);
        if r.is_ok() {
            tx.commit()?;
        }
        r
    };
    match res {
        Ok(id) => Ok(go(&headers, &format!("{}?hecho=plantilla", tpl_url(&id)))),
        Err(DomainError::Validation(_, m)) => {
            let mut page = admin_page(&state, &state.db(), &admin.0, None)?;
            page.new_template_error = Some(m);
            page.open = Some("dlg-nueva-plantilla");
            Ok(render_page_status(StatusCode::UNPROCESSABLE_ENTITY, &headers, &page))
        }
        Err(e) => Ok(e.into_response()),
    }
}

async fn template_patch(
    State(state): State<AppState>,
    admin: RequireAdmin,
    r: Option<Extension<RequestId>>,
    Path(id): Path<String>,
    field: OneField,
) -> Result<Response, AppError> {
    let who = Who::of(&admin.0);
    let mut conn = state.db();
    let Some(outcome) =
        super::patch_config(&mut conn, &who, rid(&r), &super::TEMPLATE, &id, &field.name, &field.value)?
    else {
        return Ok(autosave::contract_error("Este campo no se puede cambiar aquí."));
    };
    let def = super::TEMPLATE.get(&field.name).ok_or(AppError::NotFound)?;
    let saved: String =
        conn.query_row(&format!("SELECT {} FROM mail_templates WHERE uuid = ?1", def.column), [&id], |r| r.get(0))?;
    let view = tpl_field(&id, def.name, saved.clone());
    Ok(match outcome {
        Outcome::Saved { changed, .. } => {
            let extra = match (changed, def.name) {
                (true, "html_template") => autosave::oob("doc-preview", &sample_frame(&sample(&conn, &saved)?)),
                (true, "name") => {
                    autosave::oob(&format!("tpl-name-{id}"), &escape(&saved))
                        + &autosave::oob("tpl-title", &escape(&saved))
                }
                _ => String::new(),
            };
            autosave::respond(&view, &extra)
        }
        Outcome::Invalid(m) => autosave::respond(&view.refused(&field.value, m), ""),
    })
}

async fn template_default(
    State(state): State<AppState>,
    admin: RequireAdmin,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let who = Who::of(&admin.0);
    let res = {
        let mut conn = state.db();
        let tx = super::begin(&mut conn)?;
        let r = super::set_default_template(&tx, &who, &id);
        if r.is_ok() {
            tx.commit()?;
        }
        r
    };
    match res {
        Ok(()) => Ok(go(&headers, &format!("{}?hecho=predeterminada", tpl_url(&id)))),
        Err(e) => Ok(e.into_response()),
    }
}

#[derive(Template)]
#[template(path = "mail/template_preview.html", blocks = ["content"])]
pub struct TemplatePreview {
    pub shell: Shell,
    pub uuid: String,
    pub name: String,
    pub subject: String,
    pub from: String,
    pub sample_name: String,
    pub srcdoc: String,
}

impl Page for TemplatePreview {
    fn render_fragment(&self) -> askama::Result<String> {
        self.as_content().render()
    }
}

async fn template_preview(
    State(state): State<AppState>,
    admin: RequireAdmin,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let conn = state.db();
    let (name, subject, html): (String, String, String) = conn
        .query_row(
            "SELECT COALESCE(name, subject), subject, html_template FROM mail_templates WHERE uuid = ?1",
            [&id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or(AppError::NotFound)?;
    let from: String = conn
        .query_row(
            "SELECT CASE WHEN COALESCE(name, '') = '' THEN email ELSE name || ' <' || email || '>' END
               FROM mail_profiles ORDER BY is_default DESC, email LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_default();
    let page = TemplatePreview {
        shell: Shell::new(&admin.0, "admin", "admin-correo"),
        srcdoc: sample(&conn, &html)?,
        sample_name: sample_student(&conn)?.map(|s| s.1).unwrap_or_default(),
        uuid: id,
        name,
        subject,
        from,
    };
    Ok(render_page(&headers, &page)?.into_response())
}

/// The preview frame of UI-31 (natural height: app.js fits `data-fit` frames to their letter).
pub fn sample_frame(srcdoc: &str) -> String {
    format!(
        "<iframe class=\"preview-frame ma-fit\" data-fit title=\"Vista previa de la plantilla\" sandbox=\"allow-same-origin\" srcdoc=\"{}\"></iframe>",
        escape(srcdoc)
    )
}

#[derive(Deserialize)]
struct SampleForm {
    #[serde(default)]
    body_html: String,
}

/// `POST /admin/mail/templates/{id}/sample`: the live preview while the letter is typed (nothing is saved).
async fn template_sample(
    State(state): State<AppState>,
    _admin: RequireAdmin,
    Path(_id): Path<String>,
    Form(f): Form<SampleForm>,
) -> Result<Response, AppError> {
    let conn = state.db();
    let letter = crate::admin::templates::sanitize(&super::legacy_to_fields(&f.body_html));
    Ok(axum::response::Html(sample_frame(&sample(&conn, &letter)?)).into_response())
}

#[derive(Deserialize)]
struct NewProfileForm {
    #[serde(default)]
    email: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    title: String,
}

async fn profile_create(
    State(state): State<AppState>,
    admin: RequireAdmin,
    headers: HeaderMap,
    Form(f): Form<NewProfileForm>,
) -> Result<Response, AppError> {
    let who = Who::of(&admin.0);
    let res = {
        let mut conn = state.db();
        let tx = super::begin(&mut conn)?;
        let r = super::create_profile(&tx, &who, &f.email, &f.name, &f.title);
        if r.is_ok() {
            tx.commit()?;
        }
        r
    };
    match res {
        Ok(()) => Ok(go(&headers, "/admin/mail/profiles?hecho=remitente#remitentes")),
        Err(DomainError::Validation(_, m)) => {
            let mut page = admin_page(&state, &state.db(), &admin.0, None)?;
            page.new_profile = NewProfile { email: f.email, name: f.name, title: f.title, error: Some(m) };
            Ok(render_page_status(StatusCode::UNPROCESSABLE_ENTITY, &headers, &page))
        }
        Err(e) => Ok(e.into_response()),
    }
}

async fn profile_patch(
    State(state): State<AppState>,
    admin: RequireAdmin,
    headers: HeaderMap,
    r: Option<Extension<RequestId>>,
    Path(email): Path<String>,
    field: OneField,
) -> Result<Response, AppError> {
    let who = Who::of(&admin.0);
    let mut conn = state.db();
    let Some(outcome) =
        super::patch_config(&mut conn, &who, rid(&r), &super::PROFILE, &email, &field.name, &field.value)?
    else {
        return Ok(autosave::contract_error("Este campo no se puede cambiar aquí."));
    };
    if field.name == "is_default" {
        // The default is a button (a plain form); the page comes back with the new order.
        return Ok(match outcome {
            Outcome::Saved { .. } => go(&headers, "/admin/mail/profiles?hecho=predeterminado#remitentes"),
            Outcome::Invalid(m) => {
                drop(conn);
                let mut page = admin_page(&state, &state.db(), &admin.0, None)?;
                page.refusal = Some(m);
                render_page_status(StatusCode::UNPROCESSABLE_ENTITY, &headers, &page)
            }
        });
    }
    let def = super::PROFILE.get(&field.name).ok_or(AppError::NotFound)?;
    let saved: Option<String> =
        conn.query_row(&format!("SELECT {} FROM mail_profiles WHERE email = ?1", def.column), [&email], |r| r.get(0))?;
    let view = profile_field(&email, def.name, saved.unwrap_or_default());
    Ok(match outcome {
        Outcome::Saved { .. } => autosave::respond(&view, ""),
        Outcome::Invalid(m) => autosave::respond(&view.refused(&field.value, m), ""),
    })
}

async fn profile_delete(
    State(state): State<AppState>,
    admin: RequireAdmin,
    headers: HeaderMap,
    Path(email): Path<String>,
) -> Result<Response, AppError> {
    let who = Who::of(&admin.0);
    let res = {
        let mut conn = state.db();
        let tx = super::begin(&mut conn)?;
        let r = super::delete_profile(&tx, &who, &email);
        if r.is_ok() {
            tx.commit()?;
        }
        r
    };
    match res {
        Ok(()) => Ok(go(&headers, "/admin/mail/profiles?hecho=remitente-quitado#remitentes")),
        Err(DomainError::Validation(_, m)) => {
            let mut page = admin_page(&state, &state.db(), &admin.0, None)?;
            page.refusal = Some(m);
            Ok(render_page_status(StatusCode::CONFLICT, &headers, &page))
        }
        Err(e) => Ok(e.into_response()),
    }
}
