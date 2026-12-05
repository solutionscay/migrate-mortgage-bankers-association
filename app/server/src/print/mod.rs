//! I5 print pages: OP-RPT-01 (25 convention pages, UI-34), OP-RPT-02 (47 school pages, UI-35) and OP-CRT-03 (the
//! graduation certificate). Policy AP-10: both roles; the session check is the router's (AP-01).
//!
//! One shared print frame (`templates/print/frame.html`) serves all 72 pages. A page is a [`DocDef`] in
//! [`convention::DOCS`] or [`school::DOCS`]: a slug of `05_api_design_appendix.md` §1, a title, a scope kind and a
//! build function that runs the data query and returns a [`Body`]. Five body shapes cover every layout:
//!
//! * [`Body::Sheets`]: report sheets (org header, key-value block, one or more tables with totals);
//! * [`Body::Billing`]: the Lista de Facturación blocks of the M1 design page (and the invoices);
//! * [`Body::Letters`]: merged `document_templates` texts, one page each (letters, policies, certificates);
//! * [`Body::Labels`]: a label stock in mm, one sheet per page (labels, badges, tickets; `?qty=` prints 1..qty);
//! * [`Body::Empty`]: "No hay registros para imprimir" (BR-RPT-01, changed).
//!
//! Scope comes from the query string (D-33) and is always checked against the server's data: a registration of
//! another event, or a student certification that is not graduated, gives the empty page, never another record.

pub mod convention;
pub mod school;
pub mod text;
pub mod texts;

use crate::auth::{CurrentUser, RequireStaff, Shell};
use crate::error::AppError;
use crate::web::{form_pairs, urlencode};
use crate::AppState;
use askama::Template;
use axum::extract::{Path, RawQuery, State};
use axum::response::Html;
use axum::routing::get;
use axum::Router;
use rusqlite::types::Value;
use rusqlite::Connection;
use std::collections::HashMap;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/print/convention/{doc}", get(print_convention))
        .route("/print/school/{doc}", get(print_school))
}

// ---------------------------------------------------------------------------------------------------------------
// Query parameters
// ---------------------------------------------------------------------------------------------------------------

/// The query string as pairs. Repeated keys are kept (`cert=COH&cert=CSH`).
#[derive(Clone, Debug, Default)]
pub struct Params(pub Vec<(String, String)>);

impl Params {
    pub fn parse(q: Option<&str>) -> Self {
        Params(q.map(|q| form_pairs(q.as_bytes())).unwrap_or_default())
    }
    /// The first non-empty value of `key`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(k, v)| k == key && !v.trim().is_empty()).map(|(_, v)| v.trim())
    }
    /// Every non-empty value of `key`; a comma list counts as several values.
    pub fn all(&self, key: &str) -> Vec<String> {
        self.0
            .iter()
            .filter(|(k, _)| k == key)
            .flat_map(|(_, v)| v.split(',').map(|s| s.trim().to_owned()).collect::<Vec<_>>())
            .filter(|s| !s.is_empty())
            .collect()
    }
    pub fn int(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(|v| v.parse().ok())
    }
    /// A flag: "1", "on", "true" are on; "0", "off", "false" are off; absent is `default`.
    pub fn flag(&self, key: &str, default: bool) -> bool {
        match self.0.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str()) {
            Some("1" | "on" | "true") => true,
            Some("0" | "off" | "false") => false,
            _ => default,
        }
    }
    /// The query string with `key` set to `value` (or removed when `value` is None).
    pub fn with(&self, key: &str, value: Option<&str>) -> String {
        let mut pairs: Vec<(String, String)> = self.0.iter().filter(|(k, _)| k != key).cloned().collect();
        if let Some(v) = value {
            pairs.push((key.to_owned(), v.to_owned()));
        }
        query(&pairs)
    }
}

/// `?a=1&b=2` (or "" for none).
pub fn query(pairs: &[(String, String)]) -> String {
    if pairs.is_empty() {
        return String::new();
    }
    let s: Vec<String> = pairs.iter().map(|(k, v)| format!("{}={}", urlencode(k), urlencode(v))).collect();
    format!("?{}", s.join("&"))
}

/// BR-RPT-10: the label quantity, 1 to 1000; `default` when absent or not a number.
pub fn qty(p: &Params, default: i64) -> i64 {
    p.int("qty").unwrap_or(default).clamp(1, 1000)
}

// ---------------------------------------------------------------------------------------------------------------
// Page model
// ---------------------------------------------------------------------------------------------------------------

