//! I4 bulk e-mail: OP-MAIL-01..08, EXT-01 and JOB-01 at the route and domain level (T-07-14..16, T-07-20, T-05-08,
//! T-05-09, T-05-16, T-08-18, T-03-05), the BR-MAIL-05 summary text, and the negative authorization checks (AP-03,
//! AP-06, AP-08, AP-09, AP-13).
//!
//! Nothing here sends real mail: the app runs without `RESEND_API_KEY` (outbox mock), or with a provider that points
//! at a local stub server on 127.0.0.1, or with an in-test provider.

#[path = "autosave_support.rs"]
mod support;

use axum::http::StatusCode;
use mba_server::config::Secret;
use mba_server::mail::provider::{
    MailProvider, OutgoingMail, ProviderError, ProviderKind, ProviderReceipt, ResendProvider,
};
use mba_server::mail::{self, Mailer};
use mba_server::school::{Kind, Who as DWho};
use mba_server::{auth::Role, seed};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use support::{body, location, App, Who};

fn one(app: &App, sql: &str) -> String {
    app.conn().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn batch(app: &App, serial: i64) -> String {
    one(app, &format!("SELECT uuid FROM mail_batches WHERE serial = {serial}"))
}

/// The FHA calendar row of 2026-09-14 (18 enrolled; no batch in the seed).
fn fha_row(app: &App) -> String {
    one(
        app,
        "SELECT c.uuid FROM calendar_course c JOIN courses o ON o.uuid = c.course_uuid
          WHERE o.course = 'Suscripción de Préstamos FHA'
            AND (SELECT MIN(date) FROM calendar_course_dates d WHERE d.calendar_course_uuid = c.uuid) = '2026-09-14'",
    )
}

async fn post(app: &App, path: &str, who: &Who, form: &str) -> axum::http::Response<axum::body::Body> {
    app.post_form(path, Some(who), &format!("_csrf={}&{form}", who.csrf)).await
}

async fn delete(app: &App, path: &str, who: &Who) -> axum::http::Response<axum::body::Body> {
    app.post_form(path, Some(who), &format!("_method=DELETE&_csrf={}", who.csrf)).await
}

/// OP-MAIL-01 through the route: the new batch uuid (from the redirect).
async fn new_batch(app: &App, who: &Who) -> String {
    let res = post(app, &format!("/calendar/course/{}/mail", fha_row(app)), who, "").await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let loc = location(&res);
    loc.trim_start_matches("/mail/batches/").split('?').next().unwrap().to_owned()
}

/// OP-MAIL-02: a message with a merge field.
async fn write_message(app: &App, who: &Who, batch: &str) {
    let res = app
        .patch(
            &format!("/mail/batches/{batch}"),
            who,
            "body_entry=%3Cp%3EHola+%7B%7Bnombre%7D%7D%2C+el+examen+es+el+lunes.%3C%2Fp%3E",
            true,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
}

async fn wait_job(app: &App, batch: &str) {
    for _ in 0..500 {
        if app.state.mail.progress(batch).is_none() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("JOB-01 did not finish");
}

fn email_of(app: &App, batch: &str, name_like: &str) -> String {
    one(app, &format!("SELECT uuid FROM mail_emails WHERE batch_uuid = '{batch}' AND name LIKE '{name_like}%'"))
}

// --- In-test providers ------------------------------------------------------------------------------------------

/// Fails for one address, accepts the rest; optional delay per send. Counts the calls.
struct TestProvider {
    fail_to: Option<String>,
    delay: Duration,
    calls: Arc<Mutex<Vec<String>>>,
}

impl MailProvider for TestProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Resend
    }
    fn send(&self, msg: &OutgoingMail) -> Result<ProviderReceipt, ProviderError> {
        std::thread::sleep(self.delay);
        self.calls.lock().unwrap().push(msg.to.join(","));
        if self.fail_to.as_deref().is_some_and(|f| msg.to.iter().any(|t| t == f)) {
            Err(ProviderError { message: "Invalid `to` field. (422)".into() })
        } else {
            Ok(ProviderReceipt { id: Some(format!("t-{}", msg.idempotency_key)) })
        }
    }
}

fn test_app(fail_to: Option<&str>, delay_ms: u64) -> (App, Arc<Mutex<Vec<String>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let p = TestProvider {
        fail_to: fail_to.map(str::to_owned),
        delay: Duration::from_millis(delay_ms),
        calls: calls.clone(),
    };
    (App::with_mailer(Mailer::new(Arc::new(p), Duration::ZERO)), calls)
}

// --- Local stub of the Resend API (T-05-09, T-08-18) ------------------------------------------------------------

struct Stub {
    url: String,
    seen: Arc<Mutex<Vec<(String, String)>>>,
}

/// Answers each request with the next canned (status, body); records (head, body) of every request.
fn stub(responses: Vec<(u16, &'static str)>) -> Stub {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let rec = seen.clone();
    std::thread::spawn(move || {
        for (status, reply) in responses {
            let Ok((mut s, _)) = listener.accept() else { return };
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut head = String::new();
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                head.push_str(&line);
            }
            let mut b = vec![0u8; len];
            r.read_exact(&mut b).unwrap();
            rec.lock().unwrap().push((head, String::from_utf8(b).unwrap()));
            let text = if status == 200 { "OK" } else { "Unprocessable Entity" };
            let _ = write!(
                s,
                "HTTP/1.1 {status} {text}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    Stub { url, seen }
}

const KEY: &str = "re_test_k3y_never_shown_9f2c";

fn resend_app(stub: &Stub) -> App {
    App::with_mailer(Mailer::new(Arc::new(ResendProvider::new(Secret::new(KEY), stub.url.clone())), Duration::ZERO))
}

// ================================================================================================================
// T-07-14: OP-MAIL-01 (BR-MAIL-07, -01, -02)
// ================================================================================================================

/// 0 enrollments -> no batch; n -> one batch with n e-mails, the defaults of BR-MAIL-01, recipients of BR-MAIL-02
/// (work e-mail first, empty ones dropped).
#[tokio::test]
async fn t07_14_batch_from_calendar_row() {
    let app = App::new();
    let staff = app.staff().await;
    let before = app.count("SELECT COUNT(*) FROM mail_batches");

    // An empty calendar row: no batch, back to the offering with the message.
    let course = one(&app, "SELECT uuid FROM courses WHERE course = 'Suscripción de Préstamos FHA'");
    app.conn()
        .execute(
            "INSERT INTO calendar_course (uuid, course_uuid, status) VALUES ('cal-empty', ?1, 'Pendiente')",
            [&course],
        )
        .unwrap();
    let res = post(&app, "/calendar/course/cal-empty/mail", &staff, "").await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&res), format!("/offerings/course/{course}?hecho=sin-matriculas"));
    assert_eq!(app.count("SELECT COUNT(*) FROM mail_batches"), before, "no batch for 0 enrollments");
    let page = body(app.get(&location(&res), Some(&staff)).await).await;
    assert!(page.contains("no tiene matrículas, así que no se creó ningún envío"));
    {
        let mut conn = app.conn();
        let tx = mail::begin(&mut conn).unwrap();
        let who = DWho::new(3, "equintana", Role::Staff);
        assert_eq!(
            mail::create_batch_from_calendar(&tx, &who, Kind::Course, "cal-empty"),
            Err(mail::DomainError::NoEnrollments)
        );
        assert_eq!(mail::create_batch_from_calendar(&tx, &who, Kind::Course, "nope"), Err(mail::DomainError::NotFound));
    }

    // The FHA row: 18 enrolled students -> one batch, 18 e-mails.
    let b = new_batch(&app, &staff).await;
    assert_eq!(app.count("SELECT COUNT(*) FROM mail_batches"), before + 1);
    let enrolled = app.count(&format!(
        "SELECT COUNT(DISTINCT student_uuid) FROM enrollments_course WHERE course_calendar_uuid = '{}'",
        fha_row(&app)
    ));
    assert_eq!(enrolled, 18);
    assert_eq!(app.count(&format!("SELECT COUNT(*) FROM mail_emails WHERE batch_uuid = '{b}'")), 18);
    // BR-MAIL-01: default profile, default template (setting), subject and HTML copied, serial after the seed.
    let (from, tpl, subject, html, serial, title): (String, String, String, String, i64, String) = app
        .conn()
        .query_row(
            "SELECT from_email, template_uuid, subject, body, serial, title FROM mail_batches WHERE uuid = ?1",
            [&b],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .unwrap();
    assert_eq!(from, "escuela@ejemplo.com");
    assert_eq!(tpl, one(&app, "SELECT value FROM app_settings WHERE key = 'mail.default_template_uuid'"));
    assert_eq!(subject, one(&app, &format!("SELECT subject FROM mail_templates WHERE uuid = '{tpl}'")));
    assert_eq!(html, one(&app, &format!("SELECT html_template FROM mail_templates WHERE uuid = '{tpl}'")));
    assert_eq!(serial, 49);
    assert_eq!(title, "Confirmación de su matrícula: Suscripción de Préstamos FHA", "template subject and course");
    // BR-MAIL-02: name copied; work e-mail and e-mail joined; empty addresses dropped.
    let elena = one(&app, "SELECT uuid FROM students WHERE email_work IS NOT NULL");
    let (work, mail_): (String, String) = app
        .conn()
        .query_row("SELECT email_work, email FROM students WHERE uuid = ?1", [&elena], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    app.conn().execute("UPDATE students SET email = '' WHERE uuid <> ?1 AND nombre LIKE 'Beatriz%'", [&elena]).unwrap();
    let b2 = new_batch(&app, &staff).await;
    let to_elena: Option<String> = app
        .conn()
        .query_row("SELECT to_addrs FROM mail_emails WHERE batch_uuid = ?1 AND student_uuid = ?2", [&b2, &elena], |r| {
            r.get(0)
        })
        .ok();
    if let Some(t) = to_elena {
        assert_eq!(t, format!("{work}, {mail_}"));
    }
    let beatriz: Option<String> = app
        .conn()
        .query_row("SELECT to_addrs FROM mail_emails WHERE batch_uuid = ?1 AND name LIKE 'Beatriz%'", [&b2], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(beatriz, None, "empty addresses dropped");
    assert_eq!(mail::recipients(Some(&work), Some(&mail_)), Some(format!("{work}, {mail_}")));
    // The page: the new batch with its notice and 18 rows.
    let page = body(app.get(&format!("/mail/batches/{b}?hecho=creado"), Some(&staff)).await).await;
    assert!(page.contains("Envío creado con 18 correos."));
    assert!(page.contains(">Nuevo</span>"));
}

// ================================================================================================================
// T-07-15: OP-MAIL-03 (BR-MAIL-03, -04, -08)
// ================================================================================================================

/// Tokens and merge fields replaced; no key -> outbox mock row; provider error -> error flag and log on top.
#[tokio::test]
async fn t07_15_render_send_and_errors() {
    let app = App::new();
    let staff = app.staff().await;
    let b = new_batch(&app, &staff).await;
    write_message(&app, &staff, &b).await;
    let e = email_of(&app, &b, "Andrés Demo");
    let r = mail::render(&app.conn(), &e).unwrap();
    assert!(r.html.contains("Hola Andrés Demo Prueba:"), "<SCI_NAME>");
    assert!(
        r.html.contains("Hola Andrés Demo Prueba, el examen es el lunes."),
        "<SCI_BODY> with the {{nombre}} merge field"
    );
    assert!(r.html.contains("Escuela MBA Demo<br>Coordinación académica"), "sender name and title");
    assert!(!r.html.contains("SCI_") && !r.html.contains("{{"), "no raw token left");
    let preview = body(app.get(&format!("/mail/emails/{e}/preview"), Some(&staff)).await).await;
    assert!(
        preview.contains("sandbox=\"allow-same-origin\" srcdoc=")
            && preview.contains("Hola Andrés Demo Prueba, el examen es el lunes.")
    );
    assert!(!preview.contains("allow-scripts"), "sandboxed frame: no scripts");
    let outline = body(app.get(&format!("/mail/emails/{e}/preview?ver=plantilla"), Some(&staff)).await).await;
    assert!(outline.contains("[Nombre del estudiante]"));

    // No key: outbox mock, e-mail Sent.
    let res = post(&app, &format!("/mail/emails/{e}/send"), &staff, "").await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert!(location(&res).contains("hecho=enviado"));
    assert_eq!(
        one(&app, &format!("SELECT provider || '/' || status FROM mail_outbox WHERE email_uuid = '{e}'")),
        "mock/mocked"
    );
    assert_eq!(app.count(&format!("SELECT sent FROM mail_emails WHERE uuid = '{e}'")), 1);

    // A provider error: error = 1 and the message on top of error_log (two failures: newest first).
    let (app2, _) = test_app(Some("andres.demo37@ejemplo.com"), 0);
    let staff2 = app2.staff().await;
    let b2 = new_batch(&app2, &staff2).await;
    write_message(&app2, &staff2, &b2).await;
    let e2 = email_of(&app2, &b2, "Andrés Demo");
    app2.conn().execute("UPDATE mail_emails SET error_log = 'Envío: viejo' WHERE uuid = ?1", [&e2]).unwrap();
    post(&app2, &format!("/mail/emails/{e2}/send"), &staff2, "").await;
    let (sent, error, log): (i64, i64, String) = app2
        .conn()
        .query_row("SELECT sent, error, error_log FROM mail_emails WHERE uuid = ?1", [&e2], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!((sent, error), (0, 1));
    assert_eq!(log, "Envío: Invalid `to` field. (422)\nEnvío: viejo");
    assert_eq!(one(&app2, &format!("SELECT status FROM mail_outbox WHERE email_uuid = '{e2}'")), "failed");
    let page = body(app2.get(&format!("/mail/batches/{b2}"), Some(&staff2)).await).await;
    assert!(page.contains("class=\"ma-err\"") && page.contains("Envío: Invalid `to` field. (422)"), "error row in red");
    // A student without an address: "Preparación: ..." without any provider call.
    let e3 = email_of(&app2, &b2, "Beatriz");
    app2.conn().execute("UPDATE mail_emails SET to_addrs = NULL WHERE uuid = ?1", [&e3]).unwrap();
    post(&app2, &format!("/mail/emails/{e3}/send"), &staff2, "").await;
    assert!(one(&app2, &format!("SELECT error_log FROM mail_emails WHERE uuid = '{e3}'")).starts_with("Preparación:"));
    // No message yet: refused, nothing written.
    let b3 = new_batch(&app, &staff).await;
    let e4 = email_of(&app, &b3, "Andrés Demo");
    let res = post(&app, &format!("/mail/emails/{e4}/send"), &staff, "").await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert!(body(res).await.contains("Escriba el mensaje antes de enviar."));
    assert_eq!(app.count(&format!("SELECT COUNT(*) FROM mail_outbox WHERE email_uuid = '{e4}'")), 0);
}

// ================================================================================================================
// T-07-16 and T-05-16: OP-MAIL-04 / JOB-01 (BR-MAIL-06, AP-09)
// ================================================================================================================

/// Send all skips sent e-mails; one failure does not stop the rest.
#[tokio::test]
async fn t07_16_send_all_skips_sent_and_continues() {
    let (app, calls) = test_app(Some("beatriz.prueba10@ejemplo.com"), 0);
    let staff = app.staff().await;
    let b = new_batch(&app, &staff).await;
    write_message(&app, &staff, &b).await;
    let first = email_of(&app, &b, "Andrés Demo");
    post(&app, &format!("/mail/emails/{first}/send"), &staff, "").await;
    assert_eq!(calls.lock().unwrap().len(), 1);
    let res = post(&app, &format!("/mail/batches/{b}/send-all"), &staff, "confirm=1").await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    wait_job(&app, &b).await;
    let calls = calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 18, "17 by the job + 1 before: the sent one is skipped");
    assert_eq!(calls.iter().filter(|t| t.contains("andres.demo37")).count(), 1);
    let c = mail::counts(&app.conn(), &b).unwrap();
    assert_eq!((c.count, c.sent, c.errors), (18, 17, 1), "the failure did not stop the others");
    assert_eq!(c.summary(), "17 enviados 1 error");
    assert!(one(
        &app,
        &format!("SELECT detail FROM audit_log WHERE action = 'mail.send_batch' AND entity_uuid = '{b}'")
    )
    .contains("17 enviados 1 error"));
    let done = body(app.get(&format!("/mail/batches/{b}?hecho=terminado"), Some(&staff)).await).await;
    assert!(done.contains("Envío terminado: 17 enviados 1 error."));
}

/// Twice: the second call -> 409 while JOB-01 runs; afterwards nothing is left (409); sent e-mails are skipped.
#[tokio::test]
async fn t05_16_send_all_twice() {
    let (app, calls) = test_app(None, 40);
    let staff = app.staff().await;
    let b = new_batch(&app, &staff).await;
    write_message(&app, &staff, &b).await;
    // AP-09: without the confirm step nothing starts.
    let res = post(&app, &format!("/mail/batches/{b}/send-all"), &staff, "").await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(body(res).await.contains("Confirme la acción."));
    assert!(app.state.mail.progress(&b).is_none());
    // The scope comes from the server: ids in the body are ignored.
    let res = post(&app, &format!("/mail/batches/{b}/send-all"), &staff, "confirm=1&ids=x&email=y").await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let p = app.state.mail.progress(&b).expect("JOB-01 runs");
    assert_eq!(p.total, 18);
    let res = post(&app, &format!("/mail/batches/{b}/send-all"), &staff, "confirm=1").await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert!(body(res).await.contains("se está enviando"));
    let page = body(app.get(&format!("/mail/batches/{b}"), Some(&staff)).await).await;
    assert!(page.contains("hx-trigger=\"every 1s\"") && page.contains("Enviando…"), "progress polls while running");
    let prog = app.get(&format!("/mail/batches/{b}/progress"), Some(&staff)).await;
    assert_eq!(prog.status(), StatusCode::OK);
    wait_job(&app, &b).await;
    let res = app.get(&format!("/mail/batches/{b}/progress"), Some(&staff)).await;
    assert_eq!(location(&res), format!("/mail/batches/{b}?hecho=terminado"));
    assert_eq!(calls.lock().unwrap().len(), 18);
    let res = post(&app, &format!("/mail/batches/{b}/send-all"), &staff, "confirm=1").await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert!(body(res).await.contains("No quedan correos por enviar"));
    assert_eq!(calls.lock().unwrap().len(), 18, "sent e-mails skipped");
    assert_eq!(
        app.count(&format!(
            "SELECT COUNT(*) FROM mail_outbox o JOIN mail_emails e ON e.uuid = o.email_uuid WHERE e.batch_uuid = '{b}'"
        )),
        18
    );
}

// ================================================================================================================
// T-07-20: BR-MAIL-09 and the admin screen (OP-MAIL-06, OP-MAIL-07, AP-08)
// ================================================================================================================

#[tokio::test]
async fn t07_20_duplicate_profile_refused() {
    let app = App::new();
    let admin = app.admin().await;
    let res = post(&app, "/admin/mail/profiles", &admin, "email=Escuela%40ejemplo.com&name=Otra&title=").await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body(res).await.contains("Ya existe un remitente con escuela@ejemplo.com. Cada e-mail es único."));
    assert_eq!(app.count("SELECT COUNT(*) FROM mail_profiles"), 4);
    let res =
        post(&app, "/admin/mail/profiles", &admin, "email=becas%40ejemplo.com&name=Becas+Demo&title=Oficina+de+becas")
            .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(app.count("SELECT COUNT(*) FROM mail_profiles WHERE email = 'becas@ejemplo.com' AND is_default = 0"), 1);
    // One default: setting another clears the old one; clearing the default is refused.
    let res = app
        .post_form(
            "/admin/mail/profiles/becas%40ejemplo.com",
            Some(&admin),
            &format!("_method=PATCH&_csrf={}&is_default=1", admin.csrf),
        )
        .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(one(&app, "SELECT group_concat(email) FROM mail_profiles WHERE is_default = 1"), "becas@ejemplo.com");
    let res = app.patch("/admin/mail/profiles/becas%40ejemplo.com", &admin, "is_default=0", true).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    // Autosave of a profile field and of a template field.
    let res =
        app.patch("/admin/mail/profiles/registro%40ejemplo.com", &admin, "title=Registro+y+admisiones", true).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        one(&app, "SELECT title FROM mail_profiles WHERE email = 'registro@ejemplo.com'"),
        "Registro y admisiones"
    );
    let tpl = one(&app, "SELECT uuid FROM mail_templates WHERE name = 'Aviso general'");
    let res = app
        .patch(
            &format!("/admin/mail/templates/{tpl}"),
            &admin,
            "html_template=%3Cp%3EHola+%3CSCI_NAME%3E%3C%2Fp%3E%3CSCI_BODY%3E",
            true,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        body(res).await.contains("hx-swap-oob=\"innerHTML:#doc-preview\""),
        "the sample preview comes back out of band"
    );
    // A design in the source form is stored as editor fields (UI-31 rich-text editor), tags outside the list dropped.
    let saved = one(&app, &format!("SELECT html_template FROM mail_templates WHERE uuid = '{tpl}'"));
    assert_eq!(saved, "<p>Hola {{nombre}}</p>{{mensaje}}");
    let page = body(app.get(&format!("/admin/mail/templates/{tpl}"), Some(&admin)).await).await;
    assert!(page.contains("data-rte") && page.contains("data-token=\"mensaje\"") && !page.contains("SCI_"));
    let res = app.patch(&format!("/admin/mail/templates/{tpl}"), &admin, "name=", true).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    // A profile in use, or the default, is not removed.
    let res = delete(&app, "/admin/mail/profiles/escuela%40ejemplo.com", &admin).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    let res = delete(&app, "/admin/mail/profiles/direccion%40ejemplo.com", &admin).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    // New template, default template for new batches.
    let res = post(&app, "/admin/mail/templates", &admin, "name=Aviso+de+examen").await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let new_tpl = one(&app, "SELECT uuid FROM mail_templates WHERE name = 'Aviso de examen'");
    post(&app, &format!("/admin/mail/templates/{new_tpl}/default"), &admin, "").await;
    assert_eq!(one(&app, "SELECT value FROM app_settings WHERE key = 'mail.default_template_uuid'"), new_tpl);
    let page = body(app.get("/admin/mail/templates", Some(&admin)).await).await;
    assert!(page.contains("Plantillas y remitentes") && page.contains("Aviso de examen"));
    assert_eq!(app.get(&format!("/admin/mail/templates/{tpl}/preview"), Some(&admin)).await.status(), StatusCode::OK);
}

/// AP-08 retest: ROLE-STAFF gets 403 on every UI-31 route, read and write; nothing changes.
#[tokio::test]
async fn ap08_staff_cannot_touch_templates_or_profiles() {
    let app = App::new();
    let staff = app.staff().await;
    let tpl = one(&app, "SELECT uuid FROM mail_templates WHERE name = 'Aviso general'");
    for path in [
        "/admin/mail/templates",
        "/admin/mail/profiles",
        &format!("/admin/mail/templates/{tpl}"),
        &format!("/admin/mail/templates/{tpl}/preview"),
    ] {
        assert_eq!(app.get(path, Some(&staff)).await.status(), StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(
        post(&app, "/admin/mail/profiles", &staff, "email=x%40ejemplo.com").await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(post(&app, "/admin/mail/templates", &staff, "name=X").await.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        post(&app, &format!("/admin/mail/templates/{tpl}/default"), &staff, "").await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.patch(&format!("/admin/mail/templates/{tpl}"), &staff, "name=X", true).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.patch("/admin/mail/profiles/escuela%40ejemplo.com", &staff, "name=X", true).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        delete(&app, "/admin/mail/profiles/direccion%40ejemplo.com", &staff).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(app.count("SELECT COUNT(*) FROM mail_profiles"), 4);
    assert_eq!(one(&app, &format!("SELECT name FROM mail_templates WHERE uuid = '{tpl}'")), "Aviso general");
    // The staff shell has no Admin module; the mail module is there.
    let page = body(app.get("/mail/batches", Some(&staff)).await).await;
    assert!(!page.contains("/admin/mail/templates") && page.contains("Bandeja de salida"));
}

// ================================================================================================================
// AP-03, AP-06: domain access and the edit lock
// ================================================================================================================

/// AP-01/AP-03: no session -> sign-in; both roles reach the mail pages. AP-06 / T-08-10: after one send, batch
/// fields, the attachment, e-mail rows and the batch itself no longer change (409 / 422), the page shows text.
#[tokio::test]
async fn ap03_ap06_mail_pages_and_lock() {
    let app = App::new();
    for path in ["/mail/batches", "/mail/outbox"] {
        assert_eq!(app.get(path, None).await.status(), StatusCode::SEE_OTHER, "{path}");
    }
    let staff = app.staff().await;
    let b = new_batch(&app, &staff).await;
    write_message(&app, &staff, &b).await;
    // Staff edits a draft batch (AP-03) and removes a draft e-mail (AP-06).
    let res = app.patch(&format!("/mail/batches/{b}"), &staff, "title=Examen+final+FHA", true).await;
    assert_eq!(res.status(), StatusCode::OK);
    let tpl = one(&app, "SELECT uuid FROM mail_templates WHERE name = 'Recordatorio de curso'");
    let res = app.patch(&format!("/mail/batches/{b}"), &staff, &format!("template_uuid={tpl}"), true).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        one(&app, &format!("SELECT subject FROM mail_batches WHERE uuid = '{b}'")),
        "Recordatorio de su curso",
        "template copied"
    );
    let res = app.patch(&format!("/mail/batches/{b}"), &staff, "from_email=nadie%40ejemplo.com", true).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let res = app.patch(&format!("/mail/batches/{b}"), &staff, "serial=1", true).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "not in the allow list");
    let gone = email_of(&app, &b, "Beatriz");
    let res = delete(&app, &format!("/mail/emails/{gone}"), &staff).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(app.count(&format!("SELECT COUNT(*) FROM mail_emails WHERE batch_uuid = '{b}'")), 17);
    // One send locks the batch.
    let e = email_of(&app, &b, "Andrés Demo");
    post(&app, &format!("/mail/emails/{e}/send"), &staff, "").await;
    let res = app.patch(&format!("/mail/batches/{b}"), &staff, "title=Otro", true).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body(res).await.contains("Ya salió 1 correo de este envío."));
    assert_eq!(one(&app, &format!("SELECT title FROM mail_batches WHERE uuid = '{b}'")), "Examen final FHA");
    let other = email_of(&app, &b, "Carlos");
    assert_eq!(delete(&app, &format!("/mail/emails/{other}"), &staff).await.status(), StatusCode::CONFLICT);
    assert_eq!(delete(&app, &format!("/mail/batches/{b}"), &staff).await.status(), StatusCode::CONFLICT);
    assert_eq!(
        app.patch(&format!("/mail/batches/{b}"), &staff, "attachment_file_uuid=", true).await.status(),
        StatusCode::CONFLICT
    );
    let page = body(app.get(&format!("/mail/batches/{b}"), Some(&staff)).await).await;
    assert!(page.contains("quedan fijos") && !page.contains("hx-patch=\"/mail/batches/"), "locked: no autosave fields");
    // A resend of a sent e-mail is a user action: a second outbox row with a new idempotency key.
    post(&app, &format!("/mail/emails/{e}/send"), &staff, "").await;
    assert_eq!(app.count(&format!("SELECT COUNT(*) FROM mail_outbox WHERE email_uuid = '{e}'")), 2);
    // A draft batch is deleted with its e-mails.
    let draft = batch(&app, 45);
    assert_eq!(delete(&app, &format!("/mail/batches/{draft}"), &staff).await.status(), StatusCode::SEE_OTHER);
    assert_eq!(app.count(&format!("SELECT COUNT(*) FROM mail_emails WHERE batch_uuid = '{draft}'")), 0);
}

// ================================================================================================================
// BR-MAIL-05: the summary text on UI-25 and UI-26
// ================================================================================================================

#[tokio::test]
async fn br_mail_05_summary_text_on_the_pages() {
    let (app, _) = test_app(Some("andres.demo37@ejemplo.com"), 0);
    let staff = app.staff().await;
    let page = body(app.get("/mail/batches", Some(&staff)).await).await;
    assert!(
        page.contains(">9 enviados</span>") && page.contains(">3 enviados</span>") && page.contains(">Nuevo</span>")
    );
    let b = new_batch(&app, &staff).await;
    write_message(&app, &staff, &b).await;
    let e = email_of(&app, &b, "Andrés Demo");
    post(&app, &format!("/mail/emails/{e}/send"), &staff, "").await;
    let page = body(app.get(&format!("/mail/batches/{b}"), Some(&staff)).await).await;
    assert!(page.contains(">0 enviados 1 error</span>"), "only errors: not «Nuevo»");
    let list = body(app.get("/mail/batches?estatus=errores", Some(&staff)).await).await;
    assert!(list.contains(">0 enviados 1 error</span>") && !list.contains(">9 enviados</span>"));
}

// ================================================================================================================
// T-05-08: no key -> outbox mock, no network
// ================================================================================================================

#[tokio::test]
async fn t05_08_send_without_key_writes_the_outbox() {
    std::env::remove_var("RESEND_API_KEY");
    let cfg = mba_server::config::Config::from_env().unwrap();
    assert!(cfg.resend_api_key.is_none());
    assert!(Mailer::from_config(&cfg).is_mock(), "no key -> OutboxMock (it has no HTTP client and no address)");
    let app = App::new();
    assert_eq!(app.state.mail.kind(), ProviderKind::Mock);
    let staff = app.staff().await;
    let b = batch(&app, 48);
    let before = app.count("SELECT COUNT(*) FROM mail_outbox");
    let e =
        one(&app, &format!("SELECT uuid FROM mail_emails WHERE batch_uuid = '{b}' AND sent = 0 ORDER BY name LIMIT 1"));
    let res = post(&app, &format!("/mail/emails/{e}/send"), &staff, "").await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(app.count("SELECT COUNT(*) FROM mail_outbox"), before + 1, "one outbox row per send");
    let (provider, status, to, html): (String, String, String, String) = app
        .conn()
        .query_row("SELECT provider, status, to_addrs, html FROM mail_outbox WHERE email_uuid = ?1", [&e], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap();
    assert_eq!((provider.as_str(), status.as_str()), ("mock", "mocked"));
    assert!(to.ends_with("@ejemplo.com") && html.contains("Educación Continua NMLS"));
    assert_eq!(app.count(&format!("SELECT sent FROM mail_emails WHERE uuid = '{e}'")), 1);
    // The banner, in plain Spanish, on every mail page; no product or variable name in it.
    for path in ["/mail/batches", &format!("/mail/batches/{b}"), "/mail/outbox", &format!("/mail/emails/{e}/preview")] {
        let page = body(app.get(path, Some(&staff)).await).await;
        assert!(page.contains("<b>Modo demostración:</b> los correos se guardan en la"), "{path}");
        assert!(!page.contains("RESEND"), "{path}");
        assert_eq!(
            page.to_lowercase().matches("mock").count(),
            page.matches("banner mock").count(),
            "{path}: only the CSS class"
        );
    }
    // UI-28: plain status words, no provider chip or filter (one provider), no ids; the first message is open.
    let outbox = body(app.get("/mail/outbox", Some(&staff)).await).await;
    assert!(outbox.contains(">Enviado</span>") && !outbox.contains("Guardado"));
    assert!(
        !outbox.contains(">Demostración<") && !outbox.contains("name=\"proveedor\"") && !outbox.contains("Servicio")
    );
    assert!(!outbox.contains("Mensaje #") && !outbox.contains("Envío #") && !outbox.contains("envío #"));
    assert!(outbox.contains("id=\"ob-read\"") && outbox.contains("aria-selected=\"true\""));
    // A row swaps only the reading pane (htmx), named by the student and the batch title.
    let id = one(&app, &format!("SELECT CAST(id AS TEXT) FROM mail_outbox WHERE email_uuid = '{e}'"));
    let req = axum::http::Request::get(format!("/mail/outbox/{id}"))
        .header("cookie", &staff.cookie)
        .header("hx-request", "true")
        .header("hx-target", "ob-read")
        .body(axum::body::Body::empty())
        .unwrap();
    let pane = body(app.send(req).await).await;
    assert!(pane.trim_start().starts_with("<section class=\"ma-ob-read\" id=\"ob-read\""), "{pane}");
    assert!(!pane.contains("data-ob-list") && pane.contains(">Enviado</span>"));
    let (name, title) = app
        .conn()
        .query_row(
            "SELECT e.name, b.title FROM mail_emails e JOIN mail_batches b ON b.uuid = e.batch_uuid WHERE e.uuid = ?1",
            [&e],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .unwrap();
    assert!(pane.contains(&name) && pane.contains(&format!(">{title}</a>")));
}

// ================================================================================================================
// T-05-09: EXT-01 against a local stub of the Resend API
// ================================================================================================================

#[tokio::test]
async fn t05_09_resend_adapter_contract() {
    let s = stub(vec![
        (200, r#"{"id":"49a3999c-0ce1-4ea6-ab68-afcd6dc2e794"}"#),
        (422, r#"{"statusCode":422,"name":"validation_error","message":"Invalid `to` field."}"#),
    ]);
    let app = resend_app(&s);
    assert_eq!(app.state.mail.kind(), ProviderKind::Resend);
    let staff = app.staff().await;
    let b = new_batch(&app, &staff).await;
    write_message(&app, &staff, &b).await;
    // An attachment goes as base64 content.
    let path = app.db_path.parent().unwrap().join("files/ab/prontuario");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"%PDF-1.4 demo").unwrap();
    app.conn()
        .execute(
            "INSERT INTO stored_files (uuid, filename, mime_type, size_bytes, sha256, storage_path, created_at, created_by)
             VALUES ('f1', 'Prontuario.pdf', 'application/pdf', 13, 'x', 'files/ab/prontuario', '2026-11-30 10:00:00', 'equintana')",
            [],
        )
        .unwrap();
    let res = app.patch(&format!("/mail/batches/{b}"), &staff, "attachment_file_uuid=f1", true).await;
    assert_eq!(res.status(), StatusCode::OK);
    let e = email_of(&app, &b, "Andrés Demo");
    let res = post(&app, &format!("/mail/emails/{e}/send"), &staff, "").await;
    assert!(location(&res).contains("hecho=enviado"));
    let (head, json) = s.seen.lock().unwrap()[0].clone();
    assert!(head.starts_with("POST /emails HTTP/1.1"), "{head}");
    let h = head.to_ascii_lowercase();
    assert!(h.contains(&format!("authorization: bearer {}", KEY.to_ascii_lowercase())), "bearer key");
    assert!(h.contains(&format!("idempotency-key: {e}")), "idempotency key = e-mail uuid");
    assert!(h.contains("user-agent: mba-demo/0.1") && h.contains("content-type: application/json"));
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["from"], "Escuela MBA Demo <escuela@ejemplo.com>");
    assert_eq!(v["to"], serde_json::json!(["andres.demo37@ejemplo.com"]));
    assert_eq!(v["subject"], "Confirmación de su matrícula: Suscripción de Préstamos FHA");
    assert!(v["html"].as_str().unwrap().contains("Hola Andrés Demo Prueba, el examen es el lunes."));
    assert_eq!(v["attachments"][0]["filename"], "Prontuario.pdf");
    assert_eq!(v["attachments"][0]["content"], "JVBERi0xLjQgZGVtbw==");
    assert!(v.get("cc").is_none() && v.get("bcc").is_none(), "empty lists are left out");
    let (status, id): (String, String) = app
        .conn()
        .query_row("SELECT status, provider_message_id FROM mail_outbox WHERE email_uuid = ?1", [&e], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((status.as_str(), id.as_str()), ("sent", "49a3999c-0ce1-4ea6-ab68-afcd6dc2e794"));
    // Provider 422: error = 1 and the provider message on top of error_log.
    let e2 = email_of(&app, &b, "Beatriz");
    post(&app, &format!("/mail/emails/{e2}/send"), &staff, "").await;
    let (error, log): (i64, String) = app
        .conn()
        .query_row("SELECT error, error_log FROM mail_emails WHERE uuid = ?1", [&e2], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    assert_eq!(error, 1);
    assert_eq!(log, "Envío: Invalid `to` field. (422)");
    assert_eq!(
        one(&app, &format!("SELECT provider || '/' || status FROM mail_outbox WHERE email_uuid = '{e2}'")),
        "resend/failed"
    );
    // With a key there is no demo banner.
    assert!(!body(app.get("/mail/outbox", Some(&staff)).await).await.contains("Modo demostración"));
}

// ================================================================================================================
// T-08-18 (AP-13): the key is never in a page, a table or the audit trail
// ================================================================================================================

#[tokio::test]
async fn t08_18_key_never_rendered_stored_or_logged() {
    let s = stub(vec![(200, r#"{"id":"stub-1"}"#)]);
    let app = resend_app(&s);
    let staff = app.staff().await;
    let admin = app.admin().await;
    let b = new_batch(&app, &staff).await;
    write_message(&app, &staff, &b).await;
    let e = email_of(&app, &b, "Andrés Demo");
    post(&app, &format!("/mail/emails/{e}/send"), &staff, "").await;
    assert!(s.seen.lock().unwrap()[0].0.contains(KEY), "the key went to the provider header");
    let outbox_id = one(&app, &format!("SELECT CAST(id AS TEXT) FROM mail_outbox WHERE email_uuid = '{e}'"));
    let tpl = one(&app, "SELECT uuid FROM mail_templates LIMIT 1");
    let pages = [
        "/".to_owned(),
        "/mail/batches".into(),
        format!("/mail/batches/{b}"),
        format!("/mail/emails/{e}/preview"),
        "/mail/outbox".into(),
        format!("/mail/outbox/{outbox_id}"),
        "/admin/mail/templates".into(),
        format!("/admin/mail/templates/{tpl}/preview"),
        "/admin/settings".into(),
    ];
    for who in [&staff, &admin] {
        for p in &pages {
            let html = body(app.get(p, Some(who)).await).await;
            assert!(!html.contains(KEY) && !html.contains("RESEND_API_KEY"), "{p}");
        }
    }
    let dump = seed::dump(&app.conn()).unwrap().join("\n");
    assert!(!dump.contains(KEY), "no table holds the key");
    assert!(!format!("{:?}", app.state.config).contains(KEY));
}

// ================================================================================================================
// T-03-05 (D-05): no SMTP host, SMTP password or licence key in the repository or the seeded database
// ================================================================================================================

fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if p.is_dir() {
            if !matches!(name.as_str(), "target" | ".git" | "node_modules" | "vendor" | "fonts" | "screenshots") {
                walk(&p, out);
            }
        } else if name == "i4_mail.rs" {
            // This file names the forbidden strings on purpose.
        } else if ["rs", "sql", "html", "md", "toml", "js", "css", "json", "txt"]
            .iter()
            .any(|x| name.ends_with(&format!(".{x}")))
        {
            out.push(p);
        }
    }
}

#[test]
fn t03_05_no_smtp_or_licence_secret() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    walk(&root, &mut files);
    assert!(files.len() > 50, "the walk saw the repository");
    // Config keys, columns and settings that would hold the secrets, the 360Works calls that carried them, and
    // anything shaped like an SMTP host name.
    let bad = [
        "smtp_host",
        "smtp_server",
        "smtp_pass",
        "smtp_user",
        "mail_password",
        "licence_key",
        "license_key",
        "emailregister",
        "emailconnectsmtp",
        "pluginregister(",
    ];
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap_or_default().to_lowercase();
        for b in bad {
            assert!(!text.contains(b), "{b} in {}", f.display());
        }
        let host = text.match_indices("smtp.").any(|(i, _)| {
            text[i + 5..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '.')
                .filter(|c| *c == '.')
                .count()
                >= 1
        });
        assert!(!host, "an SMTP host name in {}", f.display());
    }
    let mut conn = mba_server::db::open_in_memory().unwrap();
    seed::run(&mut conn, seed::DEFAULT_SEED).unwrap();
    for line in seed::dump(&conn).unwrap() {
        let low = line.to_lowercase();
        assert!(!low.contains("smtp") && !low.contains("licen"), "{line}");
    }
    // No column of the schema is named for SMTP or a licence.
    let cols: Vec<String> = conn
        .prepare("SELECT m.name || '.' || p.name FROM sqlite_master m JOIN pragma_table_info(m.name) p WHERE m.type = 'table'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    // `license_number` is the NMLS licence of a short-course student, not a plug-in licence key.
    assert!(
        cols.iter().all(|c| !c.contains("smtp") && !c.contains("licence") && !c.contains("license_key")),
        "{cols:?}"
    );
}

/// Seed for Episode 5: five batches from real class rows, no error anywhere, every outbox row from the mock.
#[test]
fn seed_mail_for_the_demo() {
    let mut conn = mba_server::db::open_in_memory().unwrap();
    seed::run(&mut conn, seed::DEFAULT_SEED).unwrap();
    let n = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(n("SELECT COUNT(*) FROM mail_batches"), 5);
    assert_eq!(n("SELECT COUNT(*) FROM mail_emails WHERE error = 1 OR error_log IS NOT NULL"), 0);
    assert_eq!(n("SELECT COUNT(*) FROM mail_outbox WHERE status <> 'mocked' OR error IS NOT NULL"), 0);
    assert_eq!(n("SELECT COUNT(*) FROM mail_outbox"), n("SELECT COUNT(*) FROM mail_emails WHERE sent = 1"));
    assert_eq!(n("SELECT COUNT(*) FROM mail_templates WHERE name IS NULL"), 0);
    assert_eq!(n("SELECT COUNT(*) FROM mail_profiles WHERE is_default = 1"), 1);
    // Real subjects (not "<course> · <date>"), sent before the class they announce (all classes are on or after
    // 23 Nov 2026; the last seed send is 21 Nov 2026), and the outbox subject is the batch subject.
    assert_eq!(n("SELECT COUNT(*) FROM mail_batches WHERE title LIKE '% · %'"), 0);
    assert_eq!(n("SELECT COUNT(*) FROM mail_outbox WHERE created_at >= '2026-11-22'"), 0);
    assert_eq!(
        n("SELECT COUNT(*) FROM mail_outbox o JOIN mail_emails e ON e.uuid = o.email_uuid
            JOIN mail_batches b ON b.uuid = e.batch_uuid WHERE o.subject <> b.title"),
        0
    );
}
