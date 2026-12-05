//! OP-RPT-04 exports (AP-10): `/exports/accounting.csv` (BR-RPT-12, D-16) and `/exports/csbs.csv` (BR-RPT-06, D-25).
//! The grades workbook (`/exports/grades.xlsx`, OP-ENR-06) is in `school::routes::offerings_enrollments`.
//!
//! CSV: UTF-8 with a byte order mark (Excel opens the accents right), comma separator, CRLF line ends, every field
//! quoted when it holds a comma, quote or line break.

use crate::auth::RequireStaff;
use crate::error::AppError;
use crate::print::{convention, text, Params};
use crate::AppState;
use axum::extract::{RawQuery, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use rusqlite::Connection;

pub fn routes() -> Router<AppState> {
    Router::new().route("/exports/accounting.csv", get(accounting)).route("/exports/csbs.csv", get(csbs))
}

fn field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

/// Rows to CSV text (with the byte order mark).
pub fn to_csv(rows: &[Vec<String>]) -> String {
    let mut out = String::from("\u{feff}");
    for r in rows {
        out.push_str(&r.iter().map(|f| field(f)).collect::<Vec<_>>().join(","));
        out.push_str("\r\n");
    }
    out
}

/// "Convención Demo 2027" -> "convencion-demo-2027".
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'ä' => 'a',
            'é' | 'è' | 'ë' => 'e',
            'í' | 'ì' | 'ï' => 'i',
            'ó' | 'ò' | 'ö' => 'o',
            'ú' | 'ù' | 'ü' => 'u',
            'ñ' => 'n',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

fn csv_response(name: &str, body: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\"")),
        ],
        body,
    )
        .into_response()
}

/// An event item column of the accounting export.
pub struct ItemCol {
    pub uuid: String,
    pub label: String,
}

/// BR-RPT-12 (changed): one row per registration, sorted by number; for each picked event item two columns,
/// tickets and total; a plan-item flag puts the plan's own items in or leaves them out; the last row sums every
/// column (the source summed at most 10). A plan item counts at its stored price times tickets (the plan price
/// covers it on the registration). No-charge lines count 0.
///
/// Returns the rows (header first, total last) or `None` when the event does not exist.
/// (event name, CSV rows).
pub type Export = (String, Vec<Vec<String>>);

