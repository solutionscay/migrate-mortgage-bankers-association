//! OP-RPT-02: the 47 school print pages (UI-35), and OP-CRT-03 (the graduation certificate, AP-10). Scopes:
//! `?calendar=` (a course, seminar or short-course date row; default: a confirmed row), `?student=`,
//! `?student_certification=`, `?affiliate=`, and the report criteria `?cert=`, `?left=`, `?from=`, `?year=` (D-33).

use super::text::{date_es, date_short, format_date_es_long, list_to_sentence_es, num, usd};
use super::{
    col, letter_page, letters, org, texts, tv, Body, Ctx, DocDef, Label, Labels, Opts, ScopeKind, Section, Sheet,
    ADDRESS, BADGE, NO_OPTS,
};
use crate::error::AppError;
use crate::school::Kind;
use rusqlite::types::Value;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;

type R = Result<Body, AppError>;

const fn d(
    slug: &'static str,
    title: &'static str,
    group: &'static str,
    scope: ScopeKind,
    build: fn(&mut Ctx) -> R,
) -> DocDef {
    DocDef { slug, title, group, scope, opts: NO_OPTS, build }
}
const CE: ScopeKind = ScopeKind::Calendar(Kind::Course);
const SE: ScopeKind = ScopeKind::Calendar(Kind::Seminar);
const CC: ScopeKind = ScopeKind::Calendar(Kind::ShortCourse);
const NONE: ScopeKind = ScopeKind::None;
const STU: ScopeKind = ScopeKind::Student;
const _: Opts = NO_OPTS;

/// The 47 pages of `05_api_design_appendix.md` §1, in its order.
pub static DOCS: &[DocDef] = &[
    d("lista-de-estudiantes-activos", "Lista de estudiantes activos", "Estudiantes", STU, active_students),
    d("certificado-graduacion", "Certificado de graduación", "Certificaciones", NONE, graduation_certificate),
    d("imprimir-lista-de-afiliados", "Lista de afiliados", "Afiliados", NONE, affiliate_list),
    d("directorio-de-afiliados", "Directorio de afiliados", "Afiliados", NONE, affiliate_directory),
    d("afiliados-por-membresia", "Afiliados por membresía", "Afiliados", NONE, affiliates_by_membership),
    d("lista-de-e-mail-de-afiliados", "Correos de afiliados", "Afiliados", NONE, affiliate_emails),
    d("labels-para-afiliados", "Etiquetas para afiliados", "Afiliados", NONE, affiliate_labels),
    d("labels-matricula-seminario", "Etiquetas de matrícula", "Impresos", SE, seminar_address_labels),
    d("labels-nombre-se", "Etiquetas de nombre", "Impresos", SE, seminar_name_labels),
    d("transcripcion-de-creditos", "Transcripción de créditos", "Estudiantes", STU, transcript),
    d("candidatos-para-certificacion", "Candidatos a certificación", "Certificaciones", NONE, certification_candidates),
    d("candidatos-para-graduacion", "Candidatos a graduación", "Certificaciones", NONE, graduation_candidates),
    d("estudiantes-graduados", "Estudiantes graduados", "Certificaciones", NONE, graduates),
    d(
        "graduados-por-ano-y-afiliado",
        "Graduados por año y afiliado",
        "Certificaciones",
        NONE,
        graduates_by_year_affiliate,
    ),
    d(
        "graduados-estudiantes-por-ano-y-afiliado",
        "Estudiantes y graduados por año y afiliado",
        "Años",
        NONE,
        students_and_graduates_by_year,
    ),
    d(
        "cursos-especializados-por-ano-y-afiliado",
        "Cursos especializados por año y afiliado",
        "Años",
        NONE,
        courses_by_year_affiliate,
    ),
    d("cursos-cortos-por-ano-y-afiliado", "Cursos cortos por año y afiliado", "Años", NONE, short_by_year_affiliate),
    d("reglamento-estudiantes", "Reglamento de estudiantes", "Impresos", CE, rules),
    d("politica-para-utilizacion-del-ss", "Política de privacidad del expediente", "Impresos", CE, ssn_policy),
    d("acuse-de-recibo", "Acuse de recibo", "Impresos", CE, ack_receipt),
    d("politica-asma", "Política sobre estudiantes con asma", "Impresos", CE, asthma_policy),
    d("acuse-de-recibo-seguridad-y-asma", "Acuse de recibo: seguridad y asma", "Impresos", CE, ack_safety_asthma),
    d("politica-prevencion-y-seguridad", "Política de prevención y seguridad", "Impresos", CE, safety_policy),
    d("hoja-de-asistencia-90", "Hoja de asistencia", "Impresos", CE, course_attendance),
    d("acuse-de-recibo-manual-y-reglamento", "Acuse de recibo: manual y reglamento", "Impresos", CE, ack_manual_rules),
    d("carta-indicando-notas", "Carta indicando notas", "Impresos", CE, grade_letters),
    d("carta-f", "Carta de curso no aprobado", "Impresos", CE, fail_letters),
    d("lista-para-puerta", "Lista para puerta", "Impresos", CE, door_list),
    d("lista-de-matriculas-ce-print", "Lista de matrícula", "Impresos", CE, course_roster),
    d("listado-de-matricula-por-compania-ce", "Listado por compañía", "Impresos", CE, course_by_company),
    d("lista-de-facturacion-ce", "Lista de facturación", "Impresos", CE, course_billing),
    d("labels-ce", "Etiquetas", "Impresos", CE, course_labels),
    d("certificado-ce", "Certificados", "Impresos", CE, course_certificates),
    d("lista-de-matriculas-de-seminarios-print", "Lista de matrícula", "Impresos", SE, seminar_roster),
    d("listado-de-matricula-de-seminarios-por-compania", "Listado por compañía", "Impresos", SE, seminar_by_company),
    d("hoja-de-asistencia-106", "Hoja de asistencia", "Impresos", SE, seminar_attendance),
    d("hoja-de-registro-de-seminario", "Hoja de registro", "Impresos", SE, seminar_signin),
    d("lista-de-facturacion-seminarios", "Lista de facturación", "Impresos", SE, seminar_billing),
    d("certificados-seminarios", "Certificados", "Impresos", SE, seminar_certificates),
    d("lista-de-facturacion-cc", "Lista de facturación", "Impresos", CC, short_billing),
    d("lista-de-asistencia-cc", "Lista de asistencia", "Impresos", CC, short_attendance_list),
    d("lista-de-matriculas-cc-print", "Lista de matrícula", "Impresos", CC, short_roster),
    d("listado-de-matricula-por-compania-cc", "Listado por compañía", "Impresos", CC, short_by_company),
    d("certificado-cc", "Certificados", "Impresos", CC, short_certificates),
    d("hoja-de-asistencia-cc", "Hoja de asistencia", "Impresos", CC, short_attendance),
    d("print-estudiante", "Ficha del estudiante", "Estudiantes", STU, student_record),
    d("lista-de-asistentes-email", "Correos de asistentes", "Impresos", SE, seminar_emails),
];

// ---------------------------------------------------------------------------------------------------------------
// Calendar rows (the date a course, seminar or short course is given)
// ---------------------------------------------------------------------------------------------------------------

pub struct Cal {
    pub uuid: String,
    pub kind: Kind,
    pub offering: String,
    pub status: String,
    pub semester: String,
    pub dates: Vec<String>,
    pub professors: Vec<String>,
    pub hours: f64,
    pub credits: f64,
    pub enrolled: i64,
}

impl Cal {
    pub fn first(&self) -> &str {
        self.dates.first().map_or("", String::as_str)
    }
    pub fn last(&self) -> &str {
        self.dates.last().map_or("", String::as_str)
    }
    /// "Suscripción de Préstamos FHA · 9/14/2026 · Confirmado".
    pub fn label(&self) -> String {
        let date = if self.first().is_empty() { "sin fecha".to_owned() } else { date_short(self.first()) };
        format!("{} · {} · {}", self.offering, date, self.status)
    }
    fn when(&self) -> String {
        match self.dates.len() {
            0 => String::new(),
            1 => format_date_es_long(self.first()),
            n => format!("{} al {} ({n} clases)", date_es(self.first()), date_es(self.last())),
        }
    }
    fn kv(&self, extra: &str) -> Vec<(String, String)> {
        let mut kv = vec![(self.what().into(), self.offering.clone()), ("Fecha".into(), self.when())];
        if !self.semester.is_empty() {
            kv.push(("Semestre".into(), self.semester.clone()));
        }
        if !self.professors.is_empty() {
            kv.push((
                if self.professors.len() == 1 { "Profesor".into() } else { "Profesores".into() },
                list_to_sentence_es(&self.professors),
            ));
        }
        kv.push(("Horas".into(), num(self.hours)));
        if !extra.is_empty() {
            kv.push(("Matrícula".into(), extra.to_owned()));
        }
        kv
    }
    fn what(&self) -> &'static str {
        match self.kind {
            Kind::Course => "Curso",
            Kind::Seminar => "Seminario",
            Kind::ShortCourse => "Curso corto",
        }
    }
}

fn cal_sql(kind: Kind) -> &'static str {
    match kind {
        Kind::Course => {
            "SELECT c.uuid, o.course, c.status, COALESCE(c.semester, ''), COALESCE(o.hours, 0), COALESCE(o.credits, 0),
                    (SELECT COUNT(*) FROM enrollments_course e WHERE e.course_calendar_uuid = c.uuid)
               FROM calendar_course c JOIN courses o ON o.uuid = c.course_uuid"
        }
        Kind::Seminar => {
            "SELECT c.uuid, o.seminar, c.status, '', COALESCE(o.hours, 0), 0,
                    (SELECT COUNT(*) FROM enrollments_seminars e WHERE e.seminar_calendar_uuid = c.uuid)
               FROM calendar_seminar c JOIN seminars o ON o.uuid = c.seminar_uuid"
        }
        Kind::ShortCourse => {
            "SELECT c.uuid, o.short_course, c.status, '', COALESCE(c.hours, o.hours, 0), 0,
                    (SELECT COUNT(*) FROM enrollments_short_course e WHERE e.short_course_calendar_uuid = c.uuid)
               FROM calendar_short_course c JOIN short_courses o ON o.uuid = c.short_course_uuid"
        }
    }
}

