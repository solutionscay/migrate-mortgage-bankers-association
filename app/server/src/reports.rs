//! UI-23 Reportes administrativos (OP-RPT-03, the 8 kept reports of `05_api_design_appendix.md` §2) and UI-24 Panel de
//! matrículas (OP-RPT-05). AP-10: both roles. Criteria live in the query string (D-33); years come from the data
//! (BR-RPT-11). Counts show each status on its own (D-13, BR-RPT-02); revenue is the payments by payer (BR-RPT-03).

use crate::auth::{RequireStaff, Shell};
use crate::error::AppError;
use crate::print::school::{self as ps, CandidateCriteria};
use crate::print::text::{date_short, list_to_sentence_es, num, usd};
use crate::print::{query, Params};
use crate::school::Kind;
use crate::web::{render_page, Page};
use crate::AppState;
use askama::Template;
use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Html;
use axum::routing::get;
use axum::Router;
use rusqlite::Connection;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/reports", get(reports_home))
        .route("/reports/{code}", get(report))
        .route("/dashboard/enrollments", get(dashboard))
}

/// A criterion of a report's form.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Crit {
    Certs,
    Left,
    From,
    Year,
    YearRange,
}

pub struct ReportDef {
    pub code: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    pub crits: &'static [Crit],
    /// The print page that shows the same result, if any.
    pub print: Option<&'static str>,
    pub help: &'static str,
}

/// The 8 kept reports (05 appendix §2). The retired ones have no route (D-17, D-22).
pub static REPORTS: &[ReportDef] = &[
    ReportDef {
        code: "stu-certification-candidates",
        title: "Candidatos a certificación",
        group: "Estudiantes",
        crits: &[Crit::Certs, Crit::Left, Crit::From],
        print: Some("candidatos-para-certificacion"),
        help: "Estudiantes sin graduar a quienes les faltan exactamente los cursos indicados.",
    },
    ReportDef {
        code: "stu-graduados",
        title: "Graduados",
        group: "Estudiantes",
        crits: &[Crit::Year],
        print: Some("estudiantes-graduados"),
        help: "Estudiantes con fecha de graduación en el año.",
    },
    ReportDef {
        code: "students-graduate-history",
        title: "Historial de graduados",
        group: "Estudiantes",
        crits: &[],
        print: Some("graduados-por-ano-y-afiliado"),
        help: "Todas las graduaciones, de la más reciente a la más antigua.",
    },
    ReportDef {
        code: "stu-graduados-por-ano",
        title: "Graduados por año",
        group: "Estudiantes",
        crits: &[],
        print: None,
        help: "Graduados de cada año por certificación.",
    },
    ReportDef {
        code: "ce-ingresos-por-curso-yafiliado",
        title: "Ingresos por curso y afiliado",
        group: "Cursos especializados",
        crits: &[Crit::Year],
        print: Some("cursos-especializados-por-ano-y-afiliado"),
        help: "Matrículas activas y bajas, e ingresos según quién paga.",
    },
    ReportDef {
        code: "ce-comparar-cursos-por-ano",
        title: "Comparar cursos por año",
        group: "Cursos especializados",
        crits: &[Crit::YearRange],
        print: None,
        help: "Matrículas de cada curso en cada año, activas y bajas.",
    },
    ReportDef {
        code: "ce-total-matriculas-por-ano",
        title: "Total de matrículas por año",
        group: "Cursos especializados",
        crits: &[Crit::YearRange],
        print: None,
        help: "Matrículas, bajas e ingresos de cada año.",
    },
    ReportDef {
        code: "cc-ingresos-por-curso-yafiliado",
        title: "Ingresos por curso y afiliado",
        group: "Cursos cortos",
        crits: &[Crit::Year],
        print: Some("cursos-cortos-por-ano-y-afiliado"),
        help: "Matrículas y cancelaciones, e ingresos según quién paga.",
    },
];