pub fn accounting_rows(conn: &Connection, p: &Params) -> Result<Option<Export>, AppError> {
    let Some(ev) = convention::event(conn, p.get("event"))? else { return Ok(None) };
    let picked = p.all("items");
    let with_plan = p.flag("plan_items", true);
    let mut stmt = conn.prepare(
        "SELECT uuid, name, type, COALESCE(date_start, '') FROM event_items WHERE event_uuid = ?1
          ORDER BY sort_order, date_start, name",
    )?;
    let cols: Vec<ItemCol> = stmt
        .query_map([&ev.uuid], |r| {
            let (u, n, t, d): (String, String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
            Ok(ItemCol { uuid: u, label: format!("{t} {n} {}", text::date_short(&d)) })
        })?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|c| picked.is_empty() || picked.contains(&c.uuid))
        .collect();

    let mut head = vec!["Registro".to_owned(), "Nombre".into(), "Compañía".into(), "Plan".into(), "Pagado por".into()];
    for c in &cols {
        head.push(format!("{} · boletos", c.label));
        head.push(format!("{} · total", c.label));
    }
    head.push("Total".into());

    let mut stmt = conn.prepare(
        "SELECT r.uuid, r.registration_number, TRIM(COALESCE(p.name_first, '') || ' ' || COALESCE(p.name_last, '')),
                COALESCE(p.company, ''), COALESCE(pk.name, ''), COALESCE(r.costeado_por, '')
           FROM registration r JOIN people p ON p.uuid = r.person_uuid
           LEFT JOIN packages pk ON pk.uuid = r.package_uuid
          WHERE r.event_uuid = ?1 ORDER BY r.registration_number",
    )?;
    type Reg = (String, i64, String, String, String, String);
    let regs: Vec<Reg> = stmt
        .query_map([&ev.uuid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
        .collect::<Result<_, _>>()?;
    let mut stmt = conn.prepare(
        "SELECT ri.event_item_uuid, ri.ticket_qty,
                CASE WHEN ri.no_charge = 1 THEN 0 ELSE ri.price * ri.ticket_qty END,
                ri.package_item_uuid IS NOT NULL
           FROM registration_items ri WHERE ri.registration_uuid = ?1",
    )?;

    let mut rows = vec![head];
    let mut sums = vec![0i64; cols.len() * 2 + 1];
    for (uuid, number, name, company, plan, payer) in regs {
        let lines: Vec<(String, i64, i64, bool)> = stmt
            .query_map([&uuid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? == 1)))?
            .collect::<Result<_, _>>()?;
        let lines: Vec<_> = lines.into_iter().filter(|l| with_plan || !l.3).collect();
        let mut cells = Vec::new();
        let mut any = false;
        let mut row_total = 0;
        for (i, c) in cols.iter().enumerate() {
            let (tickets, total) = lines.iter().filter(|l| l.0 == c.uuid).fold((0, 0), |(a, b), l| (a + l.1, b + l.2));
            any |= tickets > 0;
            sums[i * 2] += tickets;
            sums[i * 2 + 1] += total;
            row_total += total;
            cells.push(if tickets > 0 { tickets.to_string() } else { String::new() });
            cells.push(if tickets > 0 { text::csv_money(total) } else { String::new() });
        }
        if !any {
            continue;
        }
        let last = sums.len() - 1;
        sums[last] += row_total;
        let mut row = vec![number.to_string(), name, company, plan, payer];
        row.extend(cells);
        row.push(text::csv_money(row_total));
        rows.push(row);
    }
    let mut total =
        vec!["Total".to_owned(), format!("{} registros", rows.len() - 1), String::new(), String::new(), String::new()];
    for (i, s) in sums.iter().enumerate() {
        total.push(if i % 2 == 0 && i != sums.len() - 1 { s.to_string() } else { text::csv_money(*s) });
    }
    rows.push(total);
    Ok(Some((ev.name, rows)))
}

async fn accounting(
    State(state): State<AppState>,
    _staff: RequireStaff,
    RawQuery(q): RawQuery,
) -> Result<Response, AppError> {
    let p = Params::parse(q.as_deref());
    let conn = state.db();
    let (event, rows) = accounting_rows(&conn, &p)?.ok_or(AppError::NotFound)?;
    Ok(csv_response(&format!("contabilidad-{}.csv", slug(&event)), to_csv(&rows)))
}

/// BR-RPT-06 / D-25: one row per short-course enrollment (not cancelled) of `?calendar=` (all dates when absent).
/// The constant columns come from `app_settings` (`csbs.*`).
pub fn csbs_rows(conn: &Connection, calendar: Option<&str>) -> Result<Vec<Vec<String>>, AppError> {
    let get = |k: &str| crate::db::setting(conn, k).map(|v| v.unwrap_or_default());
    let (state, provider, course, begin, postal) = (
        get("csbs.state_abbr")?,
        get("csbs.provider_id")?,
        get("csbs.course_id")?,
        get("csbs.begin_time")?,
        get("csbs.postal_code")?,
    );
    let mut stmt = conn.prepare(
        "SELECT s.nombre, COALESCE(s.nmls, ''),
                (SELECT MIN(d.date) FROM calendar_short_course_dates d WHERE d.calendar_short_course_uuid = e.short_course_calendar_uuid),
                (SELECT MAX(d.date) FROM calendar_short_course_dates d WHERE d.calendar_short_course_uuid = e.short_course_calendar_uuid),
                o.short_course
           FROM enrollments_short_course e JOIN students s ON s.uuid = e.student_uuid
           JOIN short_courses o ON o.uuid = e.short_course_uuid
          WHERE (?1 IS NULL OR e.short_course_calendar_uuid = ?1) AND COALESCE(e.status, '') <> 'Canceló'
          ORDER BY 3, s.nombre",
    )?;
    let mut rows = vec![vec![
        "State".to_owned(),
        "Provider ID".into(),
        "Course ID".into(),
        "Offering Start Date".into(),
        "Offering End Date".into(),
        "Begin Time".into(),
        "Postal Code".into(),
        "NMLS ID".into(),
        "Student Name".into(),
        "Course Title".into(),
    ]];
    let us = |d: Option<String>| {
        d.and_then(|d| chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok())
            .map(|d| d.format("%m/%d/%Y").to_string())
            .unwrap_or_default()
    };
    let data = stmt.query_map([calendar], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?, r.get(3)?, r.get::<_, String>(4)?))
    })?;
    for x in data {
        let (name, nmls, first, last, title): (String, String, Option<String>, Option<String>, String) = x?;
        rows.push(vec![
            state.clone(),
            provider.clone(),
            course.clone(),
            us(first),
            us(last),
            begin.clone(),
            postal.clone(),
            nmls,
            name,
            title,
        ]);
    }
    Ok(rows)
}

async fn csbs(
    State(state): State<AppState>,
    _staff: RequireStaff,
    RawQuery(q): RawQuery,
) -> Result<Response, AppError> {
    let p = Params::parse(q.as_deref());
    let conn = state.db();
    let cal = p.get("calendar");
    let name = match cal {
        Some(c) => {
            let first: Option<String> = conn.query_row(
                "SELECT MIN(date) FROM calendar_short_course_dates WHERE calendar_short_course_uuid = ?1",
                [c],
                |r| r.get(0),
            )?;
            format!("csbs-{}.csv", first.unwrap_or_else(|| "sin-fecha".into()))
        }
        None => "csbs.csv".into(),
    };
    Ok(csv_response(&name, to_csv(&csbs_rows(&conn, cal)?)))
}
