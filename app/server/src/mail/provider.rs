//! EXT-01: the mail provider (05 "External integrations"). Two implementations of [`MailProvider`]:
//!
//! * [`ResendProvider`]: `POST {base}/emails` with a JSON body (`from`, `to`, `cc`, `bcc`, `subject`, `html`,
//!   `attachments` as `{filename, content}` with base64 content), `Authorization: Bearer <key>`, a `User-Agent`
//!   (Resend refuses a request without one with 403) and `Idempotency-Key` (1-256 characters, kept 24 hours by
//!   Resend). Success: 200 with `{"id": "..."}`. Failure: an HTTP status with a JSON body `{statusCode, name,
//!   message}` (the Resend Node SDK `ErrorResponse`); the message goes to the e-mail row (BR-MAIL-04). Contract
//!   checked against resend.com/docs (send-email, errors, introduction, idempotency keys) on 2026-12-04.
//! * [`OutboxMock`]: no network at all. The message is accepted as is; the caller writes the `mail_outbox` row with
//!   provider `mock` and status `mocked` (D-05, BR-MAIL-08).
//!
//! The key is a [`Secret`]: it goes into the one request header and nowhere else (AP-13). It is never in an error
//! text, a log line, a page or a table.

use crate::config::Secret;
use base64::Engine;
use serde_json::{json, Value};
use std::time::Duration;

/// The public Resend API.
pub const RESEND_API: &str = "https://api.resend.com";
const USER_AGENT: &str = "mba-demo/0.1";

/// Which provider wrote an outbox row (`mail_outbox.provider`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderKind {
    Resend,
    Mock,
}

impl ProviderKind {
    pub fn as_db(self) -> &'static str {
        match self {
            ProviderKind::Resend => "resend",
            ProviderKind::Mock => "mock",
        }
    }
}

/// One message as it leaves the app: rendered body, addresses split, the attachment bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingMail {
    /// `Name <email>`.
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub html: String,
    /// (file name, bytes).
    pub attachment: Option<(String, Vec<u8>)>,
    /// The e-mail uuid plus the count of earlier accepted sends: a retry after a failure reuses the key (no double
    /// send); a deliberate resend after a success gets a new one.
    pub idempotency_key: String,
}

/// What the provider answered on success.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderReceipt {
    pub id: Option<String>,
}

/// A refused or failed send: the text shown on the e-mail row. Never holds the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderError {
    pub message: String,
}

pub trait MailProvider: Send + Sync {
    fn kind(&self) -> ProviderKind;
    /// Sends one message. Blocking: callers run it in `spawn_blocking`.
    fn send(&self, msg: &OutgoingMail) -> Result<ProviderReceipt, ProviderError>;
}

/// No key: nothing leaves the server (D-05).
pub struct OutboxMock;

impl MailProvider for OutboxMock {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Mock
    }
    fn send(&self, _msg: &OutgoingMail) -> Result<ProviderReceipt, ProviderError> {
        Ok(ProviderReceipt { id: None })
    }
}

/// `RESEND_API_KEY` set: the Resend send-email API.
pub struct ResendProvider {
    key: Secret,
    base: String,
    agent: ureq::Agent,
}

impl std::fmt::Debug for ResendProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResendProvider").field("key", &self.key).field("base", &self.base).finish()
    }
}

impl ResendProvider {
    /// `base` is [`RESEND_API`] in the server; tests pass a local stub (never the real API).
    pub fn new(key: Secret, base: impl Into<String>) -> Self {
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(20)).build();
        Self { key, base: base.into().trim_end_matches('/').to_owned(), agent }
    }

    /// The JSON body of one send (also used by the tests to check the contract).
    pub fn body(msg: &OutgoingMail) -> Value {
        let mut b = json!({
            "from": msg.from,
            "to": msg.to,
            "subject": msg.subject,
            "html": msg.html,
        });
        if !msg.cc.is_empty() {
            b["cc"] = json!(msg.cc);
        }
        if !msg.bcc.is_empty() {
            b["bcc"] = json!(msg.bcc);
        }
        if let Some((name, bytes)) = &msg.attachment {
            b["attachments"] = json!([{
                "filename": name,
                "content": base64::engine::general_purpose::STANDARD.encode(bytes),
            }]);
        }
        b
    }
}

impl MailProvider for ResendProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Resend
    }

    fn send(&self, msg: &OutgoingMail) -> Result<ProviderReceipt, ProviderError> {
        let res = self
            .agent
            .post(&format!("{}/emails", self.base))
            .set("Authorization", &format!("Bearer {}", self.key.expose()))
            .set("Content-Type", "application/json")
            .set("User-Agent", USER_AGENT)
            .set("Idempotency-Key", &msg.idempotency_key)
            .send_string(&Self::body(msg).to_string());
        match res {
            Ok(r) => {
                let v: Value = serde_json::from_str(&r.into_string().unwrap_or_default()).unwrap_or(Value::Null);
                Ok(ProviderReceipt { id: v.get("id").and_then(Value::as_str).map(str::to_owned) })
            }
            Err(ureq::Error::Status(code, r)) => {
                let text = r.into_string().unwrap_or_default();
                Err(ProviderError { message: error_text(code, &text) })
            }
            Err(ureq::Error::Transport(_)) => {
                Err(ProviderError { message: "No se pudo conectar con el servicio de correo.".into() })
            }
        }
    }
}

/// The row text of a refused send: the provider message, or the status when the body has none.
pub fn error_text(code: u16, body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let msg = v.get("message").and_then(Value::as_str).map(str::trim).filter(|m| !m.is_empty());
    match msg {
        Some(m) => format!("{m} ({code})"),
        None => format!("El servicio de correo rechazó el mensaje ({code})."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_reads_the_message() {
        assert_eq!(
            error_text(422, r#"{"statusCode":422,"name":"validation_error","message":"Invalid `to` field."}"#),
            "Invalid `to` field. (422)"
        );
        assert_eq!(error_text(500, "oops"), "El servicio de correo rechazó el mensaje (500).");
    }

    #[test]
    fn debug_hides_the_key() {
        let p = ResendProvider::new(Secret::new("re_hidden_value"), RESEND_API);
        assert!(!format!("{p:?}").contains("re_hidden_value"));
    }
}