/// A report result: columns (label, class), rows, an optional total row.
#[derive(Default)]
pub struct Result {
    pub cols: Vec<(String, &'static str)>,
    pub rows: Vec<Vec<String>>,
    pub total: Option<Vec<String>>,
    pub count: String,
    pub empty: String,
}

impl Result {
    fn class(&self, i: &usize) -> &'static str {
        self.cols.get(*i).map_or("", |c| c.1)
    }
    /// A text column (not the first) with one value on every row says nothing per row: it moves to the count line.
    fn drop_uniform(&mut self) {
        if self.rows.len() < 2 {
            return;
        }
        let mut i = 1;
        while i < self.cols.len() {
            let first = self.rows[0][i].clone();
            let text = matches!(self.cols[i].1, "" | "wrap" | "num");
            if text && !first.is_empty() && self.rows.iter().all(|r| r[i] == first) && self.total.is_none() {
                self.count.push_str(&format!(" · {}: {first}", self.cols[i].0.to_lowercase()));
                self.cols.remove(i);
                for r in &mut self.rows {
                    r.remove(i);
                }
            } else {
                i += 1;
            }
        }
    }
}

fn c(label: &str, class: &'static str) -> (String, &'static str) {
    (label.to_owned(), class)
}

/// The year range of `?from_year=` / `?to_year=`, default: the last five years with data up to this year.
fn year_range(years: &[i64], p: &Params) -> (i64, i64) {
    let now: i64 = crate::clock::now_text()[..4].parse().unwrap_or(2026);
    let max = years.iter().copied().filter(|y| *y <= now).max().unwrap_or(now);
    let min = years.iter().copied().min().unwrap_or(max);
    let to = p.int("to_year").unwrap_or(max);
    let from = p.int("from_year").unwrap_or((max - 4).max(min));
    (from.min(to), from.max(to))
}

