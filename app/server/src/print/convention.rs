//! OP-RPT-01: the 25 convention print pages (UI-34). Scope: `?event=` (default: the next active event), and per page
//! `?registration=`, `?event_item=`, `?sponsor=`, `?qty=`, `?hotel_only=`. A registration, item or sponsor that is
//! not of the event gives the empty page (scope from the server).

use super::text::{date_es, date_short, date_tiny, list_to_sentence_es, time_12, usd};
use super::{
    col, letter_page, letters, org, qty, texts, tv, BillLine, BillReg, Billing, Body, Ctx, DocDef, Label, Labels, Opts,
    ScopeKind, Section, Sheet, ADDRESS, BADGE, BOTTLE, BOX, NO_OPTS, TICKET,
};
use crate::error::AppError;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;

type R = Result<Body, AppError>;

const fn doc(
    slug: &'static str,
    title: &'static str,
    group: &'static str,
    opts: Opts,
    build: fn(&mut Ctx) -> R,
) -> DocDef {
    DocDef { slug, title, group, scope: ScopeKind::Event, opts, build }
}
const HOTEL: Opts = Opts { qty: None, hotel: Some(true) };
const fn q(n: i64) -> Opts {
    Opts { qty: Some(n), hotel: None }
}

/// The 25 pages of `05_api_design_appendix.md` §1, in its order. Groups drive the "Impreso" picker.
pub static DOCS: &[DocDef] = &[
    doc("lista-solicitudes-de-auspicio", "Lista de solicitudes de auspicio", "Auspiciadores", NO_OPTS, sponsor_list),
    doc("carta-auspicio-espanol", "Carta de auspicio (español)", "Auspiciadores", NO_OPTS, sponsor_letter_es),
    doc("carta-auspicio-ingles", "Carta de auspicio (inglés)", "Auspiciadores", NO_OPTS, sponsor_letter_en),
    doc("labels-carta-auspiciadores", "Etiquetas para cartas de auspicio", "Auspiciadores", NO_OPTS, sponsor_labels),
    doc("lista-de-convencionistas-imprimir", "Lista de convencionistas", "Listas", HOTEL, convencionistas),
    doc("registro-puerta", "Registro en puerta", "Listas", NO_OPTS, door_list),
    doc("reporte-de-mesas", "Reporte de mesas", "Listas", NO_OPTS, tables_report),
    doc("lista-de-facturacion", "Lista de facturación", "Facturación", NO_OPTS, billing_list),
    doc(
        "lista-de-facturacion-por-actividad",
        "Lista de facturación por actividad",
        "Facturación",
        NO_OPTS,
        billing_by_item,
    ),
    doc("carta-de-confirmacion", "Carta de confirmación", "Cartas y certificados", HOTEL, confirmation_letter),
    doc("certificado-seminario", "Certificado de seminario", "Cartas y certificados", NO_OPTS, seminar_certificate),
    doc("registro-convencionista", "Registro de convencionista", "Facturación", NO_OPTS, registration_sheet),
    doc("factura-convencionista", "Facturas de afiliados", "Facturación", NO_OPTS, invoices_afiliado),
    doc("factura-individual", "Facturas de individuos", "Facturación", NO_OPTS, invoices_individuo),
    doc("registro-de-asistencia", "Registro de asistencia", "Listas", NO_OPTS, attendance_sheet),
    doc("name-badge-principal", "Badges de convencionistas", "Badges y etiquetas", HOTEL, badges),
    doc("name-badge-acompanante", "Badges de acompañantes", "Badges y etiquetas", HOTEL, guest_badges),
    doc("labels-sobres", "Etiquetas para sobres", "Badges y etiquetas", NO_OPTS, envelope_labels),
    doc(
        "labels-paquete-de-convencion",
        "Etiquetas de paquete de convención",
        "Badges y etiquetas",
        HOTEL,
        package_labels,
    ),
    doc("labels-mesa", "Etiquetas de mesa", "Badges y etiquetas", NO_OPTS, table_labels),
    doc("labels-botellas-agua", "Etiquetas para botellas de agua", "Badges y etiquetas", q(14), bottle_labels),
    doc("labels-cajas", "Etiquetas para cajas", "Badges y etiquetas", q(10), box_labels),
    doc("boletos-convencion", "Boletos de la convención", "Boletos", NO_OPTS, tickets),
    doc("boletos-rifas-exhibidores", "Boletos de rifa de exhibidores", "Boletos", q(20), raffle_tickets),
    doc("lista-de-facturacion-por-plan", "Lista de facturación por plan", "Facturación", NO_OPTS, billing_by_plan),
];

// ---------------------------------------------------------------------------------------------------------------
// Scope
// ---------------------------------------------------------------------------------------------------------------

pub struct Ev {
    pub uuid: String,
    pub name: String,
    pub start: String,
    pub end: String,
    pub location: String,
}

/// `?event=`, else the next active event (the first one that has not ended), else the latest one.
pub fn event(conn: &Connection, wanted: Option<&str>) -> rusqlite::Result<Option<Ev>> {
    let map = |r: &rusqlite::Row| {
        Ok(Ev {
            uuid: r.get(0)?,
            name: r.get(1)?,
            start: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            end: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            location: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
        })
    };
    let cols = "SELECT uuid, name, date_start, COALESCE(date_end, date_start), location FROM events";
    if let Some(u) = wanted {
        return conn.query_row(&format!("{cols} WHERE uuid = ?1"), [u], map).optional();
    }
    let today = crate::clock::now_text()[..10].to_owned();
    conn.query_row(
        &format!(
            "{cols} ORDER BY (status = 'Activo' AND COALESCE(date_end, date_start) >= ?1) DESC,
                       CASE WHEN COALESCE(date_end, date_start) >= ?1 THEN date_start END ASC, date_start DESC LIMIT 1"
        ),
        [today],
        map,
    )
    .optional()
}

/// Resolves the event into the context (label, picker, Volver). `None`: the empty page text is set.
fn scope(ctx: &mut Ctx) -> Result<Option<Ev>, AppError> {
    // A registration link without an event takes the registration's own event.
    let from_reg: Option<String> = match (ctx.p.get("event"), ctx.p.get("registration")) {
        (None, Some(r)) => ctx
            .conn
            .query_row("SELECT event_uuid FROM registration WHERE uuid = ?1", [r], |x| x.get::<_, Option<String>>(0))
            .optional()?
            .flatten(),
        _ => None,
    };
    let ev = event(ctx.conn, ctx.p.get("event").or(from_reg.as_deref()))?;
    match &ev {
        Some(e) => {
            ctx.scope_label = e.name.clone();
            ctx.scope_id = e.uuid.clone();
            ctx.back = (format!("/events/{}", e.uuid), e.name.clone());
        }
        None => ctx.empty_text = "La convención no existe.".into(),
    }
    Ok(ev)
}