fn cal_dates(conn: &Connection, kind: Kind, uuid: &str) -> rusqlite::Result<(Vec<String>, Vec<String>)> {
    let sql = match kind {
        Kind::Course => {
            "SELECT d.date, p.name FROM calendar_course_dates d LEFT JOIN professors p ON p.uuid = d.professor_uuid
              WHERE d.calendar_course_uuid = ?1 AND d.status = 'Día de Clase' ORDER BY d.date"
        }
        Kind::Seminar => {
            "SELECT c.date, p.name FROM calendar_seminar c LEFT JOIN professors p ON p.uuid = c.professor_uuid
              WHERE c.uuid = ?1 AND c.date IS NOT NULL"
        }
        Kind::ShortCourse => {
            "SELECT d.date, p.name FROM calendar_short_course_dates d LEFT JOIN professors p ON p.uuid = d.professor_uuid
              WHERE d.calendar_short_course_uuid = ?1 ORDER BY d.date"
        }
    };
    let mut stmt = conn.prepare(sql)?;
    let rows: Vec<(String, Option<String>)> =
        stmt.query_map([uuid], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    let mut profs: Vec<String> = Vec::new();
    for p in rows.iter().filter_map(|r| r.1.clone()) {
        if !profs.contains(&p) {
            profs.push(p);
        }
    }
    Ok((rows.into_iter().map(|r| r.0).collect(), profs))
}

fn cal_map(kind: Kind) -> impl Fn(&rusqlite::Row) -> rusqlite::Result<Cal> {
    move |r| {
        Ok(Cal {
            uuid: r.get(0)?,
            kind,
            offering: r.get(1)?,
            status: r.get(2)?,
            semester: r.get(3)?,
            dates: Vec::new(),
            professors: Vec::new(),
            hours: r.get::<_, f64>(4)?,
            credits: r.get::<_, f64>(5)?,
            enrolled: r.get(6)?,
        })
    }
}

/// Every date row of a kind, latest first (the scope picker).
pub fn calendars(conn: &Connection, kind: Kind) -> rusqlite::Result<Vec<Cal>> {
    let mut stmt = conn.prepare(cal_sql(kind))?;
    let mut rows: Vec<Cal> = stmt.query_map([], cal_map(kind))?.collect::<Result<_, _>>()?;
    for c in &mut rows {
        let (dates, profs) = cal_dates(conn, kind, &c.uuid)?;
        c.dates = dates;
        c.professors = profs;
    }
    rows.sort_by(|a, b| b.first().cmp(a.first()).then(a.offering.cmp(&b.offering)));
    Ok(rows)
}

/// `?calendar=` of this kind, else a confirmed row with the most enrollments.
fn calendar(ctx: &mut Ctx, kind: Kind) -> Result<Option<Cal>, AppError> {
    let wanted = ctx.p.get("calendar").map(str::to_owned);
    let mut cal = match &wanted {
        Some(u) => {
            ctx.conn.query_row(&format!("{} WHERE c.uuid = ?1", cal_sql(kind)), [u], cal_map(kind)).optional()?
        }
        None => {
            let mut all = calendars(ctx.conn, kind)?;
            all.sort_by(|a, b| {
                (b.status == "Confirmado").cmp(&(a.status == "Confirmado")).then(b.enrolled.cmp(&a.enrolled))
            });
            all.into_iter().next()
        }
    };
    match &mut cal {
        Some(c) => {
            if c.dates.is_empty() {
                let (dates, profs) = cal_dates(ctx.conn, kind, &c.uuid)?;
                c.dates = dates;
                c.professors = profs;
            }
            ctx.scope_label = format!("{} · {}", c.offering, date_short(c.first()));
            ctx.scope_id = c.uuid.clone();
            ctx.back =
                (format!("/enrollments/{}?calendar={}", kind.slug(), c.uuid), format!("Matrículas de {}", c.offering));
        }
        None => {
            ctx.back = (format!("/enrollments/{}", kind.slug()), "Matrículas".into());
            ctx.empty_text = "La fecha del curso no existe.".into();
        }
    }
    Ok(cal)
}

/// One enrollment of a date row, with the student.
pub struct Enr {
    pub student: String,
    pub name: String,
    pub company: String,
    pub email: String,
    pub phone: String,
    pub address: String,
    pub city_line: String,
    pub nmls: String,
    pub student_no: String,
    pub invoice: String,
    pub payer: String,
    pub cost: i64,
    pub paid: i64,
    pub status: String,
    pub paid_date: String,
    pub score: Option<i64>,
}

impl Enr {
    /// BAJA (course) or Canceló (seminar, short course).
    pub fn dropped(&self) -> bool {
        self.status.eq_ignore_ascii_case("baja") || self.status == "Canceló"
    }
    fn balance(&self) -> i64 {
        self.cost - self.paid
    }
    fn company_or(&self) -> String {
        if self.company.trim().is_empty() {
            "Sin compañía".into()
        } else {
            self.company.clone()
        }
    }
    fn status_label(&self) -> String {
        match self.status.as_str() {
            "" => "Matriculado".into(),
            "ACTIVO" => "Activo".into(),
            "BAJA" => "Baja".into(),
            s => s.into(),
        }
    }
}

pub fn enrollments(conn: &Connection, kind: Kind, cal: &str) -> rusqlite::Result<Vec<Enr>> {
    let (table, key, invoice, cost, date, score) = match kind {
        Kind::Course => {
            ("enrollments_course", "course_calendar_uuid", "invoice_num", "costo", "fecha_de_pago", "e.puntuacion")
        }
        Kind::Seminar => {
            ("enrollments_seminars", "seminar_calendar_uuid", "invoice_number", "cargo", "date_of_payment", "NULL")
        }
        Kind::ShortCourse => (
            "enrollments_short_course",
            "short_course_calendar_uuid",
            "invoice_number",
            "cargo",
            "date_of_payment",
            "NULL",
        ),
    };
    let sql = format!(
        "SELECT s.uuid, s.nombre, COALESCE(a.socio, s.compania, ''), COALESCE(s.email, s.email_work, ''),
                COALESCE(s.telefono_r, s.phone_mobile, ''), COALESCE(s.dir_residencial, ''),
                TRIM(COALESCE(s.home_city, '') || ', ' || COALESCE(s.home_state, '') || ' ' || COALESCE(s.home_zip, ''), ', '),
                COALESCE(s.nmls, ''), COALESCE(s.student_id, ''), COALESCE(e.{invoice}, ''), COALESCE(e.costeado_por, ''),
                COALESCE(e.{cost}, 0), e.pago, COALESCE(e.status, ''), COALESCE(e.{date}, ''), {score}
           FROM {table} e JOIN students s ON s.uuid = e.student_uuid
           LEFT JOIN affiliates a ON a.uuid = s.member_uuid
          WHERE e.{key} = ?1
          ORDER BY s.nombre"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([cal], |r| {
        Ok(Enr {
            student: r.get(0)?,
            name: r.get(1)?,
            company: r.get(2)?,
            email: r.get(3)?,
            phone: r.get(4)?,
            address: r.get(5)?,
            city_line: r.get(6)?,
            nmls: r.get(7)?,
            student_no: r.get(8)?,
            invoice: r.get::<_, Value>(9).map(|v| match v {
                Value::Integer(i) => i.to_string(),
                Value::Text(t) => t,
                _ => String::new(),
            })?,
            payer: r.get(10)?,
            cost: r.get(11)?,
            paid: r.get(12)?,
            status: r.get(13)?,
            paid_date: r.get(14)?,
            score: r.get(15)?,
        })
    })?;
    rows.collect()
}

/// The date row and its enrollments; `active` leaves out BAJA and Canceló.
fn cal_enr(ctx: &mut Ctx, kind: Kind, active: bool) -> Result<Option<(Cal, Vec<Enr>)>, AppError> {
    let Some(c) = calendar(ctx, kind)? else { return Ok(None) };
    let es: Vec<Enr> = enrollments(ctx.conn, kind, &c.uuid)?.into_iter().filter(|e| !active || !e.dropped()).collect();
    if es.is_empty() {
        ctx.empty_text = format!("{} del {} no tiene estudiantes matriculados.", c.offering, date_short(c.first()));
        return Ok(None);
    }
    Ok(Some((c, es)))
}

fn sheet(heading: &str, c: &Cal, extra: &str, sections: Vec<Section>, note: &str) -> Body {
    Body::Sheets(vec![Sheet {
        heading: heading.into(),
        sub: c.offering.clone(),
        kv: c.kv(extra),
        sections,
        note: note.into(),
        ..Default::default()
    }])
}

/// [`sheet`] with the values of the columns that were dropped because every row had the same value.
fn sheet_kv(heading: &str, c: &Cal, extra: &str, sections: Vec<Section>, same: Vec<(String, String)>) -> Body {
    let mut kv = c.kv(extra);
    kv.extend(same.into_iter().filter(|(_, v)| !v.is_empty()));
    Body::Sheets(vec![Sheet { heading: heading.into(), sub: c.offering.clone(), kv, sections, ..Default::default() }])
}

fn count_label(es: &[Enr]) -> String {
    let dropped = es.iter().filter(|e| e.dropped()).count();
    let n = es.len() - dropped;
    let mut s = format!("{n} {}", if n == 1 { "estudiante" } else { "estudiantes" });
    if dropped > 0 {
        s.push_str(&format!(" · {dropped} de baja o cancelado{}", if dropped == 1 { "" } else { "s" }));
    }
    s
}