pub fn run(conn: &Connection, code: &str, p: &Params) -> std::result::Result<Result, AppError> {
    let mut r = Result::default();
    match code {
        "stu-certification-candidates" => {
            let crit = CandidateCriteria::from_params(p);
            r.cols = vec![
                c("Estudiante", ""),
                c("Compañía", ""),
                c("Certificación", ""),
                c("Faltan", "num"),
                c("Cursos que faltan", "wrap"),
                c("Último curso", ""),
            ];
            for x in ps::candidates(conn, &crit)? {
                r.rows.push(vec![
                    x.name.clone(),
                    x.company.clone(),
                    x.cert_label(),
                    x.left.to_string(),
                    list_to_sentence_es(&ps::missing_courses(conn, &x.uuid)?),
                    date_short(&x.last_course),
                ]);
            }
            r.count = plural(r.rows.len(), "candidato", "candidatos");
            r.empty = format!(
                "Ningún estudiante sin graduar tiene {} {} por completar con estos criterios.",
                crit.left,
                if crit.left == 1 { "curso" } else { "cursos" }
            );
        }
        "stu-graduados" | "students-graduate-history" => {
            let year = if code == "stu-graduados" { p.int("year") } else { None };
            let list = ps::progress(
                conn,
                "p.graduation_date IS NOT NULL AND (?1 IS NULL OR p.graduation_year = ?1)",
                &[&year],
            )?;
            r.cols = vec![
                c("Graduación", ""),
                c("Estudiante", ""),
                c("Compañía", ""),
                c("Certificación", ""),
                c("Promedio", "num"),
                c("Créditos", "num"),
            ];
            let mut list = list;
            if code == "students-graduate-history" {
                list.sort_by(|a, b| b.graduation.cmp(&a.graduation).then(a.name.cmp(&b.name)));
            }
            for x in list {
                r.rows.push(vec![
                    date_short(&x.graduation),
                    x.name.clone(),
                    x.company.clone(),
                    x.cert_label(),
                    x.average.map(|a| num(a.round())).unwrap_or_default(),
                    num(x.credits),
                ]);
            }
            r.count = plural(r.rows.len(), "graduado", "graduados");
            r.empty = match year {
                Some(y) => format!("No hay graduados en {y}."),
                None => "No hay graduados.".into(),
            };
        }
        "stu-graduados-por-ano" => {
            let mut stmt = conn.prepare(
                "SELECT c.certification, COALESCE(c.description, c.certification) FROM certifications c ORDER BY c.certification",
            )?;
            let certs: Vec<(String, String)> =
                stmt.query_map([], |x| Ok((x.get(0)?, x.get(1)?)))?.collect::<std::result::Result<_, _>>()?;
            let mut stmt = conn.prepare(
                "SELECT p.graduation_year, c.certification, COUNT(*) FROM v_student_certification_progress p
                   JOIN certifications c ON c.uuid = p.certification_uuid
                  WHERE p.graduation_date IS NOT NULL GROUP BY 1, 2 ORDER BY 1 DESC",
            )?;
            let data: Vec<(i64, String, i64)> = stmt
                .query_map([], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?)))?
                .collect::<std::result::Result<_, _>>()?;
            r.cols = vec![c("Año", "")];
            r.cols.extend(certs.iter().map(|(code, name)| (format!("{name} ({code})"), "num")));
            r.cols.push(c("Total", "num"));
            let mut years: Vec<i64> = data.iter().map(|d| d.0).collect();
            years.dedup();
            let mut totals = vec![0i64; certs.len() + 1];
            for y in years {
                let mut row = vec![y.to_string()];
                let mut t = 0;
                for (i, (code, _)) in certs.iter().enumerate() {
                    let n = data.iter().find(|d| d.0 == y && &d.1 == code).map_or(0, |d| d.2);
                    t += n;
                    totals[i] += n;
                    row.push(n.to_string());
                }
                totals[certs.len()] += t;
                row.push(t.to_string());
                r.rows.push(row);
            }
            if !r.rows.is_empty() {
                let mut tot = vec!["Total".to_owned()];
                tot.extend(totals.iter().map(i64::to_string));
                r.total = Some(tot);
            }
            r.count = plural(r.rows.len(), "año", "años");
            r.empty = "No hay graduados.".into();
        }
        "ce-ingresos-por-curso-yafiliado" | "cc-ingresos-por-curso-yafiliado" => {
            let kind = if code.starts_with("ce") { Kind::Course } else { Kind::ShortCourse };
            let year = ps::report_year(conn, p)?;
            let dropped = if kind == Kind::Course { "Bajas" } else { "Canceló" };
            r.cols = vec![
                c("Afiliado", ""),
                c("Curso", ""),
                c("Matrículas", "num"),
                c("Activas", "num"),
                c(dropped, "num"),
                c("Pagó compañía", "money"),
                c("Pagó individuo", "money"),
                c("Ingresos", "money"),
            ];
            let rows = ps::by_year_affiliate(conn, kind, year)?;
            let mut t = [0i64; 5];
            for x in &rows {
                t[0] += x.count;
                t[1] += x.active;
                t[2] += x.dropped;
                t[3] += x.company;
                t[4] += x.individual;
                r.rows.push(vec![
                    x.affiliate.clone(),
                    x.offering.clone(),
                    x.count.to_string(),
                    x.active.to_string(),
                    x.dropped.to_string(),
                    usd(x.company),
                    usd(x.individual),
                    usd(x.company + x.individual),
                ]);
            }
            if !rows.is_empty() {
                r.total = Some(vec![
                    "Total".into(),
                    String::new(),
                    t[0].to_string(),
                    t[1].to_string(),
                    t[2].to_string(),
                    usd(t[3]),
                    usd(t[4]),
                    usd(t[3] + t[4]),
                ]);
            }
            r.count = format!("{year} · {}", plural(t[0] as usize, "matrícula", "matrículas"));
            r.empty = format!("No hay matrículas en {year}.");
        }
        "ce-comparar-cursos-por-ano" => {
            let years = ps::data_years(conn)?;
            let (from, to) = year_range(&years, p);
            let mut stmt = conn.prepare(
                "SELECT l.course, CAST(substr(l.course_date, 1, 4) AS INTEGER), COUNT(*), SUM(lower(l.status) = 'baja')
                   FROM v_enrollments_course_lines l
                  WHERE l.course_date IS NOT NULL AND lower(l.status) IN ('activo', 'baja') AND l.course_status <> 'Cancelado'
                    AND CAST(substr(l.course_date, 1, 4) AS INTEGER) BETWEEN ?1 AND ?2
                  GROUP BY 1, 2 ORDER BY 1",
            )?;
            let data: Vec<(String, i64, i64, i64)> = stmt
                .query_map([from, to], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?, x.get(3)?)))?
                .collect::<std::result::Result<_, _>>()?;
            r.cols = vec![c("Curso", "")];
            r.cols.extend((from..=to).map(|y| (y.to_string(), "num")));
            r.cols.push(c("Total", "num"));
            let mut courses: Vec<String> = data.iter().map(|d| d.0.clone()).collect();
            courses.dedup();
            let mut totals = vec![0i64; (to - from + 2) as usize];
            for course in courses {
                let mut row = vec![course.clone()];
                let mut t = 0;
                for (i, y) in (from..=to).enumerate() {
                    let cell = data.iter().find(|d| d.0 == course && d.1 == y);
                    let n = cell.map_or(0, |d| d.2);
                    t += n;
                    totals[i] += n;
                    row.push(match cell {
                        Some((_, _, n, b)) if *b > 0 => format!("{n} ({b} baja{})", if *b == 1 { "" } else { "s" }),
                        Some((_, _, n, _)) => n.to_string(),
                        None => "—".into(),
                    });
                }
                let last = totals.len() - 1;
                totals[last] += t;
                row.push(t.to_string());
                r.rows.push(row);
            }
            if !r.rows.is_empty() {
                let mut tot = vec!["Total".to_owned()];
                tot.extend(totals.iter().map(i64::to_string));
                r.total = Some(tot);
            }
            r.count = format!("{from}–{to} · {}", plural(r.rows.len(), "curso", "cursos"));
            r.empty = format!("No hay matrículas entre {from} y {to}.");
        }
        "ce-total-matriculas-por-ano" => {
            let years = ps::data_years(conn)?;
            let (from, to) = year_range(&years, p);
            let mut stmt = conn.prepare(
                "SELECT CAST(substr(l.course_date, 1, 4) AS INTEGER), COUNT(DISTINCT l.course_calendar_uuid), COUNT(*),
                        SUM(lower(l.status) = 'activo'), SUM(lower(l.status) = 'baja'), SUM(l.pago)
                   FROM v_enrollments_course_lines l
                  WHERE l.course_date IS NOT NULL AND lower(l.status) IN ('activo', 'baja') AND l.course_status <> 'Cancelado'
                    AND CAST(substr(l.course_date, 1, 4) AS INTEGER) BETWEEN ?1 AND ?2
                  GROUP BY 1 ORDER BY 1 DESC",
            )?;
            let data: Vec<(i64, i64, i64, i64, i64, i64)> = stmt
                .query_map([from, to], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?, x.get(3)?, x.get(4)?, x.get(5)?)))?
                .collect::<std::result::Result<_, _>>()?;
            r.cols = vec![
                c("Año", ""),
                c("Fechas de curso", "num"),
                c("Matrículas", "num"),
                c("Activas", "num"),
                c("Bajas", "num"),
                c("Ingresos", "money"),
            ];
            let mut t = [0i64; 5];
            for (y, cals, n, a, b, m) in &data {
                t[0] += cals;
                t[1] += n;
                t[2] += a;
                t[3] += b;
                t[4] += m;
                r.rows.push(vec![
                    y.to_string(),
                    cals.to_string(),
                    n.to_string(),
                    a.to_string(),
                    b.to_string(),
                    usd(*m),
                ]);
            }
            if !data.is_empty() {
                r.total = Some(vec![
                    "Total".into(),
                    t[0].to_string(),
                    t[1].to_string(),
                    t[2].to_string(),
                    t[3].to_string(),
                    usd(t[4]),
                ]);
            }
            r.count = format!("{from}–{to}");
            r.empty = format!("No hay matrículas entre {from} y {to}.");
        }
        _ => return Err(AppError::NotFound),
    }
    r.drop_uniform();
    Ok(r)
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