/// What a page's scope picker lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    /// `?event=` (convention pages).
    Event,
    /// `?calendar=` of course, seminar or short-course dates.
    Calendar(crate::school::Kind),
    /// `?student=`.
    Student,
    /// No scope picker (affiliate lists, certification and year criteria).
    None,
}

/// One print page of the registry.
pub struct DocDef {
    pub slug: &'static str,
    pub title: &'static str,
    /// The group of the "Impreso" picker: pages with the same scope and group sit together.
    pub group: &'static str,
    pub scope: ScopeKind,
    /// Screen-only options of the toolbar.
    pub opts: Opts,
    pub build: fn(&mut Ctx) -> Result<Body, AppError>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Opts {
    /// `?qty=` with this default (labels and tickets, BR-RPT-10).
    pub qty: Option<i64>,
    /// `?hotel_only=` with this default (BR-RPT-04, OD-07-01).
    pub hotel: Option<bool>,
}

pub const NO_OPTS: Opts = Opts { qty: None, hotel: None };

/// What a build function gets and fills.
pub struct Ctx<'a> {
    pub conn: &'a Connection,
    pub p: &'a Params,
    /// The scope label under the title ("Convención Demo 2027", "Suscripción de Préstamos FHA · 9/14/2026").
    pub scope_label: String,
    /// The scope id that the frame's picker shows as selected.
    pub scope_id: String,
    /// Where "Volver" goes, and its label.
    pub back: (String, String),
    /// The text under "No hay registros para imprimir".
    pub empty_text: String,
}

impl Ctx<'_> {
    pub fn empty(&mut self, text: impl Into<String>) -> Body {
        self.empty_text = text.into();
        Body::Empty
    }
}

pub enum Body {
    Empty,
    Sheets(Vec<Sheet>),
    Billing(Billing),
    Letters(Letters),
    Labels(Labels),
}

/// A report sheet: one printed document part with the org header. `break_before` starts a new page.
#[derive(Default)]
pub struct Sheet {
    pub heading: String,
    pub sub: String,
    pub kv: Vec<(String, String)>,
    pub sections: Vec<Section>,
    pub note: String,
    pub break_before: bool,
}

#[derive(Default)]
pub struct Section {
    pub title: String,
    pub cols: Vec<Col>,
    pub rows: Vec<Vec<String>>,
    pub total: Option<Vec<String>>,
}

pub struct Col {
    pub label: std::borrow::Cow<'static, str>,
    /// "", "num", "money", "sign" (a blank line to sign or tick), "wrap".
    pub class: &'static str,
    /// CSS width, "" for auto.
    pub width: &'static str,
}

pub const fn col(label: &'static str, class: &'static str, width: &'static str) -> Col {
    Col { label: std::borrow::Cow::Borrowed(label), class, width }
}

/// A column with a computed label (class dates of an attendance sheet).
pub fn col_owned(label: String, class: &'static str, width: &'static str) -> Col {
    Col { label: std::borrow::Cow::Owned(label), class, width }
}

impl Section {
    pub fn new(title: impl Into<String>, cols: Vec<Col>) -> Self {
        Section { title: title.into(), cols, rows: Vec::new(), total: None }
    }
    pub fn class(&self, i: &usize) -> &'static str {
        self.cols.get(*i).map_or("", |c| c.class)
    }
    /// Drops a column whose value is the same on every row (a column that repeats one value says nothing per row).
    /// Returns (label, value) of each dropped column, for the sheet's key-value block.
    pub fn drop_uniform(&mut self, labels: &[&str]) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for l in labels {
            let Some(i) = self.cols.iter().position(|c| c.label == *l) else { continue };
            let first = self.rows.first().map(|r| r[i].clone());
            if self.rows.len() < 2 || self.rows.iter().any(|r| Some(&r[i]) != first.as_ref()) {
                continue;
            }
            self.cols.remove(i);
            for r in &mut self.rows {
                r.remove(i);
            }
            if let Some(t) = &mut self.total {
                t.remove(i);
            }
            out.push(((*l).to_owned(), first.unwrap_or_default()));
        }
        out
    }
}

/// UI-34 Lista de Facturación and the invoices: one block per registration.
pub struct Billing {
    /// "Lista de Facturación", "Factura", "Registro de convencionista".
    pub doc: String,
    pub event: String,
    pub regs: Vec<BillReg>,
    /// Grand totals block (the list); invoices have none.
    pub grand: Option<(usize, i64, i64, i64)>,
    /// One registration per page (invoices).
    pub per_page: bool,
}

