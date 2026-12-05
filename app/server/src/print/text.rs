//! BR-RPT-08: dates as Spanish words and lists as Spanish sentences on letters and print pages
//! (`objects/MBS.fmp12/custom-functions/11-solFM_fechaPalabras.txt`, `3-fromListToSentence.txt`). Plus the small
//! number and date formats the print pages share.

use chrono::{Datelike, NaiveDate};

const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];
const DAYS: [&str; 7] = ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"];
const MONTHS_EN: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn parse(stored: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(stored.get(..10)?, "%Y-%m-%d").ok()
}

/// "lunes, 3 de marzo de 2026" from `YYYY-MM-DD` or a stored timestamp. Empty or bad input gives "".
pub fn format_date_es_long(stored: &str) -> String {
    parse(stored).map_or_else(String::new, |d| {
        format!(
            "{}, {} de {} de {}",
            DAYS[d.weekday().num_days_from_monday() as usize],
            d.day(),
            MONTHS[d.month0() as usize],
            d.year()
        )
    })
}

/// "3 de marzo de 2026".
pub fn date_es(stored: &str) -> String {
    parse(stored)
        .map_or_else(String::new, |d| format!("{} de {} de {}", d.day(), MONTHS[d.month0() as usize], d.year()))
}

/// "March 3, 2026" (the English sponsor letter).
pub fn date_en(stored: &str) -> String {
    parse(stored).map_or_else(String::new, |d| format!("{} {}, {}", MONTHS_EN[d.month0() as usize], d.day(), d.year()))
}

/// "3/9/2026" (short dates in tables, the app's US order).
pub fn date_short(stored: &str) -> String {
    parse(stored).map_or_else(String::new, |d| format!("{}/{}/{}", d.month(), d.day(), d.year()))
}

/// "3/9/26" (the Lista de Facturación columns of the design page).
pub fn date_tiny(stored: &str) -> String {
    parse(stored).map_or_else(String::new, |d| format!("{}/{}/{:02}", d.month(), d.day(), d.year() % 100))
}

/// "8:30 am" from "08:30".
pub fn time_12(hhmm: &str) -> String {
    let mut it = hhmm.split(':');
    let (Some(h), Some(m)) = (it.next().and_then(|h| h.parse::<u32>().ok()), it.next()) else {
        return String::new();
    };
    let (h12, ap) = match h {
        0 => (12, "am"),
        1..=11 => (h, "am"),
        12 => (12, "pm"),
        _ => (h - 12, "pm"),
    };
    format!("{h12}:{m} {ap}")
}

/// "a, b y c" (BR-RPT-08). Empty items are skipped. "y" becomes "e" before a word that starts with an "i" sound
/// ("Ana e Inés"), as Spanish writes it.
pub fn list_to_sentence_es<S: AsRef<str>>(items: &[S]) -> String {
    let items: Vec<&str> = items.iter().map(|s| s.as_ref().trim()).filter(|s| !s.is_empty()).collect();
    match items.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [head @ .., last] => {
            let lower = last.to_lowercase();
            let e = (lower.starts_with('i') || lower.starts_with('í') || lower.starts_with("hi"))
                && !lower.starts_with("hie");
            format!("{} {} {last}", head.join(", "), if e { "e" } else { "y" })
        }
    }
}

/// "$1,218.00" from integer cents.
pub fn usd(cents: i64) -> String {
    crate::seed::usd(cents)
}

/// "1,218.00" (CSV money: no sign, two decimals, no thousands separator).
pub fn csv_money(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    format!("{sign}{}.{:02}", cents.abs() / 100, cents.abs() % 100)
}

/// "45" or "4.5" for a stored number of hours or credits.
pub fn num(x: f64) -> String {
    if x.fract() == 0.0 {
        format!("{x:.0}")
    } else {
        format!("{x}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spanish_text() {
        assert_eq!(format_date_es_long("2026-03-03"), "martes, 3 de marzo de 2026");
        assert_eq!(format_date_es_long(""), "");
        assert_eq!(list_to_sentence_es(&["a", "b", "c"]), "a, b y c");
        assert_eq!(list_to_sentence_es(&["Ana", "Inés"]), "Ana e Inés");
        assert_eq!(time_12("19:00"), "7:00 pm");
        assert_eq!(date_tiny("2027-05-06"), "5/6/27");
        assert_eq!(csv_money(-123456), "-1234.56");
    }
}