#[derive(Template)]
#[template(path = "reports/reports.html", blocks = ["content"])]
struct ReportsPage {
    shell: Shell,
    def: &'static ReportDef,
    result: Result,
    /// Criteria values for the form.
    certs: Vec<(String, String, bool)>,
    left: i64,
    from: String,
    year: i64,
    years: Vec<i64>,
    from_year: i64,
    to_year: i64,
    print_href: Option<String>,
}

impl ReportsPage {
    fn has(&self, c: Crit) -> bool {
        self.def.crits.contains(&c)
    }
    fn groups(&self) -> Vec<&'static str> {
        let mut g: Vec<&'static str> = REPORTS.iter().map(|r| r.group).collect();
        g.dedup();
        g
    }
    fn in_group(&self, g: &str) -> Vec<&'static ReportDef> {
        REPORTS.iter().filter(|r| r.group == g).collect()
    }
}

impl Page for ReportsPage {
    fn render_fragment(&self) -> askama::Result<String> {
        self.as_content().render()
    }
}

async fn reports_home(
    state: State<AppState>,
    staff: RequireStaff,
    headers: HeaderMap,
    q: RawQuery,
) -> std::result::Result<Html<String>, AppError> {
    report(state, staff, headers, Path(REPORTS[0].code.to_owned()), q).await
}