pub struct BillReg {
    pub number: i64,
    pub name: String,
    pub company: String,
    pub status: String,
    pub plan: String,
    pub invoice: String,
    pub payer: String,
    pub bill_to: Vec<String>,
    pub guests: String,
    pub lines: Vec<BillLine>,
    pub total: i64,
    pub paid: i64,
    pub balance: i64,
    pub payments: Vec<(String, String, i64)>,
}

pub struct BillLine {
    pub kind: String,
    pub name: String,
    pub d1: String,
    pub t1: String,
    pub d2: String,
    pub t2: String,
    pub cost: i64,
    pub qty: i64,
    pub total: i64,
    /// Included in the plan price (BR-REG-05): the total column reads "en plan".
    pub in_plan: bool,
}

/// Letters, policies and certificates: merged texts, one page each.
pub struct Letters {
    /// "letter", "policy" or "cert" (CSS class of the page).
    pub style: &'static str,
    pub org: String,
    pub initials: String,
    pub logo_url: Option<String>,
    pub pages: Vec<LetterPage>,
}

pub struct LetterPage {
    /// The merged, sanitized text.
    pub html: String,
    /// The module signer under the text when the text does not name it.
    pub signer: Option<(String, String)>,
    /// A signature line for the person (acknowledgments): (name, date label).
    pub sign_for: Option<String>,
    /// A small line above the text ("Copia de …") or a place and date line under a certificate.
    pub top: String,
    pub bottom: String,
}

/// A label stock (sizes in mm) and its cells, chunked into sheets.
pub struct Labels {
    pub stock: Stock,
    pub sheets: Vec<Vec<Label>>,
    pub count: usize,
}

#[derive(Clone, Copy)]
pub struct Stock {
    pub name: &'static str,
    pub w: f64,
    pub h: f64,
    pub cols: usize,
    pub rows: usize,
    /// Sheet margins and gaps in mm (Letter is 215.9 × 279.4).
    pub top: f64,
    pub left: f64,
    pub gap_x: f64,
    pub gap_y: f64,
    /// "addr", "badge", "box", "ticket", "bottle", "table" (CSS class of a cell).
    pub kind: &'static str,
}

impl Stock {
    pub fn per_sheet(&self) -> usize {
        self.cols * self.rows
    }
    /// The grid style of a sheet.
    pub fn style(&self) -> String {
        format!(
            "padding:{}mm 0 0 {}mm;grid-template-columns:repeat({}, {}mm);grid-auto-rows:{}mm;column-gap:{}mm;row-gap:{}mm",
            self.top, self.left, self.cols, self.w, self.h, self.gap_x, self.gap_y
        )
    }
    pub fn size_label(&self) -> String {
        format!("{} · {} × {} mm · {} por hoja", self.name, text::num(self.w), text::num(self.h), self.per_sheet())
    }
}

/// 2-5/8" × 1" address labels, 30 per sheet.
pub const ADDRESS: Stock = Stock {
    name: "Etiqueta de dirección",
    w: 66.7,
    h: 25.4,
    cols: 3,
    rows: 10,
    top: 12.7,
    left: 4.8,
    gap_x: 3.2,
    gap_y: 0.0,
    kind: "addr",
};
/// 4" × 3" name badges, 6 per sheet.
pub const BADGE: Stock = Stock {
    name: "Badge",
    w: 101.6,
    h: 76.2,
    cols: 2,
    rows: 3,
    top: 25.4,
    left: 4.8,
    gap_x: 3.2,
    gap_y: 0.0,
    kind: "badge",
};
/// 4" × 2" shipping labels, 10 per sheet (packages, boxes, tables).
pub const BOX: Stock = Stock {
    name: "Etiqueta grande",
    w: 101.6,
    h: 50.8,
    cols: 2,
    rows: 5,
    top: 12.7,
    left: 4.0,
    gap_x: 4.8,
    gap_y: 0.0,
    kind: "box",
};
/// 4" × 1-1/3" labels, 14 per sheet (water bottles).
pub const BOTTLE: Stock = Stock {
    name: "Etiqueta de botella",
    w: 101.6,
    h: 33.9,
    cols: 2,
    rows: 7,
    top: 21.2,
    left: 4.0,
    gap_x: 4.8,
    gap_y: 0.0,
    kind: "bottle",
};
/// 3-1/2" × 2" tickets, 10 per sheet.
pub const TICKET: Stock = Stock {
    name: "Boleto",
    w: 88.9,
    h: 50.8,
    cols: 2,
    rows: 5,
    top: 12.7,
    left: 19.0,
    gap_x: 0.0,
    gap_y: 0.0,
    kind: "ticket",
};