fn date_range(e: &Ev) -> String {
    if e.end.is_empty() || e.end == e.start {
        date_es(&e.start)
    } else {
        format!("{} al {}", date_es(&e.start), date_es(&e.end))
    }
}

/// One registration of the event with its person and totals.
pub struct Reg {
    pub uuid: String,
    pub number: i64,
    pub first: String,
    pub last: String,
    pub company: String,
    pub email: String,
    pub phone: String,
    pub address: String,
    pub city_line: String,
    pub badge: String,
    pub status: String,
    pub payer: String,
    pub plan: String,
    pub total: i64,
    pub paid: i64,
    pub balance: i64,
    pub has_hotel: bool,
    pub arrival: String,
    pub departure: String,
    pub guests: i64,
    pub plan_price: i64,
}

impl Reg {
    pub fn name(&self) -> String {
        format!("{} {}", self.first, self.last).trim().to_owned()
    }
    fn badge_name(&self) -> String {
        if self.badge.trim().is_empty() {
            self.name()
        } else {
            self.badge.clone()
        }
    }
}

#[derive(Default)]
struct RegFilter<'a> {
    registration: Option<&'a str>,
    hotel_only: bool,
    payer: Option<&'a str>,
    /// Leave out cancelled registrations (badges, labels, letters, tickets, door list).
    active: bool,
    order_by_name: bool,
}

fn regs(conn: &Connection, event: &str, f: &RegFilter) -> rusqlite::Result<Vec<Reg>> {
    let order = if f.order_by_name { "p.name_last, p.name_first" } else { "r.registration_number" };
    let sql = format!(
        "SELECT r.uuid, r.registration_number, COALESCE(p.name_first, ''), COALESCE(p.name_last, ''),
                COALESCE(p.company, ''), COALESCE(p.email, ''), COALESCE(p.phone1, ''), COALESCE(p.address, ''),
                TRIM(COALESCE(p.city, '') || ', ' || COALESCE(p.state, '') || ' ' || COALESCE(p.zip, ''), ', '),
                COALESCE(p.name_badge, ''), r.status, COALESCE(r.costeado_por, ''), COALESCE(pk.name, ''),
                t.total, t.payment_total, t.balance, t.has_hotel, COALESCE(t.arrival_date, ''),
                COALESCE(t.departure_date, ''), t.guests_count,
                COALESCE((SELECT vp.price FROM v_package_price vp WHERE vp.package_uuid = r.package_uuid), 0)
           FROM registration r JOIN people p ON p.uuid = r.person_uuid
           JOIN v_registration_totals t ON t.registration_uuid = r.uuid
           LEFT JOIN packages pk ON pk.uuid = r.package_uuid
          WHERE r.event_uuid = ?1
            AND (?2 IS NULL OR r.uuid = ?2)
            AND (?3 = 0 OR t.has_hotel = 1)
            AND (?4 IS NULL OR r.costeado_por = ?4)
            AND (?5 = 0 OR r.status <> 'Canceló')
          ORDER BY {order}"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![event, f.registration, f.hotel_only as i64, f.payer, f.active as i64], |r| {
        Ok(Reg {
            uuid: r.get(0)?,
            number: r.get::<_, Option<i64>>(1)?.unwrap_or_default(),
            first: r.get(2)?,
            last: r.get(3)?,
            company: r.get(4)?,
            email: r.get(5)?,
            phone: r.get(6)?,
            address: r.get(7)?,
            city_line: r.get(8)?,
            badge: r.get(9)?,
            status: r.get(10)?,
            payer: r.get(11)?,
            plan: r.get(12)?,
            total: r.get(13)?,
            paid: r.get(14)?,
            balance: r.get(15)?,
            has_hotel: r.get::<_, i64>(16)? == 1,
            arrival: r.get(17)?,
            departure: r.get(18)?,
            guests: r.get(19)?,
            plan_price: r.get(20)?,
        })
    })?;
    let mut out: Vec<Reg> = rows.collect::<Result<_, _>>()?;
    // Check-out is the morning after the last hotel night (an item keeps its check-in date, BR-EVT-01).
    let mut hotel = conn.prepare(
        "SELECT event_item_name, date_start FROM v_registration_item_lines WHERE registration_uuid = ?1 AND is_hotel = 1",
    )?;
    for r in out.iter_mut().filter(|r| r.has_hotel) {
        let nights: Vec<(String, Option<String>)> =
            hotel.query_map([&r.uuid], |x| Ok((x.get(0)?, x.get(1)?)))?.collect::<Result<_, _>>()?;
        if let Some(last) = nights
            .iter()
            .filter_map(|(n, d)| {
                let d = chrono::NaiveDate::parse_from_str(d.as_deref()?, "%Y-%m-%d").ok()?;
                Some(d + chrono::Duration::days(self::nights(n)))
            })
            .max()
        {
            r.departure = last.format("%Y-%m-%d").to_string();
        }
    }
    Ok(out)
}

/// The registrations of a page with the common filters of the query (`?registration=`, `?hotel_only=`).
fn regs_for(
    ctx: &Ctx,
    ev: &Ev,
    hotel_default: Option<bool>,
    active: bool,
    by_name: bool,
) -> rusqlite::Result<Vec<Reg>> {
    let hotel_only = hotel_default.is_some_and(|d| ctx.p.flag("hotel_only", d));
    regs(
        ctx.conn,
        &ev.uuid,
        &RegFilter { registration: ctx.p.get("registration"), hotel_only, payer: None, active, order_by_name: by_name },
    )
}

fn hotel_note(ctx: &Ctx, default: bool) -> &'static str {
    if ctx.p.flag("hotel_only", default) {
        "Solo registros con hotel. "
    } else {
        ""
    }
}

/// The empty text of a registration page.
fn no_regs(ctx: &mut Ctx, ev: &Ev, default_hotel: Option<bool>) -> Body {
    let hotel = default_hotel.is_some_and(|d| ctx.p.flag("hotel_only", d));
    let t = if ctx.p.get("registration").is_some() {
        format!("El registro no pertenece a {} o no aplica a este impreso.", ev.name)
    } else if hotel {
        format!("{} no tiene registros con hotel. Quite el filtro «Solo registros con hotel» para ver todos.", ev.name)
    } else {
        format!("{} no tiene registros para este impreso.", ev.name)
    };
    ctx.empty(t)
}