// ---------------------------------------------------------------------------------------------------------------
// Calendar pages: lists
// ---------------------------------------------------------------------------------------------------------------

fn roster(ctx: &mut Ctx, kind: Kind) -> R {
    let Some((c, es)) = cal_enr(ctx, kind, false)? else { return Ok(Body::Empty) };
    let mut sec = Section::new(
        "",
        vec![
            col("", "num", "4%"),
            col("Nombre", "", ""),
            col("Compañía", "", "24%"),
            col("Pagado por", "", "12%"),
            col("Costo", "money", "10%"),
            col("Pago", "money", "10%"),
            col("Balance", "money", "10%"),
            col("Estatus", "", "10%"),
        ],
    );
    let (mut a, mut b) = (0, 0);
    for (i, e) in es.iter().enumerate() {
        a += e.cost;
        b += e.paid;
        sec.rows.push(vec![
            (i + 1).to_string(),
            e.name.clone(),
            e.company_or(),
            payer(&e.payer),
            usd(e.cost),
            usd(e.paid),
            usd(e.balance()),
            e.status_label(),
        ]);
    }
    sec.total = Some(vec![
        String::new(),
        "Total".into(),
        String::new(),
        String::new(),
        usd(a),
        usd(b),
        usd(a - b),
        String::new(),
    ]);
    let same = sec.drop_uniform(&["Pagado por", "Estatus"]);
    Ok(sheet_kv("Lista de matrícula", &c, &count_label(&es), vec![sec], same))
}

fn payer(p: &str) -> String {
    match p {
        "COMPAÑIA" => "Compañía".into(),
        "INDIVIDUAL" => "Individual".into(),
        x => x.into(),
    }
}

fn by_company(ctx: &mut Ctx, kind: Kind) -> R {
    let Some((c, es)) = cal_enr(ctx, kind, false)? else { return Ok(Body::Empty) };
    let mut groups: Vec<(String, Vec<&Enr>)> = Vec::new();
    for e in &es {
        let k = e.company_or();
        match groups.iter_mut().find(|g| g.0 == k) {
            Some(g) => g.1.push(e),
            None => groups.push((k, vec![e])),
        }
    }
    groups.sort_by(|a, b| (a.0 == "Sin compañía").cmp(&(b.0 == "Sin compañía")).then(a.0.cmp(&b.0)));
    let sections = groups
        .into_iter()
        .map(|(company, list)| {
            let mut sec = Section::new(
                company,
                vec![
                    col("Nombre", "", ""),
                    col("Factura", "", "11%"),
                    col("Costo", "money", "12%"),
                    col("Pago", "money", "12%"),
                    col("Balance", "money", "12%"),
                ],
            );
            let (mut a, mut b) = (0, 0);
            for e in &list {
                a += e.cost;
                b += e.paid;
                sec.rows.push(vec![e.name.clone(), e.invoice.clone(), usd(e.cost), usd(e.paid), usd(e.balance())]);
            }
            sec.total = Some(vec![
                format!("{} {}", list.len(), if list.len() == 1 { "estudiante" } else { "estudiantes" }),
                String::new(),
                usd(a),
                usd(b),
                usd(a - b),
            ]);
            sec
        })
        .collect();
    Ok(sheet("Listado de matrícula por compañía", &c, &count_label(&es), sections, ""))
}

fn billing(ctx: &mut Ctx, kind: Kind) -> R {
    let Some((c, es)) = cal_enr(ctx, kind, false)? else { return Ok(Body::Empty) };
    let mut sec = Section::new(
        "",
        vec![
            col("Factura", "", "9%"),
            col("Nombre", "", ""),
            col("Compañía", "", "20%"),
            col("Pagado por", "", "11%"),
            col("Costo", "money", "10%"),
            col("Pago", "money", "10%"),
            col("Fecha de pago", "", "11%"),
            col("Balance", "money", "10%"),
        ],
    );
    let (mut a, mut b) = (0, 0);
    for e in &es {
        a += e.cost;
        b += e.paid;
        sec.rows.push(vec![
            e.invoice.clone(),
            e.name.clone(),
            e.company_or(),
            payer(&e.payer),
            usd(e.cost),
            usd(e.paid),
            date_short(&e.paid_date),
            usd(e.balance()),
        ]);
    }
    sec.total = Some(vec![
        String::new(),
        "Total".into(),
        String::new(),
        String::new(),
        usd(a),
        usd(b),
        String::new(),
        usd(a - b),
    ]);
    let same = sec.drop_uniform(&["Pagado por", "Fecha de pago"]);
    Ok(sheet_kv("Lista de facturación", &c, &count_label(&es), vec![sec], same))
}

/// Signature sheet: one column per class date (or one signature column).
fn attendance(ctx: &mut Ctx, kind: Kind, heading: &str) -> R {
    let Some((c, es)) = cal_enr(ctx, kind, true)? else { return Ok(Body::Empty) };
    let mut cols = vec![col("", "num", "4%"), col("Nombre", "", "30%")];
    let shown: Vec<String> = c.dates.iter().take(6).cloned().collect();
    if shown.len() <= 1 {
        cols.push(col("Compañía", "", "24%"));
        cols.push(col("Firma", "sign", ""));
    } else {
        for d in &shown {
            cols.push(super::col_owned(date_short(d), "sign", ""));
        }
    }
    let mut sec = Section::new("", cols);
    for (i, e) in es.iter().enumerate() {
        let mut row = vec![(i + 1).to_string(), e.name.clone()];
        if shown.len() <= 1 {
            row.push(e.company_or());
            row.push(String::new());
        } else {
            row.extend(shown.iter().map(|_| String::new()));
        }
        sec.rows.push(row);
    }
    Ok(sheet(heading, &c, &count_label(&es), vec![sec], "Cada estudiante firma en la fecha de la clase."))
}

fn door_list(ctx: &mut Ctx) -> R {
    let Some((c, es)) = cal_enr(ctx, Kind::Course, true)? else { return Ok(Body::Empty) };
    let mut sec = Section::new(
        "",
        vec![
            col("Nombre", "", ""),
            col("Compañía", "", "28%"),
            col("Balance", "money", "12%"),
            col("Material", "sign", "11%"),
            col("Presente", "sign", "11%"),
        ],
    );
    for e in &es {
        sec.rows.push(vec![e.name.clone(), e.company_or(), usd(e.balance()), String::new(), String::new()]);
    }
    Ok(sheet(
        "Lista para puerta",
        &c,
        &count_label(&es),
        vec![sec],
        "Un balance pendiente se paga en la oficina antes de la primera clase.",
    ))
}

fn seminar_signin(ctx: &mut Ctx) -> R {
    let Some((c, es)) = cal_enr(ctx, Kind::Seminar, true)? else { return Ok(Body::Empty) };
    let mut sec = Section::new(
        "",
        vec![
            col("Nombre", "", "26%"),
            col("Compañía", "", "20%"),
            col("Correo", "", "24%"),
            col("Teléfono", "", "13%"),
            col("Firma", "sign", ""),
        ],
    );
    for e in &es {
        sec.rows.push(vec![e.name.clone(), e.company_or(), e.email.clone(), e.phone.clone(), String::new()]);
    }
    Ok(sheet(
        "Hoja de registro de seminario",
        &c,
        &count_label(&es),
        vec![sec],
        "Corrija a mano un dato que haya cambiado.",
    ))
}

fn seminar_emails(ctx: &mut Ctx) -> R {
    let Some((c, es)) = cal_enr(ctx, Kind::Seminar, true)? else { return Ok(Body::Empty) };
    let mut sec = Section::new("", vec![col("Nombre", "", "34%"), col("Compañía", "", "28%"), col("Correo", "", "")]);
    for e in &es {
        sec.rows.push(vec![e.name.clone(), e.company_or(), e.email.clone()]);
    }
    Ok(sheet("Correos de asistentes", &c, &count_label(&es), vec![sec], ""))
}

