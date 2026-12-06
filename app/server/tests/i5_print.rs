//! I5 print, reports and exports: T-07-17 (OP-RPT-01..04), T-07-19 (BR-RPT-08), T-05-18 (exports keep the list
//! filter), T-08-14 (anonymous print and export URLs), the gates of issue #7 (BR-RPT-01, BR-RPT-07, BR-RPT-10,
//! BR-RPT-12, OP-CRT-03, D-18) and the smoke test of every print route of `05_api_design_appendix.md` §1.

#[path = "autosave_support.rs"]
mod support;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use mba_server::print::text::{format_date_es_long, list_to_sentence_es};
use support::{body, location, App, Who};

const EMPTY: &str = "No hay registros para imprimir";

fn one(app: &App, sql: &str) -> String {
    app.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn event(app: &App, name: &str) -> String {
    one(app, &format!("SELECT uuid FROM events WHERE name = '{name}'"))
}

async fn page(app: &App, who: &Who, path: &str) -> (StatusCode, String) {
    let res = app.get(path, Some(who)).await;
    let status = res.status();
    (status, body(res).await)
}

async fn bytes(app: &App, who: &Who, path: &str) -> (StatusCode, Vec<u8>) {
    use http_body_util::BodyExt;
    let res = app.get(path, Some(who)).await;
    (res.status(), res.into_body().collect().await.unwrap().to_bytes().to_vec())
}

/// CSV rows (quoted fields may hold commas).
fn csv(b: &[u8]) -> Vec<Vec<String>> {
    let text = String::from_utf8(b.to_vec()).unwrap();
    let text = text.trim_start_matches('\u{feff}');
    text.lines()
        .map(|l| {
            let (mut out, mut cur, mut quoted) = (Vec::new(), String::new(), false);
            let mut chars = l.chars().peekable();
            while let Some(c) = chars.next() {
                match c {
                    '"' if quoted && chars.peek() == Some(&'"') => {
                        cur.push('"');
                        chars.next();
                    }
                    '"' => quoted = !quoted,
                    ',' if !quoted => out.push(std::mem::take(&mut cur)),
                    c => cur.push(c),
                }
            }
            out.push(cur);
            out
        })
        .collect()
}

/// "37 etiquetas" from the frame's count line.
fn label_count(html: &str) -> usize {
    let i = html.find(" etiqueta").expect("label count");
    html[..i].rsplit(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap()
}

// --- Smoke: every print route of the appendix ------------------------------------------------------------------

/// Every route of `05_api_design_appendix.md` §1 is served, and renders on the demo seed or shows the empty page.
#[tokio::test]
async fn every_print_route_renders_on_the_demo_seed() {
    let appendix =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../migration/05_api_design_appendix.md"))
            .unwrap();
    let listed: Vec<String> = appendix
        .lines()
        .filter_map(|l| l.strip_prefix("| `/print/"))
        .map(|l| format!("/print/{}", &l[..l.find('`').unwrap()]))
        .collect();
    let served = mba_server::print::all_routes();
    assert_eq!(listed.len(), 72);
    assert_eq!(served.iter().filter(|r| r.starts_with("/print/convention/")).count(), 25);
    assert_eq!(served.iter().filter(|r| r.starts_with("/print/school/")).count(), 47);
    assert_eq!(listed, served, "the registry follows the appendix, in its order");

    let app = App::new();
    let staff = app.staff().await;
    let mut with_data = 0;
    for r in &served {
        let (status, html) = page(&app, &staff, r).await;
        assert_eq!(status, StatusCode::OK, "{r}");
        assert!(html.contains("class=\"print-page\""), "{r}: the shared print frame");
        if !html.contains(EMPTY) {
            with_data += 1;
        }
    }
    assert_eq!(with_data, 72, "the demo seed fills every print page");
}

// --- T-08-14, AP-10, AP-03 -----------------------------------------------------------------------------------

/// T-08-14: anonymous print and export URLs never render: a page request goes to the sign-in page, htmx gets 401.
#[tokio::test]
async fn t_08_14_anonymous_print_and_export_is_refused() {
    let app = App::new();
    for path in [
        "/print/convention/lista-de-facturacion",
        "/print/school/certificado-graduacion",
        "/reports",
        "/reports/stu-graduados",
        "/dashboard/enrollments",
        "/exports/accounting.csv",
        "/exports/csbs.csv",
        "/exports/grades.xlsx",
    ] {
        let res = app.get(path, None).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER, "{path}");
        assert!(location(&res).starts_with("/login?next="), "{path}");
        let res = app.send(Request::get(path).header("hx-request", "true").body(Body::empty()).unwrap()).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
}

/// AP-10: both roles print, report and export; AP-03 retest: staff opens the record screens that link to them.
#[tokio::test]
async fn ap_10_both_roles_print_report_and_export() {
    let app = App::new();
    let ev = event(&app, "Convención Demo 2027");
    for who in [app.staff().await, app.admin().await] {
        for path in [
            format!("/print/convention/lista-de-facturacion?event={ev}"),
            "/print/school/lista-de-estudiantes-activos".into(),
            "/reports/stu-certification-candidates".into(),
            "/dashboard/enrollments".into(),
            format!("/exports/accounting.csv?event={ev}"),
            "/exports/csbs.csv".into(),
            format!("/events/{ev}"),
            "/enrollments/course".into(),
        ] {
            assert_eq!(app.get(&path, Some(&who)).await.status(), StatusCode::OK, "{path}");
        }
    }
    let staff = app.staff().await;
    assert_eq!(app.get("/print/convention/no-such-page", Some(&staff)).await.status(), StatusCode::NOT_FOUND);
    assert_eq!(app.get("/reports/students-graduation-candidates", Some(&staff)).await.status(), StatusCode::NOT_FOUND);
}

// --- BR-RPT-01 (changed): the empty page ---------------------------------------------------------------------

/// BR-RPT-01: no records gives "No hay registros para imprimir" (the source closed the window). A registration of
/// another event is not printed under this event (scope from the server).
#[tokio::test]
async fn br_rpt_01_no_records_page() {
    let app = App::new();
    let staff = app.staff().await;
    // An event with registrations paid by affiliates only.
    let old = event(&app, "Convención Demo 2025");
    app.conn()
        .execute(&format!("UPDATE registration SET costeado_por = 'Afiliado' WHERE event_uuid = '{old}'"), [])
        .unwrap();
    let (s, html) = page(&app, &staff, &format!("/print/convention/factura-individual?event={old}")).await;
    assert_eq!(s, StatusCode::OK);
    assert!(html.contains(EMPTY) && html.contains("no tiene registros pagados por individuo"));
    assert!(!html.contains("data-print"), "no Imprimir button on the empty page");

    let ev = event(&app, "Convención Demo 2027");
    let other = one(&app, &format!("SELECT uuid FROM registration WHERE event_uuid = '{old}' LIMIT 1"));
    let (_, html) =
        page(&app, &staff, &format!("/print/convention/lista-de-facturacion?event={ev}&registration={other}")).await;
    assert!(html.contains(EMPTY), "a registration of another event is not printed");
    let (_, html) = page(&app, &staff, "/print/convention/lista-de-facturacion?event=no-such-event").await;
    assert!(html.contains(EMPTY));
}

// --- T-07-17: hotel filter, invoice sets, CSV columns ----------------------------------------------------------

/// T-07-17 (BR-RPT-04, OD-07-01): badges, letters and package labels are hotel-only by default; the toggle prints all.
#[tokio::test]
async fn t_07_17_hotel_filter_on_and_off() {
    let app = App::new();
    let staff = app.staff().await;
    let ev = event(&app, "Convención Demo 2027");
    let active = format!("FROM registration r JOIN v_registration_totals t ON t.registration_uuid = r.uuid WHERE r.event_uuid = '{ev}' AND r.status <> 'Canceló'");
    let hotel = app.count(&format!("SELECT COUNT(*) {active} AND t.has_hotel = 1")) as usize;
    let all = app.count(&format!("SELECT COUNT(*) {active}")) as usize;
    assert!(hotel > 0 && hotel < all);
    let (_, on) = page(&app, &staff, &format!("/print/convention/name-badge-principal?event={ev}")).await;
    assert_eq!(label_count(&on), hotel);
    assert!(on.contains("aria-pressed=\"true\""), "the toggle shows the filter on");
    let (_, off) = page(&app, &staff, &format!("/print/convention/name-badge-principal?event={ev}&hotel_only=0")).await;
    assert_eq!(label_count(&off), all);
    let (_, letters) = page(&app, &staff, &format!("/print/convention/carta-de-confirmacion?event={ev}")).await;
    assert!(letters.contains(&format!("{hotel} páginas")));
}

/// T-07-17 (BR-RPT-01): the individual invoices print only Individuo registrations, the company invoices only
/// Afiliado ones.
#[tokio::test]
async fn t_07_17_invoice_sets_by_payer() {
    let app = App::new();
    let staff = app.staff().await;
    let ev = event(&app, "Convención Demo 2027");
    let numbers = |payer: &str| -> Vec<i64> {
        let conn = app.conn();
        let mut st = conn
            .prepare(&format!(
                "SELECT registration_number FROM registration WHERE event_uuid = '{ev}' AND costeado_por = '{payer}' AND status <> 'Canceló'"
            ))
            .unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    let (ind, afi) = (numbers("Individuo"), numbers("Afiliado"));
    let (_, html) = page(&app, &staff, &format!("/print/convention/factura-individual?event={ev}")).await;
    assert!(ind.iter().all(|n| html.contains(&format!("<span>Registro {n}</span>"))));
    assert!(afi.iter().all(|n| !html.contains(&format!("<span>Registro {n}</span>"))));
    let (_, html) = page(&app, &staff, &format!("/print/convention/factura-convencionista?event={ev}")).await;
    assert!(afi.iter().all(|n| html.contains(&format!("<span>Registro {n}</span>"))));
    assert!(ind.iter().all(|n| !html.contains(&format!("<span>Registro {n}</span>"))));
}

/// T-07-17 / BR-RPT-12 (changed): only the picked event items are columns; the flag puts plan items in or out; the
/// total row sums every column, also past 10 columns.
#[tokio::test]
async fn t_07_17_accounting_csv_columns() {
    let app = App::new();
    let staff = app.staff().await;
    let ev = event(&app, "Convención Demo 2027");
    let item = |name: &str| {
        one(&app, &format!("SELECT uuid FROM event_items WHERE event_uuid = '{ev}' AND name = '{name}' LIMIT 1"))
    };
    let (cena, coctel) = (item("Cena de Gala Aniversario"), item("Coctel de Bienvenida"));

    let (s, b) = bytes(&app, &staff, &format!("/exports/accounting.csv?event={ev}&items={cena}&items={coctel}")).await;
    assert_eq!(s, StatusCode::OK);
    let rows = csv(&b);
    let head = &rows[0];
    assert_eq!(head.len(), 5 + 4 + 1, "5 registration columns, 2 per picked item, total: {head:?}");
    assert!(head.iter().any(|h| h.contains("Cena de Gala Aniversario")) && head.iter().any(|h| h.contains("Coctel")));
    assert!(!head.iter().any(|h| h.contains("Desayuno")), "an item not picked is not a column");
    let body_rows = &rows[1..rows.len() - 1];
    let total = rows.last().unwrap();
    assert_eq!(total[0], "Total");
    for c in 5..head.len() {
        let sum: f64 = body_rows.iter().map(|r| r[c].parse::<f64>().unwrap_or(0.0)).sum();
        assert!((sum - total[c].parse::<f64>().unwrap()).abs() < 0.001, "column {} sums", head[c]);
    }
    // Sorted by registration number.
    let nums: Vec<i64> = body_rows.iter().map(|r| r[0].parse().unwrap()).collect();
    assert!(nums.windows(2).all(|w| w[0] < w[1]));

    // Plan items out: fewer tickets for the Cena (some registrations have it from their plan).
    let tickets = |rows: &[Vec<String>]| rows.last().unwrap()[5].parse::<i64>().unwrap();
    let (_, b2) = bytes(&app, &staff, &format!("/exports/accounting.csv?event={ev}&items={cena}&plan_items=0")).await;
    let (_, b3) = bytes(&app, &staff, &format!("/exports/accounting.csv?event={ev}&items={cena}&plan_items=1")).await;
    let from_plan = app.count(&format!(
        "SELECT COALESCE(SUM(ticket_qty), 0) FROM registration_items WHERE event_item_uuid = '{cena}' AND package_item_uuid IS NOT NULL"
    ));
    assert!(from_plan > 0);
    assert_eq!(tickets(&csv(&b3)) - tickets(&csv(&b2)), from_plan);

    // Every item (12 items, 25 summed columns): the total row sums them all (the source stopped at 10).
    let (_, b4) = bytes(&app, &staff, &format!("/exports/accounting.csv?event={ev}")).await;
    let rows = csv(&b4);
    assert_eq!(rows[0].len(), 5 + 12 * 2 + 1);
    let last = rows.last().unwrap();
    for c in 5..rows[0].len() {
        let sum: f64 = rows[1..rows.len() - 1].iter().map(|r| r[c].parse::<f64>().unwrap_or(0.0)).sum();
        assert!((sum - last[c].parse::<f64>().unwrap()).abs() < 0.001, "column {c}");
    }
}

// --- BR-RPT-10 (changed): 1 to qty on all three pages -----------------------------------------------------------

#[tokio::test]
async fn br_rpt_10_labels_and_tickets_print_one_to_qty() {
    let app = App::new();
    let staff = app.staff().await;
    let (_, html) = page(&app, &staff, "/print/convention/labels-cajas?qty=12").await;
    assert_eq!(label_count(&html), 12);
    assert!(html.contains("Caja 1 de 12") && html.contains("Caja 12 de 12"));
    let (_, html) = page(&app, &staff, "/print/convention/boletos-rifas-exhibidores?qty=25").await;
    assert_eq!(label_count(&html), 25);
    assert!(html.contains("No. 0001") && html.contains("No. 0025") && !html.contains("No. 0026"));
    let (_, html) = page(&app, &staff, "/print/convention/labels-botellas-agua?qty=3").await;
    assert_eq!(label_count(&html), 3);
    // Sizes in mm on the sheet; nonsense quantities are clamped.
    assert!(html.contains("grid-template-columns:repeat(2, 101.6mm)"));
    let (_, html) = page(&app, &staff, "/print/convention/labels-cajas?qty=-4").await;
    assert_eq!(label_count(&html), 1);
}

// --- BR-RPT-07: certification candidates filter on the count -----------------------------------------------------

#[tokio::test]
async fn br_rpt_07_candidates_filter_on_the_count_left() {
    let app = App::new();
    let staff = app.staff().await;
    let expected = app.count(
        "SELECT COUNT(*) FROM v_student_certification_progress WHERE graduation_date IS NULL AND left_count = 1",
    );
    assert!(expected > 0, "the seed has candidates with one course left");
    let (_, html) = page(&app, &staff, "/reports/stu-certification-candidates?left=1").await;
    assert!(html.contains(&format!("{expected} candidato")));
    let three = one(
        &app,
        "SELECT s.nombre FROM v_student_certification_progress p JOIN students s ON s.uuid = p.student_uuid
          JOIN certifications c ON c.uuid = p.certification_uuid
         WHERE p.left_count = 3 AND c.certification = 'COH' AND p.graduation_date IS NULL
           AND s.uuid NOT IN (SELECT student_uuid FROM v_student_certification_progress WHERE left_count = 1)
         ORDER BY s.nombre LIMIT 1",
    );
    assert!(!html.contains(&three), "{three} has 3 courses left");
    let (_, html3) = page(&app, &staff, "/reports/stu-certification-candidates?left=3&cert=COH").await;
    assert!(html3.contains(&three));
    // The print page shows the same set.
    let (_, p) = page(&app, &staff, "/print/school/candidatos-para-certificacion?left=1").await;
    assert!(p.contains(&format!("{expected} candidatos")));
    // Graduates and graduation candidates (left < 1, not graduated).
    let (_, g) = page(&app, &staff, "/print/school/candidatos-para-graduacion").await;
    assert!(!g.contains(EMPTY));
}

// --- OP-CRT-03 (AP-10) and D-18 --------------------------------------------------------------------------------

/// The certificate prints only for a graduated student certification; signer and place come from the settings.
#[tokio::test]
async fn op_crt_03_certificate_only_when_graduated_with_signer_from_settings() {
    let app = App::new();
    let staff = app.staff().await;
    let sc = |graduated: bool| {
        one(
            &app,
            &format!(
                "SELECT sc.uuid FROM student_certifications sc JOIN students s ON s.uuid = sc.student_uuid
                  WHERE s.nombre = 'Elena Muestra Ficticia' AND sc.graduation_date IS {} NULL LIMIT 1",
                if graduated { "NOT" } else { "" }
            ),
        )
    };
    let (_, html) =
        page(&app, &staff, &format!("/print/school/certificado-graduacion?student_certification={}", sc(false))).await;
    assert!(html.contains(EMPTY) && html.contains("no tiene fecha de graduación"));
    let (_, html) =
        page(&app, &staff, &format!("/print/school/certificado-graduacion?student_certification={}", sc(true))).await;
    assert!(html.contains("Elena Muestra Ficticia") && html.contains("30 de junio de 2026"));
    assert!(html.contains("Dra. Laura Ejemplo Ruiz") && html.contains("San Juan, Puerto Rico"));
    app.conn()
        .execute_batch(
            "UPDATE app_settings SET value = 'Prof. Nueva Firmante' WHERE key = 'school.signer_name';
             UPDATE app_settings SET value = 'Ponce, Puerto Rico' WHERE key = 'org.city';",
        )
        .unwrap();
    let (_, html) =
        page(&app, &staff, &format!("/print/school/certificado-graduacion?student_certification={}", sc(true))).await;
    assert!(html.contains("Prof. Nueva Firmante") && html.contains("Ponce, Puerto Rico"));
    assert!(!html.contains("Dra. Laura Ejemplo Ruiz"));
    // The text is the document template (UI-30): an edit shows on the next print.
    app.conn()
        .execute("UPDATE document_templates SET body_html = '<p>Texto nuevo de {{nombre}}</p>' WHERE code = 'mbs.graduation_certificate'", [])
        .unwrap();
    let (_, html) =
        page(&app, &staff, &format!("/print/school/certificado-graduacion?student_certification={}", sc(true))).await;
    assert!(html.contains("Texto nuevo de Elena Muestra Ficticia"));
}

/// D-18, D-44, BR-RPT-11: years come from the data, never a fixed list.
#[tokio::test]
async fn br_rpt_11_report_years_come_from_the_data() {
    let app = App::new();
    let staff = app.staff().await;
    let (_, html) = page(&app, &staff, "/reports/ce-ingresos-por-curso-yafiliado").await;
    for y in [2024, 2025, 2026, 2027] {
        assert!(html.contains(&format!("<option value=\"{y}\"")), "{y}");
    }
    assert!(!html.contains("<option value=\"2014\""));
    let (_, html) = page(&app, &staff, "/dashboard/enrollments?from_year=2024&to_year=2026").await;
    assert!(html.contains("Matrículas 2024–2026"));
    // An htmx range change swaps #main; the heading outside it comes out of band with the same range.
    let res = app
        .send(
            Request::get("/dashboard/enrollments?from_year=2024&to_year=2027")
                .header(header::COOKIE, &staff.cookie)
                .header("hx-request", "true")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    let frag = body(res).await;
    assert!(frag.contains("Matrículas 2024–2027"));
    assert!(frag.contains("id=\"pagebar\" hx-swap-oob=\"true\""));
    assert!(frag.contains("<span class=\"sub\">· 2024–2027</span>") && !frag.contains("2024–2026"));
}

// --- T-07-19 ---------------------------------------------------------------------------------------------------

#[test]
fn t_07_19_spanish_date_and_list_text() {
    assert_eq!(format_date_es_long("2026-03-03"), "martes, 3 de marzo de 2026");
    assert_eq!(format_date_es_long("2026-09-14 08:00:00"), "lunes, 14 de septiembre de 2026");
    assert_eq!(format_date_es_long(""), "");
    assert_eq!(list_to_sentence_es::<&str>(&[]), "");
    assert_eq!(list_to_sentence_es(&["a"]), "a");
    assert_eq!(list_to_sentence_es(&["a", "b", "c"]), "a, b y c");
    assert_eq!(list_to_sentence_es(&["Ana", "", "Inés"]), "Ana e Inés");
    assert_eq!(list_to_sentence_es(&["agua", "hielo"]), "agua y hielo");
}

// --- T-05-18: exports apply the same filter as the list ---------------------------------------------------------

#[tokio::test]
async fn t_05_18_exports_apply_the_list_filter() {
    let app = App::new();
    let staff = app.staff().await;
    // Grades XLSX: the calendar filter of the Matrículas list.
    let fha = one(
        &app,
        "SELECT c.uuid FROM calendar_course c JOIN courses o ON o.uuid = c.course_uuid
          WHERE o.course = 'Suscripción de Préstamos FHA'
            AND (SELECT MIN(date) FROM calendar_course_dates d WHERE d.calendar_course_uuid = c.uuid) = '2026-09-14'",
    );
    let (s, b) = bytes(&app, &staff, &format!("/exports/grades.xlsx?calendar={fha}")).await;
    assert_eq!(s, StatusCode::OK);
    let mut wb: calamine::Xlsx<_> = calamine::open_workbook_from_rs(std::io::Cursor::new(b)).unwrap();
    use calamine::Reader;
    let sheet = wb.worksheet_range_at(0).unwrap().unwrap();
    let listed = app.count(&format!("SELECT COUNT(*) FROM enrollments_course WHERE course_calendar_uuid = '{fha}'"));
    assert_eq!(sheet.rows().count() as i64 - 1, listed);

    // CSBS CSV: the short-course date of the list; cancelled enrollments left out.
    let sc = one(
        &app,
        "SELECT short_course_calendar_uuid FROM enrollments_short_course GROUP BY 1 ORDER BY COUNT(*) DESC LIMIT 1",
    );
    let (_, b) = bytes(&app, &staff, &format!("/exports/csbs.csv?calendar={sc}")).await;
    let rows = csv(&b);
    let n = app.count(&format!(
        "SELECT COUNT(*) FROM enrollments_short_course WHERE short_course_calendar_uuid = '{sc}' AND COALESCE(status, '') <> 'Canceló'"
    ));
    assert_eq!(rows.len() as i64 - 1, n);
    assert_eq!(rows[0][..4], ["State", "Provider ID", "Course ID", "Offering Start Date"]);
    assert!(rows[1..].iter().all(|r| r[1] == "1400047" && r[0] == "CS"), "constants from the settings (D-25)");
    let (_, all) = bytes(&app, &staff, "/exports/csbs.csv").await;
    assert!(csv(&all).len() > rows.len());

    // Accounting CSV: the event of the screen.
    let foro = event(&app, "Foro de Otoño Demo 2027");
    let (_, b) = bytes(&app, &staff, &format!("/exports/accounting.csv?event={foro}")).await;
    let rows = csv(&b);
    let regs = app.count(&format!("SELECT COUNT(*) FROM registration WHERE event_uuid = '{foro}'"));
    assert!(rows.len() as i64 - 2 <= regs && rows.len() > 2);
    let res = app.get(&format!("/exports/accounting.csv?event={foro}"), Some(&staff)).await;
    assert_eq!(res.headers()[header::CONTENT_TYPE], "text/csv; charset=utf-8");
    assert!(res.headers()[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap()
        .contains("contabilidad-foro-de-otono-demo-2027.csv"));
}