/// An item line of a registration (v_registration_item_lines + the stored attributes).
struct Line {
    reg: String,
    item: String,
    kind: String,
    name: String,
    room: String,
    d1: String,
    d2: String,
    t1: String,
    t2: String,
    price: i64,
    qty: i64,
    total: i64,
    in_plan: bool,
    mesa: String,
    hotel: bool,
}

fn lines(conn: &Connection, event: &str) -> rusqlite::Result<Vec<Line>> {
    let mut stmt = conn.prepare(
        "SELECT l.registration_uuid, l.event_item_uuid, l.event_type, l.event_item_name, COALESCE(ei.location_room, ''),
                COALESCE(l.date_start, ''), COALESCE(l.date_end, ''), COALESCE(l.time_start, ''), COALESCE(l.time_end, ''),
                l.price, l.ticket_qty, l.total, l.from_package, COALESCE(ri.mesa, ''), l.is_hotel
           FROM v_registration_item_lines l
           JOIN registration_items ri ON ri.uuid = l.uuid
           JOIN event_items ei ON ei.uuid = l.event_item_uuid
          WHERE l.event_uuid = ?1
          ORDER BY l.date_start, l.time_start, ei.sort_order",
    )?;
    let rows = stmt.query_map([event], |r| {
        Ok(Line {
            reg: r.get(0)?,
            item: r.get(1)?,
            kind: r.get(2)?,
            name: r.get(3)?,
            room: r.get(4)?,
            d1: r.get(5)?,
            d2: r.get(6)?,
            t1: r.get(7)?,
            t2: r.get(8)?,
            price: r.get(9)?,
            qty: r.get(10)?,
            total: r.get(11)?,
            in_plan: r.get::<_, i64>(12)? == 1,
            mesa: r.get(13)?,
            hotel: r.get::<_, i64>(14)? == 1,
        })
    })?;
    rows.collect()
}

fn lines_by_reg(conn: &Connection, event: &str) -> rusqlite::Result<HashMap<String, Vec<Line>>> {
    let mut m: HashMap<String, Vec<Line>> = HashMap::new();
    for l in lines(conn, event)? {
        m.entry(l.reg.clone()).or_default().push(l);
    }
    Ok(m)
}

/// Hotel nights end the next day (the item keeps its check-in date, BR-EVT-01).
fn bill_line(l: &Line) -> BillLine {
    let d2 = if l.hotel {
        chrono::NaiveDate::parse_from_str(&l.d1, "%Y-%m-%d")
            .map(|d| (d + chrono::Duration::days(nights(&l.name))).format("%Y-%m-%d").to_string())
            .unwrap_or_default()
    } else {
        l.d2.clone()
    };
    BillLine {
        kind: l.kind.clone(),
        name: l.name.clone(),
        d1: date_tiny(&l.d1),
        t1: if l.hotel { String::new() } else { time_12(&l.t1) },
        d2: date_tiny(&d2),
        t2: if l.hotel { String::new() } else { time_12(&l.t2) },
        cost: l.price,
        qty: l.qty,
        total: if l.in_plan { l.price * l.qty } else { l.total },
        in_plan: l.in_plan,
    }
}

/// Nights of a hotel item: "Hotel Demo Plaza (2 noches)" is two, any other hotel item one.
fn nights(name: &str) -> i64 {
    name.split('(')
        .nth(1)
        .and_then(|x| x.split_whitespace().next())
        .and_then(|n| n.parse::<i64>().ok())
        .filter(|n| (1..=14).contains(n))
        .unwrap_or(1)
}

/// A plan registration starts with the plan price; the plan's own items then read "en plan" (BR-REG-04, BR-REG-05).
fn plan_line(r: &Reg) -> Option<BillLine> {
    (!r.plan.is_empty()).then(|| BillLine {
        kind: "Plan".into(),
        name: r.plan.clone(),
        d1: String::new(),
        t1: String::new(),
        d2: String::new(),
        t2: String::new(),
        cost: r.plan_price,
        qty: 1,
        total: r.plan_price,
        in_plan: false,
    })
}

fn guests_of(conn: &Connection, reg: &str) -> rusqlite::Result<Vec<(String, String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT TRIM(COALESCE(name_first, '') || ' ' || COALESCE(name_last, '')), COALESCE(name_badge, ''),
                COALESCE(company, '')
           FROM registration_guests WHERE registration_uuid = ?1 ORDER BY name_last, name_first",
    )?;
    let rows = stmt.query_map([reg], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    rows.collect()
}

fn payments_of(conn: &Connection, reg: &str) -> rusqlite::Result<Vec<(String, String, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT created_at, COALESCE(payment_type, '') || COALESCE(' ' || payment_number, ''), payment
           FROM payments WHERE registration_uuid = ?1 AND voided_at IS NULL ORDER BY created_at",
    )?;
    let rows = stmt.query_map([reg], |r| Ok((date_short(&r.get::<_, String>(0)?), r.get(1)?, r.get(2)?)))?;
    rows.collect()
}