fn short_attendance_list(ctx: &mut Ctx) -> R {
    let Some((c, es)) = cal_enr(ctx, Kind::ShortCourse, false)? else { return Ok(Body::Empty) };
    let mut sec = Section::new(
        "",
        vec![
            col("Nombre", "", ""),
            col("Compañía", "", "24%"),
            col("NMLS", "", "11%"),
            col("Licencia", "", "12%"),
            col("Estatus", "", "12%"),
        ],
    );
    let licenses: HashMap<String, String> = {
        let mut stmt = ctx.conn.prepare(
            "SELECT student_uuid, COALESCE(license_number, '') FROM enrollments_short_course WHERE short_course_calendar_uuid = ?1",
        )?;
        let rows = stmt.query_map([&c.uuid], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    for e in &es {
        sec.rows.push(vec![
            e.name.clone(),
            e.company_or(),
            e.nmls.clone(),
            licenses.get(&e.student).cloned().unwrap_or_default(),
            e.status_label(),
        ]);
    }
    let same = sec.drop_uniform(&["Estatus"]);
    Ok(sheet_kv("Lista de asistencia", &c, &count_label(&es), vec![sec], same))
}

fn course_roster(ctx: &mut Ctx) -> R {
    roster(ctx, Kind::Course)
}
fn seminar_roster(ctx: &mut Ctx) -> R {
    roster(ctx, Kind::Seminar)
}
fn short_roster(ctx: &mut Ctx) -> R {
    roster(ctx, Kind::ShortCourse)
}
fn course_by_company(ctx: &mut Ctx) -> R {
    by_company(ctx, Kind::Course)
}
fn seminar_by_company(ctx: &mut Ctx) -> R {
    by_company(ctx, Kind::Seminar)
}
fn short_by_company(ctx: &mut Ctx) -> R {
    by_company(ctx, Kind::ShortCourse)
}
fn course_billing(ctx: &mut Ctx) -> R {
    billing(ctx, Kind::Course)
}
fn seminar_billing(ctx: &mut Ctx) -> R {
    billing(ctx, Kind::Seminar)
}
fn short_billing(ctx: &mut Ctx) -> R {
    billing(ctx, Kind::ShortCourse)
}
fn course_attendance(ctx: &mut Ctx) -> R {
    attendance(ctx, Kind::Course, "Hoja de asistencia")
}
fn seminar_attendance(ctx: &mut Ctx) -> R {
    attendance(ctx, Kind::Seminar, "Hoja de asistencia")
}
fn short_attendance(ctx: &mut Ctx) -> R {
    attendance(ctx, Kind::ShortCourse, "Hoja de asistencia")
}

// ---------------------------------------------------------------------------------------------------------------
// Calendar pages: labels
// ---------------------------------------------------------------------------------------------------------------

fn address_labels(ctx: &mut Ctx, kind: Kind) -> R {
    let Some((_, es)) = cal_enr(ctx, kind, true)? else { return Ok(Body::Empty) };
    let cells = es
        .iter()
        .map(|e| Label {
            top: String::new(),
            big: e.name.clone(),
            lines: [e.address.clone(), e.city_line.clone()].into_iter().filter(|x| !x.is_empty()).collect(),
            foot: String::new(),
        })
        .collect();
    Ok(Body::Labels(Labels::new(ADDRESS, cells)))
}

fn course_labels(ctx: &mut Ctx) -> R {
    address_labels(ctx, Kind::Course)
}
fn seminar_address_labels(ctx: &mut Ctx) -> R {
    address_labels(ctx, Kind::Seminar)
}

fn seminar_name_labels(ctx: &mut Ctx) -> R {
    let Some((c, es)) = cal_enr(ctx, Kind::Seminar, true)? else { return Ok(Body::Empty) };
    let cells = es
        .iter()
        .map(|e| Label {
            top: c.offering.clone(),
            big: e.name.clone(),
            lines: vec![e.company_or()],
            foot: format_date_es_long(c.first()),
        })
        .collect();
    Ok(Body::Labels(Labels::new(BADGE, cells)))
}

// ---------------------------------------------------------------------------------------------------------------
// Calendar pages: letters, policies, acknowledgments, certificates (D-18 texts)
// ---------------------------------------------------------------------------------------------------------------

fn enr_values(c: &Cal, e: &Enr) -> HashMap<String, Value> {
    let nota = e.score.map(|s| format!("{} ({s})", crate::school::letter(Some(s)).unwrap_or(""))).unwrap_or_default();
    HashMap::from([
        ("nombre".to_owned(), tv(&e.name)),
        ("numero_estudiante".to_owned(), tv(&e.student_no)),
        ("nmls".to_owned(), tv(&e.nmls)),
        ("correo".to_owned(), tv(&e.email)),
        ("compania".to_owned(), tv(&e.company)),
        ("curso".to_owned(), tv(&c.offering)),
        ("fecha".to_owned(), tv(c.first())),
        ("horas".to_owned(), tv(num(c.hours))),
        ("creditos".to_owned(), tv(num(c.credits))),
        ("semestre".to_owned(), tv(&c.semester)),
        ("costo".to_owned(), Value::Integer(e.cost)),
        ("pagado".to_owned(), Value::Integer(e.paid)),
        ("balance".to_owned(), Value::Integer(e.balance())),
        ("nota".to_owned(), tv(nota)),
    ])
}

/// One page per active enrollment of the date row, from a D-18 text. `style`: letter, policy or cert; `ack` adds the
/// student's signature line; `keep` picks the enrollments.
fn per_enrollment(ctx: &mut Ctx, kind: Kind, code: &str, style: &'static str, ack: bool, keep: fn(&Enr) -> bool) -> R {
    let Some((c, es)) = cal_enr(ctx, kind, true)? else { return Ok(Body::Empty) };
    let es: Vec<Enr> = es.into_iter().filter(keep).collect();
    if es.is_empty() {
        ctx.empty_text = match code {
            "mbs.grade_letter" => {
                format!("{} del {} no tiene notas aprobadas todavía.", c.offering, date_short(c.first()))
            }
            "mbs.grade_letter_f" => format!("Nadie quedó sin aprobar {} del {}.", c.offering, date_short(c.first())),
            _ => format!("{} del {} no tiene estudiantes con nota aprobada.", c.offering, date_short(c.first())),
        };
        return Ok(Body::Empty);
    }
    let o = org(ctx.conn, "school")?;
    let body = texts::body(ctx.conn, code)?;
    let place = if o.city.is_empty() { String::new() } else { format!("{}, ", o.city) };
    let pages = es
        .iter()
        .map(|e| {
            let mut pg = letter_page("school", &body, &enr_values(&c, e), &o, false, !ack);
            match style {
                "policy" => pg.top = format!("Copia de {} · {} · {}", e.name, c.offering, date_short(c.first())),
                "cert" => pg.bottom = format!("{place}{}", date_es(c.last())),
                _ => {}
            }
            if ack {
                pg.sign_for = Some(e.name.clone());
            }
            pg
        })
        .collect();
    Ok(letters(style, &o, pages))
}

fn any(_: &Enr) -> bool {
    true
}
fn passed(e: &Enr) -> bool {
    crate::school::passed(e.score)
}
fn failed(e: &Enr) -> bool {
    e.score.is_some() && !crate::school::passed(e.score)
}
fn not_cancelled(e: &Enr) -> bool {
    e.status != "Canceló"
}

fn rules(ctx: &mut Ctx) -> R {
    per_enrollment(ctx, Kind::Course, "mbs.student_rules", "policy", false, any)
}
fn ssn_policy(ctx: &mut Ctx) -> R {
    per_enrollment(ctx, Kind::Course, "mbs.ssn_policy", "policy", false, any)
}
fn asthma_policy(ctx: &mut Ctx) -> R {
    per_enrollment(ctx, Kind::Course, "mbs.asthma_policy", "policy", false, any)
}
fn safety_policy(ctx: &mut Ctx) -> R {
    per_enrollment(ctx, Kind::Course, "mbs.safety_policy", "policy", false, any)
}
fn ack_receipt(ctx: &mut Ctx) -> R {
    per_enrollment(ctx, Kind::Course, "mbs.receipt_ack", "policy", true, any)
}
fn ack_safety_asthma(ctx: &mut Ctx) -> R {
    per_enrollment(ctx, Kind::Course, "mbs.safety_asthma_ack", "policy", true, any)
}
fn ack_manual_rules(ctx: &mut Ctx) -> R {
    per_enrollment(ctx, Kind::Course, "mbs.manual_rules_ack", "policy", true, any)
}
fn grade_letters(ctx: &mut Ctx) -> R {
    per_enrollment(ctx, Kind::Course, "mbs.grade_letter", "letter", false, passed)
}
fn fail_letters(ctx: &mut Ctx) -> R {
    per_enrollment(ctx, Kind::Course, "mbs.grade_letter_f", "letter", false, failed)
}
fn course_certificates(ctx: &mut Ctx) -> R {
    per_enrollment(ctx, Kind::Course, "mbs.course_certificate", "cert", false, passed)
}
fn seminar_certificates(ctx: &mut Ctx) -> R {
    per_enrollment(ctx, Kind::Seminar, "mbs.course_attendance_certificate", "cert", false, not_cancelled)
}
fn short_certificates(ctx: &mut Ctx) -> R {
    per_enrollment(ctx, Kind::ShortCourse, "mbs.course_attendance_certificate", "cert", false, not_cancelled)
}

// ---------------------------------------------------------------------------------------------------------------
// Students
// ---------------------------------------------------------------------------------------------------------------

struct Stu {
    uuid: String,
    name: String,
    number: String,
    company: String,
    email: String,
    phone: String,
    nmls: String,
    status: String,
    last_course: String,
    average: Option<f64>,
    credits: f64,
    hours: f64,
}

fn students(conn: &Connection, only: Option<&str>, active_only: bool) -> rusqlite::Result<Vec<Stu>> {
    let mut stmt = conn.prepare(
        "SELECT s.uuid, s.nombre, COALESCE(s.student_id, ''), COALESCE(a.socio, s.compania, ''),
                COALESCE(s.email, s.email_work, ''), COALESCE(s.telefono_r, s.phone_mobile, ''), COALESCE(s.nmls, ''),
                v.status, COALESCE(v.last_course_date, ''), v.average_points, v.total_credits, v.total_hours
           FROM students s JOIN v_student_academic v ON v.student_uuid = s.uuid
           LEFT JOIN affiliates a ON a.uuid = s.member_uuid
          WHERE (?1 IS NULL OR s.uuid = ?1) AND (?2 = 0 OR v.status = 'ACTIVO')
          ORDER BY s.nombre",
    )?;
    let rows = stmt.query_map(params![only, active_only as i64], |r| {
        Ok(Stu {
            uuid: r.get(0)?,
            name: r.get(1)?,
            number: r.get(2)?,
            company: r.get(3)?,
            email: r.get(4)?,
            phone: r.get(5)?,
            nmls: r.get(6)?,
            status: r.get(7)?,
            last_course: r.get(8)?,
            average: r.get(9)?,
            credits: r.get::<_, f64>(10)?,
            hours: r.get::<_, f64>(11)?,
        })
    })?;
    rows.collect()
}

fn student_scope(ctx: &mut Ctx) {
    ctx.back = ("/students".into(), "Estudiantes".into());
    if let Some(u) = ctx.p.get("student") {
        if let Ok(Some(n)) =
            ctx.conn.query_row("SELECT nombre FROM students WHERE uuid = ?1", [u], |r| r.get::<_, String>(0)).optional()
        {
            ctx.scope_label = n.clone();
            ctx.back = (format!("/students/{u}"), n);
        }
    }
}

fn active_students(ctx: &mut Ctx) -> R {
    student_scope(ctx);
    let ss = students(ctx.conn, ctx.p.get("student"), true)?;
    if ss.is_empty() {
        return Ok(ctx.empty("No hay estudiantes activos con este filtro."));
    }
    let mut sec = Section::new(
        "",
        vec![
            col("Número", "num", "8%"),
            col("Estudiante", "", ""),
            col("Compañía", "", "22%"),
            col("Teléfono", "", "13%"),
            col("Correo", "", "24%"),
            col("Último curso", "", "11%"),
        ],
    );
    for s in &ss {
        sec.rows.push(vec![
            s.number.clone(),
            s.name.clone(),
            s.company.clone(),
            s.phone.clone(),
            s.email.clone(),
            date_short(&s.last_course),
        ]);
    }
    Ok(Body::Sheets(vec![Sheet {
        heading: "Lista de estudiantes activos".into(),
        sub: format!("{} estudiantes", ss.len()),
        sections: vec![sec],
        note: "Activo: tiene una matrícula de curso en una fecha confirmada.".into(),
        ..Default::default()
    }]))
}

/// Course lines of a student: the latest grade per course (BR-RPT-05).
fn course_lines(conn: &Connection, student: &str) -> rusqlite::Result<Vec<Vec<String>>> {
    let mut stmt = conn.prepare(
        "SELECT l.course, COALESCE(cc.semester, ''), COALESCE(l.course_date, ''), COALESCE(l.nota, ''), l.puntuacion,
                COALESCE(l.credits, 0), COALESCE(l.hours, 0), l.is_passed
           FROM v_enrollments_course_lines l LEFT JOIN calendar_course cc ON cc.uuid = l.course_calendar_uuid
          WHERE l.student_uuid = ?1 AND l.puntuacion IS NOT NULL
            AND NOT EXISTS (SELECT 1 FROM v_enrollments_course_lines x
                             WHERE x.student_uuid = l.student_uuid AND x.course_uuid = l.course_uuid
                               AND x.puntuacion IS NOT NULL AND COALESCE(x.course_date, '') > COALESCE(l.course_date, ''))
          ORDER BY l.course_date, l.course",
    )?;
    let rows = stmt.query_map([student], |r| {
        let passed = r.get::<_, i64>(7)? == 1;
        Ok(vec![
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            date_short(&r.get::<_, String>(2)?),
            r.get::<_, String>(3)?,
            r.get::<_, Option<i64>>(4)?.map(|x| x.to_string()).unwrap_or_default(),
            if passed { num(r.get::<_, f64>(5)?) } else { "0".into() },
            if passed { num(r.get::<_, f64>(6)?) } else { "0".into() },
        ])
    })?;
    rows.collect()
}

fn graduated_certs(conn: &Connection, student: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT c.description || ' (' || c.certification || ')' FROM student_certifications sc
           JOIN certifications c ON c.uuid = sc.certification_uuid
          WHERE sc.student_uuid = ?1 AND sc.graduation_date IS NOT NULL ORDER BY sc.graduation_date",
    )?;
    let rows = stmt.query_map([student], |r| r.get(0))?;
    rows.collect()
}

fn transcript(ctx: &mut Ctx) -> R {
    student_scope(ctx);
    let ss: Vec<Stu> = students(ctx.conn, ctx.p.get("student"), ctx.p.get("student").is_none())?;
    let mut sheets = Vec::new();
    let today = crate::clock::now_text();
    for s in &ss {
        let rows = course_lines(ctx.conn, &s.uuid)?;
        if rows.is_empty() {
            continue;
        }
        let mut sec = Section::new(
            "Cursos",
            vec![
                col("Curso", "", ""),
                col("Semestre", "", "15%"),
                col("Fecha", "", "11%"),
                col("Nota", "num", "7%"),
                col("Puntuación", "num", "11%"),
                col("Créditos", "num", "9%"),
                col("Horas", "num", "8%"),
            ],
        );
        sec.rows = rows;
        sec.total = Some(vec![
            "Total aprobado".into(),
            String::new(),
            String::new(),
            String::new(),
            s.average.map(|a| num(a.round())).unwrap_or_default(),
            num(s.credits),
            num(s.hours),
        ]);
        let certs = graduated_certs(ctx.conn, &s.uuid)?;
        sheets.push(Sheet {
            heading: "Transcripción de créditos".into(),
            sub: format_date_es_long(&today),
            kv: vec![
                ("Estudiante".into(), s.name.clone()),
                ("Número".into(), s.number.clone()),
                ("Compañía".into(), s.company.clone()),
                ("Promedio".into(), s.average.map(|a| num(a.round())).unwrap_or_else(|| "Sin cursos aprobados".into())),
                (
                    "Certificaciones".into(),
                    if certs.is_empty() { "Ninguna completada".into() } else { list_to_sentence_es(&certs) },
                ),
            ],
            sections: vec![sec],
            note: "La transcripción muestra la nota más reciente de cada curso. Un curso cuenta créditos con 70 o más."
                .into(),
            break_before: !sheets.is_empty(),
        });
    }
    if sheets.is_empty() {
        return Ok(ctx.empty("El estudiante no tiene cursos con nota."));
    }
    Ok(Body::Sheets(sheets))
}

fn student_record(ctx: &mut Ctx) -> R {
    student_scope(ctx);
    // Default: the active student with the lowest number (the design's Elena Muestra Ficticia).
    let wanted = match ctx.p.get("student") {
        Some(u) => Some(u.to_owned()),
        None => ctx
            .conn
            .query_row(
                "SELECT s.uuid FROM students s JOIN v_student_academic v ON v.student_uuid = s.uuid
                  ORDER BY v.status = 'ACTIVO' DESC, CAST(s.student_id AS INTEGER) LIMIT 1",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()?,
    };
    let Some(uuid) = wanted else { return Ok(ctx.empty("No hay estudiantes.")) };
    let Some(s) = students(ctx.conn, Some(&uuid), false)?.into_iter().next() else {
        return Ok(ctx.empty("El estudiante no existe."));
    };
    if ctx.scope_label.is_empty() {
        ctx.scope_label = s.name.clone();
        ctx.back = (format!("/students/{}", s.uuid), s.name.clone());
    }
    type Row = (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let extra: Row = ctx.conn.query_row(
        "SELECT dir_residencial, home_city, company_position, email_work, phone_mobile, emergency_contact,
                emergency_phone, notes FROM students WHERE uuid = ?1",
        [&uuid],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)),
    )?;
    // D-39: fields that the source hid with white text are simply left out when empty.
    let mut kv = vec![
        ("Número".into(), s.number.clone()),
        ("Estatus".into(), if s.status == "ACTIVO" { "Activo".into() } else { "Inactivo".into() }),
    ];
    for (k, v) in [
        ("Compañía", Some(s.company.clone())),
        ("Puesto", extra.2.clone()),
        ("Teléfono", Some(s.phone.clone())),
        ("Celular", extra.4.clone()),
        ("Correo", Some(s.email.clone())),
        ("Correo del trabajo", extra.3.clone()),
        ("Dirección", extra.0.map(|a| format!("{a}{}", extra.1.map(|c| format!(", {c}")).unwrap_or_default()))),
        ("NMLS", Some(s.nmls.clone())),
        (
            "Contacto de emergencia",
            extra.5.map(|c| format!("{c}{}", extra.6.map(|p| format!(" · {p}")).unwrap_or_default())),
        ),
    ] {
        if let Some(v) = v.filter(|v| !v.trim().is_empty()) {
            kv.push((k.into(), v));
        }
    }
    let mut certs = Section::new(
        "Certificaciones",
        vec![
            col("Certificación", "", ""),
            col("Completados", "num", "13%"),
            col("Faltan", "num", "9%"),
            col("Graduación", "", "16%"),
        ],
    );
    {
        let mut stmt = ctx.conn.prepare(
            "SELECT c.description || ' (' || c.certification || ')', p.completed, p.total, p.left_count,
                    COALESCE(p.graduation_date, '')
               FROM v_student_certification_progress p JOIN certifications c ON c.uuid = p.certification_uuid
              WHERE p.student_uuid = ?1 ORDER BY c.certification",
        )?;
        let rows = stmt.query_map([&uuid], |r| {
            Ok(vec![
                r.get::<_, String>(0)?,
                format!("{} de {}", r.get::<_, i64>(1)?, r.get::<_, i64>(2)?),
                r.get::<_, i64>(3)?.to_string(),
                date_short(&r.get::<_, String>(4)?),
            ])
        })?;
        certs.rows = rows.collect::<Result<_, _>>()?;
    }
    let mut courses = Section::new(
        "Cursos con nota",
        vec![
            col("Curso", "", ""),
            col("Semestre", "", "15%"),
            col("Fecha", "", "11%"),
            col("Nota", "num", "7%"),
            col("Puntuación", "num", "11%"),
            col("Créditos", "num", "9%"),
            col("Horas", "num", "8%"),
        ],
    );
    courses.rows = course_lines(ctx.conn, &uuid)?;
    let mut sections = vec![certs];
    if !courses.rows.is_empty() {
        sections.push(courses);
    }
    Ok(Body::Sheets(vec![Sheet {
        heading: "Ficha del estudiante".into(),
        sub: s.name.clone(),
        kv,
        sections,
        note: extra.7.unwrap_or_default(),
        ..Default::default()
    }]))
}

// ---------------------------------------------------------------------------------------------------------------
// Affiliates (BR-RPT-09: member lists include only ACTIVO)
// ---------------------------------------------------------------------------------------------------------------

struct Aff {
    account: String,
    name: String,
    member: String,
    business: String,
    address: String,
    city_line: String,
    phone: String,
    fax: String,
    email: String,
    customer_email: String,
    mailing: String,
}

fn affiliates(ctx: &mut Ctx) -> rusqlite::Result<Vec<Aff>> {
    ctx.back = ("/affiliates".into(), "Afiliados".into());
    let mut stmt = ctx.conn.prepare(
        "SELECT COALESCE(account_num, ''), socio, COALESCE(miembro, ''), COALESCE(tipo_de_negocio, ''),
                COALESCE(address, ''), TRIM(COALESCE(city, '') || ', ' || COALESCE(state_zip, '') || ' ' || COALESCE(zip, ''), ', '),
                COALESCE(telephone, ''), COALESCE(fax, ''), COALESCE(e_mail, ''), COALESCE(customer_e_mail, ''),
                COALESCE(address1, '')
           FROM affiliates WHERE cust_type = 'ACTIVO' AND (?1 IS NULL OR uuid = ?1) ORDER BY socio",
    )?;
    let rows = stmt.query_map([ctx.p.get("affiliate")], |r| {
        Ok(Aff {
            account: r.get::<_, Value>(0).map(|v| match v {
                Value::Integer(i) => i.to_string(),
                Value::Text(t) => t,
                _ => String::new(),
            })?,
            name: r.get(1)?,
            member: r.get(2)?,
            business: r.get(3)?,
            address: r.get(4)?,
            city_line: r.get(5)?,
            phone: r.get(6)?,
            fax: r.get(7)?,
            email: r.get(8)?,
            customer_email: r.get(9)?,
            mailing: r.get(10)?,
        })
    })?;
    rows.collect()
}

fn membership(m: &str) -> String {
    match m {
        "REGULAR" => "Regular".into(),
        "ASOCIADO" => "Asociado".into(),
        "CORRESPONSAL" => "Corresponsal".into(),
        x => x.into(),
    }
}

fn aff_sheet(heading: &str, sections: Vec<Section>, n: usize) -> Body {
    Body::Sheets(vec![Sheet {
        heading: heading.into(),
        sub: format!("{n} afiliados activos"),
        sections,
        note: "Solo afiliados con estatus activo.".into(),
        ..Default::default()
    }])
}

fn affiliate_list(ctx: &mut Ctx) -> R {
    let a = affiliates(ctx)?;
    if a.is_empty() {
        return Ok(ctx.empty("No hay afiliados activos."));
    }
    let mut sec = Section::new(
        "",
        vec![
            col("Cuenta", "num", "8%"),
            col("Afiliado", "", ""),
            col("Membresía", "", "12%"),
            col("Tipo de negocio", "", "20%"),
            col("Ciudad", "", "16%"),
            col("Teléfono", "", "14%"),
        ],
    );
    for x in &a {
        sec.rows.push(vec![
            x.account.clone(),
            x.name.clone(),
            membership(&x.member),
            x.business.clone(),
            x.city_line.clone(),
            x.phone.clone(),
        ]);
    }
    Ok(aff_sheet("Lista de afiliados", vec![sec], a.len()))
}

fn affiliate_directory(ctx: &mut Ctx) -> R {
    let a = affiliates(ctx)?;
    if a.is_empty() {
        return Ok(ctx.empty("No hay afiliados activos."));
    }
    let mut sec = Section::new(
        "",
        vec![
            col("Afiliado", "", "26%"),
            col("Dirección", "wrap", ""),
            col("Teléfono", "", "13%"),
            col("Fax", "", "13%"),
            col("Correo", "", "22%"),
        ],
    );
    for x in &a {
        sec.rows.push(vec![
            format!("{} · {}", x.name, membership(&x.member)),
            [x.address.clone(), x.city_line.clone()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", "),
            x.phone.clone(),
            x.fax.clone(),
            x.email.clone(),
        ]);
    }
    Ok(aff_sheet("Directorio de afiliados", vec![sec], a.len()))
}

fn affiliates_by_membership(ctx: &mut Ctx) -> R {
    let a = affiliates(ctx)?;
    if a.is_empty() {
        return Ok(ctx.empty("No hay afiliados activos."));
    }
    let mut sections = Vec::new();
    for m in ["REGULAR", "ASOCIADO", "CORRESPONSAL"] {
        let list: Vec<&Aff> = a.iter().filter(|x| x.member == m).collect();
        if list.is_empty() {
            continue;
        }
        let mut sec = Section::new(
            membership(m),
            vec![
                col("Cuenta", "num", "9%"),
                col("Afiliado", "", ""),
                col("Tipo de negocio", "", "26%"),
                col("Teléfono", "", "16%"),
            ],
        );
        for x in &list {
            sec.rows.push(vec![x.account.clone(), x.name.clone(), x.business.clone(), x.phone.clone()]);
        }
        sec.total = Some(vec![String::new(), format!("{} afiliados", list.len()), String::new(), String::new()]);
        sections.push(sec);
    }
    Ok(aff_sheet("Afiliados por membresía", sections, a.len()))
}

fn affiliate_emails(ctx: &mut Ctx) -> R {
    let a = affiliates(ctx)?;
    if a.is_empty() {
        return Ok(ctx.empty("No hay afiliados activos."));
    }
    let mut sec =
        Section::new("", vec![col("Afiliado", "", "34%"), col("Correo", "", ""), col("Correo de clientes", "", "30%")]);
    for x in &a {
        sec.rows.push(vec![x.name.clone(), x.email.clone(), x.customer_email.clone()]);
    }
    Ok(aff_sheet("Correos de afiliados", vec![sec], a.len()))
}

fn affiliate_labels(ctx: &mut Ctx) -> R {
    let a = affiliates(ctx)?;
    if a.is_empty() {
        return Ok(ctx.empty("No hay afiliados activos."));
    }
    let cells = a
        .iter()
        .map(|x| {
            let lines: Vec<String> = if x.mailing.trim().is_empty() {
                [x.address.clone(), x.city_line.clone()].into_iter().filter(|s| !s.is_empty()).collect()
            } else {
                x.mailing.lines().map(str::to_owned).collect()
            };
            Label { top: String::new(), big: x.name.clone(), lines, foot: String::new() }
        })
        .collect();
    Ok(Body::Labels(Labels::new(ADDRESS, cells)))
}

// ---------------------------------------------------------------------------------------------------------------
// Certifications (BR-RPT-07) and the graduation certificate (OP-CRT-03)
// ---------------------------------------------------------------------------------------------------------------

/// One row of `v_student_certification_progress` with names.
pub struct Prog {
    pub uuid: String,
    pub student: String,
    pub name: String,
    pub company: String,
    pub code: String,
    pub cert: String,
    pub total: i64,
    pub completed: i64,
    pub left: i64,
    pub graduation: String,
    pub average: Option<f64>,
    pub credits: f64,
    pub last_course: String,
    pub student_no: String,
}

impl Prog {
    pub fn cert_label(&self) -> String {
        format!("{} ({})", self.cert, self.code)
    }
}

pub fn progress(conn: &Connection, where_sql: &str, args: &[&dyn rusqlite::ToSql]) -> rusqlite::Result<Vec<Prog>> {
    let sql = format!(
        "SELECT p.uuid, s.uuid, s.nombre, COALESCE(a.socio, s.compania, ''), c.certification, COALESCE(c.description, c.certification),
                p.total, p.completed, p.left_count, COALESCE(p.graduation_date, ''), p.average_points, p.total_credits,
                COALESCE(v.last_course_date, ''), COALESCE(s.student_id, '')
           FROM v_student_certification_progress p
           JOIN students s ON s.uuid = p.student_uuid
           JOIN certifications c ON c.uuid = p.certification_uuid
           JOIN v_student_academic v ON v.student_uuid = s.uuid
           LEFT JOIN affiliates a ON a.uuid = s.member_uuid
          WHERE {where_sql}
          ORDER BY p.graduation_date, s.nombre, c.certification"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(args, |r| {
        Ok(Prog {
            uuid: r.get(0)?,
            student: r.get(1)?,
            name: r.get(2)?,
            company: r.get(3)?,
            code: r.get(4)?,
            cert: r.get(5)?,
            total: r.get(6)?,
            completed: r.get(7)?,
            left: r.get(8)?,
            graduation: r.get(9)?,
            average: r.get(10)?,
            credits: r.get::<_, f64>(11)?,
            last_course: r.get(12)?,
            student_no: r.get(13)?,
        })
    })?;
    rows.collect()
}