pub struct Label {
    /// Small line on top (event, org).
    pub top: String,
    /// The big line (name, "Mesa 12", "No. 0007").
    pub big: String,
    pub lines: Vec<String>,
    /// Small line at the bottom ("Boleto 1 de 2", "Caja 3 de 12").
    pub foot: String,
}

impl Labels {
    pub fn new(stock: Stock, cells: Vec<Label>) -> Self {
        let count = cells.len();
        let mut sheets = Vec::new();
        let mut it = cells.into_iter().peekable();
        while it.peek().is_some() {
            sheets.push(it.by_ref().take(stock.per_sheet()).collect());
        }
        Labels { stock, sheets, count }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Letters: merge a document text with record values (D-18)
// ---------------------------------------------------------------------------------------------------------------

/// Organization values for a module: name, signer, title, logo (`app_settings`).
pub struct Org {
    pub name: String,
    pub signer: String,
    pub signer_title: String,
    pub logo_url: Option<String>,
    pub city: String,
}

pub fn org(conn: &Connection, module: &str) -> rusqlite::Result<Org> {
    let get = |k: &str| crate::db::setting(conn, k).map(|v| v.unwrap_or_default());
    let who = if module == "convention" { "convention" } else { "school" };
    Ok(Org {
        name: get("org.name")?,
        signer: get(&format!("{who}.signer_name"))?,
        signer_title: get(&format!("{who}.signer_title"))?,
        logo_url: crate::db::setting(conn, "logo_file_uuid")?.filter(|s| !s.is_empty()).map(|u| format!("/files/{u}")),
        city: get("org.city")?,
    })
}

pub fn initials(name: &str) -> String {
    name.split_whitespace().filter_map(|w| w.chars().next()).filter(|c| c.is_uppercase()).take(4).collect()
}

/// Values of the organization tokens.
pub fn org_values(o: &Org) -> HashMap<String, Value> {
    let t = |s: &str| if s.is_empty() { Value::Null } else { Value::Text(s.to_owned()) };
    HashMap::from([
        ("organizacion".to_owned(), t(&o.name)),
        ("firmante".to_owned(), t(&o.signer)),
        ("titulo_firmante".to_owned(), t(&o.signer_title)),
        ("fecha_hoy".to_owned(), Value::Text(crate::clock::now_text())),
    ])
}

/// Merges a sanitized body with `values` (plus the org values). English dates when `english`.
pub fn merge(module: &str, body: &str, values: &HashMap<String, Value>, o: &Org, english: bool) -> String {
    use crate::admin::templates::{fields, merge as tmerge, sanitize, Fmt, MergeField};
    let mut all = org_values(o);
    all.extend(values.iter().map(|(k, v)| (k.clone(), v.clone())));
    let clean = sanitize(body);
    let base = fields(module);
    if !english {
        return tmerge(&clean, &base, &all);
    }
    // English: dates become text before the merge.
    let owned: Vec<MergeField> = base
        .iter()
        .map(|f| MergeField {
            token: f.token,
            label: f.label,
            group: f.group,
            fmt: if f.fmt == Fmt::Date { Fmt::Text } else { f.fmt },
        })
        .collect();
    for f in base.iter().filter(|f| f.fmt == Fmt::Date) {
        if let Some(Value::Text(s)) = all.get(f.token).cloned() {
            all.insert(f.token.to_owned(), Value::Text(text::date_en(&s)));
        }
    }
    let refs: Vec<&MergeField> = owned.iter().collect();
    tmerge(&clean, &refs, &all)
}

/// One merged page of a document text; the signer goes under it when the text does not use `{{firmante}}`.
pub fn letter_page(
    module: &str,
    body: &str,
    values: &HashMap<String, Value>,
    o: &Org,
    english: bool,
    with_signer: bool,
) -> LetterPage {
    let uses_signer = crate::admin::templates::tokens(body).iter().any(|t| t == "firmante");
    LetterPage {
        html: merge(module, body, values, o, english),
        signer: (with_signer && !uses_signer && !o.signer.is_empty())
            .then(|| (o.signer.clone(), o.signer_title.clone())),
        sign_for: None,
        top: String::new(),
        bottom: String::new(),
    }
}

pub fn letters(style: &'static str, o: &Org, pages: Vec<LetterPage>) -> Body {
    if pages.is_empty() {
        return Body::Empty;
    }
    Body::Letters(Letters {
        style,
        org: o.name.clone(),
        initials: initials(&o.name),
        logo_url: o.logo_url.clone(),
        pages,
    })
}

/// A text value for a merge map.
pub fn tv(s: impl Into<String>) -> Value {
    let s = s.into();
    if s.trim().is_empty() {
        Value::Null
    } else {
        Value::Text(s)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The frame (UI-34 and UI-35 share it)
// ---------------------------------------------------------------------------------------------------------------

#[derive(Template)]
#[template(path = "print/frame.html")]
pub struct Frame {
    pub shell: Shell,
    pub module_label: &'static str,
    pub module_href: &'static str,
    pub org: String,
    pub title: String,
    pub scope_label: String,
    pub back: (String, String),
    /// "Impreso" picker: (url, label, selected).
    pub docs: Vec<(String, String, bool)>,
    /// Scope picker: (url, label, selected); empty = none.
    pub scopes: Vec<(String, String, bool)>,
    pub scope_aria: &'static str,
    /// `?qty=` form: (current value, hidden pairs).
    pub qty: Option<(i64, Vec<(String, String)>)>,
    /// Hotel-only toggle: (on, url to flip).
    pub hotel: Option<(bool, String)>,
    pub body: Body,
    pub empty_text: String,
    /// "Impreso el 5 de diciembre de 2026 · 4:42 p. m. · Marisol Vega Ortiz".
    pub printed: String,
    /// "Carta 8.5 × 11" or the label stock.
    pub paper: String,
    pub count: String,
}

impl Frame {
    pub fn is_empty(&self) -> bool {
        matches!(self.body, Body::Empty)
    }
    pub fn usd(&self, c: &i64) -> String {
        text::usd(*c)
    }
}

fn printed_line(user: &CurrentUser) -> String {
    let now = crate::clock::now();
    format!(
        "Impreso el {} · {} · {}",
        text::date_es(&crate::clock::fmt(now)),
        crate::clock::spanish_time(now),
        user.display_name
    )
}

/// The count under the toolbar ("12 registros", "3 hojas · 75 etiquetas").
fn count_line(body: &Body) -> String {
    let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    match body {
        Body::Empty => String::new(),
        Body::Sheets(s) => {
            let rows: usize = s.iter().flat_map(|x| x.sections.iter()).map(|x| x.rows.len()).sum();
            if s.len() > 1 {
                format!("{} · {}", plural(s.len(), "hoja", "hojas"), plural(rows, "fila", "filas"))
            } else {
                plural(rows, "fila", "filas")
            }
        }
        Body::Billing(b) => plural(b.regs.len(), "registro", "registros"),
        Body::Letters(l) => plural(l.pages.len(), "página", "páginas"),
        Body::Labels(l) => {
            format!("{} · {}", plural(l.count, "etiqueta", "etiquetas"), plural(l.sheets.len(), "hoja", "hojas"))
        }
    }
}

fn render(
    state: &AppState,
    user: &CurrentUser,
    module: &'static str,
    docs: &'static [DocDef],
    slug: &str,
    raw: Option<String>,
) -> Result<Html<String>, AppError> {
    let def = docs.iter().find(|d| d.slug == slug).ok_or(AppError::NotFound)?;
    let p = Params::parse(raw.as_deref());
    let conn = state.db();
    let mut ctx = Ctx {
        conn: &conn,
        p: &p,
        scope_label: String::new(),
        scope_id: String::new(),
        back: (String::new(), String::new()),
        empty_text: String::new(),
    };
    let mut body = (def.build)(&mut ctx)?;
    if let Body::Sheets(sheets) = &mut body {
        for sh in sheets {
            sh.kv.retain(|(_, v)| !v.trim().is_empty());
        }
    }
    let convention = module == "convention";
    let base = format!("/print/{module}");

    // "Impreso" picker: the pages of the same scope and group, with the same query.
    let keep: Vec<(String, String)> =
        p.0.iter().filter(|(k, _)| k != "qty" && k != "hotel_only" && k != "registration").cloned().collect();
    let docs_pick: Vec<(String, String, bool)> = docs
        .iter()
        .filter(|d| d.scope == def.scope && d.group == def.group)
        .map(|d| (format!("{base}/{}{}", d.slug, query(&keep)), d.title.to_owned(), d.slug == def.slug))
        .collect();

    let (scopes, scope_aria) = match def.scope {
        ScopeKind::Event => (scope_events(&conn, &base, def.slug, &ctx.scope_id)?, "Convención"),
        ScopeKind::Calendar(kind) => (scope_calendars(&conn, kind, &base, def.slug, &ctx.scope_id)?, "Fecha"),
        ScopeKind::Student => (Vec::new(), "Estudiante"),
        ScopeKind::None => (Vec::new(), ""),
    };
    let qty_opt = def.opts.qty.map(|d| {
        let hidden: Vec<(String, String)> = p.0.iter().filter(|(k, _)| k != "qty").cloned().collect();
        (qty(&p, d), hidden)
    });
    let hotel = def.opts.hotel.map(|d| {
        let on = p.flag("hotel_only", d);
        (on, format!("{base}/{}{}", def.slug, p.with("hotel_only", Some(if on { "0" } else { "1" }))))
    });
    let paper = match &body {
        Body::Labels(l) => l.stock.size_label(),
        _ => "Carta 8.5 × 11 in".to_owned(),
    };
    let mut back = ctx.back.clone();
    if back.0.is_empty() {
        back =
            if convention { ("/events".into(), "Convenciones".into()) } else { ("/reports".into(), "Reportes".into()) };
    }
    let frame = Frame {
        shell: Shell::new(user, if convention { "convencion" } else { "escuela" }, nav_for(&back.0)),
        module_label: if convention { "Convención" } else { "Escuela" },
        module_href: if convention { "/events" } else { "/students" },
        org: crate::db::setting(&conn, "org.name")?.unwrap_or_default(),
        title: def.title.to_owned(),
        scope_label: ctx.scope_label.clone(),
        back,
        docs: docs_pick,
        scopes,
        scope_aria,
        qty: qty_opt,
        hotel,
        count: count_line(&body),
        paper,
        empty_text: if ctx.empty_text.is_empty() {
            format!("No hay datos para «{}» con este filtro.", def.title)
        } else {
            ctx.empty_text.clone()
        },
        body,
        printed: printed_line(user),
    };
    drop(conn);
    Ok(Html(frame.render()?))
}

/// The nav tab of the screen the page was opened from ("Volver").
fn nav_for(back: &str) -> &'static str {
    match back.split(['/', '?']).nth(1).unwrap_or("") {
        "registrations" => "registros",
        "events" | "event-items" | "sponsors" => "convenciones",
        "students" => "estudiantes",
        "affiliates" => "afiliados",
        "enrollments" => "matriculas",
        _ => "reportes",
    }
}

/// Convention picker: every event, latest first.
fn scope_events(
    conn: &Connection,
    base: &str,
    slug: &str,
    current: &str,
) -> rusqlite::Result<Vec<(String, String, bool)>> {
    let mut stmt = conn.prepare("SELECT uuid, name FROM events ORDER BY date_start DESC, name")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    rows.map(|r| r.map(|(u, n)| (format!("{base}/{slug}?event={u}"), n, u == current))).collect()
}

/// Calendar picker of a kind: every date row, latest first, with the offering name.
fn scope_calendars(
    conn: &Connection,
    kind: crate::school::Kind,
    base: &str,
    slug: &str,
    current: &str,
) -> rusqlite::Result<Vec<(String, String, bool)>> {
    let rows = school::calendars(conn, kind)?;
    Ok(rows.into_iter().map(|c| (format!("{base}/{slug}?calendar={}", c.uuid), c.label(), c.uuid == current)).collect())
}

async fn print_convention(
    State(state): State<AppState>,
    staff: RequireStaff,
    Path(doc): Path<String>,
    RawQuery(q): RawQuery,
) -> Result<Html<String>, AppError> {
    render(&state, &staff.0, "convention", convention::DOCS, &doc, q)
}

async fn print_school(
    State(state): State<AppState>,
    staff: RequireStaff,
    Path(doc): Path<String>,
    RawQuery(q): RawQuery,
) -> Result<Html<String>, AppError> {
    render(&state, &staff.0, "school", school::DOCS, &doc, q)
}

/// Every print route of `05_api_design_appendix.md` §1, for the smoke test and the docs.
pub fn all_routes() -> Vec<String> {
    convention::DOCS
        .iter()
        .map(|d| format!("/print/convention/{}", d.slug))
        .chain(school::DOCS.iter().map(|d| format!("/print/school/{}", d.slug)))
        .collect()
}