async fn report(
    State(state): State<AppState>,
    staff: RequireStaff,
    headers: HeaderMap,
    Path(code): Path<String>,
    RawQuery(q): RawQuery,
) -> std::result::Result<Html<String>, AppError> {
    let def = REPORTS.iter().find(|r| r.code == code).ok_or(AppError::NotFound)?;
    let p = Params::parse(q.as_deref());
    let page = {
        let conn = state.db();
        let result = run(&conn, def.code, &p)?;
        let picked = p.all("cert");
        let mut stmt = conn.prepare(
            "SELECT certification, COALESCE(description, certification) FROM certifications
              WHERE certification <> 'GMB' ORDER BY certification",
        )?;
        let certs = stmt
            .query_map([], |r| {
                let code: String = r.get(0)?;
                let name: String = r.get(1)?;
                Ok((code.clone(), format!("{name} ({code})"), picked.contains(&code)))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let years = ps::data_years(&conn)?;
        let (from_year, to_year) = year_range(&years, &p);
        let mut grad_years: Vec<i64> = {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT graduation_year FROM v_student_certification_progress WHERE graduation_year IS NOT NULL ORDER BY 1 DESC",
            )?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        let (years_for_select, year) = if def.code == "stu-graduados" {
            let y = p.int("year").unwrap_or(0);
            (std::mem::take(&mut grad_years), y)
        } else {
            (years.clone(), ps::report_year(&conn, &p)?)
        };
        let crit = CandidateCriteria::from_params(&p);
        PageBuild {
            print_href: def.print.map(|slug| format!("/print/school/{slug}{}", query(&p.0))),
            certs,
            left: crit.left,
            from: crit.from,
            year,
            years: years_for_select,
            from_year,
            to_year,
            result,
        }
    };
    let page = ReportsPage {
        shell: Shell::new(&staff.0, "escuela", "reportes"),
        def,
        result: page.result,
        certs: page.certs,
        left: page.left,
        from: page.from,
        year: page.year,
        years: page.years,
        from_year: page.from_year,
        to_year: page.to_year,
        print_href: page.print_href,
    };
    render_page(&headers, &page)
}

struct PageBuild {
    print_href: Option<String>,
    certs: Vec<(String, String, bool)>,
    left: i64,
    from: String,
    year: i64,
    years: Vec<i64>,
    from_year: i64,
    to_year: i64,
    result: Result,
}

// ---------------------------------------------------------------------------------------------------------------
// UI-24 Panel de matrículas (OP-RPT-05)
// ---------------------------------------------------------------------------------------------------------------

pub struct YearCounts {
    pub year: i64,
    pub course: i64,
    pub seminar: i64,
    pub short: i64,
    pub dropped: i64,
    pub company: i64,
    pub individual: i64,
}

impl YearCounts {
    pub fn total(&self) -> i64 {
        self.course + self.seminar + self.short
    }
    pub fn revenue(&self) -> i64 {
        self.company + self.individual
    }
}

/// Enrollments per year and type (course: ACTIVO and BAJA; seminar and short course: every status), drops
/// (BAJA, Canceló) and revenue by payer (BR-RPT-02, BR-RPT-03, D-13). Cancelled date rows do not count.
pub fn year_counts(conn: &Connection, from: i64, to: i64) -> rusqlite::Result<Vec<YearCounts>> {
    let mut stmt = conn.prepare(
        "WITH e AS (
           SELECT CAST(substr(l.course_date, 1, 4) AS INTEGER) AS y, 'c' AS k, lower(l.status) = 'baja' AS d,
                  l.costeado_por AS payer, l.pago AS pago
             FROM v_enrollments_course_lines l
            WHERE l.course_date IS NOT NULL AND lower(l.status) IN ('activo', 'baja') AND l.course_status <> 'Cancelado'
           UNION ALL
           SELECT CAST(substr(c.date, 1, 4) AS INTEGER), 's', COALESCE(x.status, '') = 'Canceló', x.costeado_por, x.pago
             FROM enrollments_seminars x JOIN calendar_seminar c ON c.uuid = x.seminar_calendar_uuid
            WHERE c.date IS NOT NULL AND c.status <> 'Cancelado'
           UNION ALL
           SELECT CAST(substr((SELECT MIN(d.date) FROM calendar_short_course_dates d
                                WHERE d.calendar_short_course_uuid = x.short_course_calendar_uuid), 1, 4) AS INTEGER),
                  'h', COALESCE(x.status, '') = 'Canceló', x.costeado_por, x.pago
             FROM enrollments_short_course x JOIN calendar_short_course c ON c.uuid = x.short_course_calendar_uuid
            WHERE c.status <> 'Cancelado')
         SELECT y, SUM(k = 'c'), SUM(k = 's'), SUM(k = 'h'), SUM(d),
                SUM(CASE WHEN payer = 'COMPAÑIA' THEN pago ELSE 0 END),
                SUM(CASE WHEN payer = 'INDIVIDUAL' THEN pago ELSE 0 END)
           FROM e WHERE y BETWEEN ?1 AND ?2 GROUP BY y ORDER BY y",
    )?;
    let rows = stmt.query_map([from, to], |r| {
        Ok(YearCounts {
            year: r.get(0)?,
            course: r.get(1)?,
            seminar: r.get(2)?,
            short: r.get(3)?,
            dropped: r.get(4)?,
            company: r.get(5)?,
            individual: r.get(6)?,
        })
    })?;
    rows.collect()
}

/// A bar of an inline SVG chart.
pub struct Bar {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
    pub label: String,
    pub value: String,
    pub dim: bool,
}

#[derive(Template)]
#[template(path = "reports/dashboard.html", blocks = ["pagebar", "content"])]
struct Dashboard {
    shell: Shell,
    years: Vec<i64>,
    from: i64,
    to: i64,
    rows: Vec<YearCounts>,
    total: i64,
    dropped: i64,
    company: i64,
    individual: i64,
    offered: i64,
    bars: Vec<Bar>,
    /// Grid lines: (y, label).
    grid: Vec<(i64, String)>,
    pay_bars: Vec<Bar>,
    /// Type split of the period: (label, count, percent width).
    types: Vec<(String, i64, i64)>,
}

impl Dashboard {
    fn usd(&self, c: impl std::borrow::Borrow<i64>) -> String {
        usd(*c.borrow())
    }
    fn pct(&self, n: impl std::borrow::Borrow<i64>) -> String {
        let n = *n.borrow();
        if self.total == 0 {
            "0 %".into()
        } else {
            format!("{} %", (n as f64 * 100.0 / self.total as f64).round())
        }
    }
    fn period(&self) -> String {
        if self.from == self.to {
            self.from.to_string()
        } else {
            format!("{}–{}", self.from, self.to)
        }
    }
}

impl Page for Dashboard {
    /// The content, then the pagebar out of band (it sits outside `#main`): one range for heading and tiles.
    fn render_fragment(&self) -> askama::Result<String> {
        Ok(self.as_content().render()? + &self.as_pagebar().render()?)
    }
}

async fn dashboard(
    State(state): State<AppState>,
    staff: RequireStaff,
    headers: HeaderMap,
    RawQuery(q): RawQuery,
) -> std::result::Result<Html<String>, AppError> {
    let p = Params::parse(q.as_deref());
    let page = {
        let conn = state.db();
        let mut years = ps::data_years(&conn)?;
        years.sort();
        let (from, to) = year_range(&years, &p);
        let rows = year_counts(&conn, from, to)?;
        let offered: i64 = conn.query_row(
            "SELECT (SELECT COUNT(*) FROM v_calendar_course_summary WHERE status <> 'Cancelado'
                       AND CAST(substr(first_date, 1, 4) AS INTEGER) BETWEEN ?1 AND ?2)
                  + (SELECT COUNT(*) FROM calendar_seminar WHERE status <> 'Cancelado'
                       AND CAST(substr(date, 1, 4) AS INTEGER) BETWEEN ?1 AND ?2)
                  + (SELECT COUNT(*) FROM v_calendar_short_course_summary WHERE status <> 'Cancelado'
                       AND CAST(substr(first_date, 1, 4) AS INTEGER) BETWEEN ?1 AND ?2)",
            [from, to],
            |r| r.get(0),
        )?;
        // Enrollments per year: 600 × 200 viewBox, bars from x = 44 to 590, base line at y = 160.
        let max = rows.iter().map(YearCounts::total).max().unwrap_or(0).max(1);
        let step = nice_step(max);
        let top = ((max + step - 1) / step) * step;
        let n = rows.len().max(1) as i64;
        let slot = 546 / n;
        let bw = (slot * 6 / 10).min(72);
        let bars = rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let h = r.total() * 140 / top;
                Bar {
                    x: 44 + slot * i as i64 + (slot - bw) / 2,
                    y: 160 - h,
                    w: bw,
                    h,
                    label: r.year.to_string(),
                    value: r.total().to_string(),
                    dim: i + 1 != rows.len(),
                }
            })
            .collect();
        let grid = (1..=top / step).map(|k| (160 - k * step * 140 / top, (k * step).to_string())).collect();
        let company: i64 = rows.iter().map(|r| r.company).sum();
        let individual: i64 = rows.iter().map(|r| r.individual).sum();
        let pmax = company.max(individual).max(1);
        let pay_bars = [("Compañía", company, false), ("Individual", individual, true)]
            .into_iter()
            .enumerate()
            .map(|(i, (l, v, dim))| Bar {
                x: 110,
                y: 22 + i as i64 * 46,
                w: (v * 270 / pmax).max(if v > 0 { 2 } else { 0 }),
                h: 26,
                label: l.to_owned(),
                value: usd(v),
                dim,
            })
            .collect();
        let total: i64 = rows.iter().map(YearCounts::total).sum();
        let t = total.max(1);
        let types = vec![
            ("Cursos especializados".to_owned(), rows.iter().map(|r| r.course).sum::<i64>()),
            ("Seminarios".to_owned(), rows.iter().map(|r| r.seminar).sum()),
            ("Cursos cortos".to_owned(), rows.iter().map(|r| r.short).sum()),
        ]
        .into_iter()
        .map(|(l, n)| (l, n, n * 100 / t))
        .collect();
        Dashboard {
            shell: Shell::new(&staff.0, "escuela", "panel-matriculas"),
            dropped: rows.iter().map(|r| r.dropped).sum(),
            total,
            company,
            individual,
            offered,
            bars,
            grid,
            pay_bars,
            types,
            years,
            from,
            to,
            rows,
        }
    };
    render_page(&headers, &page)
}

/// A round grid step for a chart whose largest value is `max` (1, 2 or 5 times a power of ten; 2 to 5 lines).
fn nice_step(max: i64) -> i64 {
    let mut p = 1;
    loop {
        for m in [1, 2, 5] {
            if max / (m * p) <= 4 {
                return m * p;
            }
        }
        p *= 10;
    }
}