/// The required courses a student still misses for a certification.
pub fn missing_courses(conn: &Connection, sc: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT o.course FROM student_certifications sc
           JOIN certification_requirements cr ON cr.certification_uuid = sc.certification_uuid AND cr.type = 'Requisito'
           JOIN courses o ON o.uuid = cr.course_uuid
          WHERE sc.uuid = ?1
            AND NOT EXISTS (SELECT 1 FROM enrollments_course e WHERE e.student_uuid = sc.student_uuid
                              AND e.course_uuid = cr.course_uuid AND e.puntuacion > 69)
          ORDER BY o.course",
    )?;
    let rows = stmt.query_map([sc], |r| r.get(0))?;
    rows.collect()
}

/// BR-RPT-07 criteria of the certification candidates (shared with UI-23).
pub struct CandidateCriteria {
    pub certs: Vec<String>,
    pub left: i64,
    pub from: String,
}

impl CandidateCriteria {
    pub fn from_params(p: &super::Params) -> Self {
        CandidateCriteria {
            certs: p.all("cert"),
            left: p.int("left").unwrap_or(1).clamp(0, 20),
            from: p.get("from").filter(|f| f.len() == 10).unwrap_or("").to_owned(),
        }
    }
}

/// BR-RPT-07: not graduated, `left` = n (the count, not the course list), certification in the chosen set (all when
/// none is chosen), last course on or after `from`; GMB is never a candidate (script 92 steps 11-18).
pub fn candidates(conn: &Connection, c: &CandidateCriteria) -> rusqlite::Result<Vec<Prog>> {
    let all =
        progress(conn, "p.graduation_date IS NULL AND p.left_count = ?1 AND c.certification <> 'GMB'", &[&c.left])?;
    Ok(all
        .into_iter()
        .filter(|p| c.certs.is_empty() || c.certs.iter().any(|x| x == &p.code))
        .filter(|p| c.from.is_empty() || p.last_course.as_str() >= c.from.as_str())
        .collect())
}

