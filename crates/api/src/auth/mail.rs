//! Magic-link mail, in English and Hungarian.

use crate::error::ApiError;
use crate::state::{CapturedMail, Mailer};

/// Sends a sign-in link. The address is not logged.
///
/// # Errors
///
/// Returns [`ApiError::Internal`] when SMTP rejects the message, and
/// [`ApiError::Validation`] when the address cannot be a mailbox.
pub(crate) async fn send_link(
    mailer: &Mailer,
    to: &str,
    locale: &str,
    link: &str,
    minutes: u32,
) -> Result<(), ApiError> {
    let (subject, body) = text(locale, link, minutes);
    match mailer {
        Mailer::Capture(sink) => {
            sink.push(CapturedMail { subject, body });
            Ok(())
        }
        Mailer::Smtp { transport, from } => {
            use lettre::AsyncTransport;
            let message = lettre::Message::builder()
                .from(parse_mailbox(from)?)
                .to(parse_mailbox(to)?)
                .subject(subject)
                .body(body)
                .map_err(ApiError::internal)?;
            transport.send(message).await.map_err(ApiError::internal)?;
            Ok(())
        }
    }
}

fn text(locale: &str, link: &str, minutes: u32) -> (String, String) {
    if locale == "hu" {
        (
            String::from("Terrastead belépési link"),
            format!(
                "A belépéshez nyisd meg ezt a linket. {minutes} percig érvényes, és csak egyszer használható:\n{link}\n\nHa nem te kérted, hagyd figyelmen kívül.\n"
            ),
        )
    } else {
        (
            String::from("Your Terrastead sign-in link"),
            format!(
                "Open this link to sign in. It expires in {minutes} minutes and works once:\n{link}\n\nIf you did not ask for this, ignore this message.\n"
            ),
        )
    }
}

fn parse_mailbox(value: &str) -> Result<lettre::message::Mailbox, ApiError> {
    value.parse().map_err(|_| ApiError::validation("email"))
}

/// Public sign-in URL. The token is the hex of the raw bytes, not the hash.
#[must_use]
pub(crate) fn link(public_url: &str, token_hex: &str, locale: &str) -> String {
    let base = public_url.trim_end_matches('/');
    format!("{base}/api/v1/auth/callback?token={token_hex}&locale={locale}")
}