fn bill_reg(conn: &Connection, r: &Reg, ls: &[Line], with_extra: bool) -> rusqlite::Result<BillReg> {
    let invoice: Option<i64> = conn
        .query_row("SELECT MIN(invoice_number) FROM registration_items WHERE registration_uuid = ?1", [&r.uuid], |x| {
            x.get(0)
        })
        .optional()?
        .flatten();
    let (guests, payments, bill_to) = if with_extra {
        let g: Vec<String> = guests_of(conn, &r.uuid)?.into_iter().map(|g| g.0).collect();
        let mut to = Vec::new();
        if r.payer == "Afiliado" && !r.company.is_empty() {
            to.push(r.company.clone());
            to.push(format!("Atención: {}", r.name()));
        } else {
            to.push(r.name());
            if !r.company.is_empty() {
                to.push(r.company.clone());
            }
        }
        to.extend([r.address.clone(), r.city_line.clone(), r.email.clone()].into_iter().filter(|s| !s.is_empty()));
        (list_to_sentence_es(&g), payments_of(conn, &r.uuid)?, to)
    } else {
        (String::new(), Vec::new(), Vec::new())
    };
    Ok(BillReg {
        number: r.number,
        name: r.name(),
        company: r.company.clone(),
        status: r.status.clone(),
        plan: r.plan.clone(),
        invoice: invoice.map(|i| i.to_string()).unwrap_or_default(),
        payer: r.payer.clone(),
        bill_to,
        guests,
        lines: plan_line(r).into_iter().chain(ls.iter().map(bill_line)).collect(),
        total: r.total,
        paid: r.paid,
        balance: r.balance,
        payments,
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Sponsors
// ---------------------------------------------------------------------------------------------------------------

struct Sponsor {
    uuid: String,
    name: String,
    kind: String,
    title: String,
    contact: String,
    phone: String,
    address: String,
    city_line: String,
    requested: i64,
    received: i64,
    promised: i64,
}

fn sponsors(ctx: &Ctx, ev: &Ev) -> rusqlite::Result<Vec<Sponsor>> {
    let mut stmt = ctx.conn.prepare(
        "SELECT uuid, sponsor_name, COALESCE(type, ''), COALESCE(title, ''), COALESCE(contact_name, ''),
                COALESCE(phone, ''), COALESCE(address, ''),
                TRIM(COALESCE(city, '') || ', ' || COALESCE(state, '') || ' ' || COALESCE(zip, ''), ', '),
                COALESCE(requested_amount, 0), COALESCE(amount_received, 0), COALESCE(promised, 0)
           FROM sponsor WHERE event_uuid = ?1 AND (?2 IS NULL OR uuid = ?2)
          ORDER BY CASE type WHEN 'Platino' THEN 1 WHEN 'Oro' THEN 2 WHEN 'Plata' THEN 3 WHEN 'Bronce' THEN 4 ELSE 5 END,
                   sponsor_name",
    )?;
    let rows = stmt.query_map(params![ev.uuid, ctx.p.get("sponsor")], |r| {
        Ok(Sponsor {
            uuid: r.get(0)?,
            name: r.get(1)?,
            kind: r.get(2)?,
            title: r.get(3)?,
            contact: r.get(4)?,
            phone: r.get(5)?,
            address: r.get(6)?,
            city_line: r.get(7)?,
            requested: r.get(8)?,
            received: r.get(9)?,
            promised: r.get(10)?,
        })
    })?;
    rows.collect()
}

fn no_sponsors(ctx: &mut Ctx, ev: &Ev) -> Body {
    let t = if ctx.p.get("sponsor").is_some() {
        format!("El auspiciador no pertenece a {}.", ev.name)
    } else {
        format!("{} no tiene auspiciadores.", ev.name)
    };
    ctx.empty(t)
}

fn sponsor_list(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let ss = sponsors(ctx, &ev)?;
    if ss.is_empty() {
        return Ok(no_sponsors(ctx, &ev));
    }
    let mut sec = Section::new(
        "",
        vec![
            col("Auspiciador", "", ""),
            col("Categoría", "", "10%"),
            col("Contacto", "", "22%"),
            col("Teléfono", "", "13%"),
            col("Solicitado", "money", "11%"),
            col("Recibido", "money", "11%"),
            col("Prometido", "money", "11%"),
        ],
    );
    let (mut a, mut b, mut c) = (0, 0, 0);
    for s in &ss {
        a += s.requested;
        b += s.received;
        c += s.promised;
        sec.rows.push(vec![
            s.name.clone(),
            s.kind.clone(),
            format!("{} {}", s.title, s.contact).trim().to_owned(),
            s.phone.clone(),
            usd(s.requested),
            usd(s.received),
            usd(s.promised),
        ]);
    }
    sec.total = Some(vec![
        format!("{} auspiciadores", ss.len()),
        String::new(),
        String::new(),
        String::new(),
        usd(a),
        usd(b),
        usd(c),
    ]);
    Ok(Body::Sheets(vec![Sheet {
        heading: "Lista de solicitudes de auspicio".into(),
        sub: ev.name.clone(),
        kv: vec![("Fecha".into(), date_range(&ev)), ("Lugar".into(), ev.location.clone())],
        sections: vec![sec],
        ..Default::default()
    }]))
}

fn sponsor_letters(ctx: &mut Ctx, english: bool) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let ss = sponsors(ctx, &ev)?;
    if ss.is_empty() {
        return Ok(no_sponsors(ctx, &ev));
    }
    let o = org(ctx.conn, "convention")?;
    let body = texts::body(ctx.conn, if english { "mba.sponsor_letter_en" } else { "mba.sponsor_letter" })?;
    let mut pages = Vec::new();
    for s in &ss {
        let greeting: Option<String> =
            ctx.conn.query_row("SELECT greeting FROM sponsor WHERE uuid = ?1", [&s.uuid], |r| r.get(0))?;
        let values = HashMap::from([
            ("nombre".to_owned(), tv(format!("{} {}", s.title, s.contact))),
            ("saludo".to_owned(), tv(greeting.unwrap_or_default())),
            ("compania".to_owned(), tv(&s.name)),
            ("auspiciador".to_owned(), tv(&s.name)),
            ("categoria".to_owned(), tv(if english { category_en(&s.kind) } else { s.kind.clone() })),
            ("monto_solicitado".to_owned(), rusqlite::types::Value::Integer(s.requested)),
            ("monto_recibido".to_owned(), rusqlite::types::Value::Integer(s.received)),
            ("monto_prometido".to_owned(), rusqlite::types::Value::Integer(s.promised)),
            ("evento".to_owned(), tv(&ev.name)),
            ("fecha".to_owned(), tv(&ev.start)),
            ("fecha_fin".to_owned(), tv(&ev.end)),
            ("lugar".to_owned(), tv(&ev.location)),
        ]);
        pages.push(letter_page("convention", &body, &values, &o, english, true));
    }
    Ok(letters("letter", &o, pages))
}

fn category_en(k: &str) -> String {
    match k {
        "Platino" => "Platinum",
        "Oro" => "Gold",
        "Plata" => "Silver",
        "Bronce" => "Bronze",
        _ => "Sponsor",
    }
    .to_owned()
}

fn sponsor_letter_es(ctx: &mut Ctx) -> R {
    sponsor_letters(ctx, false)
}

fn sponsor_letter_en(ctx: &mut Ctx) -> R {
    sponsor_letters(ctx, true)
}

fn sponsor_labels(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let ss = sponsors(ctx, &ev)?;
    if ss.is_empty() {
        return Ok(no_sponsors(ctx, &ev));
    }
    let cells = ss
        .iter()
        .map(|s| Label {
            top: String::new(),
            big: format!("{} {}", s.title, s.contact).trim().to_owned(),
            lines: [s.name.clone(), s.address.clone(), s.city_line.clone()]
                .into_iter()
                .filter(|x| !x.is_empty())
                .collect(),
            foot: String::new(),
        })
        .collect();
    Ok(Body::Labels(Labels::new(ADDRESS, cells)))
}

// ---------------------------------------------------------------------------------------------------------------
// Lists
// ---------------------------------------------------------------------------------------------------------------

fn convencionistas(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs = regs_for(ctx, &ev, Some(true), true, true)?;
    if rs.is_empty() {
        return Ok(no_regs(ctx, &ev, Some(true)));
    }
    let mut sec = Section::new(
        "",
        vec![
            col("Registro", "num", "8%"),
            col("Nombre", "", ""),
            col("Compañía", "", "24%"),
            col("Plan", "", "17%"),
            col("Llegada", "", "9%"),
            col("Salida", "", "9%"),
            col("Invitados", "num", "8%"),
        ],
    );
    let mut guests = 0;
    for r in &rs {
        guests += r.guests;
        sec.rows.push(vec![
            r.number.to_string(),
            r.name(),
            r.company.clone(),
            if r.plan.is_empty() { "Sin plan".into() } else { r.plan.clone() },
            date_short(&r.arrival),
            date_short(&r.departure),
            r.guests.to_string(),
        ]);
    }
    sec.total = Some(vec![
        String::new(),
        format!("{} convencionistas · {} personas", rs.len(), rs.len() as i64 + guests),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        guests.to_string(),
    ]);
    Ok(Body::Sheets(vec![Sheet {
        heading: "Lista de convencionistas".into(),
        sub: ev.name.clone(),
        kv: vec![("Fecha".into(), date_range(&ev)), ("Lugar".into(), ev.location.clone())],
        sections: vec![sec],
        note: format!("{}No incluye registros cancelados.", hotel_note(ctx, true)),
        ..Default::default()
    }]))
}

fn door_list(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs = regs_for(ctx, &ev, None, true, true)?;
    if rs.is_empty() {
        return Ok(no_regs(ctx, &ev, None));
    }
    let mut sec = Section::new(
        "",
        vec![
            col("Nombre", "", ""),
            col("Compañía", "", "26%"),
            col("Registro", "num", "8%"),
            col("Invitados", "num", "8%"),
            col("Balance", "money", "11%"),
            col("Asistió", "sign", "10%"),
        ],
    );
    for r in &rs {
        sec.rows.push(vec![
            format!("{}, {}", r.last, r.first),
            r.company.clone(),
            r.number.to_string(),
            r.guests.to_string(),
            usd(r.balance),
            String::new(),
        ]);
    }
    sec.total = Some(vec![
        format!("{} registros", rs.len()),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
    ]);
    Ok(Body::Sheets(vec![Sheet {
        heading: "Registro en puerta".into(),
        sub: ev.name.clone(),
        kv: vec![("Fecha".into(), date_range(&ev)), ("Lugar".into(), ev.location.clone())],
        sections: vec![sec],
        note: "Marque «Asistió» al entregar el paquete. Un balance pendiente se cobra en la mesa de registro.".into(),
        ..Default::default()
    }]))
}

fn tables_report(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let names: HashMap<String, Reg> =
        regs_for(ctx, &ev, None, true, false)?.into_iter().map(|r| (r.uuid.clone(), r)).collect();
    type Seat = (String, String, String, i64);
    let mut by_item: Vec<(String, String, Vec<Seat>)> = Vec::new();
    for l in lines(ctx.conn, &ev.uuid)? {
        if l.mesa.is_empty() || ctx.p.get("event_item").is_some_and(|i| i != l.item) {
            continue;
        }
        let Some(r) = names.get(&l.reg) else { continue };
        let title = format!("{} · {} {}", l.name, date_short(&l.d1), time_12(&l.t1));
        match by_item.iter_mut().find(|x| x.0 == l.item) {
            Some(x) => x.2.push((l.mesa.clone(), r.name(), r.company.clone(), l.qty)),
            None => by_item.push((l.item.clone(), title, vec![(l.mesa.clone(), r.name(), r.company.clone(), l.qty)])),
        }
    }
    if by_item.is_empty() {
        return Ok(ctx.empty(format!("{} no tiene mesas asignadas.", ev.name)));
    }
    let mut sections = Vec::new();
    for (_, title, mut rows) in by_item {
        rows.sort_by(|a, b| {
            a.0.parse::<i64>().unwrap_or(i64::MAX).cmp(&b.0.parse::<i64>().unwrap_or(i64::MAX)).then(a.1.cmp(&b.1))
        });
        let mut sec = Section::new(
            title,
            vec![
                col("Mesa", "num", "9%"),
                col("Nombre", "", ""),
                col("Compañía", "", "34%"),
                col("Personas", "num", "10%"),
            ],
        );
        let people: i64 = rows.iter().map(|r| r.3).sum();
        for (m, n, c, q) in &rows {
            sec.rows.push(vec![m.clone(), n.clone(), c.clone(), q.to_string()]);
        }
        sec.total = Some(vec![String::new(), format!("{} registros", rows.len()), String::new(), people.to_string()]);
        sections.push(sec);
    }
    Ok(Body::Sheets(vec![Sheet {
        heading: "Reporte de mesas".into(),
        sub: ev.name.clone(),
        kv: vec![("Fecha".into(), date_range(&ev)), ("Lugar".into(), ev.location.clone())],
        sections,
        ..Default::default()
    }]))
}

fn attendance_sheet(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs = regs_for(ctx, &ev, None, true, true)?;
    let item = match ctx.p.get("event_item") {
        Some(i) => ctx
            .conn
            .query_row("SELECT name FROM event_items WHERE uuid = ?1 AND event_uuid = ?2", [i, &ev.uuid], |r| {
                r.get::<_, String>(0)
            })
            .optional()?,
        None => None,
    };
    let with_item: Option<Vec<String>> = match ctx.p.get("event_item") {
        Some(i) => Some(lines(ctx.conn, &ev.uuid)?.into_iter().filter(|l| l.item == i).map(|l| l.reg).collect()),
        None => None,
    };
    let rs: Vec<Reg> = rs.into_iter().filter(|r| with_item.as_ref().is_none_or(|w| w.contains(&r.uuid))).collect();
    if rs.is_empty() {
        return Ok(no_regs(ctx, &ev, None));
    }
    let mut sec = Section::new(
        "",
        vec![col("", "num", "5%"), col("Nombre", "", "30%"), col("Compañía", "", "27%"), col("Firma", "sign", "")],
    );
    for (i, r) in rs.iter().enumerate() {
        sec.rows.push(vec![(i + 1).to_string(), r.name(), r.company.clone(), String::new()]);
    }
    let mut kv = vec![("Fecha".into(), date_range(&ev)), ("Lugar".into(), ev.location.clone())];
    if let Some(n) = item {
        kv.insert(0, ("Actividad".into(), n));
    }
    Ok(Body::Sheets(vec![Sheet {
        heading: "Registro de asistencia".into(),
        sub: ev.name.clone(),
        kv,
        sections: vec![sec],
        ..Default::default()
    }]))
}

// ---------------------------------------------------------------------------------------------------------------
// Billing
// ---------------------------------------------------------------------------------------------------------------

fn billing_list(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs = regs_for(ctx, &ev, None, false, false)?;
    if rs.is_empty() {
        return Ok(no_regs(ctx, &ev, None));
    }
    let by = lines_by_reg(ctx.conn, &ev.uuid)?;
    let mut out = Vec::new();
    let (mut t, mut p, mut b) = (0, 0, 0);
    for r in &rs {
        t += r.total;
        p += r.paid;
        b += r.balance;
        out.push(bill_reg(ctx.conn, r, by.get(&r.uuid).map(Vec::as_slice).unwrap_or(&[]), false)?);
    }
    if let Some(one) = rs.first().filter(|_| ctx.p.get("registration").is_some()) {
        ctx.back = (format!("/registrations/{}", one.uuid), format!("Registro {}", one.number));
    }
    Ok(Body::Billing(Billing {
        doc: "Lista de Facturación".into(),
        event: ev.name.clone(),
        grand: Some((rs.len(), t, p, b)),
        regs: out,
        per_page: false,
    }))
}

fn invoices(ctx: &mut Ctx, payer: &'static str) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    // BR-RPT-01: Individuo prints the individual invoice, Afiliado the company invoice.
    let rs = regs(
        ctx.conn,
        &ev.uuid,
        &RegFilter { registration: ctx.p.get("registration"), payer: Some(payer), active: true, ..Default::default() },
    )?;
    if rs.is_empty() {
        let who = if payer == "Afiliado" { "pagados por afiliado" } else { "pagados por individuo" };
        return Ok(ctx.empty(format!("{} no tiene registros {who}.", ev.name)));
    }
    let by = lines_by_reg(ctx.conn, &ev.uuid)?;
    let mut out = Vec::new();
    for r in &rs {
        out.push(bill_reg(ctx.conn, r, by.get(&r.uuid).map(Vec::as_slice).unwrap_or(&[]), true)?);
    }
    Ok(Body::Billing(Billing { doc: "Factura".into(), event: ev.name.clone(), grand: None, regs: out, per_page: true }))
}

fn invoices_afiliado(ctx: &mut Ctx) -> R {
    invoices(ctx, "Afiliado")
}

fn invoices_individuo(ctx: &mut Ctx) -> R {
    invoices(ctx, "Individuo")
}

fn registration_sheet(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs = regs_for(ctx, &ev, None, true, true)?;
    if rs.is_empty() {
        return Ok(no_regs(ctx, &ev, None));
    }
    let by = lines_by_reg(ctx.conn, &ev.uuid)?;
    let mut out = Vec::new();
    for r in &rs {
        out.push(bill_reg(ctx.conn, r, by.get(&r.uuid).map(Vec::as_slice).unwrap_or(&[]), true)?);
    }
    Ok(Body::Billing(Billing {
        doc: "Registro de convencionista".into(),
        event: ev.name.clone(),
        grand: None,
        regs: out,
        per_page: true,
    }))
}

fn billing_grouped(ctx: &mut Ctx, by_plan: bool) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs: HashMap<String, Reg> =
        regs_for(ctx, &ev, None, false, false)?.into_iter().map(|r| (r.uuid.clone(), r)).collect();
    let mut sections: Vec<Section> = Vec::new();
    if by_plan {
        let mut groups: Vec<(String, Vec<&Reg>)> = Vec::new();
        let mut all: Vec<&Reg> = rs.values().collect();
        all.sort_by_key(|r| r.number);
        for r in all {
            let k = if r.plan.is_empty() { "Sin plan".to_owned() } else { r.plan.clone() };
            match groups.iter_mut().find(|g| g.0 == k) {
                Some(g) => g.1.push(r),
                None => groups.push((k, vec![r])),
            }
        }
        groups.sort_by(|a, b| (a.0 == "Sin plan").cmp(&(b.0 == "Sin plan")).then(a.0.cmp(&b.0)));
        for (plan, list) in groups {
            let mut sec = Section::new(
                plan,
                vec![
                    col("Registro", "num", "9%"),
                    col("Nombre", "", ""),
                    col("Compañía", "", "26%"),
                    col("Total", "money", "12%"),
                    col("Pagado", "money", "12%"),
                    col("Balance", "money", "12%"),
                ],
            );
            let (mut t, mut p, mut b) = (0, 0, 0);
            for r in &list {
                t += r.total;
                p += r.paid;
                b += r.balance;
                sec.rows.push(vec![
                    r.number.to_string(),
                    r.name(),
                    r.company.clone(),
                    usd(r.total),
                    usd(r.paid),
                    usd(r.balance),
                ]);
            }
            sec.total =
                Some(vec![String::new(), format!("{} registros", list.len()), String::new(), usd(t), usd(p), usd(b)]);
            sections.push(sec);
        }
    } else {
        let wanted = ctx.p.get("event_item");
        let mut groups: Vec<(String, String, Vec<Line>)> = Vec::new();
        for l in lines(ctx.conn, &ev.uuid)? {
            if wanted.is_some_and(|w| w != l.item) || !rs.contains_key(&l.reg) {
                continue;
            }
            let title = format!("{} · {} · {}", l.kind, l.name, date_short(&l.d1));
            match groups.iter_mut().find(|g| g.0 == l.item) {
                Some(g) => g.2.push(l),
                None => groups.push((l.item.clone(), title, vec![l])),
            }
        }
        if let Some(w) = wanted {
            if let Some(n) = ctx
                .conn
                .query_row("SELECT name FROM event_items WHERE uuid = ?1 AND event_uuid = ?2", [w, &ev.uuid], |r| {
                    r.get::<_, String>(0)
                })
                .optional()?
            {
                ctx.back = (format!("/event-items/{w}"), n);
            }
        }
        for (_, title, mut ls) in groups {
            ls.sort_by_key(|l| rs.get(&l.reg).map_or(0, |r| r.number));
            let mut sec = Section::new(
                title,
                vec![
                    col("Registro", "num", "9%"),
                    col("Nombre", "", ""),
                    col("Compañía", "", "26%"),
                    col("Precio", "money", "11%"),
                    col("Pers.", "num", "7%"),
                    col("Total", "money", "12%"),
                ],
            );
            let (mut people, mut total) = (0, 0);
            for l in &ls {
                let r = &rs[&l.reg];
                let line_total = if l.in_plan { l.price * l.qty } else { l.total };
                people += l.qty;
                total += line_total;
                sec.rows.push(vec![
                    r.number.to_string(),
                    r.name(),
                    r.company.clone(),
                    usd(l.price),
                    l.qty.to_string(),
                    if l.in_plan { format!("{} en plan", usd(line_total)) } else { usd(line_total) },
                ]);
            }
            sec.total = Some(vec![
                String::new(),
                format!("{} registros", ls.len()),
                String::new(),
                String::new(),
                people.to_string(),
                usd(total),
            ]);
            sections.push(sec);
        }
    }
    if sections.is_empty() {
        return Ok(ctx.empty(format!("{} no tiene registros con esta actividad.", ev.name)));
    }
    Ok(Body::Sheets(vec![Sheet {
        heading: if by_plan {
            "Lista de facturación por plan".into()
        } else {
            "Lista de facturación por actividad".into()
        },
        sub: ev.name.clone(),
        kv: vec![("Fecha".into(), date_range(&ev)), ("Lugar".into(), ev.location.clone())],
        sections,
        note: if by_plan { String::new() } else { "«En plan»: el precio del plan ya incluye la actividad.".into() },
        ..Default::default()
    }]))
}

fn billing_by_item(ctx: &mut Ctx) -> R {
    billing_grouped(ctx, false)
}

fn billing_by_plan(ctx: &mut Ctx) -> R {
    billing_grouped(ctx, true)
}

// ---------------------------------------------------------------------------------------------------------------
// Letters and certificates
// ---------------------------------------------------------------------------------------------------------------

fn reg_values(r: &Reg, ev: &Ev) -> HashMap<String, rusqlite::types::Value> {
    use rusqlite::types::Value;
    HashMap::from([
        ("nombre".to_owned(), tv(r.name())),
        ("compania".to_owned(), tv(&r.company)),
        ("correo".to_owned(), tv(&r.email)),
        ("registro".to_owned(), Value::Integer(r.number)),
        ("tipo_registro".to_owned(), tv(if r.has_hotel { "Convencionista" } else { "Participante" })),
        ("total".to_owned(), Value::Integer(r.total)),
        ("pagos".to_owned(), Value::Integer(r.paid)),
        ("balance".to_owned(), Value::Integer(r.balance)),
        ("llegada".to_owned(), tv(&r.arrival)),
        ("salida".to_owned(), tv(&r.departure)),
        ("evento".to_owned(), tv(&ev.name)),
        ("fecha".to_owned(), tv(&ev.start)),
        ("fecha_fin".to_owned(), tv(&ev.end)),
        ("lugar".to_owned(), tv(&ev.location)),
    ])
}

fn confirmation_letter(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs = regs_for(ctx, &ev, Some(true), true, true)?;
    if rs.is_empty() {
        return Ok(no_regs(ctx, &ev, Some(true)));
    }
    let o = org(ctx.conn, "convention")?;
    let body = texts::body(ctx.conn, "mba.confirmation_letter")?;
    let pages = rs.iter().map(|r| letter_page("convention", &body, &reg_values(r, &ev), &o, false, true)).collect();
    Ok(letters("letter", &o, pages))
}

fn seminar_certificate(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs: HashMap<String, Reg> =
        regs_for(ctx, &ev, None, true, true)?.into_iter().map(|r| (r.uuid.clone(), r)).collect();
    let mut seminar_lines: Vec<Line> = lines(ctx.conn, &ev.uuid)?
        .into_iter()
        .filter(|l| l.kind == "Seminario" && rs.contains_key(&l.reg))
        .filter(|l| ctx.p.get("event_item").is_none_or(|w| w == l.item))
        .collect();
    seminar_lines.sort_by(|a, b| rs[&a.reg].last.cmp(&rs[&b.reg].last).then(rs[&a.reg].first.cmp(&rs[&b.reg].first)));
    if seminar_lines.is_empty() {
        return Ok(ctx.empty(format!("{} no tiene registros en seminarios.", ev.name)));
    }
    let o = org(ctx.conn, "convention")?;
    let body = texts::body(ctx.conn, "mba.seminar_certificate")?;
    let mut pages = Vec::new();
    for l in &seminar_lines {
        let r = &rs[&l.reg];
        let mut v = reg_values(r, &ev);
        v.insert("actividad".into(), tv(&l.name));
        v.insert("fecha_actividad".into(), tv(&l.d1));
        let mut pg = letter_page("convention", &body, &v, &o, false, true);
        pg.bottom = format!("{}, {}", ev.location, date_es(&l.d1));
        pages.push(pg);
    }
    Ok(letters("cert", &o, pages))
}

// ---------------------------------------------------------------------------------------------------------------
// Badges, labels, tickets
// ---------------------------------------------------------------------------------------------------------------

fn badges(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs = regs_for(ctx, &ev, Some(true), true, true)?;
    if rs.is_empty() {
        return Ok(no_regs(ctx, &ev, Some(true)));
    }
    let cells = rs
        .iter()
        .map(|r| Label {
            top: ev.name.clone(),
            big: r.badge_name(),
            lines: if r.badge_name() == r.name() { vec![r.company.clone()] } else { vec![r.name(), r.company.clone()] },
            foot: String::new(),
        })
        .collect();
    Ok(Body::Labels(Labels::new(BADGE, cells)))
}

fn guest_badges(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs = regs_for(ctx, &ev, Some(true), true, true)?;
    let mut cells = Vec::new();
    for r in &rs {
        for (name, badge, company) in guests_of(ctx.conn, &r.uuid)? {
            cells.push(Label {
                top: ev.name.clone(),
                big: if badge.trim().is_empty() { name.clone() } else { badge },
                lines: vec![if company.is_empty() { r.company.clone() } else { company }],
                foot: format!("Acompañante de {}", r.name()),
            });
        }
    }
    if cells.is_empty() {
        let t = if ctx.p.flag("hotel_only", true) {
            format!("Los registros con hotel de {} no tienen acompañantes. Quite el filtro «Solo registros con hotel» para ver todos.", ev.name)
        } else {
            format!("Los registros de {} no tienen acompañantes.", ev.name)
        };
        return Ok(ctx.empty(t));
    }
    Ok(Body::Labels(Labels::new(BADGE, cells)))
}

fn envelope_labels(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs = regs_for(ctx, &ev, None, true, true)?;
    if rs.is_empty() {
        return Ok(no_regs(ctx, &ev, None));
    }
    let cells = rs
        .iter()
        .map(|r| Label {
            top: String::new(),
            big: r.name(),
            lines: [r.company.clone(), r.address.clone(), r.city_line.clone()]
                .into_iter()
                .filter(|x| !x.is_empty())
                .collect(),
            foot: String::new(),
        })
        .collect();
    Ok(Body::Labels(Labels::new(ADDRESS, cells)))
}

fn package_labels(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs = regs_for(ctx, &ev, Some(true), true, true)?;
    if rs.is_empty() {
        return Ok(no_regs(ctx, &ev, Some(true)));
    }
    let cells = rs
        .iter()
        .map(|r| {
            let stay = if r.arrival.is_empty() {
                String::new()
            } else {
                format!("Hotel: {} a {}", date_short(&r.arrival), date_short(&r.departure))
            };
            Label {
                top: ev.name.clone(),
                big: r.name(),
                lines: [r.company.clone(), if r.plan.is_empty() { "Sin plan".into() } else { r.plan.clone() }, stay]
                    .into_iter()
                    .filter(|x| !x.is_empty())
                    .collect(),
                foot: format!("Registro {} · {} invitados", r.number, r.guests),
            }
        })
        .collect();
    Ok(Body::Labels(Labels::new(BOX, cells)))
}

fn table_labels(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs: HashMap<String, Reg> =
        regs_for(ctx, &ev, None, true, true)?.into_iter().map(|r| (r.uuid.clone(), r)).collect();
    let mut ls: Vec<Line> = lines(ctx.conn, &ev.uuid)?
        .into_iter()
        .filter(|l| !l.mesa.is_empty() && rs.contains_key(&l.reg))
        .filter(|l| ctx.p.get("event_item").is_none_or(|w| w == l.item))
        .collect();
    ls.sort_by(|a, b| {
        a.name.cmp(&b.name).then(a.mesa.parse::<i64>().unwrap_or(0).cmp(&b.mesa.parse::<i64>().unwrap_or(0)))
    });
    if ls.is_empty() {
        return Ok(ctx.empty(format!("{} no tiene mesas asignadas.", ev.name)));
    }
    let cells = ls
        .iter()
        .map(|l| {
            let r = &rs[&l.reg];
            Label {
                top: format!("{} · {}", l.name, date_short(&l.d1)),
                big: format!("Mesa {}", l.mesa),
                lines: vec![r.name(), r.company.clone()],
                foot: format!("{} {}", l.qty, if l.qty == 1 { "persona" } else { "personas" }),
            }
        })
        .collect();
    Ok(Body::Labels(Labels::new(BOX, cells)))
}

/// BR-RPT-10 (changed): 1 to qty, no numbers table (D-34).
fn bottle_labels(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let n = qty(ctx.p, 14);
    let o = org(ctx.conn, "convention")?;
    let cells = (1..=n)
        .map(|_| Label {
            top: o.name.clone(),
            big: ev.name.clone(),
            lines: vec![date_range(&ev)],
            foot: ev.location.clone(),
        })
        .collect();
    Ok(Body::Labels(Labels::new(BOTTLE, cells)))
}

/// BR-RPT-10 (changed: script 82 found only the row number = qty): boxes 1 to qty.
fn box_labels(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let n = qty(ctx.p, 10);
    let cells = (1..=n)
        .map(|i| Label {
            top: ev.name.clone(),
            big: format!("Caja {i} de {n}"),
            lines: vec![ev.location.clone(), date_range(&ev)],
            foot: String::new(),
        })
        .collect();
    Ok(Body::Labels(Labels::new(BOX, cells)))
}

/// One ticket per person of each item line (ticket_qty), for the event, one registration or one activity.
fn tickets(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let rs: HashMap<String, Reg> =
        regs_for(ctx, &ev, None, true, true)?.into_iter().map(|r| (r.uuid.clone(), r)).collect();
    let mut ls: Vec<Line> = lines(ctx.conn, &ev.uuid)?
        .into_iter()
        .filter(|l| !l.hotel && rs.contains_key(&l.reg))
        .filter(|l| ctx.p.get("event_item").is_none_or(|w| w == l.item))
        .collect();
    ls.sort_by(|a, b| rs[&a.reg].number.cmp(&rs[&b.reg].number).then(a.d1.cmp(&b.d1)).then(a.t1.cmp(&b.t1)));
    let mut cells = Vec::new();
    for l in &ls {
        let r = &rs[&l.reg];
        for i in 1..=l.qty.max(1) {
            cells.push(Label {
                top: ev.name.clone(),
                big: l.name.clone(),
                lines: vec![
                    format!("{} · {}", date_es(&l.d1), time_12(&l.t1)),
                    l.room.clone(),
                    format!("{} · Registro {}", r.name(), r.number),
                ],
                foot: format!("Boleto {i} de {}", l.qty.max(1)),
            });
        }
    }
    if cells.is_empty() {
        return Ok(no_regs(ctx, &ev, None));
    }
    Ok(Body::Labels(Labels::new(TICKET, cells)))
}

/// BR-RPT-10 (changed: script 85 found only the row number = qty): raffle tickets 1 to qty.
fn raffle_tickets(ctx: &mut Ctx) -> R {
    let Some(ev) = scope(ctx)? else { return Ok(Body::Empty) };
    let n = qty(ctx.p, 20);
    let cells = (1..=n)
        .map(|i| Label {
            top: format!("{} · Rifa de exhibidores", ev.name),
            big: format!("No. {i:04}"),
            lines: vec!["Nombre: ______________________".into(), "Teléfono: ____________________".into()],
            foot: date_range(&ev),
        })
        .collect();
    Ok(Body::Labels(Labels::new(TICKET, cells)))
}