fn cert_scope(ctx: &mut Ctx) {
    ctx.back = ("/reports".into(), "Reportes".into());
}

fn certification_candidates(ctx: &mut Ctx) -> R {
    cert_scope(ctx);
    let crit = CandidateCriteria::from_params(ctx.p);
    let list = candidates(ctx.conn, &crit)?;
    if list.is_empty() {
        return Ok(ctx.empty(format!(
            "Ningún estudiante sin graduar tiene {} {} por completar con estos criterios.",
            crit.left,
            if crit.left == 1 { "curso" } else { "cursos" }
        )));
    }
    let mut sec = Section::new(
        "",
        vec![
            col("Estudiante", "", "22%"),
            col("Compañía", "", "18%"),
            col("Certificación", "", "21%"),
            col("Faltan", "num", "7%"),
            col("Cursos que faltan", "wrap", ""),
            col("Último curso", "", "11%"),
        ],
    );
    for p in &list {
        sec.rows.push(vec![
            p.name.clone(),
            p.company.clone(),
            p.cert_label(),
            p.left.to_string(),
            list_to_sentence_es(&missing_courses(ctx.conn, &p.uuid)?),
            date_short(&p.last_course),
        ]);
    }
    let mut kv = vec![("Cursos que faltan".into(), crit.left.to_string())];
    if !crit.certs.is_empty() {
        kv.push(("Certificaciones".into(), list_to_sentence_es(&crit.certs)));
    }
    sec.drop_uniform(&["Faltan"]);
    kv.extend(
        sec.drop_uniform(&["Certificación", "Cursos que faltan"])
            .into_iter()
            .map(|(k, v)| (if k == "Cursos que faltan" { "Curso que falta".to_owned() } else { k }, v)),
    );
    if !crit.from.is_empty() {
        kv.push(("Último curso desde".into(), date_es(&crit.from)));
    }
    Ok(Body::Sheets(vec![Sheet {
        heading: "Candidatos a certificación".into(),
        sub: format!("{} candidatos", list.len()),
        kv,
        sections: vec![sec],
        ..Default::default()
    }]))
}

