//! JOB-01: send all (OP-MAIL-04, MBS_SendMail script 18). One tokio task per batch, one e-mail at a time.
//!
//! * Scope from the server only (AP-09): the e-mails of the batch with `sent = 0`, read when the job starts. Sent
//!   e-mails are skipped (BR-MAIL-06, changed: the source resent them). Empty scope: `NothingToSend` (409).
//! * One running job per batch: an in-memory lock in `Mailer` (409 `AlreadyRunning`). A server restart stops the
//!   job; a new send-all continues with the rows that are still unsent.
//! * A failure does not stop the others (BR-MAIL-06): each e-mail gets its own outbox row and status (BR-MAIL-04).
//! * The actor is the user who confirmed; one `mail.send_batch` audit row when the job ends.

use super::{counts, deliver, prepare, DResult, DomainError, Progress, Sent, Who};
use crate::convention::policy::ap09_bulk;
use crate::AppState;
use rusqlite::OptionalExtension;
use serde_json::json;

/// Starts the job (after the confirm step). Returns the starting progress.
pub fn start(state: &AppState, who: &Who, batch: &str) -> DResult<Progress> {
    ap09_bulk(who)?;
    let ids: Vec<String> = {
        let conn = state.db();
        let message: Option<String> = conn
            .query_row("SELECT body_entry FROM mail_batches WHERE uuid = ?1", [batch], |r| r.get(0))
            .optional()?
            .ok_or(DomainError::NotFound)?;
        if !crate::admin::templates::has_text(&message.unwrap_or_default()) {
            return Err(DomainError::EmptyMessage);
        }
        let ids = conn
            .prepare("SELECT uuid FROM mail_emails WHERE batch_uuid = ?1 AND sent = 0 ORDER BY name COLLATE NOCASE")?
            .query_map([batch], |r| r.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        ids
    };
    if ids.is_empty() {
        return Err(DomainError::NothingToSend);
    }
    if !state.mail.try_start(batch, ids.len() as i64) {
        return Err(DomainError::AlreadyRunning);
    }
    let progress = state.mail.progress(batch).unwrap_or_default();
    tokio::spawn(run(state.clone(), who.clone(), batch.to_owned(), ids));
    Ok(progress)
}

async fn run(state: AppState, who: Who, batch: String, ids: Vec<String>) {
    for id in ids {
        let ok = send_if_unsent(&state, &who, &id).await;
        state.mail.step(&batch, ok);
        if !state.mail.pace.is_zero() {
            tokio::time::sleep(state.mail.pace).await;
        }
    }
    if let Err(e) = log_done(&state, &who, &batch) {
        tracing::error!(error = ?e, "mail.send_batch audit");
    }
    state.mail.finish(&batch);
}

/// One e-mail of the job; a row sent meanwhile (send one on the page) is skipped.
async fn send_if_unsent(state: &AppState, who: &Who, email: &str) -> bool {
    let prepared = {
        let conn = state.db();
        let sent: Option<i64> = conn
            .query_row("SELECT sent FROM mail_emails WHERE uuid = ?1", [email], |r| r.get(0))
            .optional()
            .ok()
            .flatten();
        match sent {
            Some(0) => prepare(&conn, &state.config.data_dir, email),
            _ => return true,
        }
    };
    match prepared {
        Ok(p) => matches!(deliver(state, who, p).await, Ok(Sent::Ok)),
        Err(e) => {
            tracing::error!(error = ?e, "send-all: prepare");
            false
        }
    }
}

fn log_done(state: &AppState, who: &Who, batch: &str) -> DResult<()> {
    let conn = state.db();
    let (serial, title): (i64, String) =
        conn.query_row("SELECT serial, title FROM mail_batches WHERE uuid = ?1", [batch], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let c = counts(&conn, batch)?;
    crate::audit::log(
        &conn,
        who.actor.user_id,
        "mail.send_batch",
        Some("mail_batches"),
        Some(batch),
        Some(&json!({ "text": format!("Envío #{serial} «{title}»: {}", c.summary()) })),
    )?;
    Ok(())
}