fn graduation_candidates(ctx: &mut Ctx) -> R {
    cert_scope(ctx);
    let list = progress(ctx.conn, "p.graduation_date IS NULL AND p.left_count < 1", &[])?;
    if list.is_empty() {
        return Ok(ctx
            .empty("Ningún estudiante completó todos los cursos de una certificación sin tener fecha de graduación."));
    }
    let mut sec = Section::new(
        "",
        vec![
            col("Estudiante", "", ""),
            col("Compañía", "", "22%"),
            col("Certificación", "", "26%"),
            col("Cursos", "num", "9%"),
            col("Promedio", "num", "10%"),
        ],
    );
    for p in &list {
        sec.rows.push(vec![
            p.name.clone(),
            p.company.clone(),
            p.cert_label(),
            format!("{} de {}", p.completed, p.total),
            p.average.map(|a| num(a.round())).unwrap_or_default(),
        ]);
    }
    Ok(Body::Sheets(vec![Sheet {
        heading: "Candidatos a graduación".into(),
        sub: format!("{} candidatos", list.len()),
        sections: vec![sec],
        note: "Completaron todos los cursos requeridos. Falta la fecha de graduación en la ficha del estudiante."
            .into(),
        ..Default::default()
    }]))
}

fn year_filter(p: &super::Params) -> Option<i64> {
    p.int("year")
}

fn graduates(ctx: &mut Ctx) -> R {
    cert_scope(ctx);
    let year = year_filter(ctx.p);
    let list =
        progress(ctx.conn, "p.graduation_date IS NOT NULL AND (?1 IS NULL OR p.graduation_year = ?1)", &[&year])?;
    if list.is_empty() {
        return Ok(ctx.empty(match year {
            Some(y) => format!("No hay graduados en {y}."),
            None => "No hay graduados.".into(),
        }));
    }
    let mut sec = Section::new(
        "",
        vec![
            col("Graduación", "", "12%"),
            col("Estudiante", "", ""),
            col("Compañía", "", "22%"),
            col("Certificación", "", "26%"),
            col("Promedio", "num", "10%"),
        ],
    );
    for p in &list {
        sec.rows.push(vec![
            date_short(&p.graduation),
            p.name.clone(),
            p.company.clone(),
            p.cert_label(),
            p.average.map(|a| num(a.round())).unwrap_or_default(),
        ]);
    }
    let kv = sec.drop_uniform(&["Graduación", "Certificación"]);
    Ok(Body::Sheets(vec![Sheet {
        kv,
        heading: "Estudiantes graduados".into(),
        sub: match year {
            Some(y) => format!("{y} · {} graduados", list.len()),
            None => format!("{} graduados", list.len()),
        },
        sections: vec![sec],
        ..Default::default()
    }]))
}

fn graduates_by_year_affiliate(ctx: &mut Ctx) -> R {
    cert_scope(ctx);
    let list = progress(ctx.conn, "p.graduation_date IS NOT NULL", &[])?;
    if list.is_empty() {
        return Ok(ctx.empty("No hay graduados."));
    }
    let mut years: Vec<String> = list.iter().map(|p| p.graduation[..4].to_owned()).collect();
    years.sort();
    years.dedup();
    years.reverse();
    let mut sections = Vec::new();
    for y in years {
        let in_year: Vec<&Prog> = list.iter().filter(|p| p.graduation.starts_with(&y)).collect();
        let mut sec = Section::new(
            format!("{y} · {} graduados", in_year.len()),
            vec![
                col("Afiliado", "", "26%"),
                col("Estudiante", "", ""),
                col("Certificación", "", "28%"),
                col("Graduación", "", "12%"),
            ],
        );
        let mut sorted = in_year.clone();
        sorted.sort_by(|a, b| aff_or(&a.company).cmp(&aff_or(&b.company)).then(a.name.cmp(&b.name)));
        for p in sorted {
            sec.rows.push(vec![aff_or(&p.company), p.name.clone(), p.cert_label(), date_short(&p.graduation)]);
        }
        sections.push(sec);
    }
    Ok(Body::Sheets(vec![Sheet {
        heading: "Graduados por año y afiliado".into(),
        sub: format!("{} graduados", list.len()),
        sections,
        ..Default::default()
    }]))
}

fn aff_or(c: &str) -> String {
    if c.trim().is_empty() {
        "Sin afiliado".into()
    } else {
        c.to_owned()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Year reports (BR-RPT-02, BR-RPT-03, BR-RPT-11: years come from the data)
// ---------------------------------------------------------------------------------------------------------------

/// Years that have course, seminar or short-course dates, latest first.
pub fn data_years(conn: &Connection) -> rusqlite::Result<Vec<i64>> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT CAST(substr(date, 1, 4) AS INTEGER) AS y FROM (
            SELECT date FROM calendar_course_dates UNION ALL SELECT date FROM calendar_seminar WHERE date IS NOT NULL
            UNION ALL SELECT date FROM calendar_short_course_dates)
          ORDER BY y DESC",
    )?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

/// `?year=`, else the latest year with data up to the current year.
pub fn report_year(conn: &Connection, p: &super::Params) -> rusqlite::Result<i64> {
    if let Some(y) = p.int("year") {
        return Ok(y);
    }
    let now: i64 = crate::clock::now_text()[..4].parse().unwrap_or(2026);
    Ok(data_years(conn)?.into_iter().find(|y| *y <= now).unwrap_or(now))
}

/// Per affiliate and offering in a year: enrollments (each status its own count, D-13) and revenue by payer.
pub struct YearRow {
    pub affiliate: String,
    pub offering: String,
    pub count: i64,
    pub active: i64,
    pub dropped: i64,
    pub company: i64,
    pub individual: i64,
}

pub fn by_year_affiliate(conn: &Connection, kind: Kind, year: i64) -> rusqlite::Result<Vec<YearRow>> {
    let sql = match kind {
        Kind::Course => {
            "SELECT COALESCE(a.socio, 'Sin afiliado'), l.course, COUNT(*),
                    SUM(lower(l.status) = 'activo'), SUM(lower(l.status) = 'baja'),
                    SUM(CASE WHEN l.costeado_por = 'COMPAÑIA' THEN l.pago ELSE 0 END),
                    SUM(CASE WHEN l.costeado_por = 'INDIVIDUAL' THEN l.pago ELSE 0 END)
               FROM v_enrollments_course_lines l JOIN students s ON s.uuid = l.student_uuid
               LEFT JOIN affiliates a ON a.uuid = s.member_uuid
              WHERE substr(l.course_date, 1, 4) = ?1 AND lower(l.status) IN ('activo', 'baja') AND l.course_status <> 'Cancelado'
              GROUP BY 1, 2 ORDER BY 1 = 'Sin afiliado', 1, 2"
        }
        Kind::ShortCourse => {
            "SELECT COALESCE(a.socio, 'Sin afiliado'), o.short_course, COUNT(*),
                    SUM(COALESCE(e.status, '') <> 'Canceló'), SUM(COALESCE(e.status, '') = 'Canceló'),
                    SUM(CASE WHEN e.costeado_por = 'COMPAÑIA' THEN e.pago ELSE 0 END),
                    SUM(CASE WHEN e.costeado_por = 'INDIVIDUAL' THEN e.pago ELSE 0 END)
               FROM enrollments_short_course e JOIN short_courses o ON o.uuid = e.short_course_uuid
               JOIN students s ON s.uuid = e.student_uuid LEFT JOIN affiliates a ON a.uuid = s.member_uuid
              WHERE substr((SELECT MIN(d.date) FROM calendar_short_course_dates d
                             WHERE d.calendar_short_course_uuid = e.short_course_calendar_uuid), 1, 4) = ?1
                AND (SELECT c.status FROM calendar_short_course c WHERE c.uuid = e.short_course_calendar_uuid) <> 'Cancelado'
              GROUP BY 1, 2 ORDER BY 1 = 'Sin afiliado', 1, 2"
        }
        Kind::Seminar => {
            "SELECT COALESCE(a.socio, 'Sin afiliado'), o.seminar, COUNT(*),
                    SUM(COALESCE(e.status, '') <> 'Canceló'), SUM(COALESCE(e.status, '') = 'Canceló'),
                    SUM(CASE WHEN e.costeado_por = 'COMPAÑIA' THEN e.pago ELSE 0 END),
                    SUM(CASE WHEN e.costeado_por = 'INDIVIDUAL' THEN e.pago ELSE 0 END)
               FROM enrollments_seminars e JOIN seminars o ON o.uuid = e.seminar_uuid
               JOIN calendar_seminar c ON c.uuid = e.seminar_calendar_uuid
               JOIN students s ON s.uuid = e.student_uuid LEFT JOIN affiliates a ON a.uuid = s.member_uuid
              WHERE substr(c.date, 1, 4) = ?1 AND c.status <> 'Cancelado'
              GROUP BY 1, 2 ORDER BY 1 = 'Sin afiliado', 1, 2"
        }
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([year.to_string()], |r| {
        Ok(YearRow {
            affiliate: r.get(0)?,
            offering: r.get(1)?,
            count: r.get(2)?,
            active: r.get(3)?,
            dropped: r.get(4)?,
            company: r.get(5)?,
            individual: r.get(6)?,
        })
    })?;
    rows.collect()
}

fn year_report(ctx: &mut Ctx, kind: Kind, heading: &str) -> R {
    cert_scope(ctx);
    let year = report_year(ctx.conn, ctx.p)?;
    ctx.scope_label = year.to_string();
    let rows = by_year_affiliate(ctx.conn, kind, year)?;
    if rows.is_empty() {
        return Ok(ctx.empty(format!("No hay matrículas de {} en {year}.", kind.label().to_lowercase())));
    }
    let dropped_label = if kind == Kind::Course { "Bajas" } else { "Canceló" };
    let mut sections = Vec::new();
    let mut groups: Vec<(String, Vec<&YearRow>)> = Vec::new();
    for r in &rows {
        match groups.iter_mut().find(|g| g.0 == r.affiliate) {
            Some(g) => g.1.push(r),
            None => groups.push((r.affiliate.clone(), vec![r])),
        }
    }
    let (mut gc, mut ga, mut gd, mut g1, mut g2) = (0, 0, 0, 0, 0);
    for (aff, list) in groups {
        let mut sec = Section::new(
            aff,
            vec![
                col("Curso", "", ""),
                col("Matrículas", "num", "11%"),
                col("Activas", "num", "9%"),
                col(dropped_label, "num", "9%"),
                col("Pagó compañía", "money", "13%"),
                col("Pagó individuo", "money", "13%"),
                col("Ingresos", "money", "12%"),
            ],
        );
        let (mut c, mut a, mut d, mut m1, mut m2) = (0, 0, 0, 0, 0);
        for r in list {
            c += r.count;
            a += r.active;
            d += r.dropped;
            m1 += r.company;
            m2 += r.individual;
            sec.rows.push(vec![
                r.offering.clone(),
                r.count.to_string(),
                r.active.to_string(),
                r.dropped.to_string(),
                usd(r.company),
                usd(r.individual),
                usd(r.company + r.individual),
            ]);
        }
        sec.total =
            Some(vec!["Total".into(), c.to_string(), a.to_string(), d.to_string(), usd(m1), usd(m2), usd(m1 + m2)]);
        (gc, ga, gd, g1, g2) = (gc + c, ga + a, gd + d, g1 + m1, g2 + m2);
        sections.push(sec);
    }
    Ok(Body::Sheets(vec![Sheet {
        heading: heading.into(),
        sub: year.to_string(),
        kv: vec![
            ("Matrículas".into(), format!("{gc} ({ga} activas, {gd} {})", dropped_label.to_lowercase())),
            ("Ingresos".into(), format!("{} ({} de compañías, {} de individuos)", usd(g1 + g2), usd(g1), usd(g2))),
        ],
        sections,
        note: "Ingresos: pagos recibidos según quién paga la matrícula.".into(),
        ..Default::default()
    }]))
}

fn courses_by_year_affiliate(ctx: &mut Ctx) -> R {
    year_report(ctx, Kind::Course, "Cursos especializados por año y afiliado")
}

fn short_by_year_affiliate(ctx: &mut Ctx) -> R {
    year_report(ctx, Kind::ShortCourse, "Cursos cortos por año y afiliado")
}

fn students_and_graduates_by_year(ctx: &mut Ctx) -> R {
    cert_scope(ctx);
    let mut stmt = ctx.conn.prepare(
        "SELECT substr(l.course_date, 1, 4) AS y, COALESCE(a.socio, 'Sin afiliado') AS aff, COUNT(DISTINCT l.student_uuid),
                (SELECT COUNT(*) FROM student_certifications sc JOIN students s2 ON s2.uuid = sc.student_uuid
                  WHERE substr(sc.graduation_date, 1, 4) = substr(l.course_date, 1, 4)
                    AND COALESCE((SELECT socio FROM affiliates WHERE uuid = s2.member_uuid), 'Sin afiliado') = COALESCE(a.socio, 'Sin afiliado'))
           FROM v_enrollments_course_lines l JOIN students s ON s.uuid = l.student_uuid
           LEFT JOIN affiliates a ON a.uuid = s.member_uuid
          WHERE l.course_date IS NOT NULL AND lower(l.status) <> 'baja' AND l.course_status IN ('Confirmado', 'Completado')
          GROUP BY y, aff ORDER BY y DESC, aff = 'Sin afiliado', aff",
    )?;
    let rows: Vec<(String, String, i64, i64)> =
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
    if rows.is_empty() {
        return Ok(ctx.empty("No hay matrículas de cursos."));
    }
    let mut sections: Vec<Section> = Vec::new();
    for (y, aff, n, g) in rows {
        if sections.last().is_none_or(|s| !s.title.starts_with(&y)) {
            sections.push(Section::new(
                y.clone(),
                vec![col("Afiliado", "", ""), col("Estudiantes", "num", "16%"), col("Graduados", "num", "16%")],
            ));
        }
        let sec = sections.last_mut().expect("pushed");
        sec.rows.push(vec![aff, n.to_string(), g.to_string()]);
    }
    for sec in &mut sections {
        let n: i64 = sec.rows.iter().map(|r| r[1].parse::<i64>().unwrap_or(0)).sum();
        let g: i64 = sec.rows.iter().map(|r| r[2].parse::<i64>().unwrap_or(0)).sum();
        sec.total = Some(vec!["Total".into(), n.to_string(), g.to_string()]);
    }
    Ok(Body::Sheets(vec![Sheet {
        heading: "Estudiantes y graduados por año y afiliado".into(),
        sub: "Cursos especializados".into(),
        sections,
        note: "Estudiantes: personas distintas con un curso confirmado o completado en el año. Graduados: fecha de graduación en el año.".into(),
        ..Default::default()
    }]))
}

/// OP-CRT-03 (AP-10): the certificate of one graduated student certification, or of every graduate of `?year=`.
/// Not graduated (BR-CRT-04): the empty page, never a certificate.
fn graduation_certificate(ctx: &mut Ctx) -> R {
    cert_scope(ctx);
    let list = match ctx.p.get("student_certification") {
        Some(sc) => {
            let l = progress(ctx.conn, "p.uuid = ?1", &[&sc])?;
            if let Some(p) = l.first() {
                ctx.scope_label = format!("{} · {}", p.name, p.cert_label());
                ctx.back = (format!("/students/{}", p.student), p.name.clone());
                if p.graduation.is_empty() {
                    return Ok(ctx.empty(format!(
                        "{} no tiene fecha de graduación en {}. El certificado sale cuando la ficha tiene la fecha.",
                        p.name,
                        p.cert_label()
                    )));
                }
            }
            l
        }
        None => {
            let year = match year_filter(ctx.p) {
                Some(y) => Some(y),
                None => ctx.conn.query_row(
                    "SELECT MAX(graduation_year) FROM v_student_certification_progress",
                    [],
                    |r| r.get(0),
                )?,
            };
            if let Some(y) = year {
                ctx.scope_label = format!("Graduados de {y}");
            }
            progress(ctx.conn, "p.graduation_date IS NOT NULL AND p.graduation_year = ?1", &[&year])?
        }
    };
    if list.is_empty() {
        return Ok(ctx.empty("No hay graduados con este filtro."));
    }
    let o = org(ctx.conn, "school")?;
    let body = texts::body(ctx.conn, "mbs.graduation_certificate")?;
    let place = if o.city.is_empty() { String::new() } else { format!("{}, ", o.city) };
    let pages = list
        .iter()
        .map(|p| {
            let v = HashMap::from([
                ("nombre".to_owned(), tv(&p.name)),
                ("numero_estudiante".to_owned(), tv(&p.student_no)),
                ("compania".to_owned(), tv(&p.company)),
                ("certificacion".to_owned(), tv(p.cert_label())),
                ("fecha_graduacion".to_owned(), tv(&p.graduation)),
                ("creditos".to_owned(), tv(num(p.credits))),
            ]);
            let mut pg = letter_page("school", &body, &v, &o, false, true);
            pg.bottom = format!("{place}{}", date_es(&p.graduation));
            pg
        })
        .collect();
    Ok(letters("cert", &o, pages))
}
